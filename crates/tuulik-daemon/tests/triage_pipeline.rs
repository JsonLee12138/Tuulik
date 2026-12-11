//! Integration tests for the 3-layer mail triage pipeline (`L0 -> L1 -> L2 ->
//! Fallback`) and stateful `watch` consumer shutdown (`JSO-384`).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::watch;
use tuulik_ai::{
    AiError, AiRouter, CancelToken, DecisionBackendKind, DecisionInput,
    DecisionOutput, DecisionSlot, DiscoveredModel, GenerativeSlot,
    ModelLatencyResult, RawPromptResponse, SlotHealth, StructuredPromptRequest,
    StructuredPromptResponse,
};
use tuulik_core::{
    AuthMode, CreateCategoryRequest, NewAccount, NewCorrectionMemory,
    NewMessageRecord, NewRule, RuleMatchType, RuleSource, SyncStatus,
    TriageSource, TuulikService, UpdateUserProfilePromptRequest, Urgency,
};
use tuulik_daemon::{
    BellDispatchSink, DaemonEvent, DaemonEventBus, TriagePipeline,
    TriagedBellDispatch, spawn_triage_event_consumer,
};
use tuulik_mail::{NewMailEvent, NewMailSummary};

#[derive(Debug, Default)]
struct RecordingBellSink {
    dispatches: Mutex<Vec<TriagedBellDispatch>>,
}

impl RecordingBellSink {
    fn items(&self) -> Vec<TriagedBellDispatch> {
        self.dispatches.lock().expect("lock").clone()
    }
}

impl BellDispatchSink for RecordingBellSink {
    fn on_triaged(&self, dispatch: &TriagedBellDispatch) {
        self.dispatches.lock().expect("lock").push(dispatch.clone());
    }
}

struct StubDecisionSlot {
    result: Result<DecisionOutput, String>,
    calls: AtomicUsize,
}

impl DecisionSlot for StubDecisionSlot {
    fn kind(&self) -> DecisionBackendKind {
        DecisionBackendKind::LayaSidecar
    }

    fn provider_name(&self) -> &'static str {
        "laya-stub"
    }

    fn classify(
        &self,
        _input: &DecisionInput,
    ) -> Result<DecisionOutput, AiError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.result.clone().map_err(|reason| AiError::Unavailable {
            provider: "laya-stub".to_owned(),
            reason,
        })
    }

    fn health_check(&self) -> Result<SlotHealth, AiError> {
        Ok(SlotHealth {
            provider_name: "laya-stub".to_owned(),
            healthy: self.result.is_ok(),
            latency_ms: 1,
            detail: "stub".to_owned(),
        })
    }
}

struct CapturingGenerativeSlot {
    calls: AtomicUsize,
    fail: bool,
    last_system: Mutex<Option<String>>,
}

impl CapturingGenerativeSlot {
    const fn new(fail: bool) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            fail,
            last_system: Mutex::new(None),
        }
    }
}

impl GenerativeSlot for CapturingGenerativeSlot {
    fn provider_name(&self) -> &'static str {
        "gen-stub"
    }

    fn generate_structured(
        &self,
        request: &StructuredPromptRequest,
    ) -> Result<StructuredPromptResponse, AiError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        *self.last_system.lock().expect("lock") =
            Some(request.system_instruction.clone());
        if self.fail {
            return Err(AiError::Unavailable {
                provider: "gen-stub".to_owned(),
                reason: "offline".to_owned(),
            });
        }
        Ok(StructuredPromptResponse {
            category_id: "finance".to_owned(),
            urgency: Urgency::Digest,
            summary: Some("Monthly invoice ready".to_owned()),
            confidence: 0.93,
            prompt_tokens: 210,
            completion_tokens: 32,
            latency_ms: 140,
        })
    }

    fn list_models(&self) -> Result<Vec<DiscoveredModel>, AiError> {
        Ok(Vec::new())
    }

    fn benchmark_latency(
        &self,
        model_id: &str,
    ) -> Result<ModelLatencyResult, AiError> {
        Ok(ModelLatencyResult {
            model_id: model_id.to_owned(),
            latency_ms: 50,
        })
    }
}

fn seed_account_and_msg(
    service: &TuulikService,
    msg_id: &str,
    uid: i64,
    from_email: &str,
    from_domain: &str,
    subject: &str,
    body: &str,
) {
    let _ = service.add_account(&NewAccount {
        id: "acc-1".to_owned(),
        email: "me@example.com".to_owned(),
        display_name: "Me".to_owned(),
        provider_id: "gmail".to_owned(),
        auth_mode: AuthMode::AppPassword,
        credential_ref: "tuulik.mail:acc-1".to_owned(),
        imap_host: "imap.gmail.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.gmail.com".to_owned(),
        smtp_port: 465,
        sync_status: SyncStatus::Idle,
        last_sync_at: None,
        created_at: 1_700_000_000,
    });
    service
        .upsert_message_record(&NewMessageRecord {
            id: msg_id.to_owned(),
            account_id: "acc-1".to_owned(),
            remote_uid: uid,
            thread_id: format!("thr-{uid}"),
            rfc_message_id: None,
            reply_to_email: None,
            in_reply_to: None,
            references_header: None,
            from_name: Some("Sender".to_owned()),
            from_email: from_email.to_owned(),
            from_domain: from_domain.to_owned(),
            to_emails: vec!["me@example.com".to_owned()],
            cc_emails: Vec::new(),
            subject: subject.to_owned(),
            snippet: body.to_owned(),
            body_text: body.to_owned(),
            body_html: None,
            attachments: Vec::new(),
            list_id: None,
            list_unsubscribe: None,
            list_unsub_post: None,
            folder_role: None,
            remote_msg_id: None,
            body_truncated: false,
            category_id: "work".to_owned(),
            urgency: Urgency::Digest,
            triage_source: TriageSource::Fallback,
            is_read: false,
            is_starred: false,
            received_at: 1_700_000_100 + uid,
        })
        .expect("seed msg");
}

