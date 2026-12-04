//! Asynchronous `IMAP4rev1` [`ImapSession`] command and sync driver.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::Duration;

use tokio::io::{
    AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt,
    BufReader,
};
use tokio::time::timeout;
use zeroize::Zeroizing;

use crate::error::MailError;
use crate::imap::parser::{
    build_uid_fetch_windows, build_uid_sequence_windows, parse_fetch_item,
    parse_list_line, parse_search_uids, parse_select_untagged,
};
use crate::imap::wire::{
    ImapLiteral, ImapResponseItem, MAX_IMAP_HEADER_BYTES, MAX_IMAP_LINE_BYTES,
    MAX_IMAP_LITERAL_BYTES, MAX_IMAP_LITERALS_PER_ITEM, ReadBudget,
    TaggedOutcome, classify_auth_failure, extract_bracketed_section,
    extract_preceding_attr_context, is_human_status_line, parse_tagged_line,
    quote_imap_string, split_trailing_literal, strip_prefix_ignore_ascii_case,
};
use crate::imap::{
    DEFAULT_IMAP_IO_TIMEOUT, DEFAULT_UID_FETCH_WINDOW, ImapCredentials,
    RawMessageDecoder, SelectedMailbox,
};
use crate::oauth::build_xoauth2_sasl_response;
use crate::provider::{ProviderProfile, build_rfc2971_id_command};
use crate::transport::{
    DiscoveredFolder, ImapMoveOutcome, RemoteMutation, SyncBatch,
    SyncCheckpoint,
};

const MAX_EXPANDED_COPYUID_ENTRIES: usize = 10_000;

/// Result of reading one bounded IMAP response line.
enum LineRead {
    Line(String),
    Oversized { needs_drain: bool },
}

/// Asynchronous `IMAP4rev1` client session over any `AsyncRead + AsyncWrite`
/// stream.
pub struct ImapSession<S> {
    pub(crate) reader: BufReader<S>,
    pub(crate) tag_counter: u64,
    capabilities: BTreeSet<String>,
    greeting: String,
    pub(crate) io_timeout: Duration,
    fetch_window_size: u32,
}

