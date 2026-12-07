use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::Utc;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::{Notify, watch};
use tuulik_ai::{CategoryPromptSpec, L2PromptInput, build_l2_prompt};
use tuulik_core::{
    AuthMode, BatchedApprovalPolicy, CREDENTIALS_FILE_NAME, CoreError,
    CreateAccountRequest, LazyCredentialStore, MessageUnsubscribeInfo,
    MutationAction, MutationQueueItem, MutationStatus, NewAccount,
    NewMessageRecord, OsAuthChallenge, OsAuthVerifier, PlatformAdapters,
    RichAnalysisRecord, ServiceRuntimeInfo, Storage, SyncStatus, TriageSource,
    TuulikService, UnsubscribeMethod, UnsubscribeSenderResponseDto,
    UnsubscribeStatus, Urgency, compute_subject_fingerprint,
};
use tuulik_daemon::distill_scheduler::{
    DistillSchedulerConfig, DistillSchedulerHandle, DistillationClock,
    IdleWindowProbe, spawn_distill_scheduler_loop,
};
use tuulik_daemon::ipc::UnsubscribeExecutor;
use tuulik_daemon::outbox_worker::{
    BoxMutationFuture, LiveImapMutationExecutor, OutboxWorker,
    RemoteMutationExecutor, spawn_outbox_worker_loop,
};
use tuulik_daemon::platform::auth::{
    DesktopOsAuthVerifier, OsAuthCommandPlan, OsAuthCommandRunner,
};
use tuulik_daemon::platform::keystore::{FileRootKeyStore, ROOT_KEY_FILE_NAME};
use tuulik_daemon::platform::{DesktopEnv, DesktopOs};
use tuulik_daemon::sync_runner::{
    BoxImapStreamFuture, ImapStreamConnector, LiveImapSyncExecutor,
};
use tuulik_daemon::{AsyncImapStream, DaemonConfig, DaemonServer, IpcClient};
use tuulik_mail::ProviderRegistry;

const DAY_SECS: i64 = 86_400;

#[derive(Debug)]
struct StubAuthRunner {
    outcome: Result<bool, &'static str>,
    calls: AtomicUsize,
}

impl StubAuthRunner {
    const fn allow() -> Self {
        Self {
            outcome: Ok(true),
            calls: AtomicUsize::new(0),
        }
    }

    const fn deny() -> Self {
        Self {
            outcome: Ok(false),
            calls: AtomicUsize::new(0),
        }
    }

    const fn error() -> Self {
        Self {
            outcome: Err("auth prompt timed out"),
            calls: AtomicUsize::new(0),
        }
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::Acquire)
    }
}

impl OsAuthCommandRunner for StubAuthRunner {
    fn execute(&self, _plan: &OsAuthCommandPlan) -> Result<bool, CoreError> {
        self.calls.fetch_add(1, Ordering::AcqRel);
        match self.outcome {
            Ok(val) => Ok(val),
            Err(msg) => Err(CoreError::Adapter(msg.to_owned())),
        }
    }
}

#[derive(Debug)]
struct FixedClock(i64);

impl DistillationClock for FixedClock {
    fn now_unix_secs(&self) -> i64 {
        self.0
    }
}

#[derive(Debug)]
struct ToggleIdleProbe(AtomicBool);

impl IdleWindowProbe for ToggleIdleProbe {
    fn is_idle(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[derive(Debug)]
struct MockOsAuthVerifier {
    allow: bool,
    calls: AtomicUsize,
}

impl MockOsAuthVerifier {
    const fn allow() -> Self {
        Self {
            allow: true,
            calls: AtomicUsize::new(0),
        }
    }
}

impl OsAuthVerifier for MockOsAuthVerifier {
    fn verify(&self, _challenge: &OsAuthChallenge) -> Result<bool, CoreError> {
        self.calls.fetch_add(1, Ordering::AcqRel);
        Ok(self.allow)
    }
}

#[derive(Debug)]
struct MockUnsubscribeExecutor {
    calls: Mutex<Vec<String>>,
}

impl MockUnsubscribeExecutor {
    const fn new() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
        }
    }

    fn recorded_targets(&self) -> Vec<String> {
        self.calls.lock().expect("unsub calls").clone()
    }
}

impl UnsubscribeExecutor for MockUnsubscribeExecutor {
    fn unsubscribe(
        &self,
        info: &MessageUnsubscribeInfo,
    ) -> UnsubscribeSenderResponseDto {
        self.calls
            .lock()
            .expect("unsub calls")
            .push(info.message_id.clone());
        UnsubscribeSenderResponseDto {
            status: UnsubscribeStatus::Unsubscribed,
            method: UnsubscribeMethod::Rfc8058OneClick,
            target: Some("https://unsub.public.example/one-click".to_owned()),
            message: "RFC 8058 One-Click unsubscribe succeeded (HTTP 200)"
                .to_owned(),
        }
    }
}