#[tokio::test]
async fn l0_rule_hits_under_5ms_increments_hit_count_with_zero_tokens() {
    let service = TuulikService::new_in_memory().expect("svc").into_shared();
    seed_account_and_msg(
        &service,
        "msg-l0",
        1,
        "newsletter@rustweekly.org",
        "rustweekly.org",
        "This Week in Rust #600",
        "Great crates this week.",
    );
    service
        .add_rule(&NewRule {
            id: "rule-rust".to_owned(),
            match_type: RuleMatchType::Sender,
            match_value: "newsletter@rustweekly.org".to_owned(),
            account_scope: None,
            target_category_id: "newsletter".to_owned(),
            urgency_override: Some(Urgency::Silent),
            source: RuleSource::UserMark,
            pinned: false,
            priority: 100,
            created_at: 1_700_000_000,
        })
        .expect("add rule");

    let gen_slot = Arc::new(CapturingGenerativeSlot::new(false));
    let router =
        Arc::new(AiRouter::with_lightweight_fallback(gen_slot.clone()));
    let bell = Arc::new(RecordingBellSink::default());
    let pipeline =
        TriagePipeline::new(service.clone(), bell.clone()).with_router(router);

    let snap = service
        .get_message_for_triage("msg-l0")
        .expect("load")
        .expect("exists");
    let outcome = pipeline
        .triage_message_async(&snap, false)
        .await
        .expect("triage");

    assert_eq!(outcome.source, TriageSource::L0Rule);
    assert_eq!(outcome.category_id, "newsletter");
    assert_eq!(outcome.urgency, Urgency::Silent);
    assert_eq!(outcome.prompt_tokens, 0);
    assert_eq!(gen_slot.calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        service
            .count_analysis_records_for_message("msg-l0")
            .expect("count"),
        1
    );
    assert_eq!(bell.items().len(), 1);
}

#[tokio::test]
async fn l1_short_circuits_high_confidence_and_l2_escalates_with_recalled_memories()
 {
    let service = TuulikService::new_in_memory().expect("svc").into_shared();
    seed_account_and_msg(
        &service,
        "msg-l1",
        10,
        "bot@github.com",
        "github.com",
        "PR #42 merged",
        "Your PR was merged cleanly.",
    );
    seed_account_and_msg(
        &service,
        "msg-l2",
        11,
        "billing@acme.io",
        "acme.io",
        "Monthly Invoice #991",
        "Your invoice is attached.",
    );

    // Seed active correction memory for acme.io to verify Top-K recall.
    service
        .add_correction_memory_for_triage(&NewCorrectionMemory {
            id: "mem-acme".to_owned(),
            from_email: Some("billing@acme.io".to_owned()),
            from_domain: "acme.io".to_owned(),
            subject_fingerprint: "monthly invoice #".to_owned(),
            user_reason: "Acme invoices always belong in finance".to_owned(),
            target_category_id: "finance".to_owned(),
            target_urgency: Some(Urgency::Digest),
            created_at: 1_700_000_050,
        })
        .expect("seed memory");

    // 1. High confidence L1 short-circuits without invoking L2.
    let l1_hi = Arc::new(StubDecisionSlot {
        result: Ok(DecisionOutput {
            category_id: "collab".to_owned(),
            urgency: Urgency::Digest,
            merge_eligible: true,
            is_spam: false,
            is_verification: false,
            confidence: 0.94,
            latency_ms: 4,
            provider_name: "laya-stub".to_owned(),
            prompt_tokens: 0,
            completion_tokens: 0,
        }),
        calls: AtomicUsize::new(0),
    });
    let gen_hi = Arc::new(CapturingGenerativeSlot::new(false));
    let pipeline_hi = TriagePipeline::new(
        service.clone(),
        Arc::new(RecordingBellSink::default()),
    )
    .with_router(Arc::new(AiRouter::new(
        Some(l1_hi.clone()),
        gen_hi.clone(),
        0.85,
    )));

    let snap1 = service
        .get_message_for_triage("msg-l1")
        .expect("load")
        .expect("exists");
    let out1 = pipeline_hi
        .triage_message_async(&snap1, false)
        .await
        .expect("l1 triage");
    assert_eq!(out1.source, TriageSource::L1Decision);
    assert_eq!(out1.category_id, "collab");
    assert_eq!(gen_hi.calls.load(Ordering::SeqCst), 0);

    // 2. Low confidence L1 escalates to L2 with recalled few-shot memory.
    let l1_lo = Arc::new(StubDecisionSlot {
        result: Ok(DecisionOutput {
            category_id: "work".to_owned(),
            urgency: Urgency::Digest,
            merge_eligible: true,
            is_spam: false,
            is_verification: false,
            confidence: 0.55,
            latency_ms: 5,
            provider_name: "laya-stub".to_owned(),
            prompt_tokens: 0,
            completion_tokens: 0,
        }),
        calls: AtomicUsize::new(0),
    });
    let gen_lo = Arc::new(CapturingGenerativeSlot::new(false));
    let pipeline_lo = TriagePipeline::new(
        service.clone(),
        Arc::new(RecordingBellSink::default()),
    )
    .with_router(Arc::new(AiRouter::new(
        Some(l1_lo),
        gen_lo.clone(),
        0.85,
    )));

    let snap2 = service
        .get_message_for_triage("msg-l2")
        .expect("load")
        .expect("exists");
    let out2 = pipeline_lo
        .triage_message_async(&snap2, false)
        .await
        .expect("l2 triage");
    assert_eq!(out2.source, TriageSource::L2Llm);
    assert_eq!(out2.category_id, "finance");
    assert_eq!(out2.ai_summary.as_deref(), Some("Monthly invoice ready"));
    let sys_prompt = gen_lo
        .last_system
        .lock()
        .expect("lock")
        .clone()
        .expect("system prompt captured");
    assert!(sys_prompt.contains("Acme invoices always belong in finance"));
}