impl<S> fmt::Debug for ImapSession<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImapSession")
            .field("tag_counter", &self.tag_counter)
            .field("capabilities", &self.capabilities)
            .field("io_timeout", &self.io_timeout)
            .field("fetch_window_size", &self.fetch_window_size)
            .finish_non_exhaustive()
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin + Send> ImapSession<S> {
    /// Wrap a connected stream with [`DEFAULT_IMAP_IO_TIMEOUT`] and consume
    /// the server's initial `* OK` greeting.
    pub async fn from_stream(stream: S) -> Result<Self, MailError> {
        Self::from_stream_with_timeout(stream, DEFAULT_IMAP_IO_TIMEOUT).await
    }

    /// Wrap a connected stream with an explicit per-operation I/O timeout and
    /// consume the server's initial `* OK` greeting.
    pub async fn from_stream_with_timeout(
        stream: S,
        io_timeout: Duration,
    ) -> Result<Self, MailError> {
        let mut session = Self {
            reader: BufReader::new(stream),
            tag_counter: 0,
            capabilities: BTreeSet::new(),
            greeting: String::new(),
            io_timeout,
            fetch_window_size: DEFAULT_UID_FETCH_WINDOW,
        };
        let greeting = session.read_line_bounded().await?;
        if !greeting.starts_with("* OK") && !greeting.starts_with("* PREAUTH") {
            return Err(MailError::Protocol(format!(
                "unexpected IMAP greeting: {greeting}"
            )));
        }
        session.absorb_inline_capabilities(&greeting);
        session.greeting = greeting;
        Ok(session)
    }

    /// Wrap a stream whose initial `* OK` greeting was already consumed during
    /// plaintext `STARTTLS` negotiation (`port == 143`).
    ///
    /// Preserves `greeting` strictly for diagnostics and resets
    /// `capabilities` to an empty [`BTreeSet`] so callers re-query
    /// `CAPABILITY` over the upgraded TLS channel.
    pub fn from_upgraded_stream_with_timeout(
        stream: S,
        greeting: String,
        io_timeout: Duration,
    ) -> Self {
        Self {
            reader: BufReader::new(stream),
            tag_counter: 0,
            capabilities: BTreeSet::new(),
            greeting,
            io_timeout,
            fetch_window_size: DEFAULT_UID_FETCH_WINDOW,
        }
    }

    /// Configure the per-operation I/O timeout for subsequent IMAP commands.
    pub const fn set_io_timeout(&mut self, io_timeout: Duration) {
        self.io_timeout = io_timeout;
    }

    /// Configure the maximum UID window size per `UID FETCH` command (minimum
    /// `1`).
    pub fn set_fetch_window_size(&mut self, window_size: u32) {
        self.fetch_window_size = window_size.max(1);
    }

    pub fn greeting(&self) -> &str {
        &self.greeting
    }

    pub const fn capabilities(&self) -> &BTreeSet<String> {
        &self.capabilities
    }

    pub fn has_capability(&self, cap: &str) -> bool {
        self.capabilities.contains(&cap.to_ascii_uppercase())
    }

    /// Query server capabilities via `CAPABILITY`.
    pub async fn capability(&mut self) -> Result<&BTreeSet<String>, MailError> {
        let outcome = self.run_command("CAPABILITY").await?;
        if !outcome.status.eq_ignore_ascii_case("OK") {
            return Err(MailError::Protocol(format!(
                "CAPABILITY failed: {} {}",
                outcome.status, outcome.text
            )));
        }
        for item in &outcome.untagged {
            if let Some(rest) =
                strip_prefix_ignore_ascii_case(&item.header, "* CAPABILITY ")
            {
                for token in rest.split_whitespace() {
                    self.capabilities.insert(token.to_ascii_uppercase());
                }
            }
        }
        self.absorb_inline_capabilities(&outcome.text);
        Ok(&self.capabilities)
    }

    /// Authenticate via `LOGIN` or `AUTHENTICATE XOAUTH2`.
    pub async fn authenticate(
        &mut self,
        creds: &ImapCredentials,
    ) -> Result<(), MailError> {
        let outcome = match creds {
            ImapCredentials::Password { username, password } => {
                let user_q = quote_imap_string(username)?;
                let pass_q = quote_imap_string(password.expose())?;
                let cmd = Zeroizing::new(format!("LOGIN {user_q} {pass_q}"));
                self.run_command(cmd.as_str()).await?
            }
            ImapCredentials::XOAuth2 {
                email,
                access_token,
            } => {
                let sasl =
                    build_xoauth2_sasl_response(email, access_token.expose())?;
                let cmd = Zeroizing::new(format!(
                    "AUTHENTICATE XOAUTH2 {}",
                    sasl.as_str()
                ));
                self.run_xoauth2_command(cmd.as_str()).await?
            }
        };

        if outcome.status.eq_ignore_ascii_case("OK") {
            self.absorb_inline_capabilities(&outcome.text);
            for item in &outcome.untagged {
                if let Some(rest) = strip_prefix_ignore_ascii_case(
                    &item.header,
                    "* CAPABILITY ",
                ) {
                    for token in rest.split_whitespace() {
                        self.capabilities.insert(token.to_ascii_uppercase());
                    }
                }
            }
            Ok(())
        } else {
            Err(classify_auth_failure(
                &outcome.status,
                &outcome.text,
                creds.account_label(),
            ))
        }
    }

    /// Send RFC 2971 `ID` client identification (required by `NetEase` 163/126/
    /// Yeah/Qiye servers to avoid `NO SELECT Unsafe Login`).
    pub async fn send_rfc2971_id(
        &mut self,
        version: &str,
    ) -> Result<(), MailError> {
        let cmd = build_rfc2971_id_command(version)?;
        let outcome = self.run_command(&cmd).await?;
        if !outcome.status.eq_ignore_ascii_case("OK") {
            return Err(MailError::Protocol(format!(
                "RFC 2971 ID rejected: {} {}",
                outcome.status, outcome.text
            )));
        }
        Ok(())
    }

    /// Discover remote folders via `LIST "" "*"` and normalize system folder
    /// roles.
    pub async fn list_folders(
        &mut self,
        profile: &ProviderProfile,
        folder_decoder: fn(&str) -> String,
    ) -> Result<Vec<DiscoveredFolder>, MailError> {
        let outcome = self.run_command("LIST \"\" \"*\"").await?;
        if !outcome.status.eq_ignore_ascii_case("OK") {
            return Err(MailError::Protocol(format!(
                "LIST failed: {} {}",
                outcome.status, outcome.text
            )));
        }

        let mut folders = Vec::new();
        for item in &outcome.untagged {
            if let Some(parsed) = parse_list_line(item, profile, folder_decoder)
            {
                folders.push(parsed);
            }
        }
        Ok(folders)
    }

    /// Open a mailbox with `SELECT` (or read-only `EXAMINE`) and parse
    /// `UIDVALIDITY`, `UIDNEXT`, `HIGHESTMODSEQ`, and `EXISTS`.
    pub async fn select_folder(
        &mut self,
        folder: &str,
        read_only: bool,
    ) -> Result<SelectedMailbox, MailError> {
        let verb = if read_only { "EXAMINE" } else { "SELECT" };
        let folder_q = quote_imap_string(folder)?;
        let cmd = if self.has_capability("CONDSTORE") {
            format!("{verb} {folder_q} (CONDSTORE)")
        } else {
            format!("{verb} {folder_q}")
        };
        let outcome = self.run_command(&cmd).await?;
        if !outcome.status.eq_ignore_ascii_case("OK") {
            return Err(MailError::Protocol(format!(
                "{verb} `{folder}` failed: {} {}",
                outcome.status, outcome.text
            )));
        }

        let mut info = SelectedMailbox {
            folder: folder.to_owned(),
            read_only,
            ..SelectedMailbox::default()
        };
        for item in &outcome.untagged {
            parse_select_untagged(&item.header, &mut info);
        }
        parse_select_untagged(&outcome.text, &mut info);
        Ok(info)
    }

    /// Perform incremental synchronization of `checkpoint.folder` using
    /// `UIDVALIDITY` validation, `CONDSTORE` (`CHANGEDSINCE`), `UID FETCH`,
    /// `mail-parser`, and optional Gmail `X-GM-EXT-1` metadata.
    pub async fn sync_folder(
        &mut self,
        profile: &ProviderProfile,
        checkpoint: &SyncCheckpoint,
        raw_decoder: Option<RawMessageDecoder>,
    ) -> Result<SyncBatch, MailError> {
        let selected = self.select_folder(&checkpoint.folder, false).await?;

        let uid_validity_reset = matches!(
            (checkpoint.uid_validity, selected.uid_validity),
            (Some(old), Some(new)) if old != new
        );

        let effective_last_uid = if uid_validity_reset {
            0
        } else {
            checkpoint.last_seen_uid
        };
        let effective_modseq = if uid_validity_reset {
            None
        } else {
            checkpoint.highest_modseq
        };

        let use_condstore =
            self.has_capability("CONDSTORE") && effective_modseq.is_some();
        let use_gmail =
            profile.use_gmail_extensions && self.has_capability("X-GM-EXT-1");

        // Short-circuit when the mailbox is empty or already up-to-date.
        let already_caught_up = if selected.exists == 0 {
            true
        } else if use_condstore {
            selected.highest_modseq.is_some()
                && selected.highest_modseq == effective_modseq
                && selected.uid_next.is_some_and(|next| {
                    next <= effective_last_uid.saturating_add(1)
                })
        } else {
            selected.uid_next.is_some_and(|next| {
                next <= effective_last_uid.saturating_add(1)
            })
        };

        if already_caught_up {
            return Ok(SyncBatch {
                next_checkpoint: SyncCheckpoint {
                    folder: checkpoint.folder.clone(),
                    uid_validity: selected
                        .uid_validity
                        .or(checkpoint.uid_validity),
                    highest_modseq: selected
                        .highest_modseq
                        .or(effective_modseq),
                    last_seen_uid: effective_last_uid,
                },
                messages: Vec::new(),
                expunged_uids: Vec::new(),
                uid_validity_reset,
            });
        }

        let mut items = "UID FLAGS INTERNALDATE BODY.PEEK[]".to_owned();
        if use_gmail {
            items.push_str(" X-GM-THRID X-GM-LABELS");
        }

        let range_start = if use_condstore {
            1
        } else {
            effective_last_uid.saturating_add(1)
        };

        // Sparse-mailbox optimization:
        // - Under CONDSTORE (`effective_modseq` present), query only modified
        //   UIDs via `UID SEARCH MODSEQ <modseq + 1>` instead of scanning the
        //   entire `1:*` mailbox.
        // - Without CONDSTORE, query existing UIDs via
        //   `UID SEARCH UID <start>:*`.
        // - Falls back cleanly to arithmetic `UIDNEXT` windowing if a server
        //   rejects `UID SEARCH` or returns an oversized (> 1 MiB) `* SEARCH`
        //   line.
        let search_uids =
            if let (true, Some(modseq)) = (use_condstore, effective_modseq) {
                self.uid_search_modseq(modseq.saturating_add(1)).await?
            } else {
                self.uid_search_from(range_start).await?
            };
        let fetch_expressions: Vec<String> = match search_uids {
            Some(mut uids) => {
                if !use_condstore {
                    uids.retain(|&uid| uid > effective_last_uid);
                }
                if uids.is_empty() {
                    return Ok(SyncBatch {
                        next_checkpoint: SyncCheckpoint {
                            folder: checkpoint.folder.clone(),
                            uid_validity: selected
                                .uid_validity
                                .or(checkpoint.uid_validity),
                            highest_modseq: selected
                                .highest_modseq
                                .or(effective_modseq),
                            last_seen_uid: effective_last_uid,
                        },
                        messages: Vec::new(),
                        expunged_uids: Vec::new(),
                        uid_validity_reset,
                    });
                }
                build_uid_sequence_windows(&uids, self.fetch_window_size)
            }
            None => build_uid_fetch_windows(
                range_start,
                selected.uid_next,
                self.fetch_window_size,
            )
            .into_iter()
            .map(|(win_start, win_end_opt)| match win_end_opt {
                Some(win_end) => format!("{win_start}:{win_end}"),
                None => format!("{win_start}:*"),
            })
            .collect(),
        };

        let mut messages = Vec::new();
        let mut max_uid = effective_last_uid;
        let mut max_modseq = selected.highest_modseq.or(effective_modseq);
        let mut batch_budget = ReadBudget::batch_default();

        for range_expr in fetch_expressions {
            let cmd = if let (true, Some(modseq)) =
                (use_condstore, effective_modseq)
            {
                format!(
                    "UID FETCH {range_expr} ({items}) (CHANGEDSINCE {modseq})"
                )
            } else {
                format!("UID FETCH {range_expr} ({items})")
            };

            let outcome = self
                .run_command_with_budget(
                    &cmd,
                    self.io_timeout,
                    &mut batch_budget,
                )
                .await?;
            if !outcome.status.eq_ignore_ascii_case("OK") {
                return Err(MailError::Protocol(format!(
                    "UID FETCH failed: {} {}",
                    outcome.status, outcome.text
                )));
            }

            for item in &outcome.untagged {
                if let Some(fetched) = parse_fetch_item(
                    item,
                    profile.fallback_charset,
                    raw_decoder,
                    &mut max_modseq,
                ) {
                    // RFC 3501 §6.4.8: `UID FETCH N:*` always returns the
                    // highest UID even if it is <= last_seen_uid; filter
                    // duplicates unless CONDSTORE explicitly requested changed
                    // items.
                    if !use_condstore
                        && fetched.remote_uid <= effective_last_uid
                    {
                        continue;
                    }
                    if fetched.remote_uid > max_uid {
                        max_uid = fetched.remote_uid;
                    }
                    messages.push(fetched);
                }
            }
        }

        Ok(SyncBatch {
            next_checkpoint: SyncCheckpoint {
                folder: checkpoint.folder.clone(),
                uid_validity: selected.uid_validity.or(checkpoint.uid_validity),
                highest_modseq: max_modseq,
                last_seen_uid: max_uid,
            },
            messages,
            expunged_uids: Vec::new(),
            uid_validity_reset,
        })
    }

    /// Query existing UIDs at or above `start_uid` via
    /// `UID SEARCH UID <start_uid>:*`.
    ///
    /// Returns `Ok(None)` when the server rejects `UID SEARCH` with `NO`/`BAD`
    /// or returns an oversized (`> 1 MiB`) `* SEARCH` line so callers can
    /// gracefully fall back to `UIDNEXT`-bounded windows without corrupting
    /// stream framing.
    pub async fn uid_search_from(
        &mut self,
        start_uid: u32,
    ) -> Result<Option<Vec<u32>>, MailError> {
        let start = start_uid.max(1);
        self.run_uid_search_tolerant(&format!("UID SEARCH UID {start}:*"))
            .await
    }

    /// Query UIDs modified at or above `min_modseq` via RFC 7162
    /// `UID SEARCH MODSEQ <min_modseq>`.
    ///
    /// Returns `Ok(None)` when the server rejects `UID SEARCH MODSEQ` or
    /// returns an oversized (`> 1 MiB`) `* SEARCH` line so callers can fall
    /// back safely to `UIDNEXT`-bounded `CHANGEDSINCE` fetches.
    pub async fn uid_search_modseq(
        &mut self,
        min_modseq: u64,
    ) -> Result<Option<Vec<u32>>, MailError> {
        let floor = min_modseq.max(1);
        self.run_uid_search_tolerant(&format!("UID SEARCH MODSEQ {floor}"))
            .await
    }

    async fn run_uid_search_tolerant(
        &mut self,
        command: &str,
    ) -> Result<Option<Vec<u32>>, MailError> {
        const MAX_OVERSIZED_LINE_DRAIN_BYTES: usize = 16 * 1024 * 1024;

        let tag = self.next_tag();
        let wire = Zeroizing::new(format!("{tag} {command}\r\n"));
        self.write_all_bounded(wire.as_bytes()).await?;

        let mut untagged = Vec::new();
        let mut oversized = false;
        let mut budget = ReadBudget::batch_default();

        loop {
            match self.read_line_or_oversized(self.io_timeout).await? {
                LineRead::Line(line) => {
                    if let Some(rest) = line.strip_prefix(&tag)
                        && rest.starts_with(' ')
                    {
                        let outcome =
                            parse_tagged_line(rest.trim_start(), untagged);
                        if oversized
                            || !outcome.status.eq_ignore_ascii_case("OK")
                        {
                            return Ok(None);
                        }
                        return Ok(Some(parse_search_uids(&outcome.untagged)));
                    }
                    budget.consume_untagged()?;
                    let item = self
                        .read_response_item_with_budget(
                            line,
                            self.io_timeout,
                            &mut budget,
                        )
                        .await?;
                    if !oversized {
                        untagged.push(item);
                    }
                }
                LineRead::Oversized { needs_drain } => {
                    oversized = true;
                    untagged.clear();
                    budget.consume_untagged()?;
                    if needs_drain {
                        self.drain_until_newline(
                            self.io_timeout,
                            MAX_OVERSIZED_LINE_DRAIN_BYTES,
                        )
                        .await?;
                    }
                }
            }
        }
    }

    /// Send `NOOP` as a keepalive probe and return any untagged server lines
    /// received alongside the `OK` completion (such as `EXISTS`/`EXPUNGE`).
    pub async fn noop(&mut self) -> Result<Vec<String>, MailError> {
        self.noop_with_timeout(self.io_timeout).await
    }

    /// Send `NOOP` with an explicit per-call I/O timeout without mutating
    /// `self.io_timeout`.
    pub async fn noop_with_timeout(
        &mut self,
        io_timeout: Duration,
    ) -> Result<Vec<String>, MailError> {
        let mut budget = ReadBudget::batch_default();
        let outcome = self
            .run_command_with_budget("NOOP", io_timeout, &mut budget)
            .await?;
        if !outcome.status.eq_ignore_ascii_case("OK") {
            return Err(MailError::Protocol(format!(
                "NOOP failed: {} {}",
                outcome.status, outcome.text
            )));
        }
        Ok(outcome
            .untagged
            .into_iter()
            .map(|item| item.header)
            .collect())
    }

    /// Update IMAP flags on `uids` via `UID STORE <set> <op> (<flags>)`.
    pub async fn uid_store_flags(
        &mut self,
        uids: &[u32],
        op: &str,
        flags: &str,
    ) -> Result<(), MailError> {
        let windows = normalize_uid_windows(uids)?;
        if windows.is_empty() {
            return Ok(());
        }
        let op_upper = op.trim().to_ascii_uppercase();
        if !matches!(
            op_upper.as_str(),
            "+FLAGS"
                | "-FLAGS"
                | "FLAGS"
                | "+FLAGS.SILENT"
                | "-FLAGS.SILENT"
                | "FLAGS.SILENT"
        ) {
            return Err(MailError::Protocol(format!(
                "unsupported UID STORE flag operation: {op}"
            )));
        }
        let trimmed_flags = flags
            .trim()
            .trim_start_matches('(')
            .trim_end_matches(')')
            .trim();
        if trimmed_flags.is_empty() || trimmed_flags.contains(['\r', '\n']) {
            return Err(MailError::Protocol(
                "UID STORE flags cannot be empty or contain newlines"
                    .to_owned(),
            ));
        }

        for window in windows {
            let cmd =
                format!("UID STORE {window} {op_upper} ({trimmed_flags})");
            self.run_ok_command(&cmd, "UID STORE").await?;
        }
        Ok(())
    }

    /// Permanently remove `\Deleted` messages for `uids`.
    ///
    /// Uses `UID EXPUNGE <set>` (RFC 4315 `UIDPLUS`) when advertised by the
    /// server, falling back to `EXPUNGE` otherwise.
    pub async fn uid_expunge(&mut self, uids: &[u32]) -> Result<(), MailError> {
        let windows = normalize_uid_windows(uids)?;
        if windows.is_empty() {
            return Ok(());
        }
        if self.has_capability("UIDPLUS") {
            for window in windows {
                let cmd = format!("UID EXPUNGE {window}");
                self.run_ok_command(&cmd, "UID EXPUNGE").await?;
            }
        } else {
            self.run_ok_command("EXPUNGE", "EXPUNGE").await?;
        }
        Ok(())
    }

    /// Move `uids` from the currently selected mailbox into `dest_folder`.
    ///
    /// Uses `UID MOVE` (RFC 6851 `MOVE`) when supported by the server, falling
    /// back to `UID COPY` + `UID STORE +FLAGS.SILENT (\Deleted)` + `uid_expunge`.
    /// Parses RFC 4315 `COPYUID` response codes when provided so callers can
    /// remap destination UIDs accurately.
    pub async fn uid_move(
        &mut self,
        uids: &[u32],
        dest_folder: &str,
    ) -> Result<ImapMoveOutcome, MailError> {
        let windows = normalize_uid_windows(uids)?;
        if windows.is_empty() {
            return Ok(ImapMoveOutcome {
                dest_folder: dest_folder.to_owned(),
                ..ImapMoveOutcome::default()
            });
        }
        if dest_folder.trim().is_empty() || dest_folder.contains(['\r', '\n']) {
            return Err(MailError::Protocol(
                "IMAP destination folder cannot be empty or contain newlines"
                    .to_owned(),
            ));
        }
        let quoted_dest = quote_imap_string(dest_folder)?;
        let mut move_outcome = ImapMoveOutcome {
            dest_folder: dest_folder.to_owned(),
            dest_uid_validity: None,
            copied_uids: BTreeMap::new(),
        };
        if self.has_capability("MOVE") {
            for window in windows {
                let cmd = format!("UID MOVE {window} {quoted_dest}");
                let outcome = self.run_ok_command(&cmd, "UID MOVE").await?;
                merge_copyuid_outcome(&mut move_outcome, &outcome);
            }
            return Ok(move_outcome);
        }

        for window in &windows {
            let cmd = format!("UID COPY {window} {quoted_dest}");
            let outcome = self.run_ok_command(&cmd, "UID COPY").await?;
            merge_copyuid_outcome(&mut move_outcome, &outcome);
        }
        self.uid_store_flags(uids, "+FLAGS.SILENT", "\\Deleted")
            .await?;
        self.uid_expunge(uids).await?;
        Ok(move_outcome)
    }

    /// Apply a typed [`RemoteMutation`] against the currently selected mailbox.
    ///
    /// Returns `Some(ImapMoveOutcome)` when messages moved into a destination
    /// folder (`Archive` or `MoveToTrash`), or `None` for in-place flag updates
    /// and `Expunge`.
    pub async fn apply_remote_mutation(
        &mut self,
        mutation: &RemoteMutation,
        archive_folder: &str,
        trash_folder: &str,
    ) -> Result<Option<ImapMoveOutcome>, MailError> {
        match mutation {
            RemoteMutation::SetRead { remote_uid, read } => {
                let op = if *read {
                    "+FLAGS.SILENT"
                } else {
                    "-FLAGS.SILENT"
                };
                self.uid_store_flags(&[*remote_uid], op, "\\Seen").await?;
                Ok(None)
            }
            RemoteMutation::SetStarred {
                remote_uid,
                starred,
            } => {
                let op = if *starred {
                    "+FLAGS.SILENT"
                } else {
                    "-FLAGS.SILENT"
                };
                self.uid_store_flags(&[*remote_uid], op, "\\Flagged")
                    .await?;
                Ok(None)
            }
            RemoteMutation::Archive { remote_uid } => self
                .uid_move(&[*remote_uid], archive_folder)
                .await
                .map(Some),
            RemoteMutation::MoveToTrash { remote_uid } => {
                self.uid_move(&[*remote_uid], trash_folder).await.map(Some)
            }
            RemoteMutation::Expunge { remote_uids } => {
                if remote_uids.is_empty() {
                    return Ok(None);
                }
                self.uid_store_flags(remote_uids, "+FLAGS.SILENT", "\\Deleted")
                    .await?;
                self.uid_expunge(remote_uids).await?;
                Ok(None)
            }
        }
    }

    async fn run_ok_command(
        &mut self,
        command: &str,
        label: &str,
    ) -> Result<TaggedOutcome, MailError> {
        let mut budget = ReadBudget::batch_default();
        let outcome = self
            .run_command_with_budget(command, self.io_timeout, &mut budget)
            .await?;
        if !outcome.status.eq_ignore_ascii_case("OK") {
            return Err(MailError::Protocol(format!(
                "{label} failed: {} {}",
                outcome.status, outcome.text
            )));
        }
        Ok(outcome)
    }

    /// Gracefully end the IMAP session with `LOGOUT`.
    pub async fn logout(&mut self) -> Result<(), MailError> {
        self.logout_with_timeout(self.io_timeout).await
    }

    /// Gracefully end the IMAP session with `LOGOUT` using an explicit I/O
    /// timeout.
    pub async fn logout_with_timeout(
        &mut self,
        io_timeout: Duration,
    ) -> Result<(), MailError> {
        let mut budget = ReadBudget::batch_default();
        let _ = self
            .run_command_with_budget("LOGOUT", io_timeout, &mut budget)
            .await?;
        Ok(())
    }

    pub(crate) fn next_tag(&mut self) -> String {
        self.tag_counter = self.tag_counter.saturating_add(1);
        format!("T{:04}", self.tag_counter)
    }

    pub(crate) async fn write_all_bounded(
        &mut self,
        bytes: &[u8],
    ) -> Result<(), MailError> {
        self.write_all_with_timeout(bytes, self.io_timeout).await
    }

    pub(crate) async fn write_all_with_timeout(
        &mut self,
        bytes: &[u8],
        io_timeout: Duration,
    ) -> Result<(), MailError> {
        timeout(io_timeout, self.reader.get_mut().write_all(bytes))
            .await
            .map_err(|_| {
                MailError::Transport("IMAP command write timed out".to_owned())
            })??;
        timeout(io_timeout, self.reader.get_mut().flush())
            .await
            .map_err(|_| {
                MailError::Transport("IMAP command flush timed out".to_owned())
            })??;
        Ok(())
    }

    pub(crate) async fn read_exact_with_timeout(
        &mut self,
        buf: &mut [u8],
        io_timeout: Duration,
    ) -> Result<(), MailError> {
        timeout(io_timeout, self.reader.read_exact(buf))
            .await
            .map_err(|_| {
                MailError::Transport("IMAP literal read timed out".to_owned())
            })??;
        Ok(())
    }

    pub(crate) async fn run_command(
        &mut self,
        command: &str,
    ) -> Result<TaggedOutcome, MailError> {
        let mut budget = ReadBudget::batch_default();
        self.run_command_with_budget(command, self.io_timeout, &mut budget)
            .await
    }

    pub(crate) async fn run_command_with_budget(
        &mut self,
        command: &str,
        io_timeout: Duration,
        budget: &mut ReadBudget,
    ) -> Result<TaggedOutcome, MailError> {
        let tag = self.next_tag();
        let wire = Zeroizing::new(format!("{tag} {command}\r\n"));
        self.write_all_with_timeout(wire.as_bytes(), io_timeout)
            .await?;
        self.read_until_tag_with_budget(&tag, io_timeout, budget)
            .await
    }

    async fn run_xoauth2_command(
        &mut self,
        command: &str,
    ) -> Result<TaggedOutcome, MailError> {
        let tag = self.next_tag();
        let wire = Zeroizing::new(format!("{tag} {command}\r\n"));
        self.write_all_bounded(wire.as_bytes()).await?;

        let mut untagged = Vec::new();
        let mut budget = ReadBudget::batch_default();
        loop {
            let line = self.read_line_bounded().await?;
            if line.starts_with('+') {
                // XOAUTH2 error challenge: respond with empty CRLF to receive
                // the final tagged NO/BAD per Google/Microsoft XOAUTH2 spec.
                self.write_all_bounded(b"\r\n").await?;
                continue;
            }
            if let Some(rest) = line.strip_prefix(&tag)
                && rest.starts_with(' ')
            {
                return Ok(parse_tagged_line(rest.trim_start(), untagged));
            }
            budget.consume_untagged()?;
            let item = self
                .read_response_item_with_budget(
                    line,
                    self.io_timeout,
                    &mut budget,
                )
                .await?;
            untagged.push(item);
        }
    }

    pub(crate) async fn read_until_tag_with_budget(
        &mut self,
        tag: &str,
        io_timeout: Duration,
        budget: &mut ReadBudget,
    ) -> Result<TaggedOutcome, MailError> {
        let mut untagged = Vec::new();
        loop {
            let line = self.read_line_with_timeout(io_timeout).await?;
            if let Some(rest) = line.strip_prefix(tag)
                && rest.starts_with(' ')
            {
                return Ok(parse_tagged_line(rest.trim_start(), untagged));
            }
            budget.consume_untagged()?;
            let item = self
                .read_response_item_with_budget(line, io_timeout, budget)
                .await?;
            untagged.push(item);
        }
    }

    pub(crate) async fn read_response_item_with_budget(
        &mut self,
        first_line: String,
        io_timeout: Duration,
        budget: &mut ReadBudget,
    ) -> Result<ImapResponseItem, MailError> {
        // Human-readable status lines (`* OK`, `* NO`, `* BAD`, `* BYE`,
        // `* CAPABILITY`, `* FLAGS`, etc.) cannot carry IMAP literals; never
        // interpret a trailing `{123}` in status text as a literal byte count.
        if is_human_status_line(&first_line) {
            return Ok(ImapResponseItem {
                header: first_line,
                literals: Vec::new(),
            });
        }

        let mut header = first_line;
        let mut literals = Vec::new();

        while let Some((lit_len, prefix_len)) = split_trailing_literal(&header)
        {
            if literals.len() >= MAX_IMAP_LITERALS_PER_ITEM {
                return Err(MailError::Protocol(format!(
                    "IMAP response exceeded {MAX_IMAP_LITERALS_PER_ITEM} literals ceiling"
                )));
            }
            if lit_len > MAX_IMAP_LITERAL_BYTES {
                return Err(MailError::Protocol(format!(
                    "IMAP literal size {lit_len} exceeds ceiling"
                )));
            }
            // Enforce cumulative batch/command literal budget BEFORE allocating
            // `vec![0_u8; lit_len]` so malicious servers cannot trigger OOM.
            budget.reserve_literal_bytes(lit_len)?;

            let attr_context = extract_preceding_attr_context(
                header.get(..prefix_len).unwrap_or(""),
            );
            let mut buf = vec![0_u8; lit_len];
            self.read_exact_with_timeout(&mut buf, io_timeout).await?;

            let lit_idx = literals.len();
            literals.push(ImapLiteral {
                attr_context,
                bytes: buf,
            });

            // Replace `{N}` with a deterministic placeholder so downstream
            // attribute parsers (e.g. `X-GM-LABELS`) can resolve non-body
            // literals without colliding with `BODY[]`.
            header.truncate(prefix_len);
            let placeholder = format!("__TUULIK_LIT_{lit_idx}__");
            let continuation = self.read_line_with_timeout(io_timeout).await?;
            let next_len = header
                .len()
                .saturating_add(placeholder.len())
                .saturating_add(continuation.len())
                .saturating_add(1);
            if next_len > MAX_IMAP_HEADER_BYTES {
                return Err(MailError::Protocol(format!(
                    "IMAP response header exceeded {MAX_IMAP_HEADER_BYTES} byte ceiling"
                )));
            }
            header.push_str(&placeholder);
            header.push(' ');
            header.push_str(&continuation);
        }

        Ok(ImapResponseItem { header, literals })
    }

    pub(crate) async fn read_line_bounded(
        &mut self,
    ) -> Result<String, MailError> {
        self.read_line_with_timeout(self.io_timeout).await
    }

    pub(crate) async fn read_line_with_timeout(
        &mut self,
        io_timeout: Duration,
    ) -> Result<String, MailError> {
        match self.read_line_or_oversized(io_timeout).await? {
            LineRead::Line(line) => Ok(line),
            LineRead::Oversized { .. } => Err(MailError::Protocol(
                "IMAP response line exceeds 1 MiB ceiling".to_owned(),
            )),
        }
    }

    async fn read_line_or_oversized(
        &mut self,
        io_timeout: Duration,
    ) -> Result<LineRead, MailError> {
        let mut raw = Vec::new();
        let limit = (MAX_IMAP_LINE_BYTES.saturating_add(1)) as u64;
        let n = timeout(
            io_timeout,
            (&mut self.reader).take(limit).read_until(b'\n', &mut raw),
        )
        .await
        .map_err(|_| {
            MailError::Transport("IMAP line read timed out".to_owned())
        })??;
        if n == 0 {
            return Err(MailError::Transport(
                "IMAP server closed connection unexpectedly".to_owned(),
            ));
        }
        if raw.len() > MAX_IMAP_LINE_BYTES {
            let needs_drain = raw.last().copied() != Some(b'\n');
            return Ok(LineRead::Oversized { needs_drain });
        }
        while raw.last().is_some_and(|b| matches!(b, b'\r' | b'\n')) {
            raw.pop();
        }
        Ok(LineRead::Line(String::from_utf8_lossy(&raw).into_owned()))
    }

    async fn drain_until_newline(
        &mut self,
        io_timeout: Duration,
        max_drain_bytes: usize,
    ) -> Result<(), MailError> {
        let mut drained = 0_usize;
        let mut chunk = Vec::new();
        while drained < max_drain_bytes {
            chunk.clear();
            let remaining = max_drain_bytes.saturating_sub(drained);
            let step_limit = remaining.min(64 * 1024) as u64;
            let n = timeout(
                io_timeout,
                (&mut self.reader)
                    .take(step_limit)
                    .read_until(b'\n', &mut chunk),
            )
            .await
            .map_err(|_| {
                MailError::Transport(
                    "IMAP oversized line drain timed out".to_owned(),
                )
            })??;
            if n == 0 {
                return Err(MailError::Transport(
                    "IMAP server closed connection during oversized line drain"
                        .to_owned(),
                ));
            }
            drained = drained.saturating_add(n);
            if chunk.last().copied() == Some(b'\n') {
                return Ok(());
            }
        }
        Err(MailError::Protocol(
            "IMAP oversized line exceeded safe drain ceiling".to_owned(),
        ))
    }

    fn absorb_inline_capabilities(&mut self, line: &str) {
        if let Some(bracket) = extract_bracketed_section(line)
            && let Some(rest) =
                strip_prefix_ignore_ascii_case(bracket, "CAPABILITY ")
        {
            for token in rest.split_whitespace() {
                self.capabilities.insert(token.to_ascii_uppercase());
            }
        }
    }
}