#[derive(Debug)]
struct AccountSelectiveMutationExecutor {
    executed_ids: Mutex<Vec<String>>,
    fail_account: &'static str,
}

impl AccountSelectiveMutationExecutor {
    const fn new(fail_account: &'static str) -> Self {
        Self {
            executed_ids: Mutex::new(Vec::new()),
            fail_account,
        }
    }

    fn executed(&self) -> Vec<String> {
        self.executed_ids.lock().expect("exec ids").clone()
    }
}

impl RemoteMutationExecutor for AccountSelectiveMutationExecutor {
    fn execute<'a>(
        &'a self,
        _service: &'a Arc<TuulikService>,
        item: &'a MutationQueueItem,
    ) -> BoxMutationFuture<'a> {
        let mut guard = self.executed_ids.lock().expect("exec ids");
        guard.push(item.id.clone());
        drop(guard);
        let should_fail = item.account_id == self.fail_account;
        let err =
            format!("simulated transient failure for {}", item.account_id);
        Box::pin(async move { if should_fail { Err(err) } else { Ok(()) } })
    }
}

fn seed_account(svc: &TuulikService, id: &str, email: &str, now: i64) {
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
        created_at: now,
    })
    .expect("seed account");
}

#[allow(
    clippy::too_many_arguments,
    reason = "integration test message/analysis fixture helper"
)]
fn seed_analyzed_msg(
    svc: &TuulikService,
    id: &str,
    account_id: &str,
    uid: i64,
    from_email: &str,
    subject: &str,
    category_id: &str,
    urgency: Urgency,
    source: TriageSource,
    is_starred: bool,
    created_at: i64,
) {
    let domain = from_email.split_once('@').map_or("example.com", |(_, d)| d);
    svc.upsert_message_record(&NewMessageRecord {
        id: id.to_owned(),
        account_id: account_id.to_owned(),
        remote_uid: uid,
        thread_id: format!("thr-{id}"),
        rfc_message_id: None,
        reply_to_email: None,
        in_reply_to: None,
        references_header: None,
        from_name: None,
        from_email: from_email.to_owned(),
        from_domain: domain.to_owned(),
        to_emails: vec!["me@163.com".to_owned()],
        cc_emails: Vec::new(),
        subject: subject.to_owned(),
        snippet: subject.to_owned(),
        body_text: format!("Body for {subject}"),
        body_html: None,
        attachments: Vec::new(),
        list_id: None,
        list_unsubscribe: None,
        list_unsub_post: None,
        folder_role: None,
        remote_msg_id: None,
        body_truncated: false,
        category_id: category_id.to_owned(),
        urgency,
        triage_source: source,
        is_read: false,
        is_starred,
        received_at: created_at,
    })
    .expect("upsert message");

    svc.record_analysis_entry(&RichAnalysisRecord {
        id: format!("ar-{id}"),
        message_id: id.to_owned(),
        account_id: account_id.to_owned(),
        from_email: from_email.to_owned(),
        from_domain: domain.to_owned(),
        list_id: None,
        subject_fingerprint: compute_subject_fingerprint(subject),
        source,
        rule_id: None,
        model_id: (source == TriageSource::L2Llm)
            .then(|| "gpt-4o-mini".to_owned()),
        predicted_category: category_id.to_owned(),
        predicted_urgency: urgency,
        confidence: 0.96,
        was_corrected: false,
        corrected_category: None,
        corrected_urgency: None,
        latency_ms: 120,
        prompt_tokens: if source == TriageSource::L2Llm {
            600
        } else {
            0
        },
        completion_tokens: if source == TriageSource::L2Llm {
            100
        } else {
            0
        },
        opened_at: None,
        cleaned_at: None,
        created_at,
    })
    .expect("record analysis");
}

