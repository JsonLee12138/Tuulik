//! Pure-Rust asynchronous `IMAP4rev1` over TLS (`tokio-rustls` + `webpki-roots`)
//! incremental synchronization engine.
//!
//! Designed to accept any [`AsyncRead`] + [`AsyncWrite`] stream so both live
//! TLS connections and deterministic in-memory/loopback Mock IMAP servers run
//! through the exact same protocol parser and sync state machine.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use mail_parser::{Address, MessageParser, MimeHeaders};
use rustls::pki_types::ServerName;
use tokio::io::{
    AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt,
    BufReader,
};
use tokio::net::TcpStream;
use tokio::sync::{Mutex, OwnedSemaphorePermit, Semaphore};
use tokio::time::timeout;
use tokio_rustls::client::TlsStream;
use tuulik_core::SecretString;
use zeroize::Zeroizing;

use crate::error::MailError;
use crate::oauth::{build_rustls_connector, build_xoauth2_sasl_response};
use crate::provider::{
    CanonicalFolderRole, ProviderProfile, ProviderRegistry,
    build_rfc2971_id_command,
};
use crate::transport::{
    DiscoveredFolder, FetchedAttachmentMeta, FetchedEnvelope, SyncBatch,
    SyncCheckpoint,
};

/// Maximum single IMAP response line length (`1 MiB`).
const MAX_IMAP_LINE_BYTES: usize = 1 << 20;

/// Maximum cumulative header length across literal continuations (`1 MiB`).
const MAX_IMAP_HEADER_BYTES: usize = 1 << 20;

/// Maximum single IMAP literal payload (`32 MiB`).
const MAX_IMAP_LITERAL_BYTES: usize = 32 << 20;

/// Maximum number of literals allowed inside a single untagged IMAP response.
const MAX_IMAP_LITERALS_PER_ITEM: usize = 32;

/// Maximum cumulative literal bytes buffered across one `sync_folder` batch
/// (`64 MiB`).
const MAX_IMAP_BATCH_BYTES: usize = 64 << 20;

/// Default network timeout for IMAP connect/TLS handshake.
const IMAP_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// Default per-operation I/O timeout for authenticated IMAP reads and writes.
pub const DEFAULT_IMAP_IO_TIMEOUT: Duration = Duration::from_secs(30);

/// Default maximum UIDs requested per `UID FETCH` window to bound memory use
/// on large mailboxes.
pub const DEFAULT_UID_FETCH_WINDOW: u32 = 100;

/// Credentials used to authenticate an [`ImapSession`].
///
/// Secrets are redacted in [`fmt::Debug`] and zeroized on drop.
#[derive(Clone)]
pub enum ImapCredentials {
    Password {
        username: String,
        password: SecretString,
    },
    XOAuth2 {
        email: String,
        access_token: SecretString,
    },
}

impl fmt::Debug for ImapCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Password { username, .. } => f
                .debug_struct("ImapCredentials::Password")
                .field("username", username)
                .field("password", &"[REDACTED]")
                .finish(),
            Self::XOAuth2 { email, .. } => f
                .debug_struct("ImapCredentials::XOAuth2")
                .field("email", email)
                .field("access_token", &"[REDACTED]")
                .finish(),
        }
    }
}

impl ImapCredentials {
    pub fn account_label(&self) -> &str {
        match self {
            Self::Password { username, .. } => username,
            Self::XOAuth2 { email, .. } => email,
        }
    }
}

/// Metadata parsed from `SELECT` / `EXAMINE`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SelectedMailbox {
    pub folder: String,
    pub exists: u32,
    pub uid_validity: Option<u32>,
    pub uid_next: Option<u32>,
    pub highest_modseq: Option<u64>,
    pub read_only: bool,
}

/// Per-`account_id` semaphore pool enforcing provider concurrency ceilings
/// (e.g. `<= 2` concurrent IMAP connections for QQ Mail & Tencent Exmail).
#[derive(Debug, Default)]
pub struct AccountConcurrencyLimiter {
    semaphores: Mutex<HashMap<String, Arc<Semaphore>>>,
}

