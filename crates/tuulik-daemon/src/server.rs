//! Live single-instance Local IPC server for `tuulik-daemon`.
//!
//! Coordinates:
//! 1. OS-level `daemon.lock` single-instance exclusivity,
//! 2. `SQLite` WAL database initialization + `LazyCredentialStore` (backed by
//!    native OS Keychain by default, with explicit opt-in override for tests),
//! 3. `0600` 32-byte random `ipc.token` atomic creation,
//! 4. Hardened cross-platform Local IPC listener (`0700` dir + symlink/UID
//!    validation + `is_socket()` stale cleanup + `0600` Unix socket, or Windows
//!    Named Pipe via `interprocess`),
//! 5. Bounded concurrent connections (`MAX_ACTIVE_CONNECTIONS`), handshake &
//!    read/write timeouts, and zero-polling `Condvar` + blocking `accept()`
//!    self-connect shutdown wake.

use std::fmt;
#[cfg(unix)]
use std::fs;
use std::io::{BufReader, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use interprocess::local_socket::traits::{Listener as _, Stream as _};
use interprocess::local_socket::{
    Listener, ListenerOptions, Stream as LocalSocketStream,
};
use tuulik_core::{
    AutostartManager, BatchedApprovalPolicy, CREDENTIALS_FILE_NAME, KeyStore,
    LazyCredentialStore, NotificationSink, OsAuthVerifier, ServiceRuntimeInfo,
    Storage, TuulikService,
};

use crate::account_probe::{
    AccountConnectionTester, LiveAccountConnectionTester,
};
use crate::acp_dispatcher::{AcpDispatcher, spawn_acp_dispatcher_loop};
use crate::approval_scheduler::{
    ApprovalClock, ApprovalGuiLauncher, ApprovalSchedulerHandle,
    DEFAULT_APPROVAL_POLL_INTERVAL, SiblingAppConfirmCleanupLauncher,
    SystemApprovalClock, spawn_approval_scheduler_loop,
};
use crate::distill_scheduler::{
    DEFAULT_DISTILL_POLL_INTERVAL, DistillSchedulerHandle,
    spawn_distill_scheduler_loop,
};
use crate::ipc::{
    IPC_PROTOCOL_VERSION, IPC_TOKEN_FILE_NAME, IpcAuthAck, IpcAuthHello,
    IpcDispatcher, IpcEndpoint, IpcError, IpcRequest, IpcResponse,
    MAX_IPC_FRAME_BYTES, UnsubscribeExecutor, apply_stream_timeouts,
    generate_and_write_ipc_token, read_bounded_line, write_bounded_line,
};
use crate::lock::InstanceLock;
#[cfg(unix)]
use crate::lock::ensure_private_dir;
use crate::notification::{
    BellRuntimeSink, DEFAULT_DIGEST_POLL_INTERVAL, SystemLocalClock,
    spawn_digest_flush_loop_with_clock_and_acp,
};
use crate::oauth_login::OAuthLoginRunner;
use crate::outbox_worker::{
    DEFAULT_OUTBOX_POLL_INTERVAL, LiveImapMutationExecutor, OutboxWorker,
    RemoteMutationExecutor, spawn_outbox_worker_loop,
};
use crate::platform::keystore::{
    DesktopKeyStore, FileRootKeyStore, ROOT_KEY_FILE_NAME,
};
use crate::platform::{AppChannel, DesktopEnv, DesktopPlatformFactory};
use crate::quick_reply::{QuickReplyExecutor, SmtpQuickReplyTransport};
use crate::scheduler::{DaemonScheduler, DistillationScheduleConfig};
use crate::sync_runner::{AccountSyncExecutor, LiveImapSyncExecutor};
use crate::sync_supervisor::{
    AlwaysReachableProbe, DaemonEventBus, SupervisorConfig, SyncSupervisor,
    SyncSupervisorHandle,
};
use crate::triage_pipeline::{TriagePipeline, spawn_triage_event_consumer};

/// Hard ceiling on simultaneous active client handler threads.
pub const MAX_ACTIVE_CONNECTIONS: usize = 64;

/// Bounded I/O timeout enforced while waiting for the first `AuthHello` frame.
pub const HANDSHAKE_IO_TIMEOUT: Duration = Duration::from_secs(5);

/// Bounded I/O timeout enforced on authenticated client connections.
pub const CONNECTION_IO_TIMEOUT: Duration = Duration::from_secs(30);

/// Event-driven shutdown coordinator avoiding idle sleep-polling loops.
#[derive(Debug)]
struct ShutdownSignal {
    requested: AtomicBool,
    lock: Mutex<bool>,
    cvar: Condvar,
    async_notify: tokio::sync::Notify,
    endpoint: IpcEndpoint,
}

impl ShutdownSignal {
    fn new(endpoint: IpcEndpoint) -> Self {
        Self {
            requested: AtomicBool::new(false),
            lock: Mutex::new(false),
            cvar: Condvar::new(),
            async_notify: tokio::sync::Notify::new(),
            endpoint,
        }
    }

    fn is_requested(&self) -> bool {
        self.requested.load(Ordering::Acquire)
    }

    fn signal_and_wake(&self) {
        let was_already_requested = self.requested.swap(true, Ordering::AcqRel);
        if let Ok(mut guard) = self.lock.lock() {
            *guard = true;
            self.cvar.notify_all();
        }
        self.async_notify.notify_waiters();
        if !was_already_requested {
            // Wake the blocking `listener.accept()` call cleanly.
            if let Ok(name) = self.endpoint.to_socket_name() {
                let _ = LocalSocketStream::connect(name);
            }
        }
    }

    async fn wait_async(&self) {
        while !self.requested.load(Ordering::Acquire) {
            self.async_notify.notified().await;
        }
    }

    fn wait(&self) {
        let Ok(mut guard) = self.lock.lock() else {
            return;
        };
        while !*guard && !self.requested.load(Ordering::Acquire) {
            match self.cvar.wait(guard) {
                Ok(next) => guard = next,
                Err(_) => break,
            }
        }
    }
}

struct ConnectionGuard {
    counter: Arc<AtomicUsize>,
}

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::AcqRel);
    }
}

