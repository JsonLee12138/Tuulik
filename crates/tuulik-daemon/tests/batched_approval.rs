use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tempfile::TempDir;
use tuulik_core::{
    ApprovalDecisionDto, ApprovalReviewTrigger, ApprovalStatus, AuthMode,
    BatchApprovalResultStatus, CoreError, McpAccessMode, McpBackend,
    McpToolTier, MessageUnsubscribeInfo, NewAccount, NewMessageRecord,
    OsAuthChallenge, OsAuthVerifier, ResolveApprovalBatchRequest,
    SaveApprovalPolicyRequest, SyncStatus, TriageSource, TuulikService,
    UnsubscribeMethod, UnsubscribeSenderResponseDto, UnsubscribeStatus,
    Urgency, lookup_mcp_tool,
};
use tuulik_daemon::ipc::UnsubscribeExecutor;
use tuulik_daemon::platform::{
    AppChannel, DesktopEnv, DesktopOs, DesktopPlatformFactory, GuiSessionProbe,
    WINDOWS_CREATE_NO_WINDOW,
};
use tuulik_daemon::{
    ApprovalClock, ApprovalClockSnapshot, ApprovalGuiLauncher, DaemonConfig,
    DaemonEvent, DaemonServer, HybridMcpBackend, HybridMcpConfig, IpcClient,
    build_confirm_cleanup_launch_plan,
};

#[derive(Debug)]
struct MutableClock {
    inner: Mutex<ApprovalClockSnapshot>,
}

impl MutableClock {
    fn new(unix_secs: i64, local_date: &str, local_hhmm: &str) -> Self {
        Self {
            inner: Mutex::new(ApprovalClockSnapshot {
                unix_secs,
                local_date: local_date.to_owned(),
                local_hhmm: local_hhmm.to_owned(),
            }),
        }
    }

    fn set(&self, unix_secs: i64, local_date: &str, local_hhmm: &str) {
        *self.inner.lock().expect("clock lock") = ApprovalClockSnapshot {
            unix_secs,
            local_date: local_date.to_owned(),
            local_hhmm: local_hhmm.to_owned(),
        };
    }
}

impl ApprovalClock for MutableClock {
    fn now(&self) -> ApprovalClockSnapshot {
        self.inner.lock().expect("clock lock").clone()
    }
}

#[derive(Debug, Default)]
struct RecordingGuiLauncher {
    launches: AtomicUsize,
}

impl RecordingGuiLauncher {
    fn count(&self) -> usize {
        self.launches.load(Ordering::Acquire)
    }
}

impl ApprovalGuiLauncher for RecordingGuiLauncher {
    fn launch_confirm_cleanup(&self) -> Result<(), String> {
        self.launches.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }
}

#[derive(Debug)]
struct StaticGuiProbe(bool);

impl GuiSessionProbe for StaticGuiProbe {
    fn is_gui_session_available(&self, _env: &DesktopEnv) -> bool {
        self.0
    }
}

#[derive(Debug)]
struct ToggleOsAuthVerifier {
    allow: AtomicBool,
    calls: AtomicUsize,
}

impl ToggleOsAuthVerifier {
    const fn new(allow: bool) -> Self {
        Self {
            allow: AtomicBool::new(allow),
            calls: AtomicUsize::new(0),
        }
    }

    fn set_allow(&self, allow: bool) {
        self.allow.store(allow, Ordering::Release);
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::Acquire)
    }
}

impl OsAuthVerifier for ToggleOsAuthVerifier {
    fn verify(&self, _challenge: &OsAuthChallenge) -> Result<bool, CoreError> {
        self.calls.fetch_add(1, Ordering::AcqRel);
        Ok(self.allow.load(Ordering::Acquire))
    }
}

#[derive(Debug)]
struct SlowUnsubscribeExecutor {
    calls: AtomicUsize,
    delay: Duration,
}

impl SlowUnsubscribeExecutor {
    const fn new(delay: Duration) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            delay,
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::Acquire)
    }
}

