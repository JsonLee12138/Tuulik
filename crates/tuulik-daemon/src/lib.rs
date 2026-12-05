//! `tuulik-daemon`: headless desktop background daemon implementing
//! `tuulik-core`'s [`tuulik_core::PlatformAdapters`] via tri-platform
//! `Factory + Adapter`, periodic distillation/approval scheduling, and local
//! IPC dispatch.

pub mod account_probe;
pub mod autostart;
pub mod distill_scheduler;
pub mod idle_fsm;
pub mod ipc;
pub mod lock;
pub mod notification;
pub mod oauth_login;
pub mod outbox_worker;
pub mod platform;
pub mod quick_reply;
pub mod scheduler;
pub mod server;
pub mod sync_runner;
pub mod sync_supervisor;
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
    DEFAULT_IPC_IO_TIMEOUT, DEFAULT_OAUTH_IPC_TIMEOUT,
    DEFAULT_QUICK_REPLY_IPC_TIMEOUT, DEFAULT_SHUTDOWN_IO_TIMEOUT,
    IPC_PROTOCOL_VERSION, IPC_TOKEN_FILE_NAME, IpcAuthAck, IpcAuthHello,
    IpcClient, IpcDispatcher, IpcEndpoint, IpcError, IpcRequest, IpcResponse,
    MAX_IPC_FRAME_BYTES, MAX_SOCKET_PATH_BYTES, generate_and_write_ipc_token,
    read_bounded_line, read_ipc_token, write_bounded_line,
};
pub use crate::lock::{DAEMON_LOCK_FILE_NAME, InstanceLock};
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
    DaemonEventBus, FolderSyncPhase, MANUAL_OS_DEBOUNCE, NetworkProbe,
    SupervisorConfig, SupervisorSignal, SupervisorSnapshot, SyncErrorNotifier,
    SyncSupervisor, SyncSupervisorHandle, classify_mail_error_zh,
    sanitize_raw_error_zh,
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

#[cfg(test)]
mod tests;