#[test]
fn desktop_os_auth_verifier_with_mock_runner_enforces_gui_and_fail_closed() {
    let challenge = OsAuthChallenge {
        title: "Expunge".to_owned(),
        reason: "Permanent delete".to_owned(),
        affected_count: 2,
    };

    let gui_linux = DesktopEnv {
        os: DesktopOs::Linux,
        channel: tuulik_daemon::platform::AppChannel::compiled(),
        home: None,
        xdg_config_home: None,
        appdata: None,
        display: Some(":0".to_owned()),
        wayland_display: None,
        username: Some("alex".to_owned()),
    };
    let allow_runner = Arc::new(StubAuthRunner::allow());
    let verifier_allow = DesktopOsAuthVerifier::with_runner(
        gui_linux.clone(),
        allow_runner.clone(),
    );
    assert!(verifier_allow.verify(&challenge).expect("allow"));
    assert_eq!(allow_runner.call_count(), 1);

    let deny_runner = Arc::new(StubAuthRunner::deny());
    let verifier_deny = DesktopOsAuthVerifier::with_runner(
        gui_linux.clone(),
        deny_runner.clone(),
    );
    assert!(!verifier_deny.verify(&challenge).expect("deny"));
    assert_eq!(deny_runner.call_count(), 1);

    let err_runner = Arc::new(StubAuthRunner::error());
    let verifier_err =
        DesktopOsAuthVerifier::with_runner(gui_linux, err_runner.clone());
    assert!(verifier_err.verify(&challenge).is_err());
    assert_eq!(err_runner.call_count(), 1);

    // Headless session fails closed immediately WITHOUT invoking runner.
    let headless = DesktopEnv {
        os: DesktopOs::Linux,
        channel: tuulik_daemon::platform::AppChannel::compiled(),
        home: None,
        xdg_config_home: None,
        appdata: None,
        display: None,
        wayland_display: None,
        username: None,
    };
    let never_called = Arc::new(StubAuthRunner::allow());
    let verifier_headless =
        DesktopOsAuthVerifier::with_runner(headless, never_called.clone());
    assert!(
        !verifier_headless
            .verify(&challenge)
            .expect("headless closed")
    );
    assert_eq!(never_called.call_count(), 0);
}

#[tokio::test]
async fn distill_scheduler_respects_idle_window_tiers_and_graceful_shutdown() {
    let svc = TuulikService::new_in_memory()
        .expect("service")
        .into_shared();
    let now = 1_780_000_000_i64;
    let probe = Arc::new(ToggleIdleProbe(AtomicBool::new(false)));
    let clock = Arc::new(FixedClock(now));
    let handle = DistillSchedulerHandle::with_dependencies(
        svc.clone(),
        clock,
        probe.clone(),
        DistillSchedulerConfig::default(),
    );

    // Non-idle skips all ticks.
    assert!(handle.tick_once().is_empty());

    // Switching idle -> true runs overdue Daily, Weekly, and Monthly tiers.
    probe.0.store(true, Ordering::Release);
    let ran = handle.tick_once();
    assert_eq!(ran.len(), 3);

    // Subsequent immediate tick with identical clock skips already-satisfied
    // tiers.
    assert!(handle.tick_once().is_empty());

    // Background loop obeys watch::Receiver graceful shutdown promptly.
    let (tx, rx) = watch::channel(false);
    let join = spawn_distill_scheduler_loop(handle, Duration::from_mins(1), rx);
    let _ = tx.send(true);
    tokio::time::timeout(Duration::from_secs(2), join)
        .await
        .expect("scheduler loop exits promptly")
        .expect("join ok");
}

#[tokio::test]
async fn outbox_worker_recovery_per_account_isolation_fifo_and_shutdown() {
    let svc = TuulikService::new_in_memory()
        .expect("service")
        .into_shared();
    let now = Utc::now().timestamp();
    seed_account(&svc, "acc-a", "a@163.com", now);
    seed_account(&svc, "acc-b", "b@qq.com", now);

    // Enqueue 2 sequential items for `acc-a` (which will fail/backoff) and 1
    // item for `acc-b` (which must still succeed independently!).
    let m_a1 = svc
        .enqueue_mutation_idempotent(
            "k-a1",
            "acc-a",
            "INBOX",
            MutationAction::Archive,
            &["m1".to_owned()],
            &[11],
            None,
        )
        .expect("enqueue a1")
        .expect("id a1");
    let m_a2 = svc
        .enqueue_mutation_idempotent(
            "k-a2",
            "acc-a",
            "INBOX",
            MutationAction::Trash,
            &["m2".to_owned()],
            &[12],
            None,
        )
        .expect("enqueue a2")
        .expect("id a2");
    let m_b1 = svc
        .enqueue_mutation_idempotent(
            "k-b1",
            "acc-b",
            "INBOX",
            MutationAction::Archive,
            &["m3".to_owned()],
            &[21],
            None,
        )
        .expect("enqueue b1")
        .expect("id b1");

    // Simulate crash on `m_a1`: claim -> `in_flight` -> `recover_on_start`.
    let claimed = svc
        .claim_next_due_mutation_for_account("acc-a")
        .expect("claim")
        .expect("row");
    assert_eq!(claimed.id, m_a1);

    let executor = Arc::new(AccountSelectiveMutationExecutor::new("acc-a"));
    let worker = Arc::new(OutboxWorker::new(svc.clone(), executor.clone()));
    assert_eq!(worker.recover_on_start().expect("recover"), 1);

    let processed = worker.process_due_once().await;
    assert_eq!(processed, 2); // 1 per account (strict FIFO kept m_a2 waiting behind m_a1!)
    let exec_ids = executor.executed();
    assert!(exec_ids.contains(&m_a1));
    assert!(exec_ids.contains(&m_b1));
    assert!(
        !exec_ids.contains(&m_a2),
        "FIFO must hold second acc-a mutation"
    );

    let muts_b = svc.list_mutations(Some("acc-b")).expect("muts b");
    assert_eq!(muts_b[0].status, MutationStatus::Completed);
    let muts_a = svc.list_mutations(Some("acc-a")).expect("muts a");
    let row_a1 = muts_a.iter().find(|r| r.id == m_a1).expect("row a1");
    assert_eq!(row_a1.status, MutationStatus::Pending);
    assert_eq!(row_a1.retry_count, 1);

    // Shutdown test for background loop.
    let (tx, rx) = watch::channel(false);
    let join = spawn_outbox_worker_loop(worker, Duration::from_mins(1), rx);
    let _ = tx.send(true);
    tokio::time::timeout(Duration::from_secs(2), join)
        .await
        .expect("outbox loop exits promptly")
        .expect("join ok");
}

