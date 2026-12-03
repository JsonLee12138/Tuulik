//! Local IPC protocol, authentication, bounded NDJSON framing, dispatcher, and
//! cross-platform client between `tuulik-daemon` and `tuulik-app` / CLI / MCP.
//!
//! Enforces:
//! - POSIX `sun_path` length safety (`<= 96` bytes with `/tmp/tuulik-<tag>`
//!   `0700` directory fallback),
//! - `1 MiB` hard frame ceiling enforced **during reading** (anti-OOM),
//! - `0600` 32-byte random `ipc.token` generation & constant-time `AuthHello`
//!   handshake,
//! - Bounded socket read/write timeouts on client & server,
//! - Redacted `Debug` (including `IpcRequest::params`) and `zeroize` cleanup
//!   for all token/secret material.

use std::fmt;
use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use interprocess::local_socket::traits::Stream as _;
use interprocess::local_socket::{
    GenericFilePath, GenericNamespaced, Name, Stream as LocalSocketStream,
    ToFsName, ToNsName,
};
use rand_core::{OsRng, RngCore};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use tuulik_ai::{
    CancelToken, DEFAULT_PROBE_TIMEOUT, probe_ai_slot_sync_with_secret,
};
use tuulik_core::{
    AccountSummaryDto, AiEngineConfigDto, AiRoutingStatusDto, AnalysisStatsDto,
    ApprovalProposalSummaryDto, AutostartStatusDto, CategorySummaryDto,
    CleanupPlanDto, CoreError, CreateAccountRequest, CredentialKind,
    CredentialSummaryDto, DaemonStatusDto, DeleteCredentialRequest,
    DeleteCredentialResponse, DeleteRuleRequest, DeleteRuleResponseDto,
    DetectMailProviderRequest, DistillationRunSummaryDto,
    ExecuteCleanupRequest, ExecuteCleanupResponseDto, GetAnalysisStatsRequest,
    GetMessageDetailRequest, ListDistillationRunsRequest,
    ListDistillationRunsResponseDto, ListMessagesRequest,
    MarkMessageReadRequest, MarkMessageReadResponseDto,
    MarkMessageTriageRequest, MarkMessageTriageResponseDto, MessageDetailDto,
    MessageListResponseDto, MessageSearchHitDto, MessageUnsubscribeInfo,
    NotificationPolicyDto, PlanCleanupRequest, ProbeAiSlotRequest,
    ProbeAiSlotResponseDto, ProviderDetectionDto, RecordMessageBehaviorRequest,
    RecordMessageBehaviorResponseDto, RenderMessageHtmlRequest,
    RenderedMessageHtmlDto, ResolveApprovalBatchRequest,
    ResolveApprovalBatchResponseDto, RollbackDistillationRunRequest,
    RollbackDistillationRunResponseDto, RulesListResponseDto,
    RunDistillationRequest, SaveCredentialRequest, SearchMessagesRequest,
    SetAutostartEnabledRequest, TraySyncSummaryDto, TriggerAccountSyncRequest,
    TriggerSyncResponseDto, TuulikService, UnsubscribeMethod,
    UnsubscribeSenderRequest, UnsubscribeSenderResponseDto, UnsubscribeStatus,
    write_atomic_private,
};
use tuulik_mail::{
    ProviderRegistry, RustlsUnsubscribeTransport, ServerOverrides,
    TokioDnsResolver, execute_rfc8058_unsubscribe,
};
use zeroize::{Zeroize, Zeroizing};

use crate::distill_scheduler::DistillSchedulerHandle;

use crate::lock::ensure_private_dir;
use crate::platform::{DesktopEnv, DesktopOs};
use crate::sync_runner::{
    AccountSyncExecutor, LiveImapSyncExecutor, run_account_sync,
};
use crate::sync_supervisor::{
    DEFAULT_MANUAL_SYNC_TIMEOUT, SyncSupervisorHandle,
};
use crate::tray::{
    summarize_persisted_accounts, summarize_supervisor_snapshot,
};

/// Safe Unix domain socket path byte cap below POSIX `sun_path` 104/108 limit.
pub const MAX_SOCKET_PATH_BYTES: usize = 96;

/// Maximum NDJSON frame length (`1 MiB`).
pub const MAX_IPC_FRAME_BYTES: usize = 1 << 20;

/// Current local IPC protocol version.
pub const IPC_PROTOCOL_VERSION: u32 = 1;

/// Filename for the `0600` 32-byte random IPC bearer token inside `data_dir`.
pub const IPC_TOKEN_FILE_NAME: &str = "ipc.token";

/// Filename for the preferred Unix domain socket inside `data_dir`.
pub const DAEMON_SOCKET_FILE_NAME: &str = "daemon.sock";

/// Default bounded client read/write timeout for normal RPC calls.
pub const DEFAULT_IPC_IO_TIMEOUT: Duration = Duration::from_secs(10);

/// Short bounded timeout used when signaling graceful daemon shutdown during
/// desktop tray quit so a hung daemon can never freeze GUI exit.
pub const DEFAULT_SHUTDOWN_IO_TIMEOUT: Duration = Duration::from_millis(1200);

/// Errors emitted by local IPC transport, locking, auth, framing, or dispatch.
#[derive(Debug, Error)]
pub enum IpcError {
    #[error("IPC frame exceeds {MAX_IPC_FRAME_BYTES} bytes")]
    FrameTooLarge,

    #[error("IPC authentication failed")]
    Unauthorized,

    #[error("another tuulik-daemon instance is already running (lock: {})", lock_path.display())]
    AlreadyRunning { lock_path: PathBuf },

    #[error("unknown IPC method `{0}`")]
    UnknownMethod(String),

    #[error("invalid IPC parameters: {0}")]
    InvalidParams(String),

    #[error("IPC frame contains invalid UTF-8")]
    InvalidUtf8,

    #[error("IPC protocol error: {0}")]
    Protocol(String),

    #[error("daemon returned error: {0}")]
    Remote(String),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("core service error: {0}")]
    Core(#[from] CoreError),
}

/// Resolved local IPC transport endpoint across macOS, Linux, and Windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IpcEndpoint {
    UnixSocket(PathBuf),
    WindowsNamedPipe(String),
}

