//! RFC 2177 `IMAP IDLE` long-connection keepalive engine.
//!
//! 100% cross-platform pure Rust (zero desktop/GUI dependencies):
//! - Per-provider differentiated heartbeat cadence:
//!   - Domestic China providers (163/126/Yeah/QQ/Foxmail/Aliyun/Exmail/Feishu/
//!     Sina/Sohu/139): 5–8 minutes (`300–480s`) `DONE -> NOOP -> IDLE`.
//!   - Overseas providers (Gmail/Outlook/iCloud/Fastmail/Yahoo/Lark/Generic):
//!     `<= 300s` (5 minutes) `DONE -> NOOP -> IDLE` to prevent silent NAT /
//!     cross-border proxy drops while staying well under RFC 2177's 29-minute
//!     limit.
//!   - Overridable via [`IdleEngineConfig::with_heartbeat_interval`] for
//!     deterministic millisecond/second unit & integration tests.
//! - Literal-safe, cancel-safe bounded line reading during `IDLE` with
//!   explicit per-call timeouts (never mutating `self.io_timeout`).
//! - Clean handling of `EXISTS`, `EXPUNGE`, `RECENT`, `* BYE`, `NO`/`BAD`,
//!   missing `IDLE` capability, heartbeat renewal (`DONE -> NOOP`), and
//!   external interrupts (`ManualSync`, `Suspend`, `Wake`, `NetworkChanged`,
//!   `Shutdown`).

use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tuulik_core::ProviderRegion;

use crate::error::MailError;
use crate::imap::DEFAULT_IMAP_IO_TIMEOUT;
use crate::imap::session::ImapSession;
use crate::imap::wire::{
    MAX_IMAP_LINE_BYTES, ReadBudget, parse_tagged_line,
    strip_prefix_ignore_ascii_case,
};
use crate::provider::ProviderProfile;

/// Safe RFC 2177 upper bound for `IDLE` renewal (`25 min = 1500s`), safely
/// below the 29-minute RFC 2177 inactivity disconnect threshold.
pub const RFC2177_SAFE_MAX_HEARTBEAT_SECS: u64 = 1500;

/// Minimum recommended `IDLE` renewal interval for China providers (`5 min`).
pub const CN_MIN_HEARTBEAT_SECS: u64 = 300;

/// Maximum recommended `IDLE` renewal interval for China providers (`8 min`).
pub const CN_MAX_HEARTBEAT_SECS: u64 = 480;

/// Default/maximum `IDLE` renewal interval for overseas providers (`5 min =
/// 300s`), preventing silent NAT/proxy connection drops.
pub const OVERSEAS_DEFAULT_MIN_HEARTBEAT_SECS: u64 = 300;

/// Bounded timeout used when sending `DONE` during a manual-sync interrupt.
const INTERRUPT_DONE_MAX_TIMEOUT: Duration = Duration::from_secs(3);

/// Tight timeout used when sending `DONE` during `Suspend`/`Shutdown` so
/// lifecycle teardown never blocks on a half-open TCP socket.
const LIFECYCLE_DONE_MAX_TIMEOUT: Duration = Duration::from_millis(500);

/// Configuration driving one `IMAP IDLE` wait cycle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdleEngineConfig {
    pub folder: String,
    pub heartbeat_interval: Duration,
    pub io_timeout: Duration,
}

impl IdleEngineConfig {
    /// Derive the provider-tuned `IMAP IDLE` configuration from a
    /// [`ProviderProfile`].
    pub fn from_profile(profile: &ProviderProfile) -> Self {
        let secs = recommended_idle_heartbeat_secs(profile);
        Self {
            folder: "INBOX".to_owned(),
            heartbeat_interval: Duration::from_secs(secs),
            io_timeout: DEFAULT_IMAP_IO_TIMEOUT,
        }
    }

    /// Override the target folder monitored by `IDLE`.
    #[must_use]
    pub fn with_folder(mut self, folder: impl Into<String>) -> Self {
        self.folder = folder.into();
        self
    }

    /// Override the `IDLE` heartbeat renewal interval (clamped to `>= 1ms` to
    /// allow deterministic sub-second tests).
    #[must_use]
    pub fn with_heartbeat_interval(mut self, interval: Duration) -> Self {
        self.heartbeat_interval = interval.max(Duration::from_millis(1));
        self
    }

    /// Override the per-operation I/O timeout for `IDLE` handshake, `DONE`,
    /// and `NOOP`.
    #[must_use]
    pub fn with_io_timeout(mut self, io_timeout: Duration) -> Self {
        self.io_timeout = io_timeout.max(Duration::from_millis(1));
        self
    }
}