impl UnsubscribeExecutor for SlowUnsubscribeExecutor {
    fn unsubscribe(
        &self,
        info: &MessageUnsubscribeInfo,
    ) -> UnsubscribeSenderResponseDto {
        self.calls.fetch_add(1, Ordering::AcqRel);
        std::thread::sleep(self.delay);
        let _ = info;
        UnsubscribeSenderResponseDto {
            status: UnsubscribeStatus::Unsubscribed,
            method: UnsubscribeMethod::Rfc8058OneClick,
            target: Some("https://unsub.example.com/rfc8058".to_owned()),
            message: "RFC 8058 One-Click unsubscribe succeeded (HTTP 200)"
                .to_owned(),
        }
    }
}

fn seed_account(svc: &TuulikService, id: &str, email: &str) {
    svc.add_account(&NewAccount {
        id: id.to_owned(),
        email: email.to_owned(),
        display_name: id.to_owned(),
        provider_id: "netease_163".to_owned(),
        auth_mode: AuthMode::AppPassword,
        credential_ref: format!("cred-{id}"),
        imap_host: "imap.163.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.163.com".to_owned(),
        smtp_port: 465,
        sync_status: SyncStatus::Idle,
        last_sync_at: None,
        created_at: 1_733_500_000,
    })
    .expect("seed account");
}

fn seed_message(svc: &TuulikService, id: &str, account_id: &str, uid: i64) {
    svc.upsert_message_record(&NewMessageRecord {
        id: id.to_owned(),
        account_id: account_id.to_owned(),
        remote_uid: uid,
        thread_id: format!("thr-{id}"),
        rfc_message_id: None,
        reply_to_email: None,
        in_reply_to: None,
        references_header: None,
        from_name: Some("Promo".to_owned()),
        from_email: "promo@example.com".to_owned(),
        from_domain: "example.com".to_owned(),
        to_emails: vec!["me@163.com".to_owned()],
        cc_emails: Vec::new(),
        subject: format!("Promo {id}"),
        snippet: format!("Snippet {id}"),
        body_text: format!("Body {id}"),
        body_html: None,
        attachments: Vec::new(),
        list_id: Some("promo.example.com".to_owned()),
        list_unsubscribe: Some(
            "<https://unsub.example.com/rfc8058>".to_owned(),
        ),
        list_unsub_post: Some("List-Unsubscribe=One-Click".to_owned()),
        folder_role: None,
        remote_msg_id: None,
        body_truncated: false,
        category_id: "promo".to_owned(),
        urgency: Urgency::Digest,
        triage_source: TriageSource::L0Rule,
        is_read: true,
        is_starred: false,
        received_at: 1_733_500_000,
    })
    .expect("seed message");
}