impl IpcEndpoint {
    /// Resolve the local IPC endpoint for `env`, enforcing
    /// [`MAX_SOCKET_PATH_BYTES`] on Unix systems and sanitizing untrusted
    /// username values against path traversal.
    pub fn resolve(env: &DesktopEnv) -> Self {
        if let Some(dir) = env.app_data_dir() {
            return Self::resolve_for_data_dir(
                env.os,
                &dir,
                env.username.as_deref(),
            );
        }
        let user_tag = sanitize_scoped_tag(env.username.as_deref(), None);
        match env.os {
            DesktopOs::Windows => Self::WindowsNamedPipe(format!(
                r"\\.\pipe\tuulik-daemon-{user_tag}"
            )),
            DesktopOs::MacOs | DesktopOs::Linux => Self::UnixSocket(
                PathBuf::from(format!("/tmp/tuulik-{user_tag}/d.sock")),
            ),
        }
    }

    /// Resolve the local IPC endpoint bound to a specific `data_dir`.
    ///
    /// On Unix, prefers `<data_dir>/daemon.sock` whenever its byte length is
    /// `<= MAX_SOCKET_PATH_BYTES`; otherwise falls back to a sanitized
    /// `/tmp/tuulik-<tag>/d.sock` whose parent directory is owned/chmod `0700`.
    pub fn resolve_for_data_dir(
        os: DesktopOs,
        data_dir: &Path,
        username: Option<&str>,
    ) -> Self {
        let scoped_tag = sanitize_scoped_tag(username, Some(data_dir));
        match os {
            DesktopOs::Windows => Self::WindowsNamedPipe(format!(
                r"\\.\pipe\tuulik-daemon-{scoped_tag}"
            )),
            DesktopOs::MacOs | DesktopOs::Linux => {
                let preferred = data_dir.join(DAEMON_SOCKET_FILE_NAME);
                if preferred.as_os_str().len() <= MAX_SOCKET_PATH_BYTES {
                    Self::UnixSocket(preferred)
                } else {
                    Self::UnixSocket(PathBuf::from(format!(
                        "/tmp/tuulik-{scoped_tag}/d.sock"
                    )))
                }
            }
        }
    }

    /// Convert this endpoint into an `interprocess` socket [`Name`].
    pub(crate) fn to_socket_name(&self) -> Result<Name<'_>, IpcError> {
        match self {
            Self::UnixSocket(path) => {
                if path.as_os_str().len() > MAX_SOCKET_PATH_BYTES {
                    return Err(IpcError::Protocol(format!(
                        "unix socket path exceeds {MAX_SOCKET_PATH_BYTES} bytes: {}",
                        path.display()
                    )));
                }
                path.as_path()
                    .to_fs_name::<GenericFilePath>()
                    .map_err(IpcError::from)
            }
            Self::WindowsNamedPipe(pipe) => {
                let bare = pipe.strip_prefix(r"\\.\pipe\").unwrap_or(pipe);
                bare.to_ns_name::<GenericNamespaced>()
                    .map_err(IpcError::from)
            }
        }
    }
}

/// Sanitize an OS username and optional `data_dir` into a short, path-safe
/// ASCII token (`[a-zA-Z0-9_-]`) plus an FNV-1a hash so fallback paths never
/// contain `/`, `..`, or exceed [`MAX_SOCKET_PATH_BYTES`].
fn sanitize_scoped_tag(
    username: Option<&str>,
    data_dir: Option<&Path>,
) -> String {
    let raw = username.unwrap_or("user");
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in raw.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    if let Some(dir) = data_dir {
        hash ^= u64::from(b'|');
        hash = hash.wrapping_mul(0x0100_0000_01b3);
        for byte in dir.as_os_str().as_encoded_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    let prefix: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(12)
        .collect();
    if prefix.is_empty() {
        format!("u-{hash:012x}")
    } else {
        format!("{prefix}-{hash:012x}")
    }
}

/// Generate a fresh 32-byte cryptographically random IPC token and atomically
/// write it to `<data_dir>/ipc.token` with strict `0600` Unix permissions.
pub fn generate_and_write_ipc_token(
    data_dir: &Path,
) -> Result<Zeroizing<String>, IpcError> {
    ensure_private_dir(data_dir, None)?;
    let mut raw = Zeroizing::new([0_u8; 32]);
    OsRng.fill_bytes(raw.as_mut());

    let mut hex = Zeroizing::new(String::with_capacity(64));
    for byte in raw.as_ref() {
        use std::fmt::Write as _;
        let _ = write!(&mut *hex, "{byte:02x}");
    }

    let token_path = data_dir.join(IPC_TOKEN_FILE_NAME);
    write_atomic_private(&token_path, hex.as_bytes())?;
    Ok(hex)
}

/// Read the IPC bearer token from `<data_dir>/ipc.token`.
pub fn read_ipc_token(data_dir: &Path) -> Result<Zeroizing<String>, IpcError> {
    let token_path = data_dir.join(IPC_TOKEN_FILE_NAME);
    let raw = Zeroizing::new(fs::read_to_string(&token_path)?);
    let trimmed = Zeroizing::new(raw.trim().to_owned());
    if trimmed.is_empty() {
        return Err(IpcError::Unauthorized);
    }
    Ok(trimmed)
}

/// First-frame authentication handshake payload.
///
/// Manual [`fmt::Debug`] redacts `token` and [`Drop`] zeroizes it in memory.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcAuthHello {
    pub token: String,
    pub client_kind: String,
    pub protocol_version: u32,
}

impl Drop for IpcAuthHello {
    fn drop(&mut self) {
        self.token.zeroize();
    }
}

impl fmt::Debug for IpcAuthHello {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IpcAuthHello")
            .field("token", &"[REDACTED]")
            .field("client_kind", &self.client_kind)
            .field("protocol_version", &self.protocol_version)
            .finish()
    }
}

/// Server acknowledgement frame for [`IpcAuthHello`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcAuthAck {
    pub ok: bool,
    pub protocol_version: u32,
    pub error: Option<String>,
}

/// Client-to-daemon NDJSON request frame.
///
/// Manual [`fmt::Debug`] redacts `params` so sensitive payloads such as
/// `save_credential` secrets can never leak via debug formatting or logs.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcRequest {
    pub req_id: u64,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

impl fmt::Debug for IpcRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IpcRequest")
            .field("req_id", &self.req_id)
            .field("method", &self.method)
            .field("params", &"[REDACTED]")
            .finish()
    }
}