fn try_acquire_connection_slot(
    counter: &Arc<AtomicUsize>,
    max_connections: usize,
) -> Option<ConnectionGuard> {
    let mut current = counter.load(Ordering::Acquire);
    while current < max_connections {
        match counter.compare_exchange_weak(
            current,
            current + 1,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => {
                return Some(ConnectionGuard {
                    counter: counter.clone(),
                });
            }
            Err(observed) => current = observed,
        }
    }
    None
}

/// Configuration for booting a live persistent [`DaemonServer`].
#[derive(Clone)]
pub struct DaemonConfig {
    pub env: DesktopEnv,
    pub data_dir: PathBuf,
    pub daemon_executable: PathBuf,
    pub endpoint_override: Option<IpcEndpoint>,
    pub key_store_override: Option<Arc<dyn KeyStore>>,
    pub notification_sink_override: Option<Arc<dyn NotificationSink>>,
    pub autostart_manager_override: Option<Arc<dyn AutostartManager>>,
    pub os_auth_verifier_override: Option<Arc<dyn OsAuthVerifier>>,
    pub sync_executor_override: Option<Arc<dyn AccountSyncExecutor>>,
    pub unsubscribe_executor_override: Option<Arc<dyn UnsubscribeExecutor>>,
    pub mutation_executor_override: Option<Arc<dyn RemoteMutationExecutor>>,
    pub connection_tester_override: Option<Arc<dyn AccountConnectionTester>>,
    pub oauth_login_runner_override: Option<Arc<dyn OAuthLoginRunner>>,
    pub smtp_quick_reply_transport_override:
        Option<Arc<dyn SmtpQuickReplyTransport>>,
    pub approval_clock_override: Option<Arc<dyn ApprovalClock>>,
    pub approval_gui_launcher_override: Option<Arc<dyn ApprovalGuiLauncher>>,
    pub enable_supervisor: Option<bool>,
    pub max_connections: usize,
}

impl fmt::Debug for DaemonConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DaemonConfig")
            .field("env", &self.env)
            .field("data_dir", &self.data_dir)
            .field("daemon_executable", &self.daemon_executable)
            .field("endpoint_override", &self.endpoint_override)
            .field("enable_supervisor", &self.enable_supervisor)
            .field("max_connections", &self.max_connections)
            .finish_non_exhaustive()
    }
}

impl DaemonConfig {
    /// Construct a production daemon config for `data_dir` using the current
    /// host desktop environment and native OS Keychain (`DesktopKeyStore`).
    pub fn for_data_dir(data_dir: PathBuf) -> Self {
        let env = DesktopEnv::current();
        let daemon_executable = std::env::current_exe()
            .unwrap_or_else(|_| PathBuf::from("tuulik-daemon"));
        Self {
            env,
            data_dir,
            daemon_executable,
            endpoint_override: None,
            key_store_override: None,
            notification_sink_override: None,
            autostart_manager_override: None,
            os_auth_verifier_override: None,
            sync_executor_override: None,
            unsubscribe_executor_override: None,
            mutation_executor_override: None,
            connection_tester_override: None,
            oauth_login_runner_override: None,
            smtp_quick_reply_transport_override: None,
            approval_clock_override: None,
            approval_gui_launcher_override: None,
            enable_supervisor: None,
            max_connections: MAX_ACTIVE_CONNECTIONS,
        }
    }

    /// Explicitly opt in to a scoped `0600` file-backed root keystore inside
    /// `data_dir` (for headless integration tests without OS Keychain prompts).
    #[must_use]
    pub fn with_file_root_key(mut self) -> Self {
        let path = self.data_dir.join(ROOT_KEY_FILE_NAME);
        self.key_store_override = Some(Arc::new(FileRootKeyStore::new(path)));
        self
    }

    /// Inject a custom [`KeyStore`] implementation.
    #[must_use]
    pub fn with_key_store(mut self, key_store: Arc<dyn KeyStore>) -> Self {
        self.key_store_override = Some(key_store);
        self
    }

    /// Inject a custom [`NotificationSink`] implementation (e.g. GUI-hosted
    /// clickable OS notifications).
    #[must_use]
    pub fn with_notification_sink(
        mut self,
        sink: Arc<dyn NotificationSink>,
    ) -> Self {
        self.notification_sink_override = Some(sink);
        self
    }

    /// Inject a custom [`AutostartManager`] (e.g. zero-side-effect in-memory
    /// adapter for IPC tests).
    #[must_use]
    pub fn with_autostart_manager(
        mut self,
        manager: Arc<dyn AutostartManager>,
    ) -> Self {
        self.autostart_manager_override = Some(manager);
        self
    }