#[test]
fn phase3b_4a_all_nine_camelcase_ipc_contracts_and_l2_profile_injection() {
    let dir = TempDir::new().expect("tempdir");
    let auth = Arc::new(MockOsAuthVerifier::allow());
    let unsub = Arc::new(MockUnsubscribeExecutor::new());

    let server = DaemonServer::start(
        DaemonConfig::for_data_dir(dir.path().to_path_buf())
            .with_file_root_key()
            .with_supervisor_enabled(false)
            .with_os_auth_verifier(auth.clone())
            .with_unsubscribe_executor(unsub.clone()),
    )
    .expect("start daemon server");

    let now = Utc::now().timestamp();
    let svc = server.service();
    seed_account(svc, "acc-ipc", "ipc@163.com", now - 20 * DAY_SECS);

    // Seed 32 consistent newsletter messages + 1 work message so:
    // - get_analysis_stats shows real numbers
    // - run_distillation(daily) creates safe L0 rule + rollback succeeds
    // - run_distillation(monthly) crosses cold-start (>= 30) and writes
    //   user_profile_prompts <= 500 tokens that injects into tuulik_ai prompt
    // - cleanup plan/execute/resolve_approval_batch + unsubscribe_sender work
    for i in 0..32 {
        let mid = format!("ipc-news-{i}");
        seed_analyzed_msg(
            svc,
            &mid,
            "acc-ipc",
            100 + i,
            "digest@dailynews.example",
            &format!("Morning Issue #{i}"),
            "newsletter",
            Urgency::Silent,
            if i < 2 {
                TriageSource::L0Rule
            } else {
                TriageSource::L2Llm
            },
            i == 0, // one starred
            now - i * 600,
        );
    }
    svc.set_message_list_headers(
        "ipc-news-1",
        Some("dailynews.example"),
        Some("<https://unsub.public.example/one-click>"),
        Some("List-Unsubscribe=One-Click"),
    )
    .expect("set list headers");
    svc.set_message_folder_role("ipc-news-2", "trash")
        .expect("trash role");
    svc.set_message_folder_role("ipc-news-3", "trash")
        .expect("trash role");

    let mut client = IpcClient::connect_from_data_dir(
        server.endpoint(),
        server.data_dir(),
        "phase3b-4a-test",
    )
    .expect("connect ipc");

    // 1. record_message_behavior (camelCase JSON)
    let beh_raw = client
        .call_raw(
            "record_message_behavior",
            json!({ "messageId": "ipc-news-1", "action": "opened" }),
        )
        .expect("record_message_behavior rpc");
    assert!(beh_raw.ok);
    assert_eq!(beh_raw.result.expect("res")["recorded"], json!(true));

    // 2. get_analysis_stats (Null default=30d and { windowDays: 7 })
    let stats_default = client
        .call_raw("get_analysis_stats", Value::Null)
        .expect("get_analysis_stats null")
        .result
        .expect("res");
    assert_eq!(stats_default["windowDays"], json!(30));
    assert_eq!(stats_default["totalAnalyzed"], json!(32));
    assert_eq!(stats_default["l0RuleHits"], json!(2));
    assert_eq!(stats_default["l2LlmCalls"], json!(30));
    assert!(stats_default["l0HitRate"].is_f64());
    assert!(
        stats_default["estimatedTokensSaved"]
            .as_u64()
            .expect("saved")
            > 0
    );
    assert_eq!(stats_default["totalPromptTokens"], json!(18_000));
    assert_eq!(stats_default["totalCompletionTokens"], json!(3_000));
    assert!(stats_default["avgLatencyMs"].is_f64());

    let stats_7d = client
        .call_raw("get_analysis_stats", json!({ "windowDays": 7 }))
        .expect("get_analysis_stats 7d")
        .result
        .expect("res");
    assert_eq!(stats_7d["windowDays"], json!(7));

    // 3. list_distillation_runs (empty initially, Value::Null supported)
    let runs_empty = client
        .call_raw("list_distillation_runs", Value::Null)
        .expect("list runs")
        .result
        .expect("res");
    assert_eq!(runs_empty["runs"], json!([]));
    assert!(runs_empty["activeProfile"].is_null());

    // 4 & 5. run_distillation(daily) + rollback_distillation_run
    let daily = client
        .call_raw("run_distillation", json!({ "tier": "daily" }))
        .expect("run daily")
        .result
        .expect("res");
    let daily_id = daily["id"].as_str().expect("run id").to_owned();
    assert_eq!(daily["tier"], json!("daily"));
    assert_eq!(daily["status"], json!("completed"));
    assert_eq!(daily["rollbackAvailable"], json!(true));
    assert_eq!(daily["rulesCreated"], json!(1));

    let rb = client
        .call_raw("rollback_distillation_run", json!({ "runId": daily_id }))
        .expect("rollback")
        .result
        .expect("res");
    assert_eq!(rb["rolledBack"], json!(true));
    assert_eq!(rb["restoredRulesCount"], json!(1));

    // Monthly distillation generates profile <= 500 tokens & auto-injects into
    // L2 prompt assembly (`tuulik_ai::build_l2_prompt`).
    let monthly = client
        .call_raw("run_distillation", json!({ "tier": "monthly" }))
        .expect("run monthly")
        .result
        .expect("res");
    assert_eq!(monthly["tier"], json!("monthly"));

    let runs_after = client
        .call_raw("list_distillation_runs", json!({ "limit": 5 }))
        .expect("list runs after")
        .result
        .expect("res");
    let active_profile = &runs_after["activeProfile"];
    assert!(!active_profile.is_null());
    let token_count =
        active_profile["tokenCount"].as_u64().expect("tokenCount");
    assert!(token_count > 0 && token_count <= 500);
    let pref = svc.get_active_preference_prompt().expect("pref");
    let l2_prompt = build_l2_prompt(&L2PromptInput {
        categories: vec![CategoryPromptSpec {
            id: "newsletter".to_owned(),
            name: "Newsletters".to_owned(),
            description_prompt: "Subscribed digests".to_owned(),
            default_urgency: Urgency::Silent,
        }],
        global_preference_prompt: pref,
        correction_memories: Vec::new(),
        from_email: "digest@dailynews.example".to_owned(),
        from_domain: "dailynews.example".to_owned(),
        subject: "Morning Issue #99".to_owned(),
        body_text: "Articles today".to_owned(),
        max_few_shot: 3,
        token_budget: 4_000,
    });
    let combined_prompt = format!(
        "{}\n{}",
        l2_prompt.system_instruction, l2_prompt.user_message
    );
    assert!(
        combined_prompt.contains("Monthly Mail Preference Profile:"),
        "monthly user_profile_prompts must be auto-injected into L2 prompt"
    );

    // 6. plan_cleanup (read-only Trash -> expunge warning)
    let plan = client
        .call_raw(
            "plan_cleanup",
            json!({
                "scope": "trash",
                "action": "expunge"
            }),
        )
        .expect("plan_cleanup")
        .result
        .expect("res");
    assert_eq!(plan["candidateCount"], json!(2));
    assert_eq!(plan["eligibleCount"], json!(2));
    assert_eq!(plan["requiresApprovalQueue"], json!(true));
    assert!(plan["warning"].is_string());

    // 7. execute_cleanup(expunge, urgentInteractive=true) -> ALWAYS queues
    let exec = client
        .call_raw(
            "execute_cleanup",
            json!({
                "action": "expunge",
                "messageIds": ["ipc-news-2", "ipc-news-3"],
                "reason": "empty trash",
                "urgentInteractive": true
            }),
        )
        .expect("execute_cleanup")
        .result
        .expect("res");
    assert_eq!(exec["status"], json!("queuedForReview"));
    assert_eq!(exec["affectedCount"], json!(0));
    let proposal_id = exec["queuedProposalId"]
        .as_str()
        .expect("queuedProposalId")
        .to_owned();

    // 8. resolve_approval_batch -> calls MockOsAuthVerifier & executes expunge
    let resolved = client
        .call_raw(
            "resolve_approval_batch",
            json!({
                "decisions": [{
                    "proposalId": proposal_id,
                    "approved": true,
                    "reviewerNote": "verified in IPC test"
                }]
            }),
        )
        .expect("resolve_approval_batch")
        .result
        .expect("res");
    assert_eq!(resolved["results"][0]["status"], json!("executed"));
    assert_eq!(resolved["results"][0]["osAuthVerified"], json!(true));
    assert_eq!(auth.calls.load(Ordering::Acquire), 1);

    // 9. unsubscribe_sender -> calls MockUnsubscribeExecutor & logs audit_logs
    let audits_before = svc.count_audit_logs().expect("audits before");
    let unsub_res = client
        .call_raw("unsubscribe_sender", json!({ "messageId": "ipc-news-1" }))
        .expect("unsubscribe_sender")
        .result
        .expect("res");
    assert_eq!(unsub_res["status"], json!("unsubscribed"));
    assert_eq!(unsub_res["method"], json!("rfc8058OneClick"));
    assert_eq!(unsub.recorded_targets(), vec!["ipc-news-1".to_owned()]);
    assert!(svc.count_audit_logs().expect("audits after") > audits_before);

    server.shutdown();
}

