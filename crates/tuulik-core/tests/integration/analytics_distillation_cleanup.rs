use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tuulik_core::{
    ApprovalDecisionDto, ApprovalKind, AuthMode, BatchApprovalResultStatus,
    BatchedApprovalPolicy, CleanupAction, CleanupExecutionStatus, CleanupScope,
    CoreError, DEFAULT_FALLBACK_L2_TOKENS_PER_MESSAGE, DistillationTier,
    ExecuteCleanupRequest, HardRuleMatchType, L0EvalInput,
    MessageBehaviorAction, NewAccount, NewCorrectionMemory, NewMessageRecord,
    NewRule, NewWhitelistEntry, OsAuthChallenge, OsAuthVerifier,
    PlanCleanupRequest, PlatformAdapters, RecordMessageBehaviorRequest,
    ResolveApprovalBatchRequest, RichAnalysisRecord, RuleMatchType, RuleSource,
    ServiceRuntimeInfo, Storage, SyncStatus, TriageSource, TuulikService,
    Urgency, WhitelistMatchType, compute_subject_fingerprint,
    evaluate_l0_rules,
};

const DAY_SECS: i64 = 86_400;

#[derive(Debug)]
struct MockOsAuthVerifier {
    response: Result<bool, &'static str>,
    calls: AtomicUsize,
}

impl MockOsAuthVerifier {
    fn allow() -> Arc<Self> {
        Arc::new(Self {
            response: Ok(true),
            calls: AtomicUsize::new(0),
        })
    }

    fn deny() -> Arc<Self> {
        Arc::new(Self {
            response: Ok(false),
            calls: AtomicUsize::new(0),
        })
    }

    fn error() -> Arc<Self> {
        Arc::new(Self {
            response: Err("biometric daemon unavailable"),
            calls: AtomicUsize::new(0),
        })
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::Acquire)
    }
}

impl OsAuthVerifier for MockOsAuthVerifier {
    fn verify(&self, _challenge: &OsAuthChallenge) -> Result<bool, CoreError> {
        self.calls.fetch_add(1, Ordering::AcqRel);
        match self.response {
            Ok(val) => Ok(val),
            Err(msg) => Err(CoreError::Adapter(msg.to_owned())),
        }
    }
}

fn seed_account(storage: &Storage, id: &str, email: &str, now_secs: i64) {
    storage
        .insert_account(&NewAccount {
            id: id.to_owned(),
            email: email.to_owned(),
            display_name: format!("Account {id}"),
            provider_id: "netease_163".to_owned(),
            auth_mode: AuthMode::AppPassword,
            credential_ref: format!("cred-{id}"),
            imap_host: "imap.163.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.163.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: now_secs,
        })
        .expect("insert account");
}

#[expect(
    clippy::too_many_arguments,
    reason = "test fixture builder for diverse message states"
)]
fn seed_message(
    storage: &Storage,
    id: &str,
    account_id: &str,
    uid: i64,
    from_email: &str,
    subject: &str,
    category_id: &str,
    urgency: Urgency,
    is_read: bool,
    is_starred: bool,
    list_id: Option<&str>,
    received_at: i64,
) {
    let domain = from_email.split_once('@').map_or("example.com", |(_, d)| d);
    storage
        .upsert_message_record(&NewMessageRecord {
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
            triage_source: TriageSource::L2Llm,
            is_read,
            is_starred,
            received_at,
        })
        .expect("insert message");
}

#[expect(
    clippy::too_many_arguments,
    reason = "test fixture builder for analysis_records ledger"
)]
fn record_ledger(
    storage: &Storage,
    rec_id: &str,
    msg_id: &str,
    account_id: &str,
    from_email: &str,
    subject: &str,
    list_id: Option<&str>,
    source: TriageSource,
    rule_id: Option<&str>,
    category: &str,
    urgency: Urgency,
    confidence: f64,
    was_corrected: bool,
    latency_ms: u32,
    prompt_tokens: u32,
    completion_tokens: u32,
    created_at: i64,
) {
    let domain = from_email.split_once('@').map_or("example.com", |(_, d)| d);
    storage
        .record_analysis_entry(&RichAnalysisRecord {
            id: rec_id.to_owned(),
            message_id: msg_id.to_owned(),
            account_id: account_id.to_owned(),
            from_email: from_email.to_owned(),
            from_domain: domain.to_owned(),
            list_id: list_id.map(str::to_owned),
            subject_fingerprint: compute_subject_fingerprint(subject),
            source,
            rule_id: rule_id.map(str::to_owned),
            model_id: (source == TriageSource::L2Llm)
                .then(|| "gpt-4o-mini".to_owned()),
            predicted_category: category.to_owned(),
            predicted_urgency: urgency,
            confidence,
            was_corrected,
            corrected_category: was_corrected.then(|| category.to_owned()),
            corrected_urgency: was_corrected.then_some(urgency),
            latency_ms,
            prompt_tokens,
            completion_tokens,
            opened_at: None,
            cleaned_at: None,
            created_at,
        })
        .expect("record analysis entry");
}

