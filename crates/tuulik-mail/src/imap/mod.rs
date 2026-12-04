//! Pure-Rust asynchronous `IMAP4rev1` over TLS (`tokio-rustls` + `webpki-roots`)
//! incremental synchronization and `IDLE` (RFC 2177) engine.
//!
//! Designed to accept any [`AsyncRead`] + [`AsyncWrite`] stream so both live
//! TLS connections and deterministic in-memory/loopback Mock IMAP servers run
//! through the exact same protocol parser and sync state machine.

pub mod idle;
pub mod parser;
pub mod session;
pub mod wire;

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::{Mutex, OwnedSemaphorePermit, Semaphore};
use tokio::time::timeout;
use tokio_rustls::client::TlsStream;
use tuulik_core::SecretString;

use crate::error::MailError;
use crate::oauth::build_rustls_connector;
use crate::provider::ProviderProfile;
use crate::transport::{FetchedEnvelope, SyncBatch, SyncCheckpoint};

pub use idle::{
    CN_MAX_HEARTBEAT_SECS, CN_MIN_HEARTBEAT_SECS, IdleEngineConfig,
    IdleInterrupt, IdleWaitOutcome, MailboxChangeKind,
    OVERSEAS_DEFAULT_MIN_HEARTBEAT_SECS, RFC2177_SAFE_MAX_HEARTBEAT_SECS,
    parse_mailbox_change, parse_server_bye, recommended_idle_heartbeat_secs,
};
pub use parser::{make_snippet, parse_rfc5322_message};
pub use session::ImapSession;

/// Default network timeout for IMAP connect/TLS handshake.
const IMAP_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// Default per-operation I/O timeout for authenticated IMAP reads and writes.
pub const DEFAULT_IMAP_IO_TIMEOUT: Duration = Duration::from_secs(30);

/// Default maximum UIDs requested per `UID FETCH` window to bound memory use
/// on large mailboxes.
pub const DEFAULT_UID_FETCH_WINDOW: u32 = 100;

/// Optional callback overriding raw RFC 5322 message parsing (e.g. for legacy
/// Chinese charset and RFC 2231 fallback decoding).
pub type RawMessageDecoder = fn(&[u8], Option<&str>) -> FetchedEnvelope;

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

#[derive(Debug)]
struct AccountSemaphoreSlot {
    semaphore: Arc<Semaphore>,
    max_permits: usize,
}

/// Per-`account_id` semaphore pool enforcing provider concurrency ceilings
/// (e.g. `<= 2` concurrent IMAP connections for QQ Mail & Tencent Exmail).
#[derive(Debug, Default)]
pub struct AccountConcurrencyLimiter {
    semaphores: Mutex<HashMap<String, AccountSemaphoreSlot>>,
}

impl AccountConcurrencyLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    async fn slot_for(
        &self,
        account_id: &str,
        max_concurrent_conns: u8,
    ) -> Arc<Semaphore> {
        let mut guard = self.semaphores.lock().await;
        let max_permits = usize::from(max_concurrent_conns.max(1));
        guard
            .entry(account_id.to_owned())
            .or_insert_with(|| AccountSemaphoreSlot {
                semaphore: Arc::new(Semaphore::new(max_permits)),
                max_permits,
            })
            .semaphore
            .clone()
    }

    /// Acquire a concurrency permit for `account_id`, creating the per-account
    /// semaphore bounded by `max_concurrent_conns` (at least 1) on first use.
    pub async fn acquire(
        &self,
        account_id: &str,
        max_concurrent_conns: u8,
    ) -> Result<OwnedSemaphorePermit, MailError> {
        let sem = self.slot_for(account_id, max_concurrent_conns).await;
        sem.acquire_owned().await.map_err(|_| {
            MailError::Transport(
                "account concurrency semaphore closed".to_owned(),
            )
        })
    }

    /// Non-blocking attempt to acquire a concurrency permit for `account_id`.
    pub async fn try_acquire(
        &self,
        account_id: &str,
        max_concurrent_conns: u8,
    ) -> Option<OwnedSemaphorePermit> {
        let sem = self.slot_for(account_id, max_concurrent_conns).await;
        sem.try_acquire_owned().ok()
    }

    /// Non-blocking check returning currently available permits for `account_id`.
    pub async fn available_permits(&self, account_id: &str) -> Option<usize> {
        self.semaphores
            .lock()
            .await
            .get(account_id)
            .map(|slot| slot.semaphore.available_permits())
    }

    /// Non-blocking check returning currently active (in-use) permits for
    /// `account_id`.
    pub async fn active_permits(&self, account_id: &str) -> usize {
        self.semaphores
            .lock()
            .await
            .get(account_id)
            .map_or(0, |slot| {
                slot.max_permits
                    .saturating_sub(slot.semaphore.available_permits())
            })
    }

    /// Return the configured concurrency ceiling for `account_id`, if created.
    pub async fn max_permits(&self, account_id: &str) -> Option<usize> {
        self.semaphores
            .lock()
            .await
            .get(account_id)
            .map(|slot| slot.max_permits)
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

/// High-level helper that acquires a per-account concurrency permit, runs
/// `CAPABILITY` + `authenticate` + optional RFC 2971 `ID` + `sync_folder` +
/// `LOGOUT` on any injected stream.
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
    sync_imap_stream_permitted(stream, profile, creds, checkpoint, raw_decoder)
        .await
}

/// Sync a single folder on an already-permitted IMAP stream.
///
/// Runs `CAPABILITY`, `authenticate`, optional RFC 2971 `ID`, `sync_folder`,
/// and `LOGOUT` after the caller acquired the [`AccountConcurrencyLimiter`]
/// permit prior to dialing TCP/TLS.
pub async fn sync_imap_stream_permitted<
    S: AsyncRead + AsyncWrite + Unpin + Send,
>(
    stream: S,
    profile: &ProviderProfile,
    creds: &ImapCredentials,
    checkpoint: &SyncCheckpoint,
    raw_decoder: Option<RawMessageDecoder>,
) -> Result<SyncBatch, MailError> {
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

/// Probe IMAP connectivity, authentication, optional RFC 2971 `ID`, and server
/// capabilities on an already-connected stream without downloading message
/// bodies.
pub async fn probe_imap_connection_stream<
    S: AsyncRead + AsyncWrite + Unpin + Send,
>(
    stream: S,
    profile: &ProviderProfile,
    creds: &ImapCredentials,
    io_timeout: Duration,
) -> Result<Vec<String>, MailError> {
    let mut session =
        ImapSession::from_stream_with_timeout(stream, io_timeout).await?;
    let _ = session.capability().await?;
    session.authenticate(creds).await?;
    if profile.requires_rfc2971_id {
        session.send_rfc2971_id(env!("CARGO_PKG_VERSION")).await?;
    }
    let _ = session.capability().await;
    let capabilities: Vec<String> =
        session.capabilities().iter().cloned().collect();
    let _ = session
        .logout_with_timeout(Duration::from_secs(2).min(io_timeout))
        .await;
    Ok(capabilities)
}
