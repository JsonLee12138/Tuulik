use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;
use tempfile::TempDir;
use tuulik_core::{
    AccountSummaryDto, AiEngineConfigDto, AiRoutingStatusDto,
    ApprovalProposalSummaryDto, AuthMode, AutostartStatusDto,
    CategorySummaryDto, CreateAccountRequest, CredentialKind,
    CredentialSummaryDto, DaemonStatusDto, DeleteCredentialResponse,
    DeleteRuleResponseDto, ListMessagesRequest, MarkMessageReadResponseDto,
    MarkMessageTriageRequest, MarkMessageTriageResponseDto, MessageDetailDto,
    MessageListResponseDto, MessageSearchHitDto, NotificationPolicyDto,
    ProbeAiSlotRequest, ProbeAiSlotResponseDto, ProviderDetectionDto,
    RenderedMessageHtmlDto, RulesListResponseDto, SaveCredentialRequest,
    SearchMessagesRequest, TraySyncSummaryDto, TriggerSyncResponseDto,
};
use tuulik_daemon::platform::{
    AppChannel, DesktopEnv, DesktopOs, WINDOWS_CREATE_NO_WINDOW,
};
use tuulik_daemon::{
    AccountSyncExecutor, DaemonConfig, DaemonServer, DaemonServerHandle,
    IpcEndpoint,
};

use crate::commands::AppState;
use crate::daemon_launcher::{
    DaemonLaunchConfig, DaemonLaunchPlan, DaemonLauncher, DaemonSpawner,
    daemon_binary_name,
};
use crate::ipc_client::{DaemonBridge, LiveDaemonBridge, is_reconnectable};
use crate::lifecycle::{
    CloseDecision, ExitDecision, MAIN_WINDOW_LABEL, OpenWindowAction,
    WindowLifecycleController,
};
use crate::{shutdown_daemon_with_bound, tauri_context};

type SpawnCallback =
    Box<dyn Fn(&DaemonLaunchPlan) -> Result<(), String> + Send + Sync>;

struct CallbackSpawner {
    calls: AtomicUsize,
    last_plan: Mutex<Option<DaemonLaunchPlan>>,
    on_spawn: SpawnCallback,
}

impl std::fmt::Debug for CallbackSpawner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallbackSpawner")
            .field("calls", &self.calls.load(Ordering::SeqCst))
            .finish_non_exhaustive()
    }
}

impl CallbackSpawner {
    fn new(
        on_spawn: impl Fn(&DaemonLaunchPlan) -> Result<(), String>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            last_plan: Mutex::new(None),
            on_spawn: Box::new(on_spawn),
        }
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl DaemonSpawner for CallbackSpawner {
    fn spawn_detached(&self, plan: &DaemonLaunchPlan) -> Result<(), String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        *self.last_plan.lock().expect("lock plan") = Some(plan.clone());
        (self.on_spawn)(plan)
    }
}

#[test]
fn tauri_conf_preserves_day1_dev_url_frontend_dist_and_strict_csp() {
    let raw = include_str!("../tauri.conf.json");
    let parsed: Value = serde_json::from_str(raw).expect("valid json");
    assert_eq!(parsed["build"]["devUrl"], "http://localhost:1420");
    assert_eq!(parsed["build"]["frontendDist"], "../../apps/web/dist");
    assert_eq!(parsed["app"]["windows"][0]["create"], Value::Bool(false));

    let csp = parsed["app"]["security"]["csp"]
        .as_str()
        .expect("csp configured");
    assert!(csp.contains("script-src 'self'"));
    assert!(
        !csp.contains("script-src 'self' 'unsafe-inline'"),
        "script-src must not allow unsafe-inline: {csp}"
    );
    assert!(
        csp.contains("frame-src 'self' tuulik-mail: http://tuulik-mail.localhost https://tuulik-mail.localhost"),
        "outer shell CSP must allow tuulik-mail iframe origins across platforms: {csp}"
    );

    // Verify `tauri::generate_context!()` succeeds without `apps/web/dist`.
    let ctx = tauri_context();
    assert_eq!(ctx.config().identifier, "io.github.jsonlee12138.tuulik");
    assert_eq!(
        crate::notifications::TUULIK_APP_ID,
        AppChannel::compiled().bundle_id()
    );
    assert_eq!(
        crate::notifications::TUULIK_APP_ID,
        "io.github.jsonlee12138.tuulik.dev"
    );
    assert_eq!(
        DesktopEnv::current()
            .app_data_dir()
            .and_then(|p| p.file_name().map(std::ffi::OsStr::to_os_string)),
        Some(OsString::from("tuulik-dev"))
    );
}

#[test]
fn launch_plan_sets_windows_create_no_window_and_binary_names() {
    let win_cfg = DaemonLaunchConfig {
        os: DesktopOs::Windows,
        data_dir: PathBuf::from(r"C:\Users\alex\AppData\Roaming\tuulik"),
        endpoint: IpcEndpoint::WindowsNamedPipe(
            r"\\.\pipe\tuulik-daemon-alex".to_owned(),
        ),
        daemon_bin: PathBuf::from(daemon_binary_name(DesktopOs::Windows)),
        connect_timeout: Duration::from_secs(5),
        initial_backoff: Duration::from_millis(25),
        max_backoff: Duration::from_millis(400),
    };
    let win_plan = win_cfg.build_launch_plan();
    assert_eq!(win_plan.creation_flags, Some(WINDOWS_CREATE_NO_WINDOW));
    assert_eq!(win_plan.program, PathBuf::from("tuulik-daemon.exe"));
    assert_eq!(win_plan.args[0], OsString::from("--data-dir"));

    let mac_cfg = DaemonLaunchConfig {
        os: DesktopOs::MacOs,
        data_dir: PathBuf::from("/tmp/tuulik-mac"),
        endpoint: IpcEndpoint::UnixSocket(PathBuf::from(
            "/tmp/tuulik-mac/daemon.sock",
        )),
        daemon_bin: PathBuf::from(daemon_binary_name(DesktopOs::MacOs)),
        connect_timeout: Duration::from_secs(5),
        initial_backoff: Duration::from_millis(25),
        max_backoff: Duration::from_millis(400),
    };
    let mac_plan = mac_cfg.build_launch_plan();
    assert_eq!(mac_plan.creation_flags, None);
    assert_eq!(mac_plan.program, PathBuf::from("tuulik-daemon"));
}

#[test]
fn daemon_launcher_connects_cold_started_daemon_and_times_out_structured() {
    // 1. Timeout when spawned daemon never comes online returns structured error.
    let missing_dir = TempDir::new().expect("tempdir");
    let missing_endpoint = IpcEndpoint::resolve_for_data_dir(
        DesktopOs::current(),
        missing_dir.path(),
        Some("tester"),
    );
    let noop_spawner = Arc::new(CallbackSpawner::new(|_| Ok(())));
    let timeout_launcher = DaemonLauncher::with_spawner(
        DaemonLaunchConfig {
            os: DesktopOs::current(),
            data_dir: missing_dir.path().to_path_buf(),
            endpoint: missing_endpoint,
            daemon_bin: PathBuf::from("tuulik-daemon"),
            connect_timeout: Duration::from_millis(120),
            initial_backoff: Duration::from_millis(20),
            max_backoff: Duration::from_millis(40),
        },
        noop_spawner.clone(),
    );

    let err = timeout_launcher
        .connect_or_launch()
        .expect_err("must time out");
    assert_eq!(noop_spawner.call_count(), 1);
    assert_eq!(err.code, "DAEMON_CONNECT_TIMEOUT");
    assert!(err.retryable);
    assert!(err.attempts >= 2);
    assert!(err.to_string().contains("DAEMON_CONNECT_TIMEOUT"));

    // 2. Spawn failure returns structured DAEMON_SPAWN_FAILED error.
    let failing_spawner = Arc::new(CallbackSpawner::new(|_| {
        Err("binary not found on disk".to_owned())
    }));
    let fail_launcher = DaemonLauncher::with_spawner(
        DaemonLaunchConfig {
            os: DesktopOs::current(),
            data_dir: missing_dir.path().to_path_buf(),
            endpoint: IpcEndpoint::resolve_for_data_dir(
                DesktopOs::current(),
                missing_dir.path(),
                Some("tester"),
            ),
            daemon_bin: PathBuf::from("/nonexistent/tuulik-daemon"),
            connect_timeout: Duration::from_millis(120),
            initial_backoff: Duration::from_millis(20),
            max_backoff: Duration::from_millis(40),
        },
        failing_spawner,
    );
    let spawn_err = fail_launcher
        .connect_or_launch()
        .expect_err("must fail spawn");
    assert_eq!(spawn_err.code, "DAEMON_SPAWN_FAILED");
    assert!(spawn_err.retryable);
    assert!(spawn_err.last_error.contains("binary not found"));

    // 3. Cold-start spawn starts a real in-process DaemonServer asynchronously
    //    and succeeds within the backoff retry loop.
    let live_dir = TempDir::new().expect("tempdir");
    let data_dir = live_dir.path().to_path_buf();
    let endpoint =
        DaemonConfig::for_data_dir(data_dir.clone()).resolved_endpoint();
    let server_slot: Arc<Mutex<Option<DaemonServerHandle>>> =
        Arc::new(Mutex::new(None));
    let slot_for_spawn = server_slot.clone();
    let dir_for_spawn = data_dir.clone();

    let cold_spawner = Arc::new(CallbackSpawner::new(move |_plan| {
        let slot = slot_for_spawn.clone();
        let dir = dir_for_spawn.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            let handle = DaemonServer::start(DaemonConfig::for_data_dir(dir))
                .expect("start delayed daemon");
            *slot.lock().expect("lock slot") = Some(handle);
        });
        Ok(())
    }));

    let cold_launcher = DaemonLauncher::with_spawner(
        DaemonLaunchConfig {
            os: DesktopOs::current(),
            data_dir,
            endpoint,
            daemon_bin: PathBuf::from("tuulik-daemon"),
            connect_timeout: Duration::from_secs(3),
            initial_backoff: Duration::from_millis(20),
            max_backoff: Duration::from_millis(100),
        },
        cold_spawner.clone(),
    );

    let mut client = cold_launcher
        .connect_or_launch()
        .expect("cold-start handshake succeeds");
    assert_eq!(cold_spawner.call_count(), 1);
    client.ping().expect("ping after cold launch");

    // Connecting again while already running must NOT spawn a second time.
    let mut second_client = cold_launcher
        .connect_or_launch()
        .expect("fast-path connect");
    assert_eq!(cold_spawner.call_count(), 1);
    second_client.ping().expect("ping fast-path");

    drop(client);
    drop(second_client);
    let handle = server_slot.lock().expect("lock slot").take();
    if let Some(srv) = handle {
        srv.shutdown();
    }
}

struct TestDaemonHarness {
    _dir: TempDir,
    server: Option<DaemonServerHandle>,
    spawner: Arc<CallbackSpawner>,
    bridge: Arc<LiveDaemonBridge>,
    state: AppState,
}