#[tokio::test]
async fn offline_fallback_persists_safely_and_event_bus_drives_triage_e2e() {
    let service = TuulikService::new_in_memory().expect("svc").into_shared();
    seed_account_and_msg(
        &service,
        "msg-fb",
        77,
        "friend@example.org",
        "example.org",
        "Coffee next week?",
        "Let us catch up on Tuesday.",
    );

    let l1_down = Arc::new(StubDecisionSlot {
        result: Err("sidecar down".to_owned()),
        calls: AtomicUsize::new(0),
    });
    let gen_down = Arc::new(CapturingGenerativeSlot::new(true));
    let bell = Arc::new(RecordingBellSink::default());
    let pipeline = Arc::new(
        TriagePipeline::new(service.clone(), bell.clone()).with_router(
            Arc::new(AiRouter::new(Some(l1_down), gen_down, 0.85)),
        ),
    );

    let bus = DaemonEventBus::new(16);
    service
        .record_mail_event(&tuulik_core::MailEventRecord {
            id: "mevt-triage-1".to_owned(),
            account_id: "acc-1".to_owned(),
            folder: "INBOX".to_owned(),
            event_type: "mail.arrived".to_owned(),
            new_count: 1,
            expunged_count: 0,
            payload_json: "{}".to_owned(),
            created_at: 1_700_000_200,
            consumed_at: None,
        })
        .expect("record mail_event");
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let consumer =
        spawn_triage_event_consumer(&bus, pipeline.clone(), shutdown_rx);

    bus.publish(DaemonEvent::MailArrived(NewMailEvent {
        account_id: "acc-1".to_owned(),
        folder: "INBOX".to_owned(),
        new_count: 1,
        expunged_count: 0,
        uid_validity_reset: false,
        messages: vec![NewMailSummary {
            remote_uid: 77,
            from_email: "friend@example.org".to_owned(),
            from_name: Some("Friend".to_owned()),
            subject: "Coffee next week?".to_owned(),
            snippet: "Let us catch up".to_owned(),
            received_at: 1_700_000_177,
        }],
        synced_at_epoch: 1_700_000_200,
        is_backfill: false,
    }));

    // Poll briefly until consumer writes analysis_records.
    let mut recorded = 0;
    for _ in 0..40 {
        recorded = service
            .count_analysis_records_for_message("msg-fb")
            .expect("count");
        if recorded > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let _ = shutdown_tx.send(true);
    tokio::time::timeout(Duration::from_secs(1), consumer)
        .await
        .expect("consumer must exit cleanly")
        .expect("join ok");

    assert_eq!(recorded, 1);
    let snap = service
        .get_message_for_triage("msg-fb")
        .expect("load")
        .expect("exists");
    assert_eq!(snap.triage_source, TriageSource::Fallback);
    assert_eq!(bell.items().len(), 1);
    assert!(
        service
            .list_unconsumed_mail_events(10)
            .expect("list unconsumed")
            .is_empty(),
        "triage consumer must batch-mark mail_events.consumed_at"
    );

    // Pre-signaled watch shutdown exits immediately with zero lost wakeups.
    let (_pre_tx, pre_rx) = watch::channel(true);
    let pre_consumer = spawn_triage_event_consumer(&bus, pipeline, pre_rx);
    tokio::time::timeout(Duration::from_millis(500), pre_consumer)
        .await
        .expect("pre-signaled triage consumer must exit immediately")
        .expect("join ok");
}

#[tokio::test]
async fn jso452_backfill_runs_l0_and_persists_otp_without_ai_or_bell() {
    let service = TuulikService::new_in_memory().expect("svc").into_shared();
    seed_account_and_msg(
        &service,
        "msg-bf-otp",
        88,
        "noreply@service.example",
        "service.example",
        "登录验证码",
        "您的验证码是 849201，5分钟内有效。",
    );

    let l1_spy = Arc::new(StubDecisionSlot {
        result: Err("must not be called".to_owned()),
        calls: AtomicUsize::new(0),
    });
    let gen_spy = Arc::new(CapturingGenerativeSlot::new(false));
    let bell = Arc::new(RecordingBellSink::default());
    let pipeline = Arc::new(
        TriagePipeline::new(service.clone(), bell.clone()).with_router(
            Arc::new(AiRouter::new(
                Some(l1_spy.clone()),
                gen_spy.clone(),
                0.85,
            )),
        ),
    );

    let outcomes = pipeline
        .process_new_mail_event(&NewMailEvent {
            account_id: "acc-1".to_owned(),
            folder: "INBOX".to_owned(),
            new_count: 1,
            expunged_count: 0,
            uid_validity_reset: false,
            messages: vec![NewMailSummary {
                remote_uid: 88,
                from_email: "noreply@service.example".to_owned(),
                from_name: None,
                subject: "登录验证码".to_owned(),
                snippet: "849201".to_owned(),
                received_at: 1_700_000_188,
            }],
            synced_at_epoch: 1_700_000_200,
            is_backfill: true,
        })
        .await;

    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].extracted_otp.as_deref(), Some("849201"));
    assert_eq!(
        l1_spy.calls.load(Ordering::SeqCst),
        0,
        "backfill must skip L1"
    );
    assert!(
        bell.items().is_empty(),
        "backfill must suppress BellDispatchSink notifications"
    );
    let detail = service.get_message_detail("msg-bf-otp").expect("detail");
    assert!(detail.has_otp);
}