    /// Inject a custom [`AccountSyncExecutor`] (for deterministic integration
    /// tests without live external mail servers).
    #[must_use]
    pub fn with_sync_executor(
        mut self,
        executor: Arc<dyn AccountSyncExecutor>,
    ) -> Self {
        self.sync_executor_override = Some(executor);
        self
    }

    /// Inject a custom [`OsAuthVerifier`] (for deterministic approval batch
    /// tests without OS Touch ID / password prompts).
    #[must_use]
    pub fn with_os_auth_verifier(
        mut self,
        verifier: Arc<dyn OsAuthVerifier>,
    ) -> Self {
        self.os_auth_verifier_override = Some(verifier);
        self
    }

    /// Inject a custom [`UnsubscribeExecutor`] (for offline/loopback
    /// `unsubscribe_sender` IPC tests).
    #[must_use]
    pub fn with_unsubscribe_executor(
        mut self,
        executor: Arc<dyn UnsubscribeExecutor>,
    ) -> Self {
        self.unsubscribe_executor_override = Some(executor);
        self
    }

    /// Inject a custom [`RemoteMutationExecutor`] for the background outbox
    /// worker.
    #[must_use]
    pub fn with_mutation_executor(
        mut self,
        executor: Arc<dyn RemoteMutationExecutor>,
    ) -> Self {
        self.mutation_executor_override = Some(executor);
        self
    }

    /// Inject a custom [`AccountConnectionTester`] for deterministic pre-save
    /// IMAP probe tests.
    #[must_use]
    pub fn with_connection_tester(
        mut self,
        tester: Arc<dyn AccountConnectionTester>,
    ) -> Self {
        self.connection_tester_override = Some(tester);
        self
    }

    /// Inject a custom [`OAuthLoginRunner`] for deterministic `OAuth2` login
    /// tests.
    #[must_use]
    pub fn with_oauth_login_runner(
        mut self,
        runner: Arc<dyn OAuthLoginRunner>,
    ) -> Self {
        self.oauth_login_runner_override = Some(runner);
        self
    }

    /// Inject a custom [`SmtpQuickReplyTransport`] for deterministic quick
    /// reply IPC tests without real external SMTP servers.
    #[must_use]
    pub fn with_smtp_quick_reply_transport(
        mut self,
        transport: Arc<dyn SmtpQuickReplyTransport>,
    ) -> Self {
        self.smtp_quick_reply_transport_override = Some(transport);
        self
    }

    /// Inject a custom [`ApprovalClock`] for deterministic local-timezone
    /// batched-approval scheduler tests.
    #[must_use]
    pub fn with_approval_clock(
        mut self,
        clock: Arc<dyn ApprovalClock>,
    ) -> Self {
        self.approval_clock_override = Some(clock);
        self
    }

    /// Inject a custom [`ApprovalGuiLauncher`] for deterministic offline
    /// `--confirm-cleanup` fallback tests.
    #[must_use]
    pub fn with_approval_gui_launcher(
        mut self,
        launcher: Arc<dyn ApprovalGuiLauncher>,
    ) -> Self {
        self.approval_gui_launcher_override = Some(launcher);
        self
    }

    /// Explicitly enable or disable the background `IMAP IDLE`
    /// [`SyncSupervisor`] thread. Defaults to enabled in production and
    /// disabled when `sync_executor_override` is injected for offline unit
    /// tests.
    #[must_use]
    pub const fn with_supervisor_enabled(mut self, enabled: bool) -> Self {
        self.enable_supervisor = Some(enabled);
        self
    }

    /// Override the maximum concurrent active IPC connections.
    #[must_use]
    pub fn with_max_connections(mut self, max_connections: usize) -> Self {
        self.max_connections = max_connections.max(1);
        self
    }

    /// Resolve the effective [`IpcEndpoint`] for this configuration.
    pub fn resolved_endpoint(&self) -> IpcEndpoint {
        self.endpoint_override.clone().unwrap_or_else(|| {
            IpcEndpoint::resolve_for_data_dir(
                self.env.os,
                &self.data_dir,
                self.env.username.as_deref(),
            )
        })
    }
}

/// Running headless daemon server handle.
///
/// Dropping this handle gracefully shuts down the accept loop, cleans up the
/// Unix socket file, and releases `daemon.lock`.
pub struct DaemonServerHandle {
    data_dir: PathBuf,
    endpoint: IpcEndpoint,
    service: Arc<TuulikService>,
    dispatcher: Arc<IpcDispatcher>,
    scheduler: DaemonScheduler,
    approval_scheduler: ApprovalSchedulerHandle,
    supervisor_handle: Option<SyncSupervisorHandle>,
    supervisor_thread: Option<JoinHandle<()>>,
    shared_limiter: Arc<tuulik_mail::AccountConcurrencyLimiter>,
    shutdown_signal: Arc<ShutdownSignal>,
    active_connections: Arc<AtomicUsize>,
    accept_thread: Option<JoinHandle<()>>,
    _lock: InstanceLock,
}

impl fmt::Debug for DaemonServerHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DaemonServerHandle")
            .field("data_dir", &self.data_dir)
            .field("endpoint", &self.endpoint)
            .finish_non_exhaustive()
    }
}

impl DaemonServerHandle {
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub const fn endpoint(&self) -> &IpcEndpoint {
        &self.endpoint
    }

    pub fn token_path(&self) -> PathBuf {
        self.data_dir.join(IPC_TOKEN_FILE_NAME)
    }

    pub const fn service(&self) -> &Arc<TuulikService> {
        &self.service
    }