impl TestDaemonHarness {
    fn start(configure: impl FnOnce(DaemonConfig) -> DaemonConfig) -> Self {
        let dir = TempDir::new().expect("tempdir");
        let cfg = configure(
            DaemonConfig::for_data_dir(dir.path().to_path_buf())
                .with_file_root_key(),
        );
        let server = DaemonServer::start(cfg).expect("start daemon server");
        let spawner = Arc::new(CallbackSpawner::new(|_| {
            Err("should not spawn when daemon is already running".to_owned())
        }));
        let launcher = DaemonLauncher::with_spawner(
            DaemonLaunchConfig {
                os: DesktopOs::current(),
                data_dir: server.data_dir().to_path_buf(),
                endpoint: server.endpoint().clone(),
                daemon_bin: PathBuf::from("tuulik-daemon"),
                connect_timeout: Duration::from_secs(2),
                initial_backoff: Duration::from_millis(20),
                max_backoff: Duration::from_millis(100),
            },
            spawner.clone(),
        );
        let bridge = Arc::new(LiveDaemonBridge::new(launcher));
        let state = AppState::new(bridge.clone());
        Self {
            _dir: dir,
            server: Some(server),
            spawner,
            bridge,
            state,
        }
    }
}

impl Drop for TestDaemonHarness {
    fn drop(&mut self) {
        if let Some(server) = self.server.take() {
            server.shutdown();
        }
    }
}

#[test]
fn app_state_forwards_all_day1_and_day2_commands_over_real_daemon_ipc() {
    let harness = TestDaemonHarness::start(|cfg| cfg);
    let state = &harness.state;

    // Day-1 5 commands forwarded over Local IPC.
    let status = state.daemon_status().expect("get_daemon_status");
    assert!(status.connected);
    assert_eq!(status.active_accounts, 0);
    assert_eq!(status.pending_approval_count, 0);

    let accounts = state.accounts().expect("list_accounts");
    assert!(accounts.is_empty());

    let categories = state.categories().expect("list_categories");
    assert!(!categories.is_empty());
    assert!(categories.iter().any(|c| c.id == "verification"));

    let approvals = state.pending_approvals().expect("list_pending_approvals");
    assert!(approvals.is_empty());

    let routing = state.ai_routing_status().expect("get_ai_routing_status");
    assert_eq!(routing.decision_provider, "laya-sidecar");
    assert_eq!(routing.generative_provider, "direct-api");

    // Day-2 3 credential commands forwarded over Local IPC.
    assert!(state.credentials().expect("initial credentials").is_empty());

    let saved = state
        .save_credential(&SaveCredentialRequest {
            id: "claude-key".to_owned(),
            label: "Anthropic Primary".to_owned(),
            kind: CredentialKind::AiApiKey,
            account_or_provider: "anthropic".to_owned(),
            secret: "sk-ant-ipc-forward-test-secret".to_owned(),
        })
        .expect("save_credential");
    assert_eq!(saved.id, "claude-key");
    assert_eq!(saved.kind, CredentialKind::AiApiKey);
    assert!(saved.configured);

    let listed = state.credentials().expect("list_credentials");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, "claude-key");

    let deleted = state
        .delete_credential("claude-key")
        .expect("delete_credential");
    assert!(deleted.deleted);
    assert!(state.credentials().expect("empty after delete").is_empty());

    assert_eq!(harness.spawner.call_count(), 0);
}

#[test]
fn window_lifecycle_destroys_webview_on_close_recreates_from_tray_and_exits_on_quit()
 {
    let controller = WindowLifecycleController::default();

    // Closing the main window destroys the WebView and stays in tray.
    assert_eq!(
        controller.on_close_requested(MAIN_WINDOW_LABEL),
        CloseDecision::DestroyWebViewAndStayResident
    );
    assert!(!controller.snapshot().main_window_open);

    // Tauri's automatic ExitRequested (code = None) after last window closes
    // is intercepted to keep the tray resident with zero WebView footprint.
    assert_eq!(
        controller.on_exit_requested(None),
        ExitDecision::PreventExitStayInTray
    );

    // Clicking tray / "打开主窗口" when window does not exist requests
    // recreation without prematurely marking `main_window_open = true`.
    assert_eq!(
        controller.on_open_main_window(false),
        OpenWindowAction::RecreateWebView
    );
    assert!(!controller.snapshot().main_window_open);

    // Only once `WebviewWindowBuilder::build()` succeeds does state flip true.
    controller.mark_main_window_opened();
    assert!(controller.snapshot().main_window_open);

    // Clicking tray again while window exists focuses the existing window.
    assert_eq!(
        controller.on_open_main_window(true),
        OpenWindowAction::FocusExisting
    );

    // Explicit tray "退出" allows ExitRequested and requests daemon shutdown.
    let quit = controller.on_tray_quit();
    assert!(quit.shutdown_daemon);
    assert_eq!(quit.exit_code, 0);
    assert_eq!(
        controller.on_close_requested(MAIN_WINDOW_LABEL),
        CloseDecision::AllowClose
    );
    assert_eq!(controller.on_exit_requested(None), ExitDecision::AllowExit);
}

#[test]
fn live_daemon_bridge_reconnects_after_daemon_restart_and_recovers_stale_shutdown()
 {
    let dir = TempDir::new().expect("tempdir");
    let data_dir = dir.path().to_path_buf();

    // 1. Start daemon #1 and warm up a cached IPC connection inside bridge.
    let server1 = DaemonServer::start(
        DaemonConfig::for_data_dir(data_dir.clone()).with_file_root_key(),
    )
    .expect("start daemon #1");

    let spawner = Arc::new(CallbackSpawner::new(|_| {
        Err("should not spawn while daemon is restarted externally".to_owned())
    }));
    let launcher = DaemonLauncher::with_spawner(
        DaemonLaunchConfig {
            os: DesktopOs::current(),
            data_dir: data_dir.clone(),
            endpoint: server1.endpoint().clone(),
            daemon_bin: PathBuf::from("tuulik-daemon"),
            connect_timeout: Duration::from_secs(2),
            initial_backoff: Duration::from_millis(20),
            max_backoff: Duration::from_millis(100),
        },
        spawner.clone(),
    );
    let bridge = LiveDaemonBridge::new(launcher);

    let status1 = bridge.get_daemon_status().expect("status from daemon #1");
    assert!(status1.connected);

    // 2. Restart daemon (#1 stopped -> #2 started on same data_dir with fresh
    //    `ipc.token`) while `bridge` still holds the stale cached connection.
    server1.shutdown();
    let server2 = DaemonServer::start(
        DaemonConfig::for_data_dir(data_dir.clone()).with_file_root_key(),
    )
    .expect("start daemon #2");

    // Next command transparently reconnects with daemon #2's new token.
    let status2 = bridge
        .get_daemon_status()
        .expect("transparent reconnect to daemon #2");
    assert!(status2.connected);
    assert_eq!(spawner.call_count(), 0);

    // 3. Restart again (#2 stopped -> #3 started) so `bridge`'s cached client
    //    is stale again, then call `shutdown_daemon()` and verify it falls back
    //    to a one-shot fresh connection and cleanly shuts down daemon #3.
    server2.shutdown();
    let server3 = DaemonServer::start(
        DaemonConfig::for_data_dir(data_dir).with_file_root_key(),
    )
    .expect("start daemon #3");

    bridge
        .shutdown_daemon()
        .expect("stale shutdown falls back to fresh short-timeout connect");
    assert!(
        server3.is_shutdown_requested(),
        "daemon #3 must receive graceful shutdown signal"
    );
    assert_eq!(spawner.call_count(), 0);
    server3.shutdown();
}

#[derive(Debug)]
struct HangingShutdownBridge;