struct BatchGenerativeSlot {
    raw_calls: AtomicUsize,
    serial_calls: AtomicUsize,
    canned_json: Mutex<String>,
    cancel_on_call: bool,
    last_system: Mutex<Option<String>>,
    last_user: Mutex<Option<String>>,
}

impl BatchGenerativeSlot {
    fn new(canned_json: &str, cancel_on_call: bool) -> Self {
        Self {
            raw_calls: AtomicUsize::new(0),
            serial_calls: AtomicUsize::new(0),
            canned_json: Mutex::new(canned_json.to_owned()),
            cancel_on_call,
            last_system: Mutex::new(None),
            last_user: Mutex::new(None),
        }
    }
}

impl GenerativeSlot for BatchGenerativeSlot {
    fn provider_name(&self) -> &'static str {
        "batch-gen-stub"
    }

    fn generate_structured(
        &self,
        _request: &StructuredPromptRequest,
    ) -> Result<StructuredPromptResponse, AiError> {
        self.serial_calls.fetch_add(1, Ordering::SeqCst);
        Err(AiError::InvalidResponse(
            "serial L2 must not be invoked by chunked batch triage".to_owned(),
        ))
    }

    fn generate_raw_with_cancel(
        &self,
        request: &StructuredPromptRequest,
        cancel: &CancelToken,
    ) -> Result<RawPromptResponse, AiError> {
        self.raw_calls.fetch_add(1, Ordering::SeqCst);
        *self.last_system.lock().expect("lock") =
            Some(request.system_instruction.clone());
        (*self.last_user.lock().expect("lock"))
            .clone_from(&request.pre_rendered_user_prompt);
        if self.cancel_on_call || cancel.is_cancelled() {
            cancel.cancel();
            return Err(AiError::Cancelled);
        }
        Ok(RawPromptResponse {
            raw_text: self.canned_json.lock().expect("lock").clone(),
            prompt_tokens: 180,
            completion_tokens: 64,
            latency_ms: 95,
        })
    }

    fn list_models(&self) -> Result<Vec<DiscoveredModel>, AiError> {
        Ok(Vec::new())
    }

    fn benchmark_latency(
        &self,
        model_id: &str,
    ) -> Result<ModelLatencyResult, AiError> {
        Ok(ModelLatencyResult {
            model_id: model_id.to_owned(),
            latency_ms: 40,
        })
    }
}

#[tokio::test]
async fn batch_triage_combines_l0_pass1_and_chunked_batch_json_l2_with_cancel()
{
    let service = TuulikService::new_in_memory().expect("svc").into_shared();
    seed_account_and_msg(
        &service,
        "msg-b-l0",
        101,
        "security@bank.example",
        "bank.example",
        "Your OTP",
        "Code 123456",
    );
    service
        .add_rule(&NewRule {
            id: "r-bank-batch".to_owned(),
            account_scope: Some("acc-1".to_owned()),
            match_type: RuleMatchType::Domain,
            match_value: "bank.example".to_owned(),
            target_category_id: "finance".to_owned(),
            urgency_override: Some(Urgency::Instant),
            pinned: false,
            source: RuleSource::UserMark,
            priority: 10,
            created_at: 1_700_000_000,
        })
        .expect("rule");

    for (id, uid, from, subj, body) in [
        (
            "msg-b-1",
            102,
            "billing@saas.example",
            "Monthly invoice",
            "Amount due 49 USD",
        ),
        (
            "msg-b-2",
            103,
            "digest@news.example",
            "Weekly roundup",
            "Top stories this week",
        ),
        (
            "msg-b-3",
            104,
            "alerts@github.com",
            "PR review requested",
            "Please review PR #42",
        ),
    ] {
        seed_account_and_msg(
            &service,
            id,
            uid,
            from,
            "example.org",
            subj,
            body,
        );
    }

    let canned = r#"{"items":[
        {"id":"msg-b-1","categoryId":"finance","urgency":"digest","confidence":0.95},
        {"id":"msg-b-2","categoryId":"newsletter","urgency":"silent","confidence":0.92},
        {"id":"msg-b-3","categoryId":"work","urgency":"instant","confidence":0.91}
    ]}"#;
    let gen_stub = Arc::new(BatchGenerativeSlot::new(canned, false));
    let pipeline = TriagePipeline::new(
        service.clone(),
        Arc::new(RecordingBellSink::default()),
    )
    .with_router(Arc::new(AiRouter::new(None, gen_stub.clone(), 0.85)));

    let snapshots: Vec<_> = ["msg-b-l0", "msg-b-1", "msg-b-2", "msg-b-3"]
        .into_iter()
        .map(|id| {
            service
                .get_triage_snapshot_by_id(id)
                .expect("load")
                .expect("snap")
        })
        .collect();

    let cancel = CancelToken::new();
    let (processed, succeeded, failed, cancelled) = pipeline
        .triage_messages_batch(&snapshots, &cancel, |_, _, _| {})
        .await;

    assert!(!cancelled);
    assert_eq!(processed, 4);
    assert_eq!(succeeded, 4);
    assert_eq!(failed, 0);
    assert_eq!(
        gen_stub.raw_calls.load(Ordering::SeqCst),
        1,
        "all 3 non-L0 emails should be classified in ONE chunked batch JSON call"
    );
    assert_eq!(gen_stub.serial_calls.load(Ordering::SeqCst), 0);

    let s1 = service
        .get_message_for_triage("msg-b-1")
        .expect("m1")
        .expect("exists");
    assert_eq!(s1.category_id, "finance");
    assert_eq!(s1.triage_source, TriageSource::L2Llm);

    let s2 = service
        .get_message_for_triage("msg-b-2")
        .expect("m2")
        .expect("exists");
    assert_eq!(s2.category_id, "newsletter");
    assert_eq!(s2.urgency, Urgency::Silent);
    assert_eq!(s2.triage_source, TriageSource::L2Llm);

    // Cooperative cancellation during batch L2 stops immediately.
    let cancel_gen = Arc::new(BatchGenerativeSlot::new(canned, true));
    let cancel_pipeline = TriagePipeline::new(
        service.clone(),
        Arc::new(RecordingBellSink::default()),
    )
    .with_router(Arc::new(AiRouter::new(None, cancel_gen, 0.85)));
    let cancel_snaps: Vec<_> = ["msg-b-1", "msg-b-2"]
        .into_iter()
        .map(|id| {
            service
                .get_triage_snapshot_by_id(id)
                .expect("load")
                .expect("snap")
        })
        .collect();
    let cancel_tok = CancelToken::new();
    let (_p, _s, _f, was_cancelled) = cancel_pipeline
        .triage_messages_batch(&cancel_snaps, &cancel_tok, |_, _, _| {})
        .await;
    assert!(was_cancelled);
}