fn new_service_with_auth(
    storage: Storage,
    auth: Arc<dyn OsAuthVerifier>,
) -> TuulikService {
    let mut adapters = PlatformAdapters::headless_default();
    adapters.os_auth_verifier = auth;
    TuulikService::new(
        storage,
        adapters,
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
}

#[test]
fn ledger_explain_plan_behaviors_multiwindow_stats_and_archive() {
    let mut storage = Storage::open_in_memory().expect("db");
    let now = 1_780_000_000_i64;
    seed_account(&storage, "acc-1", "me@163.com", now - 400 * DAY_SECS);

    // 1. Verify SQLite query planner uses `idx_analysis_distill` for stats and
    //    distillation scans.
    let stats_plan = storage
        .explain_analysis_stats_plan(now - 30 * DAY_SECS)
        .expect("explain stats");
    assert!(
        stats_plan
            .iter()
            .any(|line| line.contains("idx_analysis_distill")),
        "expected stats query plan to use idx_analysis_distill, got {stats_plan:?}"
    );
    let distill_plan = storage
        .explain_distill_aggregation_plan(now - 30 * DAY_SECS)
        .expect("explain distill");
    assert!(
        distill_plan
            .iter()
            .any(|line| line.contains("idx_analysis_distill")),
        "expected distill query plan to use idx_analysis_distill, got {distill_plan:?}"
    );

    // 2. Empty window stats must report 0.0 hit rate (never NaN).
    let empty_stats = storage.get_analysis_stats(30, now).expect("empty stats");
    assert_eq!(empty_stats.window_days, 30);
    assert_eq!(empty_stats.total_analyzed, 0);
    assert!(empty_stats.l0_hit_rate.abs() < 1e-9);
    assert_eq!(empty_stats.estimated_tokens_saved, 0);

    // Reject invalid windows (`0` and `366`).
    assert!(matches!(
        storage.get_analysis_stats(0, now),
        Err(CoreError::InvalidInput(_))
    ));
    assert!(matches!(
        storage.get_analysis_stats(366, now),
        Err(CoreError::InvalidInput(_))
    ));

    // 3. Fallback baseline test when L0 hits exist without any historical L2
    //    token baseline.
    seed_message(
        &storage,
        "m-fallback",
        "acc-1",
        10,
        "news@digest.org",
        "Issue #10",
        "newsletter",
        Urgency::Silent,
        false,
        false,
        None,
        now - 2 * DAY_SECS,
    );
    record_ledger(
        &storage,
        "ar-fallback",
        "m-fallback",
        "acc-1",
        "news@digest.org",
        "Issue #10",
        None,
        TriageSource::L0Rule,
        Some("rule-1"),
        "newsletter",
        Urgency::Silent,
        1.0,
        false,
        2,
        0,
        0,
        now - 2 * DAY_SECS,
    );
    let fb_stats = storage.get_analysis_stats(7, now).expect("fallback stats");
    assert_eq!(fb_stats.l0_rule_hits, 1);
    assert_eq!(
        fb_stats.estimated_tokens_saved,
        DEFAULT_FALLBACK_L2_TOKENS_PER_MESSAGE
    );

    // 4. Add L2 (800 prompt + 200 completion = 1000 avg L2 tokens), L1,
    //    UserMark (corrected), and an expired 380d record.
    seed_message(
        &storage,
        "m-l2",
        "acc-1",
        11,
        "boss@acme.com",
        "Q4 Roadmap",
        "work",
        Urgency::Instant,
        false,
        false,
        None,
        now - 3 * DAY_SECS,
    );
    seed_message(
        &storage,
        "m-l1",
        "acc-1",
        12,
        "bot@github.com",
        "PR review #42",
        "collab",
        Urgency::Digest,
        false,
        false,
        None,
        now - 10 * DAY_SECS,
    );
    seed_message(
        &storage,
        "m-mark",
        "acc-1",
        13,
        "ads@shop.com",
        "Sale",
        "promo",
        Urgency::Silent,
        false,
        false,
        None,
        now - 45 * DAY_SECS,
    );
    seed_message(
        &storage,
        "m-old",
        "acc-1",
        14,
        "old@archive.com",
        "Last Year",
        "newsletter",
        Urgency::Silent,
        true,
        false,
        None,
        now - 380 * DAY_SECS,
    );

    record_ledger(
        &storage,
        "ar-l2",
        "m-l2",
        "acc-1",
        "boss@acme.com",
        "Q4 Roadmap",
        None,
        TriageSource::L2Llm,
        None,
        "work",
        Urgency::Instant,
        0.96,
        false,
        420,
        800,
        200,
        now - 3 * DAY_SECS,
    );
    record_ledger(
        &storage,
        "ar-l1",
        "m-l1",
        "acc-1",
        "bot@github.com",
        "PR review #42",
        None,
        TriageSource::L1Decision,
        None,
        "collab",
        Urgency::Digest,
        0.91,
        false,
        45,
        0,
        0,
        now - 10 * DAY_SECS,
    );
    record_ledger(
        &storage,
        "ar-mark",
        "m-mark",
        "acc-1",
        "ads@shop.com",
        "Sale",
        None,
        TriageSource::UserMark,
        None,
        "promo",
        Urgency::Silent,
        1.0,
        true,
        1,
        0,
        0,
        now - 45 * DAY_SECS,
    );
    record_ledger(
        &storage,
        "ar-old",
        "m-old",
        "acc-1",
        "old@archive.com",
        "Last Year",
        None,
        TriageSource::L0Rule,
        None,
        "newsletter",
        Urgency::Silent,
        1.0,
        false,
        3,
        0,
        0,
        now - 380 * DAY_SECS,
    );

    let s7 = storage.get_analysis_stats(7, now).expect("7d");
    assert_eq!(s7.window_days, 7);
    assert_eq!(s7.total_analyzed, 2);
    assert_eq!(s7.l0_rule_hits, 1);
    assert_eq!(s7.l2_llm_calls, 1);
    assert!((s7.l0_hit_rate - 0.5).abs() < 1e-9);
    assert_eq!(s7.estimated_tokens_saved, 1_000);
    assert_eq!(s7.total_prompt_tokens, 800);
    assert_eq!(s7.total_completion_tokens, 200);
    assert!((s7.avg_latency_ms - 211.0).abs() < 1e-9);

    let s30 = storage.get_analysis_stats(30, now).expect("30d");
    assert_eq!(s30.total_analyzed, 3);
    assert_eq!(s30.l1_decision_calls, 1);
    assert!((s30.l0_hit_rate - (1.0 / 3.0)).abs() < 1e-9);

    let s90 = storage.get_analysis_stats(90, now).expect("90d");
    assert_eq!(s90.total_analyzed, 4);
    assert_eq!(s90.user_marks, 1);
    assert_eq!(s90.corrected_count, 1);
    assert!((0.0..=1.0).contains(&s90.l0_hit_rate));

    // 5. All 5 `record_message_behavior` actions + invalid enum rejection +
    //    missing messageId behavior.
    assert!(
        serde_json::from_str::<RecordMessageBehaviorRequest>(
            r#"{"messageId":"m-l2","action":"replied"}"#
        )
        .is_err(),
        "unknown behavior action must fail deserialization"
    );
    let missing = storage
        .record_message_behavior(
            "nonexistent-msg",
            MessageBehaviorAction::Opened,
            now,
        )
        .expect("missing message returns recorded: false");
    assert!(!missing.recorded);

    for (idx, action) in [
        MessageBehaviorAction::Opened,
        MessageBehaviorAction::Archived,
        MessageBehaviorAction::Trashed,
        MessageBehaviorAction::Deleted,
        MessageBehaviorAction::Ignored,
    ]
    .into_iter()
    .enumerate()
    {
        let res = storage
            .record_message_behavior(
                "m-fallback",
                action,
                now + i64::try_from(idx).unwrap_or(0),
            )
            .expect("record behavior");
        assert!(res.recorded);
    }
    let behaviors = storage
        .list_message_behaviors("m-fallback")
        .expect("list behaviors");
    assert_eq!(behaviors.len(), 5);
    assert_eq!(behaviors[0].action, MessageBehaviorAction::Opened);
    assert_eq!(behaviors[4].action, MessageBehaviorAction::Ignored);

    // 6. 365-day archival moves `ar-old` (380d) into `analysis_records_archive`.
    let archive_res = storage
        .archive_and_prune_analysis_ledger(365, now)
        .expect("archive 365d");
    assert_eq!(archive_res.archived_count, 1);
    assert_eq!(archive_res.deleted_from_active, 1);
    assert_eq!(storage.count_archived_analysis_records().expect("count"), 1);
    // Recent 4 records remain intact.
    assert_eq!(
        storage
            .get_analysis_stats(365, now)
            .expect("365d")
            .total_analyzed,
        4
    );
}

#[test]
fn daily_distillation_safety_valve_and_multipurpose_guard() {
    let mut storage = Storage::open_in_memory().expect("db");
    let now = 1_780_000_000_i64;
    let policy = BatchedApprovalPolicy::default();
    seed_account(&storage, "acc-1", "me@163.com", now - 30 * DAY_SECS);

    // 1. Safe low-risk Newsletter -> auto-solidified L0 rule.
    for i in 0..4 {
        let mid = format!("news-{i}");
        seed_message(
            &storage,
            &mid,
            "acc-1",
            100 + i,
            "digest@substack.com",
            &format!("Weekly Tech #{i}"),
            "newsletter",
            Urgency::Silent,
            false,
            false,
            Some("tech.substack.com"),
            now - i * 3_600,
        );
        record_ledger(
            &storage,
            &format!("ar-n-{i}"),
            &mid,
            "acc-1",
            "digest@substack.com",
            &format!("Weekly Tech #{i}"),
            Some("tech.substack.com"),
            TriageSource::L2Llm,
            None,
            "newsletter",
            Urgency::Silent,
            0.97,
            false,
            200,
            600,
            100,
            now - i * 3_600,
        );
    }

    // 2. Multi-purpose sender across 30d (`finance` earlier + `promo` today)
    //    MUST NOT become an auto-solidified single-category L0 rule.
    seed_message(
        &storage,
        "mixed-old",
        "acc-1",
        200,
        "notify@pay.com",
        "Monthly Statement",
        "finance",
        Urgency::Digest,
        true,
        false,
        None,
        now - 15 * DAY_SECS,
    );
    record_ledger(
        &storage,
        "ar-mix-old",
        "mixed-old",
        "acc-1",
        "notify@pay.com",
        "Monthly Statement",
        None,
        TriageSource::L2Llm,
        None,
        "finance",
        Urgency::Digest,
        0.95,
        false,
        150,
        500,
        80,
        now - 15 * DAY_SECS,
    );
    for i in 0..3 {
        let mid = format!("mixed-new-{i}");
        seed_message(
            &storage,
            &mid,
            "acc-1",
            201 + i,
            "notify@pay.com",
            "Cashback Offer",
            "promo",
            Urgency::Silent,
            false,
            false,
            None,
            now - i * 1_000,
        );
        record_ledger(
            &storage,
            &format!("ar-mix-new-{i}"),
            &mid,
            "acc-1",
            "notify@pay.com",
            "Cashback Offer",
            None,
            TriageSource::L2Llm,
            None,
            "promo",
            Urgency::Silent,
            0.96,
            false,
            150,
            500,
            80,
            now - i * 1_000,
        );
    }

    // 3. High-risk upgrade to `Instant` -> must route to `approval_queue`.
    for i in 0..3 {
        let mid = format!("vip-{i}");
        seed_message(
            &storage,
            &mid,
            "acc-1",
            300 + i,
            "ceo@partner.org",
            &format!("Contract update {i}"),
            "work",
            Urgency::Instant,
            false,
            false,
            None,
            now - i * 1_200,
        );
        record_ledger(
            &storage,
            &format!("ar-vip-{i}"),
            &mid,
            "acc-1",
            "ceo@partner.org",
            &format!("Contract update {i}"),
            None,
            TriageSource::L2Llm,
            None,
            "work",
            Urgency::Instant,
            0.98,
            false,
            210,
            700,
            90,
            now - i * 1_200,
        );
    }

    // 4. High-risk downgrade to `Silent` on a normally-Digest category (`finance`).
    for i in 0..3 {
        let mid = format!("downgrade-{i}");
        seed_message(
            &storage,
            &mid,
            "acc-1",
            400 + i,
            "advisor@bank.example",
            "Fee reminder",
            "finance",
            Urgency::Silent,
            false,
            false,
            None,
            now - i * 900,
        );
        record_ledger(
            &storage,
            &format!("ar-down-{i}"),
            &mid,
            "acc-1",
            "advisor@bank.example",
            "Fee reminder",
            None,
            TriageSource::L2Llm,
            None,
            "finance",
            Urgency::Silent,
            0.95,
            false,
            190,
            600,
            80,
            now - i * 900,
        );
    }

    let run = storage
        .run_distillation(DistillationTier::Daily, &policy, "02:30", now)
        .expect("daily distill");
    assert!(run.rollback_available);
    assert_eq!(run.rules_created, 1);
    assert!(run.proposals_queued >= 2);

    let rules = storage.list_enabled_hard_rules().expect("rules");
    assert!(rules.iter().any(|r| {
        r.match_type == HardRuleMatchType::ListId
            && r.match_value == "tech.substack.com"
            && r.target_category_id == "newsletter"
    }));
    assert!(!rules.iter().any(|r| r.match_value == "digest@substack.com"));
    assert!(!rules.iter().any(|r| r.match_value == "notify@pay.com"));
    assert!(!rules.iter().any(|r| r.match_value == "ceo@partner.org"));
    assert!(
        !rules
            .iter()
            .any(|r| r.match_value == "advisor@bank.example")
    );

    let pending = storage.list_pending_approvals().expect("pending approvals");
    assert!(pending.len() >= 2);
    assert!(
        pending
            .iter()
            .all(|p| p.kind == ApprovalKind::HighRiskRuleChange)
    );
}

#[test]
fn weekly_pinned_protection_compaction_monthly_profile_and_rollback() {
    let mut storage = Storage::open_in_memory().expect("db");
    let now = 1_780_000_000_i64;
    let policy = BatchedApprovalPolicy::default();
    seed_account(&storage, "acc-1", "me@163.com", now - 60 * DAY_SECS);

    // Seed a `pinned = 1` failing rule AND an unpinned auto-distilled failing rule.
    storage
        .insert_rule(&NewRule {
            id: "rule-pinned-bad".to_owned(),
            match_type: RuleMatchType::Sender,
            match_value: "pinned@alpha.example".to_owned(),
            account_scope: None,
            target_category_id: "promo".to_owned(),
            urgency_override: Some(Urgency::Silent),
            source: RuleSource::UserMark,
            pinned: true,
            priority: 200,
            created_at: now - 20 * DAY_SECS,
        })
        .expect("insert pinned rule");
    storage
        .insert_rule(&NewRule {
            id: "rule-auto-bad".to_owned(),
            match_type: RuleMatchType::Sender,
            match_value: "auto@beta.example".to_owned(),
            account_scope: None,
            target_category_id: "newsletter".to_owned(),
            urgency_override: Some(Urgency::Digest),
            source: RuleSource::DailyDistill,
            pinned: false,
            priority: 100,
            created_at: now - 10 * DAY_SECS,
        })
        .expect("insert auto rule");
    // Seed redundant sender rule subsumed by a domain rule (non-pinned) + a
    // pinned duplicate that must survive Monthly merge.
    storage
        .insert_rule(&NewRule {
            id: "rule-dom-subsumer".to_owned(),
            match_type: RuleMatchType::Domain,
            match_value: "alerts.example".to_owned(),
            account_scope: None,
            target_category_id: "collab".to_owned(),
            urgency_override: Some(Urgency::Digest),
            source: RuleSource::WeeklyDistill,
            pinned: false,
            priority: 120,
            created_at: now - 12 * DAY_SECS,
        })
        .expect("domain subsumer");
    storage
        .insert_rule(&NewRule {
            id: "rule-sender-subsumed".to_owned(),
            match_type: RuleMatchType::Sender,
            match_value: "ci@alerts.example".to_owned(),
            account_scope: None,
            target_category_id: "collab".to_owned(),
            urgency_override: Some(Urgency::Digest),
            source: RuleSource::DailyDistill,
            pinned: false,
            priority: 90,
            created_at: now - 9 * DAY_SECS,
        })
        .expect("subsumed sender rule");
    storage
        .insert_rule(&NewRule {
            id: "rule-pinned-subsumed".to_owned(),
            match_type: RuleMatchType::Sender,
            match_value: "security@alerts.example".to_owned(),
            account_scope: None,
            target_category_id: "collab".to_owned(),
            urgency_override: Some(Urgency::Digest),
            source: RuleSource::UserMark,
            pinned: true,
            priority: 95,
            created_at: now - 9 * DAY_SECS,
        })
        .expect("pinned subsumed rule");

    // Seed failing hits/corrections in 7-day window.
    for (prefix, rule_id, sender, subj_base) in [
        (
            "p",
            "rule-pinned-bad",
            "pinned@alpha.example",
            "Flash Offer",
        ),
        ("a", "rule-auto-bad", "auto@beta.example", "Daily Digest"),
    ] {
        for i in 0..4 {
            let mid = format!("fail-{prefix}-{i}");
            let subj = format!("{subj_base} {i}");
            seed_message(
                &storage,
                &mid,
                "acc-1",
                500 + i + if prefix == "a" { 10 } else { 0 },
                sender,
                &subj,
                "promo",
                Urgency::Silent,
                false,
                false,
                None,
                now - (i + 1) * 3_600,
            );
            record_ledger(
                &storage,
                &format!("ar-fail-{prefix}-{i}"),
                &mid,
                "acc-1",
                sender,
                &subj,
                None,
                TriageSource::L0Rule,
                Some(rule_id),
                "promo",
                Urgency::Silent,
                1.0,
                i < 3, // 75% correction rate
                2,
                0,
                0,
                now - (i + 1) * 3_600,
            );
        }
    }

    // Cross-sender subject template across 3 distinct senders -> Weekly rule.
    for i in 0..3 {
        let sender = format!("receipt{i}@vendor{i}.com");
        let mid = format!("tpl-{i}");
        seed_message(
            &storage,
            &mid,
            "acc-1",
            600 + i,
            &sender,
            &format!("Your Cloud Invoice #90{i}"),
            "finance",
            Urgency::Digest,
            false,
            false,
            None,
            now - i * 4_000,
        );
        record_ledger(
            &storage,
            &format!("ar-tpl-{i}"),
            &mid,
            "acc-1",
            &sender,
            &format!("Your Cloud Invoice #90{i}"),
            None,
            TriageSource::L2Llm,
            None,
            "finance",
            Urgency::Digest,
            0.94,
            false,
            180,
            550,
            75,
            now - i * 4_000,
        );
    }

    // Duplicate `correction_memory` entries -> should compact to 1 active row.
    for (idx, reason) in [
        "short",
        "Always route cloud invoice receipts directly into Finance folder",
        "",
    ]
    .into_iter()
    .enumerate()
    {
        storage
            .insert_correction_memory(&NewCorrectionMemory {
                id: format!("cm-{idx}"),
                from_email: Some("billing@vendor.com".to_owned()),
                from_domain: "vendor.com".to_owned(),
                subject_fingerprint: "cloud invoice".to_owned(),
                user_reason: reason.to_owned(),
                target_category_id: "finance".to_owned(),
                target_urgency: Some(Urgency::Digest),
                created_at: now - i64::try_from(idx).unwrap_or(0) * 1_000,
            })
            .expect("insert correction memory");
    }

    let weekly = storage
        .run_distillation(DistillationTier::Weekly, &policy, "02:30", now)
        .expect("weekly distill");
    assert_eq!(weekly.rules_created, 1);
    assert_eq!(
        weekly.rules_disabled, 0,
        "demote_l0 proposal must await approval before disabling rule"
    );
    assert_eq!(weekly.proposals_queued, 1);
    assert_eq!(
        storage.list_active_correction_memories().expect("cm").len(),
        1
    );

    let rules_after_weekly = storage.list_enabled_hard_rules().expect("rules");
    assert!(
        rules_after_weekly.iter().any(|r| r.id == "rule-pinned-bad"),
        "pinned rule MUST remain enabled and protected"
    );
    assert!(
        rules_after_weekly.iter().any(|r| r.id == "rule-auto-bad"),
        "failing L0 rule MUST remain enabled until `demote_l0` is approved"
    );

    // Monthly cold-start guard: we only have 11 distinct messages (< 30) so
    // profile must NOT be written yet.
    let monthly_cold = storage
        .run_distillation(DistillationTier::Monthly, &policy, "02:30", now)
        .expect("monthly cold-start");
    assert!(
        monthly_cold.summary.contains("cold-start"),
        "expected cold-start notice, got {}",
        monthly_cold.summary
    );
    assert_eq!(monthly_cold.rules_disabled, 1);
    assert!(
        storage
            .list_enabled_hard_rules()
            .expect("pinned survives monthly")
            .iter()
            .any(|r| r.id == "rule-pinned-subsumed")
    );
    assert!(
        storage
            .list_distillation_runs(10)
            .expect("runs")
            .active_profile
            .is_none()
    );
    // Roll back cold-start monthly run so `rule-sender-subsumed` is restored
    // and merged cleanly during the full >=30-msg monthly run below.
    let rb_cold = storage
        .rollback_distillation_run(&monthly_cold.id, now + 1)
        .expect("rollback monthly cold");
    assert_eq!(rb_cold.restored_rules_count, 1);

    // Seed enough messages to exceed 30 distinct messages, including 6 dormant
    // messages from `dormant@marketing.example` that are unopened + archived.
    for i in 0..24 {
        let is_dormant = i < 6;
        let sender = if is_dormant {
            "dormant@marketing.example".to_owned()
        } else {
            format!("colleague{}@team.org", i % 4)
        };
        let cat = if is_dormant { "promo" } else { "order" };
        let urg = if is_dormant {
            Urgency::Silent
        } else {
            Urgency::Digest
        };
        let mid = format!("month-{i}");
        seed_message(
            &storage,
            &mid,
            "acc-1",
            700 + i,
            &sender,
            &format!("Update #{i}"),
            cat,
            urg,
            false,
            false,
            None,
            now - (i + 1) * 7_200,
        );
        if is_dormant {
            storage
                .set_message_list_headers(
                    &mid,
                    None,
                    Some("<https://marketing.example/unsub?id=1>"),
                    Some("List-Unsubscribe=One-Click"),
                )
                .expect("set list headers");
        }
        record_ledger(
            &storage,
            &format!("ar-m-{i}"),
            &mid,
            "acc-1",
            &sender,
            &format!("Update #{i}"),
            None,
            TriageSource::L2Llm,
            None,
            cat,
            urg,
            0.93,
            false,
            210,
            600,
            90,
            now - (i + 1) * 7_200,
        );
        if is_dormant {
            storage
                .record_message_behavior(
                    &mid,
                    MessageBehaviorAction::Archived,
                    now - 1_000,
                )
                .expect("archive dormant");
        } else {
            storage
                .record_message_behavior(
                    &mid,
                    MessageBehaviorAction::Opened,
                    now - 1_000,
                )
                .expect("open order");
        }
    }

    let monthly_full = storage
        .run_distillation(DistillationTier::Monthly, &policy, "02:30", now)
        .expect("monthly full");
    assert_eq!(monthly_full.rules_disabled, 1); // `rule-sender-subsumed` merged away
    assert!(monthly_full.proposals_queued >= 1); // dormant proposal queued

    let runs_resp = storage.list_distillation_runs(10).expect("runs");
    let profile = runs_resp
        .active_profile
        .expect("monthly profile should now be active");
    assert!(profile.token_count > 0 && profile.token_count <= 500);
    assert_eq!(
        storage.get_active_preference_prompt().expect("pref"),
        profile.prompt_text
    );
    assert!(
        storage
            .list_pending_approvals()
            .expect("pending")
            .iter()
            .any(|p| p.kind == ApprovalKind::HighRiskUnsubscribe)
    );

    // Atomic rollback of `monthly_full`: restores `rule-sender-subsumed`,
    // clears newly created profile, sets `rolled_back_at`, blocks duplicate.
    let rb = storage
        .rollback_distillation_run(&monthly_full.id, now + 60)
        .expect("rollback monthly");
    assert!(rb.rolled_back);
    assert_eq!(rb.restored_rules_count, 1);
    assert_eq!(rb.restored_profile_version, None);
    assert!(
        storage
            .list_enabled_hard_rules()
            .expect("rules after rollback")
            .iter()
            .any(|r| r.id == "rule-sender-subsumed")
    );
    assert!(
        storage
            .list_distillation_runs(10)
            .expect("runs after rb")
            .active_profile
            .is_none()
    );
    assert!(matches!(
        storage.rollback_distillation_run(&monthly_full.id, now + 120),
        Err(CoreError::InvalidInput(_))
    ));
}

#[test]
fn thirty_day_realistic_simulation_reaches_70pct_l0_with_zero_missilencing() {
    let mut storage = Storage::open_in_memory().expect("db");
    let start_day = 1_780_000_000_i64 - 30 * DAY_SECS;
    let policy = BatchedApprovalPolicy::default();
    seed_account(&storage, "acc-1", "me@163.com", start_day);

    // Whitelist VIP boss.
    storage
        .upsert_whitelist_entry(&NewWhitelistEntry {
            id: "wl-vip".to_owned(),
            match_type: WhitelistMatchType::Vip,
            match_value: "vip@company.com".to_owned(),
            note: "VIP CTO".to_owned(),
            created_at: start_day,
        })
        .expect("whitelist vip");

    let mut msg_seq = 0_i64;
    let mut mis_silenced = 0_usize;

    let routine_sources = [
        (
            "digest@rustweekly.com",
            "Rust Weekly Issue",
            "newsletter",
            Urgency::Silent,
            Some("rustweekly.com"),
        ),
        (
            "updates@github.com",
            "[org/repo] Build passed",
            "collab",
            Urgency::Digest,
            Some("github.com"),
        ),
        (
            "receipts@billing-saas.io",
            "Your Cloud Receipt",
            "finance",
            Urgency::Digest,
            Some("receipts.billing-saas.io"),
        ),
        (
            "ship@logistics.cn",
            "Package dispatched",
            "order",
            Urgency::Digest,
            Some("tracking.logistics.cn"),
        ),
    ];

    for day in 0..30_i64 {
        let day_ts = start_day + day * DAY_SECS + 3_600;

        // 12 routine messages per day (3 per routine sender) -> exceeds daily
        // sample floor on Day 1 so L0 rules solidify and handle subsequent days.
        for (idx, (sender, subj_prefix, cat, urg, list_id)) in
            routine_sources.iter().enumerate()
        {
            for copy in 0..3 {
                msg_seq += 1;
                let mid = format!("sim-r-{msg_seq}");
                let idx_i64 = i64::try_from(idx).unwrap_or(0);
                let subj =
                    format!("{subj_prefix} #{}", day * 10 + idx_i64 + copy);
                let ts = day_ts + idx_i64 * 60 + copy * 15;
                seed_message(
                    &storage, &mid, "acc-1", msg_seq, sender, &subj, cat, *urg,
                    false, false, *list_id, ts,
                );
                let rules = storage.list_enabled_hard_rules().expect("rules");
                let input = L0EvalInput {
                    account_id: "acc-1",
                    from_email: sender,
                    from_domain: sender.split_once('@').map_or("", |(_, d)| d),
                    list_id: *list_id,
                    subject: &subj,
                };
                if let Some(hit) = evaluate_l0_rules(&rules, &input) {
                    record_ledger(
                        &storage,
                        &format!("ar-sim-{msg_seq}"),
                        &mid,
                        "acc-1",
                        sender,
                        &subj,
                        *list_id,
                        TriageSource::L0Rule,
                        Some(&hit.rule_id),
                        &hit.target_category_id,
                        hit.urgency,
                        1.0,
                        false,
                        2,
                        0,
                        0,
                        ts,
                    );
                } else {
                    record_ledger(
                        &storage,
                        &format!("ar-sim-{msg_seq}"),
                        &mid,
                        "acc-1",
                        sender,
                        &subj,
                        *list_id,
                        TriageSource::L2Llm,
                        None,
                        cat,
                        *urg,
                        0.96,
                        false,
                        240,
                        750,
                        110,
                        ts,
                    );
                }
            }
        }

        // Urgent OTP + VIP message every 3 days — must NEVER be silenced by L0.
        if day % 3 == 0 {
            msg_seq += 1;
            let otp_id = format!("sim-otp-{msg_seq}");
            seed_message(
                &storage,
                &otp_id,
                "acc-1",
                msg_seq,
                "security@auth.example",
                "Your verification code 482910",
                "verification",
                Urgency::Instant,
                false,
                false,
                None,
                day_ts + 500,
            );
            let rules = storage.list_enabled_hard_rules().expect("rules");
            if let Some(hit) = evaluate_l0_rules(
                &rules,
                &L0EvalInput {
                    account_id: "acc-1",
                    from_email: "security@auth.example",
                    from_domain: "auth.example",
                    list_id: None,
                    subject: "Your verification code 482910",
                },
            ) && hit.urgency == Urgency::Silent
            {
                mis_silenced += 1;
            }
            record_ledger(
                &storage,
                &format!("ar-sim-{msg_seq}"),
                &otp_id,
                "acc-1",
                "security@auth.example",
                "Your verification code 482910",
                None,
                TriageSource::L2Llm,
                None,
                "verification",
                Urgency::Instant,
                0.99,
                false,
                190,
                600,
                90,
                day_ts + 500,
            );
        }

        let distill_ts = day_ts + 3_600;
        storage
            .run_distillation(
                DistillationTier::Daily,
                &policy,
                "02:30",
                distill_ts,
            )
            .expect("sim daily");
        if (day + 1) % 7 == 0 {
            storage
                .run_distillation(
                    DistillationTier::Weekly,
                    &policy,
                    "02:30",
                    distill_ts + 60,
                )
                .expect("sim weekly");
        }
    }

    let end_ts = start_day + 30 * DAY_SECS;
    storage
        .run_distillation(DistillationTier::Monthly, &policy, "02:30", end_ts)
        .expect("sim monthly");

    let stats_30d = storage.get_analysis_stats(30, end_ts).expect("30d stats");
    assert_eq!(mis_silenced, 0, "urgent/OTP emails must never be silenced");
    assert!(
        stats_30d.l0_hit_rate >= 0.70,
        "expected >= 70% 30-day L0 hit rate after distillation, got {:.3} ({}/{})",
        stats_30d.l0_hit_rate,
        stats_30d.l0_rule_hits,
        stats_30d.total_analyzed
    );
    assert!(stats_30d.estimated_tokens_saved > 0);
}

#[test]
fn cleanup_guard_outbox_idempotency_and_os_auth_fail_closed() {
    let mut storage = Storage::open_in_memory().expect("db");
    let now = 1_780_000_000_i64;
    seed_account(&storage, "acc-a", "a@163.com", now);
    seed_account(&storage, "acc-b", "b@qq.com", now);

    // Whitelist `vip.org` domain + exact `safe@partner.com` sender.
    storage
        .upsert_whitelist_entry(&NewWhitelistEntry {
            id: "wl-dom".to_owned(),
            match_type: WhitelistMatchType::Domain,
            match_value: "vip.org".to_owned(),
            note: "VIP domain".to_owned(),
            created_at: now,
        })
        .expect("wl dom");
    storage
        .upsert_whitelist_entry(&NewWhitelistEntry {
            id: "wl-sender".to_owned(),
            match_type: WhitelistMatchType::Sender,
            match_value: "safe@partner.com".to_owned(),
            note: "Partner".to_owned(),
            created_at: now,
        })
        .expect("wl sender");

    // Seed candidate messages across two accounts:
    // - m-star-wl: BOTH starred AND whitelisted -> must count ONLY once (as starred!)
    // - m-wl: unstarred + whitelisted -> excluded_whitelist
    // - m-a1, m-a2 (acc-a) and m-b1 (acc-b): eligible promo mails
    // - m-trash-star & m-trash-ok: in trash folder for expunge tests
    seed_message(
        &storage,
        "m-star-wl",
        "acc-a",
        1,
        "ceo@vip.org",
        "Star+WL",
        "promo",
        Urgency::Silent,
        true,
        true,
        None,
        now - 10 * DAY_SECS,
    );
    seed_message(
        &storage,
        "m-wl",
        "acc-a",
        2,
        "safe@partner.com",
        "WL only",
        "promo",
        Urgency::Silent,
        true,
        false,
        None,
        now - 10 * DAY_SECS,
    );
    seed_message(
        &storage,
        "m-a1",
        "acc-a",
        3,
        "spam1@ads.example",
        "Deal 1",
        "promo",
        Urgency::Silent,
        true,
        false,
        None,
        now - 10 * DAY_SECS,
    );
    seed_message(
        &storage,
        "m-a2",
        "acc-a",
        4,
        "spam1@ads.example",
        "Deal 2",
        "promo",
        Urgency::Silent,
        true,
        false,
        None,
        now - 9 * DAY_SECS,
    );
    seed_message(
        &storage,
        "m-b1",
        "acc-b",
        5,
        "spam2@ads.example",
        "Deal 3",
        "promo",
        Urgency::Silent,
        true,
        false,
        None,
        now - 8 * DAY_SECS,
    );
    seed_message(
        &storage,
        "m-trash-ok",
        "acc-a",
        6,
        "junk@ads.example",
        "Old Trash",
        "promo",
        Urgency::Silent,
        true,
        false,
        None,
        now - 12 * DAY_SECS,
    );
    seed_message(
        &storage,
        "m-trash-will-star",
        "acc-a",
        7,
        "junk@ads.example",
        "Will Be Starred",
        "promo",
        Urgency::Silent,
        true,
        false,
        None,
        now - 12 * DAY_SECS,
    );
    storage
        .set_message_folder_role("m-trash-ok", "trash")
        .expect("trash role 1");
    storage
        .set_message_folder_role("m-trash-will-star", "trash")
        .expect("trash role 2");

    let audits_before = storage.count_audit_logs().expect("audits");

    // 1. `plan_cleanup` must remain strictly read-only and never double-count.
    let plan = storage
        .plan_cleanup(
            &PlanCleanupRequest {
                scope: CleanupScope::Category,
                account_id: None,
                category_id: Some("promo".to_owned()),
                message_ids: None,
                older_than_days: None,
                sender_email: None,
                unread_only: None,
                read_only: None,
                action: CleanupAction::Trash,
            },
            now,
        )
        .expect("plan promo trash");
    assert_eq!(plan.candidate_count, 5);
    assert_eq!(plan.excluded_starred_count, 1);
    assert_eq!(plan.excluded_whitelist_count, 1);
    assert_eq!(plan.eligible_count, 3);
    assert_eq!(
        plan.eligible_count
            + plan.excluded_starred_count
            + plan.excluded_whitelist_count,
        plan.candidate_count
    );
    assert!(!plan.requires_approval_queue);
    assert_eq!(plan.top_senders[0].sender_email, "spam1@ads.example");
    assert_eq!(plan.top_senders[0].count, 2);
    assert_eq!(
        storage.count_audit_logs().expect("audits unchanged"),
        audits_before
    );
    assert!(
        storage
            .list_mutations(None)
            .expect("no mutations")
            .is_empty()
    );

    let expunge_plan = storage
        .plan_cleanup(
            &PlanCleanupRequest {
                scope: CleanupScope::Trash,
                account_id: None,
                category_id: None,
                message_ids: None,
                older_than_days: None,
                sender_email: None,
                unread_only: None,
                read_only: None,
                action: CleanupAction::Expunge,
            },
            now,
        )
        .expect("plan trash expunge");
    assert!(expunge_plan.requires_approval_queue);
    assert!(expunge_plan.warning.is_some());

    // 2. `execute_cleanup` defense-in-depth rejects protected messages and
    //    splits `mutation_queue` batches per account for eligible `trash`.
    let mut mixed_req_ids = plan.eligible_message_ids;
    mixed_req_ids.push("m-star-wl".to_owned());
    mixed_req_ids.push("m-wl".to_owned());
    let exec_res = storage
        .execute_cleanup(
            &ExecuteCleanupRequest {
                action: CleanupAction::Trash,
                message_ids: mixed_req_ids,
                reason: Some("promo cleanup".to_owned()),
                urgent_interactive: None,
            },
            &BatchedApprovalPolicy::default(),
            "10:00",
            now,
        )
        .expect("execute trash");
    assert_eq!(exec_res.status, CleanupExecutionStatus::Partial);
    assert_eq!(exec_res.affected_count, 3);
    assert_eq!(exec_res.errors.len(), 2);

    let mutations = storage.list_mutations(None).expect("mutations");
    assert_eq!(mutations.len(), 2, "must split mutations per account");
    assert_ne!(mutations[0].idempotency_key, mutations[1].idempotency_key);

    // 3. `expunge` MUST force `approval_queue` even with `urgentInteractive: true`.
    let service_deny =
        new_service_with_auth(storage, MockOsAuthVerifier::deny());
    let expunge_res = service_deny
        .execute_cleanup(&ExecuteCleanupRequest {
            action: CleanupAction::Expunge,
            message_ids: vec![
                "m-trash-ok".to_owned(),
                "m-trash-will-star".to_owned(),
            ],
            reason: Some("empty trash".to_owned()),
            urgent_interactive: Some(true),
        })
        .expect("execute expunge -> queued");
    assert_eq!(expunge_res.status, CleanupExecutionStatus::QueuedForReview);
    assert_eq!(expunge_res.affected_count, 0);
    let proposal_id =
        expunge_res.queued_proposal_id.expect("queued proposal id");

    // 4. Explicit human click approval executes even without OS auth prompt.
    let approved_batch = service_deny
        .resolve_approval_batch(&ResolveApprovalBatchRequest {
            decisions: vec![ApprovalDecisionDto {
                proposal_id,
                approved: true,
                reviewer_note: Some("user clicked approve".to_owned()),
            }],
        })
        .expect("resolve human click approve");
    assert_eq!(
        approved_batch.results[0].status,
        BatchApprovalResultStatus::Executed
    );
    assert!(!approved_batch.results[0].os_auth_verified);
    assert!(
        service_deny
            .list_pending_approvals()
            .expect("cleared")
            .is_empty()
    );

    // Verify `m-trash-ok` and `m-trash-will-star` were expunged locally once approved.
    assert!(matches!(
        service_deny.get_message_detail("m-trash-ok"),
        Err(CoreError::NotFound(_))
    ));
    assert!(matches!(
        service_deny.get_message_detail("m-trash-will-star"),
        Err(CoreError::NotFound(_))
    ));
}

#[test]
fn resolve_approval_batch_os_auth_allowed_error_and_outbox_lifecycle() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("cleanup.db");
    let now = 1_780_000_000_i64;

    {
        let s = Storage::open(&db_path).expect("open");
        seed_account(&s, "acc-1", "me@163.com", now);
        seed_message(
            &s,
            "m-exp-1",
            "acc-1",
            51,
            "ads@spam.io",
            "Trash 1",
            "promo",
            Urgency::Silent,
            true,
            false,
            None,
            now - DAY_SECS,
        );
        seed_message(
            &s,
            "m-exp-star",
            "acc-1",
            52,
            "vip@protected.org",
            "Trash 2",
            "promo",
            Urgency::Silent,
            true,
            false,
            None,
            now - DAY_SECS,
        );
        s.set_message_folder_role("m-exp-1", "trash")
            .expect("trash 1");
        s.set_message_folder_role("m-exp-star", "trash")
            .expect("trash 2");
    }

    // Queue expunge, test human click approval (0 OS auth calls).
    let err_auth = MockOsAuthVerifier::error();
    let svc_err = new_service_with_auth(
        Storage::open(&db_path).expect("open"),
        err_auth.clone(),
    );
    let queued = svc_err
        .execute_cleanup(&ExecuteCleanupRequest {
            action: CleanupAction::Expunge,
            message_ids: vec!["m-exp-1".to_owned(), "m-exp-star".to_owned()],
            reason: None,
            urgent_interactive: None,
        })
        .expect("queue expunge");
    let pid = queued.queued_proposal_id.expect("proposal id");
    drop(svc_err);

    // Whitelist `vip@protected.org` AFTER expunge was queued to prove approved
    // execution re-evaluates CleanupGuard and skips newly protected messages!
    {
        let s = Storage::open(&db_path).expect("open");
        s.upsert_whitelist_entry(&NewWhitelistEntry {
            id: "wl-exp-star".to_owned(),
            match_type: WhitelistMatchType::Vip,
            match_value: "vip@protected.org".to_owned(),
            note: "newly protected after queue".to_owned(),
            created_at: now,
        })
        .expect("wl");
    }

    let allow_auth = MockOsAuthVerifier::allow();
    let svc_ok = new_service_with_auth(
        Storage::open(&db_path).expect("open"),
        allow_auth.clone(),
    );
    let res_ok = svc_ok
        .resolve_approval_batch(&ResolveApprovalBatchRequest {
            decisions: vec![ApprovalDecisionDto {
                proposal_id: pid,
                approved: true,
                reviewer_note: Some("confirmed".to_owned()),
            }],
        })
        .expect("resolve approved");
    assert_eq!(
        res_ok.results[0].status,
        BatchApprovalResultStatus::Executed
    );
    assert!(!res_ok.results[0].os_auth_verified);
    assert_eq!(allow_auth.call_count(), 0);
    assert_eq!(err_auth.call_count(), 0);
    assert!(svc_ok.list_pending_approvals().expect("empty").is_empty());
    // `m-exp-star` was protected on re-check so it stays readable/unexpunged.
    assert!(svc_ok.get_message_detail("m-exp-star").is_ok());

    // Verify expunge outbox mutation contains only `m-exp-1`, duplicate
    // idempotency_key is ignored, crash recovery resets in_flight -> pending,
    // and exponential backoff promotes to dead_letter after max_retries.
    let mutations = svc_ok.list_mutations(None).expect("mutations");
    assert_eq!(mutations.len(), 1);
    let m = &mutations[0];
    assert_eq!(m.message_ids, vec!["m-exp-1".to_owned()]);
    let dup = svc_ok
        .enqueue_mutation_idempotent(
            &m.idempotency_key,
            &m.account_id,
            &m.source_folder,
            m.action,
            &m.message_ids,
            &m.remote_uids,
            m.audit_id.as_deref(),
        )
        .expect("dup check");
    assert!(dup.is_none(), "duplicate idempotency_key must be ignored");

    // Claim -> simulate crash (in_flight) -> recover -> fail until dead_letter.
    let claimed = svc_ok
        .claim_next_due_mutation_for_account("acc-1")
        .expect("claim")
        .expect("row");
    assert_eq!(claimed.id, m.id);
    assert_eq!(svc_ok.recover_in_flight_mutations().expect("recover"), 1);

    let max_retries = claimed.max_retries;
    drop(svc_ok);
    let mut st = Storage::open(&db_path).expect("open");
    for attempt in 1..=max_retries {
        let future = now + i64::from(attempt) * 400 + 4_000_000_000;
        let row = st
            .claim_next_due_mutation_for_account("acc-1", future)
            .expect("claim with future")
            .expect("claimed");
        let status = st
            .mark_mutation_failed(&row.id, &format!("err {attempt}"), future)
            .expect("fail");
        if attempt < max_retries {
            assert_eq!(
                status,
                tuulik_core::MutationStatus::Pending,
                "attempt {attempt} should backoff cleanly"
            );
        } else {
            assert_eq!(status, tuulik_core::MutationStatus::DeadLetter);
        }
    }
    let final_rows = st.list_mutations(None).expect("final");
    assert_eq!(
        final_rows[0].status,
        tuulik_core::MutationStatus::DeadLetter
    );
    assert_eq!(final_rows[0].retry_count, max_retries);
}