fn normalize_uid_windows(uids: &[u32]) -> Result<Vec<String>, MailError> {
    if uids.is_empty() {
        return Ok(Vec::new());
    }
    if uids.contains(&0) {
        return Err(MailError::Protocol(
            "IMAP UID values must be strictly positive (>= 1)".to_owned(),
        ));
    }
    let mut sorted = uids.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    Ok(build_uid_sequence_windows(
        &sorted,
        DEFAULT_UID_FETCH_WINDOW,
    ))
}

fn merge_copyuid_outcome(dest: &mut ImapMoveOutcome, outcome: &TaggedOutcome) {
    if let Some((uid_validity, map)) = parse_copyuid_from_outcome(outcome) {
        match dest.dest_uid_validity {
            None => {
                dest.dest_uid_validity = Some(uid_validity);
                dest.copied_uids.extend(map);
            }
            Some(prev) if prev == uid_validity => {
                dest.copied_uids.extend(map);
            }
            Some(_) => {
                // Destination UIDVALIDITY shifted mid-move; fail closed rather
                // than mixing UIDs across epochs.
                dest.dest_uid_validity = Some(uid_validity);
                dest.copied_uids.clear();
            }
        }
    }
}

fn parse_copyuid_from_outcome(
    outcome: &TaggedOutcome,
) -> Option<(u32, BTreeMap<u32, u32>)> {
    let mut merged: Option<(u32, BTreeMap<u32, u32>)> = None;
    for candidate in outcome
        .untagged
        .iter()
        .map(|item| item.header.as_str())
        .chain(std::iter::once(outcome.text.as_str()))
    {
        let Some((uv, map)) = parse_copyuid_from_line(candidate) else {
            continue;
        };
        match &mut merged {
            None => merged = Some((uv, map)),
            Some((prev_uv, prev_map)) if *prev_uv == uv => {
                prev_map.extend(map);
            }
            Some(_) => return None,
        }
    }
    merged
}