/// Daemon-to-client NDJSON response frame.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcResponse {
    pub req_id: u64,
    pub ok: bool,
    pub result: Option<Value>,
    pub error: Option<String>,
}

/// Read a single NDJSON line with a strict upper bound enforced **during
/// reading** so oversized frames are rejected before allocating > `max_bytes`.
pub fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<Option<Zeroizing<String>>, IpcError> {
    let mut raw = Zeroizing::new(Vec::new());
    let limit = (max_bytes.saturating_add(1)) as u64;
    let bytes_read = reader.by_ref().take(limit).read_until(b'\n', &mut raw)?;
    if bytes_read == 0 {
        return Ok(None);
    }

    let had_newline = raw.last() == Some(&b'\n');
    if had_newline {
        raw.pop();
        if raw.last() == Some(&b'\r') {
            raw.pop();
        }
    }

    if raw.len() > max_bytes || (!had_newline && bytes_read > max_bytes) {
        return Err(IpcError::FrameTooLarge);
    }

    let mut owned = Vec::new();
    std::mem::swap(&mut *raw, &mut owned);
    String::from_utf8(owned)
        .map(|s| Some(Zeroizing::new(s)))
        .map_err(|err| {
            drop(Zeroizing::new(err.into_bytes()));
            IpcError::InvalidUtf8
        })
}

/// Serialize `payload` to a single bounded NDJSON line and flush `writer`.
pub fn write_bounded_line<W: Write, T: Serialize>(
    writer: &mut W,
    payload: &T,
) -> Result<(), IpcError> {
    let bytes = Zeroizing::new(serde_json::to_vec(payload)?);
    if bytes.len() > MAX_IPC_FRAME_BYTES {
        return Err(IpcError::FrameTooLarge);
    }
    writer.write_all(&bytes)?;
    writer.write_all(b"\n")?;
    writer.flush()?;
    Ok(())
}

/// Apply read and write timeouts to a local socket stream, ignoring
/// `ErrorKind::Unsupported` on platforms/backends that do not support them.
pub(crate) fn apply_stream_timeouts(
    stream: &LocalSocketStream,
    timeout: Option<Duration>,
) -> Result<(), IpcError> {
    match stream.set_recv_timeout(timeout) {
        Ok(()) => {}
        Err(err) if err.kind() == ErrorKind::Unsupported => {}
        Err(err) => return Err(IpcError::Io(err)),
    }
    match stream.set_send_timeout(timeout) {
        Ok(()) => {}
        Err(err) if err.kind() == ErrorKind::Unsupported => {}
        Err(err) => return Err(IpcError::Io(err)),
    }
    Ok(())
}

type ShutdownHook = Arc<dyn Fn() + Send + Sync>;

/// Authenticated RPC dispatcher fronting [`TuulikService`].
/// Pluggable executor running RFC 8058 One-Click HTTP POST requests or
/// `mailto:` / `unsupported` classification.
pub trait UnsubscribeExecutor: Send + Sync + fmt::Debug {
    fn unsubscribe(
        &self,
        info: &MessageUnsubscribeInfo,
    ) -> UnsubscribeSenderResponseDto;
}

/// Production RFC 8058 unsubscribe executor backed by [`TokioDnsResolver`] and
/// [`RustlsUnsubscribeTransport`].
#[derive(Clone, Copy, Debug, Default)]
pub struct LiveRfc8058UnsubscribeExecutor;

impl UnsubscribeExecutor for LiveRfc8058UnsubscribeExecutor {
    fn unsubscribe(
        &self,
        info: &MessageUnsubscribeInfo,
    ) -> UnsubscribeSenderResponseDto {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return UnsubscribeSenderResponseDto {
                status: UnsubscribeStatus::Failed,
                method: UnsubscribeMethod::Rfc8058OneClick,
                target: None,
                message: "failed initializing async HTTP runtime".to_owned(),
            };
        };
        let resolver = TokioDnsResolver;
        let transport = RustlsUnsubscribeTransport;
        rt.block_on(execute_rfc8058_unsubscribe(
            info.list_unsubscribe.as_deref(),
            info.list_unsub_post.as_deref(),
            &resolver,
            &transport,
        ))
    }
}

pub struct IpcDispatcher {
    service: Arc<TuulikService>,
    expected_token: Zeroizing<String>,
    shutdown_hook: Option<ShutdownHook>,
    sync_executor: Arc<dyn AccountSyncExecutor>,
    supervisor: Option<SyncSupervisorHandle>,
    distill_scheduler: Option<DistillSchedulerHandle>,
    unsubscribe_executor: Arc<dyn UnsubscribeExecutor>,
}

