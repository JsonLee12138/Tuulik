//! `tuulik-daemon`: headless desktop background daemon implementing
//! `tuulik-core`'s [`tuulik_core::PlatformAdapters`] via tri-platform
//! `Factory + Adapter`, periodic distillation/approval scheduling, and local
//! IPC dispatch.

pub mod account_probe;
pub mod acp_dispatcher;
pub mod approval_scheduler;
pub mod assistant;
pub mod autostart;
pub mod compose;
pub mod distill_scheduler;
pub mod idle_fsm;
pub mod ipc;
pub mod laya_manager;
pub mod legacy_migration;
pub mod local_llm_manager;
pub mod lock;
pub mod mcp_backend;
pub mod notification;
pub mod oauth_login;
pub mod outbox_worker;
pub mod platform;
pub mod quick_reply;
pub mod scheduler;
pub mod server;
pub mod sync_runner;
pub mod sync_supervisor;
pub mod translation;
pub mod tray;
pub mod triage_pipeline;

use std::path::PathBuf;
use std::sync::Arc;

use tuulik_core::{
    BatchedApprovalPolicy, CoreError, ServiceRuntimeInfo, Storage,
    TuulikService,
};
use tuulik_mail::ProviderRegistry;

pub use crate::account_probe::{
    AccountConnectionTester, BoxConnectionTestFuture,
    DEFAULT_CONNECTION_PROBE_TIMEOUT, LiveAccountConnectionTester,
};
pub use crate::approval_scheduler::{
    ApprovalClock, ApprovalClockSnapshot, ApprovalGuiLauncher,
    ApprovalSchedulerHandle, ConfirmCleanupLaunchPlan,
    DEFAULT_APPROVAL_POLL_INTERVAL, SiblingAppConfirmCleanupLauncher,
    SystemApprovalClock, build_confirm_cleanup_launch_plan,
    spawn_approval_scheduler_loop,
};
pub use crate::autostart::{
    AutostartAdapter, AutostartCommandRunner, AutostartFactory, AutostartFs,
    AutostartRegistrationState, AutostartSpec, CommandOutput,
    DesktopAutostartManager, LINUX_SYSTEMD_UNIT_NAME, LinuxAutostartAdapter,
    MACOS_LAUNCH_AGENT_LABEL, MacOsAutostartAdapter, MacOsSmAppServiceBridge,
    OsAutostartCommandRunner, OsAutostartFs, WINDOWS_RUN_KEY,
    WINDOWS_RUN_VALUE, WindowsAutostartAdapter,
};
pub use crate::idle_fsm::{
    BackoffPolicy, DEFAULT_BACKOFF_BASE, DEFAULT_BACKOFF_JITTER_PCT,
    DEFAULT_BACKOFF_MAX, DEFAULT_WAKE_JUMP_THRESHOLD, IdleFsmAction,
    IdleFsmEvent, IdleFsmState, IdleStateMachine, WallClockJumpDetector,
};
pub use crate::ipc::{
    DAEMON_SOCKET_FILE_NAME, DEFAULT_CONNECTION_PROBE_IPC_TIMEOUT,
    DEFAULT_IPC_IO_TIMEOUT, DEFAULT_MCP_IPC_TIMEOUT, DEFAULT_OAUTH_IPC_TIMEOUT,
    DEFAULT_QUICK_REPLY_IPC_TIMEOUT, DEFAULT_SHUTDOWN_IO_TIMEOUT,
    IPC_PROTOCOL_VERSION, IPC_TOKEN_FILE_NAME, IpcAuthAck, IpcAuthHello,
    IpcClient, IpcDispatcher, IpcEndpoint, IpcError, IpcMcpCallRequest,
    IpcMcpToolOutcome, IpcRequest, IpcResponse, MAX_IPC_FRAME_BYTES,
    MAX_SOCKET_PATH_BYTES, OpenApprovalReviewResponseDto, SendMailExecutor,
    generate_and_write_ipc_token, read_bounded_line, read_ipc_token,
    write_bounded_line,
};
pub use crate::laya_manager::LayaManager;
pub use crate::local_llm_manager::LocalLlmManager;
pub use crate::lock::{DAEMON_LOCK_FILE_NAME, InstanceLock};
pub use crate::mcp_backend::{HybridMcpBackend, HybridMcpConfig};
pub use crate::notification::{
    BellRuntimeSink, DEFAULT_DIGEST_POLL_INTERVAL, DesktopNotificationSink,
    LinuxNotificationAdapter, LocalClock, MACOS_OSASCRIPT_ARGV_BODY,
    MacOsNotificationAdapter, NOTIFICATION_COMMAND_TIMEOUT,
    NotificationAdapter, NotificationCommandRunner, NotificationDispatchPlan,
    NotificationExecutionOutcome, NotificationFactory,
    OsNotificationCommandRunner, SystemLocalClock, WINDOWS_TOAST_PS_SCRIPT,
    WindowsNotificationAdapter, current_local_date_and_hhmm,
    current_local_hhmm, current_utc_hhmm, escape_xml_text,
    sanitize_notification_text, spawn_digest_flush_loop,
    spawn_digest_flush_loop_with_clock,
};
pub use crate::oauth_login::{
    BoxOAuthLoginFuture, BrowserOpenPlan, BuiltinCredentialReader,
    EnvVarReader, LiveOAuthLoginRunner, OAuthLoginRunner, OsBrowserOpener,
};
pub use crate::platform::auth::DEFAULT_OS_AUTH_TIMEOUT;
use crate::platform::{DesktopEnv, DesktopPlatformFactory};
pub use crate::quick_reply::{
    BoxSmtpFuture, LiveSmtpQuickReplyTransport, QuickReplyExecutor,
    SmtpQuickReplyTransport, build_quick_reply_receipt_payload,
    map_user_facing_quick_reply_error,
};
use crate::scheduler::{DaemonScheduler, DistillationScheduleConfig};
pub use crate::server::{
    CONNECTION_IO_TIMEOUT, DaemonConfig, DaemonServer, DaemonServerHandle,
    HANDSHAKE_IO_TIMEOUT, MAX_ACTIVE_CONNECTIONS,
};
pub use crate::sync_runner::{
    AccountSyncExecutor, AsyncImapStream, BoxImapStreamFuture,
    ImapStreamConnector, LiveImapSyncExecutor, ServiceAuthStateSink,
    TlsImapStreamConnector, run_account_sync,
};
pub use crate::sync_supervisor::{
    AccountRuntimeStatus, AlwaysReachableProbe, BACKGROUND_ERROR_COOLDOWN,
    DEFAULT_EVENT_BUS_CAPACITY, DEFAULT_MANUAL_SYNC_TIMEOUT,
    DEFAULT_POLL_FALLBACK_INTERVAL, DEFAULT_WAKE_CHECK_INTERVAL, DaemonEvent,
    DaemonEventBus, FolderSyncPhase, GuiEventSubscription, MANUAL_OS_DEBOUNCE,
    NetworkProbe, SupervisorConfig, SupervisorSignal, SupervisorSnapshot,
    SyncErrorNotifier, SyncSupervisor, SyncSupervisorHandle,
    classify_mail_error_zh, sanitize_raw_error_zh,
};
pub use crate::tray::{
    TRAY_ITEM_AUTOSTART, TRAY_ITEM_OPEN_MAIN, TRAY_ITEM_QUIT, TRAY_ITEM_STATUS,
    TRAY_ITEM_SYNC_ALL, TrayAction, TrayActionDispatcher, TrayActionResult,
    TrayMenuItemModel, TrayMenuModel, build_tray_menu_model,
    summarize_persisted_accounts, summarize_supervisor_snapshot,
};
pub use crate::triage_pipeline::{
    BellDispatchSink, NoopBellDispatchSink, TriageOutcome, TriagePipeline,
    TriagedBellDispatch, spawn_triage_event_consumer,
};