impl DaemonBridge for HangingShutdownBridge {
    fn get_daemon_status(&self) -> Result<DaemonStatusDto, String> {
        Err("unused".to_owned())
    }
    fn list_accounts(&self) -> Result<Vec<AccountSummaryDto>, String> {
        Err("unused".to_owned())
    }
    fn list_categories(&self) -> Result<Vec<CategorySummaryDto>, String> {
        Err("unused".to_owned())
    }
    fn list_pending_approvals(
        &self,
    ) -> Result<Vec<ApprovalProposalSummaryDto>, String> {
        Err("unused".to_owned())
    }
    fn get_ai_routing_status(&self) -> Result<AiRoutingStatusDto, String> {
        Err("unused".to_owned())
    }
    fn list_credentials(&self) -> Result<Vec<CredentialSummaryDto>, String> {
        Err("unused".to_owned())
    }
    fn save_credential(
        &self,
        _req: &SaveCredentialRequest,
    ) -> Result<CredentialSummaryDto, String> {
        Err("unused".to_owned())
    }
    fn delete_credential(
        &self,
        _id: &str,
    ) -> Result<DeleteCredentialResponse, String> {
        Err("unused".to_owned())
    }
    fn detect_mail_provider(
        &self,
        _email: &str,
        _provider_id: Option<&str>,
    ) -> Result<ProviderDetectionDto, String> {
        Err("unused".to_owned())
    }
    fn create_account(
        &self,
        _req: &CreateAccountRequest,
    ) -> Result<AccountSummaryDto, String> {
        Err("unused".to_owned())
    }
    fn trigger_account_sync(
        &self,
        _account_id: Option<&str>,
    ) -> Result<TriggerSyncResponseDto, String> {
        Err("unused".to_owned())
    }
    fn list_messages(
        &self,
        _req: &ListMessagesRequest,
    ) -> Result<MessageListResponseDto, String> {
        Err("unused".to_owned())
    }
    fn search_messages(
        &self,
        _req: &SearchMessagesRequest,
    ) -> Result<Vec<MessageSearchHitDto>, String> {
        Err("unused".to_owned())
    }
    fn get_message_detail(
        &self,
        _message_id: &str,
    ) -> Result<MessageDetailDto, String> {
        Err("unused".to_owned())
    }
    fn mark_message_read(
        &self,
        _message_id: &str,
        _is_read: bool,
    ) -> Result<MarkMessageReadResponseDto, String> {
        Err("unused".to_owned())
    }
    fn render_message_html(
        &self,
        _message_id: &str,
        _allow_remote_images: bool,
    ) -> Result<RenderedMessageHtmlDto, String> {
        Err("unused".to_owned())
    }
    fn get_autostart_status(&self) -> Result<AutostartStatusDto, String> {
        Err("unused".to_owned())
    }
    fn set_autostart_enabled(
        &self,
        _enabled: bool,
    ) -> Result<AutostartStatusDto, String> {
        Err("unused".to_owned())
    }
    fn get_tray_summary(&self) -> Result<TraySyncSummaryDto, String> {
        Err("unused".to_owned())
    }
    fn get_ai_config(&self) -> Result<AiEngineConfigDto, String> {
        Err("unused".to_owned())
    }
    fn save_ai_config(
        &self,
        _config: &AiEngineConfigDto,
    ) -> Result<AiEngineConfigDto, String> {
        Err("unused".to_owned())
    }
    fn probe_ai_slot(
        &self,
        _req: &ProbeAiSlotRequest,
    ) -> Result<ProbeAiSlotResponseDto, String> {
        Err("unused".to_owned())
    }
    fn list_rules(&self) -> Result<RulesListResponseDto, String> {
        Err("unused".to_owned())
    }
    fn mark_message_triage(
        &self,
        _req: &MarkMessageTriageRequest,
    ) -> Result<MarkMessageTriageResponseDto, String> {
        Err("unused".to_owned())
    }
    fn delete_rule(
        &self,
        _rule_id: &str,
    ) -> Result<DeleteRuleResponseDto, String> {
        Err("unused".to_owned())
    }
    fn get_notification_policy(&self) -> Result<NotificationPolicyDto, String> {
        Err("unused".to_owned())
    }
    fn save_notification_policy(
        &self,
        _policy: &NotificationPolicyDto,
    ) -> Result<NotificationPolicyDto, String> {
        Err("unused".to_owned())
    }
    fn record_message_behavior(
        &self,
        _req: &tuulik_core::RecordMessageBehaviorRequest,
    ) -> Result<tuulik_core::RecordMessageBehaviorResponseDto, String> {
        Err("unused".to_owned())
    }
    fn get_analysis_stats(
        &self,
        _window_days: Option<u32>,
    ) -> Result<tuulik_core::AnalysisStatsDto, String> {
        Err("unused".to_owned())
    }
    fn list_distillation_runs(
        &self,
        _limit: Option<u32>,
    ) -> Result<tuulik_core::ListDistillationRunsResponseDto, String> {
        Err("unused".to_owned())
    }
    fn run_distillation(
        &self,
        _req: &tuulik_core::RunDistillationRequest,
    ) -> Result<tuulik_core::DistillationRunSummaryDto, String> {
        Err("unused".to_owned())
    }
    fn rollback_distillation_run(
        &self,
        _run_id: &str,
    ) -> Result<tuulik_core::RollbackDistillationRunResponseDto, String> {
        Err("unused".to_owned())
    }
    fn update_user_profile_prompt(
        &self,
        _req: &tuulik_core::UpdateUserProfilePromptRequest,
    ) -> Result<tuulik_core::UpdateUserProfilePromptResponseDto, String> {
        Err("unused".to_owned())
    }
    fn plan_cleanup(
        &self,
        _req: &tuulik_core::PlanCleanupRequest,
    ) -> Result<tuulik_core::CleanupPlanDto, String> {
        Err("unused".to_owned())
    }
    fn execute_cleanup(
        &self,
        _req: &tuulik_core::ExecuteCleanupRequest,
    ) -> Result<tuulik_core::ExecuteCleanupResponseDto, String> {
        Err("unused".to_owned())
    }
    fn resolve_approval_batch(
        &self,
        _req: &tuulik_core::ResolveApprovalBatchRequest,
    ) -> Result<tuulik_core::ResolveApprovalBatchResponseDto, String> {
        Err("unused".to_owned())
    }
    fn unsubscribe_sender(
        &self,
        _message_id: &str,
    ) -> Result<tuulik_core::UnsubscribeSenderResponseDto, String> {
        Err("unused".to_owned())
    }
    fn get_folder_counts(
        &self,
        _account_id: Option<&str>,
    ) -> Result<tuulik_core::FolderCountsDto, String> {
        Err("unused".to_owned())
    }
    fn set_message_starred(
        &self,
        _req: &tuulik_core::SetMessageStarredRequest,
    ) -> Result<tuulik_core::SetMessageStarredResponseDto, String> {
        Err("unused".to_owned())
    }
    fn restore_messages(
        &self,
        _req: &tuulik_core::RestoreMessagesRequest,
    ) -> Result<tuulik_core::MessageFolderActionResponseDto, String> {
        Err("unused".to_owned())
    }
    fn report_spam(
        &self,
        _req: &tuulik_core::ReportSpamRequest,
    ) -> Result<tuulik_core::MessageFolderActionResponseDto, String> {
        Err("unused".to_owned())
    }
    fn mark_not_spam(
        &self,
        _req: &tuulik_core::MarkNotSpamRequest,
    ) -> Result<tuulik_core::MessageFolderActionResponseDto, String> {
        Err("unused".to_owned())
    }
    fn test_account_connection(
        &self,
        _req: &tuulik_core::TestAccountConnectionRequest,
    ) -> Result<tuulik_core::TestAccountConnectionResponseDto, String> {
        Err("unused".to_owned())
    }
    fn start_oauth_login(
        &self,
        _req: &tuulik_core::StartOAuthLoginRequest,
    ) -> Result<tuulik_core::StartOAuthLoginResponseDto, String> {
        Err("unused".to_owned())
    }
    fn delete_account(
        &self,
        _account_id: &str,
    ) -> Result<tuulik_core::DeleteAccountResponseDto, String> {
        Err("unused".to_owned())
    }
    fn send_quick_reply(
        &self,
        _req: &tuulik_core::SendQuickReplyRequest,
    ) -> Result<tuulik_core::SendQuickReplyResponseDto, String> {
        Err("unused".to_owned())
    }
    fn list_digest_batch_messages(
        &self,
        _batch_id: &str,
    ) -> Result<tuulik_core::ListDigestBatchResponseDto, String> {
        Err("unused".to_owned())
    }
    fn get_outbound_reply(
        &self,
        _reply_id: &str,
    ) -> Result<Option<tuulik_core::FailedReplyDraftDto>, String> {
        Err("unused".to_owned())
    }
    fn list_audit_logs(
        &self,
        _req: &tuulik_core::ListAuditLogsRequest,
    ) -> Result<tuulik_core::ListAuditLogsResponseDto, String> {
        Err("unused".to_owned())
    }
    fn undo_audit_action(
        &self,
        _undo_token: &str,
    ) -> Result<tuulik_core::UndoAuditActionResponseDto, String> {
        Err("unused".to_owned())
    }
    fn shutdown_daemon(&self) -> Result<(), String> {
        std::thread::sleep(Duration::from_secs(5));
        Ok(())
    }
}

#[derive(Debug)]
struct StaticSyncExecutor;

impl AccountSyncExecutor for StaticSyncExecutor {
    fn sync_account(
        &self,
        _account: &tuulik_core::AccountSyncRecord,
        _secret: &tuulik_core::SecretString,
        checkpoint: &tuulik_mail::SyncCheckpoint,
    ) -> Result<tuulik_mail::SyncBatch, tuulik_mail::MailError> {
        Ok(tuulik_mail::SyncBatch {
            next_checkpoint: tuulik_mail::SyncCheckpoint {
                folder: checkpoint.folder.clone(),
                uid_validity: Some(500),
                highest_modseq: Some(10),
                last_seen_uid: 1,
                ..tuulik_mail::SyncCheckpoint::default()
            },
            messages: vec![tuulik_mail::FetchedEnvelope {
                remote_uid: 1,
                message_id: Some("<sync-1@tuulik.test>".to_owned()),
                reply_to_email: None,
                in_reply_to: None,
                references_header: None,
                thread_id: Some("thr-sync-1".to_owned()),
                gmail_labels: Vec::new(),
                from_name: Some("Tuulik Bot".to_owned()),
                from_email: "bot@tuulik.test".to_owned(),
                to_emails: vec!["dev@163.com".to_owned()],
                cc_emails: Vec::new(),
                subject: "Phase 2 Sync 验证码测试".to_owned(),
                snippet: "Sync body".to_owned(),
                body_text: "Sync body with 验证码 123456".to_owned(),
                body_html: Some(
                    "<p>Welcome</p><script>alert(1)</script><img src=\"https://cdn.example.com/banner.png\" width=\"300\" height=\"100\">"
                        .to_owned(),
                ),
                attachments: Vec::new(),
                list_id: None,
                list_unsubscribe: None,
                list_unsub_post: None,
                is_read: false,
                is_starred: false,
                received_at: 1_700_000_999,
                ..tuulik_mail::FetchedEnvelope::default()
            }],
            expunged_uids: Vec::new(),
            uid_validity_reset: false,
            is_backfill: false,
        })
    }
}

#[test]
fn app_state_forwards_all_seven_phase2_commands_and_mail_protocol_over_live_ipc()
 {
    let harness = TestDaemonHarness::start(|cfg| {
        cfg.with_sync_executor(Arc::new(StaticSyncExecutor))
    });
    let bridge = &harness.bridge;
    let state = &harness.state;

    // 1. detect_mail_provider
    let detected = state
        .detect_mail_provider("dev@163.com", None)
        .expect("detect_mail_provider");
    assert_eq!(detected.provider_id, "netease_163");
    assert!(detected.requires_rfc2971_id);

    // 2. create_account
    let created = state
        .create_account(&CreateAccountRequest {
            email: "dev@163.com".to_owned(),
            display_name: "Dev 163".to_owned(),
            provider_id: None,
            auth_mode: AuthMode::AppPassword,
            imap_host: None,
            imap_port: None,
            smtp_host: None,
            smtp_port: None,
            secret: "netease-secret-never-leak".to_owned(),
        })
        .expect("create_account");
    assert_eq!(created.email, "dev@163.com");

    // 3. trigger_account_sync
    let sync_res = state
        .trigger_account_sync(Some(&created.id))
        .expect("trigger_account_sync");
    assert_eq!(sync_res.synced_accounts, 1);
    assert_eq!(sync_res.fetched_messages, 1);
    assert!(sync_res.errors.is_empty());

    // 4. list_messages
    let list = state
        .list_messages(&ListMessagesRequest {
            account_id: Some(created.id),
            category_id: None,
            folder_role: None,
            unread_only: Some(true),
            limit: Some(20),
            offset: Some(0),
            cursor: None,
            group_by_thread: None,
        })
        .expect("list_messages");
    assert_eq!(list.total, 1);
    assert_eq!(list.items.len(), 1);
    let msg_id = list.items[0].id.clone();

    // 5. search_messages
    let hits = state
        .search_messages(&SearchMessagesRequest {
            query: "验证码".to_owned(),
            account_id: None,
            category_id: None,
            folder_role: None,
            limit: Some(10),
        })
        .expect("search_messages");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, msg_id);

    // 6. get_message_detail
    let detail = state
        .get_message_detail(&msg_id)
        .expect("get_message_detail");
    assert_eq!(
        detail.sanitized_html_url,
        format!("tuulik-mail://localhost/message/{msg_id}?remoteImages=0")
    );
    assert!(detail.has_remote_images);
    assert_eq!(detail.remote_image_count, 1);

    // Verify tuulik-mail:// protocol renders sanitized HTML via live daemon IPC.
    let proto_resp = crate::mail_protocol::handle_mail_protocol_request(
        &detail.sanitized_html_url,
        bridge.as_ref(),
    );
    assert_eq!(proto_resp.status(), tauri::http::StatusCode::OK);
    let html_body = String::from_utf8(proto_resp.into_body()).expect("utf8");
    assert!(!html_body.contains("<script"));
    assert!(
        html_body
            .contains("data-tuulik-src=\"https://cdn.example.com/banner.png\"")
    );

    // 7. mark_message_read
    let read_res = state
        .mark_message_read(&msg_id, true)
        .expect("mark_message_read");
    assert!(read_res.updated);
    assert!(
        state
            .get_message_detail(&msg_id)
            .expect("detail after read")
            .is_read
    );
}

#[test]
fn tray_quit_shutdown_bound_returns_promptly_when_daemon_hangs() {
    let started = Instant::now();
    let res = shutdown_daemon_with_bound(
        Arc::new(HangingShutdownBridge),
        Duration::from_millis(80),
    );
    assert!(res.is_err());
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "bounded tray quit shutdown must not hang"
    );
}