#[test]
fn resolve_approval_batch_applies_approved_distillation_rule() {
    let storage = Storage::open_in_memory().expect("db");
    let now = 1_780_000_000_i64;
    seed_account(&storage, "acc-1", "me@163.com", now - DAY_SECS);
    for i in 0..3 {
        let mid = format!("dist-vip-{i}");
        seed_message(
            &storage,
            &mid,
            "acc-1",
            900 + i,
            "oncall@pager.example",
            &format!("Incident #{i}"),
            "work",
            Urgency::Instant,
            false,
            false,
            None,
            now - i * 600,
        );
        record_ledger(
            &storage,
            &format!("ar-dvip-{i}"),
            &mid,
            "acc-1",
            "oncall@pager.example",
            &format!("Incident #{i}"),
            None,
            TriageSource::L2Llm,
            None,
            "work",
            Urgency::Instant,
            0.98,
            false,
            200,
            600,
            90,
            now - i * 600,
        );
    }

    let auth = MockOsAuthVerifier::allow();
    let svc = new_service_with_auth(storage, auth.clone());
    let run = svc
        .run_distillation_at(DistillationTier::Daily, "02:30", now)
        .expect("daily run");
    assert_eq!(run.proposals_queued, 1);

    let pending = svc.list_pending_approvals().expect("pending");
    assert_eq!(pending.len(), 1);
    let pid = pending[0].id.clone();

    let resolved = svc
        .resolve_approval_batch(&ResolveApprovalBatchRequest {
            decisions: vec![ApprovalDecisionDto {
                proposal_id: pid,
                approved: true,
                reviewer_note: Some("enable pager instant rule".to_owned()),
            }],
        })
        .expect("resolve rule proposal");
    assert_eq!(
        resolved.results[0].status,
        BatchApprovalResultStatus::Executed
    );
    assert!(!resolved.results[0].os_auth_verified);
    assert_eq!(auth.call_count(), 0);

    let rules = svc.list_rules().expect("rules");
    assert!(
        rules
            .hard_rules
            .iter()
            .any(|r| r.match_value == "oncall@pager.example")
    );
}