/// Top-level headless daemon runtime container.
#[derive(Debug)]
pub struct DaemonRuntime {
    pub env: DesktopEnv,
    pub endpoint: IpcEndpoint,
    pub service: Arc<TuulikService>,
    pub scheduler: DaemonScheduler,
    pub ipc: IpcDispatcher,
}

impl DaemonRuntime {
    /// Boot a headless daemon runtime backed by the provided [`Storage`].
    pub fn boot(
        env: DesktopEnv,
        daemon_executable: PathBuf,
        storage: Storage,
        ipc_token: impl Into<String>,
    ) -> Self {
        let endpoint = IpcEndpoint::resolve(&env);
        let adapters = DesktopPlatformFactory::build(&env, daemon_executable);
        let approval_policy = BatchedApprovalPolicy::default();
        let scheduler = DaemonScheduler::new(
            DistillationScheduleConfig::default(),
            approval_policy.clone(),
        );
        let service = TuulikService::new(
            storage,
            adapters,
            approval_policy,
            ServiceRuntimeInfo {
                connected: true,
                daemon_version: env!("CARGO_PKG_VERSION").to_owned(),
                rss_bytes: 0,
                next_distillation_at: Some("03:00".to_owned()),
                decision_provider: "laya-sidecar".to_owned(),
                generative_provider: "direct-api".to_owned(),
            },
        )
        .into_shared();
        let ipc = IpcDispatcher::new(service.clone(), ipc_token);

        Self {
            env,
            endpoint,
            service,
            scheduler,
            ipc,
        }
    }