#[test]
fn ipc_reconnect_excludes_timeouts_and_slow_sync_does_not_block_ui_reads() {
    use std::io::{Error as IoError, ErrorKind};

    use tuulik_daemon::IpcError;

    #[derive(Debug)]
    struct SlowSyncExecutor {
        entered: Arc<std::sync::Barrier>,
        release: Arc<std::sync::Barrier>,
    }

    impl AccountSyncExecutor for SlowSyncExecutor {
        fn sync_account(
            &self,
            _account: &tuulik_core::AccountSyncRecord,
            _secret: &tuulik_core::SecretString,
            checkpoint: &tuulik_mail::SyncCheckpoint,
        ) -> Result<tuulik_mail::SyncBatch, tuulik_mail::MailError> {
            self.entered.wait();
            self.release.wait();
            Ok(tuulik_mail::SyncBatch {
                next_checkpoint: checkpoint.clone(),
                messages: Vec::new(),
                expunged_uids: Vec::new(),
                uid_validity_reset: false,
                is_backfill: false,
            })
        }
    }

    // 1. TimedOut / WouldBlock must never be treated as reconnectable.
    assert!(!is_reconnectable(&IpcError::Io(IoError::new(
        ErrorKind::TimedOut,
        "read timed out",
    ))));
    assert!(!is_reconnectable(&IpcError::Io(IoError::new(
        ErrorKind::WouldBlock,
        "would block",
    ))));
    assert!(is_reconnectable(&IpcError::Io(IoError::new(
        ErrorKind::BrokenPipe,
        "daemon restarted",
    ))));
    assert!(is_reconnectable(&IpcError::Unauthorized));

    // 2. Slow `trigger_account_sync` runs on an isolated connection and must
    //    NOT block concurrent UI reads or `tuulik-mail://` protocol renders.
    let entered = Arc::new(std::sync::Barrier::new(2));
    let release = Arc::new(std::sync::Barrier::new(2));
    let dir = TempDir::new().expect("tempdir");
    let server = DaemonServer::start(
        DaemonConfig::for_data_dir(dir.path().to_path_buf())
            .with_file_root_key()
            .with_sync_executor(Arc::new(SlowSyncExecutor {
                entered: entered.clone(),
                release: release.clone(),
            })),
    )
    .expect("start daemon server");

    let spawner =
        Arc::new(CallbackSpawner::new(|_| Err("should not spawn".to_owned())));
    let launcher = DaemonLauncher::with_spawner(
        DaemonLaunchConfig {
            os: DesktopOs::current(),
            data_dir: server.data_dir().to_path_buf(),
            endpoint: server.endpoint().clone(),
            daemon_bin: PathBuf::from("tuulik-daemon"),
            connect_timeout: Duration::from_secs(2),
            initial_backoff: Duration::from_millis(20),
            max_backoff: Duration::from_millis(100),
        },
        spawner,
    );
    let bridge = Arc::new(LiveDaemonBridge::new(launcher));
    let acc = bridge
        .create_account(&CreateAccountRequest {
            email: "slow@163.com".to_owned(),
            display_name: "Slow Sync".to_owned(),
            provider_id: None,
            auth_mode: AuthMode::AppPassword,
            imap_host: None,
            imap_port: None,
            smtp_host: None,
            smtp_port: None,
            secret: "app-pass".to_owned(),
        })
        .expect("create account");

    let sync_bridge = bridge.clone();
    let acc_id = acc.id;
    let sync_handle = std::thread::spawn(move || {
        sync_bridge.trigger_account_sync(Some(&acc_id))
    });

    // Wait until daemon is actively blocked inside `SlowSyncExecutor`.
    entered.wait();

    // Concurrent UI read on `bridge` must complete immediately without waiting
    // for `trigger_account_sync` to release.
    let started = Instant::now();
    let status = bridge
        .get_daemon_status()
        .expect("UI read succeeds while sync is in flight");
    assert!(status.connected);
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "UI read must not be blocked by in-flight sync"
    );

    release.wait();
    let sync_res = sync_handle
        .join()
        .expect("sync thread")
        .expect("sync succeeds");
    assert_eq!(sync_res.synced_accounts, 1);

    server.shutdown();
}

#[test]
fn app_state_forwards_autostart_and_tray_summary_while_webview_closed() {
    use tuulik_core::{AutostartManager, CoreError};

    #[derive(Debug, Default)]
    struct ToggleAutostart {
        enabled: Mutex<bool>,
    }

    impl AutostartManager for ToggleAutostart {
        fn is_enabled(&self) -> Result<bool, CoreError> {
            Ok(*self.enabled.lock().expect("lock"))
        }

        fn set_enabled(&self, enabled: bool) -> Result<(), CoreError> {
            *self.enabled.lock().expect("lock") = enabled;
            Ok(())
        }

        fn status_detail(&self) -> Result<AutostartStatusDto, CoreError> {
            Ok(AutostartStatusDto {
                enabled: *self.enabled.lock().expect("lock"),
                supported: true,
                platform: "macos".to_owned(),
                method: "launchd".to_owned(),
                target: "~/Library/LaunchAgents/io.github.jsonlee12138.tuulik.daemon.plist"
                    .to_owned(),
                requires_approval: false,
            })
        }
    }

    let harness = TestDaemonHarness::start(|cfg| {
        cfg.with_autostart_manager(Arc::new(ToggleAutostart::default()))
            .with_sync_executor(Arc::new(StaticSyncExecutor))
    });
    let state = &harness.state;

    // 1. Autostart get/set roundtrip through AppState -> LiveDaemonBridge -> IPC.
    let s0 = state.autostart_status().expect("autostart initial");
    assert!(!s0.enabled);
    assert_eq!(s0.method, "launchd");

    let s1 = state.set_autostart_enabled(true).expect("enable autostart");
    assert!(s1.enabled);

    // 2. Closing main window destroys WebView while tray stays resident and
    //    daemon continues serving tray summary + manual sync.
    assert_eq!(
        state.lifecycle.on_close_requested(MAIN_WINDOW_LABEL),
        CloseDecision::DestroyWebViewAndStayResident
    );
    assert_eq!(
        state.lifecycle.on_exit_requested(None),
        ExitDecision::PreventExitStayInTray
    );
    assert!(!state.lifecycle.snapshot().main_window_open);

    let summary = state
        .tray_summary()
        .expect("tray summary while window closed");
    assert_eq!(summary.total_accounts, 0);

    // Reopening from tray recreates a fresh WebView window.
    assert_eq!(
        state.lifecycle.on_open_main_window(false),
        OpenWindowAction::RecreateWebView
    );
    state.lifecycle.mark_main_window_opened();
    assert!(state.lifecycle.snapshot().main_window_open);
}

#[test]
fn app_state_forwards_all_eight_phase3a_commands_over_live_ipc() {
    use tuulik_core::{AiSlotKind, TriageMarkScope, Urgency};

    let harness = TestDaemonHarness::start(|cfg| {
        cfg.with_sync_executor(Arc::new(StaticSyncExecutor))
    });
    let state = &harness.state;

    // 1 & 2. get_ai_config / save_ai_config
    let mut cfg = state.ai_config().expect("get_ai_config");
    cfg.global_preference_prompt = "Keep VIP emails instant".to_owned();
    let saved_cfg = state.save_ai_config(&cfg).expect("save_ai_config");
    assert_eq!(
        saved_cfg.global_preference_prompt,
        "Keep VIP emails instant"
    );

    // 3. probe_ai_slot (decision disabled returns structured ok=false cleanly)
    let probe = state
        .probe_ai_slot(&ProbeAiSlotRequest {
            slot: AiSlotKind::Decision,
            model_override: None,
        })
        .expect("probe_ai_slot");
    assert!(!probe.ok);
    assert_eq!(probe.slot, AiSlotKind::Decision);

    // 7 & 8. get_notification_policy / save_notification_policy
    let mut policy = state
        .notification_policy()
        .expect("get_notification_policy");
    policy.digest_interval_minutes = 15;
    policy.quiet_hours_enabled = true;
    let saved_policy = state
        .save_notification_policy(&policy)
        .expect("save_notification_policy");
    assert_eq!(saved_policy.digest_interval_minutes, 15);
    assert!(saved_policy.quiet_hours_enabled);

    // Seed a synced message so mark_message_triage -> list_rules -> delete_rule run end-to-end.
    let acc = state
        .create_account(&CreateAccountRequest {
            email: "p3@163.com".to_owned(),
            display_name: "P3".to_owned(),
            provider_id: None,
            auth_mode: AuthMode::AppPassword,
            imap_host: None,
            imap_port: None,
            smtp_host: None,
            smtp_port: None,
            secret: "app-password-p3".to_owned(),
        })
        .expect("create_account");
    let _ = state.trigger_account_sync(Some(&acc.id)).expect("sync");
    let msg_id = state
        .list_messages(&ListMessagesRequest::default())
        .expect("list_messages")
        .items[0]
        .id
        .clone();

    // 5. mark_message_triage
    let marked = state
        .mark_message_triage(&MarkMessageTriageRequest {
            message_id: msg_id,
            category_id: "finance".to_owned(),
            urgency: Some(Urgency::Digest),
            scope: TriageMarkScope::DomainRule,
            user_note: None,
        })
        .expect("mark_message_triage");
    assert_eq!(marked.category_id, "finance");
    assert_eq!(marked.urgency, Some(Urgency::Digest));
    assert!(marked.multi_purpose_sender_warning.is_none());
    let rule_id = marked.created_rule_id.expect("rule_id");

    // 4. list_rules
    let rules = state.list_rules().expect("list_rules");
    assert_eq!(rules.hard_rules.len(), 1);
    assert_eq!(rules.hard_rules[0].id, rule_id);

    // 6. delete_rule
    let deleted = state.delete_rule(&rule_id).expect("delete_rule");
    assert!(deleted.deleted);
    assert!(
        state
            .list_rules()
            .expect("after delete")
            .hard_rules
            .is_empty()
    );
}