impl fmt::Debug for IpcDispatcher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IpcDispatcher")
            .field("expected_token", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl IpcDispatcher {
    pub fn new(
        service: Arc<TuulikService>,
        expected_token: impl Into<String>,
    ) -> Self {
        Self {
            service,
            expected_token: Zeroizing::new(expected_token.into()),
            shutdown_hook: None,
            sync_executor: Arc::new(LiveImapSyncExecutor::new()),
            supervisor: None,
            distill_scheduler: None,
            unsubscribe_executor: Arc::new(LiveRfc8058UnsubscribeExecutor),
        }
    }

    /// Construct a dispatcher wired with a daemon shutdown callback for
    /// `system.shutdown`.
    pub fn with_shutdown_hook(
        service: Arc<TuulikService>,
        expected_token: impl Into<String>,
        shutdown_hook: ShutdownHook,
    ) -> Self {
        Self {
            service,
            expected_token: Zeroizing::new(expected_token.into()),
            shutdown_hook: Some(shutdown_hook),
            sync_executor: Arc::new(LiveImapSyncExecutor::new()),
            supervisor: None,
            distill_scheduler: None,
            unsubscribe_executor: Arc::new(LiveRfc8058UnsubscribeExecutor),
        }
    }

    /// Override the account sync executor (used for deterministic IPC sync
    /// tests).
    #[must_use]
    pub fn with_sync_executor(
        mut self,
        executor: Arc<dyn AccountSyncExecutor>,
    ) -> Self {
        self.sync_executor = executor;
        self
    }

    /// Attach an active [`SyncSupervisorHandle`] so IPC reflects live IDLE
    /// status summaries, spawns workers for newly added accounts, and forwards
    /// manual sync triggers cleanly.
    #[must_use]
    pub fn with_supervisor(mut self, supervisor: SyncSupervisorHandle) -> Self {
        self.supervisor = Some(supervisor);
        self
    }

    /// Attach a [`DistillSchedulerHandle`] to serialize manual
    /// `run_distillation` calls with periodic background passes.
    #[must_use]
    pub fn with_distill_scheduler(
        mut self,
        scheduler: DistillSchedulerHandle,
    ) -> Self {
        self.distill_scheduler = Some(scheduler);
        self
    }

    /// Override the [`UnsubscribeExecutor`] used by `unsubscribe_sender` (for
    /// loopback/unit IPC tests).
    #[must_use]
    pub fn with_unsubscribe_executor(
        mut self,
        executor: Arc<dyn UnsubscribeExecutor>,
    ) -> Self {
        self.unsubscribe_executor = executor;
        self
    }

    /// Validate a client handshake frame using constant-time byte comparison.
    ///
    /// Fails closed whenever the server's configured `expected_token` is empty
    /// or the client supplies an empty/mismatched token or protocol version.
    pub fn authenticate(&self, hello: &IpcAuthHello) -> Result<(), IpcError> {
        if self.expected_token.is_empty()
            || hello.token.is_empty()
            || hello.protocol_version != IPC_PROTOCOL_VERSION
        {
            return Err(IpcError::Unauthorized);
        }
        if !constant_time_eq(
            hello.token.as_bytes(),
            self.expected_token.as_bytes(),
        ) {
            return Err(IpcError::Unauthorized);
        }
        Ok(())
    }

    /// Dispatch a single NDJSON request line to [`TuulikService`].
    pub fn dispatch_line(&self, line: &str) -> Result<IpcResponse, IpcError> {
        if line.len() > MAX_IPC_FRAME_BYTES {
            return Err(IpcError::FrameTooLarge);
        }
        let req: IpcRequest = serde_json::from_str(line)?;
        self.dispatch(req)
    }

    /// Dispatch a parsed [`IpcRequest`] by value so `req.params` is consumed
    /// directly without cloning plaintext credential fields.
    pub fn dispatch(&self, req: IpcRequest) -> Result<IpcResponse, IpcError> {
        let req_id = req.req_id;
        let params = req.params;
        let value = match req.method.as_str() {
            "system.ping" => serde_json::json!({
                "ok": true,
                "protocolVersion": IPC_PROTOCOL_VERSION,
            }),
            "system.shutdown" => {
                if let Some(hook) = &self.shutdown_hook {
                    hook();
                }
                serde_json::json!({ "shuttingDown": true })
            }
            "get_daemon_status" | "system.status" => {
                let mut status = self.service.get_daemon_status()?;
                if let Some(rss) = sample_current_process_rss_bytes() {
                    status.rss_bytes = rss;
                }
                serde_json::to_value(status)?
            }
            "get_autostart_status" | "system.autostart_status" => {
                serde_json::to_value(self.service.get_autostart_status()?)?
            }
            "set_autostart_enabled" | "system.set_autostart" => {
                let payload: SetAutostartEnabledRequest =
                    serde_json::from_value(params).map_err(|err| {
                        IpcError::InvalidParams(err.to_string())
                    })?;
                serde_json::to_value(
                    self.service.set_autostart_enabled(payload.enabled)?,
                )?
            }
            "get_tray_summary" | "system.tray_summary" => {
                let summary = if let Some(sup) = &self.supervisor {
                    let snap = sup.snapshot();
                    if snap.total_accounts > 0 {
                        summarize_supervisor_snapshot(&snap)
                    } else {
                        let accounts = self.service.list_accounts()?;
                        summarize_persisted_accounts(&accounts)
                    }
                } else {
                    let accounts = self.service.list_accounts()?;
                    summarize_persisted_accounts(&accounts)
                };
                serde_json::to_value(summary)?
            }
            "list_accounts" | "account.list" => {
                serde_json::to_value(self.service.list_accounts()?)?
            }
            "list_categories" | "triage.list_categories" => {
                serde_json::to_value(self.service.list_categories()?)?
            }
            "list_pending_approvals" | "approval.list_pending" => {
                serde_json::to_value(self.service.list_pending_approvals()?)?
            }
            "get_ai_routing_status" | "ai.routing_status" => {
                serde_json::to_value(self.service.get_ai_routing_status()?)?
            }
            "list_credentials" | "credential.list" | "credential.list_refs" => {
                serde_json::to_value(self.service.list_credentials()?)?
            }
            "save_credential" | "credential.set" => {
                let payload: SaveCredentialRequest =
                    serde_json::from_value(params).map_err(|err| {
                        IpcError::InvalidParams(err.to_string())
                    })?;
                let summary = self.service.save_credential(&payload)?;
                if matches!(
                    summary.kind,
                    CredentialKind::MailOauthToken
                        | CredentialKind::MailPassword
                ) && let Some(sup) = &self.supervisor
                {
                    sup.notify_reauthorized(&summary.id);
                }
                serde_json::to_value(summary)?
            }
            "delete_credential" | "credential.delete" => {
                let payload: DeleteCredentialRequest =
                    serde_json::from_value(params).map_err(|err| {
                        IpcError::InvalidParams(err.to_string())
                    })?;
                serde_json::to_value(
                    self.service.delete_credential(&payload.id)?,
                )?
            }
            "credential.exists" => {
                let payload: DeleteCredentialRequest =
                    serde_json::from_value(params).map_err(|err| {
                        IpcError::InvalidParams(err.to_string())
                    })?;
                serde_json::json!({
                    "exists": self.service.credential_exists(&payload.id)?,
                })
            }
            "detect_mail_provider" | "account.detect_provider" => {
                let payload: DetectMailProviderRequest =
                    serde_json::from_value(params).map_err(|err| {
                        IpcError::InvalidParams(err.to_string())
                    })?;
                let detected =
                    ProviderRegistry::detect_provider_dto(&payload.email)
                        .map_err(|err| {
                            IpcError::InvalidParams(err.to_string())
                        })?;
                serde_json::to_value(detected)?
            }
            "create_account" | "account.add" => {
                let payload: CreateAccountRequest =
                    serde_json::from_value(params).map_err(|err| {
                        IpcError::InvalidParams(err.to_string())
                    })?;
                let overrides = ServerOverrides {
                    provider_id: payload.provider_id.clone(),
                    imap_host: payload.imap_host.clone(),
                    imap_port: payload.imap_port,
                    smtp_host: payload.smtp_host.clone(),
                    smtp_port: payload.smtp_port,
                    auth_mode: Some(payload.auth_mode),
                };
                let resolved =
                    ProviderRegistry::detect_provider_dto_with_hooks(
                        &payload.email,
                        &[],
                        &[],
                        Some(&overrides),
                    )
                    .map_err(|err| IpcError::InvalidParams(err.to_string()))?;
                let summary = self
                    .service
                    .create_account_with_secret(&payload, &resolved)?;
                if let Some(sup) = &self.supervisor
                    && let Ok(records) = self
                        .service
                        .list_account_sync_records(Some(&summary.id))
                {
                    for rec in records {
                        sup.ensure_account_worker(rec);
                    }
                }
                serde_json::to_value(summary)?
            }
            "trigger_account_sync" | "account.sync_now" => {
                let payload: TriggerAccountSyncRequest = if params.is_null() {
                    TriggerAccountSyncRequest::default()
                } else {
                    serde_json::from_value(params).map_err(|err| {
                        IpcError::InvalidParams(err.to_string())
                    })?
                };
                let outcome = if let Some(sup) = &self.supervisor {
                    sup.request_sync_blocking(
                        payload.account_id.as_deref(),
                        DEFAULT_MANUAL_SYNC_TIMEOUT,
                    )?
                } else {
                    run_account_sync(
                        &self.service,
                        self.sync_executor.as_ref(),
                        payload.account_id.as_deref(),
                    )?
                };
                serde_json::to_value(outcome)?
            }
            "list_messages" | "mail.list_unified" => {
                let payload: ListMessagesRequest = if params.is_null() {
                    ListMessagesRequest::default()
                } else {
                    serde_json::from_value(params).map_err(|err| {
                        IpcError::InvalidParams(err.to_string())
                    })?
                };
                serde_json::to_value(self.service.list_messages(&payload)?)?
            }
            "search_messages" | "mail.search_fts" => {
                let payload: SearchMessagesRequest =
                    serde_json::from_value(params).map_err(|err| {
                        IpcError::InvalidParams(err.to_string())
                    })?;
                serde_json::to_value(
                    self.service.search_messages_filtered(&payload)?,
                )?
            }
            "get_message_detail" | "mail.get_message" => {
                let payload: GetMessageDetailRequest =
                    serde_json::from_value(params).map_err(|err| {
                        IpcError::InvalidParams(err.to_string())
                    })?;
                serde_json::to_value(
                    self.service.get_message_detail(&payload.message_id)?,
                )?
            }
            "mark_message_read" | "mail.mark_read" => {
                let payload: MarkMessageReadRequest =
                    serde_json::from_value(params).map_err(|err| {
                        IpcError::InvalidParams(err.to_string())
                    })?;
                serde_json::to_value(
                    self.service.mark_message_read(
                        &payload.message_id,
                        payload.is_read,
                    )?,
                )?
            }
            "render_message_html" | "mail.render_html" => {
                let payload: RenderMessageHtmlRequest =
                    serde_json::from_value(params).map_err(|err| {
                        IpcError::InvalidParams(err.to_string())
                    })?;
                serde_json::to_value(self.service.render_message_html(
                    &payload.message_id,
                    payload.allow_remote_images,
                )?)?
            }
            "get_ai_config" | "ai.get_config" => {
                serde_json::to_value(self.service.get_ai_config()?)?
            }
            "save_ai_config" | "ai.save_config" => {
                let payload: AiEngineConfigDto = serde_json::from_value(params)
                    .map_err(|err| IpcError::InvalidParams(err.to_string()))?;
                serde_json::to_value(self.service.save_ai_config(&payload)?)?
            }
            "probe_ai_slot" | "ai.probe_slot" | "ai.probe_and_benchmark" => {
                let payload: ProbeAiSlotRequest =
                    serde_json::from_value(params).map_err(|err| {
                        IpcError::InvalidParams(err.to_string())
                    })?;
                let config = self.service.get_ai_config()?;
                let cred_id = match payload.slot {
                    tuulik_core::AiSlotKind::Decision => {
                        config.decision_slot.credential_id.as_deref()
                    }
                    tuulik_core::AiSlotKind::Generative => {
                        config.generative_slot.credential_id.as_deref()
                    }
                };
                let secret_res =
                    match cred_id.map(str::trim).filter(|s| !s.is_empty()) {
                        Some(id) => self.service.get_ai_credential_secret(id),
                        None => Ok(None),
                    };
                let result = match secret_res {
                    Ok(secret) => probe_ai_slot_sync_with_secret(
                        &config,
                        secret,
                        &payload,
                        &CancelToken::new(),
                        DEFAULT_PROBE_TIMEOUT,
                    ),
                    Err(err) => {
                        let provider = match payload.slot {
                            tuulik_core::AiSlotKind::Decision => config
                                .decision_slot
                                .provider
                                .as_str()
                                .to_owned(),
                            tuulik_core::AiSlotKind::Generative => config
                                .generative_slot
                                .provider
                                .as_str()
                                .to_owned(),
                        };
                        let model = payload
                            .model_override
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map_or_else(
                                || match payload.slot {
                                    tuulik_core::AiSlotKind::Decision => {
                                        config.decision_slot.model.clone()
                                    }
                                    tuulik_core::AiSlotKind::Generative => {
                                        config.generative_slot.model.clone()
                                    }
                                },
                                str::to_owned,
                            );
                        ProbeAiSlotResponseDto {
                            ok: false,
                            slot: payload.slot,
                            provider,
                            model,
                            latency_ms: 0,
                            message: err.to_string(),
                            available_models: Vec::new(),
                        }
                    }
                };
                serde_json::to_value(result)?
            }
            "list_rules" | "triage.list_rules" => {
                serde_json::to_value(self.service.list_rules()?)?
            }
            "mark_message_triage" | "triage.mark_message" => {
                let payload: MarkMessageTriageRequest =
                    serde_json::from_value(params).map_err(|err| {
                        IpcError::InvalidParams(err.to_string())
                    })?;
                serde_json::to_value(
                    self.service.mark_message_triage(&payload)?,
                )?
            }
            "delete_rule" | "triage.delete_rule" => {
                let payload: DeleteRuleRequest = serde_json::from_value(params)
                    .map_err(|err| IpcError::InvalidParams(err.to_string()))?;
                serde_json::to_value(
                    self.service.delete_rule(&payload.rule_id)?,
                )?
            }
            "get_notification_policy" | "bell.get_policy" => {
                serde_json::to_value(self.service.get_notification_policy()?)?
            }
            "save_notification_policy" | "bell.save_policy" => {
                let payload: NotificationPolicyDto =
                    serde_json::from_value(params).map_err(|err| {
                        IpcError::InvalidParams(err.to_string())
                    })?;
                serde_json::to_value(
                    self.service.save_notification_policy(&payload)?,
                )?
            }
            "record_message_behavior" | "analytics.record_behavior" => {
                let req: RecordMessageBehaviorRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(
                    self.service.record_message_behavior(&req)?,
                )?
            }
            "get_analysis_stats" | "analytics.get_stats" => {
                let req: GetAnalysisStatsRequest =
                    parse_ipc_optional_params(params)?;
                serde_json::to_value(
                    self.service.get_analysis_stats(req.window_days)?,
                )?
            }
            "list_distillation_runs" | "distillation.list_runs" => {
                let req: ListDistillationRunsRequest =
                    parse_ipc_optional_params(params)?;
                serde_json::to_value(
                    self.service.list_distillation_runs(req.limit)?,
                )?
            }
            "run_distillation" | "distillation.run" => {
                let req: RunDistillationRequest = parse_ipc_params(params)?;
                let summary = if let Some(sched) = &self.distill_scheduler {
                    sched.run_now_blocking(req.tier)?
                } else {
                    self.service.run_distillation(req.tier)?
                };
                serde_json::to_value(summary)?
            }
            "rollback_distillation_run" | "distillation.rollback" => {
                let req: RollbackDistillationRunRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(
                    self.service.rollback_distillation_run(&req.run_id)?,
                )?
            }
            "plan_cleanup" | "cleanup.plan" => {
                let req: PlanCleanupRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.service.plan_cleanup(&req)?)?
            }
            "execute_cleanup" | "cleanup.execute" => {
                let req: ExecuteCleanupRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.service.execute_cleanup(&req)?)?
            }
            "resolve_approval_batch" | "approval.resolve_batch" => {
                let req: ResolveApprovalBatchRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(
                    self.service.resolve_approval_batch(&req)?,
                )?
            }
            "unsubscribe_sender" | "cleanup.unsubscribe" => {
                let req: UnsubscribeSenderRequest = parse_ipc_params(params)?;
                let info = self
                    .service
                    .get_message_unsubscribe_info(&req.message_id)?
                    .ok_or_else(|| {
                        CoreError::NotFound(format!(
                            "message `{}`",
                            req.message_id
                        ))
                    })?;
                let resp = self.unsubscribe_executor.unsubscribe(&info);
                let _ = self.service.record_unsubscribe_audit(
                    &info.message_id,
                    &resp,
                    "gui_user",
                )?;
                serde_json::to_value(resp)?
            }
            other => return Err(IpcError::UnknownMethod(other.to_owned())),
        };

        Ok(IpcResponse {
            req_id,
            ok: true,
            result: Some(value),
            error: None,
        })
    }
}