#[test]
fn weekly_demote_l0_requires_approval_reject_keeps_enabled_approve_disables() {
    let storage = Storage::open_in_memory().expect("db");
    let now = 1_780_000_000_i64;
    seed_account(&storage, "acc-1", "me@163.com", now - DAY_SECS);
    storage
        .insert_rule(&NewRule {
            id: "rule-failing".to_owned(),
            match_type: RuleMatchType::Sender,
            match_value: "noisy@beta.example".to_owned(),
            account_scope: None,
            target_category_id: "promo".to_owned(),
            urgency_override: Some(Urgency::Silent),
            source: RuleSource::DailyDistill,
            pinned: false,
            priority: 100,
            created_at: now - 5 * DAY_SECS,
        })
        .expect("seed rule");
    for i in 0..4 {
        let mid = format!("demote-{i}");
        seed_message(
            &storage,
            &mid,
            "acc-1",
            300 + i,
            "noisy@beta.example",
            &format!("Digest #{i}"),
            "promo",
            Urgency::Silent,
            false,
            false,
            None,
            now - (i + 1) * 3_600,
        );
        record_ledger(
            &storage,
            &format!("ar-demote-{i}"),
            &mid,
            "acc-1",
            "noisy@beta.example",
            &format!("Digest #{i}"),
            None,
            TriageSource::L0Rule,
            Some("rule-failing"),
            "promo",
            Urgency::Silent,
            1.0,
            i < 3,
            2,
            0,
            0,
            now - (i + 1) * 3_600,
        );
    }

    let svc = new_service_with_auth(storage, MockOsAuthVerifier::allow());
    let run1 = svc
        .run_distillation_at(DistillationTier::Weekly, "02:30", now)
        .expect("weekly 1");
    assert_eq!(run1.rules_disabled, 0);
    assert_eq!(run1.proposals_queued, 1);
    assert!(
        svc.list_rules()
            .expect("rules")
            .hard_rules
            .iter()
            .any(|r| r.id == "rule-failing" && r.enabled),
        "rule must stay enabled while awaiting demote_l0 approval"
    );

    let pending1 = svc.list_pending_approvals().expect("pending 1");
    assert_eq!(pending1.len(), 1);
    let rej = svc
        .resolve_approval_batch(&ResolveApprovalBatchRequest {
            decisions: vec![ApprovalDecisionDto {
                proposal_id: pending1[0].id.clone(),
                approved: false,
                reviewer_note: Some("keep rule active".to_owned()),
            }],
        })
        .expect("reject demote_l0");
    assert_eq!(rej.results[0].status, BatchApprovalResultStatus::Rejected);
    assert!(
        svc.list_rules()
            .expect("rules")
            .hard_rules
            .iter()
            .any(|r| r.id == "rule-failing" && r.enabled),
        "rejecting demote_l0 must keep rule enabled"
    );

    let run2 = svc
        .run_distillation_at(DistillationTier::Weekly, "02:30", now + 60)
        .expect("weekly 2");
    assert_eq!(run2.rules_disabled, 0);
    assert_eq!(run2.proposals_queued, 1);
    let pending2 = svc.list_pending_approvals().expect("pending 2");
    let app = svc
        .resolve_approval_batch(&ResolveApprovalBatchRequest {
            decisions: vec![ApprovalDecisionDto {
                proposal_id: pending2[0].id.clone(),
                approved: true,
                reviewer_note: Some("disable rule".to_owned()),
            }],
        })
        .expect("approve demote_l0");
    assert_eq!(app.results[0].status, BatchApprovalResultStatus::Executed);
    assert!(
        !svc.list_rules()
            .expect("rules")
            .hard_rules
            .iter()
            .any(|r| r.id == "rule-failing"),
        "approving demote_l0 must disable rule (omitted from active list_rules)"
    );
}