#[test]
fn scheduler_deduplicates_local_windows_expires_stale_and_wakes_desktop_or_fallback()
 {
    let dir = TempDir::new().expect("tempdir");
    let clock =
        Arc::new(MutableClock::new(1_733_535_000, "2026-12-07", "09:30"));
    let launcher = Arc::new(RecordingGuiLauncher::default());
    let mut cfg = DaemonConfig::for_data_dir(dir.path().to_path_buf())
        .with_file_root_key()
        .with_supervisor_enabled(false)
        .with_approval_clock(clock.clone())
        .with_approval_gui_launcher(launcher.clone());
    cfg.env = DesktopEnv::for_test(DesktopOs::current(), AppChannel::Dev)
        .with_gui_session_probe(Arc::new(StaticGuiProbe(true)));

    let handle = DaemonServer::start(cfg).expect("start daemon");
    let svc = handle.service();
    seed_account(svc, "acc-1", "me@163.com");
    seed_message(svc, "msg-1", "acc-1", 101);
    seed_message(svc, "msg-2", "acc-1", 102);

    let mut client =
        IpcClient::connect_from_data_dir(handle.endpoint(), dir.path(), "test")
            .expect("ipc client");
    let saved = client
        .save_approval_policy(&SaveApprovalPolicyRequest {
            review_windows: vec!["09:30".to_owned()],
            batch_threshold: 2,
            allow_urgent_interactive: false,
            urgent_cooldown_secs: 300,
            threshold_cooldown_secs: 1_800,
            proposal_ttl_secs: 60,
        })
        .expect("save approval policy");
    assert_eq!(saved.review_windows, vec!["09:30"]);
    assert_eq!(saved.threshold_cooldown_secs, 1_800);

    // Enqueue 1 proposal first -> should trigger ScheduledWindow (not ThresholdReached).
    let res = client
        .call_mcp_tool(&tuulik_daemon::IpcMcpCallRequest {
            name: "expunge_messages".to_owned(),
            arguments: json!({
                "messageIds": ["msg-1"],
                "reason": "old newsletter"
            }),
            read_only: false,
        })
        .expect("ipc call");
    assert!(res.ok && res.error.is_none());

    // Attach internal worker subscriber (mimicking triage_pipeline) AND verify
    // GUI subscriber tracking ignores internal subscribers!
    let _internal_rx = handle.approval_scheduler().event_bus().subscribe();
    assert!(!handle.approval_scheduler().event_bus().has_gui_subscriber());
    assert!(
        !client
            .open_approval_review()
            .expect("open without gui")
            .gui_subscribed
    );

    // Attach an active GUI event bus subscriber via subscribe_gui().
    let mut rx = handle.approval_scheduler().event_bus().subscribe_gui();
    assert!(handle.approval_scheduler().event_bus().has_gui_subscriber());
    let wake1 = handle
        .approval_scheduler()
        .tick_once()
        .expect("tick 1")
        .expect("scheduled wake");
    assert_eq!(wake1.trigger, ApprovalReviewTrigger::ScheduledWindow);
    assert_eq!(wake1.pending_count, 1);
    assert_eq!(
        launcher.count(),
        0,
        "subscriber attached -> no CLI fallback"
    );

    let evt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt")
        .block_on(rx.recv())
        .expect("event received");
    assert!(matches!(
        evt,
        DaemonEvent::ApprovalReviewRequested {
            trigger: ApprovalReviewTrigger::ScheduledWindow,
            pending_count: 1,
            urgent: false,
            ..
        }
    ));

    // Same local minute must be deduplicated cleanly.
    clock.set(1_733_535_020, "2026-12-07", "09:30");
    assert!(
        handle
            .approval_scheduler()
            .tick_once()
            .expect("tick 2 same minute")
            .is_none()
    );

    // Drop GUI subscriber while keeping `_internal_rx` alive -> enqueue second proposal -> reach threshold = 2 outside window
    // -> must STILL invoke sibling fallback launcher because `_internal_rx` is not a GUI subscriber!
    drop(rx);
    assert!(!handle.approval_scheduler().event_bus().has_gui_subscriber());
    client
        .call_mcp_tool(&tuulik_daemon::IpcMcpCallRequest {
            name: "expunge_messages".to_owned(),
            arguments: json!({
                "messageIds": ["msg-2"],
                "reason": "reach threshold"
            }),
            read_only: false,
        })
        .expect("ipc call 2");

    clock.set(1_733_535_100, "2026-12-07", "09:31");
    let wake3 = handle
        .approval_scheduler()
        .tick_once()
        .expect("tick 3")
        .expect("threshold wake");
    assert_eq!(wake3.trigger, ApprovalReviewTrigger::ThresholdReached);
    assert_eq!(
        launcher.count(),
        1,
        "zero GUI subscribers (even with internal subscriber) -> fallback --confirm-cleanup"
    );

    // Test ui.open_approval_review single-instance IPC wake distinguishes GUI vs headless.
    let no_gui_open = client
        .open_approval_review()
        .expect("open_approval_review no gui");
    assert!(no_gui_open.ok);
    assert_eq!(no_gui_open.pending_count, 2);
    assert!(!no_gui_open.gui_subscribed);

    let mut rx2 = handle.approval_scheduler().event_bus().subscribe_gui();
    let opened = client.open_approval_review().expect("open_approval_review");
    assert!(opened.ok);
    assert_eq!(opened.pending_count, 2);
    assert!(opened.gui_subscribed);
    assert!(matches!(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt2")
            .block_on(rx2.recv())
            .expect("manual wake event"),
        DaemonEvent::ApprovalReviewRequested {
            trigger: ApprovalReviewTrigger::ManualWake,
            pending_count: 2,
            ..
        }
    ));

    // Advance far beyond proposal_ttl_secs (60s from creation epoch) -> proposals expire.
    let far_future = chrono::Utc::now().timestamp() + 3_600;
    clock.set(far_future, "2026-12-08", "10:00");
    assert!(
        handle
            .approval_scheduler()
            .tick_once()
            .expect("expire tick")
            .is_none()
    );
    assert!(
        client
            .list_pending_approvals()
            .expect("list pending")
            .is_empty()
    );
    let logs = client
        .list_audit_logs(&tuulik_core::ListAuditLogsRequest {
            actor: Some("daemon_scheduler".to_owned()),
            action: Some("approval.expired".to_owned()),
            undoable_only: false,
            limit: Some(10),
        })
        .expect("list expired audits");
    assert_eq!(logs.items.len(), 2);

    handle.shutdown();
}

