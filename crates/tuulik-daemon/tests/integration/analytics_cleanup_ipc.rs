//! End-to-end Local IPC integration tests covering analytics telemetry &
//! stats, 3-tier rule distillation & rollback, L2 preference profile injection,
//! batched cleanup approval, and RFC 8058 unsubscribe contracts.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use chrono::Utc;
use serde_json::{Value, json};
use tempfile::TempDir;
use tuulik_ai::{CategoryPromptSpec, L2PromptInput, build_l2_prompt};
use tuulik_core::{
    AuthMode, CoreError, MessageUnsubscribeInfo, NewAccount, NewMessageRecord,
    OsAuthChallenge, OsAuthVerifier, RichAnalysisRecord, SyncStatus,
    TriageSource, TuulikService, UnsubscribeMethod,
    UnsubscribeSenderResponseDto, UnsubscribeStatus, Urgency,
    compute_subject_fingerprint,
};
use tuulik_daemon::ipc::UnsubscribeExecutor;
use tuulik_daemon::{DaemonConfig, DaemonServer, IpcClient};

const DAY_SECS: i64 = 86_400;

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

#[expect(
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
    list_id: Option<&str>,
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
        list_id: list_id.map(str::to_owned),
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
        list_id: list_id.map(str::to_owned),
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
fn analytics_distillation_cleanup_ipc_contracts_and_l2_profile_injection() {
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
            (2..=4).contains(&i).then_some("dailynews.example"),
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
    for list_target in ["ipc-news-1", "ipc-news-2", "ipc-news-3"] {
        svc.set_message_list_headers(
            list_target,
            Some("dailynews.example"),
            Some("<https://unsub.public.example/one-click>"),
            Some("List-Unsubscribe=One-Click"),
        )
        .expect("set list headers");
    }
    svc.set_message_folder_role("ipc-news-2", "trash")
        .expect("trash role");
    svc.set_message_folder_role("ipc-news-3", "trash")
        .expect("trash role");

    let mut client = IpcClient::connect_from_data_dir(
        server.endpoint(),
        server.data_dir(),
        "analytics-cleanup-ipc-test",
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
            is_builtin: true,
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

    // 5b. update_user_profile_prompt -> manual override syncs with ai_config
    let prev_version = active_profile["version"].as_u64().expect("version");
    let updated_prof = client
        .call_raw(
            "update_user_profile_prompt",
            json!({ "promptText": "- Prioritize billing@partner.example receipts" }),
        )
        .expect("update_user_profile_prompt")
        .result
        .expect("res");
    assert_eq!(
        updated_prof["activeProfile"]["version"],
        json!(prev_version + 1)
    );
    assert!(updated_prof["activeProfile"]["sourceRunId"].is_null());
    let ai_cfg_after = client
        .call_raw("get_ai_config", Value::Null)
        .expect("get_ai_config")
        .result
        .expect("res");
    assert_eq!(
        ai_cfg_after["globalPreferencePrompt"],
        json!("- Prioritize billing@partner.example receipts")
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

    // 8. resolve_approval_batch -> executes expunge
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
    assert_eq!(resolved["results"][0]["osAuthVerified"], json!(false));
    assert_eq!(auth.calls.load(Ordering::Acquire), 0);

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