#[test]
fn monthly_rollback_non_latest_profile_keeps_only_latest_active() {
    let mut storage = Storage::open_in_memory().expect("db");
    let policy = BatchedApprovalPolicy::default();
    let now = 1_780_000_000_i64;
    seed_account(&storage, "acc-1", "me@163.com", now - 20 * DAY_SECS);
    for i in 0..32 {
        let mid = format!("prof-{i}");
        seed_message(
            &storage,
            &mid,
            "acc-1",
            100 + i,
            &format!("peer{}@team.org", i % 5),
            &format!("Project Update #{i}"),
            "work",
            Urgency::Digest,
            false,
            false,
            None,
            now - (i + 1) * 3_600,
        );
        record_ledger(
            &storage,
            &format!("ar-prof-{i}"),
            &mid,
            "acc-1",
            &format!("peer{}@team.org", i % 5),
            &format!("Project Update #{i}"),
            None,
            TriageSource::L2Llm,
            None,
            "work",
            Urgency::Digest,
            0.94,
            false,
            150,
            500,
            60,
            now - (i + 1) * 3_600,
        );
    }

    let _m1 = storage
        .run_distillation(DistillationTier::Monthly, &policy, "02:30", now)
        .expect("v1");
    let m2 = storage
        .run_distillation(DistillationTier::Monthly, &policy, "02:30", now + 60)
        .expect("v2");
    let _m3 = storage
        .run_distillation(
            DistillationTier::Monthly,
            &policy,
            "02:30",
            now + 120,
        )
        .expect("v3");
    assert_eq!(storage.count_active_user_profiles().expect("active v3"), 1);

    // Rolling back v2 while v3 is active must keep v3 active (no dual-active!).
    let rb2 = storage
        .rollback_distillation_run(&m2.id, now + 180)
        .expect("rollback v2");
    assert!(rb2.rolled_back);
    assert_eq!(rb2.restored_profile_version, None);
    assert_eq!(
        storage
            .count_active_user_profiles()
            .expect("still 1 active"),
        1
    );
    let runs = storage.list_distillation_runs(10).expect("runs");
    assert_eq!(runs.active_profile.expect("active v3").version, 3);
}