#[test]
fn urgent_interactive_gates_downgrade_reasons_and_emits_nonblocking_wake() {
    let dir = TempDir::new().expect("tempdir");
    let auth = Arc::new(ToggleOsAuthVerifier::new(true));
    let mut cfg = DaemonConfig::for_data_dir(dir.path().to_path_buf())
        .with_file_root_key()
        .with_supervisor_enabled(false)
        .with_os_auth_verifier(auth);
    cfg.env = DesktopEnv::for_test(DesktopOs::current(), AppChannel::Dev)
        .with_gui_session_probe(Arc::new(StaticGuiProbe(false)));

    let handle = DaemonServer::start(cfg).expect("start daemon");
    seed_account(handle.service(), "acc-1", "me@163.com");
    seed_message(handle.service(), "msg-u1", "acc-1", 201);
    seed_message(handle.service(), "msg-u2", "acc-1", 202);
    seed_message(handle.service(), "msg-u3", "acc-1", 203);

    let mut client =
        IpcClient::connect_from_data_dir(handle.endpoint(), dir.path(), "test")
            .expect("ipc client");

    // 1. Policy disables urgent interactive -> queuedForReview + does not consume urgent epoch.
    let res1 = client
        .call_mcp_tool(&tuulik_daemon::IpcMcpCallRequest {
            name: "expunge_messages".to_owned(),
            arguments: json!({
                "messageIds": ["msg-u1"],
                "urgentInteractive": true,
            }),
            read_only: false,
        })
        .expect("call 1");
    let v1: Value = res1.result.expect("result 1");
    assert_eq!(v1["status"], "queuedForReview");
    assert_eq!(
        v1["downgradeReason"],
        "urgent_interactive_disabled_by_policy"
    );
    assert!(
        client
            .get_approval_policy()
            .expect("policy")
            .last_urgent_prompt_epoch
            .is_none()
    );

    // 2. Enable policy, still headless (StaticGuiProbe(false)) -> downgraded to no_gui_session.
    client
        .save_approval_policy(&SaveApprovalPolicyRequest {
            review_windows: vec!["09:30".to_owned()],
            batch_threshold: 5,
            allow_urgent_interactive: true,
            urgent_cooldown_secs: 600,
            threshold_cooldown_secs: 1_800,
            proposal_ttl_secs: 86_400,
        })
        .expect("enable urgent");

    let res2 = client
        .call_mcp_tool(&tuulik_daemon::IpcMcpCallRequest {
            name: "expunge_messages".to_owned(),
            arguments: json!({
                "messageIds": ["msg-u2"],
                "urgentInteractive": true,
            }),
            read_only: false,
        })
        .expect("call 2");
    let v2: Value = res2.result.expect("result 2");
    assert_eq!(v2["status"], "queuedForReview");
    assert_eq!(v2["downgradeReason"], "no_gui_session");
    assert!(
        client
            .get_approval_policy()
            .expect("policy")
            .last_urgent_prompt_epoch
            .is_none()
    );
    handle.shutdown();

    // 3. Live GUI daemon with StaticGuiProbe(true) emits non-blocking urgentReviewPrompted,
    // invokes sibling fallback launcher when 0 GUI subscribers exist, and persists
    // last_urgent_prompt_epoch so the next urgent call hits cooldown!
    let live_dir = TempDir::new().expect("live gui dir");
    let launcher = Arc::new(RecordingGuiLauncher::default());
    let mut gui_cfg = DaemonConfig::for_data_dir(live_dir.path().to_path_buf())
        .with_file_root_key()
        .with_supervisor_enabled(false)
        .with_approval_gui_launcher(launcher.clone());
    gui_cfg.env = DesktopEnv::for_test(DesktopOs::current(), AppChannel::Dev)
        .with_gui_session_probe(Arc::new(StaticGuiProbe(true)));

    let gui_handle = DaemonServer::start(gui_cfg).expect("start gui daemon");
    seed_account(gui_handle.service(), "acc-gui", "me@163.com");
    seed_message(gui_handle.service(), "msg-g1", "acc-gui", 301);
    seed_message(gui_handle.service(), "msg-g2", "acc-gui", 302);
    let mut gui_client = IpcClient::connect_from_data_dir(
        gui_handle.endpoint(),
        live_dir.path(),
        "test-gui",
    )
    .expect("gui client");
    gui_client
        .save_approval_policy(&SaveApprovalPolicyRequest {
            review_windows: vec!["09:30".to_owned()],
            batch_threshold: 5,
            allow_urgent_interactive: true,
            urgent_cooldown_secs: 600,
            threshold_cooldown_secs: 1_800,
            proposal_ttl_secs: 86_400,
        })
        .expect("save gui policy");

    let urgent_ok = gui_client
        .call_mcp_tool(&tuulik_daemon::IpcMcpCallRequest {
            name: "expunge_messages".to_owned(),
            arguments: json!({
                "messageIds": ["msg-g1"],
                "urgentInteractive": true,
            }),
            read_only: false,
        })
        .expect("urgent ok call")
        .result
        .expect("urgent ok json");
    assert_eq!(urgent_ok["status"], "urgentReviewPrompted");
    assert_eq!(launcher.count(), 1);
    assert!(
        gui_client
            .get_approval_policy()
            .expect("updated policy")
            .last_urgent_prompt_epoch
            .is_some()
    );

    let cooldown_downgraded = gui_client
        .call_mcp_tool(&tuulik_daemon::IpcMcpCallRequest {
            name: "expunge_messages".to_owned(),
            arguments: json!({
                "messageIds": ["msg-g2"],
                "urgentInteractive": true,
            }),
            read_only: false,
        })
        .expect("cooldown call")
        .result
        .expect("cooldown json");
    assert_eq!(cooldown_downgraded["status"], "queuedForReview");
    assert_eq!(
        cooldown_downgraded["downgradeReason"],
        "urgent_cooldown_active"
    );
    assert_eq!(launcher.count(), 1);
    gui_handle.shutdown();

    // 4. Offline HybridMcpBackend with allow_urgent_interactive = false also downgrades safely.
    let offline_dir = TempDir::new().expect("offline dir");
    let storage =
        tuulik_core::Storage::open(&offline_dir.path().join("tuulik.db"))
            .expect("open db");
    let seed_svc = TuulikService::new(
        storage,
        DesktopPlatformFactory::build(
            &DesktopEnv::for_test(DesktopOs::current(), AppChannel::Dev),
            std::path::PathBuf::from("tuulik-daemon"),
        ),
        tuulik_core::BatchedApprovalPolicy::default(),
        tuulik_core::ServiceRuntimeInfo::default(),
    );
    seed_account(&seed_svc, "acc-off", "me@163.com");
    seed_message(&seed_svc, "msg-off-1", "acc-off", 303);
    drop(seed_svc);

    let mut off_cfg = HybridMcpConfig::new(
        offline_dir.path().to_path_buf(),
        AppChannel::Dev,
        McpAccessMode::ReadWrite,
    );
    off_cfg.ipc_timeout = Duration::from_millis(200);
    let backend = HybridMcpBackend::new(off_cfg);
    assert_eq!(
        lookup_mcp_tool("expunge_messages").expect("spec").tier,
        McpToolTier::L3HighRiskApproval
    );
    let off_res = backend
        .call_tool(
            "expunge_messages",
            json!({
                "messageIds": ["msg-off-1"],
                "urgentInteractive": true,
            }),
        )
        .expect("offline call");
    assert_eq!(off_res["status"], "queuedForReview");
    assert_eq!(
        off_res["downgradeReason"],
        "urgent_interactive_disabled_by_policy"
    );
}