/// Authenticated blocking client for communicating with `tuulik-daemon` over
/// Local IPC (Unix domain socket or Windows Named Pipe).
pub struct IpcClient {
    reader: BufReader<LocalSocketStream>,
    next_req_id: u64,
}

impl fmt::Debug for IpcClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IpcClient")
            .field("next_req_id", &self.next_req_id)
            .finish_non_exhaustive()
    }
}

impl IpcClient {
    /// Connect to `endpoint` with [`DEFAULT_IPC_IO_TIMEOUT`] and authenticate
    /// using the token stored in `<data_dir>/ipc.token`.
    pub fn connect_from_data_dir(
        endpoint: &IpcEndpoint,
        data_dir: &Path,
        client_kind: &str,
    ) -> Result<Self, IpcError> {
        Self::connect_from_data_dir_timeout(
            endpoint,
            data_dir,
            client_kind,
            Some(DEFAULT_IPC_IO_TIMEOUT),
        )
    }

    /// Connect to `endpoint` with a custom I/O timeout and authenticate using
    /// `<data_dir>/ipc.token`.
    pub fn connect_from_data_dir_timeout(
        endpoint: &IpcEndpoint,
        data_dir: &Path,
        client_kind: &str,
        io_timeout: Option<Duration>,
    ) -> Result<Self, IpcError> {
        let token = read_ipc_token(data_dir)?;
        Self::connect_with_token_timeout(
            endpoint,
            token.as_str(),
            client_kind,
            io_timeout,
        )
    }