#[test]
fn cleanup_excludes_already_in_target_and_deterministic_replay_is_noop() {
    let mut storage = Storage::open_in_memory().expect("db");
    let policy = BatchedApprovalPolicy::default();
    let now = 1_780_000_000_i64;
    seed_account(&storage, "acc-1", "me@163.com", now - DAY_SECS);
    seed_message(
        &storage,
        "m-arch-1",
        "acc-1",
        101,
        "ads@promo.example",
        "Promo 1",
        "promo",
        Urgency::Silent,
        true,
        false,
        None,
        now - DAY_SECS,
    );
    seed_message(
        &storage,
        "m-arch-2",
        "acc-1",
        102,
        "ads@promo.example",
        "Promo 2",
        "promo",
        Urgency::Silent,
        true,
        false,
        None,
        now - DAY_SECS,
    );

    // Execute Archive on `m-arch-1`.
    let exec1 = storage
        .execute_cleanup(
            &ExecuteCleanupRequest {
                action: CleanupAction::Archive,
                message_ids: vec!["m-arch-1".to_owned()],
                reason: Some("archive promo".to_owned()),
                urgent_interactive: None,
            },
            &policy,
            "10:00",
            now,
        )
        .expect("archive m-arch-1");
    assert_eq!(exec1.affected_count, 1);

    // `plan_cleanup(Category, Archive)` must exclude already-archived `m-arch-1`.
    let plan = storage
        .plan_cleanup(
            &PlanCleanupRequest {
                scope: CleanupScope::Category,
                account_id: None,
                category_id: Some("promo".to_owned()),
                message_ids: None,
                older_than_days: None,
                sender_email: None,
                unread_only: None,
                read_only: None,
                action: CleanupAction::Archive,
            },
            now + 10,
        )
        .expect("plan promo archive");
    assert_eq!(plan.eligible_message_ids, vec!["m-arch-2".to_owned()]);

    // Simulate outbox completion for `m-arch-1`'s mutation.
    let muts_before = storage.list_mutations(None).expect("muts");
    assert_eq!(muts_before.len(), 1);
    let claimed = storage
        .claim_next_due_mutation_for_account("acc-1", now + 20)
        .expect("claim")
        .expect("claimed");
    assert!(
        storage
            .mark_mutation_completed(&claimed.id, now + 30)
            .expect("complete")
    );
    let audits_before = storage.count_audit_logs().expect("audits");
    let beh_before = storage
        .list_message_behaviors("m-arch-1")
        .expect("behaviors")
        .len();

    // Replay `execute_cleanup(Archive, ["m-arch-1"])` after outbox completion:
    // must be a complete no-op with 0 duplicate mutations, behaviors, or audits.
    let replay = storage
        .execute_cleanup(
            &ExecuteCleanupRequest {
                action: CleanupAction::Archive,
                message_ids: vec!["m-arch-1".to_owned()],
                reason: Some("replay".to_owned()),
                urgent_interactive: None,
            },
            &policy,
            "10:00",
            now + 40,
        )
        .expect("replay after completion");
    assert_eq!(replay.status, CleanupExecutionStatus::Completed);
    assert_eq!(replay.affected_count, 0);
    assert!(replay.errors.is_empty());
    assert_eq!(storage.list_mutations(None).expect("still 1").len(), 1);
    assert_eq!(
        storage
            .list_message_behaviors("m-arch-1")
            .expect("no dup beh")
            .len(),
        beh_before
    );
    assert_eq!(
        storage.count_audit_logs().expect("no dup audit"),
        audits_before
    );

    // Even if `folder_role` is forced back to `inbox` with valid UID, the
    // deterministic `(cleanup, acc-1, INBOX, archive, [m-arch-1])` idempotency
    // key still hits `UNIQUE(idempotency_key)` and produces zero duplicates.
    storage
        .set_message_folder_role("m-arch-1", "inbox")
        .expect("reset role");
    storage
        .set_message_remote_location("m-arch-1", "INBOX", Some(101), true)
        .expect("reset loc");
    let key_replay = storage
        .execute_cleanup(
            &ExecuteCleanupRequest {
                action: CleanupAction::Archive,
                message_ids: vec!["m-arch-1".to_owned()],
                reason: Some("idempotency key hit".to_owned()),
                urgent_interactive: None,
            },
            &policy,
            "10:00",
            now + 50,
        )
        .expect("idempotency key replay");
    assert_eq!(key_replay.affected_count, 0);
    assert_eq!(storage.list_mutations(None).expect("still 1").len(), 1);
    assert_eq!(
        storage
            .list_message_behaviors("m-arch-1")
            .expect("no dup beh 2")
            .len(),
        beh_before
    );
}

#[test]
fn cleanup_splits_by_account_and_source_folder_and_expunge_fail_closed_without_valid_uid()
 {
    let storage = Storage::open_in_memory().expect("db");
    let now = 1_780_000_000_i64;
    seed_account(&storage, "acc-1", "me@163.com", now - DAY_SECS);
    seed_message(
        &storage,
        "m-inbox-10",
        "acc-1",
        10,
        "spam@ads.example",
        "Inbox Spam",
        "promo",
        Urgency::Silent,
        true,
        false,
        None,
        now - DAY_SECS,
    );
    seed_message(
        &storage,
        "m-archive-10",
        "acc-1",
        20,
        "spam@ads.example",
        "Archive Spam",
        "promo",
        Urgency::Silent,
        true,
        false,
        None,
        now - DAY_SECS,
    );
    storage
        .set_message_remote_location("m-archive-10", "Archive", Some(20), true)
        .expect("archive remote loc");

    let svc = new_service_with_auth(storage, MockOsAuthVerifier::allow());

    // Moving messages from two distinct IMAP folders under one account must
    // split `mutation_queue` by `(account_id, source_folder)` and invalidate
    // `remote_uid_valid` until COPYUID or target sync resolves new Trash UIDs.
    let trash_res = svc
        .execute_cleanup(&ExecuteCleanupRequest {
            action: CleanupAction::Trash,
            message_ids: vec![
                "m-inbox-10".to_owned(),
                "m-archive-10".to_owned(),
            ],
            reason: None,
            urgent_interactive: None,
        })
        .expect("execute trash");
    assert_eq!(trash_res.affected_count, 2);

    let muts = svc.list_mutations(None).expect("mutations");
    assert_eq!(muts.len(), 2, "must split by (account_id, source_folder)");
    let inbox_mut = muts
        .iter()
        .find(|m| m.source_folder == "INBOX")
        .expect("INBOX batch");
    let archive_mut = muts
        .iter()
        .find(|m| m.source_folder == "Archive")
        .expect("Archive batch");
    assert_eq!(inbox_mut.remote_uids, vec![10]);
    assert_eq!(archive_mut.remote_uids, vec![20]);
    assert_eq!(
        svc.get_message_remote_location("m-inbox-10")
            .expect("loc")
            .expect("some"),
        ("INBOX".to_owned(), 10, false)
    );

    // Queue `expunge` BEFORE destination Trash UID is verified -> approval MUST
    // fail closed without expunging or guessing INBOX UID inside Trash.
    let exp_q = svc
        .execute_cleanup(&ExecuteCleanupRequest {
            action: CleanupAction::Expunge,
            message_ids: vec!["m-inbox-10".to_owned()],
            reason: Some("premature expunge".to_owned()),
            urgent_interactive: None,
        })
        .expect("queue expunge");
    let proposal_id = exp_q.queued_proposal_id.expect("proposal id");
    let early_res = svc
        .resolve_approval_batch(&ResolveApprovalBatchRequest {
            decisions: vec![ApprovalDecisionDto {
                proposal_id: proposal_id.clone(),
                approved: true,
                reviewer_note: None,
            }],
        })
        .expect("resolve before COPYUID");
    assert_eq!(
        early_res.results[0].status,
        BatchApprovalResultStatus::Failed
    );
    assert!(early_res.results[0].message.contains("fail-closed"));
    assert_eq!(
        svc.list_pending_approvals().expect("still pending").len(),
        1
    );

    // Now record RFC 4315 COPYUID `10 -> 500` in `Trash`.
    svc.record_remote_folder_move(
        "acc-1",
        &["m-inbox-10".to_owned()],
        &[10],
        "Trash",
        &BTreeMap::from([(10_u32, 500_u32)]),
    )
    .expect("record move copyuid");
    assert_eq!(
        svc.get_message_remote_location("m-inbox-10")
            .expect("loc")
            .expect("some"),
        ("Trash".to_owned(), 500, true)
    );

    // Approval now succeeds and enqueues `Expunge` with `source_folder = Trash`
    // and destination Trash UID `[500]`.
    let ok_res = svc
        .resolve_approval_batch(&ResolveApprovalBatchRequest {
            decisions: vec![ApprovalDecisionDto {
                proposal_id,
                approved: true,
                reviewer_note: Some("verified Trash UID".to_owned()),
            }],
        })
        .expect("resolve after COPYUID");
    assert_eq!(
        ok_res.results[0].status,
        BatchApprovalResultStatus::Executed
    );
    let all_muts = svc.list_mutations(None).expect("all muts");
    let exp_mut = all_muts
        .iter()
        .find(|m| m.action == tuulik_core::MutationAction::Expunge)
        .expect("expunge mutation");
    assert_eq!(exp_mut.source_folder, "Trash");
    assert_eq!(exp_mut.remote_uids, vec![500]);
}