#[test]
fn resolve_enforces_os_auth_fail_closed_cas_and_mcp_unsubscribe_inflight_guard()
{
    let dir = TempDir::new().expect("tempdir");
    let auth = Arc::new(ToggleOsAuthVerifier::new(false));
    let unsub =
        Arc::new(SlowUnsubscribeExecutor::new(Duration::from_millis(120)));

    let mut cfg = DaemonConfig::for_data_dir(dir.path().to_path_buf())
        .with_file_root_key()
        .with_supervisor_enabled(false)
        .with_os_auth_verifier(auth.clone())
        .with_unsubscribe_executor(unsub.clone());
    cfg.env = DesktopEnv::for_test(DesktopOs::current(), AppChannel::Dev)
        .with_gui_session_probe(Arc::new(StaticGuiProbe(true)));

    let handle = DaemonServer::start(cfg).expect("start daemon");
    seed_account(handle.service(), "acc-1", "me@163.com");
    seed_message(handle.service(), "msg-exp", "acc-1", 401);
    seed_message(handle.service(), "msg-unsub", "acc-1", 402);

    let mut client =
        IpcClient::connect_from_data_dir(handle.endpoint(), dir.path(), "test")
            .expect("ipc client");

    let exp_res = client
        .call_mcp_tool(&tuulik_daemon::IpcMcpCallRequest {
            name: "expunge_messages".to_owned(),
            arguments: json!({ "messageIds": ["msg-exp"] }),
            read_only: false,
        })
        .expect("enqueue expunge")
        .result
        .expect("result");
    let exp_id = exp_res["proposalId"]
        .as_str()
        .expect("proposalId")
        .to_owned();

    // 1. OS auth denied -> Fail-Closed! Proposal stays pending_batch_review, os_auth_denied audited.
    let denied = client
        .resolve_approval_batch(&ResolveApprovalBatchRequest {
            decisions: vec![ApprovalDecisionDto {
                proposal_id: exp_id.clone(),
                approved: true,
                reviewer_note: None,
            }],
        })
        .expect("resolve denied");
    assert_eq!(denied.results[0].status, BatchApprovalResultStatus::Failed);
    assert!(!denied.results[0].os_auth_verified);
    assert_eq!(auth.calls(), 1);
    assert_eq!(
        client
            .list_pending_approvals()
            .expect("pending still kept")
            .len(),
        1
    );

    // 2. OS auth granted -> executes + marks Executed, and replay fails CAS.
    auth.set_allow(true);
    let allowed = client
        .resolve_approval_batch(&ResolveApprovalBatchRequest {
            decisions: vec![ApprovalDecisionDto {
                proposal_id: exp_id.clone(),
                approved: true,
                reviewer_note: Some("verified".to_owned()),
            }],
        })
        .expect("resolve allowed");
    assert_eq!(
        allowed.results[0].status,
        BatchApprovalResultStatus::Executed
    );
    assert!(allowed.results[0].os_auth_verified);

    let replay = client
        .resolve_approval_batch(&ResolveApprovalBatchRequest {
            decisions: vec![ApprovalDecisionDto {
                proposal_id: exp_id,
                approved: true,
                reviewer_note: None,
            }],
        })
        .expect("replay call");
    assert_eq!(replay.results[0].status, BatchApprovalResultStatus::Failed);
    assert_eq!(
        auth.calls(),
        2,
        "replay blocked before invoking OS auth again"
    );

    // 3. MCP high_risk_unsubscribe concurrent approval -> in-flight guard permits only ONE HTTP run.
    let unsub_res = client
        .call_mcp_tool(&tuulik_daemon::IpcMcpCallRequest {
            name: "high_risk_unsubscribe".to_owned(),
            arguments: json!({
                "messageId": "msg-unsub",
                "reason": "spam sender"
            }),
            read_only: false,
        })
        .expect("enqueue unsub")
        .result
        .expect("result");
    let unsub_id = unsub_res["proposalId"]
        .as_str()
        .expect("unsub id")
        .to_owned();

    let ep = handle.endpoint().clone();
    let dpath = dir.path().to_path_buf();
    let mut c1 =
        IpcClient::connect_from_data_dir(&ep, &dpath, "test-1").expect("c1");
    let mut c2 =
        IpcClient::connect_from_data_dir(&ep, &dpath, "test-2").expect("c2");
    let id1 = unsub_id.clone();
    let id2 = unsub_id;

    let t1 = std::thread::spawn(move || {
        c1.resolve_approval_batch(&ResolveApprovalBatchRequest {
            decisions: vec![ApprovalDecisionDto {
                proposal_id: id1,
                approved: true,
                reviewer_note: None,
            }],
        })
        .expect("t1")
    });
    let t2 = std::thread::spawn(move || {
        c2.resolve_approval_batch(&ResolveApprovalBatchRequest {
            decisions: vec![ApprovalDecisionDto {
                proposal_id: id2,
                approved: true,
                reviewer_note: None,
            }],
        })
        .expect("t2")
    });

    let r1 = t1.join().expect("join t1");
    let r2 = t2.join().expect("join t2");
    assert_eq!(
        unsub.calls(),
        1,
        "concurrent resolve must invoke RFC 8058 HTTP unsubscribe at most once"
    );
    let statuses = [r1.results[0].status, r2.results[0].status];
    assert!(statuses.contains(&BatchApprovalResultStatus::Executed));
    assert!(statuses.contains(&BatchApprovalResultStatus::Failed));
    let _ = ApprovalStatus::Executed;

    handle.shutdown();
}