#[derive(Debug)]
struct LoopbackTcpConnector(SocketAddr);

impl ImapStreamConnector for LoopbackTcpConnector {
    fn connect<'a>(
        &'a self,
        _host: &'a str,
        _port: u16,
    ) -> BoxImapStreamFuture<'a> {
        let addr = self.0;
        Box::pin(async move {
            let stream = tokio::net::TcpStream::connect(addr).await?;
            let boxed: Box<dyn AsyncImapStream> = Box::new(stream);
            Ok(tuulik_mail::ConnectedImapStream::plain(boxed))
        })
    }
}

#[tokio::test]
async fn live_imap_outbox_selects_true_source_folder_tracks_copyuid_and_fails_closed()
 {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let recorded_cmds: Arc<Mutex<Vec<String>>> =
        Arc::new(Mutex::new(Vec::new()));
    let cmds_bg = Arc::clone(&recorded_cmds);

    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let cmds_conn = Arc::clone(&cmds_bg);
            tokio::spawn(async move {
                let mut reader = BufReader::new(stream);
                let _ = reader
                    .get_mut()
                    .write_all(
                        b"* OK [CAPABILITY IMAP4rev1 AUTH=PLAIN MOVE UIDPLUS] ready\r\n",
                    )
                    .await;
                let mut line = String::new();
                loop {
                    line.clear();
                    let Ok(n) = reader.read_line(&mut line).await else {
                        break;
                    };
                    if n == 0 {
                        break;
                    }
                    let trimmed = line.trim();
                    let Some((tag, rest)) = trimmed.split_once(' ') else {
                        continue;
                    };
                    cmds_conn.lock().expect("cmds mutex").push(rest.to_owned());
                    let upper = rest.to_ascii_uppercase();
                    if upper == "CAPABILITY" {
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!(
                                    "* CAPABILITY IMAP4rev1 AUTH=PLAIN MOVE UIDPLUS\r\n{tag} OK\r\n"
                                )
                                .as_bytes(),
                            )
                            .await;
                    } else if upper.starts_with("LIST ") {
                        let resp = format!(
                            "* LIST (\\Archive) \"/\" \"Archive\"\r\n\
                             * LIST (\\Trash) \"/\" \"Trash\"\r\n\
                             {tag} OK LIST done\r\n"
                        );
                        let _ =
                            reader.get_mut().write_all(resp.as_bytes()).await;
                    } else if upper.starts_with("UID MOVE ") {
                        let resp = format!(
                            "* OK [COPYUID 888 10 500] Moved\r\n{tag} OK Done\r\n"
                        );
                        let _ =
                            reader.get_mut().write_all(resp.as_bytes()).await;
                    } else if upper == "LOGOUT" {
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!("* BYE\r\n{tag} OK\r\n").as_bytes(),
                            )
                            .await;
                        break;
                    } else {
                        let _ = reader
                            .get_mut()
                            .write_all(format!("{tag} OK\r\n").as_bytes())
                            .await;
                    }
                }
            });
        }
    });

    let dir = TempDir::new().expect("tempdir");
    let storage = Storage::open(&dir.path().join("live.db")).expect("db");
    let key_store =
        Arc::new(FileRootKeyStore::new(dir.path().join(ROOT_KEY_FILE_NAME)));
    let cred_store = Arc::new(LazyCredentialStore::new(
        dir.path().join(CREDENTIALS_FILE_NAME),
        "tuulik:test-live-outbox",
        key_store,
    ));
    let svc = TuulikService::new(
        storage,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .with_credential_store(cred_store)
    .into_shared();

    let now = Utc::now().timestamp();
    let detected = ProviderRegistry::detect_provider_dto("live@163.com")
        .expect("detect 163");
    let acc = svc
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "live@163.com".to_owned(),
                display_name: "Live".to_owned(),
                provider_id: Some("netease_163".to_owned()),
                auth_mode: AuthMode::AppPassword,
                imap_host: Some("127.0.0.1".to_owned()),
                imap_port: Some(addr.port()),
                smtp_host: None,
                smtp_port: None,
                secret: "app-pw".to_owned(),
            },
            &detected,
        )
        .expect("create account");

    svc.upsert_message_record(&NewMessageRecord {
        id: "msg-move-1".to_owned(),
        account_id: acc.id.clone(),
        remote_uid: 10,
        thread_id: "thr-10".to_owned(),
        rfc_message_id: None,
        reply_to_email: None,
        in_reply_to: None,
        references_header: None,
        from_name: None,
        from_email: "ads@spam.example".to_owned(),
        from_domain: "spam.example".to_owned(),
        to_emails: vec!["live@163.com".to_owned()],
        cc_emails: Vec::new(),
        subject: "Deal".to_owned(),
        snippet: "Deal".to_owned(),
        body_text: "Deal".to_owned(),
        body_html: None,
        attachments: Vec::new(),
        list_id: None,
        list_unsubscribe: None,
        list_unsub_post: None,
        folder_role: None,
        remote_msg_id: None,
        body_truncated: false,
        category_id: "promo".to_owned(),
        urgency: Urgency::Silent,
        triage_source: TriageSource::Fallback,
        is_read: true,
        is_starred: false,
        received_at: now - 120,
    })
    .expect("seed msg");
    svc.set_message_remote_location("msg-move-1", "Archive", Some(10), true)
        .expect("set Archive source");

    let sync_exec = Arc::new(
        LiveImapSyncExecutor::new()
            .with_connector(Arc::new(LoopbackTcpConnector(addr))),
    );
    let imap_exec: Arc<dyn RemoteMutationExecutor> =
        Arc::new(LiveImapMutationExecutor::new(sync_exec));
    let worker = OutboxWorker::new(Arc::clone(&svc), Arc::clone(&imap_exec));

    // 1. `Trash` mutation sourced from `Archive` MUST SELECT `Archive` (not
    // INBOX), issue `UID MOVE 10 "Trash"`, and persist COPYUID `10 -> 500`.
    let m_trash = svc
        .enqueue_mutation_idempotent(
            "k-live-trash",
            &acc.id,
            "Archive",
            MutationAction::Trash,
            &["msg-move-1".to_owned()],
            &[10],
            None,
        )
        .expect("enqueue")
        .expect("id");
    assert_eq!(worker.process_due_once().await, 1);
    let rows1 = svc.list_mutations(Some(&acc.id)).expect("muts");
    assert_eq!(rows1[0].id, m_trash);
    assert_eq!(rows1[0].status, MutationStatus::Completed);
    assert_eq!(
        svc.get_message_remote_location("msg-move-1")
            .expect("loc")
            .expect("some"),
        ("Trash".to_owned(), 500, true)
    );
    {
        let log = recorded_cmds.lock().expect("cmds").clone();
        assert!(log.iter().any(|c| c == "SELECT \"Archive\""));
        assert!(!log.iter().any(|c| c == "SELECT \"INBOX\""));
        assert!(log.iter().any(|c| c == "UID MOVE 10 \"Trash\""));
        recorded_cmds.lock().expect("cmds").clear();
    }

    // 2. Subsequent `Expunge` sourced from `Trash` MUST SELECT `Trash` and
    // expunge Trash UID 500 (never INBOX UID 10).
    let m_exp = svc
        .enqueue_mutation_idempotent(
            "k-live-exp",
            &acc.id,
            "Trash",
            MutationAction::Expunge,
            &["msg-move-1".to_owned()],
            &[500],
            None,
        )
        .expect("enqueue expunge")
        .expect("id");
    assert_eq!(worker.process_due_once().await, 1);
    let rows2 = svc.list_mutations(Some(&acc.id)).expect("muts");
    let exp_row = rows2.iter().find(|r| r.id == m_exp).expect("exp row");
    assert_eq!(exp_row.status, MutationStatus::Completed);
    {
        let log = recorded_cmds.lock().expect("cmds").clone();
        assert!(log.iter().any(|c| c == "SELECT \"Trash\""));
        assert!(
            log.iter()
                .any(|c| c == "UID STORE 500 +FLAGS.SILENT (\\Deleted)")
        );
        assert!(log.iter().any(|c| c == "UID EXPUNGE 500"));
        recorded_cmds.lock().expect("cmds").clear();
    }

    // 3. Fail-Closed directly against executor when `source_folder` is empty or
    // `remote_uids` lacks valid UIDs (zero or empty): ZERO IMAP commands sent!
    let bad_empty_folder = MutationQueueItem {
        id: "mut-bad-folder".to_owned(),
        idempotency_key: "k-bad-1".to_owned(),
        account_id: acc.id,
        source_folder: "   ".to_owned(),
        target_folder: None,
        action: MutationAction::Expunge,
        message_ids: vec!["msg-move-1".to_owned()],
        remote_uids: vec![500],
        status: MutationStatus::InFlight,
        retry_count: 0,
        max_retries: 5,
        next_attempt_at: now,
        last_error: None,
        audit_id: None,
        created_at: now,
        updated_at: now,
        completed_at: None,
    };
    let err1 = imap_exec
        .execute(&svc, &bad_empty_folder)
        .await
        .expect_err("empty source_folder must fail closed");
    assert!(err1.contains("fail-closed"));

    let bad_zero_uid = MutationQueueItem {
        source_folder: "Trash".to_owned(),
        remote_uids: vec![0],
        ..bad_empty_folder
    };
    let err2 = imap_exec
        .execute(&svc, &bad_zero_uid)
        .await
        .expect_err("zero remote_uid must fail closed");
    assert!(err2.contains("fail-closed"));

    assert!(
        recorded_cmds.lock().expect("cmds").is_empty(),
        "fail-closed mutations must send zero IMAP wire commands"
    );
}