impl AccountConcurrencyLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Acquire a concurrency permit for `account_id`, creating the per-account
    /// semaphore bounded by `max_concurrent_conns` (at least 1) on first use.
    pub async fn acquire(
        &self,
        account_id: &str,
        max_concurrent_conns: u8,
    ) -> Result<OwnedSemaphorePermit, MailError> {
        let sem = {
            let mut guard = self.semaphores.lock().await;
            guard
                .entry(account_id.to_owned())
                .or_insert_with(|| {
                    Arc::new(Semaphore::new(usize::from(
                        max_concurrent_conns.max(1),
                    )))
                })
                .clone()
        };
        sem.acquire_owned().await.map_err(|_| {
            MailError::Transport(
                "account concurrency semaphore closed".to_owned(),
            )
        })
    }

    /// Non-blocking check returning currently available permits for `account_id`.
    pub async fn available_permits(&self, account_id: &str) -> Option<usize> {
        self.semaphores
            .lock()
            .await
            .get(account_id)
            .map(|sem| sem.available_permits())
    }
}

/// Establish an implicit TLS (`rustls` + `webpki-roots`) IMAP connection to
/// `host:port`.
pub async fn connect_imap_tls(
    host: &str,
    port: u16,
) -> Result<TlsStream<TcpStream>, MailError> {
    let connector = build_rustls_connector()?;
    let server_name = ServerName::try_from(host.to_owned()).map_err(|err| {
        MailError::Transport(format!("invalid IMAP TLS host `{host}`: {err}"))
    })?;
    let tcp = timeout(IMAP_CONNECT_TIMEOUT, TcpStream::connect((host, port)))
        .await
        .map_err(|_| {
            MailError::Transport(format!(
                "IMAP connect to {host}:{port} timed out"
            ))
        })??;
    let tls =
        timeout(IMAP_CONNECT_TIMEOUT, connector.connect(server_name, tcp))
            .await
            .map_err(|_| {
                MailError::Transport(format!(
                    "IMAP TLS handshake with {host}:{port} timed out"
                ))
            })??;
    Ok(tls)
}

/// Single IMAP literal paired with the attribute context that preceded `{N}`
/// (e.g. `BODY[]`, `RFC822`, `X-GM-LABELS`).
#[derive(Debug, Clone)]
struct ImapLiteral {
    attr_context: String,
    bytes: Vec<u8>,
}

/// One logical IMAP response item: either an untagged line/fetch with optional
/// embedded literals or a tagged completion line.
#[derive(Debug, Clone)]
struct ImapResponseItem {
    header: String,
    literals: Vec<ImapLiteral>,
}

#[derive(Debug)]
struct TaggedOutcome {
    status: String,
    text: String,
    untagged: Vec<ImapResponseItem>,
}

/// Optional callback overriding raw RFC 5322 message parsing (e.g. for legacy
/// Chinese charset and RFC 2231 fallback decoding).
pub type RawMessageDecoder = fn(&[u8], Option<&str>) -> FetchedEnvelope;

/// Asynchronous `IMAP4rev1` client session over any `AsyncRead + AsyncWrite`
/// stream.
pub struct ImapSession<S> {
    reader: BufReader<S>,
    tag_counter: u64,
    capabilities: BTreeSet<String>,
    greeting: String,
    io_timeout: Duration,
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
        let window_ranges = build_uid_fetch_windows(
            range_start,
            selected.uid_next,
            self.fetch_window_size,
        );

        let mut messages = Vec::new();
        let mut max_uid = effective_last_uid;
        let mut max_modseq = selected.highest_modseq.or(effective_modseq);
        let mut total_batch_bytes = 0_usize;