    pub const fn dispatcher(&self) -> &Arc<IpcDispatcher> {
        &self.dispatcher
    }

    pub const fn scheduler(&self) -> &DaemonScheduler {
        &self.scheduler
    }

    pub const fn approval_scheduler(&self) -> &ApprovalSchedulerHandle {
        &self.approval_scheduler
    }

    pub const fn supervisor(&self) -> Option<&SyncSupervisorHandle> {
        self.supervisor_handle.as_ref()
    }

    /// Return the supervisor's [`DaemonEventBus`] when the background
    /// supervisor is active.
    pub fn event_bus(&self) -> Option<&DaemonEventBus> {
        self.supervisor_handle
            .as_ref()
            .map(SyncSupervisorHandle::event_bus)
    }

    pub const fn shared_limiter(
        &self,
    ) -> &Arc<tuulik_mail::AccountConcurrencyLimiter> {
        &self.shared_limiter
    }

    pub fn is_shutdown_requested(&self) -> bool {
        self.shutdown_signal.is_requested()
    }

    /// Signal asynchronous shutdown without consuming the handle (useful for
    /// shared desktop handles prior to `shutdown()`).
    pub fn request_shutdown(&self) {
        if let Some(sup) = &self.supervisor_handle {
            sup.shutdown();
        }
        self.shutdown_signal.signal_and_wake();
    }

    /// Block the current thread on a [`Condvar`] until shutdown is signaled
    /// (zero idle CPU polling).
    pub fn wait_until_shutdown(&self) {
        self.shutdown_signal.wait();
    }

    /// Gracefully stop the accept loop and clean up the socket endpoint.
    pub fn shutdown(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.dispatcher.shutdown_laya();
        self.dispatcher.shutdown_local_llm();
        if let Some(sup) = &self.supervisor_handle {
            sup.shutdown();
        }
        self.shutdown_signal.signal_and_wake();
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
        // Briefly wait for in-flight IPC connection threads to finish dropping
        // their stream handles (important on Windows Named Pipes where
        // `FILE_FLAG_FIRST_PIPE_INSTANCE` rejects rebind until handles close).
        let drain_deadline =
            std::time::Instant::now() + Duration::from_millis(500);
        while self.active_connections.load(Ordering::Acquire) > 0
            && std::time::Instant::now() < drain_deadline
        {
            thread::sleep(Duration::from_millis(10));
        }
        if let Some(handle) = self.supervisor_thread.take() {
            let _ = handle.join();
        }
        cleanup_unix_socket(&self.endpoint);
    }
}