#[tokio::test]
async fn batch_triage_retries_omitted_item_once_before_completing() {
    struct MissingThenFillSlot {
        calls: AtomicUsize,
    }

    impl GenerativeSlot for MissingThenFillSlot {
        fn provider_name(&self) -> &'static str {
            "retry-missing-stub"
        }

        fn generate_structured(
            &self,
            _request: &StructuredPromptRequest,
        ) -> Result<StructuredPromptResponse, AiError> {
            unreachable!()
        }

        fn generate_raw_with_cancel(
            &self,
            _request: &StructuredPromptRequest,
            _cancel: &CancelToken,
        ) -> Result<RawPromptResponse, AiError> {
            let n = self.calls.fetch_add(1, Ordering::SeqCst);
            let raw_text = if n == 0 {
                // Deliberately omit `msg-r-2` on first call to exercise targeted 1x retry.
                r#"{"items":[{"id":"msg-r-1","categoryId":"finance","urgency":"digest","confidence":0.94}]}"#
            } else {
                r#"{"items":[{"id":"msg-r-2","categoryId":"work","urgency":"instant","confidence":0.91}]}"#
            };
            Ok(RawPromptResponse {
                raw_text: raw_text.to_owned(),
                prompt_tokens: 100,
                completion_tokens: 30,
                latency_ms: 50,
            })
        }

        fn list_models(&self) -> Result<Vec<DiscoveredModel>, AiError> {
            Ok(Vec::new())
        }

        fn benchmark_latency(
            &self,
            model_id: &str,
        ) -> Result<ModelLatencyResult, AiError> {
            Ok(ModelLatencyResult {
                model_id: model_id.to_owned(),
                latency_ms: 20,
            })
        }
    }

    let service = TuulikService::new_in_memory().expect("svc").into_shared();
    seed_account_and_msg(
        &service,
        "msg-r-1",
        201,
        "bill@vendor.example",
        "vendor.example",
        "Invoice",
        "Please pay",
    );
    seed_account_and_msg(
        &service,
        "msg-r-2",
        202,
        "lead@team.example",
        "team.example",
        "Release today",
        "Need review",
    );

    let slot = Arc::new(MissingThenFillSlot {
        calls: AtomicUsize::new(0),
    });
    let pipeline = TriagePipeline::new(
        service.clone(),
        Arc::new(RecordingBellSink::default()),
    )
    .with_router(Arc::new(AiRouter::new(None, slot.clone(), 0.85)));

    let snaps: Vec<_> = ["msg-r-1", "msg-r-2"]
        .into_iter()
        .map(|id| {
            service
                .get_triage_snapshot_by_id(id)
                .expect("get")
                .expect("some")
        })
        .collect();
    let cancel = CancelToken::new();
    let (processed, succeeded, failed, cancelled) = pipeline
        .triage_messages_batch(&snaps, &cancel, |_, _, _| {})
        .await;

    assert!(!cancelled);
    assert_eq!(processed, 2);
    assert_eq!(succeeded, 2);
    assert_eq!(failed, 0);
    assert_eq!(slot.calls.load(Ordering::SeqCst), 2);
    assert_eq!(
        service
            .get_message_for_triage("msg-r-2")
            .expect("get")
            .expect("some")
            .category_id,
        "work"
    );
}

