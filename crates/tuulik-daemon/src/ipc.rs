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

use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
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
    AcpAgentBackend, AcpClientConfig, AgentBackend, AgentTurnRequest,
    CancelToken, DEFAULT_PROBE_TIMEOUT, detect_local_ai_tools,
    list_ai_models_sync_with_secret, probe_ai_slot_sync_with_secret,
};
use tuulik_core::{
    AccountSummaryDto, AcpConfigDto, AiEngineConfigDto, AiModelOptionDto,
    AiRoutingStatusDto, AnalysisStatsDto, ApprovalDecisionDto,
    ApprovalPolicyDto, ApprovalProposalSummaryDto, ApprovalReviewTrigger,
    AuthenticateAcpRequest, AuthenticateAcpResponseDto, AutostartStatusDto,
    BatchApprovalItemResultDto, BatchApprovalResultStatus,
    BatchTriageStatusDto, CancelBatchTriageResponseDto,
    CancelLayaDownloadResponseDto, CancelLocalLlmDownloadResponseDto,
    CancelOAuthLoginRequest, CancelOAuthLoginResponseDto, CategorySummaryDto,
    CleanupPlanDto, ComposeDraftDto, CoreError, CreateAccountRequest,
    CreateCategoryRequest, CredentialKind, CredentialSummaryDto,
    DEFAULT_LAYA_ENDPOINT, DEFAULT_LOCAL_LLM_ENDPOINT, DaemonStatusDto,
    DecisionSlotProvider, DeleteAccountRequest, DeleteAccountResponseDto,
    DeleteCategoryRequest, DeleteCategoryResponseDto,
    DeleteComposeDraftRequest, DeleteComposeDraftResponseDto,
    DeleteCredentialRequest, DeleteCredentialResponse,
    DeleteLayaModelResponseDto, DeleteLocalLlmRequest,
    DeleteLocalLlmResponseDto, DeleteRuleRequest, DeleteRuleResponseDto,
    DetectLocalAiToolsResponseDto, DetectMailProviderRequest,
    DistillationRunSummaryDto, DistillationTier, DownloadAttachmentRequest,
    DownloadAttachmentResponseDto, DownloadLayaModelRequest,
    DownloadLayaModelResponseDto, DownloadLocalLlmRequest,
    DownloadLocalLlmResponseDto, ExecuteCleanupRequest,
    ExecuteCleanupResponseDto, FailedReplyDraftDto, FolderCountsDto,
    GenerativeSlotProvider, GetAnalysisStatsRequest, GetFolderCountsRequest,
    GetMessageDetailRequest, GetOutboundReplyRequest, LaunchAiCliLoginRequest,
    LaunchAiCliLoginResponseDto, LayaRuntimeStatusDto, ListAcpModelsRequest,
    ListAiModelsRequest, ListAiModelsResponseDto, ListAuditLogsRequest,
    ListAuditLogsResponseDto, ListDigestBatchRequest,
    ListDigestBatchResponseDto, ListDistillationRunsRequest,
    ListDistillationRunsResponseDto, ListFolderSyncStatesRequest,
    ListFolderSyncStatesResponseDto, ListMessagesRequest,
    LocalLlmRuntimeStatusDto, MarkMessageReadRequest,
    MarkMessageReadResponseDto, MarkMessageTriageRequest,
    MarkMessageTriageResponseDto, MarkNotSpamRequest, McpAccessMode,
    McpSendEmailPrepareOutcome, McpToolError, McpUnsubscribePrepareOutcome,
    MessageDetailDto, MessageFolderActionResponseDto, MessageListResponseDto,
    MessageSearchHitDto, MessageUnsubscribeInfo, NotificationPolicyDto,
    OAuthLoginStatus, PlanCleanupRequest, ProbeAcpConnectionResponseDto,
    ProbeAiSlotRequest, ProbeAiSlotResponseDto, ProviderDetectionDto,
    ReauthorizeAccountRequest, RecordMessageBehaviorRequest,
    RecordMessageBehaviorResponseDto, RenderedMessageHtmlDto,
    ReportSpamRequest, ResetMessageCacheRequest, ResetMessageCacheResponseDto,
    ResolveApprovalBatchRequest, ResolveApprovalBatchResponseDto,
    RestoreMessagesRequest, RollbackDistillationRunRequest,
    RollbackDistillationRunResponseDto, RulesListResponseDto,
    RunDistillationRequest, SaveApprovalPolicyRequest, SaveComposeDraftRequest,
    SaveCredentialRequest, SaveUpdateSettingsRequest, SearchMessagesRequest,
    SendMailRequest, SendMailResponseDto, SendQuickReplyRequest,
    SendQuickReplyResponseDto, SetAutostartEnabledRequest,
    SetMessageStarredRequest, SetMessageStarredResponseDto,
    StartOAuthLoginRequest, StartOAuthLoginResponseDto,
    TestAccountConnectionRequest, TestAccountConnectionResponseDto,
    TestAcpEventRequest, TestAcpEventResponseDto, TraySyncSummaryDto,
    TriageAllMessagesRequest, TriageAllMessagesResponseDto,
    TriggerAccountSyncRequest, TriggerSyncResponseDto, TuulikService,
    UndoAuditActionRequest, UndoAuditActionResponseDto, UnsubscribeMethod,
    UnsubscribeSenderRequest, UnsubscribeSenderResponseDto, UnsubscribeStatus,
    UpdateAccountRequest, UpdateCategoryRequest, UpdateSettingsDto,
    UpdateUserProfilePromptRequest, UpdateUserProfilePromptResponseDto,
    write_atomic_private,
};
use tuulik_mail::{
    DEFAULT_OAUTH_CALLBACK_TIMEOUT, DEFAULT_SMTP_SEND_TIMEOUT,
    ProviderRegistry, RustlsUnsubscribeTransport, ServerOverrides,
    TokioDnsResolver, execute_rfc8058_unsubscribe,
};
use zeroize::{Zeroize, Zeroizing};

use crate::account_probe::{
    AccountConnectionTester, DEFAULT_CONNECTION_PROBE_TIMEOUT,
    LiveAccountConnectionTester,
};
use crate::acp_dispatcher::{AcpDispatchEvent, AcpDispatcher};
use crate::approval_scheduler::ApprovalGuiLauncher;
use crate::distill_scheduler::{
    DistillSchedulerHandle, LiveL2ProfileSynthesizer,
    run_distillation_with_synthesizer,
};
use crate::lock::ensure_private_dir;
use crate::oauth_login::{LiveOAuthLoginRunner, OAuthLoginRunner};
use crate::platform::{DesktopEnv, DesktopOs};
use crate::quick_reply::{QuickReplyExecutor, SmtpQuickReplyTransport};
use crate::sync_runner::{
    AccountSyncExecutor, LiveImapSyncExecutor, run_account_sync,
};
use crate::sync_supervisor::{
    DaemonEvent, DaemonEventBus, SyncSupervisorHandle,
};
use crate::tray::{
    summarize_persisted_accounts, summarize_supervisor_snapshot,
};

/// Safe Unix domain socket path byte cap below POSIX `sun_path` 104/108 limit.
pub const MAX_SOCKET_PATH_BYTES: usize = 96;

/// Maximum NDJSON frame length (`1 MiB`).
pub const MAX_IPC_FRAME_BYTES: usize = 1 << 20;

/// Current local IPC protocol version.
pub const IPC_PROTOCOL_VERSION: u32 = 2;

/// Filename for the `0600` 32-byte random IPC bearer token inside `data_dir`.
pub const IPC_TOKEN_FILE_NAME: &str = "ipc.token";

/// Filename for the preferred Unix domain socket inside `data_dir`.
pub const DAEMON_SOCKET_FILE_NAME: &str = "daemon.sock";

/// Default bounded client read/write timeout for normal RPC calls.
pub const DEFAULT_IPC_IO_TIMEOUT: Duration = Duration::from_secs(10);

/// Bounded IPC timeout used for pre-save IMAP connection probes.
pub const DEFAULT_CONNECTION_PROBE_IPC_TIMEOUT: Duration =
    DEFAULT_CONNECTION_PROBE_TIMEOUT.saturating_add(Duration::from_secs(5));

/// Bounded IPC timeout used for interactive browser `OAuth2` PKCE logins.
pub const DEFAULT_OAUTH_IPC_TIMEOUT: Duration =
    DEFAULT_OAUTH_CALLBACK_TIMEOUT.saturating_add(Duration::from_secs(30));

/// Bounded IPC timeout used for quick-reply SMTP sends (`25s + 5s` margin).
pub const DEFAULT_QUICK_REPLY_IPC_TIMEOUT: Duration =
    DEFAULT_SMTP_SEND_TIMEOUT.saturating_add(Duration::from_secs(5));

/// Short bounded timeout used when signaling graceful daemon shutdown during
/// desktop tray quit so a hung daemon can never freeze GUI exit.
pub const DEFAULT_SHUTDOWN_IO_TIMEOUT: Duration = Duration::from_millis(1200);

/// Bounded IPC handshake + RPC timeout used by `tuulik mcp` per-request routing
/// (`JSO-392`).
pub const DEFAULT_MCP_IPC_TIMEOUT: Duration = Duration::from_millis(1500);

/// Internal IPC request envelope for forwarding MCP tool calls to a live
/// daemon.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcMcpCallRequest {
    pub name: String,
    #[serde(default)]
    pub arguments: Value,
    #[serde(default)]
    pub read_only: bool,
}

/// Lossless IPC tool outcome envelope preserving structured [`McpToolError`]
/// codes across Local IPC.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcMcpToolOutcome {
    pub ok: bool,
    #[serde(default)]
    pub result: Option<Value>,
    #[serde(default)]
    pub error: Option<McpToolError>,
}

/// Response returned by `ui.open_approval_review`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenApprovalReviewResponseDto {
    pub ok: bool,
    pub pending_count: u32,
    pub proposal_ids: Vec<String>,
    pub gui_subscribed: bool,
}

/// Errors emitted by local IPC transport, locking, auth, framing, or dispatch.
#[derive(Debug, Error)]
pub enum IpcError {
    #[error("IPC frame exceeds {MAX_IPC_FRAME_BYTES} bytes")]
    FrameTooLarge,

    #[error("IPC authentication failed")]
    Unauthorized,

    #[error(
        "IPC protocol version mismatch: client v{client_version} != daemon v{server_version} (app {server_app_version}); restart or update the mismatched component"
    )]
    ProtocolVersionMismatch {
        client_version: u32,
        server_version: u32,
        server_app_version: String,
    },

    #[error(
        "another tuulik-daemon instance is already running (lock: {}{})",
        lock_path.display(),
        holder_pid.map_or_else(String::new, |pid| format!(", pid: {pid}"))
    )]
    AlreadyRunning {
        lock_path: PathBuf,
        holder_pid: Option<u32>,
    },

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
        let user_tag = sanitize_scoped_tag(
            env.username.as_deref(),
            Some(Path::new(env.channel.data_dir_name())),
        );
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
    pub fn to_socket_name(&self) -> Result<Name<'_>, IpcError> {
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_version: Option<String>,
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
            .field("app_version", &self.app_version)
            .finish()
    }
}

/// Server acknowledgement frame for [`IpcAuthHello`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcAuthAck {
    pub ok: bool,
    pub protocol_version: u32,
    #[serde(default)]
    pub app_version: String,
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

/// Pluggable executor delivering approved MCP `send_email` proposals over SMTP.
pub trait SendMailExecutor: Send + Sync + fmt::Debug {
    fn send_mail(
        &self,
        service: &TuulikService,
        sync_executor: &LiveImapSyncExecutor,
        req: &SendMailRequest,
    ) -> Result<SendMailResponseDto, CoreError>;
}

/// Production SMTP executor forwarding to [`crate::compose::send_mail_blocking`].
#[derive(Clone, Copy, Debug, Default)]
pub struct LiveComposeSendMailExecutor;

impl SendMailExecutor for LiveComposeSendMailExecutor {
    fn send_mail(
        &self,
        service: &TuulikService,
        sync_executor: &LiveImapSyncExecutor,
        req: &SendMailRequest,
    ) -> Result<SendMailResponseDto, CoreError> {
        crate::compose::send_mail_blocking(service, sync_executor, req)
    }
}

impl UnsubscribeExecutor for LiveRfc8058UnsubscribeExecutor {
    fn unsubscribe(
        &self,
        info: &MessageUnsubscribeInfo,
    ) -> UnsubscribeSenderResponseDto {
        let resolver = TokioDnsResolver;
        let transport = RustlsUnsubscribeTransport;
        match block_on_isolated(execute_rfc8058_unsubscribe(
            info.list_unsubscribe.as_deref(),
            info.list_unsub_post.as_deref(),
            &resolver,
            &transport,
        )) {
            Ok(outcome) => outcome,
            Err(err) => UnsubscribeSenderResponseDto {
                status: UnsubscribeStatus::Failed,
                method: UnsubscribeMethod::Rfc8058OneClick,
                target: None,
                message: format!(
                    "failed initializing async HTTP runtime: {err}"
                ),
            },
        }
    }
}

pub struct IpcDispatcher {
    service: Arc<TuulikService>,
    expected_token: Zeroizing<String>,
    shutdown_hook: Option<ShutdownHook>,
    sync_executor: Arc<dyn AccountSyncExecutor>,
    quick_reply_executor: Arc<QuickReplyExecutor>,
    event_bus: Option<DaemonEventBus>,
    supervisor: Option<SyncSupervisorHandle>,
    distill_scheduler: Option<DistillSchedulerHandle>,
    unsubscribe_executor: Arc<dyn UnsubscribeExecutor>,
    send_mail_executor: Arc<dyn SendMailExecutor>,
    connection_tester: Arc<dyn AccountConnectionTester>,
    oauth_login_runner: Arc<dyn OAuthLoginRunner>,
    approval_gui_launcher: Option<Arc<dyn ApprovalGuiLauncher>>,
    acp_dispatcher: Option<AcpDispatcher>,
    laya_manager: Option<Arc<crate::laya_manager::LayaManager>>,
    local_llm_manager: Option<Arc<crate::local_llm_manager::LocalLlmManager>>,
    assistant_runtime: Option<Arc<crate::assistant::AssistantRuntime>>,
    in_flight_unsubscribes: Arc<Mutex<HashSet<String>>>,
    in_flight_send_emails: Arc<Mutex<HashSet<String>>>,
    in_flight_a2ui_surfaces: Arc<Mutex<HashSet<String>>>,
    batch_triage_state: Arc<Mutex<Option<ActiveBatchTriage>>>,
    attachment_cache_dir: Option<PathBuf>,
}

#[derive(Clone, Debug)]
struct ActiveBatchTriage {
    job_id: String,
    cancel: tuulik_ai::CancelToken,
    status: Arc<Mutex<BatchTriageStatusDto>>,
}

struct ActiveBatchTriageGuard {
    state: Arc<Mutex<Option<ActiveBatchTriage>>>,
    job_id: String,
}

impl Drop for ActiveBatchTriageGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.state.lock()
            && guard.as_ref().is_some_and(|a| a.job_id == self.job_id)
        {
            *guard = None;
        }
    }
}

fn build_a2ui_surface_guard_key(
    assistant_message_id: Option<&str>,
    surface_id: &str,
) -> Option<String> {
    let sid = surface_id.trim();
    if sid.is_empty() {
        return None;
    }
    match assistant_message_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(mid) => Some(format!("{mid}::{sid}")),
        None => Some(format!("::{sid}")),
    }
}

struct InFlightProposalGuard {
    set: Arc<Mutex<HashSet<String>>>,
    proposal_id: String,
}

impl InFlightProposalGuard {
    fn try_acquire(
        set: &Arc<Mutex<HashSet<String>>>,
        proposal_id: &str,
    ) -> Option<Self> {
        let mut guard = set.lock().ok()?;
        if !guard.insert(proposal_id.to_owned()) {
            return None;
        }
        drop(guard);
        Some(Self {
            set: set.clone(),
            proposal_id: proposal_id.to_owned(),
        })
    }
}