impl Drop for DaemonServerHandle {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

/// Entrypoint for starting a live single-instance [`DaemonServerHandle`].
#[derive(Clone, Copy, Debug, Default)]
pub struct DaemonServer;

impl DaemonServer {
    /// Acquire `daemon.lock`, initialize `SQLite` WAL + `LazyCredentialStore`,
    /// write `0600` `ipc.token`, bind Local IPC listener, and spawn the
    /// blocking accept loop.
    pub fn start(config: DaemonConfig) -> Result<DaemonServerHandle, IpcError> {
        // 1. Acquire single-instance exclusive lock first.
        let lock = InstanceLock::acquire(&config.data_dir)?;

        // 1b. Non-destructive one-time migration from v0.1.0-beta.1
        //     (`tuulik-beta`) into the unified Stable directory (`tuulik`).
        let _ = crate::legacy_migration::migrate_legacy_beta_if_needed(
            &config.env,
            &config.data_dir,
        );

        // 2. Open SQLite WAL storage and wire LazyCredentialStore.
        let db_path = config.data_dir.join("tuulik.db");
        let storage = Storage::open(&db_path)?;

        let mut adapters = DesktopPlatformFactory::build(
            &config.env,
            config.daemon_executable.clone(),
        );
        let key_store: Arc<dyn KeyStore> =
            config.key_store_override.clone().unwrap_or_else(|| {
                if config.env.channel == AppChannel::Dev {
                    Arc::new(FileRootKeyStore::new(
                        config.data_dir.join(ROOT_KEY_FILE_NAME),
                    ))
                } else {
                    Arc::new(DesktopKeyStore::for_data_dir(
                        config.env.clone(),
                        config.data_dir.clone(),
                    ))
                }
            });
        adapters.key_store = key_store.clone();
        if let Some(notification_sink) =
            config.notification_sink_override.clone()
        {
            adapters.notification_sink = notification_sink;
        }
        if let Some(autostart_mgr) = config.autostart_manager_override.clone() {
            adapters.autostart_manager = autostart_mgr;
        }
        if let Some(os_auth) = config.os_auth_verifier_override.clone() {
            adapters.os_auth_verifier = os_auth;
        }

        let aad_binding = format!(
            "tuulik:user:{}",
            config.env.username.as_deref().unwrap_or("local")
        );
        let credential_store = Arc::new(LazyCredentialStore::new(
            config.data_dir.join(CREDENTIALS_FILE_NAME),
            aad_binding,
            key_store,
        ));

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
        .with_credential_store(credential_store.clone())
        .into_shared();

        // 3. Generate and atomically write 0600 32-byte random ipc.token.
        let token = generate_and_write_ipc_token(&config.data_dir)?;

        // 4. Hardened endpoint validation & bind (`0700` dir + `0600` socket).
        let endpoint = config.resolved_endpoint();
        prepare_endpoint_for_bind(&endpoint, &config.data_dir)?;
        let listener = bind_listener(&endpoint)?;

        let shutdown_signal = Arc::new(ShutdownSignal::new(endpoint.clone()));
        let hook_signal = shutdown_signal.clone();
        let shared_limiter =
            Arc::new(tuulik_mail::AccountConcurrencyLimiter::new());
        let live_executor = Arc::new(LiveImapSyncExecutor::with_service_oauth(
            shared_limiter.clone(),
            credential_store,
            service.clone(),
        ));
        let quick_reply_executor = {
            let base = QuickReplyExecutor::new(live_executor.clone());
            Arc::new(match config.smtp_quick_reply_transport_override {
                Some(transport) => base.with_transport(transport),
                None => base,
            })
        };
        let default_connection_tester: Arc<dyn AccountConnectionTester> =
            Arc::new(
                LiveAccountConnectionTester::new()
                    .with_limiter(shared_limiter.clone()),
            );
        let default_executor: Arc<dyn AccountSyncExecutor> =
            live_executor.clone();
        let distill_scheduler = DistillSchedulerHandle::new(service.clone());
        let approval_clock: Arc<dyn ApprovalClock> = config
            .approval_clock_override
            .clone()
            .unwrap_or_else(|| Arc::new(SystemApprovalClock));
        let approval_gui_launcher: Arc<dyn ApprovalGuiLauncher> = config
            .approval_gui_launcher_override
            .clone()
            .unwrap_or_else(|| {
                Arc::new(SiblingAppConfirmCleanupLauncher::new(
                    config.env.os,
                    config.daemon_executable.clone(),
                    config.data_dir.clone(),
                ))
            });
        let mutation_executor_override =
            config.mutation_executor_override.clone();

        let _ = service.recover_stale_syncing_accounts();

        let should_start_supervisor = config
            .enable_supervisor
            .unwrap_or_else(|| config.sync_executor_override.is_none());
        let (
            supervisor_handle,
            approval_scheduler,
            acp_dispatcher,
            supervisor_thread,
        ) = if should_start_supervisor {
            let (handle_tx, handle_rx) = std::sync::mpsc::channel::<
                Result<
                    (
                        SyncSupervisorHandle,
                        ApprovalSchedulerHandle,
                        AcpDispatcher,
                    ),
                    String,
                >,
            >();
            let sup_service = service.clone();
            let sup_executor = live_executor;
            let sup_distill = distill_scheduler.clone();
            let sup_env = config.env.clone();
            let sup_clock = approval_clock.clone();
            let sup_gui_launcher = approval_gui_launcher.clone();
            let sup_mutation_override = mutation_executor_override;
            let sup_shutdown = shutdown_signal.clone();
            let sup_thread = thread::Builder::new()
                .name("tuulik-sync-supervisor".to_owned())
                .spawn(move || {
                    let rt = match tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    {
                        Ok(rt) => rt,
                        Err(err) => {
                            let _ = handle_tx.send(Err(err.to_string()));
                            return;
                        }
                    };
                    rt.block_on(async move {
                        let supervisor = SyncSupervisor::start(
                            sup_service.clone(),
                            sup_executor.clone(),
                            SupervisorConfig {
                                auto_sync_sent: true,
                                ..SupervisorConfig::default()
                            },
                            Arc::new(AlwaysReachableProbe),
                        );
                        let handle = supervisor.handle().clone();
                        let approval_sched =
                            ApprovalSchedulerHandle::with_dependencies(
                                sup_service.clone(),
                                handle.event_bus().clone(),
                                sup_env,
                                sup_clock,
                                sup_gui_launcher,
                            );
                        let (bg_shutdown_tx, bg_shutdown_rx) =
                            tokio::sync::watch::channel(false);
                        let (acp_dispatcher, acp_rx) = AcpDispatcher::channel();
                        let bell_sink = Arc::new(
                            BellRuntimeSink::new(sup_service.clone())
                                .with_acp_dispatcher(acp_dispatcher.clone()),
                        );
                        let triage_pipeline = Arc::new(
                            TriagePipeline::new(sup_service.clone(), bell_sink)
                                .with_acp_dispatcher(acp_dispatcher.clone()),
                        );
                        let triage_task = spawn_triage_event_consumer(
                            handle.event_bus(),
                            triage_pipeline,
                            bg_shutdown_rx.clone(),
                        );
                        let digest_task =
                            spawn_digest_flush_loop_with_clock_and_acp(
                                sup_service.clone(),
                                DEFAULT_DIGEST_POLL_INTERVAL,
                                Arc::new(SystemLocalClock),
                                Some(acp_dispatcher.clone()),
                                bg_shutdown_rx.clone(),
                            );
                        let distill_task = spawn_distill_scheduler_loop(
                            sup_distill,
                            DEFAULT_DISTILL_POLL_INTERVAL,
                            bg_shutdown_rx.clone(),
                        );
                        let approval_task = spawn_approval_scheduler_loop(
                            approval_sched.clone(),
                            DEFAULT_APPROVAL_POLL_INTERVAL,
                            bg_shutdown_rx.clone(),
                        );
                        let acp_task = spawn_acp_dispatcher_loop(
                            sup_service.clone(),
                            acp_rx,
                            bg_shutdown_rx.clone(),
                        );
                        let mutation_exec: Arc<dyn RemoteMutationExecutor> =
                            sup_mutation_override.unwrap_or_else(|| {
                                Arc::new(LiveImapMutationExecutor::new(
                                    sup_executor,
                                ))
                            });
                        let outbox_worker = Arc::new(OutboxWorker::new(
                            sup_service,
                            mutation_exec,
                        ));
                        let outbox_task = spawn_outbox_worker_loop(
                            outbox_worker,
                            DEFAULT_OUTBOX_POLL_INTERVAL,
                            bg_shutdown_rx,
                        );
                        let _ = handle_tx.send(Ok((
                            handle,
                            approval_sched,
                            acp_dispatcher,
                        )));
                        // Wait cleanly on Notify with zero idle CPU polling.
                        sup_shutdown.wait_async().await;
                        let _ = bg_shutdown_tx.send(true);
                        let _ = tokio::time::timeout(
                            Duration::from_millis(800),
                            async {
                                let _ = tokio::join!(
                                    triage_task,
                                    digest_task,
                                    distill_task,
                                    approval_task,
                                    acp_task,
                                    outbox_task
                                );
                            },
                        )
                        .await;
                        supervisor
                            .shutdown_and_wait(Duration::from_secs(2))
                            .await;
                    });
                })?;
            match handle_rx.recv() {
                Ok(Ok((handle, approval_sched, acp_dispatcher))) => (
                    Some(handle),
                    approval_sched,
                    Some(acp_dispatcher),
                    Some(sup_thread),
                ),
                Ok(Err(err)) => {
                    let _ = sup_thread.join();
                    return Err(IpcError::Protocol(format!(
                        "failed to start sync supervisor: {err}"
                    )));
                }
                Err(_) => {
                    let _ = sup_thread.join();
                    return Err(IpcError::Protocol(
                        "sync supervisor exited during startup".to_owned(),
                    ));
                }
            }
        } else {
            let bus = DaemonEventBus::new(
                crate::sync_supervisor::DEFAULT_EVENT_BUS_CAPACITY,
            );
            let approval_sched = ApprovalSchedulerHandle::with_dependencies(
                service.clone(),
                bus,
                config.env.clone(),
                approval_clock,
                approval_gui_launcher.clone(),
            );
            (None, approval_sched, None, None)
        };

        let mut raw_dispatcher = IpcDispatcher::with_shutdown_hook(
            service.clone(),
            token.as_str(),
            Arc::new(move || hook_signal.signal_and_wake()),
        )
        .with_sync_executor(default_executor)
        .with_quick_reply_executor(quick_reply_executor)
        .with_attachment_cache_dir(config.data_dir.join("attachments"))
        .with_connection_tester(default_connection_tester)
        .with_distill_scheduler(distill_scheduler)
        .with_approval_gui_launcher(approval_gui_launcher);
        if let Some(acp) = acp_dispatcher {
            raw_dispatcher = raw_dispatcher.with_acp_dispatcher(acp);
        }
        let laya_bus = if let Some(sup) = supervisor_handle.clone() {
            raw_dispatcher = raw_dispatcher.with_supervisor(sup.clone());
            sup.event_bus().clone()
        } else {
            let bus = approval_scheduler.event_bus().clone();
            raw_dispatcher = raw_dispatcher.with_event_bus(bus.clone());
            bus
        };
        let laya_manager = Arc::new(crate::laya_manager::LayaManager::new(
            config.data_dir.clone(),
            service.clone(),
            Some(laya_bus.clone()),
        ));
        laya_manager.autostart_if_configured();
        raw_dispatcher = raw_dispatcher.with_laya_manager(laya_manager);
        let assistant_bus = laya_bus.clone();
        let local_llm_manager =
            Arc::new(crate::local_llm_manager::LocalLlmManager::new(
                config.data_dir.clone(),
                service.clone(),
                Some(laya_bus),
            ));
        tuulik_ai::register_local_llm_bridge(local_llm_manager.clone());
        raw_dispatcher =
            raw_dispatcher.with_local_llm_manager(local_llm_manager);
        let assistant_mcp = std::env::current_exe().ok().map(|exe| {
            let bin = exe
                .parent()
                .map(|p| p.join("tuulik"))
                .filter(|p| p.is_file())
                .unwrap_or(exe);
            let mcp = tuulik_ai::AssistantMcpServer {
                name: "tuulik".to_owned(),
                command: bin.to_string_lossy().into_owned(),
                args: vec!["mcp".to_owned(), "--read-only".to_owned()],
                env: vec![(
                    "TUULIK_DATA_DIR".to_owned(),
                    config.data_dir.to_string_lossy().into_owned(),
                )],
            };
            tuulik_ai::register_readonly_mcp_server(&mcp);
            mcp
        });
        let assistant_runtime = Arc::new(
            crate::assistant::AssistantRuntime::new(
                service.clone(),
                assistant_bus,
            )
            .with_mcp_server(assistant_mcp),
        );
        raw_dispatcher =
            raw_dispatcher.with_assistant_runtime(assistant_runtime);
        if let Some(executor) = config.sync_executor_override {
            raw_dispatcher = raw_dispatcher.with_sync_executor(executor);
        }
        if let Some(unsub_exec) = config.unsubscribe_executor_override {
            raw_dispatcher =
                raw_dispatcher.with_unsubscribe_executor(unsub_exec);
        }
        if let Some(tester) = config.connection_tester_override {
            raw_dispatcher = raw_dispatcher.with_connection_tester(tester);
        }
        if let Some(oauth_runner) = config.oauth_login_runner_override {
            raw_dispatcher =
                raw_dispatcher.with_oauth_login_runner(oauth_runner);
        }
        let dispatcher = Arc::new(raw_dispatcher);

        let max_connections = config.max_connections.max(1);
        let active_connections = Arc::new(AtomicUsize::new(0));
        let accept_shutdown = shutdown_signal.clone();
        let accept_dispatcher = dispatcher.clone();
        let accept_active = active_connections.clone();
        let accept_thread = thread::Builder::new()
            .name("tuulik-ipc-accept".to_owned())
            .spawn(move || {
                run_accept_loop(
                    &listener,
                    &accept_dispatcher,
                    &accept_shutdown,
                    &accept_active,
                    max_connections,
                );
            })?;

        tracing::info!(
            endpoint = ?endpoint,
            data_dir = %config.data_dir.display(),
            "tuulik-daemon local IPC server listening"
        );

        Ok(DaemonServerHandle {
            data_dir: config.data_dir,
            endpoint,
            service,
            dispatcher,
            scheduler,
            approval_scheduler,
            supervisor_handle,
            supervisor_thread,
            shared_limiter,
            shutdown_signal,
            active_connections,
            accept_thread: Some(accept_thread),
            _lock: lock,
        })
    }
}

#[cfg_attr(
    not(unix),
    expect(
        clippy::missing_const_for_fn,
        clippy::unnecessary_wraps,
        reason = "unix path prepares filesystem socket and returns I/O errors"
    )
)]
fn prepare_endpoint_for_bind(
    endpoint: &IpcEndpoint,
    data_dir: &Path,
) -> Result<(), IpcError> {
    if let IpcEndpoint::UnixSocket(sock_path) = endpoint {
        #[cfg(unix)]
        {
            use std::os::unix::fs::FileTypeExt;

            let expected_uid = crate::lock::dir_owner_uid(data_dir)?;
            if let Some(parent) = sock_path.parent()
                && !parent.as_os_str().is_empty()
            {
                if parent == Path::new("/tmp") {
                    return Err(IpcError::Protocol(format!(
                        "unix socket must live inside a private 0700 directory, not `/tmp`: {}",
                        sock_path.display()
                    )));
                }
                ensure_private_dir(parent, Some(expected_uid))?;
            }

            // Fail-closed stale socket cleanup: only unlink an actual Unix
            // socket (`FileTypeExt::is_socket()`). Never follow or remove
            // symlinks (including dangling ones), regular files, or dirs.
            match fs::symlink_metadata(sock_path) {
                Ok(meta) => {
                    if meta.file_type().is_socket() {
                        tracing::warn!(
                            socket_path = %sock_path.display(),
                            "removing stale daemon IPC unix socket after acquiring instance lock"
                        );
                        fs::remove_file(sock_path)?;
                    } else {
                        return Err(IpcError::Protocol(format!(
                            "refusing to remove non-socket path `{}`",
                            sock_path.display()
                        )));
                    }
                }
                Err(err) if err.kind() == ErrorKind::NotFound => {}
                Err(err) => return Err(IpcError::Io(err)),
            }
        }
        #[cfg(not(unix))]
        {
            let _ = (sock_path, data_dir);
        }
    }
    Ok(())
}