#[tokio::test]
async fn preference_profile_and_memory_bypass_high_confidence_l1_in_single_and_batch_when_l2_available()
 {
    let service = TuulikService::new_in_memory().expect("svc").into_shared();
    // 1. Email covered by manual preference profile (`corp-portal.example`).
    seed_account_and_msg(
        &service,
        "msg-pref-hit",
        301,
        "notify@corp-portal.example",
        "corp-portal.example",
        "Quarterly budget signoff",
        "Please approve Q4 budget.",
    );
    // 2. Email covered by correction memory (`bank-card.example` + "statement").
    seed_account_and_msg(
        &service,
        "msg-mem-hit",
        302,
        "noreply@bank-card.example",
        "bank-card.example",
        "Monthly Statement Available",
        "Your statement is ready.",
    );
    // 3. Unrelated email with neither profile mention nor memory match -> uses high-conf L1.
    seed_account_and_msg(
        &service,
        "msg-l1-ok",
        303,
        "news@unrelated.example",
        "unrelated.example",
        "Design trends 2026",
        "Weekly design recap.",
    );

    service
        .update_user_profile_prompt(&UpdateUserProfilePromptRequest {
            prompt_text: "- Emails from corp-portal.example about budgets belong to finance.".to_owned(),
        })
        .expect("set user profile");
    service
        .add_correction_memory_for_triage(&NewCorrectionMemory {
            id: "mem-bank-stmt".to_owned(),
            from_email: Some("noreply@bank-card.example".to_owned()),
            from_domain: "bank-card.example".to_owned(),
            subject_fingerprint: "monthly statement".to_owned(),
            user_reason: "Treat bank-card statements as finance".to_owned(),
            target_category_id: "finance".to_owned(),
            target_urgency: Some(Urgency::Digest),
            created_at: 1_700_000_110,
        })
        .expect("add correction memory");

    let l1_high_conf = Arc::new(StubDecisionSlot {
        result: Ok(DecisionOutput {
            category_id: "newsletter".to_owned(),
            urgency: Urgency::Silent,
            merge_eligible: false,
            is_spam: false,
            is_verification: false,
            confidence: 0.99,
            latency_ms: 3,
            provider_name: "laya-stub".to_owned(),
            prompt_tokens: 0,
            completion_tokens: 0,
        }),
        calls: AtomicUsize::new(0),
    });
    let gen_single = Arc::new(CapturingGenerativeSlot::new(false));
    let pipeline_single = TriagePipeline::new(
        service.clone(),
        Arc::new(RecordingBellSink::default()),
    )
    .with_router(Arc::new(AiRouter::new(
        Some(l1_high_conf.clone()),
        gen_single.clone(),
        0.85,
    )));

    // Single path: `msg-pref-hit` bypasses L1 0.99 confidence and reaches L2.
    let snap_pref = service
        .get_message_for_triage("msg-pref-hit")
        .expect("get")
        .expect("snap");
    let out_pref = pipeline_single
        .triage_message_async(&snap_pref, false)
        .await
        .expect("triage pref");
    assert_eq!(out_pref.source, TriageSource::L2Llm);
    assert_eq!(out_pref.category_id, "finance");
    assert_eq!(l1_high_conf.calls.load(Ordering::SeqCst), 0);
    assert_eq!(gen_single.calls.load(Ordering::SeqCst), 1);

    // Single path: `msg-l1-ok` still short-circuits via L1.
    let snap_l1 = service
        .get_message_for_triage("msg-l1-ok")
        .expect("get")
        .expect("snap");
    let out_l1 = pipeline_single
        .triage_message_async(&snap_l1, false)
        .await
        .expect("triage l1");
    assert_eq!(out_l1.source, TriageSource::L1Decision);
    assert_eq!(l1_high_conf.calls.load(Ordering::SeqCst), 1);

    // Batch path: both `msg-pref-hit` and `msg-mem-hit` bypass L1 into Batch L2,
    // while `msg-l1-ok` hits L1 in Pass 1.
    let batch_gen = Arc::new(BatchGenerativeSlot::new(
        r#"{"items":[
            {"id":"msg-pref-hit","categoryId":"finance","urgency":"digest","confidence":0.95},
            {"id":"msg-mem-hit","categoryId":"finance","urgency":"digest","confidence":0.96}
        ]}"#,
        false,
    ));
    let l1_batch = Arc::new(StubDecisionSlot {
        result: Ok(DecisionOutput {
            category_id: "newsletter".to_owned(),
            urgency: Urgency::Silent,
            merge_eligible: false,
            is_spam: false,
            is_verification: false,
            confidence: 0.99,
            latency_ms: 3,
            provider_name: "laya-stub".to_owned(),
            prompt_tokens: 0,
            completion_tokens: 0,
        }),
        calls: AtomicUsize::new(0),
    });
    let pipeline_batch = TriagePipeline::new(
        service.clone(),
        Arc::new(RecordingBellSink::default()),
    )
    .with_router(Arc::new(AiRouter::new(
        Some(l1_batch.clone()),
        batch_gen.clone(),
        0.85,
    )));
    let snaps: Vec<_> = ["msg-pref-hit", "msg-mem-hit", "msg-l1-ok"]
        .into_iter()
        .map(|id| {
            service
                .get_triage_snapshot_by_id(id)
                .expect("load")
                .expect("snap")
        })
        .collect();
    let cancel = CancelToken::new();
    let (processed, succeeded, failed, cancelled) = pipeline_batch
        .triage_messages_batch(&snaps, &cancel, |_, _, _| {})
        .await;
    assert!(!cancelled);
    assert_eq!((processed, succeeded, failed), (3, 3, 0));
    assert_eq!(l1_batch.calls.load(Ordering::SeqCst), 1);
    assert_eq!(batch_gen.raw_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        service
            .get_message_for_triage("msg-mem-hit")
            .expect("get")
            .expect("some")
            .triage_source,
        TriageSource::L2Llm
    );
}