fn parse_copyuid_from_line(line: &str) -> Option<(u32, BTreeMap<u32, u32>)> {
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        let after_open = rest.get(open + 1..)?;
        let Some(close) = after_open.find(']') else {
            break;
        };
        let inside = after_open.get(..close)?.trim();
        if let Some(after_kw) =
            strip_prefix_ignore_ascii_case(inside, "COPYUID")
            && after_kw.starts_with(char::is_whitespace)
        {
            let mut parts = after_kw.split_whitespace();
            let uid_validity =
                parts.next()?.parse::<u32>().ok().filter(|&v| v > 0)?;
            let src_set = parts.next()?;
            let dst_set = parts.next()?;
            if parts.next().is_some() {
                return None;
            }
            let src = expand_imap_uid_set(src_set)?;
            let dst = expand_imap_uid_set(dst_set)?;
            if src.len() != dst.len() {
                return None;
            }
            let map: BTreeMap<u32, u32> = src.into_iter().zip(dst).collect();
            return Some((uid_validity, map));
        }
        rest = after_open.get(close + 1..)?;
    }
    None
}

fn expand_imap_uid_set(set: &str) -> Option<Vec<u32>> {
    let trimmed = set.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    for part in trimmed.split(',') {
        if let Some((a_str, b_str)) = part.split_once(':') {
            let a = a_str.trim().parse::<u32>().ok().filter(|&u| u > 0)?;
            let b = b_str.trim().parse::<u32>().ok().filter(|&u| u > 0)?;
            let count = (a.abs_diff(b) as usize).saturating_add(1);
            if out.len().saturating_add(count) > MAX_EXPANDED_COPYUID_ENTRIES {
                return None;
            }
            if a <= b {
                out.extend(a..=b);
            } else {
                out.extend((b..=a).rev());
            }
        } else {
            let u = part.trim().parse::<u32>().ok().filter(|&v| v > 0)?;
            if out.len().saturating_add(1) > MAX_EXPANDED_COPYUID_ENTRIES {
                return None;
            }
            out.push(u);
        }
    }
    (!out.is_empty()).then_some(out)
}