#[test]
fn app_state_forwards_analytics_distillation_cleanup_commands_over_live_ipc() {
    use tuulik_core::{
        ApprovalDecisionDto, BatchApprovalResultStatus, CleanupAction,
        CleanupExecutionStatus, CleanupScope, CoreError, DistillationTier,
        ExecuteCleanupRequest, MessageBehaviorAction, MessageUnsubscribeInfo,
        OsAuthChallenge, OsAuthVerifier, PlanCleanupRequest,
        RecordMessageBehaviorRequest, UnsubscribeMethod,
        UnsubscribeSenderResponseDto, UnsubscribeStatus, Urgency,
    };
    use tuulik_daemon::ipc::UnsubscribeExecutor;

    #[derive(Debug)]
    struct AllowOsAuth;
    impl OsAuthVerifier for AllowOsAuth {
        fn verify(
            &self,
            _challenge: &OsAuthChallenge,
        ) -> Result<bool, CoreError> {
            Ok(true)
        }
    }

    #[derive(Debug)]
    struct StubUnsubExecutor;
    impl UnsubscribeExecutor for StubUnsubExecutor {
        fn unsubscribe(
            &self,
            _info: &MessageUnsubscribeInfo,
        ) -> UnsubscribeSenderResponseDto {
            UnsubscribeSenderResponseDto {
                status: UnsubscribeStatus::Unsubscribed,
                method: UnsubscribeMethod::Rfc8058OneClick,
                target: Some("https://unsub.public.example/click".to_owned()),
                message: "unsubscribed via stub".to_owned(),
            }
        }
    }

    let harness = TestDaemonHarness::start(|cfg| {
        cfg.with_sync_executor(Arc::new(StaticSyncExecutor))
            .with_os_auth_verifier(Arc::new(AllowOsAuth))
            .with_unsubscribe_executor(Arc::new(StubUnsubExecutor))
    });
    let state = &harness.state;

    let acc = state
        .create_account(&CreateAccountRequest {
            email: "p4a@163.com".to_owned(),
            display_name: "P4A".to_owned(),
            provider_id: None,
            auth_mode: AuthMode::AppPassword,
            imap_host: None,
            imap_port: None,
            smtp_host: None,
            smtp_port: None,
            secret: "app-password-p4a".to_owned(),
        })
        .expect("create account");
    let _ = state.trigger_account_sync(Some(&acc.id)).expect("sync");
    let msgs = state
        .list_messages(&ListMessagesRequest::default())
        .expect("list_messages")
        .items;
    let msg_id = msgs[0].id.clone();

    // Seed one triage mark so `analysis_records` + `list_headers` exist.
    let marked = state
        .mark_message_triage(&MarkMessageTriageRequest {
            message_id: msg_id.clone(),
            category_id: "newsletter".to_owned(),
            urgency: Some(Urgency::Silent),
            scope: tuulik_core::TriageMarkScope::SingleMessage,
            user_note: None,
        })
        .expect("mark");
    assert_eq!(marked.category_id, "newsletter");
    let server = harness.server.as_ref().expect("daemon server");
    server
        .service()
        .set_message_list_headers(
            &msg_id,
            None,
            Some("<https://unsub.public.example/click>"),
            Some("List-Unsubscribe=One-Click"),
        )
        .expect("set list headers");
    server
        .service()
        .set_message_folder_role(&msg_id, "trash")
        .expect("trash role");

    // 1. record_message_behavior
    let beh = state
        .record_message_behavior(&RecordMessageBehaviorRequest {
            message_id: msg_id.clone(),
            action: MessageBehaviorAction::Opened,
        })
        .expect("record_message_behavior");
    assert!(beh.recorded);

    // 2. get_analysis_stats
    let stats = state
        .get_analysis_stats(Some(30))
        .expect("get_analysis_stats");
    assert_eq!(stats.window_days, 30);
    assert!(stats.total_analyzed >= 1);

    // 3. list_distillation_runs & 4. run_distillation & 5. rollback
    assert!(
        state
            .list_distillation_runs(None)
            .expect("list runs initial")
            .runs
            .is_empty()
    );
    let run = state
        .run_distillation(DistillationTier::Daily)
        .expect("run_distillation");
    assert_eq!(run.tier, DistillationTier::Daily);
    let runs = state
        .list_distillation_runs(Some(10))
        .expect("list runs after");
    assert_eq!(runs.runs.len(), 1);
    let rb = state
        .rollback_distillation_run(&run.id)
        .expect("rollback_distillation_run");
    assert!(rb.rolled_back);
    let updated_profile = state
        .update_user_profile_prompt("- 重要账单优先归入财务".to_owned())
        .expect("update_user_profile_prompt");
    assert_eq!(
        updated_profile
            .active_profile
            .as_ref()
            .map(|p| p.prompt_text.as_str()),
        Some("- 重要账单优先归入财务")
    );

    // 6. plan_cleanup
    let plan = state
        .plan_cleanup(&PlanCleanupRequest {
            scope: CleanupScope::Trash,
            account_id: None,
            category_id: None,
            message_ids: None,
            older_than_days: None,
            sender_email: None,
            unread_only: None,
            read_only: None,
            action: CleanupAction::Expunge,
        })
        .expect("plan_cleanup");
    assert_eq!(plan.eligible_count, 1);
    assert!(plan.requires_approval_queue);

    // 7. execute_cleanup (expunge -> queuedForReview)
    let exec = state
        .execute_cleanup(&ExecuteCleanupRequest {
            action: CleanupAction::Expunge,
            message_ids: vec![msg_id.clone()],
            reason: Some("test expunge".to_owned()),
            urgent_interactive: Some(true),
        })
        .expect("execute_cleanup");
    assert_eq!(exec.status, CleanupExecutionStatus::QueuedForReview);
    assert_eq!(exec.affected_count, 0);
    let proposal_id = exec.queued_proposal_id.expect("proposal_id");

    // 9. unsubscribe_sender (while message still exists before expunge)
    let unsub = state
        .unsubscribe_sender(&msg_id)
        .expect("unsubscribe_sender");
    assert_eq!(unsub.status, UnsubscribeStatus::Unsubscribed);

    // 8. resolve_approval_batch
    let resolved = state
        .resolve_approval_batch(vec![ApprovalDecisionDto {
            proposal_id,
            approved: true,
            reviewer_note: Some("approve in app bridge test".to_owned()),
        }])
        .expect("resolve_approval_batch");
    assert_eq!(
        resolved.results[0].status,
        BatchApprovalResultStatus::Executed
    );
    assert!(!resolved.results[0].os_auth_verified);
}

#[test]
fn embedded_daemon_bridge_dispatches_in_process_shares_ipc_v2_and_refuses_lock_conflict()
 {
    use tuulik_core::{
        CleanupAction, ExecuteCleanupRequest, MarkNotSpamRequest, NewMessage,
        OAuthLoginStatus, ReportSpamRequest, RestoreMessagesRequest,
        SetMessageStarredRequest, StartOAuthLoginRequest,
        TestAccountConnectionRequest, TriageSource, Urgency,
    };
    use tuulik_daemon::{
        AccountConnectionTester, BoxConnectionTestFuture, BoxOAuthLoginFuture,
        IPC_PROTOCOL_VERSION, IpcClient, OAuthLoginRunner,
    };

    use crate::embedded_runtime::{EmbeddedDaemonBridge, EmbeddedDaemonError};

    #[derive(Debug)]
    struct EmbeddedMockProbe;
    impl AccountConnectionTester for EmbeddedMockProbe {
        fn test_connection<'a>(
            &'a self,
            _req: &'a TestAccountConnectionRequest,
        ) -> BoxConnectionTestFuture<'a> {
            Box::pin(async {
                tuulik_core::TestAccountConnectionResponseDto {
                    ok: true,
                    imap_latency_ms: Some(4),
                    detected_capabilities: vec![
                        "IMAP4REV1".to_owned(),
                        "CONDSTORE".to_owned(),
                    ],
                    message: "in-process ok".to_owned(),
                }
            })
        }
    }

    #[derive(Debug)]
    struct EmbeddedMockOAuth;
    impl OAuthLoginRunner for EmbeddedMockOAuth {
        fn start_oauth_login<'a>(
            &'a self,
            req: &'a StartOAuthLoginRequest,
        ) -> BoxOAuthLoginFuture<'a> {
            Box::pin(async move {
                if req.client_id_override.is_none() {
                    tuulik_core::StartOAuthLoginResponseDto {
                        status: OAuthLoginStatus::ClientIdRequired,
                        email: None,
                        access_token_expires_at: None,
                        token_payload_json: None,
                        message: "client id needed".to_owned(),
                    }
                } else {
                    tuulik_core::StartOAuthLoginResponseDto {
                        status: OAuthLoginStatus::Authorized,
                        email: Some("embedded@gmail.com".to_owned()),
                        access_token_expires_at: Some(
                            "2030-01-01T00:00:00Z".to_owned(),
                        ),
                        token_payload_json: Some(
                            r#"{"accessToken":"ya29.emb"}"#.to_owned(),
                        ),
                        message: "ok".to_owned(),
                    }
                }
            })
        }
    }

    let dir = TempDir::new().expect("tempdir");

    // 1. Stale Unix socket file (when lock is not held) is recovered cleanly.
    #[cfg(unix)]
    if let IpcEndpoint::UnixSocket(sock) =
        DaemonConfig::for_data_dir(dir.path().to_path_buf()).resolved_endpoint()
    {
        std::fs::create_dir_all(sock.parent().expect("parent")).expect("mkdir");
        let stale_listener =
            std::os::unix::net::UnixListener::bind(&sock).expect("bind stale");
        drop(stale_listener);
        assert!(sock.exists());
    }

    let config = DaemonConfig::for_data_dir(dir.path().to_path_buf())
        .with_file_root_key()
        .with_connection_tester(Arc::new(EmbeddedMockProbe))
        .with_oauth_login_runner(Arc::new(EmbeddedMockOAuth))
        .with_supervisor_enabled(false);
    let bridge =
        Arc::new(EmbeddedDaemonBridge::start(config).expect("boot embedded"));
    let state = AppState::new(bridge.clone());

    // 2. Lock conflict returns diagnostic AlreadyRunning without silently
    //    connecting to the running daemon.
    let duplicate = EmbeddedDaemonBridge::start(
        DaemonConfig::for_data_dir(dir.path().to_path_buf())
            .with_file_root_key(),
    );
    match duplicate {
        Err(EmbeddedDaemonError::AlreadyRunning { holder_pid, .. }) => {
            assert_eq!(holder_pid, Some(std::process::id()));
        }
        other => panic!("expected AlreadyRunning, got {other:?}"),
    }

    // 3. In-process AppState commands dispatch directly on EmbeddedDaemonBridge.
    let detected = state
        .detect_mail_provider("alice@qq.com", None)
        .expect("detect qq");
    assert!(
        detected
            .supported_auth_modes
            .contains(&AuthMode::AppPassword)
    );
    assert!(!detected.oauth_supported);

    let acc = state
        .create_account(&CreateAccountRequest {
            email: "alice@qq.com".to_owned(),
            display_name: "Alice QQ".to_owned(),
            provider_id: Some("qq".to_owned()),
            auth_mode: AuthMode::AppPassword,
            imap_host: None,
            imap_port: None,
            smtp_host: None,
            smtp_port: None,
            secret: "qq-auth-code".to_owned(),
        })
        .expect("create account");

    for (idx, id) in ["e-in", "e-arch", "e-spam", "e-trash"]
        .into_iter()
        .enumerate()
    {
        bridge
            .service()
            .add_message(&NewMessage {
                id: id.to_owned(),
                account_id: acc.id.clone(),
                remote_uid: (idx + 1).cast_signed() as i64,
                thread_id: format!("t-{id}"),
                from_name: None,
                from_email: "sender@example.com".to_owned(),
                from_domain: "example.com".to_owned(),
                subject: format!("Msg {id}"),
                snippet: "hello".to_owned(),
                body_text: "hello".to_owned(),
                category_id: "newsletter".to_owned(),
                urgency: Urgency::Digest,
                triage_source: TriageSource::L0Rule,
                is_read: false,
                is_starred: false,
                received_at: 1_700_000_000 + idx.cast_signed() as i64,
            })
            .expect("add msg");
    }
    state
        .execute_cleanup(&ExecuteCleanupRequest {
            action: CleanupAction::Archive,
            message_ids: vec!["e-arch".to_owned()],
            reason: None,
            urgent_interactive: None,
        })
        .expect("archive");
    state
        .execute_cleanup(&ExecuteCleanupRequest {
            action: CleanupAction::Trash,
            message_ids: vec!["e-trash".to_owned()],
            reason: None,
            urgent_interactive: None,
        })
        .expect("trash");
    state
        .report_spam(&ReportSpamRequest {
            message_ids: vec!["e-spam".to_owned()],
        })
        .expect("spam");
    state
        .set_message_starred(&SetMessageStarredRequest {
            message_ids: vec!["e-in".to_owned()],
            is_starred: true,
        })
        .expect("star");

    let inbox = state
        .list_messages(&ListMessagesRequest {
            account_id: Some(acc.id.clone()),
            category_id: None,
            folder_role: None,
            unread_only: None,
            limit: None,
            offset: None,
            cursor: None,
            group_by_thread: None,
        })
        .expect("default inbox");
    assert_eq!(inbox.total, 1);
    assert_eq!(inbox.items[0].id, "e-in");

    let starred = state
        .list_messages(&ListMessagesRequest {
            account_id: Some(acc.id.clone()),
            category_id: None,
            folder_role: Some("starred".to_owned()),
            unread_only: None,
            limit: None,
            offset: None,
            cursor: None,
            group_by_thread: None,
        })
        .expect("starred");
    assert_eq!(starred.total, 1);

    let counts = state.get_folder_counts(Some(&acc.id)).expect("counts");
    assert_eq!(counts.inbox_total, 1);
    assert_eq!(counts.starred_total, 1);
    assert_eq!(counts.archive_total, 1);
    assert_eq!(counts.spam_total, 1);
    assert_eq!(counts.trash_total, 1);

    let restored = state
        .restore_messages(&RestoreMessagesRequest {
            message_ids: vec!["e-arch".to_owned(), "e-trash".to_owned()],
            target_folder: Some("inbox".to_owned()),
        })
        .expect("restore");
    assert_eq!(restored.affected_count, 2);
    let unspammed = state
        .mark_not_spam(&MarkNotSpamRequest {
            message_ids: vec!["e-spam".to_owned()],
        })
        .expect("mark not spam");
    assert_eq!(unspammed.affected_count, 1);

    let probe = state
        .test_account_connection(&TestAccountConnectionRequest {
            email: "alice@qq.com".to_owned(),
            provider_id: Some("qq".to_owned()),
            auth_mode: AuthMode::AppPassword,
            imap_host: None,
            imap_port: None,
            smtp_host: None,
            smtp_port: None,
            secret: "pw".to_owned(),
        })
        .expect("probe");
    assert!(probe.ok);

    let oauth_req = state
        .start_oauth_login(&StartOAuthLoginRequest {
            provider_id: "gmail".to_owned(),
            account_id: None,
            email_hint: None,
            client_id_override: None,
            client_secret_override: None,
            session_id: None,
            open_browser: None,
        })
        .expect("oauth clientIdRequired");
    assert_eq!(oauth_req.status, OAuthLoginStatus::ClientIdRequired);

    // 4. External Local IPC v2 client shares live state with EmbeddedDaemonBridge.
    let mut ipc_client = IpcClient::connect_from_data_dir(
        bridge.endpoint(),
        bridge.data_dir(),
        "cli-tool",
    )
    .expect("external IPC client connects");
    let ping = ipc_client
        .call_raw("system.ping", Value::Null)
        .expect("ping")
        .result
        .expect("ping value");
    assert_eq!(ping["protocolVersion"], IPC_PROTOCOL_VERSION);
    assert_eq!(ping["appVersion"], env!("CARGO_PKG_VERSION"));
    let ipc_counts = ipc_client
        .get_folder_counts(Some(&acc.id))
        .expect("shared counts via IPC");
    assert_eq!(ipc_counts.inbox_total, 4);

    // 5. delete_account cascades through AppState + IPC.
    let deleted = state.delete_account(&acc.id).expect("delete");
    assert!(deleted.deleted);
    assert!(ipc_client.list_accounts().expect("list").is_empty());

    drop(ipc_client);

    // 6. Idempotent graceful shutdown cleans socket & releases daemon.lock.
    bridge.shutdown_daemon().expect("first shutdown");
    bridge
        .shutdown_daemon()
        .expect("second shutdown is idempotent");
    #[cfg(unix)]
    if let IpcEndpoint::UnixSocket(sock) = bridge.endpoint() {
        assert!(!sock.exists(), "socket must be removed after shutdown");
    }
    let relaunched = EmbeddedDaemonBridge::start(
        DaemonConfig::for_data_dir(dir.path().to_path_buf())
            .with_file_root_key()
            .with_supervisor_enabled(false),
    )
    .expect("lock released cleanly for restart");
    relaunched.shutdown_daemon().expect("cleanup");
}