        for (win_start, win_end_opt) in window_ranges {
            let range_expr = match win_end_opt {
                Some(win_end) => format!("{win_start}:{win_end}"),
                None => format!("{win_start}:*"),
            };
            let cmd = if let (true, Some(modseq)) =
                (use_condstore, effective_modseq)
            {
                format!(
                    "UID FETCH {range_expr} ({items}) (CHANGEDSINCE {modseq})"
                )
            } else {
                format!("UID FETCH {range_expr} ({items})")
            };

            let outcome = self.run_command(&cmd).await?;
            if !outcome.status.eq_ignore_ascii_case("OK") {
                return Err(MailError::Protocol(format!(
                    "UID FETCH failed: {} {}",
                    outcome.status, outcome.text
                )));
            }

            for item in &outcome.untagged {
                let item_bytes: usize =
                    item.literals.iter().map(|lit| lit.bytes.len()).sum();
                total_batch_bytes =
                    total_batch_bytes.saturating_add(item_bytes);
                if total_batch_bytes > MAX_IMAP_BATCH_BYTES {
                    return Err(MailError::Protocol(format!(
                        "IMAP sync batch exceeded {MAX_IMAP_BATCH_BYTES} byte ceiling"
                    )));
                }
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

    /// Gracefully end the IMAP session with `LOGOUT`.
    pub async fn logout(&mut self) -> Result<(), MailError> {
        let _ = self.run_command("LOGOUT").await?;
        Ok(())
    }

    async fn write_all_bounded(
        &mut self,
        bytes: &[u8],
    ) -> Result<(), MailError> {
        timeout(self.io_timeout, self.reader.get_mut().write_all(bytes))
            .await
            .map_err(|_| {
                MailError::Transport("IMAP command write timed out".to_owned())
            })??;
        timeout(self.io_timeout, self.reader.get_mut().flush())
            .await
            .map_err(|_| {
                MailError::Transport("IMAP command flush timed out".to_owned())
            })??;
        Ok(())
    }

    async fn read_exact_bounded(
        &mut self,
        buf: &mut [u8],
    ) -> Result<(), MailError> {
        timeout(self.io_timeout, self.reader.read_exact(buf))
            .await
            .map_err(|_| {
                MailError::Transport("IMAP literal read timed out".to_owned())
            })??;
        Ok(())
    }

    async fn run_command(
        &mut self,
        command: &str,
    ) -> Result<TaggedOutcome, MailError> {
        self.tag_counter = self.tag_counter.saturating_add(1);
        let tag = format!("T{:04}", self.tag_counter);
        let wire = Zeroizing::new(format!("{tag} {command}\r\n"));
        self.write_all_bounded(wire.as_bytes()).await?;
        self.read_until_tag(&tag).await
    }

    async fn run_xoauth2_command(
        &mut self,
        command: &str,
    ) -> Result<TaggedOutcome, MailError> {
        self.tag_counter = self.tag_counter.saturating_add(1);
        let tag = format!("T{:04}", self.tag_counter);
        let wire = Zeroizing::new(format!("{tag} {command}\r\n"));
        self.write_all_bounded(wire.as_bytes()).await?;

        let mut untagged = Vec::new();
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
            let item = self.read_response_item(line).await?;
            untagged.push(item);
        }
    }

    async fn read_until_tag(
        &mut self,
        tag: &str,
    ) -> Result<TaggedOutcome, MailError> {
        let mut untagged = Vec::new();
        loop {
            let line = self.read_line_bounded().await?;
            if let Some(rest) = line.strip_prefix(tag)
                && rest.starts_with(' ')
            {
                return Ok(parse_tagged_line(rest.trim_start(), untagged));
            }
            let item = self.read_response_item(line).await?;
            untagged.push(item);
        }
    }

    async fn read_response_item(
        &mut self,
        first_line: String,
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

            let attr_context = extract_preceding_attr_context(
                header.get(..prefix_len).unwrap_or(""),
            );
            let mut buf = vec![0_u8; lit_len];
            self.read_exact_bounded(&mut buf).await?;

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
            let continuation = self.read_line_bounded().await?;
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

    async fn read_line_bounded(&mut self) -> Result<String, MailError> {
        let mut raw = Vec::new();
        let limit = (MAX_IMAP_LINE_BYTES.saturating_add(1)) as u64;
        let n = timeout(
            self.io_timeout,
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
            return Err(MailError::Protocol(
                "IMAP response line exceeds 1 MiB ceiling".to_owned(),
            ));
        }
        while raw.last().is_some_and(|b| matches!(b, b'\r' | b'\n')) {
            raw.pop();
        }
        Ok(String::from_utf8_lossy(&raw).into_owned())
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

/// High-level helper that acquires a per-account concurrency permit, connects,
/// runs `CAPABILITY` + `authenticate` + optional RFC 2971 `ID` + `sync_folder`
/// + `LOGOUT` on any injected stream.
pub async fn sync_imap_stream<S: AsyncRead + AsyncWrite + Unpin + Send>(
    stream: S,
    account_id: &str,
    profile: &ProviderProfile,
    creds: &ImapCredentials,
    checkpoint: &SyncCheckpoint,
    limiter: &AccountConcurrencyLimiter,
    raw_decoder: Option<RawMessageDecoder>,
) -> Result<SyncBatch, MailError> {
    let _permit = limiter
        .acquire(account_id, profile.max_concurrent_conns)
        .await?;
    let mut session = ImapSession::from_stream(stream).await?;
    let _ = session.capability().await?;
    session.authenticate(creds).await?;
    if profile.requires_rfc2971_id {
        session.send_rfc2971_id(env!("CARGO_PKG_VERSION")).await?;
    }
    let batch = session
        .sync_folder(profile, checkpoint, raw_decoder)
        .await?;
    let _ = session.logout().await;
    Ok(batch)
}

/// Parse raw RFC 5322 bytes into a [`FetchedEnvelope`] using `mail-parser`.
pub fn parse_rfc5322_message(
    raw: &[u8],
    _fallback_charset: Option<&str>,
) -> FetchedEnvelope {
    let parsed = MessageParser::default().parse(raw);
    let Some(msg) = parsed else {
        let fallback = String::from_utf8_lossy(raw).into_owned();
        let snippet = make_snippet(&fallback);
        return FetchedEnvelope {
            remote_uid: 0,
            message_id: None,
            thread_id: None,
            gmail_labels: Vec::new(),
            from_name: None,
            from_email: "unknown@invalid".to_owned(),
            to_emails: Vec::new(),
            cc_emails: Vec::new(),
            subject: String::new(),
            snippet,
            body_text: fallback,
            body_html: None,
            attachments: Vec::new(),
            is_read: false,
            is_starred: false,
            received_at: 0,
        };
    };

    let (from_name, from_email) = extract_first_address(msg.from());
    let to_emails = extract_all_addresses(msg.to());
    let cc_emails = extract_all_addresses(msg.cc());
    let subject = msg.subject().unwrap_or_default().to_owned();
    let message_id = msg.message_id().map(|id| format!("<{id}>"));
    let received_at = msg.date().map_or(0, mail_parser::DateTime::to_timestamp);

    let body_html = msg.body_html(0).map(std::borrow::Cow::into_owned);
    let body_text = msg.body_text(0).map_or_else(
        || {
            body_html
                .as_deref()
                .map(strip_html_tags_basic)
                .unwrap_or_default()
        },
        std::borrow::Cow::into_owned,
    );
    let snippet = make_snippet(&body_text);

    let attachments = msg
        .attachments()
        .enumerate()
        .map(|(idx, part)| {
            let filename = part.attachment_name().map_or_else(
                || format!("attachment-{}", idx + 1),
                str::to_owned,
            );
            let mime_type = part.content_type().map_or_else(
                || "application/octet-stream".to_owned(),
                |ct| match ct.subtype() {
                    Some(sub) => format!("{}/{sub}", ct.ctype()),
                    None => ct.ctype().to_owned(),
                },
            );
            FetchedAttachmentMeta {
                id: format!("att-{}", idx + 1),
                filename,
                mime_type,
                size_bytes: part.contents().len() as u64,
            }
        })
        .collect();

    FetchedEnvelope {
        remote_uid: 0,
        message_id,
        thread_id: None,
        gmail_labels: Vec::new(),
        from_name,
        from_email,
        to_emails,
        cc_emails,
        subject,
        snippet,
        body_text,
        body_html,
        attachments,
        is_read: false,
        is_starred: false,
        received_at,
    }
}

/// Create a UTF-8 safe single-line snippet (max 160 Unicode scalar values).
pub fn make_snippet(body: &str) -> String {
    let mut out = String::new();
    let mut prev_ws = true;
    let mut count = 0_usize;
    for ch in body.chars() {
        if ch.is_whitespace() {
            if !prev_ws && count < 160 {
                out.push(' ');
                count += 1;
            }
            prev_ws = true;
        } else {
            if count >= 160 {
                break;
            }
            out.push(ch);
            count += 1;
            prev_ws = false;
        }
    }
    out.trim().to_owned()
}

fn strip_html_tags_basic(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn extract_first_address(
    addr: Option<&Address<'_>>,
) -> (Option<String>, String) {
    let Some(addr) = addr else {
        return (None, "unknown@invalid".to_owned());
    };
    if let Some(first) = addr.first() {
        let name = first.name().map(str::to_owned);
        let email = first.address().unwrap_or("unknown@invalid").to_owned();
        return (name, email);
    }
    (None, "unknown@invalid".to_owned())
}

fn extract_all_addresses(addr: Option<&Address<'_>>) -> Vec<String> {
    let Some(addr) = addr else {
        return Vec::new();
    };
    addr.iter()
        .filter_map(|item| item.address().map(str::to_owned))
        .collect()
}

fn parse_tagged_line(
    rest: &str,
    untagged: Vec<ImapResponseItem>,
) -> TaggedOutcome {
    let mut parts = rest.splitn(2, ' ');
    let status = parts.next().unwrap_or("BAD").to_owned();
    let text = parts.next().unwrap_or("").to_owned();
    TaggedOutcome {
        status,
        text,
        untagged,
    }
}

fn classify_auth_failure(
    status: &str,
    text: &str,
    account_label: &str,
) -> MailError {
    if status.eq_ignore_ascii_case("BAD") {
        return MailError::Protocol(format!("IMAP authentication BAD: {text}"));
    }

    let lower = text.to_ascii_lowercase();
    let is_transient_or_rate_limit = lower.contains("[unavailable]")
        || lower.contains("[serverbug]")
        || lower.contains("[overquota]")
        || lower.contains("[trycreate]")
        || lower.contains("[inuse]")
        || lower.contains("[limit]")
        || lower.contains("too many simultaneous connections")
        || lower.contains("too many connections")
        || lower.contains("rate limit")
        || lower.contains("temporarily unavailable")
        || lower.contains("try again")
        || lower.contains("system error")
        || lower.contains("server busy");

    if is_transient_or_rate_limit {
        return MailError::Transport(format!(
            "transient IMAP login rejection: {status} {text}"
        ));
    }

    // Explicit `[AUTHENTICATIONFAILED]`, `[AUTHORIZATIONFAILED]`, `[EXPIRED]`,
    // `[PRIVACYREQUIRED]`, or any remaining `NO` credential rejection maps to
    // `AuthExpired`.
    MailError::AuthExpired(account_label.to_owned())
}

fn build_uid_fetch_windows(
    start_uid: u32,
    uid_next: Option<u32>,
    window_size: u32,
) -> Vec<(u32, Option<u32>)> {
    let step = window_size.max(1);
    let Some(next_uid) = uid_next else {
        return vec![(start_uid, None)];
    };
    if next_uid <= start_uid {
        return Vec::new();
    }
    let end_uid = next_uid - 1;
    let mut windows = Vec::new();
    let mut cursor = start_uid;
    while cursor <= end_uid {
        let win_end = cursor.saturating_add(step - 1).min(end_uid);
        windows.push((cursor, Some(win_end)));
        if win_end == u32::MAX || win_end == end_uid {
            break;
        }
        cursor = win_end + 1;
    }
    windows
}

fn is_human_status_line(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("* ") else {
        return false;
    };
    let mut tokens = rest.split_whitespace();
    let Some(first) = tokens.next() else {
        return true;
    };
    if first.eq_ignore_ascii_case("OK")
        || first.eq_ignore_ascii_case("NO")
        || first.eq_ignore_ascii_case("BAD")
        || first.eq_ignore_ascii_case("BYE")
        || first.eq_ignore_ascii_case("PREAUTH")
        || first.eq_ignore_ascii_case("CAPABILITY")
        || first.eq_ignore_ascii_case("SEARCH")
        || first.eq_ignore_ascii_case("FLAGS")
    {
        return true;
    }
    if first.bytes().all(|b| b.is_ascii_digit())
        && let Some(second) = tokens.next()
    {
        return second.eq_ignore_ascii_case("EXISTS")
            || second.eq_ignore_ascii_case("RECENT")
            || second.eq_ignore_ascii_case("EXPUNGE");
    }
    false
}

fn split_trailing_literal(line: &str) -> Option<(usize, usize)> {
    let trimmed = line.trim_end();
    if !trimmed.ends_with('}') {
        return None;
    }
    let open = trimmed.rfind('{')?;
    let inside = trimmed.get(open + 1..trimmed.len() - 1)?;
    let digits = inside.strip_suffix('+').unwrap_or(inside);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let len = digits.parse::<usize>().ok()?;
    Some((len, open))
}

fn extract_preceding_attr_context(prefix: &str) -> String {
    let trimmed = prefix.trim_end();
    if let Some(last_tok) = trimmed
        .rsplit(|c: char| c.is_whitespace() || c == '(')
        .find(|tok| !tok.is_empty())
    {
        let upper = last_tok.to_ascii_uppercase();
        if upper.starts_with("BODY[") || upper == "RFC822" {
            return upper;
        }
    }
    // Check if we are inside an enclosing `X-GM-LABELS (...)` list.
    let upper_all = trimmed.to_ascii_uppercase();
    if let Some(pos) = upper_all.rfind("X-GM-LABELS")
        && let Some(after) = upper_all.get(pos..)
        && after.contains('(')
        && !after.contains(')')
    {
        return "X-GM-LABELS".to_owned();
    }
    String::new()
}

fn extract_bracketed_section(line: &str) -> Option<&str> {
    let start = line.find('[')?;
    let rest = &line[start + 1..];
    let end = rest.find(']')?;
    Some(&rest[..end])
}

fn strip_prefix_ignore_ascii_case<'a>(
    input: &'a str,
    prefix: &str,
) -> Option<&'a str> {
    if input.len() < prefix.len() {
        return None;
    }
    let head = input.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        input.get(prefix.len()..)
    } else {
        None
    }
}

fn parse_select_untagged(line: &str, info: &mut SelectedMailbox) {
    // `* 42 EXISTS`
    if let Some(rest) = line.strip_prefix("* ") {
        let mut tokens = rest.split_whitespace();
        if let (Some(num), Some(kind)) = (tokens.next(), tokens.next())
            && kind.eq_ignore_ascii_case("EXISTS")
            && let Ok(count) = num.parse::<u32>()
        {
            info.exists = count;
        }
    }

    if let Some(bracket) = extract_bracketed_section(line) {
        let mut parts = bracket.split_whitespace();
        if let (Some(key), Some(val)) = (parts.next(), parts.next()) {
            if key.eq_ignore_ascii_case("UIDVALIDITY")
                && let Ok(v) = val.parse::<u32>()
            {
                info.uid_validity = Some(v);
            } else if key.eq_ignore_ascii_case("UIDNEXT")
                && let Ok(v) = val.parse::<u32>()
            {
                info.uid_next = Some(v);
            } else if key.eq_ignore_ascii_case("HIGHESTMODSEQ")
                && let Ok(v) = val.parse::<u64>()
            {
                info.highest_modseq = Some(v);
            }
        }
    }
}

fn parse_list_line(
    item: &ImapResponseItem,
    profile: &ProviderProfile,
    folder_decoder: fn(&str) -> String,
) -> Option<DiscoveredFolder> {
    let rest = strip_prefix_ignore_ascii_case(&item.header, "* LIST ")?;
    let flags_start = rest.find('(')?;
    let flags_end = rest[flags_start + 1..].find(')')? + flags_start + 1;
    let flags_raw = &rest[flags_start + 1..flags_end];
    let after_flags = rest[flags_end + 1..].trim_start();

    let (delimiter, after_delim) =
        if let Some(rem) = strip_prefix_ignore_ascii_case(after_flags, "NIL") {
            (None, rem.trim_start())
        } else if let Some(quoted) = after_flags.strip_prefix('"') {
            let (delim_val, rem) = parse_quoted_string_tail(quoted)?;
            (Some(delim_val), rem.trim_start())
        } else {
            let (tok, rem) = after_flags.split_once(' ')?;
            (Some(tok.to_owned()), rem.trim_start())
        };

    let remote_name_raw = if let Some(lit) = item.literals.first() {
        String::from_utf8_lossy(&lit.bytes).into_owned()
    } else if let Some(quoted) = after_delim.strip_prefix('"') {
        let (name, _) = parse_quoted_string_tail(quoted)?;
        name
    } else {
        after_delim.trim().to_owned()
    };

    let flags_lower: Vec<String> = flags_raw
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect();
    let selectable = !flags_lower.iter().any(|f| f == "\\noselect");
    let display_name = folder_decoder(&remote_name_raw);

    let role = role_from_imap_flags(&flags_lower).unwrap_or_else(|| {
        ProviderRegistry::map_folder_role(profile, &display_name)
    });

    Some(DiscoveredFolder {
        remote_name_raw,
        display_name,
        role,
        selectable,
        delimiter,
    })
}

fn role_from_imap_flags(flags: &[String]) -> Option<CanonicalFolderRole> {
    for flag in flags {
        match flag.as_str() {
            "\\inbox" => return Some(CanonicalFolderRole::Inbox),
            "\\sent" => return Some(CanonicalFolderRole::Sent),
            "\\drafts" => return Some(CanonicalFolderRole::Drafts),
            "\\trash" => return Some(CanonicalFolderRole::Trash),
            "\\junk" => return Some(CanonicalFolderRole::Spam),
            "\\archive" | "\\all" => return Some(CanonicalFolderRole::Archive),
            _ => {}
        }
    }
    None
}

fn parse_quoted_string_tail(input: &str) -> Option<(String, &str)> {
    let mut out = String::new();
    let mut escaped = false;
    for (idx, ch) in input.char_indices() {
        if escaped {
            out.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            return Some((out, &input[idx + 1..]));
        } else {
            out.push(ch);
        }
    }
    None
}

fn parse_fetch_item(
    item: &ImapResponseItem,
    fallback_charset: Option<&str>,
    raw_decoder: Option<RawMessageDecoder>,
    max_modseq: &mut Option<u64>,
) -> Option<FetchedEnvelope> {
    let upper = item.header.to_ascii_uppercase();
    if !upper.starts_with("* ") || !upper.contains(" FETCH (") {
        return None;
    }

    let uid = extract_u32_field(&item.header, "UID")?;
    if let Some(modseq) = extract_modseq_field(&item.header) {
        *max_modseq = Some(max_modseq.map_or(modseq, |prev| prev.max(modseq)));
    }
    let flags =
        extract_parenthesized_after(&item.header, "FLAGS").unwrap_or_default();
    let is_read = flags
        .split_whitespace()
        .any(|f| f.eq_ignore_ascii_case("\\Seen"));
    let is_starred = flags
        .split_whitespace()
        .any(|f| f.eq_ignore_ascii_case("\\Flagged"));

    let gm_thrid = extract_u64_field(&item.header, "X-GM-THRID");
    let gm_labels = extract_parenthesized_after(&item.header, "X-GM-LABELS")
        .map(|raw| {
            parse_imap_list_tokens(raw)
                .into_iter()
                .map(|tok| resolve_literal_token(&tok, &item.literals))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let raw_body = item
        .literals
        .iter()
        .find(|lit| {
            lit.attr_context.starts_with("BODY[")
                || lit.attr_context == "RFC822"
        })
        .map_or(&b""[..], |lit| lit.bytes.as_slice());
    let mut env = match raw_decoder {
        Some(decoder) => decoder(raw_body, fallback_charset),
        None => parse_rfc5322_message(raw_body, fallback_charset),
    };
    env.remote_uid = uid;
    env.is_read = is_read;
    env.is_starred = is_starred;
    if let Some(thrid) = gm_thrid {
        env.thread_id = Some(format!("gm-{thrid}"));
    } else if env.thread_id.is_none() {
        env.thread_id = env
            .message_id
            .clone()
            .or_else(|| Some(format!("uid-{uid}")));
    }
    env.gmail_labels = gm_labels;
    Some(env)
}

fn resolve_literal_token(token: &str, literals: &[ImapLiteral]) -> String {
    if let Some(rest) = token.strip_prefix("__TUULIK_LIT_")
        && let Some(idx_str) = rest.strip_suffix("__")
        && let Ok(idx) = idx_str.parse::<usize>()
        && let Some(lit) = literals.get(idx)
    {
        return String::from_utf8_lossy(&lit.bytes).into_owned();
    }
    token.to_owned()
}

fn extract_u32_field(line: &str, key: &str) -> Option<u32> {
    extract_u64_field(line, key).and_then(|v| u32::try_from(v).ok())
}

fn extract_u64_field(line: &str, key: &str) -> Option<u64> {
    let upper = line.to_ascii_uppercase();
    let needle = format!("{} ", key.to_ascii_uppercase());
    let mut search_from = 0_usize;
    while let Some(rel) = upper[search_from..].find(&needle) {
        let abs = search_from + rel;
        let boundary_ok = abs == 0
            || matches!(upper.as_bytes().get(abs - 1), Some(b' ' | b'('));
        if boundary_ok {
            let val_start = abs + needle.len();
            let digits: String = line
                .get(val_start..)
                .unwrap_or("")
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            if let Ok(parsed) = digits.parse::<u64>() {
                return Some(parsed);
            }
        }
        search_from = abs + needle.len();
    }
    None
}

fn extract_modseq_field(line: &str) -> Option<u64> {
    let inner = extract_parenthesized_after(line, "MODSEQ")?;
    inner.trim().parse::<u64>().ok()
}

fn extract_parenthesized_after<'a>(
    line: &'a str,
    key: &str,
) -> Option<&'a str> {
    let upper = line.to_ascii_uppercase();
    let needle = format!("{} (", key.to_ascii_uppercase());
    let pos = upper.find(&needle)?;
    let start = pos + needle.len();
    let rest = &line[start..];
    let mut in_quotes = false;
    let mut escaped = false;
    let mut depth = 1_usize;
    for (idx, ch) in rest.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_quotes => escaped = true,
            '"' => in_quotes = !in_quotes,
            '(' if !in_quotes => depth += 1,
            ')' if !in_quotes => {
                depth -= 1;
                if depth == 0 {
                    return Some(&rest[..idx]);
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_imap_list_tokens(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = raw.chars().peekable();
    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        if ch == '"' {
            chars.next();
            let mut val = String::new();
            let mut escaped = false;
            for c in chars.by_ref() {
                if escaped {
                    val.push(c);
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    break;
                } else {
                    val.push(c);
                }
            }
            out.push(val);
        } else {
            let mut val = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    break;
                }
                val.push(c);
                chars.next();
            }
            if !val.is_empty() {
                out.push(val);
            }
        }
    }
    out
}

fn quote_imap_string(value: &str) -> Result<String, MailError> {
    if value.bytes().any(|b| matches!(b, b'\r' | b'\n' | 0x00)) {
        return Err(MailError::Protocol(
            "IMAP argument contains forbidden control characters".to_owned(),
        ));
    }
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        if ch == '\\' || ch == '"' {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('"');
    Ok(out)
}