fn bind_listener(endpoint: &IpcEndpoint) -> Result<Listener, IpcError> {
    let mut attempts = 0_u8;
    let listener = loop {
        let name = endpoint.to_socket_name()?;
        match ListenerOptions::new().name(name).create_sync() {
            Ok(listener) => break listener,
            Err(err)
                if cfg!(windows)
                    && err.kind() == ErrorKind::PermissionDenied
                    && attempts < 10 =>
            {
                attempts += 1;
                thread::sleep(Duration::from_millis(25));
            }
            Err(err) => return Err(IpcError::Io(err)),
        }
    };

    #[cfg(unix)]
    if let IpcEndpoint::UnixSocket(sock_path) = endpoint {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(sock_path, fs::Permissions::from_mode(0o600))?;
    }

    Ok(listener)
}

#[cfg_attr(
    not(unix),
    expect(
        clippy::missing_const_for_fn,
        reason = "unix path unlinks socket file on disk"
    )
)]
fn cleanup_unix_socket(endpoint: &IpcEndpoint) {
    #[cfg(unix)]
    if let IpcEndpoint::UnixSocket(sock_path) = endpoint {
        use std::os::unix::fs::FileTypeExt;
        if let Ok(meta) = fs::symlink_metadata(sock_path)
            && meta.file_type().is_socket()
        {
            let _ = fs::remove_file(sock_path);
        }
    }
    #[cfg(not(unix))]
    {
        let _ = endpoint;
    }
}