#[tokio::test]
async fn embedded_bridge_live_executors_inside_spawn_blocking_never_panic() {
    use tuulik_core::{
        NewMessage, OAuthLoginStatus, StartOAuthLoginRequest,
        TestAccountConnectionRequest, TriageSource, Urgency,
    };

    use crate::embedded_runtime::EmbeddedDaemonBridge;

    let closed_listener =
        std::net::TcpListener::bind(("127.0.0.1", 0)).expect("ephemeral bind");
    let closed_port = closed_listener.local_addr().expect("addr").port();
    drop(closed_listener);

    let dir = TempDir::new().expect("tempdir");
    // Use all production default executors (live unsubscribe, live IMAP sync,
    // live connection tester, live OAuth runner) with no overrides.
    let config = DaemonConfig::for_data_dir(dir.path().to_path_buf())
        .with_file_root_key()
        .with_supervisor_enabled(false);
    let bridge =
        Arc::new(EmbeddedDaemonBridge::start(config).expect("boot embedded"));

    let acc = bridge
        .create_account(&CreateAccountRequest {
            email: "nested-rt@example.com".to_owned(),
            display_name: "Nested RT".to_owned(),
            provider_id: Some("custom".to_owned()),
            auth_mode: AuthMode::AppPassword,
            imap_host: Some("127.0.0.1".to_owned()),
            imap_port: Some(closed_port),
            smtp_host: Some("127.0.0.1".to_owned()),
            smtp_port: Some(closed_port),
            secret: "pw-secret".to_owned(),
        })
        .expect("create account");

    let msg_id = "msg-nested-rt-unsub".to_owned();
    bridge
        .service()
        .add_message(&NewMessage {
            id: msg_id.clone(),
            account_id: acc.id.clone(),
            remote_uid: 1,
            thread_id: "t-nested-rt".to_owned(),
            from_name: None,
            from_email: "list@example.com".to_owned(),
            from_domain: "example.com".to_owned(),
            subject: "Newsletter".to_owned(),
            snippet: "Unsubscribe test".to_owned(),
            body_text: "Unsubscribe test".to_owned(),
            category_id: "newsletter".to_owned(),
            urgency: Urgency::Digest,
            triage_source: TriageSource::L0Rule,
            is_read: false,
            is_starred: false,
            received_at: 1_700_000_000,
        })
        .expect("insert message");
    bridge
        .service()
        .set_message_list_headers(
            &msg_id,
            None,
            Some("<mailto:unsub@example.com>"),
            None,
        )
        .expect("set list-unsubscribe mailto");

    // Simulate Tauri's `tauri::async_runtime::spawn_blocking` calling into the
    // synchronous `DaemonBridge` while a Tokio runtime is active on caller threads.
    let b1 = bridge.clone();
    let mid = msg_id.clone();
    let unsub =
        tokio::task::spawn_blocking(move || b1.unsubscribe_sender(&mid))
            .await
            .expect("unsubscribe spawn_blocking must not panic")
            .expect("unsubscribe returns structured outcome");
    assert_eq!(unsub.status, tuulik_core::UnsubscribeStatus::MailtoRequired);

    let b2 = bridge.clone();
    let probe = tokio::task::spawn_blocking(move || {
        b2.test_account_connection(&TestAccountConnectionRequest {
            email: "nested-rt@example.com".to_owned(),
            provider_id: Some("custom".to_owned()),
            auth_mode: AuthMode::AppPassword,
            imap_host: Some("127.0.0.1".to_owned()),
            imap_port: Some(closed_port),
            smtp_host: None,
            smtp_port: None,
            secret: "pw-secret".to_owned(),
        })
    })
    .await
    .expect("test_account_connection spawn_blocking must not panic")
    .expect("probe returns response");
    assert!(!probe.ok);

    let b3 = bridge.clone();
    let oauth = tokio::task::spawn_blocking(move || {
        b3.start_oauth_login(&StartOAuthLoginRequest {
            provider_id: "qq".to_owned(),
            account_id: None,
            email_hint: None,
            client_id_override: None,
            client_secret_override: None,
            session_id: None,
            open_browser: Some(false),
        })
    })
    .await
    .expect("start_oauth_login spawn_blocking must not panic")
    .expect("oauth returns response");
    assert_eq!(oauth.status, OAuthLoginStatus::Failed);

    let b4 = bridge.clone();
    let acc_id = acc.id.clone();
    let sync_out = tokio::task::spawn_blocking(move || {
        b4.trigger_account_sync(Some(&acc_id))
    })
    .await
    .expect("trigger_account_sync spawn_blocking must not panic")
    .expect("sync returns structured error response");
    assert!(!sync_out.errors.is_empty());

    bridge.shutdown_daemon().expect("shutdown cleanly");
}

#[test]
fn save_notification_policy_preserves_existing_delivery_mode_when_omitted_and_avoids_arc_cycle()
 {
    use tuulik_core::DigestDeliveryMode;

    use crate::commands::save_notification_policy_preserving_mode;
    use crate::embedded_runtime::EmbeddedDaemonBridge;
    use crate::notifications::GuiNotificationSink;

    let dir = TempDir::new().expect("tempdir");
    let sink = GuiNotificationSink::new();
    let config = DaemonConfig::for_data_dir(dir.path().to_path_buf())
        .with_file_root_key()
        .with_supervisor_enabled(false)
        .with_notification_sink(sink.clone());
    let bridge: Arc<dyn DaemonBridge> =
        Arc::new(EmbeddedDaemonBridge::start(config).expect("boot embedded"));

    sink.attach_bridge(&bridge);
    assert!(sink.bridge().is_some());

    // 1. Explicitly persist SingleSummaryCard.
    let updated = save_notification_policy_preserving_mode(
        bridge.as_ref(),
        45,
        vec!["09:00".to_owned()],
        false,
        "22:00".to_owned(),
        "08:00".to_owned(),
        true,
        true,
        Some(DigestDeliveryMode::SingleSummaryCard),
    )
    .expect("save explicit mode");
    assert_eq!(
        updated.digest_delivery_mode,
        DigestDeliveryMode::SingleSummaryCard
    );

    // 2. Omitting digest_delivery_mode preserves SingleSummaryCard instead of
    //    resetting to NativeThreadStack.
    let preserved = save_notification_policy_preserving_mode(
        bridge.as_ref(),
        60,
        vec!["10:00".to_owned()],
        true,
        "23:00".to_owned(),
        "07:00".to_owned(),
        false,
        true,
        None,
    )
    .expect("save preserving mode");
    assert_eq!(preserved.digest_interval_minutes, 60);
    assert_eq!(
        preserved.digest_delivery_mode,
        DigestDeliveryMode::SingleSummaryCard
    );

    // 3. Dropping external Arc<dyn DaemonBridge> breaks the cycle cleanly.
    let weak_bridge = Arc::downgrade(&bridge);
    drop(bridge);
    assert_eq!(
        weak_bridge.strong_count(),
        0,
        "GuiNotificationSink must not retain a strong Arc cycle to EmbeddedDaemonBridge"
    );
    assert!(sink.bridge().is_none());
}