/// Compute the safe RFC 2177 heartbeat renewal interval (in seconds) for a
/// [`ProviderProfile`].
///
/// - China providers are clamped within `300..=480s` (5–8 minutes) to avoid
///   aggressive domestic NAT / IMAP gateway idle drops.
/// - Overseas providers are clamped to `<= 300s` (5 minutes) to prevent
///   silent NAT/proxy drops and stay well under RFC 2177's 29-minute limit.
pub const fn recommended_idle_heartbeat_secs(profile: &ProviderProfile) -> u64 {
    let raw = profile.idle_renew_secs;
    match profile.region {
        ProviderRegion::China => {
            if raw < CN_MIN_HEARTBEAT_SECS {
                CN_MIN_HEARTBEAT_SECS
            } else if raw > CN_MAX_HEARTBEAT_SECS {
                CN_MAX_HEARTBEAT_SECS
            } else {
                raw
            }
        }
        ProviderRegion::Overseas | ProviderRegion::Custom => {
            if raw == 0 || raw > OVERSEAS_DEFAULT_MIN_HEARTBEAT_SECS {
                OVERSEAS_DEFAULT_MIN_HEARTBEAT_SECS
            } else {
                raw
            }
        }
    }
}

/// Mailbox push notification received from the IMAP server during `IDLE` or
/// `NOOP`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MailboxChangeKind {
    Exists(u32),
    Expunge(u32),
    Recent(u32),
}

/// External control signal interrupting an active `IMAP IDLE` wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IdleInterrupt {
    ManualSync,
    Suspend,
    Wake,
    NetworkChanged,
    Shutdown,
}

/// Outcome of a single [`ImapSession::idle_once`] cycle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdleWaitOutcome {
    /// Server pushed one or more `EXISTS` / `EXPUNGE` / `RECENT` updates;
    /// `DONE` has already completed cleanly so the caller can run incremental
    /// sync immediately on the same session.
    MailboxChanged(Vec<MailboxChangeKind>),
    /// Heartbeat timer elapsed, `DONE -> NOOP` succeeded, and the session is
    /// healthy and ready to re-enter `IDLE`.
    HeartbeatRenewed,
    /// Server sent an untagged `* BYE` notice and is closing the connection.
    ServerBye(String),
    /// Server terminated `IDLE` early with a tagged `OK` before heartbeat or
    /// interrupt.
    ServerEndedIdle,
    /// Server does not advertise `IDLE` (or rejected `IDLE` with `BAD`/`NO`),
    /// signaling the supervisor to switch to periodic polling fallback.
    IdleUnsupported,
    /// An external control signal interrupted the wait; `DONE` was sent
    /// cleanly (best-effort on shutdown/suspend).
    Interrupted(IdleInterrupt),
}

/// Parse an untagged IMAP line into a [`MailboxChangeKind`] if it is an
/// `EXISTS`, `EXPUNGE`, or `RECENT` notification.
pub fn parse_mailbox_change(line: &str) -> Option<MailboxChangeKind> {
    let rest = line.strip_prefix("* ")?;
    let mut tokens = rest.split_whitespace();
    let count_str = tokens.next()?;
    let kind = tokens.next()?;
    let count = count_str.parse::<u32>().ok()?;
    if kind.eq_ignore_ascii_case("EXISTS") {
        Some(MailboxChangeKind::Exists(count))
    } else if kind.eq_ignore_ascii_case("EXPUNGE") {
        Some(MailboxChangeKind::Expunge(count))
    } else if kind.eq_ignore_ascii_case("RECENT") {
        Some(MailboxChangeKind::Recent(count))
    } else {
        None
    }
}

/// Parse an untagged `* BYE <reason>` line, returning the server's reason text.
pub fn parse_server_bye(line: &str) -> Option<String> {
    let rest = strip_prefix_ignore_ascii_case(line, "* BYE")?;
    Some(rest.trim().to_owned())
}

impl<S: AsyncRead + AsyncWrite + Unpin + Send> ImapSession<S> {
    /// Return `true` when the server advertised RFC 2177 `IDLE` in its
    /// capabilities.
    pub fn supports_idle(&self) -> bool {
        self.has_capability("IDLE")
    }