#[tokio::test]
async fn outbox_worker_executes_accounts_concurrently_without_head_of_line_blocking()
 {
    #[derive(Debug)]
    struct BarrierExecutor {
        release_slow: Arc<Notify>,
        completion_order: Arc<Mutex<Vec<String>>>,
    }

    impl RemoteMutationExecutor for BarrierExecutor {
        fn execute<'a>(
            &'a self,
            _service: &'a Arc<TuulikService>,
            item: &'a MutationQueueItem,
        ) -> BoxMutationFuture<'a> {
            let acct = item.account_id.clone();
            let release = Arc::clone(&self.release_slow);
            let order = Arc::clone(&self.completion_order);
            Box::pin(async move {
                if acct == "acc-a-slow" {
                    release.notified().await;
                }
                order.lock().expect("order mutex").push(acct.clone());
                if acct == "acc-b-fast" {
                    release.notify_one();
                }
                Ok(())
            })
        }
    }

    let svc = TuulikService::new_in_memory()
        .expect("service")
        .into_shared();
    let now = Utc::now().timestamp();
    seed_account(&svc, "acc-a-slow", "slow@163.com", now);
    seed_account(&svc, "acc-b-fast", "fast@qq.com", now);

    svc.enqueue_mutation_idempotent(
        "k-slow",
        "acc-a-slow",
        "INBOX",
        MutationAction::Archive,
        &["m-slow".to_owned()],
        &[1],
        None,
    )
    .expect("enqueue slow");
    svc.enqueue_mutation_idempotent(
        "k-fast",
        "acc-b-fast",
        "INBOX",
        MutationAction::Archive,
        &["m-fast".to_owned()],
        &[2],
        None,
    )
    .expect("enqueue fast");

    let order = Arc::new(Mutex::new(Vec::new()));
    let exec = Arc::new(BarrierExecutor {
        release_slow: Arc::new(Notify::new()),
        completion_order: Arc::clone(&order),
    });
    let worker = OutboxWorker::new(svc, exec);

    // If accounts ran serially (`acc-a-slow` alphabetically before `acc-b-fast`),
    // `process_due_once` would deadlock forever waiting for `acc-b-fast` to run!
    let processed =
        tokio::time::timeout(Duration::from_secs(2), worker.process_due_once())
            .await
            .expect("concurrent execution must avoid head-of-line deadlock");
    assert_eq!(processed, 2);
    assert_eq!(
        *order.lock().expect("order mutex"),
        vec!["acc-b-fast".to_owned(), "acc-a-slow".to_owned()]
    );
}