#[test]
fn jso451_otp_secret_restricted_to_embedded_bridge_and_copy_stub_fails_closed()
{
    use tuulik_core::{
        AuthMode, CreateAccountRequest, NewMessageRecord,
        TriagePersistenceUpdate, TriageSource, Urgency,
    };

    use crate::daemon_launcher::DaemonLaunchConfig;
    use crate::embedded_runtime::EmbeddedDaemonBridge;

    let dir = TempDir::new().expect("tempdir");
    let config = DaemonConfig::for_data_dir(dir.path().to_path_buf())
        .with_file_root_key()
        .with_supervisor_enabled(false);
    let embedded = EmbeddedDaemonBridge::start(config).expect("boot embedded");

    let acc = embedded
        .create_account(&CreateAccountRequest {
            email: "otp-app@tuulik.test".to_owned(),
            display_name: "OTP App".to_owned(),
            provider_id: Some("gmail".to_owned()),
            auth_mode: AuthMode::AppPassword,
            imap_host: None,
            imap_port: None,
            smtp_host: None,
            smtp_port: None,
            secret: "secret-pw".to_owned(),
        })
        .expect("create account");

    embedded
        .service()
        .upsert_message_record(&NewMessageRecord {
            id: "msg-app-otp".to_owned(),
            account_id: acc.id.clone(),
            remote_uid: 1,
            thread_id: "thr-1".to_owned(),
            rfc_message_id: None,
            reply_to_email: None,
            in_reply_to: None,
            references_header: None,
            from_name: Some("Auth".to_owned()),
            from_email: "auth@tuulik.test".to_owned(),
            from_domain: "tuulik.test".to_owned(),
            to_emails: vec!["otp-app@tuulik.test".to_owned()],
            cc_emails: Vec::new(),
            subject: "Verification login code".to_owned(),
            snippet: "Your login code arrived".to_owned(),
            body_text: "Use the login verification secret attached privately."
                .to_owned(),
            body_html: None,
            attachments: Vec::new(),
            list_id: None,
            list_unsubscribe: None,
            list_unsub_post: None,
            folder_role: None,
            remote_msg_id: None,
            body_truncated: false,
            category_id: "verification".to_owned(),
            urgency: Urgency::Instant,
            triage_source: TriageSource::L0Rule,
            is_read: false,
            is_starred: false,
            received_at: 1_700_000_100,
        })
        .expect("upsert msg");

    embedded
        .service()
        .apply_triage_result(&TriagePersistenceUpdate {
            message_id: "msg-app-otp".to_owned(),
            account_id: acc.id,
            from_email: "auth@tuulik.test".to_owned(),
            from_domain: "tuulik.test".to_owned(),
            subject_fingerprint: "code".to_owned(),
            source: TriageSource::L0Rule,
            rule_id: None,
            model_id: None,
            category_id: "verification".to_owned(),
            urgency: Urgency::Instant,
            merge_eligible: false,
            confidence: 0.99,
            latency_ms: 1,
            prompt_tokens: 0,
            completion_tokens: 0,
            ai_summary: None,
            extracted_otp: Some("918273".to_owned()),
            created_at: 1_700_000_101,
        })
        .expect("apply triage otp");

    // Embedded bridge reads OTP secret in-process via Zeroizing<String>,
    // while MessageDetailDto exposes only `has_otp = true`.
    let detail = embedded.get_message_detail("msg-app-otp").expect("detail");
    assert!(detail.has_otp);
    let detail_json = serde_json::to_string(&detail).expect("json");
    assert!(!detail_json.contains("918273"));
    assert!(!detail_json.contains("extractedOtp"));
    assert!(!detail_json.contains("extracted_otp"));

    let secret = embedded
        .get_message_otp_secret("msg-app-otp")
        .expect("embedded secret")
        .expect("some secret");
    assert_eq!(secret.as_str(), "918273");

    // Default DaemonBridge trait & LiveDaemonBridge MUST reject OTP secret queries.
    let live_bridge =
        LiveDaemonBridge::new(DaemonLauncher::new(DaemonLaunchConfig {
            os: DesktopOs::current(),
            data_dir: dir.path().to_path_buf(),
            endpoint: tuulik_daemon::IpcEndpoint::resolve_for_data_dir(
                DesktopOs::current(),
                dir.path(),
                Some("test"),
            ),
            daemon_bin: PathBuf::from("tuulik-daemon"),
            connect_timeout: Duration::from_secs(1),
            initial_backoff: Duration::from_millis(10),
            max_backoff: Duration::from_millis(50),
        }));
    let live_err = live_bridge
        .get_message_otp_secret("msg-app-otp")
        .expect_err("LiveDaemonBridge must never expose OTP secret");
    assert!(live_err.contains("restricted to embedded"));

    // End-to-end `copy_message_otp_with_state` against EmbeddedDaemonBridge:
    // - writes secret via ClipboardWriter
    // - returns fallback_toast_required=true without AppHandle/native identity
    // - never leaks plaintext OTP in returned DTO/JSON
    // - returns copied=false for messages without an OTP
    let clipboard = Arc::new(TestOtpClipboard::default());
    let sink = crate::notifications::GuiNotificationSink::with_test_clipboard(
        clipboard.clone(),
    );
    let state = AppState::with_notification_sink(Arc::new(embedded), sink);

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio rt");
    rt.block_on(async {
        let ok_res = crate::commands::copy_message_otp_with_state(
            &state,
            "msg-app-otp".to_owned(),
        )
        .await
        .expect("copy_message_otp_with_state");
        assert!(ok_res.copied);
        assert!(!ok_res.native_notice_sent);
        assert!(ok_res.fallback_toast_required);
        let ok_json = serde_json::to_string(&ok_res).expect("json");
        assert!(!ok_json.contains("918273"));
        assert_eq!(*clipboard.copied.lock().expect("lock"), vec!["918273"]);

        let missing_res = crate::commands::copy_message_otp_with_state(
            &state,
            "msg-no-such-otp".to_owned(),
        )
        .await
        .expect("missing otp returns copied=false");
        assert!(!missing_res.copied);
        assert!(!missing_res.native_notice_sent);
        assert!(!missing_res.fallback_toast_required);

        let invalid_err =
            crate::commands::copy_message_otp_with_state(&state, String::new())
                .await
                .expect_err("empty message_id must fail validation");
        assert!(!invalid_err.is_empty());

        // Also test `copy_credential_secret_with_state`:
        // writes full AI API key to clipboard, returns maskedPreview, and
        // never leaks plaintext in the returned DTO/JSON.
        state
            .bridge
            .save_credential(&tuulik_core::SaveCredentialRequest {
                id: "ai-test-key".to_owned(),
                label: "OpenAI Test".to_owned(),
                kind: tuulik_core::CredentialKind::AiApiKey,
                account_or_provider: "openai".to_owned(),
                secret: "sk-proj-secret-1234567890abcd".to_owned(),
            })
            .expect("save ai credential");

        let copy_cred = crate::commands::copy_credential_secret_with_state(
            &state,
            "ai-test-key".to_owned(),
        )
        .await
        .expect("copy_credential_secret_with_state");
        assert!(copy_cred.copied);
        let preview = copy_cred.masked_preview.as_deref().unwrap_or("");
        assert!(preview.contains("abcd"));
        assert!(!preview.contains("secret"));
        let cred_json = serde_json::to_string(&copy_cred).expect("json");
        assert!(!cred_json.contains("sk-proj-secret-1234567890abcd"));
        assert_eq!(
            clipboard
                .copied
                .lock()
                .expect("lock")
                .last()
                .map(String::as_str),
            Some("sk-proj-secret-1234567890abcd")
        );

        let missing_cred = crate::commands::copy_credential_secret_with_state(
            &state,
            "cred-missing".to_owned(),
        )
        .await
        .expect("missing credential returns copied=false");
        assert!(!missing_cred.copied);
        assert!(missing_cred.masked_preview.is_none());
    });
}

#[derive(Debug, Default)]
struct TestOtpClipboard {
    copied: Mutex<Vec<String>>,
}

impl crate::notifications::ClipboardWriter for TestOtpClipboard {
    fn write_concealed_text(
        &self,
        _app_handle: Option<&tauri::AppHandle>,
        text: &str,
    ) -> Result<(), String> {
        self.copied.lock().expect("lock").push(text.to_owned());
        Ok(())
    }
}

#[test]
fn jso_393_app_state_and_commands_roundtrip_approval_policy_and_review_wake() {
    use crate::embedded_runtime::EmbeddedDaemonBridge;
    use crate::{ConfirmCleanupWakeOutcome, decide_confirm_cleanup_outcome};

    let dir = TempDir::new().expect("tempdir");
    let config = DaemonConfig::for_data_dir(dir.path().to_path_buf())
        .with_file_root_key()
        .with_supervisor_enabled(false);
    let embedded = EmbeddedDaemonBridge::start(config).expect("boot embedded");
    let state = AppState::new(Arc::new(embedded));

    let initial = state
        .bridge
        .get_approval_policy()
        .expect("get_approval_policy");
    assert_eq!(initial.threshold_cooldown_secs, 1_800);

    let saved = state
        .bridge
        .save_approval_policy(&tuulik_core::SaveApprovalPolicyRequest {
            review_windows: vec!["09:30".to_owned(), "20:00".to_owned()],
            batch_threshold: 3,
            allow_urgent_interactive: true,
            urgent_cooldown_secs: 600,
            threshold_cooldown_secs: 1_800,
            proposal_ttl_secs: 86_400,
        })
        .expect("save_approval_policy");
    assert_eq!(saved.review_windows, vec!["09:30", "20:00"]);
    assert_eq!(saved.batch_threshold, 3);
    assert!(saved.allow_urgent_interactive);

    assert!(state.consume_pending_approval_review().is_none());
    state.set_pending_approval_review(
        crate::commands::ApprovalReviewWakePayload {
            trigger: tuulik_core::ApprovalReviewTrigger::ScheduledWindow,
            proposal_ids: vec!["prop-1".to_owned()],
            pending_count: 1,
            urgent: false,
        },
    );
    let consumed = state
        .consume_pending_approval_review()
        .expect("pending approval wake");
    assert_eq!(consumed.proposal_ids, vec!["prop-1"]);
    assert!(state.consume_pending_approval_review().is_none());

    // Verify confirm-cleanup wake decision and non-owning external LiveDaemonBridge shutdown.
    assert_eq!(
        decide_confirm_cleanup_outcome(
            &tuulik_daemon::OpenApprovalReviewResponseDto {
                ok: true,
                pending_count: 1,
                proposal_ids: vec!["prop-1".to_owned()],
                gui_subscribed: true,
            }
        ),
        ConfirmCleanupWakeOutcome::WokeExistingGui
    );
    assert_eq!(
        decide_confirm_cleanup_outcome(
            &tuulik_daemon::OpenApprovalReviewResponseDto {
                ok: true,
                pending_count: 2,
                proposal_ids: vec!["prop-1".to_owned(), "prop-2".to_owned()],
                gui_subscribed: false,
            }
        ),
        ConfirmCleanupWakeOutcome::NeedsExternalGuiBridge {
            proposal_ids: vec!["prop-1".to_owned(), "prop-2".to_owned()],
            pending_count: 2,
        }
    );

    let ext_dir = TempDir::new().expect("ext tempdir");
    let ext_cfg = DaemonConfig::for_data_dir(ext_dir.path().to_path_buf())
        .with_file_root_key()
        .with_supervisor_enabled(false);
    let ext_server =
        DaemonServer::start(ext_cfg).expect("start standalone daemon");
    let ext_bridge = LiveDaemonBridge::new_external(DaemonLauncher::new(
        crate::daemon_launcher::DaemonLaunchConfig {
            os: DesktopOs::current(),
            data_dir: ext_dir.path().to_path_buf(),
            endpoint: ext_server.endpoint().clone(),
            daemon_bin: PathBuf::from("tuulik-daemon"),
            connect_timeout: Duration::from_secs(2),
            initial_backoff: Duration::from_millis(10),
            max_backoff: Duration::from_millis(50),
        },
    ));
    assert!(
        !ext_bridge
            .get_approval_policy()
            .expect("ext ipc query")
            .allow_urgent_interactive
    );
    ext_bridge
        .shutdown_daemon()
        .expect("external shutdown is a clean no-op");
    assert!(
        !ext_server.is_shutdown_requested(),
        "external LiveDaemonBridge must never shut down standalone tuulik-daemon"
    );
    ext_server.shutdown();
}