    /// Execute one RFC 2177 `IDLE` wait cycle on the currently selected
    /// mailbox.
    ///
    /// - Immediately returns [`IdleWaitOutcome::IdleUnsupported`] when `IDLE`
    ///   is absent from server capabilities (or rejected by the server).
    /// - Sends `<tag> IDLE\r\n`, waits for `+ ` continuation (interruptible by
    ///   `interrupt_rx` and bounded by an overall `config.io_timeout`
    ///   deadline), then awaits the first of:
    ///   1. Server push (`EXISTS` / `EXPUNGE` / `RECENT` / `* BYE`),
    ///   2. Heartbeat expiry (`DONE` -> `NOOP` -> [`IdleWaitOutcome::HeartbeatRenewed`]),
    ///   3. External [`IdleInterrupt`] on `interrupt_rx`.
    pub async fn idle_once(
        &mut self,
        config: &IdleEngineConfig,
        interrupt_rx: &mut mpsc::Receiver<IdleInterrupt>,
    ) -> Result<IdleWaitOutcome, MailError> {
        if !self.supports_idle() {
            return Ok(IdleWaitOutcome::IdleUnsupported);
        }

        // Check for a queued interrupt before writing `IDLE` to the wire.
        if let Ok(sig) = interrupt_rx.try_recv() {
            return Ok(IdleWaitOutcome::Interrupted(sig));
        }

        let tag = self.next_tag();
        let start_cmd = format!("{tag} IDLE\r\n");
        self.write_all_with_timeout(start_cmd.as_bytes(), config.io_timeout)
            .await?;

        // Phase 1: await `+` continuation with an overall deadline and
        // interrupt responsiveness so shutdown/suspend never stalls.
        let mut pre_changes = Vec::new();
        let mut budget = ReadBudget::batch_default();
        let phase1_deadline = Instant::now() + config.io_timeout;
        let mut phase1_buf = Vec::new();
        loop {
            enum Phase1Step {
                Line(Result<usize, std::io::Error>),
                Timeout,
                Interrupt(Option<IdleInterrupt>),
            }

            let Some(remaining) =
                phase1_deadline.checked_duration_since(Instant::now())
            else {
                return Err(MailError::Transport(
                    "IMAP IDLE continuation timed out".to_owned(),
                ));
            };

            let step = {
                let limit = (MAX_IMAP_LINE_BYTES.saturating_add(1)) as u64;
                let mut limited = (&mut self.reader).take(limit);
                let read_fut = limited.read_until(b'\n', &mut phase1_buf);
                let sleep_fut = tokio::time::sleep(remaining);
                let recv_fut = interrupt_rx.recv();

                tokio::select! {
                    biased;
                    sig = recv_fut => Phase1Step::Interrupt(sig),
                    () = sleep_fut => Phase1Step::Timeout,
                    res = read_fut => Phase1Step::Line(res),
                }
            };

            let line = match step {
                Phase1Step::Timeout => {
                    return Err(MailError::Transport(
                        "IMAP IDLE continuation timed out".to_owned(),
                    ));
                }
                Phase1Step::Interrupt(sig_opt) => {
                    let sig = sig_opt.unwrap_or(IdleInterrupt::Shutdown);
                    if sig == IdleInterrupt::ManualSync {
                        // `IDLE` is already in flight on the wire without `+`;
                        // force reconnect rather than desynchronizing.
                        return Err(MailError::Transport(
                            "IMAP IDLE interrupted by ManualSync before continuation"
                                .to_owned(),
                        ));
                    }
                    return Ok(IdleWaitOutcome::Interrupted(sig));
                }
                Phase1Step::Line(Ok(0)) => {
                    return Err(MailError::Transport(
                        "IMAP server closed connection awaiting IDLE continuation"
                            .to_owned(),
                    ));
                }
                Phase1Step::Line(Err(err)) => return Err(MailError::Io(err)),
                Phase1Step::Line(Ok(_)) => {
                    if phase1_buf.len() > MAX_IMAP_LINE_BYTES {
                        return Err(MailError::Protocol(
                            "IMAP response line exceeds 1 MiB ceiling"
                                .to_owned(),
                        ));
                    }
                    while phase1_buf
                        .last()
                        .is_some_and(|b| matches!(b, b'\r' | b'\n'))
                    {
                        phase1_buf.pop();
                    }
                    let owned =
                        String::from_utf8_lossy(&phase1_buf).into_owned();
                    phase1_buf.clear();
                    owned
                }
            };

            if line.starts_with('+') {
                break;
            }
            if let Some(rest) = line.strip_prefix(&tag)
                && rest.starts_with(' ')
            {
                let outcome = parse_tagged_line(rest.trim_start(), Vec::new());
                if outcome.status.eq_ignore_ascii_case("BAD")
                    || outcome.status.eq_ignore_ascii_case("NO")
                {
                    return Ok(IdleWaitOutcome::IdleUnsupported);
                }
                return if pre_changes.is_empty() {
                    Ok(IdleWaitOutcome::ServerEndedIdle)
                } else {
                    Ok(IdleWaitOutcome::MailboxChanged(pre_changes))
                };
            }
            budget.consume_untagged()?;
            let item = self
                .read_response_item_with_budget(line, remaining, &mut budget)
                .await?;
            if let Some(reason) = parse_server_bye(&item.header) {
                return Ok(IdleWaitOutcome::ServerBye(reason));
            }
            if let Some(change) = parse_mailbox_change(&item.header) {
                pre_changes.push(change);
            }
        }

        // If a push arrived before `+`, finish IDLE immediately so caller
        // syncs right away.
        if !pre_changes.is_empty() {
            let (extra_changes, bye) =
                self.finish_idle_done(&tag, config.io_timeout).await?;
            if let Some(reason) = bye {
                return Ok(IdleWaitOutcome::ServerBye(reason));
            }
            pre_changes.extend(extra_changes);
            return Ok(IdleWaitOutcome::MailboxChanged(pre_changes));
        }

        // Phase 2: wait in IDLE with cancel-safe line buffer outside `select!`.
        let deadline = Instant::now() + config.heartbeat_interval;
        let mut raw_buf = Vec::new();

        loop {
            enum WaitStep {
                Line(Result<usize, std::io::Error>),
                Heartbeat,
                Interrupt(Option<IdleInterrupt>),
            }

            let step = {
                let limit = (MAX_IMAP_LINE_BYTES.saturating_add(1)) as u64;
                let mut limited = (&mut self.reader).take(limit);
                let read_fut = limited.read_until(b'\n', &mut raw_buf);
                let sleep_fut = tokio::time::sleep_until(deadline);
                let recv_fut = interrupt_rx.recv();

                tokio::select! {
                    biased;
                    sig = recv_fut => WaitStep::Interrupt(sig),
                    () = sleep_fut => WaitStep::Heartbeat,
                    res = read_fut => WaitStep::Line(res),
                }
            };

            match step {
                WaitStep::Line(Ok(0)) => {
                    return Err(MailError::Transport(
                        "IMAP server closed connection during IDLE".to_owned(),
                    ));
                }
                WaitStep::Line(Err(err)) => {
                    return Err(MailError::Io(err));
                }
                WaitStep::Line(Ok(_)) => {
                    if raw_buf.len() > MAX_IMAP_LINE_BYTES {
                        return Err(MailError::Protocol(
                            "IMAP IDLE line exceeds 1 MiB ceiling".to_owned(),
                        ));
                    }
                    while raw_buf
                        .last()
                        .is_some_and(|b| matches!(b, b'\r' | b'\n'))
                    {
                        raw_buf.pop();
                    }
                    let line = String::from_utf8_lossy(&raw_buf).into_owned();
                    raw_buf.clear();

                    if let Some(rest) = line.strip_prefix(&tag)
                        && rest.starts_with(' ')
                    {
                        let outcome =
                            parse_tagged_line(rest.trim_start(), Vec::new());
                        if outcome.status.eq_ignore_ascii_case("OK") {
                            return Ok(IdleWaitOutcome::ServerEndedIdle);
                        }
                        return Err(MailError::Protocol(format!(
                            "IMAP IDLE terminated with error: {} {}",
                            outcome.status, outcome.text
                        )));
                    }

                    budget.consume_untagged()?;
                    let item = self
                        .read_response_item_with_budget(
                            line,
                            config.io_timeout,
                            &mut budget,
                        )
                        .await?;
                    if let Some(reason) = parse_server_bye(&item.header) {
                        return Ok(IdleWaitOutcome::ServerBye(reason));
                    }
                    if let Some(change) = parse_mailbox_change(&item.header) {
                        let (mut more, bye) = self
                            .finish_idle_done(&tag, config.io_timeout)
                            .await?;
                        if let Some(reason) = bye {
                            return Ok(IdleWaitOutcome::ServerBye(reason));
                        }
                        let mut changes = Vec::with_capacity(1 + more.len());
                        changes.push(change);
                        changes.append(&mut more);
                        return Ok(IdleWaitOutcome::MailboxChanged(changes));
                    }
                    // Other benign untagged notices (e.g. `* OK Still here`)
                    // keep waiting until heartbeat or real mailbox change.
                }
                WaitStep::Heartbeat => {
                    let has_partial_line = !raw_buf.is_empty()
                        || (!self.reader.buffer().is_empty()
                            && !self.reader.buffer().contains(&b'\n'));
                    if has_partial_line {
                        return Err(MailError::Transport(
                            "incomplete IMAP line buffered at IDLE heartbeat"
                                .to_owned(),
                        ));
                    }
                    let (mut changes, bye) =
                        self.finish_idle_done(&tag, config.io_timeout).await?;
                    if let Some(reason) = bye {
                        return Ok(IdleWaitOutcome::ServerBye(reason));
                    }
                    if !changes.is_empty() {
                        return Ok(IdleWaitOutcome::MailboxChanged(changes));
                    }

                    // Send `NOOP` with explicit `config.io_timeout` (never
                    // mutating `self.io_timeout`) to verify socket health and
                    // drain any queued server notifications before re-entering
                    // `IDLE`.
                    let untagged =
                        self.noop_with_timeout(config.io_timeout).await?;
                    for line in untagged {
                        if let Some(reason) = parse_server_bye(&line) {
                            return Ok(IdleWaitOutcome::ServerBye(reason));
                        }
                        if let Some(change) = parse_mailbox_change(&line) {
                            changes.push(change);
                        }
                    }
                    if !changes.is_empty() {
                        return Ok(IdleWaitOutcome::MailboxChanged(changes));
                    }
                    return Ok(IdleWaitOutcome::HeartbeatRenewed);
                }
                WaitStep::Interrupt(sig_opt) => {
                    let sig = sig_opt.unwrap_or(IdleInterrupt::Shutdown);
                    let max_done = match sig {
                        IdleInterrupt::Suspend | IdleInterrupt::Shutdown => {
                            LIFECYCLE_DONE_MAX_TIMEOUT
                        }
                        IdleInterrupt::ManualSync
                        | IdleInterrupt::Wake
                        | IdleInterrupt::NetworkChanged => {
                            INTERRUPT_DONE_MAX_TIMEOUT
                        }
                    };
                    let done_timeout = config.io_timeout.min(max_done);
                    let has_partial_line = !raw_buf.is_empty()
                        || (!self.reader.buffer().is_empty()
                            && !self.reader.buffer().contains(&b'\n'));
                    if has_partial_line {
                        if sig == IdleInterrupt::ManualSync {
                            // Never reuse a session whose reader already
                            // consumed a partial line: force clean reconnect.
                            return Err(MailError::Transport(
                                "incomplete IMAP line buffered during ManualSync interrupt"
                                    .to_owned(),
                            ));
                        }
                        return Ok(IdleWaitOutcome::Interrupted(sig));
                    }

                    match self.finish_idle_done(&tag, done_timeout).await {
                        Ok((_, Some(reason)))
                            if sig == IdleInterrupt::ManualSync =>
                        {
                            // Never swallow `* BYE` received before tagged
                            // `DONE` completion when caller expects to reuse
                            // the session for an immediate sync.
                            return Ok(IdleWaitOutcome::ServerBye(reason));
                        }
                        Err(err) if sig == IdleInterrupt::ManualSync => {
                            return Err(err);
                        }
                        Ok(_) | Err(_) => {
                            return Ok(IdleWaitOutcome::Interrupted(sig));
                        }
                    }
                }
            }
        }
    }