#[test]
fn stats_u128_precision_and_approval_rule_scoping_and_unsub_dedup() {
    let storage = Storage::open_in_memory().expect("db");
    let now = 1_780_000_000_i64;
    seed_account(&storage, "acc-1", "one@163.com", now - DAY_SECS);
    seed_account(&storage, "acc-2", "two@qq.com", now - DAY_SECS);

    // 3 L2 records totaling 10 tokens + 3 L0 hits: integer average truncation
    // would produce `3 * (10 / 3) = 9`, whereas multiply-before-divide yields `10`.
    for i in 0..3 {
        let mid = format!("l2-{i}");
        let tokens = if i == 2 { 4 } else { 3 };
        seed_message(
            &storage,
            &mid,
            "acc-1",
            10 + i,
            "peer@team.org",
            &format!("Msg {i}"),
            "work",
            Urgency::Digest,
            false,
            false,
            None,
            now - i * 60,
        );
        record_ledger(
            &storage,
            &format!("ar-l2-{i}"),
            &mid,
            "acc-1",
            "peer@team.org",
            &format!("Msg {i}"),
            None,
            TriageSource::L2Llm,
            None,
            "work",
            Urgency::Digest,
            0.9,
            false,
            100,
            tokens,
            0,
            now - i * 60,
        );
    }
    for i in 0..3 {
        let mid = format!("l0-{i}");
        seed_message(
            &storage,
            &mid,
            "acc-1",
            20 + i,
            "fast@team.org",
            &format!("Fast {i}"),
            "work",
            Urgency::Digest,
            false,
            false,
            None,
            now - i * 60,
        );
        record_ledger(
            &storage,
            &format!("ar-l0-{i}"),
            &mid,
            "acc-1",
            "fast@team.org",
            &format!("Fast {i}"),
            None,
            TriageSource::L0Rule,
            Some("r-x"),
            "work",
            Urgency::Digest,
            1.0,
            false,
            1,
            0,
            0,
            now - i * 60,
        );
    }
    let stats = storage.get_analysis_stats(7, now + 60).expect("stats");
    assert_eq!(stats.estimated_tokens_saved, 10);

    // Verify `account_scope IS ?` isolation and `suggest_unsub` rule dedup.
    storage
        .insert_rule(&NewRule {
            id: "rule-acc2-keep".to_owned(),
            match_type: RuleMatchType::Sender,
            match_value: "shared@news.example".to_owned(),
            account_scope: Some("acc-2".to_owned()),
            target_category_id: "newsletter".to_owned(),
            urgency_override: Some(Urgency::Digest),
            source: RuleSource::DailyDistill,
            pinned: false,
            priority: 100,
            created_at: now - 200,
        })
        .expect("rule acc-2");
    storage
        .insert_rule(&NewRule {
            id: "rule-acc1-replace".to_owned(),
            match_type: RuleMatchType::Sender,
            match_value: "shared@news.example".to_owned(),
            account_scope: Some("acc-1".to_owned()),
            target_category_id: "newsletter".to_owned(),
            urgency_override: Some(Urgency::Digest),
            source: RuleSource::DailyDistill,
            pinned: false,
            priority: 100,
            created_at: now - 200,
        })
        .expect("rule acc-1");
    storage
        .insert_distillation_run(&tuulik_core::NewDistillationRun {
            id: "run-unsub-test".to_owned(),
            tier: DistillationTier::Monthly,
            window_start: now - 30 * DAY_SECS,
            window_end: now,
            status: tuulik_core::DistillationStatus::Completed,
            stats_json: "{}".to_owned(),
            started_at: now,
            finished_at: Some(now),
        })
        .expect("insert run");
    let unsub_payload = serde_json::json!({
        "proposalType": "suggest_unsub",
        "distillationProposalId": "dp-1",
        "runId": "run-unsub-test",
        "accountScope": "acc-1",
        "targetCategoryId": "newsletter",
        "senderEmail": "shared@news.example"
    })
    .to_string();
    storage
        .enqueue_approval(&tuulik_core::NewApprovalProposal {
            id: "prop-unsub-dedup".to_owned(),
            kind: ApprovalKind::HighRiskUnsubscribe,
            title: "Unsub shared@news.example".to_owned(),
            affected_count: 5,
            source: tuulik_core::ApprovalSource::DaemonDistill,
            payload_json: unsub_payload,
            urgent_interactive: false,
            created_at: "2026-06-01T00:00:00Z".to_owned(),
            scheduled_window: Some("02:30".to_owned()),
        })
        .expect("insert approval");

    let svc = new_service_with_auth(storage, MockOsAuthVerifier::allow());
    let resolved = svc
        .resolve_approval_batch(&ResolveApprovalBatchRequest {
            decisions: vec![ApprovalDecisionDto {
                proposal_id: "prop-unsub-dedup".to_owned(),
                approved: true,
                reviewer_note: None,
            }],
        })
        .expect("resolve unsub");
    assert_eq!(
        resolved.results[0].status,
        BatchApprovalResultStatus::Approved
    );

    let rules = svc.list_rules().expect("rules").hard_rules;
    assert!(
        rules.iter().any(|r| r.id == "rule-acc2-keep" && r.enabled),
        "other account_scope rule must stay untouched"
    );
    assert!(
        !rules.iter().any(|r| r.id == "rule-acc1-replace"),
        "same account_scope old rule must be superseded and disabled by suggest_unsub"
    );
    assert_eq!(
        rules
            .iter()
            .filter(|r| r.enabled && r.match_value == "shared@news.example")
            .count(),
        2,
        "suggest_unsub must keep only `rule-acc2-keep` plus 1 new acc-1 Silent rule"
    );
}

#[test]
fn daily_distillation_blocks_automated_and_public_senders_and_queues_homogeneous_sender_with_cooldown()
 {
    let storage = Storage::open_in_memory().expect("db");
    let now = 1_780_000_000_i64;
    seed_account(&storage, "acc-1", "me@163.com", now - 10 * DAY_SECS);

    // 1. Generic automated sender `noreply@vendor.io` -> NEVER auto-solidified or proposed.
    // 2. Public domain sender `friend@gmail.com` -> NEVER auto-solidified or proposed.
    // 3. Custom sender with diverse subjects -> NEVER proposed as bare sender rule.
    // 4. Homogeneous non-automated sender `ops@partner.io` -> queued for approval (NOT auto-applied).
    let cases = [
        (
            "nr",
            "noreply@vendor.io",
            vec!["Notice #1", "Notice #2", "Notice #3"],
        ),
        (
            "gm",
            "friend@gmail.com",
            vec!["Report #1", "Report #2", "Report #3"],
        ),
        (
            "mix",
            "person@corp.io",
            vec!["Monthly report", "Lunch menu", "Server alert"],
        ),
        (
            "ops",
            "ops@partner.io",
            vec!["Deploy digest #1", "Deploy digest #2", "Deploy digest #3"],
        ),
    ];

    let mut uid = 100_i64;
    for (prefix, sender, subjects) in cases {
        for (idx, subj) in subjects.into_iter().enumerate() {
            uid += 1;
            let mid = format!("{prefix}-{idx}");
            seed_message(
                &storage,
                &mid,
                "acc-1",
                uid,
                sender,
                subj,
                "collab",
                Urgency::Digest,
                false,
                false,
                None,
                now - i64::try_from(idx).unwrap_or(0) * 600,
            );
            record_ledger(
                &storage,
                &format!("ar-{prefix}-{idx}"),
                &mid,
                "acc-1",
                sender,
                subj,
                None,
                TriageSource::L2Llm,
                None,
                "collab",
                Urgency::Digest,
                0.96,
                false,
                180,
                500,
                70,
                now - i64::try_from(idx).unwrap_or(0) * 600,
            );
        }
    }

    let svc = new_service_with_auth(storage, MockOsAuthVerifier::allow());
    let run1 = svc
        .run_distillation_at(DistillationTier::Daily, "02:30", now)
        .expect("daily 1");
    assert_eq!(run1.rules_created, 0);
    assert_eq!(run1.proposals_queued, 1);

    let pending = svc.list_pending_approvals().expect("pending");
    assert_eq!(pending.len(), 1);
    assert!(pending[0].title.contains("ops@partner.io"));

    // Rejecting the `add_l0` sender proposal triggers a 30-day cooldown.
    let rej = svc
        .resolve_approval_batch(&ResolveApprovalBatchRequest {
            decisions: vec![ApprovalDecisionDto {
                proposal_id: pending[0].id.clone(),
                approved: false,
                reviewer_note: Some("do not lock sender".to_owned()),
            }],
        })
        .expect("reject");
    assert_eq!(rej.results[0].status, BatchApprovalResultStatus::Rejected);

    let run2 = svc
        .run_distillation_at(DistillationTier::Daily, "02:30", now + DAY_SECS)
        .expect("daily 2 inside cooldown");
    assert_eq!(run2.proposals_queued, 0);
}