#[test]
fn main_webview_external_link_and_navigation_guards_are_fail_closed() {
    for allowed in [
        "https://example.com/path",
        "http://example.com/path",
        "mailto:support@example.com",
        "mailto:support@example.com?subject=Help",
    ] {
        let parsed = url::Url::parse(allowed).expect("valid url");
        assert!(
            crate::is_safe_external_link_url(&parsed),
            "expected safe external url: {allowed}"
        );
        assert_eq!(
            crate::classify_main_webview_navigation(&parsed),
            crate::WebviewNavigationDecision::PromptExternalLink,
            "expected external prompt decision: {allowed}"
        );
    }
    for blocked in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "data:text/html,<script>1</script>",
        "tuulik-mail://localhost/message/m1",
        "mailto:",
        "https://user:pass@example.com/path",
    ] {
        let parsed = url::Url::parse(blocked).expect("valid url");
        assert!(
            !crate::is_safe_external_link_url(&parsed),
            "must block unsafe external url: {blocked}"
        );
    }

    for nav_ok in [
        "http://localhost:1420/",
        "tauri://localhost/index.html",
        "https://tauri.localhost/",
        "tuulik-mail://localhost/message/msg-1?theme=dark",
        "http://tuulik-mail.localhost/message/msg-1",
        "about:blank",
        "about:srcdoc",
    ] {
        let parsed = url::Url::parse(nav_ok).expect("valid url");
        assert!(
            crate::is_allowed_main_webview_navigation(&parsed),
            "expected allowed navigation: {nav_ok}"
        );
        assert_eq!(
            crate::classify_main_webview_navigation(&parsed),
            crate::WebviewNavigationDecision::AllowInWebview,
            "expected allow-in-webview decision: {nav_ok}"
        );
    }
    for nav_blocked in [
        "http://localhost:8080/",
        "https://user:pass@example.com/phish",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "mailto:",
    ] {
        let parsed = url::Url::parse(nav_blocked).expect("valid url");
        assert!(
            !crate::is_allowed_main_webview_navigation(&parsed),
            "must block navigation: {nav_blocked}"
        );
    }
    for hard_blocked in [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "data:text/html,<script>1</script>",
        "https://user:pass@example.com/phish",
        "mailto:",
    ] {
        let parsed = url::Url::parse(hard_blocked).expect("valid url");
        assert_eq!(
            crate::classify_main_webview_navigation(&parsed),
            crate::WebviewNavigationDecision::Block,
            "expected hard block decision: {hard_blocked}"
        );
    }
}

#[test]
fn copy_external_url_with_state_validates_and_copies_safe_urls_only() {
    use crate::embedded_runtime::EmbeddedDaemonBridge;

    let dir = TempDir::new().expect("tempdir");
    let config = DaemonConfig::for_data_dir(dir.path().to_path_buf())
        .with_file_root_key()
        .with_supervisor_enabled(false);
    let bridge =
        Arc::new(EmbeddedDaemonBridge::start(config).expect("boot embedded"));
    let clipboard = Arc::new(TestOtpClipboard::default());
    let sink = crate::notifications::GuiNotificationSink::with_test_clipboard(
        clipboard.clone(),
    );
    let state = AppState::with_notification_sink(bridge, sink);

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio rt");
    rt.block_on(async {
        crate::commands::copy_external_url_with_state(
            &state,
            "https://example.com/reset?token=1".to_owned(),
        )
        .await
        .expect("copy https url");
        crate::commands::copy_external_url_with_state(
            &state,
            "mailto:support@example.com".to_owned(),
        )
        .await
        .expect("copy mailto url");

        for invalid in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "mailto:",
            "https://example.com/with space",
            "",
        ] {
            assert!(
                crate::commands::copy_external_url_with_state(
                    &state,
                    invalid.to_owned(),
                )
                .await
                .is_err(),
                "must reject invalid copy_external_url: {invalid}"
            );
        }
    });

    assert_eq!(
        *clipboard.copied.lock().expect("lock"),
        vec![
            "https://example.com/reset?token=1",
            "mailto:support@example.com",
        ]
    );
}

#[test]
fn embedded_bridge_reset_message_cache_clears_checkpoints_preserving_absent() {
    use tuulik_core::{
        AuthMode, CreateAccountRequest, ResetMessageCacheRequest,
        SyncCheckpointRecord,
    };

    use crate::embedded_runtime::EmbeddedDaemonBridge;

    let dir = TempDir::new().expect("tempdir");
    let config = DaemonConfig::for_data_dir(dir.path().to_path_buf())
        .with_file_root_key()
        .with_supervisor_enabled(false);
    let bridge = EmbeddedDaemonBridge::start(config).expect("boot embedded");

    let acc = bridge
        .create_account(&CreateAccountRequest {
            email: "app-cache-reset@example.com".to_owned(),
            display_name: "App Cache Reset".to_owned(),
            provider_id: Some("custom".to_owned()),
            auth_mode: AuthMode::BasicTls,
            imap_host: Some("imap.example.com".to_owned()),
            imap_port: Some(993),
            smtp_host: Some("smtp.example.com".to_owned()),
            smtp_port: Some(465),
            secret: "pw".to_owned(),
        })
        .expect("create account");

    bridge
        .service()
        .upsert_sync_checkpoint(&SyncCheckpointRecord {
            account_id: acc.id.clone(),
            folder: "INBOX".to_owned(),
            uid_validity: Some(1),
            highest_modseq: Some(2),
            last_seen_uid: 10,
            updated_at: 1_700_000_000,
            initial_sync_completed: true,
            backfill_oldest_uid: Some(1),
            backfill_target_uid: Some(0),
        })
        .expect("inbox cp");
    bridge
        .service()
        .upsert_sync_checkpoint(&SyncCheckpointRecord {
            account_id: acc.id.clone(),
            folder: "__absent__:spam".to_owned(),
            uid_validity: None,
            highest_modseq: None,
            last_seen_uid: 0,
            updated_at: 1_700_000_001,
            initial_sync_completed: true,
            backfill_oldest_uid: None,
            backfill_target_uid: Some(0),
        })
        .expect("absent cp");

    let resp = bridge
        .reset_message_cache(&ResetMessageCacheRequest { account_id: None })
        .expect("reset_message_cache");
    assert_eq!(resp.cleared_checkpoints, 1);

    assert!(
        bridge
            .service()
            .get_sync_checkpoint(&acc.id, "INBOX")
            .expect("query inbox")
            .is_none()
    );
    assert!(
        bridge
            .service()
            .get_sync_checkpoint(&acc.id, "__absent__:spam")
            .expect("query absent")
            .is_some()
    );
}

#[test]
fn tc_003_dedicated_approval_window_lifecycle_and_activation_order() {
    use crate::lifecycle::{
        APPROVAL_WINDOW_LABEL, StartupWindowPlan, startup_window_plan,
    };

    assert_eq!(APPROVAL_WINDOW_LABEL, "approval-review");
    assert_eq!(
        startup_window_plan(true),
        StartupWindowPlan::ApprovalWindowOnly
    );
    assert_eq!(startup_window_plan(false), StartupWindowPlan::MainWindow);

    let controller =
        WindowLifecycleController::new_with_main_open(true, true, false);
    assert!(!controller.snapshot().main_window_open);
    assert_eq!(
        controller.on_open_approval_window(false),
        OpenWindowAction::RecreateWebView
    );
    assert_eq!(
        controller.on_open_approval_window(true),
        OpenWindowAction::FocusExisting
    );
    assert_eq!(
        controller.on_close_requested(APPROVAL_WINDOW_LABEL),
        CloseDecision::AllowClose
    );
    assert_eq!(
        controller.on_exit_requested(None),
        ExitDecision::PreventExitStayInTray
    );
    assert!(!controller.snapshot().main_window_open);

    let trace = std::cell::RefCell::new(Vec::new());
    crate::notifications::run_activation_sequence(
        || {
            trace.borrow_mut().push("ensure_approval");
            Some("approval-window")
        },
        || trace.borrow_mut().push("activate_app"),
        |_| trace.borrow_mut().push("focus_approval"),
        || trace.borrow_mut().push("emit"),
    );
    assert_eq!(
        trace.into_inner(),
        vec!["ensure_approval", "activate_app", "focus_approval", "emit"]
    );
}

/// [TC-010][HOLDOUT] (c) Cold `--confirm-cleanup` closing `approval-review`
/// stays resident in tray with `main_window_open == false`, and a subsequent
/// tray click recreates `main` (flipping `main_window_open` only after build).
#[test]
fn tc_010_holdout_confirm_cleanup_close_keeps_tray_and_recreates_main() {
    use crate::lifecycle::APPROVAL_WINDOW_LABEL;

    let controller =
        WindowLifecycleController::new_with_main_open(true, true, false);
    assert!(!controller.snapshot().main_window_open);

    assert_eq!(
        controller.on_close_requested(APPROVAL_WINDOW_LABEL),
        CloseDecision::AllowClose
    );
    assert_eq!(
        controller.on_exit_requested(None),
        ExitDecision::PreventExitStayInTray
    );
    assert!(!controller.snapshot().main_window_open);

    assert_eq!(
        controller.on_open_main_window(false),
        OpenWindowAction::RecreateWebView
    );
    assert!(!controller.snapshot().main_window_open);

    controller.mark_main_window_opened();
    assert!(controller.snapshot().main_window_open);
}