    /// Connect to `endpoint` with [`DEFAULT_IPC_IO_TIMEOUT`] and complete the
    /// `AuthHello` handshake using `token`.
    pub fn connect_with_token(
        endpoint: &IpcEndpoint,
        token: &str,
        client_kind: &str,
    ) -> Result<Self, IpcError> {
        Self::connect_with_token_timeout(
            endpoint,
            token,
            client_kind,
            Some(DEFAULT_IPC_IO_TIMEOUT),
        )
    }

    /// Connect to `endpoint` with a custom I/O timeout and complete the
    /// `AuthHello` handshake using `token`.
    pub fn connect_with_token_timeout(
        endpoint: &IpcEndpoint,
        token: &str,
        client_kind: &str,
        io_timeout: Option<Duration>,
    ) -> Result<Self, IpcError> {
        let name = endpoint.to_socket_name()?;
        let stream = LocalSocketStream::connect(name)?;
        apply_stream_timeouts(&stream, io_timeout)?;
        let mut reader = BufReader::new(stream);

        let hello = IpcAuthHello {
            token: token.to_owned(),
            client_kind: client_kind.to_owned(),
            protocol_version: IPC_PROTOCOL_VERSION,
        };
        write_bounded_line(reader.get_mut(), &hello)?;

        let Some(ack_line) =
            read_bounded_line(&mut reader, MAX_IPC_FRAME_BYTES)?
        else {
            return Err(IpcError::Unauthorized);
        };
        let ack: IpcAuthAck = serde_json::from_str(&ack_line)?;
        if !ack.ok {
            return Err(IpcError::Unauthorized);
        }

        Ok(Self {
            reader,
            next_req_id: 1,
        })
    }