fn run_accept_loop(
    listener: &Listener,
    dispatcher: &Arc<IpcDispatcher>,
    shutdown_signal: &Arc<ShutdownSignal>,
    active_connections: &Arc<AtomicUsize>,
    max_connections: usize,
) {
    while !shutdown_signal.is_requested() {
        match listener.accept() {
            Ok(stream) => {
                if shutdown_signal.is_requested() {
                    // Self-connect wake stream during shutdown; drop cleanly.
                    drop(stream);
                    break;
                }

                let Some(conn_guard) = try_acquire_connection_slot(
                    active_connections,
                    max_connections,
                ) else {
                    tracing::warn!(
                        max_connections,
                        "rejected IPC connection: max active connections reached"
                    );
                    drop(stream);
                    continue;
                };

                let conn_dispatcher = dispatcher.clone();
                let conn_shutdown = shutdown_signal.clone();
                let spawn_res = thread::Builder::new()
                    .name("tuulik-ipc-conn".to_owned())
                    .spawn(move || {
                        let _guard = conn_guard;
                        handle_connection(
                            stream,
                            &conn_dispatcher,
                            &conn_shutdown,
                        );
                    });
                if let Err(err) = spawn_res {
                    tracing::warn!(
                        error = %err,
                        "failed to spawn IPC connection handler thread"
                    );
                }
            }
            Err(err) => {
                if shutdown_signal.is_requested() {
                    break;
                }
                tracing::warn!(error = %err, "IPC accept error");
                thread::sleep(Duration::from_millis(25));
            }
        }
    }
}