    /// Boot an ephemeral in-memory daemon runtime (for smoke checks & tests).
    pub fn boot_in_memory(
        ipc_token: impl Into<String>,
    ) -> Result<Self, CoreError> {
        let env = DesktopEnv::current();
        let exe = std::env::current_exe()
            .unwrap_or_else(|_| PathBuf::from("tuulik-daemon"));
        let storage = Storage::open_in_memory()?;
        Ok(Self::boot(env, exe, storage, ipc_token))
    }

    /// Return the count of built-in mail providers registered in `tuulik-mail`.
    pub const fn registered_provider_count(&self) -> usize {
        ProviderRegistry::all().len()
    }
}

/// Entrypoint shared by `tuulik-daemon` and `tuulik daemon` (`JSO-392`).
pub fn run_daemon_cli() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    run_daemon_cli_from_args(&args)
}

/// Execute the headless `tuulik-daemon` event loop with explicit CLI arguments
/// (without parsing `argv[0]`).
pub fn run_daemon_cli_from_args(args: &[String]) -> std::process::ExitCode {
    init_daemon_tracing_stderr();

    let (data_dir, channel) = match resolve_daemon_cli_target(args) {
        Ok(pair) => pair,
        Err(err) => {
            eprintln!("tuulik-daemon configuration error: {err}");
            return std::process::ExitCode::FAILURE;
        }
    };

    let env = crate::platform::DesktopEnv::current().with_channel(channel);
    let mut config = crate::server::DaemonConfig::for_data_dir(data_dir);
    config.env = env;

    match crate::server::DaemonServer::start(config) {
        Ok(handle) => {
            tracing::info!(
                version = env!("CARGO_PKG_VERSION"),
                channel = channel.as_str(),
                endpoint = ?handle.endpoint(),
                data_dir = %handle.data_dir().display(),
                "tuulik-daemon started"
            );
            handle.wait_until_shutdown();
            handle.shutdown();
            tracing::info!("tuulik-daemon exited cleanly");
            std::process::ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("tuulik-daemon failed to start: {err}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn init_daemon_tracing_stderr() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();
}

fn resolve_daemon_cli_target(
    args: &[String],
) -> Result<(PathBuf, crate::platform::AppChannel), String> {
    let mut explicit_dir: Option<PathBuf> = None;
    let mut channel = crate::platform::AppChannel::compiled();
    let mut idx = 0_usize;
    while let Some(arg) = args.get(idx) {
        if arg == "--data-dir" {
            let value = args
                .get(idx + 1)
                .ok_or_else(|| "missing value after `--data-dir`".to_owned())?;
            explicit_dir = Some(PathBuf::from(value));
            idx += 2;
        } else if let Some(rest) = arg.strip_prefix("--data-dir=") {
            explicit_dir = Some(PathBuf::from(rest));
            idx += 1;
        } else if arg == "--channel" {
            let value = args
                .get(idx + 1)
                .ok_or_else(|| "missing value after `--channel`".to_owned())?;
            channel =
                crate::platform::AppChannel::parse(value).ok_or_else(|| {
                    format!(
                        "unknown channel `{value}` (expected dev|beta|stable)"
                    )
                })?;
            idx += 2;
        } else if let Some(rest) = arg.strip_prefix("--channel=") {
            channel =
                crate::platform::AppChannel::parse(rest).ok_or_else(|| {
                    format!(
                        "unknown channel `{rest}` (expected dev|beta|stable)"
                    )
                })?;
            idx += 1;
        } else {
            return Err(format!("unknown daemon option `{arg}`"));
        }
    }

    let data_dir = if let Some(dir) = explicit_dir {
        dir
    } else if let Some(env_dir) = std::env::var_os("TUULIK_DATA_DIR")
        && !env_dir.is_empty()
    {
        PathBuf::from(env_dir)
    } else {
        DesktopEnv::current()
            .with_channel(channel)
            .app_data_dir()
            .ok_or_else(|| {
                "unable to determine Tuulik app data directory".to_owned()
            })?
    };

    Ok((data_dir, channel))
}

#[cfg(test)]
mod tests;