#[test]
fn monthly_distillation_cas_and_fallback_preserve_manual_profile_edits() {
    let mut storage = Storage::open_in_memory().expect("db");
    let policy = BatchedApprovalPolicy::default();
    let now = 1_780_000_000_i64;
    seed_account(&storage, "acc-1", "me@163.com", now - 20 * DAY_SECS);
    for i in 0..32 {
        let mid = format!("cas-{i}");
        seed_message(
            &storage,
            &mid,
            "acc-1",
            200 + i,
            &format!("peer{}@team.org", i % 4),
            &format!("Project Update #{i}"),
            "work",
            Urgency::Digest,
            false,
            false,
            None,
            now - (i + 1) * 3_600,
        );
        record_ledger(
            &storage,
            &format!("ar-cas-{i}"),
            &mid,
            "acc-1",
            &format!("peer{}@team.org", i % 4),
            &format!("Project Update #{i}"),
            None,
            TriageSource::L2Llm,
            None,
            "work",
            Urgency::Digest,
            0.94,
            false,
            150,
            500,
            60,
            now - (i + 1) * 3_600,
        );
    }

    // 1. User manually saves a profile > 500 tokens (testing no debug_assert
    //    panic & fallback preservation).
    let long_manual =
        format!("- 优先处理项目与财务邮件\n{}", "详细规则说明 ".repeat(260));
    let manual = storage
        .update_user_profile_prompt(&long_manual, now)
        .expect("manual save")
        .active_profile
        .expect("active");

    // 2. Local fallback (synthesized_profile = None) MUST preserve manual edit.
    let fallback_run = storage
        .run_distillation_with_options(
            DistillationTier::Monthly,
            &policy,
            "02:30",
            now + 60,
            Some("zh-CN"),
            None,
        )
        .expect("fallback monthly");
    assert!(fallback_run.summary.contains("保留用户手动编辑的偏好画像"));
    assert_eq!(
        storage
            .get_active_user_profile()
            .expect("get")
            .expect("still active")
            .version,
        manual.version
    );

    // 3. Stale expected_profile_version CAS skips overwriting user's edit.
    let stale_synth = tuulik_core::MonthlySynthesizedProfile {
        prompt_text: "- stale synthesized".to_owned(),
        model_label: Some("openai:gpt-4.1-mini".to_owned()),
        expected_profile_version: Some(manual.version.saturating_sub(1)),
    };
    let cas_skip = storage
        .run_distillation_with_options(
            DistillationTier::Monthly,
            &policy,
            "02:30",
            now + 120,
            Some("zh-CN"),
            Some(&stale_synth),
        )
        .expect("cas skip");
    assert!(cas_skip.summary.contains("保留最新版本"));
    assert_eq!(
        storage
            .get_active_user_profile()
            .expect("get")
            .expect("still active")
            .version,
        manual.version
    );

    // 4. Matching expected_profile_version updates profile & syncs ai_config.
    let fresh_synth = tuulik_core::MonthlySynthesizedProfile {
        prompt_text: "- 保留手工规则并补充账单识别".to_owned(),
        model_label: Some("openai:gpt-4.1-mini".to_owned()),
        expected_profile_version: Some(manual.version),
    };
    let applied = storage
        .run_distillation_with_options(
            DistillationTier::Monthly,
            &policy,
            "02:30",
            now + 180,
            Some("zh-CN"),
            Some(&fresh_synth),
        )
        .expect("cas match");
    assert!(applied.summary.contains("AI"));
    let updated_profile = storage
        .get_active_user_profile()
        .expect("get")
        .expect("updated");
    assert_eq!(updated_profile.prompt_text, "- 保留手工规则并补充账单识别");
    assert_eq!(
        storage
            .get_ai_config()
            .expect("cfg")
            .global_preference_prompt,
        "- 保留手工规则并补充账单识别"
    );

    // 5. Rollback restores manual profile and re-syncs ai_config.
    let rb = storage
        .rollback_distillation_run(&applied.id, now + 240)
        .expect("rollback");
    assert_eq!(rb.restored_profile_version, Some(manual.version));
    assert_eq!(
        storage
            .get_ai_config()
            .expect("cfg")
            .global_preference_prompt,
        long_manual.trim()
    );
}

#[test]
fn list_pending_approvals_hydrates_rich_previews_for_all_kinds() {
    let mut storage = Storage::open_in_memory().expect("db");
    let now = 1_780_000_000_i64;
    seed_account(&storage, "acc-1", "me@163.com", now - DAY_SECS);
    storage
        .upsert_category(&tuulik_core::NewCategory {
            id: "cat-webhook-test".to_owned(),
            name: "研发通知".to_owned(),
            description_prompt: "Webhook events".to_owned(),
            default_urgency: Urgency::Digest,
            color_token: "indigo".to_owned(),
            sort_order: 90,
            is_builtin: false,
        })
        .expect("insert category");

    for i in 0..3 {
        let mid = format!("hydr-list-{i}");
        seed_message(
            &storage,
            &mid,
            "acc-1",
            1000 + i,
            "notifications@github.com",
            &format!("Webhook Push #{i}"),
            "cat-webhook-test",
            Urgency::Instant,
            false,
            false,
            None,
            now - (i + 1) * 600,
        );
        record_ledger(
            &storage,
            &format!("ar-hydr-{i}"),
            &mid,
            "acc-1",
            "notifications@github.com",
            &format!("Webhook Push #{i}"),
            Some("blog-webhook <blog-webhook.example.github.com>"),
            TriageSource::L2Llm,
            None,
            "cat-webhook-test",
            Urgency::Instant,
            0.97,
            false,
            100,
            400,
            40,
            now - (i + 1) * 600,
        );
    }

    // 1. Daily distillation `add_l0` high-risk rule change hydrates category + samples.
    let policy = BatchedApprovalPolicy::default();
    let run = storage
        .run_distillation(DistillationTier::Daily, &policy, "02:30", now)
        .expect("daily run");
    assert_eq!(run.proposals_queued, 1);

    // 2. Failing rule + `demote_l0` proposal hydrates hit/correction stats from `rules`.
    storage
        .insert_rule(&NewRule {
            id: "rule-hydr-demote".to_owned(),
            match_type: RuleMatchType::Sender,
            match_value: "alerts@demo.example".to_owned(),
            account_scope: None,
            target_category_id: "cat-webhook-test".to_owned(),
            urgency_override: Some(Urgency::Digest),
            source: RuleSource::DailyDistill,
            pinned: false,
            priority: 100,
            created_at: now - 5 * DAY_SECS,
        })
        .expect("insert rule");
    storage
        .enqueue_approval(&tuulik_core::NewApprovalProposal {
            id: "prop-hydr-demote".to_owned(),
            kind: tuulik_core::ApprovalKind::HighRiskRuleChange,
            title: "Demote failing L0 rule `alerts@demo.example`".to_owned(),
            affected_count: 2,
            source: tuulik_core::ApprovalSource::DaemonDistill,
            payload_json: serde_json::json!({
                "proposalType": "demote_l0",
                "distillationProposalId": "",
                "runId": run.id,
                "ruleId": "rule-hydr-demote",
                "sampleMessageIds": ["hydr-list-0"]
            })
            .to_string(),
            urgent_interactive: false,
            created_at: "2026-12-23T01:00:00Z".to_owned(),
            scheduled_window: None,
        })
        .expect("enqueue demote");

    // 3. Monthly `suggest_unsub` uses `senderEmail` -> hydrated into `fromEmail`.
    storage
        .enqueue_approval(&tuulik_core::NewApprovalProposal {
            id: "prop-hydr-unsub".to_owned(),
            kind: tuulik_core::ApprovalKind::HighRiskUnsubscribe,
            title: "Dormant source".to_owned(),
            affected_count: 5,
            source: tuulik_core::ApprovalSource::DaemonDistill,
            payload_json: serde_json::json!({
                "proposalType": "suggest_unsub",
                "senderEmail": "dormant@news.example",
                "targetCategoryId": "newsletter",
                "sampleMessageIds": ["hydr-list-1"]
            })
            .to_string(),
            urgent_interactive: false,
            created_at: "2026-12-23T01:05:00Z".to_owned(),
            scheduled_window: None,
        })
        .expect("enqueue unsub");

    // 4. `delete_category` resolves current + fallback category names and message count.
    storage
        .enqueue_approval(&tuulik_core::NewApprovalProposal {
            id: "prop-hydr-delcat".to_owned(),
            kind: tuulik_core::ApprovalKind::DeleteCategory,
            title: "Delete category".to_owned(),
            affected_count: 1,
            source: tuulik_core::ApprovalSource::McpClient,
            payload_json: serde_json::json!({
                "categoryId": "cat-webhook-test",
                "fallbackCategoryId": "newsletter"
            })
            .to_string(),
            urgent_interactive: false,
            created_at: "2026-12-23T01:10:00Z".to_owned(),
            scheduled_window: None,
        })
        .expect("enqueue delete_category");

    // 5. `expunge_messages` hydrates clickable sample message previews.
    storage
        .enqueue_approval(&tuulik_core::NewApprovalProposal {
            id: "prop-hydr-expunge".to_owned(),
            kind: tuulik_core::ApprovalKind::ExpungeMessages,
            title: "Expunge 2 messages".to_owned(),
            affected_count: 2,
            source: tuulik_core::ApprovalSource::McpClient,
            payload_json: serde_json::json!({
                "action": "expunge",
                "messageIds": ["hydr-list-0", "hydr-list-2"],
                "reason": "Old noise"
            })
            .to_string(),
            urgent_interactive: false,
            created_at: "2026-12-23T01:15:00Z".to_owned(),
            scheduled_window: None,
        })
        .expect("enqueue expunge");

    let pending = storage.list_pending_approvals().expect("pending");
    assert_eq!(pending.len(), 5);

    let add_rule = pending
        .iter()
        .find(|p| {
            p.kind == tuulik_core::ApprovalKind::HighRiskRuleChange
                && p.id != "prop-hydr-demote"
        })
        .expect("add_l0 proposal");
    let add_prev = add_rule.payload_preview.as_ref().expect("add preview");
    assert_eq!(add_prev["proposalType"], "add_l0");
    assert_eq!(add_prev["matchType"], "list_id");
    assert_eq!(add_prev["targetCategoryName"], "研发通知");
    assert_eq!(add_prev["targetCategoryColor"], "indigo");
    assert_eq!(add_prev["targetCategoryDefaultUrgency"], "digest");
    assert_eq!(add_prev["targetUrgency"], "instant");
    assert_eq!(add_prev["riskReasonCode"], "urgencyInstant");
    assert_eq!(add_prev["tier"], "daily");
    assert_eq!(add_prev["sampleMessages"].as_array().unwrap().len(), 3);
    assert_eq!(add_prev["sampleMessages"][0]["accountId"], "acc-1");
    assert_eq!(add_prev["sampleMessages"][0]["folderRole"], "inbox");

    let demote = pending
        .iter()
        .find(|p| p.id == "prop-hydr-demote")
        .expect("demote");
    let demote_prev = demote.payload_preview.as_ref().expect("demote preview");
    assert_eq!(demote_prev["proposalType"], "demote_l0");
    assert_eq!(demote_prev["matchType"], "sender");
    assert_eq!(demote_prev["matchValue"], "alerts@demo.example");
    assert_eq!(demote_prev["targetCategoryName"], "研发通知");
    assert_eq!(demote_prev["riskReasonCode"], "demoteFailingRule");
    assert_eq!(demote_prev["ruleHitCount"], 0);
    assert_eq!(demote_prev["ruleCorrectionCount"], 0);

    let unsub = pending
        .iter()
        .find(|p| p.id == "prop-hydr-unsub")
        .expect("unsub");
    let unsub_prev = unsub.payload_preview.as_ref().expect("unsub preview");
    assert_eq!(unsub_prev["fromEmail"], "dormant@news.example");
    assert_eq!(unsub_prev["targetCategoryName"], "Newsletters");
    assert_eq!(unsub_prev["sampleMessages"].as_array().unwrap().len(), 1);

    let delcat = pending
        .iter()
        .find(|p| p.id == "prop-hydr-delcat")
        .expect("delcat");
    let delcat_prev = delcat.payload_preview.as_ref().expect("delcat preview");
    assert_eq!(delcat_prev["currentCategoryName"], "研发通知");
    assert_eq!(delcat_prev["fallbackCategoryName"], "Newsletters");
    assert_eq!(delcat_prev["affectedMessageCount"], 3);

    let expunge = pending
        .iter()
        .find(|p| p.id == "prop-hydr-expunge")
        .expect("expunge");
    let expunge_prev =
        expunge.payload_preview.as_ref().expect("expunge preview");
    assert_eq!(expunge_prev["totalCount"], 2);
    assert_eq!(expunge_prev["sampleMessages"].as_array().unwrap().len(), 2);
    assert_eq!(
        expunge_prev["sampleMessages"][0]["subject"],
        "Webhook Push #0"
    );
}