    /// Adjust the read and write timeouts on this connected IPC client.
    pub fn set_io_timeout(
        &self,
        timeout: Option<Duration>,
    ) -> Result<(), IpcError> {
        apply_stream_timeouts(self.reader.get_ref(), timeout)
    }

    /// Send a raw authenticated RPC request and return the parsed [`IpcResponse`].
    pub fn call_raw(
        &mut self,
        method: &str,
        params: Value,
    ) -> Result<IpcResponse, IpcError> {
        let req_id = self.next_req_id;
        self.next_req_id = self.next_req_id.saturating_add(1);
        let req = IpcRequest {
            req_id,
            method: method.to_owned(),
            params,
        };
        write_bounded_line(self.reader.get_mut(), &req)?;

        let Some(line) =
            read_bounded_line(&mut self.reader, MAX_IPC_FRAME_BYTES)?
        else {
            return Err(IpcError::Protocol(
                "daemon closed IPC connection before responding".to_owned(),
            ));
        };
        let resp: IpcResponse = serde_json::from_str(&line)?;
        if resp.req_id != req_id {
            return Err(IpcError::Protocol(format!(
                "mismatched req_id: expected {req_id}, got {}",
                resp.req_id
            )));
        }
        Ok(resp)
    }

    /// Invoke an RPC method and deserialize its `result` payload.
    pub fn call<T: DeserializeOwned>(
        &mut self,
        method: &str,
        params: Value,
    ) -> Result<T, IpcError> {
        let resp = self.call_raw(method, params)?;
        if !resp.ok {
            return Err(IpcError::Remote(
                resp.error
                    .unwrap_or_else(|| "unknown daemon error".to_owned()),
            ));
        }
        let value = resp.result.unwrap_or(Value::Null);
        serde_json::from_value(value).map_err(IpcError::from)
    }

    pub fn ping(&mut self) -> Result<(), IpcError> {
        let _: Value = self.call("system.ping", Value::Null)?;
        Ok(())
    }

    pub fn shutdown(&mut self) -> Result<(), IpcError> {
        self.shutdown_with_timeout(DEFAULT_SHUTDOWN_IO_TIMEOUT)
    }

    /// Request graceful daemon shutdown using a short bounded I/O timeout.
    pub fn shutdown_with_timeout(
        &mut self,
        timeout: Duration,
    ) -> Result<(), IpcError> {
        self.set_io_timeout(Some(timeout))?;
        let _: Value = self.call("system.shutdown", Value::Null)?;
        Ok(())
    }

    pub fn get_daemon_status(&mut self) -> Result<DaemonStatusDto, IpcError> {
        self.call("system.status", Value::Null)
    }

    pub fn get_autostart_status(
        &mut self,
    ) -> Result<AutostartStatusDto, IpcError> {
        self.call("get_autostart_status", Value::Null)
    }

    pub fn set_autostart_enabled(
        &mut self,
        enabled: bool,
    ) -> Result<AutostartStatusDto, IpcError> {
        let params =
            serde_json::to_value(SetAutostartEnabledRequest { enabled })?;
        self.call("set_autostart_enabled", params)
    }

    pub fn get_tray_summary(&mut self) -> Result<TraySyncSummaryDto, IpcError> {
        self.call("get_tray_summary", Value::Null)
    }

    pub fn list_accounts(
        &mut self,
    ) -> Result<Vec<AccountSummaryDto>, IpcError> {
        self.call("account.list", Value::Null)
    }

    pub fn list_categories(
        &mut self,
    ) -> Result<Vec<CategorySummaryDto>, IpcError> {
        self.call("triage.list_categories", Value::Null)
    }

    pub fn list_pending_approvals(
        &mut self,
    ) -> Result<Vec<ApprovalProposalSummaryDto>, IpcError> {
        self.call("approval.list_pending", Value::Null)
    }

    pub fn get_ai_routing_status(
        &mut self,
    ) -> Result<AiRoutingStatusDto, IpcError> {
        self.call("ai.routing_status", Value::Null)
    }

    pub fn list_credentials(
        &mut self,
    ) -> Result<Vec<CredentialSummaryDto>, IpcError> {
        self.call("list_credentials", Value::Null)
    }