fn handle_connection(
    stream: LocalSocketStream,
    dispatcher: &IpcDispatcher,
    shutdown_signal: &ShutdownSignal,
) {
    if let Err(err) = stream.set_nonblocking(false) {
        tracing::warn!(error = %err, "failed to switch IPC stream to blocking");
        return;
    }
    if let Err(err) = apply_stream_timeouts(&stream, Some(HANDSHAKE_IO_TIMEOUT))
    {
        tracing::warn!(
            error = %err,
            "failed to apply IPC handshake timeouts"
        );
        return;
    }

    let mut reader = BufReader::new(stream);

    // First frame MUST be a bounded `IpcAuthHello`.
    let app_version = env!("CARGO_PKG_VERSION").to_owned();
    let hello_line = match read_bounded_line(&mut reader, MAX_IPC_FRAME_BYTES) {
        Ok(Some(line)) => line,
        Err(IpcError::FrameTooLarge) => {
            let _ = write_bounded_line(
                reader.get_mut(),
                &IpcAuthAck {
                    ok: false,
                    protocol_version: IPC_PROTOCOL_VERSION,
                    app_version,
                    error: Some(IpcError::FrameTooLarge.to_string()),
                },
            );
            return;
        }
        Ok(None) | Err(_) => return,
    };

    let Ok(hello) = serde_json::from_str::<IpcAuthHello>(&hello_line) else {
        let _ = write_bounded_line(
            reader.get_mut(),
            &IpcAuthAck {
                ok: false,
                protocol_version: IPC_PROTOCOL_VERSION,
                app_version,
                error: Some("authentication handshake required".to_owned()),
            },
        );
        return;
    };

    match dispatcher.authenticate(&hello) {
        Ok(()) => {}
        Err(
            err @ IpcError::ProtocolVersionMismatch {
                client_version,
                server_version,
                ..
            },
        ) => {
            tracing::warn!(
                client_kind = %hello.client_kind,
                client_version,
                client_app_version = ?hello.app_version,
                server_version,
                "rejected IPC client due to protocol version mismatch"
            );
            let _ = write_bounded_line(
                reader.get_mut(),
                &IpcAuthAck {
                    ok: false,
                    protocol_version: server_version,
                    app_version,
                    error: Some(err.to_string()),
                },
            );
            return;
        }
        Err(_) => {
            tracing::warn!(
                client_kind = %hello.client_kind,
                protocol_version = hello.protocol_version,
                "rejected unauthorized IPC client"
            );
            let _ = write_bounded_line(
                reader.get_mut(),
                &IpcAuthAck {
                    ok: false,
                    protocol_version: IPC_PROTOCOL_VERSION,
                    app_version,
                    error: Some("unauthorized".to_owned()),
                },
            );
            return;
        }
    }

    if write_bounded_line(
        reader.get_mut(),
        &IpcAuthAck {
            ok: true,
            protocol_version: IPC_PROTOCOL_VERSION,
            app_version,
            error: None,
        },
    )
    .is_err()
    {
        return;
    }

    if let Err(err) =
        apply_stream_timeouts(reader.get_ref(), Some(CONNECTION_IO_TIMEOUT))
    {
        tracing::warn!(
            error = %err,
            "failed to apply authenticated IPC stream timeouts"
        );
        return;
    }

    tracing::debug!(
        client_kind = %hello.client_kind,
        "authenticated IPC client connection"
    );

    // Authenticated request loop.
    while !shutdown_signal.is_requested() {
        let line = match read_bounded_line(&mut reader, MAX_IPC_FRAME_BYTES) {
            Ok(Some(line)) => line,
            Err(IpcError::FrameTooLarge) => {
                tracing::warn!(
                    "rejected oversized IPC request frame (> 1 MiB)"
                );
                let _ = write_bounded_line(
                    reader.get_mut(),
                    &IpcResponse {
                        req_id: 0,
                        ok: false,
                        result: None,
                        error: Some(IpcError::FrameTooLarge.to_string()),
                    },
                );
                break;
            }
            Ok(None) | Err(_) => break,
        };

        let req: IpcRequest = match serde_json::from_str(&line) {
            Ok(req) => req,
            Err(err) => {
                let _ = write_bounded_line(
                    reader.get_mut(),
                    &IpcResponse {
                        req_id: 0,
                        ok: false,
                        result: None,
                        error: Some(format!("malformed request: {err}")),
                    },
                );
                break;
            }
        };

        let req_id = req.req_id;
        tracing::debug!(
            req_id,
            method = %req.method,
            "dispatching authenticated IPC request"
        );

        let response = match dispatcher.dispatch(req) {
            Ok(resp) => resp,
            Err(err) => IpcResponse {
                req_id,
                ok: false,
                result: None,
                error: Some(err.to_string()),
            },
        };

        if write_bounded_line(reader.get_mut(), &response).is_err() {
            break;
        }
    }
}