#[test]
fn confirm_cleanup_launch_plan_covers_all_three_platforms() {
    let win = build_confirm_cleanup_launch_plan(
        DesktopOs::Windows,
        std::path::Path::new(r"C:\Program Files\Tuulik\tuulik-daemon.exe"),
        std::path::Path::new(r"C:\Users\dev\AppData\Roaming\tuulik"),
    );
    assert_eq!(
        win.program,
        std::path::PathBuf::from(r"C:\Program Files\Tuulik\tuulik-app.exe")
    );
    assert_eq!(win.creation_flags, Some(WINDOWS_CREATE_NO_WINDOW));
    assert_eq!(win.args, vec!["--confirm-cleanup"]);

    let mac = build_confirm_cleanup_launch_plan(
        DesktopOs::MacOs,
        std::path::Path::new(
            "/Applications/Tuulik.app/Contents/MacOS/tuulik-daemon",
        ),
        std::path::Path::new("/tmp/tuulik-dev"),
    );
    assert_eq!(
        mac.program,
        std::path::PathBuf::from(
            "/Applications/Tuulik.app/Contents/MacOS/tuulik-app"
        )
    );
    assert_eq!(mac.creation_flags, None);
    assert_eq!(mac.args, vec!["--confirm-cleanup"]);

    let linux = build_confirm_cleanup_launch_plan(
        DesktopOs::Linux,
        std::path::Path::new("/usr/local/bin/tuulik-daemon"),
        std::path::Path::new("/tmp/tuulik-dev"),
    );
    assert_eq!(
        linux.program,
        std::path::PathBuf::from("/usr/local/bin/tuulik-app")
    );
    assert_eq!(linux.creation_flags, None);
    assert_eq!(linux.args, vec!["--confirm-cleanup"]);
}