    pub fn save_credential(
        &mut self,
        req: &SaveCredentialRequest,
    ) -> Result<CredentialSummaryDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("save_credential", params)
    }

    pub fn delete_credential(
        &mut self,
        id: &str,
    ) -> Result<DeleteCredentialResponse, IpcError> {
        let params = serde_json::to_value(DeleteCredentialRequest {
            id: id.to_owned(),
        })?;
        self.call("delete_credential", params)
    }

    pub fn detect_mail_provider(
        &mut self,
        email: &str,
    ) -> Result<ProviderDetectionDto, IpcError> {
        let params = serde_json::to_value(DetectMailProviderRequest {
            email: email.to_owned(),
        })?;
        self.call("detect_mail_provider", params)
    }

    pub fn create_account(
        &mut self,
        req: &CreateAccountRequest,
    ) -> Result<AccountSummaryDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("create_account", params)
    }

    pub fn trigger_account_sync(
        &mut self,
        account_id: Option<&str>,
    ) -> Result<TriggerSyncResponseDto, IpcError> {
        let params = serde_json::to_value(TriggerAccountSyncRequest {
            account_id: account_id.map(str::to_owned),
        })?;
        self.call("trigger_account_sync", params)
    }

    pub fn list_messages(
        &mut self,
        req: &ListMessagesRequest,
    ) -> Result<MessageListResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("list_messages", params)
    }

    pub fn search_messages(
        &mut self,
        req: &SearchMessagesRequest,
    ) -> Result<Vec<MessageSearchHitDto>, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("search_messages", params)
    }

    pub fn get_message_detail(
        &mut self,
        message_id: &str,
    ) -> Result<MessageDetailDto, IpcError> {
        let params = serde_json::to_value(GetMessageDetailRequest {
            message_id: message_id.to_owned(),
        })?;
        self.call("get_message_detail", params)
    }

    pub fn mark_message_read(
        &mut self,
        message_id: &str,
        is_read: bool,
    ) -> Result<MarkMessageReadResponseDto, IpcError> {
        let params = serde_json::to_value(MarkMessageReadRequest {
            message_id: message_id.to_owned(),
            is_read,
        })?;
        self.call("mark_message_read", params)
    }

    pub fn render_message_html(
        &mut self,
        message_id: &str,
        allow_remote_images: bool,
    ) -> Result<RenderedMessageHtmlDto, IpcError> {
        let params = serde_json::to_value(RenderMessageHtmlRequest {
            message_id: message_id.to_owned(),
            allow_remote_images,
        })?;
        self.call("render_message_html", params)
    }

    pub fn get_ai_config(&mut self) -> Result<AiEngineConfigDto, IpcError> {
        self.call("get_ai_config", Value::Null)
    }

    pub fn save_ai_config(
        &mut self,
        config: &AiEngineConfigDto,
    ) -> Result<AiEngineConfigDto, IpcError> {
        let params = serde_json::to_value(config)?;
        self.call("save_ai_config", params)
    }

    pub fn probe_ai_slot(
        &mut self,
        req: &ProbeAiSlotRequest,
    ) -> Result<ProbeAiSlotResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("probe_ai_slot", params)
    }

    pub fn list_rules(&mut self) -> Result<RulesListResponseDto, IpcError> {
        self.call("list_rules", Value::Null)
    }

    pub fn mark_message_triage(
        &mut self,
        req: &MarkMessageTriageRequest,
    ) -> Result<MarkMessageTriageResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("mark_message_triage", params)
    }

    pub fn delete_rule(
        &mut self,
        rule_id: &str,
    ) -> Result<DeleteRuleResponseDto, IpcError> {
        let params = serde_json::to_value(DeleteRuleRequest {
            rule_id: rule_id.to_owned(),
        })?;
        self.call("delete_rule", params)
    }

    pub fn get_notification_policy(
        &mut self,
    ) -> Result<NotificationPolicyDto, IpcError> {
        self.call("get_notification_policy", Value::Null)
    }

    pub fn save_notification_policy(
        &mut self,
        policy: &NotificationPolicyDto,
    ) -> Result<NotificationPolicyDto, IpcError> {
        let params = serde_json::to_value(policy)?;
        self.call("save_notification_policy", params)
    }

    pub fn record_message_behavior(
        &mut self,
        req: &RecordMessageBehaviorRequest,
    ) -> Result<RecordMessageBehaviorResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("record_message_behavior", params)
    }

    pub fn get_analysis_stats(
        &mut self,
        window_days: Option<u32>,
    ) -> Result<AnalysisStatsDto, IpcError> {
        let params =
            serde_json::to_value(GetAnalysisStatsRequest { window_days })?;
        self.call("get_analysis_stats", params)
    }

    pub fn list_distillation_runs(
        &mut self,
        limit: Option<u32>,
    ) -> Result<ListDistillationRunsResponseDto, IpcError> {
        let params =
            serde_json::to_value(ListDistillationRunsRequest { limit })?;
        self.call("list_distillation_runs", params)
    }

    pub fn run_distillation(
        &mut self,
        req: &RunDistillationRequest,
    ) -> Result<DistillationRunSummaryDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("run_distillation", params)
    }

    pub fn rollback_distillation_run(
        &mut self,
        run_id: &str,
    ) -> Result<RollbackDistillationRunResponseDto, IpcError> {
        let params = serde_json::to_value(RollbackDistillationRunRequest {
            run_id: run_id.to_owned(),
        })?;
        self.call("rollback_distillation_run", params)
    }

    pub fn plan_cleanup(
        &mut self,
        req: &PlanCleanupRequest,
    ) -> Result<CleanupPlanDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("plan_cleanup", params)
    }

    pub fn execute_cleanup(
        &mut self,
        req: &ExecuteCleanupRequest,
    ) -> Result<ExecuteCleanupResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("execute_cleanup", params)
    }

    pub fn resolve_approval_batch(
        &mut self,
        req: &ResolveApprovalBatchRequest,
    ) -> Result<ResolveApprovalBatchResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("resolve_approval_batch", params)
    }

    pub fn unsubscribe_sender(
        &mut self,
        message_id: &str,
    ) -> Result<UnsubscribeSenderResponseDto, IpcError> {
        let params = serde_json::to_value(UnsubscribeSenderRequest {
            message_id: message_id.to_owned(),
        })?;
        self.call("unsubscribe_sender", params)
    }
}

fn parse_ipc_params<T: DeserializeOwned>(params: Value) -> Result<T, IpcError> {
    serde_json::from_value(params)
        .map_err(|err| IpcError::InvalidParams(err.to_string()))
}

fn parse_ipc_optional_params<T: DeserializeOwned + Default>(
    params: Value,
) -> Result<T, IpcError> {
    if params.is_null() {
        return Ok(T::default());
    }
    parse_ipc_params(params)
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0_u8;
    for (lhs, rhs) in a.iter().zip(b.iter()) {
        diff |= lhs ^ rhs;
    }
    diff == 0
}

/// Best-effort zero-`unsafe` resident set size (RSS) sampler in bytes for
/// `get_daemon_status`.
#[cfg(target_os = "linux")]
pub(crate) fn sample_current_process_rss_bytes() -> Option<u64> {
    let raw = fs::read_to_string("/proc/self/statm").ok()?;
    let resident_pages: u64 = raw.split_whitespace().nth(1)?.parse().ok()?;
    Some(resident_pages.saturating_mul(4096))
}

/// Best-effort zero-`unsafe` resident set size (RSS) sampler in bytes for
/// `get_daemon_status`.
#[cfg(target_os = "macos")]
pub(crate) fn sample_current_process_rss_bytes() -> Option<u64> {
    let pid = std::process::id().to_string();
    let out = std::process::Command::new("/bin/ps")
        .args(["-o", "rss=", "-p", &pid])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let kib: u64 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
    Some(kib.saturating_mul(1024))
}

/// Best-effort zero-`unsafe` resident set size (RSS) sampler in bytes for
/// `get_daemon_status`.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) fn sample_current_process_rss_bytes() -> Option<u64> {
    None
}
