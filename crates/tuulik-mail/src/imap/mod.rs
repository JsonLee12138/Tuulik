//! Pure-Rust asynchronous `IMAP4rev1` over TLS (`tokio-rustls` + `webpki-roots`)
//! incremental synchronization and `IDLE` (RFC 2177) engine.
//!
//! Designed to accept any [`AsyncRead`] + [`AsyncWrite`] stream so both live
//! TLS connections and deterministic in-memory/loopback Mock IMAP servers run
//! through the exact same protocol parser and sync state machine.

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