impl Drop for InFlightProposalGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.set.lock() {
            guard.remove(&self.proposal_id);
        }
    }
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
        let live_sync = Arc::new(LiveImapSyncExecutor::new());
        Self {
            service,
            expected_token: Zeroizing::new(expected_token.into()),
            shutdown_hook: None,
            sync_executor: live_sync.clone(),
            quick_reply_executor: Arc::new(QuickReplyExecutor::new(live_sync)),
            event_bus: None,
            supervisor: None,
            distill_scheduler: None,
            unsubscribe_executor: Arc::new(LiveRfc8058UnsubscribeExecutor),
            send_mail_executor: Arc::new(LiveComposeSendMailExecutor),
            connection_tester: Arc::new(LiveAccountConnectionTester::new()),
            oauth_login_runner: Arc::new(LiveOAuthLoginRunner::new()),
            approval_gui_launcher: None,
            acp_dispatcher: None,
            laya_manager: None,
            local_llm_manager: None,
            assistant_runtime: None,
            in_flight_unsubscribes: Arc::new(Mutex::new(HashSet::new())),
            in_flight_send_emails: Arc::new(Mutex::new(HashSet::new())),
            in_flight_a2ui_surfaces: Arc::new(Mutex::new(HashSet::new())),
            batch_triage_state: Arc::new(Mutex::new(None)),
            attachment_cache_dir: None,
        }
    }

    /// Construct a dispatcher wired with a daemon shutdown callback for
    /// `system.shutdown`.
    pub fn with_shutdown_hook(
        service: Arc<TuulikService>,
        expected_token: impl Into<String>,
        shutdown_hook: ShutdownHook,
    ) -> Self {
        let live_sync = Arc::new(LiveImapSyncExecutor::new());
        Self {
            service,
            expected_token: Zeroizing::new(expected_token.into()),
            shutdown_hook: Some(shutdown_hook),
            sync_executor: live_sync.clone(),
            quick_reply_executor: Arc::new(QuickReplyExecutor::new(live_sync)),
            event_bus: None,
            supervisor: None,
            distill_scheduler: None,
            unsubscribe_executor: Arc::new(LiveRfc8058UnsubscribeExecutor),
            send_mail_executor: Arc::new(LiveComposeSendMailExecutor),
            connection_tester: Arc::new(LiveAccountConnectionTester::new()),
            oauth_login_runner: Arc::new(LiveOAuthLoginRunner::new()),
            approval_gui_launcher: None,
            acp_dispatcher: None,
            laya_manager: None,
            local_llm_manager: None,
            assistant_runtime: None,
            in_flight_unsubscribes: Arc::new(Mutex::new(HashSet::new())),
            in_flight_send_emails: Arc::new(Mutex::new(HashSet::new())),
            in_flight_a2ui_surfaces: Arc::new(Mutex::new(HashSet::new())),
            batch_triage_state: Arc::new(Mutex::new(None)),
            attachment_cache_dir: None,
        }
    }

    /// Return the underlying shared [`TuulikService`] (for in-process desktop
    /// runtime inspection).
    pub const fn service(&self) -> &Arc<TuulikService> {
        &self.service
    }

    #[cfg(test)]
    pub(crate) fn event_bus_subscribe_for_test(
        &self,
    ) -> tokio::sync::broadcast::Receiver<crate::sync_supervisor::DaemonEvent>
    {
        self.event_bus
            .as_ref()
            .or_else(|| {
                self.supervisor
                    .as_ref()
                    .map(SyncSupervisorHandle::event_bus)
            })
            .expect("event_bus configured")
            .subscribe()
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
        if self.event_bus.is_none() {
            self.event_bus = Some(supervisor.event_bus().clone());
        }
        self.supervisor = Some(supervisor);
        self
    }

    /// Attach a [`QuickReplyExecutor`] sharing the live `OAuth2` token refresher
    /// and optional custom SMTP transport.
    #[must_use]
    pub fn with_quick_reply_executor(
        mut self,
        executor: Arc<QuickReplyExecutor>,
    ) -> Self {
        self.quick_reply_executor = executor;
        self
    }

    /// Attach an [`crate::assistant::AssistantRuntime`] handling bottom-right
    /// AI assistant streaming turns, cancellations, and A2UI actions.
    #[must_use]
    pub fn with_assistant_runtime(
        mut self,
        runtime: Arc<crate::assistant::AssistantRuntime>,
    ) -> Self {
        self.assistant_runtime = Some(runtime);
        self
    }

    fn resolve_assistant_runtime(
        &self,
    ) -> Result<Arc<crate::assistant::AssistantRuntime>, CoreError> {
        if let Some(rt) = &self.assistant_runtime {
            return Ok(rt.clone());
        }
        let bus = self
            .event_bus
            .clone()
            .or_else(|| self.supervisor.as_ref().map(|s| s.event_bus().clone()))
            .ok_or_else(|| {
                CoreError::Adapter(
                    "assistant runtime requires an active daemon event bus"
                        .to_owned(),
                )
            })?;
        Ok(Arc::new(crate::assistant::AssistantRuntime::new(
            self.service.clone(),
            bus,
        )))
    }

    /// Override the directory where fetched message attachments are cached.
    #[must_use]
    pub fn with_attachment_cache_dir(mut self, dir: PathBuf) -> Self {
        self.attachment_cache_dir = Some(dir);
        self
    }

    fn resolved_attachment_cache_dir(&self) -> PathBuf {
        self.attachment_cache_dir
            .clone()
            .unwrap_or_else(|| std::env::temp_dir().join("tuulik-attachments"))
    }

    /// Attach a [`DaemonEventBus`] for publishing IPC-triggered runtime events
    /// (such as [`DaemonEvent::QuickReplyResult`]) even when supervisor is
    /// disabled.
    #[must_use]
    pub fn with_event_bus(mut self, event_bus: DaemonEventBus) -> Self {
        self.event_bus = Some(event_bus);
        self
    }

    /// Override the underlying SMTP transport on the quick-reply executor.
    #[must_use]
    pub fn with_smtp_quick_reply_transport(
        mut self,
        sync_executor: Arc<LiveImapSyncExecutor>,
        transport: Arc<dyn SmtpQuickReplyTransport>,
    ) -> Self {
        self.quick_reply_executor = Arc::new(
            QuickReplyExecutor::new(sync_executor).with_transport(transport),
        );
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

    /// Attach a fallback GUI launcher used when an urgent MCP review wake
    /// fires in standalone daemon mode without an active GUI subscriber.
    #[must_use]
    pub fn with_approval_gui_launcher(
        mut self,
        launcher: Arc<dyn ApprovalGuiLauncher>,
    ) -> Self {
        self.approval_gui_launcher = Some(launcher);
        self
    }

    /// Attach an [`AcpDispatcher`] so IPC-triggered message mutations enqueue
    /// ACP real-time updates when enabled.
    #[must_use]
    pub fn with_acp_dispatcher(mut self, acp: AcpDispatcher) -> Self {
        self.acp_dispatcher = Some(acp);
        self
    }

    /// Attach a [`crate::laya_manager::LayaManager`] to manage zero-Python
    /// in-process Laya ONNX weights and loopback serving.
    #[must_use]
    pub fn with_laya_manager(
        mut self,
        manager: Arc<crate::laya_manager::LayaManager>,
    ) -> Self {
        self.laya_manager = Some(manager);
        self
    }

    /// Stop any background Laya server or active download during daemon shutdown.
    pub fn shutdown_laya(&self) {
        if let Some(mgr) = &self.laya_manager {
            mgr.shutdown();
        }
    }

    /// Attach a [`crate::local_llm_manager::LocalLlmManager`] to manage
    /// zero-dependency local System 2 LLM weights and lazy `llama-server`.
    #[must_use]
    pub fn with_local_llm_manager(
        mut self,
        manager: Arc<crate::local_llm_manager::LocalLlmManager>,
    ) -> Self {
        self.local_llm_manager = Some(manager);
        self
    }

    /// Stop any running local LLM child process or download during shutdown.
    pub fn shutdown_local_llm(&self) {
        if let Some(mgr) = &self.local_llm_manager {
            mgr.cancel_download();
            mgr.stop_server();
        }
    }

    fn emit_acp_mutation(&self, update_kind: &str, message_ids: Vec<String>) {
        if message_ids.is_empty() {
            return;
        }
        if let Some(acp) = &self.acp_dispatcher {
            acp.try_enqueue(AcpDispatchEvent::MessageMutated {
                update_kind: update_kind.to_owned(),
                message_ids,
            });
        }
    }

    fn active_event_bus(&self) -> Option<&DaemonEventBus> {
        self.event_bus.as_ref().or_else(|| {
            self.supervisor
                .as_ref()
                .map(SyncSupervisorHandle::event_bus)
        })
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

    /// Override the [`SendMailExecutor`] used when approving MCP `send_email`
    /// proposals (for deterministic integration tests).
    #[must_use]
    pub fn with_send_mail_executor(
        mut self,
        executor: Arc<dyn SendMailExecutor>,
    ) -> Self {
        self.send_mail_executor = executor;
        self
    }

    /// Override the [`AccountConnectionTester`] used by
    /// `test_account_connection`.
    #[must_use]
    pub fn with_connection_tester(
        mut self,
        tester: Arc<dyn AccountConnectionTester>,
    ) -> Self {
        self.connection_tester = tester;
        self
    }

    /// Override the [`OAuthLoginRunner`] used by `start_oauth_login`.
    #[must_use]
    pub fn with_oauth_login_runner(
        mut self,
        runner: Arc<dyn OAuthLoginRunner>,
    ) -> Self {
        self.oauth_login_runner = runner;
        self
    }

    /// Validate a client handshake frame using constant-time byte comparison
    /// followed by protocol version compatibility checking.
    ///
    /// Fails closed whenever the server's configured `expected_token` is empty
    /// or the client supplies an empty/mismatched token or unsupported
    /// `protocol_version`.
    pub fn authenticate(&self, hello: &IpcAuthHello) -> Result<(), IpcError> {
        if self.expected_token.is_empty()
            || hello.token.is_empty()
            || !constant_time_eq(
                hello.token.as_bytes(),
                self.expected_token.as_bytes(),
            )
        {
            return Err(IpcError::Unauthorized);
        }
        if hello.protocol_version != IPC_PROTOCOL_VERSION {
            return Err(IpcError::ProtocolVersionMismatch {
                client_version: hello.protocol_version,
                server_version: IPC_PROTOCOL_VERSION,
                server_app_version: env!("CARGO_PKG_VERSION").to_owned(),
            });
        }
        Ok(())
    }

    /// Trigger graceful shutdown hook if registered.
    pub fn request_shutdown(&self) {
        if let Some(hook) = &self.shutdown_hook {
            hook();
        }
    }

    pub fn get_daemon_status(&self) -> Result<DaemonStatusDto, CoreError> {
        let mut status = self.service.get_daemon_status()?;
        if let Some(rss) = sample_current_process_rss_bytes() {
            status.rss_bytes = rss;
        }
        Ok(status)
    }

    pub fn get_autostart_status(
        &self,
    ) -> Result<AutostartStatusDto, CoreError> {
        self.service.get_autostart_status()
    }

    pub fn set_autostart_enabled(
        &self,
        enabled: bool,
    ) -> Result<AutostartStatusDto, CoreError> {
        self.service.set_autostart_enabled(enabled)
    }

    pub fn get_tray_summary(&self) -> Result<TraySyncSummaryDto, CoreError> {
        if let Some(sup) = &self.supervisor {
            let snap = sup.snapshot();
            if snap.total_accounts > 0 {
                return Ok(summarize_supervisor_snapshot(&snap));
            }
        }
        let accounts = self.service.list_accounts()?;
        Ok(summarize_persisted_accounts(&accounts))
    }

    pub fn list_accounts(&self) -> Result<Vec<AccountSummaryDto>, CoreError> {
        let mut accounts = self.service.list_accounts()?;
        if let Some(sup) = &self.supervisor {
            sup.overlay_accounts(&mut accounts);
        }
        Ok(accounts)
    }

    pub fn list_categories(
        &self,
    ) -> Result<Vec<CategorySummaryDto>, CoreError> {
        self.service.list_categories()
    }

    pub fn create_category(
        &self,
        req: &CreateCategoryRequest,
    ) -> Result<CategorySummaryDto, CoreError> {
        self.service.create_category(req)
    }

    pub fn update_category(
        &self,
        req: &UpdateCategoryRequest,
    ) -> Result<CategorySummaryDto, CoreError> {
        self.service.update_category(req)
    }

    pub fn delete_category(
        &self,
        req: &DeleteCategoryRequest,
    ) -> Result<DeleteCategoryResponseDto, CoreError> {
        self.service.delete_category(req)
    }

    pub fn list_pending_approvals(
        &self,
    ) -> Result<Vec<ApprovalProposalSummaryDto>, CoreError> {
        self.service.list_pending_approvals()
    }

    pub fn get_ai_routing_status(
        &self,
    ) -> Result<AiRoutingStatusDto, CoreError> {
        self.service.get_ai_routing_status()
    }

    pub fn list_credentials(
        &self,
    ) -> Result<Vec<CredentialSummaryDto>, CoreError> {
        self.service.list_credentials()
    }

    pub fn save_credential(
        &self,
        req: &SaveCredentialRequest,
    ) -> Result<CredentialSummaryDto, CoreError> {
        let summary = self.service.save_credential(req)?;
        if matches!(
            summary.kind,
            CredentialKind::MailOauthToken | CredentialKind::MailPassword
        ) && let Some(sup) = &self.supervisor
        {
            sup.notify_reauthorized(&summary.id);
        }
        Ok(summary)
    }

    pub fn delete_credential(
        &self,
        id: &str,
    ) -> Result<DeleteCredentialResponse, CoreError> {
        self.service.delete_credential(id)
    }

    pub fn credential_exists(&self, id: &str) -> Result<bool, CoreError> {
        self.service.credential_exists(id)
    }

    pub fn detect_mail_provider(
        &self,
        email: &str,
        provider_id: Option<&str>,
    ) -> Result<ProviderDetectionDto, IpcError> {
        let overrides = provider_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|id| ServerOverrides {
                provider_id: Some(id.to_owned()),
                ..ServerOverrides::default()
            });
        ProviderRegistry::detect_provider_dto_with_hooks(
            email,
            &[],
            &[],
            overrides.as_ref(),
        )
        .map_err(|err| IpcError::InvalidParams(err.to_string()))
    }

    pub fn create_account(
        &self,
        req: &CreateAccountRequest,
    ) -> Result<AccountSummaryDto, IpcError> {
        let overrides = ServerOverrides {
            provider_id: req.provider_id.clone(),
            imap_host: req.imap_host.clone(),
            imap_port: req.imap_port,
            smtp_host: req.smtp_host.clone(),
            smtp_port: req.smtp_port,
            auth_mode: Some(req.auth_mode),
        };
        let resolved = ProviderRegistry::detect_provider_dto_with_hooks(
            &req.email,
            &[],
            &[],
            Some(&overrides),
        )
        .map_err(|err| IpcError::InvalidParams(err.to_string()))?;
        let mut summary =
            self.service.create_account_with_secret(req, &resolved)?;
        if let Some(sup) = &self.supervisor {
            if let Ok(records) =
                self.service.list_account_sync_records(Some(&summary.id))
            {
                for rec in records {
                    sup.ensure_account_worker(rec);
                }
            }
            sup.overlay_accounts(std::slice::from_mut(&mut summary));
        }
        Ok(summary)
    }

    pub fn delete_account(
        &self,
        account_id: &str,
    ) -> Result<DeleteAccountResponseDto, CoreError> {
        if let Some(sup) = &self.supervisor {
            sup.remove_account_worker_blocking(
                account_id,
                Duration::from_millis(1500),
            );
        }
        self.service.delete_account(account_id)
    }

    pub fn reauthorize_account(
        &self,
        req: &ReauthorizeAccountRequest,
    ) -> Result<AccountSummaryDto, CoreError> {
        let mut summary = self.service.reauthorize_account(req)?;
        if let Some(sup) = &self.supervisor {
            sup.notify_reauthorized(&summary.id);
            sup.overlay_accounts(std::slice::from_mut(&mut summary));
        }
        Ok(summary)
    }

    pub fn update_account(
        &self,
        req: &UpdateAccountRequest,
    ) -> Result<AccountSummaryDto, CoreError> {
        let mut summary = self.service.update_account(req)?;
        if let Some(sup) = &self.supervisor {
            sup.notify_reauthorized(&summary.id);
            sup.overlay_accounts(std::slice::from_mut(&mut summary));
        }
        Ok(summary)
    }

    pub fn trigger_account_sync(
        &self,
        account_id: Option<&str>,
    ) -> Result<TriggerSyncResponseDto, CoreError> {
        if let Some(sup) = &self.supervisor {
            sup.request_sync_async(account_id, None, false)
        } else {
            run_account_sync(
                &self.service,
                self.sync_executor.as_ref(),
                account_id,
            )
        }
    }

    pub fn trigger_account_sync_request(
        &self,
        req: &TriggerAccountSyncRequest,
    ) -> Result<TriggerSyncResponseDto, CoreError> {
        if let Some(sup) = &self.supervisor {
            sup.request_sync_async(
                req.account_id.as_deref(),
                req.folder_role,
                req.fetch_older,
            )
        } else {
            run_account_sync(
                &self.service,
                self.sync_executor.as_ref(),
                req.account_id.as_deref(),
            )
        }
    }

    pub fn reset_message_cache(
        &self,
        req: &ResetMessageCacheRequest,
    ) -> Result<ResetMessageCacheResponseDto, CoreError> {
        let cleared_checkpoints = self
            .service
            .clear_sync_checkpoints(req.account_id.as_deref())?;
        let sync = self.trigger_account_sync(req.account_id.as_deref())?;
        Ok(ResetMessageCacheResponseDto {
            cleared_checkpoints,
            sync,
        })
    }

    pub fn list_folder_sync_states(
        &self,
        req: &ListFolderSyncStatesRequest,
    ) -> Result<ListFolderSyncStatesResponseDto, CoreError> {
        self.service.list_folder_sync_states(req)
    }

    pub fn list_messages(
        &self,
        req: &ListMessagesRequest,
    ) -> Result<MessageListResponseDto, CoreError> {
        self.service.list_messages(req)
    }

    pub fn search_messages(
        &self,
        req: &SearchMessagesRequest,
    ) -> Result<Vec<MessageSearchHitDto>, CoreError> {
        self.service.search_messages_filtered(req)
    }

    pub fn get_message_detail(
        &self,
        message_id: &str,
    ) -> Result<MessageDetailDto, CoreError> {
        self.service.get_message_detail(message_id)
    }

    pub fn get_thread_messages(
        &self,
        req: &tuulik_core::GetThreadMessagesRequest,
    ) -> Result<tuulik_core::ThreadMessagesResponseDto, CoreError> {
        let resp = self.service.get_thread_messages(req)?;
        if let Some(sup) = &self.supervisor
            && let Some(first) = resp.messages.first()
        {
            let has_sent_state = self
                .service
                .list_folder_sync_states(
                    &tuulik_core::ListFolderSyncStatesRequest {
                        account_id: Some(first.account_id.clone()),
                    },
                )
                .ok()
                .is_some_and(|list| {
                    list.states
                        .iter()
                        .any(|s| s.folder_role == tuulik_core::FolderRole::Sent)
                });
            if !has_sent_state {
                let _ = sup.request_sync_async(
                    Some(&first.account_id),
                    Some(tuulik_core::FolderRole::Sent),
                    false,
                );
            }
        }
        Ok(resp)
    }

    pub fn translate_message(
        &self,
        req: &tuulik_core::TranslateMessageRequest,
    ) -> Result<tuulik_core::MessageTranslationDto, CoreError> {
        crate::translation::translate_message_blocking(&self.service, req)
    }

    pub fn get_message_translation(
        &self,
        req: &tuulik_core::GetMessageTranslationRequest,
    ) -> Result<Option<tuulik_core::MessageTranslationDto>, CoreError> {
        self.service.get_message_translation(req)
    }

    pub fn get_message_translated_html(
        &self,
        message_id: &str,
        target_lang: &str,
        mask_otp: bool,
    ) -> Result<Option<String>, CoreError> {
        self.service.get_message_translated_html_with_options(
            message_id,
            target_lang,
            mask_otp,
        )
    }

    pub fn list_assistant_threads(
        &self,
        req: &tuulik_core::ListAssistantThreadsRequest,
    ) -> Result<Vec<tuulik_core::AssistantThreadSummaryDto>, CoreError> {
        self.service.list_assistant_threads(req)
    }

    pub fn get_assistant_thread(
        &self,
        thread_id: &str,
    ) -> Result<tuulik_core::AssistantThreadDetailDto, CoreError> {
        self.service.get_assistant_thread(thread_id)
    }

    pub fn create_assistant_thread(
        &self,
        req: &tuulik_core::CreateAssistantThreadRequest,
    ) -> Result<tuulik_core::AssistantThreadSummaryDto, CoreError> {
        self.service.create_assistant_thread(req)
    }

    pub fn delete_assistant_thread(
        &self,
        thread_id: &str,
    ) -> Result<tuulik_core::DeleteAssistantThreadResponseDto, CoreError> {
        self.service.delete_assistant_thread(thread_id)
    }

    pub fn revert_assistant_message(
        &self,
        req: &tuulik_core::RevertAssistantMessageRequest,
    ) -> Result<tuulik_core::RevertAssistantMessageResponseDto, CoreError> {
        self.service.revert_assistant_message(req)
    }

    pub fn send_assistant_message(
        &self,
        req: &tuulik_core::SendAssistantMessageRequest,
    ) -> Result<tuulik_core::SendAssistantMessageResponseDto, CoreError> {
        self.resolve_assistant_runtime()?
            .send_assistant_message(req)
    }

    pub fn cancel_assistant_run(
        &self,
        run_id: &str,
    ) -> Result<tuulik_core::CancelAssistantRunResponseDto, CoreError> {
        let cancelled = self
            .resolve_assistant_runtime()?
            .cancel_assistant_run(run_id);
        Ok(tuulik_core::CancelAssistantRunResponseDto { cancelled })
    }

    pub fn execute_assistant_a2ui_action(
        &self,
        req: &tuulik_core::ExecuteAssistantA2uiActionRequest,
    ) -> Result<tuulik_core::ExecuteAssistantA2uiActionResponseDto, CoreError>
    {
        let _in_flight_guard = if let Some(guard_key) =
            build_a2ui_surface_guard_key(
                req.assistant_message_id.as_deref(),
                &req.surface_id,
            ) {
            let Some(guard) = InFlightProposalGuard::try_acquire(
                &self.in_flight_a2ui_surfaces,
                &guard_key,
            ) else {
                return Err(CoreError::Conflict(
                    "该卡片操作正在执行中，请勿重复提交".to_owned(),
                ));
            };
            Some(guard)
        } else {
            None
        };

        if let Some(existing) =
            self.service.get_assistant_surface_action_state(
                req.assistant_message_id.as_deref(),
                &req.surface_id,
            )?
            && !existing.undone
            && matches!(
                existing.status.as_str(),
                "executed" | "queued_for_approval"
            )
        {
            return Ok(tuulik_core::ExecuteAssistantA2uiActionResponseDto {
                status: existing.status,
                message: existing.message,
                undo_token: existing.undo_token,
                approval_id: existing.approval_id,
                already_executed: true,
            });
        }

        let (canonical_action, _) =
            crate::assistant::normalize_assistant_a2ui_action(req)?;
        let resp = self.execute_assistant_a2ui_action_inner(req)?;
        if matches!(resp.status.as_str(), "executed" | "queued_for_approval")
            && let Err(persist_err) =
                self.service.record_assistant_surface_action_state(
                    req.assistant_message_id.as_deref(),
                    &req.surface_id,
                    &canonical_action,
                    &resp.status,
                    &resp.message,
                    resp.undo_token.clone(),
                    resp.approval_id.clone(),
                )
        {
            tracing::warn!(
                error = %persist_err,
                surface_id = %req.surface_id,
                "failed to persist A2UI surface action state"
            );
        }
        Ok(resp)
    }

    fn execute_assistant_a2ui_action_inner(
        &self,
        req: &tuulik_core::ExecuteAssistantA2uiActionRequest,
    ) -> Result<tuulik_core::ExecuteAssistantA2uiActionResponseDto, CoreError>
    {
        if req.confirmed_in_ui {
            let (action, args) =
                crate::assistant::normalize_assistant_a2ui_action(req)?;
            let args_snapshot = args.clone();
            match action.as_str() {
                "send_email" => {
                    let send_req: tuulik_core::mcp::types::McpSendEmailRequest =
                        serde_json::from_value(args).map_err(|err| {
                            CoreError::InvalidInput(format!(
                                "invalid send_email payload: {err}"
                            ))
                        })?;
                    let (prepared, account_email) = self
                        .service
                        .prepare_direct_confirmed_send_email(&send_req)?;
                    let send_res = self.send_mail_executor.send_mail(
                        &self.service,
                        self.quick_reply_executor.sync_executor(),
                        &prepared,
                    );
                    return match send_res {
                        Ok(resp) => {
                            if let Err(audit_err) = self
                                .service
                                .record_direct_confirmed_send_email_audit(
                                    &account_email,
                                    &prepared,
                                    Ok(&resp),
                                )
                            {
                                tracing::warn!(
                                    error = %audit_err,
                                    "failed to record direct confirmed send_email audit log"
                                );
                            }
                            let recipient =
                                prepared.to.first().map_or("", String::as_str);
                            Ok(
                                tuulik_core::ExecuteAssistantA2uiActionResponseDto {
                                    status: "executed".to_owned(),
                                    message: format!("邮件已发送至 {recipient}"),
                                    undo_token: None,
                                    approval_id: None,
                                    already_executed: false,
                                },
                            )
                        }
                        Err(err) => {
                            let err_msg = err.to_string();
                            if let Err(audit_err) = self
                                .service
                                .record_direct_confirmed_send_email_audit(
                                    &account_email,
                                    &prepared,
                                    Err(&err_msg),
                                )
                            {
                                tracing::warn!(
                                    error = %audit_err,
                                    "failed to record direct confirmed send_email failure audit log"
                                );
                            }
                            Err(err)
                        }
                    };
                }
                "archive_messages" | "trash_messages" | "expunge_messages" => {
                    let cleanup_action = match action.as_str() {
                        "archive_messages" => {
                            tuulik_core::CleanupAction::Archive
                        }
                        "trash_messages" => tuulik_core::CleanupAction::Trash,
                        _ => tuulik_core::CleanupAction::Expunge,
                    };
                    let parsed: tuulik_core::McpTrashMessagesRequest =
                        serde_json::from_value(args).map_err(|err| {
                            CoreError::InvalidInput(format!(
                                "invalid {action} payload: {err}"
                            ))
                        })?;
                    let outcome =
                        self.service.execute_assistant_confirmed_cleanup(
                            &parsed.message_ids,
                            cleanup_action,
                            parsed.reason.as_deref(),
                            true,
                        )?;
                    if outcome.affected_count > 0 {
                        self.emit_acp_mutation(
                            "cleanupExecuted",
                            outcome.message_ids,
                        );
                    }
                    let mut msg =
                        crate::assistant::format_a2ui_action_result_message(
                            &action,
                            &args_snapshot,
                            None,
                            Some(outcome.affected_count),
                        );
                    if outcome.skipped_count > 0 {
                        use std::fmt::Write as _;
                        let _ = write!(
                            msg,
                            "（已跳过 {} 封受保护邮件）",
                            outcome.skipped_count
                        );
                    }
                    return Ok(
                        tuulik_core::ExecuteAssistantA2uiActionResponseDto {
                            status: "executed".to_owned(),
                            message: msg,
                            undo_token: outcome.undo_token,
                            approval_id: None,
                            already_executed: false,
                        },
                    );
                }
                "bulk_cross_category_delete" => {
                    let parsed: tuulik_core::McpBulkCrossCategoryDeleteRequest =
                        serde_json::from_value(args).map_err(|err| {
                            CoreError::InvalidInput(format!(
                                "invalid bulk_cross_category_delete payload: {err}"
                            ))
                        })?;
                    let cleanup_action = parsed
                        .action
                        .unwrap_or(tuulik_core::CleanupAction::Trash);
                    if cleanup_action == tuulik_core::CleanupAction::Archive {
                        return Err(CoreError::InvalidInput(
                            "bulk_cross_category_delete only accepts `trash` or `expunge`"
                                .to_owned(),
                        ));
                    }
                    let outcome =
                        self.service.execute_assistant_confirmed_cleanup(
                            &parsed.message_ids,
                            cleanup_action,
                            parsed.reason.as_deref(),
                            true,
                        )?;
                    if outcome.affected_count > 0 {
                        self.emit_acp_mutation(
                            "cleanupExecuted",
                            outcome.message_ids,
                        );
                    }
                    let mut msg =
                        crate::assistant::format_a2ui_action_result_message(
                            &action,
                            &args_snapshot,
                            None,
                            Some(outcome.affected_count),
                        );
                    if outcome.skipped_count > 0 {
                        use std::fmt::Write as _;
                        let _ = write!(
                            msg,
                            "（已跳过 {} 封受保护邮件）",
                            outcome.skipped_count
                        );
                    }
                    return Ok(
                        tuulik_core::ExecuteAssistantA2uiActionResponseDto {
                            status: "executed".to_owned(),
                            message: msg,
                            undo_token: outcome.undo_token,
                            approval_id: None,
                            already_executed: false,
                        },
                    );
                }
                "classify_messages" => {
                    let parsed: tuulik_core::McpClassifyMessagesRequest =
                        serde_json::from_value(args).map_err(|err| {
                            CoreError::InvalidInput(format!(
                                "invalid classify_messages payload: {err}"
                            ))
                        })?;
                    let res =
                        self.service.assistant_classify_messages(&parsed)?;
                    if res.updated_count > 0 {
                        self.emit_acp_mutation(
                            "triageUpdated",
                            parsed.message_ids,
                        );
                    }
                    return Ok(
                        tuulik_core::ExecuteAssistantA2uiActionResponseDto {
                            status: "executed".to_owned(),
                            message:
                                crate::assistant::format_a2ui_action_result_message(
                                    &action,
                                    &args_snapshot,
                                    None,
                                    Some(res.updated_count),
                                ),
                            undo_token: Some(res.undo_token),
                            approval_id: None,
                            already_executed: false,
                        },
                    );
                }
                "mark_rule" => {
                    let parsed: tuulik_core::McpMarkRuleRequest =
                        serde_json::from_value(args).map_err(|err| {
                            CoreError::InvalidInput(format!(
                                "invalid mark_rule payload: {err}"
                            ))
                        })?;
                    let res = self.service.assistant_mark_rule(&parsed)?;
                    return Ok(
                        tuulik_core::ExecuteAssistantA2uiActionResponseDto {
                            status: "executed".to_owned(),
                            message:
                                crate::assistant::format_a2ui_action_result_message(
                                    &action,
                                    &args_snapshot,
                                    None,
                                    Some(1),
                                ),
                            undo_token: Some(res.undo_token),
                            approval_id: None,
                            already_executed: false,
                        },
                    );
                }
                "create_category" => {
                    let parsed: tuulik_core::McpCreateCategoryRequest =
                        serde_json::from_value(args).map_err(|err| {
                            CoreError::InvalidInput(format!(
                                "invalid create_category payload: {err}"
                            ))
                        })?;
                    let res =
                        self.service.assistant_create_category(&parsed)?;
                    return Ok(
                        tuulik_core::ExecuteAssistantA2uiActionResponseDto {
                            status: "executed".to_owned(),
                            message:
                                crate::assistant::format_a2ui_action_result_message(
                                    &action,
                                    &args_snapshot,
                                    None,
                                    Some(1),
                                ),
                            undo_token: Some(res.undo_token),
                            approval_id: None,
                            already_executed: false,
                        },
                    );
                }
                "update_category" => {
                    let parsed: tuulik_core::McpUpdateCategoryRequest =
                        serde_json::from_value(args).map_err(|err| {
                            CoreError::InvalidInput(format!(
                                "invalid update_category payload: {err}"
                            ))
                        })?;
                    let _ = self.service.update_category_with_actor(
                        &UpdateCategoryRequest {
                            category_id: parsed.category_id,
                            name: parsed.name,
                            description_prompt: parsed.description_prompt,
                            default_urgency: parsed.default_urgency,
                            default_merge: parsed.default_merge,
                            color_token: parsed.color_token,
                            sort_order: parsed.sort_order,
                        },
                        "user_assistant_confirm",
                    )?;
                    return Ok(
                        tuulik_core::ExecuteAssistantA2uiActionResponseDto {
                            status: "executed".to_owned(),
                            message:
                                crate::assistant::format_a2ui_action_result_message(
                                    &action,
                                    &args_snapshot,
                                    None,
                                    Some(1),
                                ),
                            undo_token: None,
                            approval_id: None,
                            already_executed: false,
                        },
                    );
                }
                "delete_category" => {
                    let parsed: tuulik_core::McpDeleteCategoryRequest =
                        serde_json::from_value(args).map_err(|err| {
                            CoreError::InvalidInput(format!(
                                "invalid delete_category payload: {err}"
                            ))
                        })?;
                    let _ = self.service.delete_category_with_actor(
                        &DeleteCategoryRequest {
                            category_id: parsed.category_id,
                            fallback_category_id: parsed.fallback_category_id,
                        },
                        "user_assistant_confirm",
                    )?;
                    return Ok(
                        tuulik_core::ExecuteAssistantA2uiActionResponseDto {
                            status: "executed".to_owned(),
                            message:
                                crate::assistant::format_a2ui_action_result_message(
                                    &action,
                                    &args_snapshot,
                                    None,
                                    Some(1),
                                ),
                            undo_token: None,
                            approval_id: None,
                            already_executed: false,
                        },
                    );
                }
                "high_risk_unsubscribe" => {
                    let parsed: tuulik_core::McpHighRiskUnsubscribeRequest =
                        serde_json::from_value(args).map_err(|err| {
                            CoreError::InvalidInput(format!(
                                "invalid high_risk_unsubscribe payload: {err}"
                            ))
                        })?;
                    let info =
                        self.service.prepare_direct_confirmed_unsubscribe(
                            &parsed.message_id,
                        )?;
                    let resp = self.unsubscribe_executor.unsubscribe(&info);
                    let _ = self.service.record_unsubscribe_audit(
                        &info.message_id,
                        &resp,
                        "user_assistant_confirm",
                    )?;
                    if matches!(
                        resp.status,
                        tuulik_core::UnsubscribeStatus::Failed
                            | tuulik_core::UnsubscribeStatus::Unsupported
                    ) {
                        return Err(CoreError::Adapter(resp.message));
                    }
                    return Ok(
                        tuulik_core::ExecuteAssistantA2uiActionResponseDto {
                            status: "executed".to_owned(),
                            message:
                                crate::assistant::format_a2ui_action_result_message(
                                    &action,
                                    &args_snapshot,
                                    None,
                                    Some(1),
                                ),
                            undo_token: None,
                            approval_id: None,
                            already_executed: false,
                        },
                    );
                }
                other => {
                    return Err(CoreError::InvalidInput(format!(
                        "disallowed A2UI action `{other}`"
                    )));
                }
            }
        }
        self.resolve_assistant_runtime()?
            .execute_assistant_a2ui_action(req)
    }

    pub fn record_assistant_repair_lesson(
        &self,
        req: &tuulik_core::RecordAssistantRepairLessonRequest,
    ) -> Result<tuulik_core::RecordAssistantRepairLessonResponseDto, CoreError>
    {
        self.service.record_assistant_repair_lesson(req)
    }

    pub fn get_privacy_settings(
        &self,
    ) -> Result<tuulik_core::PrivacySettingsDto, CoreError> {
        self.service.get_privacy_settings()
    }

    pub fn save_privacy_settings(
        &self,
        settings: &tuulik_core::PrivacySettingsDto,
    ) -> Result<tuulik_core::PrivacySettingsDto, CoreError> {
        self.service.save_privacy_settings(*settings)
    }

    pub fn get_message_otp_display(
        &self,
        message_id: &str,
    ) -> Result<tuulik_core::MessageOtpDisplayDto, CoreError> {
        self.service.get_message_otp_display(message_id)
    }

    pub fn mark_message_read(
        &self,
        message_id: &str,
        is_read: bool,
    ) -> Result<MarkMessageReadResponseDto, CoreError> {
        let resp = self.service.mark_message_read(message_id, is_read)?;
        self.emit_acp_mutation("readStateChanged", vec![message_id.to_owned()]);
        Ok(resp)
    }

    pub fn render_message_html(
        &self,
        message_id: &str,
        allow_remote_images: bool,
        mask_otp: bool,
    ) -> Result<RenderedMessageHtmlDto, CoreError> {
        self.service.render_message_html_with_options(
            message_id,
            allow_remote_images,
            mask_otp,
        )
    }

    pub fn get_folder_counts(
        &self,
        account_id: Option<&str>,
    ) -> Result<FolderCountsDto, CoreError> {
        self.service.get_folder_counts(account_id)
    }

    pub fn set_message_starred(
        &self,
        req: &SetMessageStarredRequest,
    ) -> Result<SetMessageStarredResponseDto, CoreError> {
        let resp = self.service.set_message_starred(req)?;
        if resp.updated_count > 0 {
            self.emit_acp_mutation("starredChanged", req.message_ids.clone());
        }
        Ok(resp)
    }

    pub fn restore_messages(
        &self,
        req: &RestoreMessagesRequest,
    ) -> Result<MessageFolderActionResponseDto, CoreError> {
        let resp = self.service.restore_messages(req)?;
        if resp.affected_count > 0 {
            self.emit_acp_mutation("restored", req.message_ids.clone());
        }
        Ok(resp)
    }

    pub fn report_spam(
        &self,
        req: &ReportSpamRequest,
    ) -> Result<MessageFolderActionResponseDto, CoreError> {
        let resp = self.service.report_spam(req)?;
        if resp.affected_count > 0 {
            self.emit_acp_mutation("reportedSpam", req.message_ids.clone());
        }
        Ok(resp)
    }

    pub fn mark_not_spam(
        &self,
        req: &MarkNotSpamRequest,
    ) -> Result<MessageFolderActionResponseDto, CoreError> {
        let resp = self.service.mark_not_spam(req)?;
        if resp.affected_count > 0 {
            self.emit_acp_mutation("markedNotSpam", req.message_ids.clone());
        }
        Ok(resp)
    }

    pub async fn test_account_connection_async(
        &self,
        req: &TestAccountConnectionRequest,
    ) -> TestAccountConnectionResponseDto {
        self.connection_tester.test_connection(req).await
    }

    pub fn test_account_connection(
        &self,
        req: &TestAccountConnectionRequest,
    ) -> TestAccountConnectionResponseDto {
        match block_on_isolated(self.connection_tester.test_connection(req)) {
            Ok(resp) => resp,
            Err(err) => TestAccountConnectionResponseDto {
                ok: false,
                imap_latency_ms: None,
                detected_capabilities: Vec::new(),
                message: format!(
                    "failed initializing async IMAP probe runtime: {err}"
                ),
            },
        }
    }

    fn resolve_oauth_login_request(
        &self,
        req: &StartOAuthLoginRequest,
    ) -> Result<StartOAuthLoginRequest, StartOAuthLoginResponseDto> {
        let Some(account_id) = req
            .account_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return Ok(req.clone());
        };
        let account =
            match self.service.list_account_sync_records(Some(account_id)) {
                Ok(mut rows) => rows.pop(),
                Err(err) => {
                    return Err(StartOAuthLoginResponseDto {
                        status: OAuthLoginStatus::Failed,
                        email: None,
                        access_token_expires_at: None,
                        token_payload_json: None,
                        message: format!(
                            "failed loading account `{account_id}`: {err}"
                        ),
                    });
                }
            };
        let Some(account) = account else {
            return Err(StartOAuthLoginResponseDto {
                status: OAuthLoginStatus::Failed,
                email: None,
                access_token_expires_at: None,
                token_payload_json: None,
                message: format!("account `{account_id}` not found"),
            });
        };
        let mut resolved = req.clone();
        resolved.provider_id = account.provider_id;
        resolved.email_hint = Some(account.email);
        Ok(resolved)
    }

    pub async fn start_oauth_login_async(
        &self,
        req: &StartOAuthLoginRequest,
    ) -> StartOAuthLoginResponseDto {
        let resolved = match self.resolve_oauth_login_request(req) {
            Ok(resolved) => resolved,
            Err(resp) => return resp,
        };
        self.oauth_login_runner
            .start_oauth_login_with_events(&resolved, self.active_event_bus())
            .await
    }

    pub fn start_oauth_login(
        &self,
        req: &StartOAuthLoginRequest,
    ) -> StartOAuthLoginResponseDto {
        let resolved = match self.resolve_oauth_login_request(req) {
            Ok(resolved) => resolved,
            Err(resp) => return resp,
        };
        match block_on_isolated(
            self.oauth_login_runner.start_oauth_login_with_events(
                &resolved,
                self.active_event_bus(),
            ),
        ) {
            Ok(resp) => resp,
            Err(err) => StartOAuthLoginResponseDto {
                status: OAuthLoginStatus::Failed,
                email: None,
                access_token_expires_at: None,
                token_payload_json: None,
                message: format!(
                    "failed initializing async OAuth2 runtime: {err}"
                ),
            },
        }
    }

    pub fn cancel_oauth_login(
        &self,
        session_id: &str,
    ) -> CancelOAuthLoginResponseDto {
        CancelOAuthLoginResponseDto {
            cancelled: self.oauth_login_runner.cancel_oauth_login(session_id),
        }
    }

    pub fn get_ai_config(&self) -> Result<AiEngineConfigDto, CoreError> {
        self.service.get_ai_config()
    }

    pub fn save_ai_config(
        &self,
        config: &AiEngineConfigDto,
    ) -> Result<AiEngineConfigDto, CoreError> {
        if config.generative_slot.provider == GenerativeSlotProvider::LocalLlm {
            let target_model = config.generative_slot.model.trim();
            let model_opt = (!target_model.is_empty()).then_some(target_model);
            let installed = self
                .local_llm_manager
                .as_ref()
                .is_some_and(|mgr| mgr.is_model_installed(model_opt));
            if !installed {
                let existing = self.service.get_ai_config()?;
                let non_generative_only_change = existing.generative_slot
                    == config.generative_slot
                    && (existing.decision_slot != config.decision_slot
                        || existing.global_preference_prompt
                            != config.global_preference_prompt
                        || existing.otp_bypass_silent
                            != config.otp_bypass_silent);
                if !non_generative_only_change {
                    return Err(CoreError::InvalidInput(
                        "内置本地模型尚未下载，请先下载一档模型后再启用该预设"
                            .to_owned(),
                    ));
                }
            }
        }

        let saved = self.service.save_ai_config(config)?;
        if let Some(mgr) = &self.laya_manager {
            if saved.decision_slot.enabled
                && saved.decision_slot.provider
                    == DecisionSlotProvider::LayaLocal
            {
                if let Err(err) = mgr.ensure_server_started() {
                    tracing::debug!(
                        error = %err,
                        "Laya ONNX server not started on config save"
                    );
                }
            } else {
                mgr.stop_server();
            }
        }
        if let Some(mgr) = &self.local_llm_manager {
            if saved.generative_slot.provider
                == GenerativeSlotProvider::LocalLlm
            {
                if let Some(tier) = tuulik_core::LocalLlmTier::from_model_id(
                    &saved.generative_slot.model,
                ) && mgr.is_model_installed(Some(tier.model_id()))
                {
                    mgr.set_active_tier(Some(tier));
                }
            } else {
                mgr.set_active_tier(None);
                mgr.stop_server();
            }
        }
        Ok(saved)
    }

    pub fn get_laya_runtime_status(&self) -> LayaRuntimeStatusDto {
        if let Some(mgr) = &self.laya_manager {
            mgr.status()
        } else {
            LayaRuntimeStatusDto {
                installed: false,
                running: false,
                downloading: false,
                variant: None,
                endpoint: DEFAULT_LAYA_ENDPOINT.to_owned(),
                model_name: tuulik_core::DEFAULT_LAYA_MODEL.to_owned(),
                disk_bytes: 0,
                ort_ready: false,
                last_error: None,
                progress_stage: None,
                progress_percent: None,
                downloaded_bytes: None,
                total_bytes: None,
            }
        }
    }

    pub fn download_laya_model(
        &self,
        req: &DownloadLayaModelRequest,
    ) -> DownloadLayaModelResponseDto {
        if let Some(mgr) = &self.laya_manager {
            mgr.start_download(req)
        } else {
            DownloadLayaModelResponseDto {
                started: false,
                message: "Laya manager is not initialized in this runtime"
                    .to_owned(),
            }
        }
    }

    pub fn cancel_laya_download(&self) -> CancelLayaDownloadResponseDto {
        CancelLayaDownloadResponseDto {
            cancelled: self
                .laya_manager
                .as_ref()
                .is_some_and(|mgr| mgr.cancel_download().cancelled),
        }
    }

    pub fn delete_laya_model(
        &self,
    ) -> Result<DeleteLayaModelResponseDto, CoreError> {
        if let Some(mgr) = &self.laya_manager {
            mgr.delete_model().map_err(CoreError::Adapter)
        } else {
            Ok(DeleteLayaModelResponseDto { deleted: false })
        }
    }

    pub fn get_local_llm_runtime_status(&self) -> LocalLlmRuntimeStatusDto {
        if let Some(mgr) = &self.local_llm_manager {
            mgr.status()
        } else {
            LocalLlmRuntimeStatusDto {
                installed: false,
                running: false,
                downloading: false,
                active_tier: None,
                installed_tiers: Vec::new(),
                downloading_tier: None,
                endpoint: DEFAULT_LOCAL_LLM_ENDPOINT.to_owned(),
                model_name: String::new(),
                disk_bytes: 0,
                runtime_ready: false,
                last_error: None,
                progress_stage: None,
                progress_percent: None,
                downloaded_bytes: None,
                total_bytes: None,
            }
        }
    }

    pub fn download_local_llm(
        &self,
        req: &DownloadLocalLlmRequest,
    ) -> DownloadLocalLlmResponseDto {
        if let Some(mgr) = &self.local_llm_manager {
            mgr.start_download(req)
        } else {
            DownloadLocalLlmResponseDto {
                started: false,
                message: "Local LLM manager is not initialized in this runtime"
                    .to_owned(),
            }
        }
    }

    pub fn cancel_local_llm_download(
        &self,
    ) -> CancelLocalLlmDownloadResponseDto {
        CancelLocalLlmDownloadResponseDto {
            cancelled: self
                .local_llm_manager
                .as_ref()
                .is_some_and(|mgr| mgr.cancel_download().cancelled),
        }
    }

    pub fn delete_local_llm(
        &self,
        req: &DeleteLocalLlmRequest,
    ) -> Result<DeleteLocalLlmResponseDto, CoreError> {
        if let Some(mgr) = &self.local_llm_manager {
            mgr.delete_model(req).map_err(CoreError::Adapter)
        } else {
            Ok(DeleteLocalLlmResponseDto { deleted: false })
        }
    }

    pub fn probe_ai_slot(
        &self,
        req: &ProbeAiSlotRequest,
    ) -> Result<ProbeAiSlotResponseDto, CoreError> {
        let config = self.service.get_ai_config()?;
        let cred_id = match req.slot {
            tuulik_core::AiSlotKind::Decision => {
                config.decision_slot.credential_id.as_deref()
            }
            tuulik_core::AiSlotKind::Generative => {
                config.generative_slot.credential_id.as_deref()
            }
        };
        let secret_res = match cred_id.map(str::trim).filter(|s| !s.is_empty())
        {
            Some(id) => self.service.get_ai_credential_secret(id),
            None => Ok(None),
        };
        Ok(match secret_res {
            Ok(secret) => probe_ai_slot_sync_with_secret(
                &config,
                secret,
                req,
                &CancelToken::new(),
                DEFAULT_PROBE_TIMEOUT,
            ),
            Err(err) => {
                let provider = match req.slot {
                    tuulik_core::AiSlotKind::Decision => {
                        config.decision_slot.provider.as_str().to_owned()
                    }
                    tuulik_core::AiSlotKind::Generative => {
                        config.generative_slot.provider.as_str().to_owned()
                    }
                };
                let model = req
                    .model_override
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map_or_else(
                        || match req.slot {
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
                    slot: req.slot,
                    provider,
                    model,
                    latency_ms: 0,
                    message: err.to_string(),
                    available_models: Vec::new(),
                    auth_status: None,
                    auth_methods: Vec::new(),
                    login_command: None,
                }
            }
        })
    }

    pub fn list_ai_models(
        &self,
        req: &ListAiModelsRequest,
    ) -> Result<ListAiModelsResponseDto, CoreError> {
        let has_inline = req
            .api_key
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        let stored_secret = if has_inline {
            None
        } else if let Some(id) = req
            .credential_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            self.service.get_ai_credential_secret(id)?
        } else {
            None
        };
        list_ai_models_sync_with_secret(
            req,
            stored_secret,
            &CancelToken::new(),
            DEFAULT_PROBE_TIMEOUT,
        )
        .map_err(|err| CoreError::InvalidInput(err.to_string()))
    }

    pub fn triage_all_messages(
        &self,
        req: &TriageAllMessagesRequest,
    ) -> Result<TriageAllMessagesResponseDto, CoreError> {
        {
            let guard = self.batch_triage_state.lock().map_err(|_| {
                CoreError::Adapter("batch triage lock poisoned".to_owned())
            })?;
            if let Some(active) = guard.as_ref() {
                return Ok(TriageAllMessagesResponseDto {
                    started: false,
                    job_id: Some(active.job_id.clone()),
                    total: 0,
                    ai_configured: true,
                    message: "已有批量 AI 分类任务正在运行".to_owned(),
                });
            }
        }

        if !crate::triage_pipeline::is_ai_configured_for_triage(&self.service)?
        {
            return Ok(TriageAllMessagesResponseDto {
                started: false,
                job_id: None,
                total: 0,
                ai_configured: false,
                message:
                    "尚未配置 AI 模型，请前往设置配置生成式模型或本地 Laya 模型后再试。"
                        .to_owned(),
            });
        }

        let scope = req.resolved_scope();
        let raw_total = self.service.count_messages_for_batch_triage(
            req.account_id.as_deref(),
            scope,
        )?;
        let total = req.limit.map_or(raw_total, |l| raw_total.min(l.max(1)));
        if total == 0 {
            return Ok(TriageAllMessagesResponseDto {
                started: false,
                job_id: None,
                total: 0,
                ai_configured: true,
                message: "当前没有需要分类的邮件。".to_owned(),
            });
        }

        let job_id = format!("triage-{}", uuid::Uuid::new_v4());
        let cancel_token = tuulik_ai::CancelToken::new();
        let initial_status = BatchTriageStatusDto {
            running: true,
            job_id: Some(job_id.clone()),
            scope: Some(scope),
            processed: 0,
            total,
            succeeded: 0,
            failed: 0,
        };
        let status_ref = Arc::new(Mutex::new(initial_status));
        {
            let mut guard = self.batch_triage_state.lock().map_err(|_| {
                CoreError::Adapter("batch triage lock poisoned".to_owned())
            })?;
            if let Some(active) = guard.as_ref() {
                return Ok(TriageAllMessagesResponseDto {
                    started: false,
                    job_id: Some(active.job_id.clone()),
                    total: 0,
                    ai_configured: true,
                    message: "已有批量 AI 分类任务正在运行".to_owned(),
                });
            }
            *guard = Some(ActiveBatchTriage {
                job_id: job_id.clone(),
                cancel: cancel_token.clone(),
                status: status_ref.clone(),
            });
        }

        let service = self.service.clone();
        let event_bus = self.active_event_bus().cloned();
        let acp_dispatcher = self.acp_dispatcher.clone();
        let state_ref = self.batch_triage_state.clone();
        let job_id_thread = job_id.clone();
        let account_id_thread = req.account_id.clone();
        let explicit_limit = req.limit.map(|l| l.max(1));

        if let Err(err) = std::thread::Builder::new()
            .name("tuulik-batch-triage".to_owned())
            .spawn(move || {
                let _guard = ActiveBatchTriageGuard {
                    state: state_ref,
                    job_id: job_id_thread.clone(),
                };
                let publish = |processed: u32,
                               succeeded: u32,
                               failed: u32,
                               done: bool,
                               cancelled: bool,
                               error: Option<String>| {
                    if let Ok(mut st) = status_ref.lock() {
                        st.running = !done;
                        st.processed = processed;
                        st.succeeded = succeeded;
                        st.failed = failed;
                    }
                    if let Some(bus) = &event_bus {
                        bus.publish(
                            crate::sync_supervisor::DaemonEvent::BatchTriageProgress {
                                job_id: job_id_thread.clone(),
                                processed,
                                total,
                                succeeded,
                                failed,
                                done,
                                cancelled,
                                error,
                            },
                        );
                    }
                };
                publish(0, 0, 0, false, false, None);

                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    publish(
                        0,
                        0,
                        total,
                        true,
                        false,
                        Some("failed creating async batch triage runtime".to_owned()),
                    );
                    return;
                };

                let page_size = 100_u32;
                let mut pipeline = crate::triage_pipeline::TriagePipeline::new(
                    service.clone(),
                    Arc::new(crate::triage_pipeline::NoopBellDispatchSink),
                );
                if let Some(acp) = acp_dispatcher {
                    pipeline = pipeline.with_acp_dispatcher(acp);
                }

                let mut cursor: Option<(i64, String)> = None;
                let mut base_processed = 0_u32;
                let mut base_succeeded = 0_u32;
                let mut base_failed = 0_u32;
                let mut cancelled = false;
                let mut last_error: Option<String> = None;

                loop {
                    if cancel_token.is_cancelled() {
                        cancelled = true;
                        break;
                    }
                    let remaining_cap = explicit_limit
                        .map_or(page_size, |lim| {
                            lim.saturating_sub(base_processed)
                        });
                    if explicit_limit.is_some() && remaining_cap == 0 {
                        break;
                    }
                    let fetch_size = remaining_cap.min(page_size);
                    let page = match service.list_triage_snapshots_page(
                        account_id_thread.as_deref(),
                        scope,
                        cursor.as_ref().map(|(ts, id)| (*ts, id.as_str())),
                        fetch_size,
                    ) {
                        Ok(p) => p,
                        Err(err) => {
                            publish(
                                base_processed,
                                base_succeeded,
                                base_failed,
                                true,
                                false,
                                Some(err.to_string()),
                            );
                            return;
                        }
                    };
                    if page.is_empty() {
                        break;
                    }
                    cursor = page
                        .last()
                        .map(|last| (last.received_at, last.id.clone()));

                    let page_out = rt.block_on(
                        pipeline.triage_messages_batch_with_diagnostics(
                            &page,
                            &cancel_token,
                            |p, s, f| {
                                publish(
                                    base_processed.saturating_add(p),
                                    base_succeeded.saturating_add(s),
                                    base_failed.saturating_add(f),
                                    false,
                                    false,
                                    None,
                                );
                            },
                        ),
                    );
                    base_processed =
                        base_processed.saturating_add(page_out.processed);
                    base_succeeded =
                        base_succeeded.saturating_add(page_out.succeeded);
                    base_failed = base_failed.saturating_add(page_out.failed);
                    if let Some(err) = page_out.last_error {
                        last_error = Some(err);
                    }
                    if page_out.cancelled {
                        cancelled = true;
                        break;
                    }
                    if (page.len() as u32) < fetch_size {
                        break;
                    }
                }

                publish(
                    base_processed,
                    base_succeeded,
                    base_failed,
                    true,
                    cancelled,
                    if base_failed > 0 { last_error } else { None },
                );
            })
        {
            if let Ok(mut guard) = self.batch_triage_state.lock() {
                *guard = None;
            }
            return Err(CoreError::Adapter(format!(
                "failed spawning batch triage worker: {err}"
            )));
        }

        Ok(TriageAllMessagesResponseDto {
            started: true,
            job_id: Some(job_id),
            total,
            ai_configured: true,
            message: format!("已启动 {total} 封邮件的后台 AI 分类"),
        })
    }

    pub fn get_batch_triage_status(&self) -> BatchTriageStatusDto {
        self.batch_triage_state
            .lock()
            .ok()
            .and_then(|guard| {
                guard.as_ref().and_then(|active| {
                    active.status.lock().ok().map(|s| s.clone())
                })
            })
            .unwrap_or_default()
    }

    pub fn cancel_batch_triage(&self) -> CancelBatchTriageResponseDto {
        let cancelled = self
            .batch_triage_state
            .lock()
            .ok()
            .and_then(|guard| {
                guard.as_ref().map(|active| {
                    active.cancel.cancel();
                    true
                })
            })
            .unwrap_or(false);
        CancelBatchTriageResponseDto { cancelled }
    }

    pub fn get_acp_config(&self) -> Result<AcpConfigDto, CoreError> {
        self.service.get_acp_config()
    }

    pub fn save_acp_config(
        &self,
        config: &AcpConfigDto,
    ) -> Result<AcpConfigDto, CoreError> {
        self.service.save_acp_config(config)
    }

    pub fn probe_acp_connection(
        &self,
        config: Option<&AcpConfigDto>,
    ) -> Result<ProbeAcpConnectionResponseDto, CoreError> {
        let effective = match config {
            Some(cfg) => cfg.clone(),
            None => self.service.get_acp_config()?,
        };
        let client_cfg = match AcpClientConfig::from_acp_config(&effective) {
            Ok(cfg) => cfg,
            Err(err) => {
                return Ok(ProbeAcpConnectionResponseDto {
                    ok: false,
                    agent_name: None,
                    agent_version: None,
                    protocol_version: None,
                    latency_ms: 0,
                    message: err.to_string(),
                    authenticated: false,
                    auth_methods: Vec::new(),
                    resolved_command: None,
                    login_command: None,
                });
            }
        };
        let backend = match AcpAgentBackend::new(client_cfg) {
            Ok(backend) => backend,
            Err(err) => {
                return Ok(ProbeAcpConnectionResponseDto {
                    ok: false,
                    agent_name: None,
                    agent_version: None,
                    protocol_version: None,
                    latency_ms: 0,
                    message: err.to_string(),
                    authenticated: false,
                    auth_methods: Vec::new(),
                    resolved_command: None,
                    login_command: None,
                });
            }
        };
        Ok(backend.probe_connection())
    }

    pub fn authenticate_acp_agent(
        &self,
        req: &AuthenticateAcpRequest,
    ) -> Result<AuthenticateAcpResponseDto, CoreError> {
        let effective = match &req.config {
            Some(cfg) => cfg.clone(),
            None => self.service.get_acp_config()?,
        };
        let client_cfg = match AcpClientConfig::from_acp_config(&effective) {
            Ok(cfg) => cfg,
            Err(err) => {
                return Ok(AuthenticateAcpResponseDto {
                    ok: false,
                    authenticated: false,
                    method_id: req.method_id.clone(),
                    message: err.to_string(),
                });
            }
        };
        let backend = match AcpAgentBackend::new(client_cfg) {
            Ok(backend) => backend,
            Err(err) => {
                return Ok(AuthenticateAcpResponseDto {
                    ok: false,
                    authenticated: false,
                    method_id: req.method_id.clone(),
                    message: err.to_string(),
                });
            }
        };
        Ok(backend.authenticate(&req.method_id))
    }

    pub fn launch_ai_cli_login(
        &self,
        req: &LaunchAiCliLoginRequest,
    ) -> Result<LaunchAiCliLoginResponseDto, CoreError> {
        Ok(tuulik_ai::launch_ai_cli_login(req))
    }

    pub fn detect_local_ai_tools(
        &self,
    ) -> Result<DetectLocalAiToolsResponseDto, CoreError> {
        let _ = &self.service;
        detect_local_ai_tools()
            .map_err(|err| CoreError::Adapter(err.to_string()))
    }

    pub fn list_acp_models(
        &self,
        req: &ListAcpModelsRequest,
    ) -> Result<ListAiModelsResponseDto, CoreError> {
        let started = std::time::Instant::now();
        let effective = match &req.config {
            Some(cfg) => cfg.clone(),
            None => self.service.get_acp_config()?,
        };
        let client_cfg = AcpClientConfig::from_acp_config(&effective)
            .map_err(|err| CoreError::InvalidInput(err.to_string()))?;
        let backend = AcpAgentBackend::new(client_cfg)
            .map_err(|err| CoreError::InvalidInput(err.to_string()))?;
        let (models, note) = backend
            .discover_models()
            .map_err(|err| CoreError::Adapter(err.to_string()))?;
        let ids = models.iter().map(|m| m.id.clone()).collect();
        let model_items = models
            .into_iter()
            .map(|m| AiModelOptionDto {
                id: m.id,
                label: m.display_name,
                provider: Some(effective.agent_preset.as_str().to_owned()),
            })
            .collect();
        Ok(ListAiModelsResponseDto {
            models: ids,
            latency_ms: u64::try_from(started.elapsed().as_millis())
                .unwrap_or(u64::MAX),
            model_items,
            note,
        })
    }

    pub fn send_acp_test_event(
        &self,
        req: &TestAcpEventRequest,
    ) -> Result<TestAcpEventResponseDto, CoreError> {
        let started = std::time::Instant::now();
        let effective = match &req.config {
            Some(cfg) => cfg.clone(),
            None => self.service.get_acp_config()?,
        };
        let client_cfg = match AcpClientConfig::from_acp_config(&effective) {
            Ok(cfg) => cfg,
            Err(err) => {
                return Ok(TestAcpEventResponseDto {
                    ok: false,
                    output_text: String::new(),
                    latency_ms: 0,
                    message: err.to_string(),
                });
            }
        };
        let backend = match AcpAgentBackend::new(client_cfg) {
            Ok(backend) => backend,
            Err(err) => {
                return Ok(TestAcpEventResponseDto {
                    ok: false,
                    output_text: String::new(),
                    latency_ms: 0,
                    message: err.to_string(),
                });
            }
        };
        let prompt = crate::acp_dispatcher::format_test_acp_event_prompt(
            &effective.system_prompt,
            req.sample_prompt.as_deref(),
        );
        let turn_req = AgentTurnRequest {
            session_id: format!("acp-test-{}", uuid::Uuid::new_v4()),
            prompt,
            allow_tools: false,
        };
        match backend.execute_turn(&turn_req) {
            Ok(res) => Ok(TestAcpEventResponseDto {
                ok: true,
                output_text: res.output_text,
                latency_ms: u64::from(res.latency_ms),
                message: format!(
                    "ACP test event responded in {}ms",
                    res.latency_ms
                ),
            }),
            Err(err) => Ok(TestAcpEventResponseDto {
                ok: false,
                output_text: String::new(),
                latency_ms: u64::try_from(started.elapsed().as_millis())
                    .unwrap_or(u64::MAX),
                message: err.to_string(),
            }),
        }
    }

    pub fn list_rules(&self) -> Result<RulesListResponseDto, CoreError> {
        self.service.list_rules()
    }

    pub fn mark_message_triage(
        &self,
        req: &MarkMessageTriageRequest,
    ) -> Result<MarkMessageTriageResponseDto, CoreError> {
        let resp = self.service.mark_message_triage(req)?;
        self.emit_acp_mutation("triageUpdated", vec![req.message_id.clone()]);
        Ok(resp)
    }

    pub fn delete_rule(
        &self,
        rule_id: &str,
    ) -> Result<DeleteRuleResponseDto, CoreError> {
        self.service.delete_rule(rule_id)
    }

    pub fn get_notification_policy(
        &self,
    ) -> Result<NotificationPolicyDto, CoreError> {
        self.service.get_notification_policy()
    }

    pub fn save_notification_policy(
        &self,
        policy: &NotificationPolicyDto,
    ) -> Result<NotificationPolicyDto, CoreError> {
        self.service.save_notification_policy(policy)
    }

    pub fn send_quick_reply(
        &self,
        req: &SendQuickReplyRequest,
    ) -> Result<SendQuickReplyResponseDto, CoreError> {
        let bus = self.event_bus.as_ref().or_else(|| {
            self.supervisor
                .as_ref()
                .map(SyncSupervisorHandle::event_bus)
        });
        self.quick_reply_executor
            .execute_blocking(&self.service, bus, req)
    }

    pub fn list_compose_drafts(
        &self,
    ) -> Result<Vec<ComposeDraftDto>, CoreError> {
        self.service.list_compose_drafts(None)
    }

    pub fn save_compose_draft(
        &self,
        req: &SaveComposeDraftRequest,
    ) -> Result<ComposeDraftDto, CoreError> {
        self.service.save_compose_draft(req)
    }

    pub fn delete_compose_draft(
        &self,
        req: &DeleteComposeDraftRequest,
    ) -> Result<DeleteComposeDraftResponseDto, CoreError> {
        let deleted = self.service.delete_compose_draft(&req.draft_id)?;
        Ok(DeleteComposeDraftResponseDto { deleted })
    }

    pub fn send_mail(
        &self,
        req: &SendMailRequest,
    ) -> Result<SendMailResponseDto, CoreError> {
        crate::compose::send_mail_blocking(
            &self.service,
            self.quick_reply_executor.sync_executor(),
            req,
        )
    }

    pub fn download_message_attachment(
        &self,
        req: &DownloadAttachmentRequest,
    ) -> Result<DownloadAttachmentResponseDto, CoreError> {
        let cache_dir = self.resolved_attachment_cache_dir();
        crate::compose::download_message_attachment_blocking(
            &self.service,
            self.quick_reply_executor.sync_executor(),
            &cache_dir,
            req,
        )
    }

    pub fn list_digest_batch_messages(
        &self,
        req: &ListDigestBatchRequest,
    ) -> Result<ListDigestBatchResponseDto, CoreError> {
        self.service.list_digest_batch_messages(&req.batch_id)
    }

    pub fn get_outbound_reply(
        &self,
        reply_id: &str,
    ) -> Result<Option<FailedReplyDraftDto>, CoreError> {
        self.service.get_outbound_reply(reply_id)
    }

    pub fn record_message_behavior(
        &self,
        req: &RecordMessageBehaviorRequest,
    ) -> Result<RecordMessageBehaviorResponseDto, CoreError> {
        self.service.record_message_behavior(req)
    }

    pub fn get_analysis_stats(
        &self,
        window_days: Option<u32>,
    ) -> Result<AnalysisStatsDto, CoreError> {
        self.service.get_analysis_stats(window_days)
    }

    pub fn list_distillation_runs(
        &self,
        limit: Option<u32>,
    ) -> Result<ListDistillationRunsResponseDto, CoreError> {
        self.service.list_distillation_runs(limit)
    }

    pub fn run_distillation(
        &self,
        tier: DistillationTier,
    ) -> Result<DistillationRunSummaryDto, CoreError> {
        self.run_distillation_with_locale(tier, None)
    }

    pub fn run_distillation_with_locale(
        &self,
        tier: DistillationTier,
        locale: Option<&str>,
    ) -> Result<DistillationRunSummaryDto, CoreError> {
        if let Some(sched) = &self.distill_scheduler {
            sched.run_now_with_locale(tier, locale)
        } else {
            let now_secs = chrono::Utc::now().timestamp();
            let hhmm = chrono::Local::now().format("%H:%M").to_string();
            let synthesizer =
                LiveL2ProfileSynthesizer::new(self.service.clone());
            run_distillation_with_synthesizer(
                &self.service,
                &synthesizer,
                tier,
                &hhmm,
                now_secs,
                locale,
            )
        }
    }

    pub fn rollback_distillation_run(
        &self,
        run_id: &str,
    ) -> Result<RollbackDistillationRunResponseDto, CoreError> {
        self.service.rollback_distillation_run(run_id)
    }

    pub fn update_user_profile_prompt(
        &self,
        req: &UpdateUserProfilePromptRequest,
    ) -> Result<UpdateUserProfilePromptResponseDto, CoreError> {
        self.service.update_user_profile_prompt(req)
    }

    pub fn plan_cleanup(
        &self,
        req: &PlanCleanupRequest,
    ) -> Result<CleanupPlanDto, CoreError> {
        self.service.plan_cleanup(req)
    }

    pub fn execute_cleanup(
        &self,
        req: &ExecuteCleanupRequest,
    ) -> Result<ExecuteCleanupResponseDto, CoreError> {
        let resp = self.service.execute_cleanup(req)?;
        if resp.affected_count > 0 {
            self.emit_acp_mutation("cleanupExecuted", req.message_ids.clone());
        }
        Ok(resp)
    }

    pub fn get_approval_policy(&self) -> Result<ApprovalPolicyDto, CoreError> {
        self.service.get_approval_policy()
    }

    pub fn save_approval_policy(
        &self,
        req: &SaveApprovalPolicyRequest,
    ) -> Result<ApprovalPolicyDto, CoreError> {
        self.service.save_approval_policy(req)
    }

    pub fn get_update_settings(&self) -> Result<UpdateSettingsDto, CoreError> {
        self.service.get_update_settings()
    }

    pub fn save_update_settings(
        &self,
        req: &SaveUpdateSettingsRequest,
    ) -> Result<UpdateSettingsDto, CoreError> {
        self.service.save_update_settings(req)
    }

    pub fn open_approval_review(
        &self,
    ) -> Result<OpenApprovalReviewResponseDto, CoreError> {
        let proposal_ids = self.service.list_pending_approval_ids()?;
        let pending_count =
            u32::try_from(proposal_ids.len()).unwrap_or(u32::MAX);
        let gui_subscribed = if let Some(bus) = self.active_event_bus() {
            bus.publish(DaemonEvent::ApprovalReviewRequested {
                trigger: ApprovalReviewTrigger::ManualWake,
                proposal_ids: proposal_ids.clone(),
                pending_count,
                urgent: false,
            });
            bus.has_gui_subscriber()
        } else {
            false
        };
        Ok(OpenApprovalReviewResponseDto {
            ok: true,
            pending_count,
            proposal_ids,
            gui_subscribed,
        })
    }

    pub fn resolve_approval_batch(
        &self,
        req: &ResolveApprovalBatchRequest,
    ) -> Result<ResolveApprovalBatchResponseDto, CoreError> {
        if req.decisions.is_empty() {
            let _ = self.service.expire_stale_approvals()?;
            return Ok(ResolveApprovalBatchResponseDto {
                results: Vec::new(),
            });
        }
        let mut results = Vec::with_capacity(req.decisions.len());
        for decision in &req.decisions {
            if decision.approved
                && self
                    .service
                    .is_mcp_unsubscribe_proposal(&decision.proposal_id)?
            {
                results.push(self.resolve_single_mcp_unsubscribe(decision)?);
            } else if self
                .service
                .is_mcp_send_email_proposal(&decision.proposal_id)?
            {
                results.push(self.resolve_single_mcp_send_email(decision)?);
            } else {
                let single = self.service.resolve_approval_batch(
                    &ResolveApprovalBatchRequest {
                        decisions: vec![decision.clone()],
                    },
                )?;
                results.extend(single.results);
            }
        }
        Ok(ResolveApprovalBatchResponseDto { results })
    }

    fn resolve_single_mcp_send_email(
        &self,
        decision: &ApprovalDecisionDto,
    ) -> Result<BatchApprovalItemResultDto, CoreError> {
        let Some(_guard) = InFlightProposalGuard::try_acquire(
            &self.in_flight_send_emails,
            &decision.proposal_id,
        ) else {
            return Ok(BatchApprovalItemResultDto {
                proposal_id: decision.proposal_id.clone(),
                status: BatchApprovalResultStatus::Failed,
                os_auth_verified: false,
                message: format!(
                    "send_email proposal `{}` is already in-flight",
                    decision.proposal_id
                ),
            });
        };

        let prepared =
            match self.service.prepare_mcp_send_email_execution(decision)? {
                McpSendEmailPrepareOutcome::Ready(prepared) => *prepared,
                McpSendEmailPrepareOutcome::ImmediateOutcome(outcome) => {
                    return Ok(outcome);
                }
            };

        let send_res = self.send_mail_executor.send_mail(
            &self.service,
            self.quick_reply_executor.sync_executor(),
            &prepared.request,
        );
        match send_res {
            Ok(resp) => self
                .service
                .finalize_mcp_send_email_execution(&prepared, Ok(&resp)),
            Err(err) => self.service.finalize_mcp_send_email_execution(
                &prepared,
                Err(&err.to_string()),
            ),
        }
    }

    fn resolve_single_mcp_unsubscribe(
        &self,
        decision: &ApprovalDecisionDto,
    ) -> Result<BatchApprovalItemResultDto, CoreError> {
        let Some(_guard) = InFlightProposalGuard::try_acquire(
            &self.in_flight_unsubscribes,
            &decision.proposal_id,
        ) else {
            return Ok(BatchApprovalItemResultDto {
                proposal_id: decision.proposal_id.clone(),
                status: BatchApprovalResultStatus::Failed,
                os_auth_verified: false,
                message: format!(
                    "unsubscribe proposal `{}` is already in-flight",
                    decision.proposal_id
                ),
            });
        };

        let prepared =
            match self.service.prepare_mcp_unsubscribe_execution(decision)? {
                McpUnsubscribePrepareOutcome::Ready(prepared) => *prepared,
                McpUnsubscribePrepareOutcome::ImmediateOutcome(outcome) => {
                    return Ok(outcome);
                }
            };

        let unsub_resp = self
            .unsubscribe_executor
            .unsubscribe(&prepared.unsubscribe_info);
        self.service
            .finalize_mcp_unsubscribe_execution(&prepared, &unsub_resp)
    }

    pub fn unsubscribe_sender(
        &self,
        message_id: &str,
    ) -> Result<UnsubscribeSenderResponseDto, CoreError> {
        let info = self
            .service
            .get_message_unsubscribe_info(message_id)?
            .ok_or_else(|| {
                CoreError::NotFound(format!("message `{message_id}`"))
            })?;
        let resp = self.unsubscribe_executor.unsubscribe(&info);
        let _ = self.service.record_unsubscribe_audit(
            &info.message_id,
            &resp,
            "gui_user",
        )?;
        Ok(resp)
    }

    pub fn list_audit_logs(
        &self,
        req: &ListAuditLogsRequest,
    ) -> Result<ListAuditLogsResponseDto, CoreError> {
        self.service.list_audit_logs(req)
    }

    pub fn undo_audit_action(
        &self,
        undo_token: &str,
    ) -> Result<UndoAuditActionResponseDto, CoreError> {
        self.service.undo_audit_action(undo_token)
    }

    pub fn call_mcp_tool(&self, req: IpcMcpCallRequest) -> IpcMcpToolOutcome {
        let mode = if req.read_only {
            McpAccessMode::ReadOnly
        } else {
            McpAccessMode::ReadWrite
        };
        match self
            .service
            .call_mcp_tool(mode, &req.name, req.arguments, true)
        {
            Ok(result) => {
                if result.get("status").and_then(Value::as_str)
                    == Some("urgentReviewPrompted")
                {
                    let proposal_ids = self
                        .service
                        .list_pending_approval_ids()
                        .unwrap_or_else(|_| {
                            result
                                .get("proposalId")
                                .and_then(Value::as_str)
                                .map(|id| vec![id.to_owned()])
                                .unwrap_or_default()
                        });
                    let pending_count =
                        u32::try_from(proposal_ids.len()).unwrap_or(u32::MAX);
                    if let Some(bus) = self.active_event_bus() {
                        bus.publish(DaemonEvent::ApprovalReviewRequested {
                            trigger: ApprovalReviewTrigger::UrgentInteractive,
                            proposal_ids,
                            pending_count,
                            urgent: true,
                        });
                        if !bus.has_gui_subscriber()
                            && self
                                .service
                                .adapters()
                                .approval_prompter
                                .has_gui_session()
                            && let Some(launcher) = &self.approval_gui_launcher
                            && let Err(err) = launcher.launch_confirm_cleanup()
                        {
                            tracing::warn!(
                                error = %err,
                                "urgent fallback launch of tuulik-app --confirm-cleanup failed"
                            );
                        }
                    }
                }
                IpcMcpToolOutcome {
                    ok: true,
                    result: Some(result),
                    error: None,
                }
            }
            Err(error) => IpcMcpToolOutcome {
                ok: false,
                result: None,
                error: Some(error),
            },
        }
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
                "appVersion": env!("CARGO_PKG_VERSION"),
            }),
            "system.shutdown" => {
                self.request_shutdown();
                serde_json::json!({ "shuttingDown": true })
            }
            "get_daemon_status" | "system.status" => {
                serde_json::to_value(self.get_daemon_status()?)?
            }
            "get_autostart_status" | "system.autostart_status" => {
                serde_json::to_value(self.get_autostart_status()?)?
            }
            "set_autostart_enabled" | "system.set_autostart" => {
                let payload: SetAutostartEnabledRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(
                    self.set_autostart_enabled(payload.enabled)?,
                )?
            }
            "get_tray_summary" | "system.tray_summary" => {
                serde_json::to_value(self.get_tray_summary()?)?
            }
            "list_accounts" | "account.list" => {
                serde_json::to_value(self.list_accounts()?)?
            }
            "list_categories" | "triage.list_categories" => {
                serde_json::to_value(self.list_categories()?)?
            }
            "create_category" | "triage.create_category" => {
                let payload: CreateCategoryRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.create_category(&payload)?)?
            }
            "update_category" | "triage.update_category" => {
                let payload: UpdateCategoryRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.update_category(&payload)?)?
            }
            "delete_category" | "triage.delete_category" => {
                let payload: DeleteCategoryRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.delete_category(&payload)?)?
            }
            "list_pending_approvals" | "approval.list_pending" => {
                serde_json::to_value(self.list_pending_approvals()?)?
            }
            "get_ai_routing_status" | "ai.routing_status" => {
                serde_json::to_value(self.get_ai_routing_status()?)?
            }
            "list_credentials" | "credential.list" | "credential.list_refs" => {
                serde_json::to_value(self.list_credentials()?)?
            }
            "save_credential" | "credential.set" => {
                let payload: SaveCredentialRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.save_credential(&payload)?)?
            }
            "delete_credential" | "credential.delete" => {
                let payload: DeleteCredentialRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(self.delete_credential(&payload.id)?)?
            }
            "credential.exists" => {
                let payload: DeleteCredentialRequest =
                    parse_ipc_params(params)?;
                serde_json::json!({
                    "exists": self.credential_exists(&payload.id)?,
                })
            }
            "detect_mail_provider" | "account.detect_provider" => {
                let payload: DetectMailProviderRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(self.detect_mail_provider(
                    &payload.email,
                    payload.provider_id.as_deref(),
                )?)?
            }
            "test_account_connection" | "account.test_connection" => {
                let payload: TestAccountConnectionRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(self.test_account_connection(&payload))?
            }
            "start_oauth_login" | "account.start_oauth_login" => {
                let payload: StartOAuthLoginRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.start_oauth_login(&payload))?
            }
            "cancel_oauth_login" | "account.cancel_oauth_login" => {
                let payload: CancelOAuthLoginRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(
                    self.cancel_oauth_login(&payload.session_id),
                )?
            }
            "create_account" | "account.add" => {
                let payload: CreateAccountRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.create_account(&payload)?)?
            }
            "reauthorize_account" | "account.reauthorize" => {
                let payload: ReauthorizeAccountRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(self.reauthorize_account(&payload)?)?
            }
            "update_account" | "account.update" => {
                let payload: UpdateAccountRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.update_account(&payload)?)?
            }
            "delete_account" | "account.delete" => {
                let payload: DeleteAccountRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.delete_account(&payload.account_id)?)?
            }
            "trigger_account_sync" | "account.sync_now" => {
                let payload: TriggerAccountSyncRequest =
                    parse_ipc_optional_params(params)?;
                serde_json::to_value(
                    self.trigger_account_sync_request(&payload)?,
                )?
            }
            "reset_message_cache" | "mail.reset_cache" => {
                let payload: ResetMessageCacheRequest =
                    parse_ipc_optional_params(params)?;
                serde_json::to_value(self.reset_message_cache(&payload)?)?
            }
            "list_folder_sync_states" | "account.folder_sync_states" => {
                let payload: ListFolderSyncStatesRequest =
                    parse_ipc_optional_params(params)?;
                serde_json::to_value(self.list_folder_sync_states(&payload)?)?
            }
            "list_messages" | "mail.list_unified" => {
                let payload: ListMessagesRequest =
                    parse_ipc_optional_params(params)?;
                serde_json::to_value(self.list_messages(&payload)?)?
            }
            "get_folder_counts" | "mail.folder_counts" => {
                let payload: GetFolderCountsRequest =
                    parse_ipc_optional_params(params)?;
                serde_json::to_value(
                    self.get_folder_counts(payload.account_id.as_deref())?,
                )?
            }
            "set_message_starred" | "mail.set_starred" => {
                let payload: SetMessageStarredRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(self.set_message_starred(&payload)?)?
            }
            "restore_messages" | "mail.restore" => {
                let payload: RestoreMessagesRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.restore_messages(&payload)?)?
            }
            "report_spam" | "mail.report_spam" => {
                let payload: ReportSpamRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.report_spam(&payload)?)?
            }
            "mark_not_spam" | "mail.mark_not_spam" => {
                let payload: MarkNotSpamRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.mark_not_spam(&payload)?)?
            }
            "search_messages" | "mail.search_fts" => {
                let payload: SearchMessagesRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.search_messages(&payload)?)?
            }
            "get_message_detail" | "mail.get_message" => {
                let payload: GetMessageDetailRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(
                    self.get_message_detail(&payload.message_id)?,
                )?
            }
            "get_thread_messages" | "mail.get_thread" => {
                let payload: tuulik_core::GetThreadMessagesRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(self.get_thread_messages(&payload)?)?
            }
            "translate_message" | "mail.translate_message" => {
                let payload: tuulik_core::TranslateMessageRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(self.translate_message(&payload)?)?
            }
            "get_message_translation" | "mail.get_message_translation" => {
                let payload: tuulik_core::GetMessageTranslationRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(self.get_message_translation(&payload)?)?
            }
            "get_message_translated_html" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct Params {
                    message_id: String,
                    target_lang: String,
                    #[serde(default)]
                    mask_otp: bool,
                }
                let payload: Params = parse_ipc_params(params)?;
                serde_json::to_value(self.get_message_translated_html(
                    &payload.message_id,
                    &payload.target_lang,
                    payload.mask_otp,
                )?)?
            }
            "list_assistant_threads" | "assistant.list_threads" => {
                let payload: tuulik_core::ListAssistantThreadsRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(self.list_assistant_threads(&payload)?)?
            }
            "get_assistant_thread" | "assistant.get_thread" => {
                let payload: tuulik_core::GetAssistantThreadRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(
                    self.get_assistant_thread(&payload.thread_id)?,
                )?
            }
            "create_assistant_thread" | "assistant.create_thread" => {
                let payload: tuulik_core::CreateAssistantThreadRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(self.create_assistant_thread(&payload)?)?
            }
            "delete_assistant_thread" | "assistant.delete_thread" => {
                let payload: tuulik_core::DeleteAssistantThreadRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(
                    self.delete_assistant_thread(&payload.thread_id)?,
                )?
            }
            "revert_assistant_message" | "assistant.revert_message" => {
                let payload: tuulik_core::RevertAssistantMessageRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(self.revert_assistant_message(&payload)?)?
            }
            "send_assistant_message" | "assistant.send_message" => {
                let payload: tuulik_core::SendAssistantMessageRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(self.send_assistant_message(&payload)?)?
            }
            "cancel_assistant_run" | "assistant.cancel_run" => {
                let payload: tuulik_core::CancelAssistantRunRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(
                    self.cancel_assistant_run(&payload.run_id)?,
                )?
            }
            "execute_assistant_a2ui_action"
            | "assistant.execute_a2ui_action" => {
                let payload: tuulik_core::ExecuteAssistantA2uiActionRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(
                    self.execute_assistant_a2ui_action(&payload)?,
                )?
            }
            "record_assistant_repair_lesson"
            | "assistant.record_repair_lesson" => {
                let payload: tuulik_core::RecordAssistantRepairLessonRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(
                    self.record_assistant_repair_lesson(&payload)?,
                )?
            }
            "get_privacy_settings" | "settings.get_privacy" => {
                serde_json::to_value(self.get_privacy_settings()?)?
            }
            "save_privacy_settings" | "settings.save_privacy" => {
                let payload: tuulik_core::PrivacySettingsDto =
                    parse_ipc_params(params)?;
                serde_json::to_value(self.save_privacy_settings(&payload)?)?
            }
            "get_message_otp_display" | "mail.get_otp_display" => {
                let payload: tuulik_core::GetMessageOtpDisplayRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(
                    self.get_message_otp_display(&payload.message_id)?,
                )?
            }
            "mark_message_read" | "mail.mark_read" => {
                let payload: MarkMessageReadRequest = parse_ipc_params(params)?;
                serde_json::to_value(
                    self.mark_message_read(
                        &payload.message_id,
                        payload.is_read,
                    )?,
                )?
            }
            "render_message_html" | "mail.render_html" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct Params {
                    message_id: String,
                    allow_remote_images: bool,
                    #[serde(default)]
                    mask_otp: bool,
                }
                let payload: Params = parse_ipc_params(params)?;
                serde_json::to_value(self.render_message_html(
                    &payload.message_id,
                    payload.allow_remote_images,
                    payload.mask_otp,
                )?)?
            }
            "get_ai_config" | "ai.get_config" => {
                serde_json::to_value(self.get_ai_config()?)?
            }
            "save_ai_config" | "ai.save_config" => {
                let payload: AiEngineConfigDto = parse_ipc_params(params)?;
                serde_json::to_value(self.save_ai_config(&payload)?)?
            }
            "probe_ai_slot" | "ai.probe_slot" | "ai.probe_and_benchmark" => {
                let payload: ProbeAiSlotRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.probe_ai_slot(&payload)?)?
            }
            "list_ai_models" | "ai.list_models" => {
                let payload: ListAiModelsRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.list_ai_models(&payload)?)?
            }
            "triage_all_messages" | "triage.all" => {
                let payload: TriageAllMessagesRequest =
                    parse_ipc_optional_params(params)?;
                serde_json::to_value(self.triage_all_messages(&payload)?)?
            }
            "get_batch_triage_status" | "triage.status" => {
                serde_json::to_value(self.get_batch_triage_status())?
            }
            "cancel_batch_triage" | "triage.cancel_all" => {
                serde_json::to_value(self.cancel_batch_triage())?
            }
            "get_laya_runtime_status" | "laya.status" => {
                serde_json::to_value(self.get_laya_runtime_status())?
            }
            "download_laya_model" | "laya.download" => {
                let payload: DownloadLayaModelRequest =
                    parse_ipc_optional_params(params)?;
                serde_json::to_value(self.download_laya_model(&payload))?
            }
            "cancel_laya_download" | "laya.cancel_download" => {
                serde_json::to_value(self.cancel_laya_download())?
            }
            "delete_laya_model" | "laya.delete" => {
                serde_json::to_value(self.delete_laya_model()?)?
            }
            "get_local_llm_runtime_status" | "local_llm.status" => {
                serde_json::to_value(self.get_local_llm_runtime_status())?
            }
            "download_local_llm" | "local_llm.download" => {
                let payload: DownloadLocalLlmRequest =
                    parse_ipc_optional_params(params)?;
                serde_json::to_value(self.download_local_llm(&payload))?
            }
            "cancel_local_llm_download" | "local_llm.cancel_download" => {
                serde_json::to_value(self.cancel_local_llm_download())?
            }
            "delete_local_llm" | "local_llm.delete" => {
                let payload: DeleteLocalLlmRequest =
                    parse_ipc_optional_params(params)?;
                serde_json::to_value(self.delete_local_llm(&payload)?)?
            }
            "get_acp_config" | "acp.get_config" => {
                serde_json::to_value(self.get_acp_config()?)?
            }
            "save_acp_config" | "acp.save_config" => {
                let payload: AcpConfigDto = parse_ipc_params(params)?;
                serde_json::to_value(self.save_acp_config(&payload)?)?
            }
            "probe_acp_connection" | "acp.probe_connection" => {
                let payload: Option<AcpConfigDto> = if params.is_null() {
                    None
                } else {
                    Some(parse_ipc_params(params)?)
                };
                serde_json::to_value(
                    self.probe_acp_connection(payload.as_ref())?,
                )?
            }
            "authenticate_acp_agent" | "acp.authenticate" => {
                let payload: AuthenticateAcpRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.authenticate_acp_agent(&payload)?)?
            }
            "launch_ai_cli_login" | "ai.launch_cli_login" => {
                let payload: LaunchAiCliLoginRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(self.launch_ai_cli_login(&payload)?)?
            }
            "detect_local_ai_tools" | "ai.detect_local_tools" => {
                serde_json::to_value(self.detect_local_ai_tools()?)?
            }
            "list_acp_models" | "acp.list_models" => {
                let payload: ListAcpModelsRequest = if params.is_null() {
                    ListAcpModelsRequest { config: None }
                } else {
                    parse_ipc_params(params)?
                };
                serde_json::to_value(self.list_acp_models(&payload)?)?
            }
            "send_acp_test_event" | "acp.send_test_event" => {
                let payload: TestAcpEventRequest = if params.is_null() {
                    TestAcpEventRequest {
                        config: None,
                        sample_prompt: None,
                    }
                } else {
                    parse_ipc_params(params)?
                };
                serde_json::to_value(self.send_acp_test_event(&payload)?)?
            }
            "list_rules" | "triage.list_rules" => {
                serde_json::to_value(self.list_rules()?)?
            }
            "mark_message_triage" | "triage.mark_message" => {
                let payload: MarkMessageTriageRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(self.mark_message_triage(&payload)?)?
            }
            "delete_rule" | "triage.delete_rule" => {
                let payload: DeleteRuleRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.delete_rule(&payload.rule_id)?)?
            }
            "get_notification_policy" | "bell.get_policy" => {
                serde_json::to_value(self.get_notification_policy()?)?
            }
            "save_notification_policy" | "bell.save_policy" => {
                let payload: NotificationPolicyDto = parse_ipc_params(params)?;
                serde_json::to_value(self.save_notification_policy(&payload)?)?
            }
            "send_quick_reply" | "mail.send_quick_reply" => {
                let req: SendQuickReplyRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.send_quick_reply(&req)?)?
            }
            "list_compose_drafts" | "mail.list_compose_drafts" => {
                serde_json::to_value(self.list_compose_drafts()?)?
            }
            "save_compose_draft" | "mail.save_compose_draft" => {
                let req: SaveComposeDraftRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.save_compose_draft(&req)?)?
            }
            "delete_compose_draft" | "mail.delete_compose_draft" => {
                let req: DeleteComposeDraftRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.delete_compose_draft(&req)?)?
            }
            "send_mail" | "mail.send_mail" => {
                let req: SendMailRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.send_mail(&req)?)?
            }
            "download_message_attachment"
            | "mail.download_message_attachment" => {
                let req: DownloadAttachmentRequest = parse_ipc_params(params)?;
                let mut resp = self.download_message_attachment(&req)?;
                if resp.data_base64.len() > 512 * 1024
                    && resp.saved_path.is_some()
                {
                    resp.data_base64.clear();
                }
                serde_json::to_value(resp)?
            }
            "list_digest_batch_messages"
            | "bell.list_digest_batch_messages" => {
                let req: ListDigestBatchRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.list_digest_batch_messages(&req)?)?
            }
            "get_outbound_reply" | "mail.get_outbound_reply" => {
                let req: GetOutboundReplyRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.get_outbound_reply(&req.reply_id)?)?
            }
            "record_message_behavior" | "analytics.record_behavior" => {
                let req: RecordMessageBehaviorRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(self.record_message_behavior(&req)?)?
            }
            "get_analysis_stats" | "analytics.get_stats" => {
                let req: GetAnalysisStatsRequest =
                    parse_ipc_optional_params(params)?;
                serde_json::to_value(self.get_analysis_stats(req.window_days)?)?
            }
            "list_distillation_runs" | "distillation.list_runs" => {
                let req: ListDistillationRunsRequest =
                    parse_ipc_optional_params(params)?;
                serde_json::to_value(self.list_distillation_runs(req.limit)?)?
            }
            "run_distillation" | "distillation.run" => {
                let req: RunDistillationRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.run_distillation_with_locale(
                    req.tier,
                    req.locale.as_deref(),
                )?)?
            }
            "rollback_distillation_run" | "distillation.rollback" => {
                let req: RollbackDistillationRunRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(
                    self.rollback_distillation_run(&req.run_id)?,
                )?
            }
            "update_user_profile_prompt" | "distillation.update_profile" => {
                let req: UpdateUserProfilePromptRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(self.update_user_profile_prompt(&req)?)?
            }
            "plan_cleanup" | "cleanup.plan" => {
                let req: PlanCleanupRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.plan_cleanup(&req)?)?
            }
            "execute_cleanup" | "cleanup.execute" => {
                let req: ExecuteCleanupRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.execute_cleanup(&req)?)?
            }
            "resolve_approval_batch" | "approval.resolve_batch" => {
                let req: ResolveApprovalBatchRequest =
                    parse_ipc_params(params)?;
                serde_json::to_value(self.resolve_approval_batch(&req)?)?
            }
            "get_approval_policy" | "approval.get_policy" => {
                serde_json::to_value(self.get_approval_policy()?)?
            }
            "save_approval_policy" | "approval.save_policy" => {
                let req: SaveApprovalPolicyRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.save_approval_policy(&req)?)?
            }
            "get_update_settings" | "update.get_settings" => {
                serde_json::to_value(self.get_update_settings()?)?
            }
            "save_update_settings" | "update.save_settings" => {
                let req: SaveUpdateSettingsRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.save_update_settings(&req)?)?
            }
            "ui.open_approval_review" | "open_approval_review" => {
                serde_json::to_value(self.open_approval_review()?)?
            }
            "unsubscribe_sender" | "cleanup.unsubscribe" => {
                let req: UnsubscribeSenderRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.unsubscribe_sender(&req.message_id)?)?
            }
            "list_audit_logs" | "audit.list" => {
                let req: ListAuditLogsRequest =
                    parse_ipc_optional_params(params)?;
                serde_json::to_value(self.list_audit_logs(&req)?)?
            }
            "undo_audit_action" | "audit.undo" => {
                let req: UndoAuditActionRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.undo_audit_action(&req.undo_token)?)?
            }
            "mcp.call_tool" => {
                let req: IpcMcpCallRequest = parse_ipc_params(params)?;
                serde_json::to_value(self.call_mcp_tool(req))?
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
            app_version: Some(env!("CARGO_PKG_VERSION").to_owned()),
        };
        write_bounded_line(reader.get_mut(), &hello)?;

        let Some(ack_line) =
            read_bounded_line(&mut reader, MAX_IPC_FRAME_BYTES)?
        else {
            return Err(IpcError::Unauthorized);
        };
        let ack: IpcAuthAck = serde_json::from_str(&ack_line)?;
        if ack.protocol_version != IPC_PROTOCOL_VERSION {
            let server_app_version = if ack.app_version.trim().is_empty() {
                "unknown".to_owned()
            } else {
                ack.app_version
            };
            return Err(IpcError::ProtocolVersionMismatch {
                client_version: IPC_PROTOCOL_VERSION,
                server_version: ack.protocol_version,
                server_app_version,
            });
        }
        if !ack.ok {
            if ack
                .error
                .as_deref()
                .is_some_and(|e| e.contains("protocol version mismatch"))
            {
                let server_app_version = if ack.app_version.trim().is_empty() {
                    "unknown".to_owned()
                } else {
                    ack.app_version
                };
                return Err(IpcError::ProtocolVersionMismatch {
                    client_version: IPC_PROTOCOL_VERSION,
                    server_version: ack.protocol_version,
                    server_app_version,
                });
            }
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

    pub fn create_category(
        &mut self,
        req: &CreateCategoryRequest,
    ) -> Result<CategorySummaryDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("create_category", params)
    }

    pub fn update_category(
        &mut self,
        req: &UpdateCategoryRequest,
    ) -> Result<CategorySummaryDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("update_category", params)
    }

    pub fn delete_category(
        &mut self,
        req: &DeleteCategoryRequest,
    ) -> Result<DeleteCategoryResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("delete_category", params)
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
        provider_id: Option<&str>,
    ) -> Result<ProviderDetectionDto, IpcError> {
        let params = serde_json::to_value(DetectMailProviderRequest {
            email: email.to_owned(),
            provider_id: provider_id.map(str::to_owned),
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
            folder_role: None,
            fetch_older: false,
        })?;
        self.call("trigger_account_sync", params)
    }

    pub fn trigger_account_sync_request(
        &mut self,
        req: &TriggerAccountSyncRequest,
    ) -> Result<TriggerSyncResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("trigger_account_sync", params)
    }

    pub fn reset_message_cache(
        &mut self,
        req: &ResetMessageCacheRequest,
    ) -> Result<ResetMessageCacheResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("reset_message_cache", params)
    }

    pub fn list_folder_sync_states(
        &mut self,
        req: &ListFolderSyncStatesRequest,
    ) -> Result<ListFolderSyncStatesResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("list_folder_sync_states", params)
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

    pub fn get_thread_messages(
        &mut self,
        req: &tuulik_core::GetThreadMessagesRequest,
    ) -> Result<tuulik_core::ThreadMessagesResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("get_thread_messages", params)
    }

    pub fn translate_message(
        &mut self,
        req: &tuulik_core::TranslateMessageRequest,
    ) -> Result<tuulik_core::MessageTranslationDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.set_io_timeout(Some(Duration::from_secs(90)))?;
        let res = self.call("translate_message", params);
        let _ = self.set_io_timeout(Some(DEFAULT_IPC_IO_TIMEOUT));
        res
    }

    pub fn get_message_translation(
        &mut self,
        req: &tuulik_core::GetMessageTranslationRequest,
    ) -> Result<Option<tuulik_core::MessageTranslationDto>, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("get_message_translation", params)
    }

    pub fn get_message_translated_html(
        &mut self,
        message_id: &str,
        target_lang: &str,
        mask_otp: bool,
    ) -> Result<Option<String>, IpcError> {
        let params = serde_json::json!({
            "messageId": message_id,
            "targetLang": target_lang,
            "maskOtp": mask_otp,
        });
        self.call("get_message_translated_html", params)
    }

    pub fn list_assistant_threads(
        &mut self,
        req: &tuulik_core::ListAssistantThreadsRequest,
    ) -> Result<Vec<tuulik_core::AssistantThreadSummaryDto>, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("list_assistant_threads", params)
    }

    pub fn get_assistant_thread(
        &mut self,
        thread_id: &str,
    ) -> Result<tuulik_core::AssistantThreadDetailDto, IpcError> {
        let params =
            serde_json::to_value(tuulik_core::GetAssistantThreadRequest {
                thread_id: thread_id.to_owned(),
            })?;
        self.call("get_assistant_thread", params)
    }

    pub fn create_assistant_thread(
        &mut self,
        req: &tuulik_core::CreateAssistantThreadRequest,
    ) -> Result<tuulik_core::AssistantThreadSummaryDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("create_assistant_thread", params)
    }

    pub fn delete_assistant_thread(
        &mut self,
        thread_id: &str,
    ) -> Result<tuulik_core::DeleteAssistantThreadResponseDto, IpcError> {
        let params =
            serde_json::to_value(tuulik_core::DeleteAssistantThreadRequest {
                thread_id: thread_id.to_owned(),
            })?;
        self.call("delete_assistant_thread", params)
    }

    pub fn revert_assistant_message(
        &mut self,
        req: &tuulik_core::RevertAssistantMessageRequest,
    ) -> Result<tuulik_core::RevertAssistantMessageResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("revert_assistant_message", params)
    }

    pub fn send_assistant_message(
        &mut self,
        req: &tuulik_core::SendAssistantMessageRequest,
    ) -> Result<tuulik_core::SendAssistantMessageResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("send_assistant_message", params)
    }

    pub fn cancel_assistant_run(
        &mut self,
        run_id: &str,
    ) -> Result<tuulik_core::CancelAssistantRunResponseDto, IpcError> {
        let params =
            serde_json::to_value(tuulik_core::CancelAssistantRunRequest {
                run_id: run_id.to_owned(),
            })?;
        self.call("cancel_assistant_run", params)
    }

    pub fn execute_assistant_a2ui_action(
        &mut self,
        req: &tuulik_core::ExecuteAssistantA2uiActionRequest,
    ) -> Result<tuulik_core::ExecuteAssistantA2uiActionResponseDto, IpcError>
    {
        let params = serde_json::to_value(req)?;
        self.call("execute_assistant_a2ui_action", params)
    }

    pub fn record_assistant_repair_lesson(
        &mut self,
        req: &tuulik_core::RecordAssistantRepairLessonRequest,
    ) -> Result<tuulik_core::RecordAssistantRepairLessonResponseDto, IpcError>
    {
        let params = serde_json::to_value(req)?;
        self.call("record_assistant_repair_lesson", params)
    }

    pub fn get_privacy_settings(
        &mut self,
    ) -> Result<tuulik_core::PrivacySettingsDto, IpcError> {
        self.call(
            "get_privacy_settings",
            Value::Object(serde_json::Map::new()),
        )
    }

    pub fn save_privacy_settings(
        &mut self,
        settings: &tuulik_core::PrivacySettingsDto,
    ) -> Result<tuulik_core::PrivacySettingsDto, IpcError> {
        let params = serde_json::to_value(settings)?;
        self.call("save_privacy_settings", params)
    }

    pub fn get_message_otp_display(
        &mut self,
        message_id: &str,
    ) -> Result<tuulik_core::MessageOtpDisplayDto, IpcError> {
        let params =
            serde_json::to_value(tuulik_core::GetMessageOtpDisplayRequest {
                message_id: message_id.to_owned(),
            })?;
        self.call("get_message_otp_display", params)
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
        mask_otp: bool,
    ) -> Result<RenderedMessageHtmlDto, IpcError> {
        let params = serde_json::json!({
            "messageId": message_id,
            "allowRemoteImages": allow_remote_images,
            "maskOtp": mask_otp,
        });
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

    pub fn list_ai_models(
        &mut self,
        req: &ListAiModelsRequest,
    ) -> Result<ListAiModelsResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("list_ai_models", params)
    }

    pub fn triage_all_messages(
        &mut self,
        req: &TriageAllMessagesRequest,
    ) -> Result<TriageAllMessagesResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("triage_all_messages", params)
    }

    pub fn get_batch_triage_status(
        &mut self,
    ) -> Result<BatchTriageStatusDto, IpcError> {
        self.call("get_batch_triage_status", Value::Null)
    }

    pub fn cancel_batch_triage(
        &mut self,
    ) -> Result<CancelBatchTriageResponseDto, IpcError> {
        self.call("cancel_batch_triage", Value::Null)
    }

    pub fn get_laya_runtime_status(
        &mut self,
    ) -> Result<LayaRuntimeStatusDto, IpcError> {
        self.call("get_laya_runtime_status", Value::Null)
    }

    pub fn download_laya_model(
        &mut self,
        req: &DownloadLayaModelRequest,
    ) -> Result<DownloadLayaModelResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("download_laya_model", params)
    }

    pub fn cancel_laya_download(
        &mut self,
    ) -> Result<CancelLayaDownloadResponseDto, IpcError> {
        self.call("cancel_laya_download", Value::Null)
    }

    pub fn delete_laya_model(
        &mut self,
    ) -> Result<DeleteLayaModelResponseDto, IpcError> {
        self.call("delete_laya_model", Value::Null)
    }

    pub fn get_local_llm_runtime_status(
        &mut self,
    ) -> Result<LocalLlmRuntimeStatusDto, IpcError> {
        self.call("get_local_llm_runtime_status", Value::Null)
    }

    pub fn download_local_llm(
        &mut self,
        req: &DownloadLocalLlmRequest,
    ) -> Result<DownloadLocalLlmResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("download_local_llm", params)
    }

    pub fn cancel_local_llm_download(
        &mut self,
    ) -> Result<CancelLocalLlmDownloadResponseDto, IpcError> {
        self.call("cancel_local_llm_download", Value::Null)
    }

    pub fn delete_local_llm(
        &mut self,
        req: &DeleteLocalLlmRequest,
    ) -> Result<DeleteLocalLlmResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("delete_local_llm", params)
    }

    pub fn get_acp_config(&mut self) -> Result<AcpConfigDto, IpcError> {
        self.call("get_acp_config", Value::Null)
    }

    pub fn save_acp_config(
        &mut self,
        config: &AcpConfigDto,
    ) -> Result<AcpConfigDto, IpcError> {
        let params = serde_json::to_value(config)?;
        self.call("save_acp_config", params)
    }

    pub fn probe_acp_connection(
        &mut self,
        config: Option<&AcpConfigDto>,
    ) -> Result<ProbeAcpConnectionResponseDto, IpcError> {
        let params = match config {
            Some(cfg) => serde_json::to_value(cfg)?,
            None => Value::Null,
        };
        self.set_io_timeout(Some(DEFAULT_QUICK_REPLY_IPC_TIMEOUT))?;
        let res = self.call("probe_acp_connection", params);
        let _ = self.set_io_timeout(Some(DEFAULT_IPC_IO_TIMEOUT));
        res
    }

    pub fn authenticate_acp_agent(
        &mut self,
        req: &AuthenticateAcpRequest,
    ) -> Result<AuthenticateAcpResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.set_io_timeout(Some(DEFAULT_OAUTH_IPC_TIMEOUT))?;
        let res = self.call("authenticate_acp_agent", params);
        let _ = self.set_io_timeout(Some(DEFAULT_IPC_IO_TIMEOUT));
        res
    }

    pub fn launch_ai_cli_login(
        &mut self,
        req: &LaunchAiCliLoginRequest,
    ) -> Result<LaunchAiCliLoginResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.set_io_timeout(Some(DEFAULT_OAUTH_IPC_TIMEOUT))?;
        let res = self.call("launch_ai_cli_login", params);
        let _ = self.set_io_timeout(Some(DEFAULT_IPC_IO_TIMEOUT));
        res
    }

    pub fn detect_local_ai_tools(
        &mut self,
    ) -> Result<DetectLocalAiToolsResponseDto, IpcError> {
        self.call("detect_local_ai_tools", Value::Null)
    }

    pub fn list_acp_models(
        &mut self,
        req: &ListAcpModelsRequest,
    ) -> Result<ListAiModelsResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.set_io_timeout(Some(DEFAULT_QUICK_REPLY_IPC_TIMEOUT))?;
        let res = self.call("list_acp_models", params);
        let _ = self.set_io_timeout(Some(DEFAULT_IPC_IO_TIMEOUT));
        res
    }

    pub fn send_acp_test_event(
        &mut self,
        req: &TestAcpEventRequest,
    ) -> Result<TestAcpEventResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.set_io_timeout(Some(DEFAULT_QUICK_REPLY_IPC_TIMEOUT))?;
        let res = self.call("send_acp_test_event", params);
        let _ = self.set_io_timeout(Some(DEFAULT_IPC_IO_TIMEOUT));
        res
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

    pub fn send_quick_reply(
        &mut self,
        req: &SendQuickReplyRequest,
    ) -> Result<SendQuickReplyResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.set_io_timeout(Some(DEFAULT_QUICK_REPLY_IPC_TIMEOUT))?;
        let res = self.call("send_quick_reply", params);
        let _ = self.set_io_timeout(Some(DEFAULT_IPC_IO_TIMEOUT));
        res
    }

    pub fn list_compose_drafts(
        &mut self,
    ) -> Result<Vec<ComposeDraftDto>, IpcError> {
        self.call("list_compose_drafts", serde_json::json!({}))
    }

    pub fn save_compose_draft(
        &mut self,
        req: &SaveComposeDraftRequest,
    ) -> Result<ComposeDraftDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("save_compose_draft", params)
    }

    pub fn delete_compose_draft(
        &mut self,
        req: &DeleteComposeDraftRequest,
    ) -> Result<DeleteComposeDraftResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("delete_compose_draft", params)
    }

    pub fn send_mail(
        &mut self,
        req: &SendMailRequest,
    ) -> Result<SendMailResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.set_io_timeout(Some(DEFAULT_QUICK_REPLY_IPC_TIMEOUT))?;
        let res = self.call("send_mail", params);
        let _ = self.set_io_timeout(Some(DEFAULT_IPC_IO_TIMEOUT));
        res
    }

    pub fn download_message_attachment(
        &mut self,
        req: &DownloadAttachmentRequest,
    ) -> Result<DownloadAttachmentResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.set_io_timeout(Some(DEFAULT_QUICK_REPLY_IPC_TIMEOUT))?;
        let res = self.call("download_message_attachment", params);
        let _ = self.set_io_timeout(Some(DEFAULT_IPC_IO_TIMEOUT));
        res
    }

    pub fn list_digest_batch_messages(
        &mut self,
        batch_id: &str,
    ) -> Result<ListDigestBatchResponseDto, IpcError> {
        let params = serde_json::to_value(ListDigestBatchRequest {
            batch_id: batch_id.to_owned(),
        })?;
        self.call("list_digest_batch_messages", params)
    }

    pub fn get_outbound_reply(
        &mut self,
        reply_id: &str,
    ) -> Result<Option<FailedReplyDraftDto>, IpcError> {
        let params = serde_json::to_value(GetOutboundReplyRequest {
            reply_id: reply_id.to_owned(),
        })?;
        self.call("get_outbound_reply", params)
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

    pub fn update_user_profile_prompt(
        &mut self,
        req: &UpdateUserProfilePromptRequest,
    ) -> Result<UpdateUserProfilePromptResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("update_user_profile_prompt", params)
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

    pub fn get_approval_policy(
        &mut self,
    ) -> Result<ApprovalPolicyDto, IpcError> {
        self.call("get_approval_policy", Value::Null)
    }

    pub fn save_approval_policy(
        &mut self,
        req: &SaveApprovalPolicyRequest,
    ) -> Result<ApprovalPolicyDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("save_approval_policy", params)
    }

    pub fn get_update_settings(
        &mut self,
    ) -> Result<UpdateSettingsDto, IpcError> {
        self.call("get_update_settings", Value::Null)
    }

    pub fn save_update_settings(
        &mut self,
        req: &SaveUpdateSettingsRequest,
    ) -> Result<UpdateSettingsDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("save_update_settings", params)
    }

    pub fn open_approval_review(
        &mut self,
    ) -> Result<OpenApprovalReviewResponseDto, IpcError> {
        self.call("ui.open_approval_review", Value::Null)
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

    pub fn get_folder_counts(
        &mut self,
        account_id: Option<&str>,
    ) -> Result<FolderCountsDto, IpcError> {
        let params = serde_json::to_value(GetFolderCountsRequest {
            account_id: account_id.map(str::to_owned),
        })?;
        self.call("get_folder_counts", params)
    }

    pub fn set_message_starred(
        &mut self,
        message_ids: &[String],
        is_starred: bool,
    ) -> Result<SetMessageStarredResponseDto, IpcError> {
        let params = serde_json::to_value(SetMessageStarredRequest {
            message_ids: message_ids.to_vec(),
            is_starred,
        })?;
        self.call("set_message_starred", params)
    }

    pub fn restore_messages(
        &mut self,
        message_ids: &[String],
        target_folder: Option<&str>,
    ) -> Result<MessageFolderActionResponseDto, IpcError> {
        let params = serde_json::to_value(RestoreMessagesRequest {
            message_ids: message_ids.to_vec(),
            target_folder: target_folder.map(str::to_owned),
        })?;
        self.call("restore_messages", params)
    }

    pub fn report_spam(
        &mut self,
        message_ids: &[String],
    ) -> Result<MessageFolderActionResponseDto, IpcError> {
        let params = serde_json::to_value(ReportSpamRequest {
            message_ids: message_ids.to_vec(),
        })?;
        self.call("report_spam", params)
    }

    pub fn mark_not_spam(
        &mut self,
        message_ids: &[String],
    ) -> Result<MessageFolderActionResponseDto, IpcError> {
        let params = serde_json::to_value(MarkNotSpamRequest {
            message_ids: message_ids.to_vec(),
        })?;
        self.call("mark_not_spam", params)
    }

    pub fn test_account_connection(
        &mut self,
        req: &TestAccountConnectionRequest,
    ) -> Result<TestAccountConnectionResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.set_io_timeout(Some(DEFAULT_CONNECTION_PROBE_IPC_TIMEOUT))?;
        let res = self.call("test_account_connection", params);
        let _ = self.set_io_timeout(Some(DEFAULT_IPC_IO_TIMEOUT));
        res
    }

    pub fn start_oauth_login(
        &mut self,
        req: &StartOAuthLoginRequest,
    ) -> Result<StartOAuthLoginResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.set_io_timeout(Some(DEFAULT_OAUTH_IPC_TIMEOUT))?;
        let res = self.call("start_oauth_login", params);
        let _ = self.set_io_timeout(Some(DEFAULT_IPC_IO_TIMEOUT));
        res
    }

    pub fn cancel_oauth_login(
        &mut self,
        session_id: &str,
    ) -> Result<CancelOAuthLoginResponseDto, IpcError> {
        let params = serde_json::to_value(CancelOAuthLoginRequest {
            session_id: session_id.to_owned(),
        })?;
        self.call("cancel_oauth_login", params)
    }

    pub fn reauthorize_account(
        &mut self,
        req: &ReauthorizeAccountRequest,
    ) -> Result<AccountSummaryDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("reauthorize_account", params)
    }

    pub fn update_account(
        &mut self,
        req: &UpdateAccountRequest,
    ) -> Result<AccountSummaryDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("update_account", params)
    }

    pub fn delete_account(
        &mut self,
        account_id: &str,
    ) -> Result<DeleteAccountResponseDto, IpcError> {
        let params = serde_json::to_value(DeleteAccountRequest {
            account_id: account_id.to_owned(),
        })?;
        self.call("delete_account", params)
    }

    pub fn list_audit_logs(
        &mut self,
        req: &ListAuditLogsRequest,
    ) -> Result<ListAuditLogsResponseDto, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("list_audit_logs", params)
    }

    pub fn undo_audit_action(
        &mut self,
        undo_token: &str,
    ) -> Result<UndoAuditActionResponseDto, IpcError> {
        let params = serde_json::to_value(UndoAuditActionRequest {
            undo_token: undo_token.to_owned(),
        })?;
        self.call("undo_audit_action", params)
    }

    pub fn call_mcp_tool(
        &mut self,
        req: &IpcMcpCallRequest,
    ) -> Result<IpcMcpToolOutcome, IpcError> {
        let params = serde_json::to_value(req)?;
        self.call("mcp.call_tool", params)
    }
}

pub(crate) fn block_on_isolated<F, T>(fut: F) -> Result<T, std::io::Error>
where
    F: std::future::Future<Output = T> + Send,
    T: Send,
{
    if tokio::runtime::Handle::try_current().is_err() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        return Ok(rt.block_on(fut));
    }
    std::thread::scope(|s| {
        let handle = s.spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            Ok(rt.block_on(fut))
        });
        handle.join().map_err(|_| {
            std::io::Error::other("isolated async IPC worker thread panicked")
        })?
    })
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
pub(crate) const fn sample_current_process_rss_bytes() -> Option<u64> {
    None
}