#[test]
fn mcp_category_update_and_delete_immediately_wake_gui_without_os_auth() {
    let dir = TempDir::new().expect("tempdir");
    let verifier = Arc::new(ToggleOsAuthVerifier::new(false));
    let mut cfg = DaemonConfig::for_data_dir(dir.path().to_path_buf())
        .with_file_root_key()
        .with_supervisor_enabled(false)
        .with_os_auth_verifier(verifier.clone());
    cfg.env = DesktopEnv::for_test(DesktopOs::current(), AppChannel::Dev)
        .with_gui_session_probe(Arc::new(StaticGuiProbe(true)));
    let handle = DaemonServer::start(cfg).expect("start daemon");

    let mut client = IpcClient::connect_from_data_dir(
        handle.endpoint(),
        dir.path(),
        "test-cat-mcp",
    )
    .expect("connect");

    // Seed a custom category via direct RPC first.
    let created = client
        .create_category(&tuulik_core::CreateCategoryRequest {
            id: Some("cat-mcp".to_owned()),
            name: "MCP Test".to_owned(),
            description_prompt: "Test".to_owned(),
            default_urgency: Urgency::Digest,
            default_merge: Some(false),
            color_token: Some("#3366ff".to_owned()),
            sort_order: Some(10),
        })
        .expect("create category");
    assert_eq!(created.id, "cat-mcp");

    // Attach active GUI subscriber.
    let mut rx = handle.approval_scheduler().event_bus().subscribe_gui();

    // Calling MCP update_category must enqueue L3 proposal AND publish immediate urgent wake.
    let upd_res = client
        .call_mcp_tool(&tuulik_daemon::IpcMcpCallRequest {
            name: "update_category".to_owned(),
            arguments: json!({
                "categoryId": "cat-mcp",
                "name": "MCP Updated"
            }),
            read_only: false,
        })
        .expect("mcp update_category");
    assert!(upd_res.ok, "unexpected error: {:?}", upd_res.error);
    let upd_val = upd_res.result.expect("result");
    assert_eq!(upd_val["status"], "urgentReviewPrompted");
    let upd_id = upd_val["proposalId"]
        .as_str()
        .expect("proposalId")
        .to_owned();

    let evt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt")
        .block_on(rx.recv())
        .expect("urgent event");
    assert!(matches!(
        evt,
        DaemonEvent::ApprovalReviewRequested {
            trigger: ApprovalReviewTrigger::UrgentInteractive,
            urgent: true,
            ..
        }
    ));

    // Approving UpdateCategory must succeed even when ToggleOsAuthVerifier refuses OS auth!
    let batch = client
        .resolve_approval_batch(&ResolveApprovalBatchRequest {
            decisions: vec![ApprovalDecisionDto {
                proposal_id: upd_id,
                approved: true,
                reviewer_note: None,
            }],
        })
        .expect("resolve update");
    assert_eq!(batch.results[0].status, BatchApprovalResultStatus::Executed);
    assert_eq!(
        verifier.calls(),
        0,
        "category approval must not invoke OS auth"
    );

    // Verify category updated, then MCP delete_category also wakes & resolves without OS auth.
    let del_res = client
        .call_mcp_tool(&tuulik_daemon::IpcMcpCallRequest {
            name: "delete_category".to_owned(),
            arguments: json!({
                "categoryId": "cat-mcp",
                "fallbackCategoryId": "work"
            }),
            read_only: false,
        })
        .expect("mcp delete_category");
    assert!(del_res.ok, "unexpected error: {:?}", del_res.error);
    let del_val = del_res.result.expect("del result");
    assert_eq!(del_val["status"], "urgentReviewPrompted");
    let del_id = del_val["proposalId"]
        .as_str()
        .expect("del proposalId")
        .to_owned();

    let batch_del = client
        .resolve_approval_batch(&ResolveApprovalBatchRequest {
            decisions: vec![ApprovalDecisionDto {
                proposal_id: del_id,
                approved: true,
                reviewer_note: None,
            }],
        })
        .expect("resolve delete");
    assert_eq!(
        batch_del.results[0].status,
        BatchApprovalResultStatus::Executed
    );
    assert_eq!(
        verifier.calls(),
        0,
        "category delete must not invoke OS auth"
    );

    handle.shutdown();
}