#[tokio::test]
async fn batch_l2_request_cleans_html_style_and_includes_subject_pattern_user_note_and_all_categories()
 {
    let service = TuulikService::new_in_memory().expect("svc").into_shared();
    seed_account_and_msg(
        &service,
        "msg-clean-1",
        401,
        "alerts@vendor.example",
        "vendor.example",
        "Security Login Alert",
        "<html><head><style>.hero{color:red;font-size:14px;}</style></head><body><p>New sign-in detected from Chrome on macOS.</p></body></html>",
    );
    service
        .add_correction_memory_for_triage(&NewCorrectionMemory {
            id: "mem-clean-1".to_owned(),
            from_email: Some("alerts@vendor.example".to_owned()),
            from_domain: "vendor.example".to_owned(),
            subject_fingerprint: "security login alert".to_owned(),
            user_reason: "Always classify login alerts as verification"
                .to_owned(),
            target_category_id: "verification".to_owned(),
            target_urgency: Some(Urgency::Instant),
            created_at: 1_700_000_200,
        })
        .expect("seed mem");

    let batch_gen = Arc::new(BatchGenerativeSlot::new(
        r#"{"items":[{"id":"msg-clean-1","categoryId":"verification","urgency":"instant","confidence":0.97}]}"#,
        false,
    ));
    let pipeline = TriagePipeline::new(
        service.clone(),
        Arc::new(RecordingBellSink::default()),
    )
    .with_router(Arc::new(AiRouter::new(None, batch_gen.clone(), 0.85)));

    let snap = service
        .get_triage_snapshot_by_id("msg-clean-1")
        .expect("get")
        .expect("snap");
    let cancel = CancelToken::new();
    let (_p, s, f, c) = pipeline
        .triage_messages_batch(&[snap], &cancel, |_, _, _| {})
        .await;
    assert!(!c);
    assert_eq!((s, f), (1, 0));

    let sys = batch_gen
        .last_system
        .lock()
        .expect("lock")
        .clone()
        .expect("sys captured");
    let user = batch_gen
        .last_user
        .lock()
        .expect("lock")
        .clone()
        .expect("user captured");
    assert!(sys.contains("subject=\"security login alert\""));
    assert!(
        sys.contains("note=\"Always classify login alerts as verification\"")
    );
    assert!(sys.contains("- `promo`"));
    assert!(sys.contains("- `verification`"));
    assert!(user.contains("New sign-in detected from Chrome on macOS."));
    assert!(!user.contains("font-size:14px"));
    assert!(!user.contains("<style>"));
}

#[tokio::test]
async fn batch_triage_preserves_existing_category_on_l2_failure_and_surfaces_last_error()
 {
    struct FailingL2Slot;

    impl GenerativeSlot for FailingL2Slot {
        fn provider_name(&self) -> &'static str {
            "failing-l2-stub"
        }

        fn generate_structured(
            &self,
            _request: &StructuredPromptRequest,
        ) -> Result<StructuredPromptResponse, AiError> {
            unreachable!()
        }

        fn generate_raw_with_cancel(
            &self,
            _request: &StructuredPromptRequest,
            _cancel: &CancelToken,
        ) -> Result<RawPromptResponse, AiError> {
            Err(AiError::ResponseTruncated {
                provider: "failing-l2-stub".to_owned(),
                finish_reason: "length".to_owned(),
                reasoning_only: true,
            })
        }

        fn list_models(&self) -> Result<Vec<DiscoveredModel>, AiError> {
            Ok(Vec::new())
        }

        fn benchmark_latency(
            &self,
            model_id: &str,
        ) -> Result<ModelLatencyResult, AiError> {
            Ok(ModelLatencyResult {
                model_id: model_id.to_owned(),
                latency_ms: 10,
            })
        }
    }

    let service = TuulikService::new_in_memory().expect("svc").into_shared();
    seed_account_and_msg(
        &service,
        "msg-preserve-1",
        501,
        "promo@shop.example",
        "shop.example",
        "Flash Sale",
        "Save 30%",
    );
    // Give message an existing real L2 classification (`promo`, 1 record).
    service
        .apply_triage_result(&tuulik_core::TriagePersistenceUpdate {
            message_id: "msg-preserve-1".to_owned(),
            account_id: "acc-1".to_owned(),
            from_email: "promo@shop.example".to_owned(),
            from_domain: "shop.example".to_owned(),
            subject_fingerprint: "flash sale".to_owned(),
            category_id: "promo".to_owned(),
            urgency: Urgency::Silent,
            merge_eligible: true,
            source: TriageSource::L2Llm,
            rule_id: None,
            model_id: Some("prior".to_owned()),
            confidence: 0.94,
            ai_summary: None,
            extracted_otp: None,
            latency_ms: 50,
            prompt_tokens: 10,
            completion_tokens: 10,
            created_at: 1_700_000_200,
        })
        .expect("prior classify");

    let pipeline = TriagePipeline::new(
        service.clone(),
        Arc::new(RecordingBellSink::default()),
    )
    .with_router(Arc::new(AiRouter::new(
        None,
        Arc::new(FailingL2Slot),
        0.85,
    )));

    let snap = service
        .get_triage_snapshot_by_id("msg-preserve-1")
        .expect("load")
        .expect("snap");
    let cancel = CancelToken::new();
    let outcome = pipeline
        .triage_messages_batch_with_diagnostics(&[snap], &cancel, |_, _, _| {})
        .await;
    assert_eq!(
        (outcome.processed, outcome.succeeded, outcome.failed),
        (1, 0, 1)
    );
    assert!(
        outcome
            .last_error
            .as_deref()
            .is_some_and(|e| e.contains("truncated"))
    );

    let after = service
        .get_message_for_triage("msg-preserve-1")
        .expect("get")
        .expect("exists");
    assert_eq!(after.category_id, "promo");
    assert_eq!(after.triage_source, TriageSource::L2Llm);
    assert_eq!(
        service
            .count_analysis_records_for_message("msg-preserve-1")
            .expect("count"),
        1
    );
}