    async fn finish_idle_done(
        &mut self,
        tag: &str,
        io_timeout: Duration,
    ) -> Result<(Vec<MailboxChangeKind>, Option<String>), MailError> {
        let deadline = Instant::now() + io_timeout;
        self.write_all_with_timeout(b"DONE\r\n", io_timeout).await?;
        let mut changes = Vec::new();
        let mut budget = ReadBudget::batch_default();

        loop {
            let Some(remaining) =
                deadline.checked_duration_since(Instant::now())
            else {
                return Err(MailError::Transport(
                    "IMAP DONE completion timed out".to_owned(),
                ));
            };
            let line = self.read_line_with_timeout(remaining).await?;
            if let Some(rest) = line.strip_prefix(tag)
                && rest.starts_with(' ')
            {
                let outcome = parse_tagged_line(rest.trim_start(), Vec::new());
                if !outcome.status.eq_ignore_ascii_case("OK") {
                    return Err(MailError::Protocol(format!(
                        "IMAP DONE failed: {} {}",
                        outcome.status, outcome.text
                    )));
                }
                return Ok((changes, None));
            }
            budget.consume_untagged()?;
            let item = self
                .read_response_item_with_budget(line, remaining, &mut budget)
                .await?;
            if let Some(reason) = parse_server_bye(&item.header) {
                return Ok((changes, Some(reason)));
            }
            if let Some(change) = parse_mailbox_change(&item.header) {
                changes.push(change);
            }
        }
    }
}