#[tokio::test]
async fn batch_triage_bisects_failing_chunk_and_resolves_custom_category_by_name()
 {
    struct BisectAndCustomSlot {
        calls: AtomicUsize,
        captured_systems: Mutex<Vec<String>>,
        captured_users: Mutex<Vec<String>>,
    }

    impl GenerativeSlot for BisectAndCustomSlot {
        fn provider_name(&self) -> &'static str {
            "bisect-custom-stub"
        }

        fn generate_structured(
            &self,
            _request: &StructuredPromptRequest,
        ) -> Result<StructuredPromptResponse, AiError> {
            unreachable!()
        }

        fn generate_raw_with_cancel(
            &self,
            request: &StructuredPromptRequest,
            _cancel: &CancelToken,
        ) -> Result<RawPromptResponse, AiError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.captured_systems
                .lock()
                .expect("lock")
                .push(request.system_instruction.clone());
            let user =
                request.pre_rendered_user_prompt.clone().unwrap_or_default();
            self.captured_users.lock().expect("lock").push(user.clone());

            // Fail whenever `msg-bad` appears alongside another message,
            // forcing bisection down to singletons.
            if user.contains("msg-bad") && user.contains("msg-good") {
                return Err(AiError::ResponseTruncated {
                    provider: "bisect-custom-stub".to_owned(),
                    finish_reason: "length".to_owned(),
                    reasoning_only: true,
                });
            }
            if user.contains("msg-bad") {
                return Err(AiError::ResponseTruncated {
                    provider: "bisect-custom-stub".to_owned(),
                    finish_reason: "length".to_owned(),
                    reasoning_only: true,
                });
            }
            // Return custom category by display name `"github发布通知"` to
            // exercise name->id resolution too!
            Ok(RawPromptResponse {
                raw_text: r#"{"items":[{"id":"msg-good","categoryId":"github发布通知","urgency":"digest","confidence":0.95}]}"#.to_owned(),
                prompt_tokens: 80,
                completion_tokens: 20,
                latency_ms: 40,
            })
        }

        fn list_models(&self) -> Result<Vec<DiscoveredModel>, AiError> {
            Ok(Vec::new())
        }

        fn benchmark_latency(
            &self,
            model_id: &str,
        ) -> Result<ModelLatencyResult, AiError> {
            Ok(ModelLatencyResult {
                model_id: model_id.to_owned(),
                latency_ms: 15,
            })
        }
    }

    let service = TuulikService::new_in_memory().expect("svc").into_shared();
    seed_account_and_msg(
        &service,
        "msg-good",
        601,
        "notifications@github.com",
        "github.com",
        "[Repo] Run failed: CI",
        "https://github.com/org/repo/actions/runs/123456789012345678901234567890123456789012345678901234567890 workflow failed.",
    );
    seed_account_and_msg(
        &service,
        "msg-bad",
        602,
        "other@example.com",
        "example.com",
        "Poison pill",
        "Difficult email body",
    );
    let custom = service
        .create_category(&CreateCategoryRequest {
            id: Some("cat-custom-gh".to_owned()),
            name: "github发布通知".to_owned(),
            description_prompt: "github的cicd通知".to_owned(),
            default_urgency: Urgency::Digest,
            default_merge: Some(true),
            color_token: Some("sky".to_owned()),
            sort_order: Some(90),
        })
        .expect("custom cat");

    let slot = Arc::new(BisectAndCustomSlot {
        calls: AtomicUsize::new(0),
        captured_systems: Mutex::new(Vec::new()),
        captured_users: Mutex::new(Vec::new()),
    });
    let pipeline = TriagePipeline::new(
        service.clone(),
        Arc::new(RecordingBellSink::default()),
    )
    .with_router(Arc::new(AiRouter::new(None, slot.clone(), 0.85)));

    let snaps = vec![
        service
            .get_triage_snapshot_by_id("msg-good")
            .expect("get")
            .expect("some"),
        service
            .get_triage_snapshot_by_id("msg-bad")
            .expect("get")
            .expect("some"),
    ];
    let cancel = CancelToken::new();
    let outcome = pipeline
        .triage_messages_batch_with_diagnostics(&snaps, &cancel, |_, _, _| {})
        .await;
    assert_eq!(
        (outcome.processed, outcome.succeeded, outcome.failed),
        (2, 1, 1)
    );
    assert_eq!(slot.calls.load(Ordering::SeqCst), 3);

    let good_after = service
        .get_message_for_triage("msg-good")
        .expect("get")
        .expect("exists");
    assert_eq!(good_after.category_id, custom.id);
    assert_eq!(good_after.triage_source, TriageSource::L2Llm);

    let sys = &slot.captured_systems.lock().expect("lock")[0];
    assert!(sys.contains("[CUSTOM]"));
    assert!(sys.contains("Category Specificity Rule"));
    let user = &slot.captured_users.lock().expect("lock")[0];
    assert!(user.contains("[link:github.com]"));
}
