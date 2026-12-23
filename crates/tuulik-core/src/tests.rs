use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tempfile::TempDir;
use zeroize::Zeroizing;

use crate::acp::{AcpAgentPreset, AcpPermissionPolicy, should_forward_to_acp};
use crate::adapters::{
    ApprovalPrompter, KeyStore, OsAuthChallenge, OsAuthVerifier,
    PlatformAdapters,
};
use crate::approval::{BatchedApprovalPolicy, McpCallDecision};
use crate::credentials::{
    AI_CREDENTIAL_SERVICE, CREDENTIALS_FILE_NAME, CUSTOM_CREDENTIAL_SERVICE,
    LazyCredentialStore, MAIL_CREDENTIAL_SERVICE, SecretString,
    mask_secret_preview,
};
use crate::domain::{
    ApprovalKind, ApprovalSource, ApprovalStatus, AuthMode, CredentialKind,
    DistillationStatus, DistillationTier, FolderRole, McpAccessMode,
    RuleMatchType, RuleSource, SyncStatus, TriageSource, Urgency,
};
use crate::dto::{
    ApprovalDecisionDto, ApprovalProposalSummaryDto, ListMessagesRequest,
    NewAccount, NewAnalysisRecord, NewApprovalProposal, NewCorrectionMemory,
    NewDistillationRun, NewMessage, NewRule, NewUserProfilePrompt,
    SaveCredentialRequest,
};
use crate::error::CoreError;
use crate::service::{ServiceRuntimeInfo, TuulikService};
use crate::storage::{
    FinalizeQuickReplyInput, PrepareQuickReplyOutcome, Storage,
    SyncCheckpointRecord, sanitize_account_error_message,
};
use crate::{
    CreateCategoryRequest, DeleteCategoryRequest, MarkNotSpamRequest,
    ReportSpamRequest, SendQuickReplyRequest, TriagePersistenceUpdate,
    UpdateCategoryRequest,
};

struct CountingKeyStore {
    secret: [u8; 32],
    calls: AtomicUsize,
}

impl CountingKeyStore {
    fn new(seed: u8) -> Self {
        Self {
            secret: [seed; 32],
            calls: AtomicUsize::new(0),
        }
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl KeyStore for CountingKeyStore {
    fn get_or_create_root_secret(
        &self,
    ) -> Result<Zeroizing<[u8; 32]>, CoreError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Zeroizing::new(self.secret))
    }
}

struct StubOsAuth {
    allow: bool,
}

impl OsAuthVerifier for StubOsAuth {
    fn verify(&self, _challenge: &OsAuthChallenge) -> Result<bool, CoreError> {
        Ok(self.allow)
    }
}

struct ApproveAllPrompter;

impl ApprovalPrompter for ApproveAllPrompter {
    fn prompt_batch_review(
        &self,
        proposals: &[ApprovalProposalSummaryDto],
    ) -> Result<Vec<ApprovalDecisionDto>, CoreError> {
        Ok(proposals
            .iter()
            .map(|p| ApprovalDecisionDto {
                proposal_id: p.id.clone(),
                approved: true,
                reviewer_note: Some("approved in batch review".to_owned()),
            })
            .collect())
    }
}

#[test]
fn sqlite_migration_creates_all_ten_tables_and_fts5() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("tuulik.db");

    let storage = Storage::open(&db_path).expect("open db");
    assert_eq!(storage.schema_version().expect("version"), 23);

    let tables = storage.list_table_names().expect("tables");
    for required in [
        "accounts",
        "messages",
        "messages_fts",
        "compose_drafts",
        "categories",
        "rules",
        "analysis_records",
        "analysis_records_archive",
        "correction_memory",
        "user_profile_prompts",
        "distillation_runs",
        "distillation_proposals",
        "approval_queue",
        "audit_logs",
        "credential_metadata",
        "sync_checkpoints",
        "mail_events",
        "message_behaviors",
        "whitelist_entries",
        "mutation_queue",
    ] {
        assert!(
            tables.iter().any(|t| t == required),
            "missing required table `{required}` in {tables:?}"
        );
    }

    // Re-opening runs migration idempotently.
    drop(storage);
    let reopened = Storage::open(&db_path).expect("reopen db");
    assert_eq!(reopened.schema_version().expect("version"), 23);

    // Verify auxiliary tables accept writes cleanly.
    reopened
        .insert_distillation_run(&NewDistillationRun {
            id: "run-1".to_owned(),
            tier: DistillationTier::Daily,
            window_start: 1_700_000_000,
            window_end: 1_700_086_400,
            status: DistillationStatus::Completed,
            stats_json: "{}".to_owned(),
            started_at: 1_700_086_400,
            finished_at: Some(1_700_086_405),
        })
        .expect("insert distillation run");
    let version = reopened
        .insert_user_profile_prompt(&NewUserProfilePrompt {
            prompt_text: "Prefer instant alerts for OTP and security."
                .to_owned(),
            distill_run_id: Some("run-1".to_owned()),
            is_active: true,
            created_at: 1_700_086_410,
        })
        .expect("insert user profile prompt");
    assert_eq!(version, 1);
    reopened
        .insert_correction_memory(&NewCorrectionMemory {
            id: "mem-1".to_owned(),
            from_email: Some("billing@cloud.example".to_owned()),
            from_domain: "cloud.example".to_owned(),
            subject_fingerprint: "invoice #".to_owned(),
            user_reason: "Invoices go to finance".to_owned(),
            target_category_id: "finance".to_owned(),
            target_urgency: Some(Urgency::Digest),
            created_at: 1_700_086_420,
        })
        .expect("insert correction memory");
}

#[test]
fn fts5_trigram_search_matches_chinese_and_english_messages() {
    let service = TuulikService::new_in_memory().expect("service");
    service
        .add_account(&NewAccount {
            id: "acc-1".to_owned(),
            email: "alex@163.com".to_owned(),
            display_name: "Alex 163".to_owned(),
            provider_id: "netease_163".to_owned(),
            auth_mode: AuthMode::AppPassword,
            credential_ref: "tuulik.mail:acc-1".to_owned(),
            imap_host: "imap.163.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.163.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: Some("2026-12-03T06:00:00Z".to_owned()),
            created_at: 1_700_000_000,
        })
        .expect("add account");

    service
        .add_message(&NewMessage {
            id: "msg-zh".to_owned(),
            account_id: "acc-1".to_owned(),
            remote_uid: 101,
            thread_id: "thr-1".to_owned(),
            from_name: Some("阿里云安全中心".to_owned()),
            from_email: "security@aliyun.com".to_owned(),
            from_domain: "aliyun.com".to_owned(),
            subject: "您的登录验证码 849201".to_owned(),
            snippet: "验证码有效期 5 分钟".to_owned(),
            body_text: "您正在登录控制台，验证码为 849201，请勿泄露。"
                .to_owned(),
            category_id: "verification".to_owned(),
            urgency: Urgency::Instant,
            triage_source: TriageSource::L0Rule,
            is_read: false,
            is_starred: false,
            received_at: 1_700_000_100,
        })
        .expect("add chinese msg");

    service
        .add_message(&NewMessage {
            id: "msg-en".to_owned(),
            account_id: "acc-1".to_owned(),
            remote_uid: 102,
            thread_id: "thr-2".to_owned(),
            from_name: Some("GitHub".to_owned()),
            from_email: "notifications@github.com".to_owned(),
            from_domain: "github.com".to_owned(),
            subject: "Pull Request #42 merged".to_owned(),
            snippet: "Phase 1A Rust workspace ready".to_owned(),
            body_text: "Merged PR for Tuulik workspace architecture."
                .to_owned(),
            category_id: "collab".to_owned(),
            urgency: Urgency::Digest,
            triage_source: TriageSource::L1Decision,
            is_read: true,
            is_starred: false,
            received_at: 1_700_000_200,
        })
        .expect("add english msg");

    let zh_hits = service.search_messages("验证码", 10).expect("zh search");
    assert_eq!(zh_hits.len(), 1);
    assert_eq!(zh_hits[0].id, "msg-zh");

    let en_hits = service.search_messages("workspace", 10).expect("en search");
    assert_eq!(en_hits.len(), 1);
    assert_eq!(en_hits[0].id, "msg-en");
}

#[test]
fn day1_contract_dtos_serialize_to_exact_camel_case_schema() {
    let storage = Storage::open_in_memory().expect("storage");
    let service = TuulikService::new(
        storage,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo {
            connected: true,
            daemon_version: "0.1.0".to_owned(),
            rss_bytes: 18_874_368,
            next_distillation_at: Some("2026-12-04T03:00:00Z".to_owned()),
            decision_provider: "laya-sidecar".to_owned(),
            generative_provider: "openai-direct".to_owned(),
        },
    );

    service
        .add_account(&NewAccount {
            id: "acc-gmail".to_owned(),
            email: "dev@gmail.com".to_owned(),
            display_name: "Personal Gmail".to_owned(),
            provider_id: "gmail".to_owned(),
            auth_mode: AuthMode::Oauth2Pkce,
            credential_ref: "tuulik.mail:acc-gmail".to_owned(),
            imap_host: "imap.gmail.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.gmail.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: Some("2026-12-03T06:30:00Z".to_owned()),
            created_at: 1_700_000_000,
        })
        .expect("add account");

    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_secs()
        .cast_signed();

    service
        .add_message(&NewMessage {
            id: "m1".to_owned(),
            account_id: "acc-gmail".to_owned(),
            remote_uid: 1,
            thread_id: "t1".to_owned(),
            from_name: Some("Auth".to_owned()),
            from_email: "no-reply@service.test".to_owned(),
            from_domain: "service.test".to_owned(),
            subject: "Code 123456".to_owned(),
            snippet: "Your code".to_owned(),
            body_text: "Code 123456".to_owned(),
            category_id: "verification".to_owned(),
            urgency: Urgency::Instant,
            triage_source: TriageSource::L0Rule,
            is_read: false,
            is_starred: false,
            received_at: now_secs,
        })
        .expect("add msg 1");

    service
        .add_rule(&NewRule {
            id: "rule-1".to_owned(),
            match_type: RuleMatchType::Sender,
            match_value: "no-reply@service.test".to_owned(),
            account_scope: None,
            target_category_id: "verification".to_owned(),
            urgency_override: Some(Urgency::Instant),
            source: RuleSource::User,
            pinned: true,
            priority: 100,
            created_at: now_secs,
        })
        .expect("add rule");

    // 3 L0 hits + 1 L1 decision -> 75% L0 hit rate, 1 AI call.
    for (idx, source) in [
        TriageSource::L0Rule,
        TriageSource::L0Rule,
        TriageSource::L0Rule,
        TriageSource::L1Decision,
    ]
    .into_iter()
    .enumerate()
    {
        service
            .record_analysis(&NewAnalysisRecord {
                id: format!("ar-{idx}"),
                message_id: "m1".to_owned(),
                account_id: "acc-gmail".to_owned(),
                from_email: "no-reply@service.test".to_owned(),
                from_domain: "service.test".to_owned(),
                subject_fingerprint: "code #".to_owned(),
                source,
                predicted_category: "verification".to_owned(),
                predicted_urgency: Urgency::Instant,
                confidence: 0.99,
                latency_ms: 4,
                prompt_tokens: 0,
                completion_tokens: 0,
                created_at: now_secs,
            })
            .expect("record analysis");
    }

    service
        .submit_approval_proposal(
            NewApprovalProposal {
                id: "prop-1".to_owned(),
                kind: ApprovalKind::ExpungeMessages,
                title: "Expunge 42 old promotions".to_owned(),
                affected_count: 42,
                source: ApprovalSource::McpClient,
                payload_json: r#"{"messageIds":["m1"]}"#.to_owned(),
                urgent_interactive: false,
                created_at: "2026-12-03T10:15:00Z".to_owned(),
                scheduled_window: None,
            },
            "10:15",
        )
        .expect("submit proposal");

    // 1. get_daemon_status
    let daemon = service.get_daemon_status().expect("daemon status");
    let daemon_json = serde_json::to_value(&daemon).expect("json");
    assert_eq!(daemon_json["connected"], true);
    assert_eq!(daemon_json["daemonVersion"], "0.1.0");
    assert_eq!(daemon_json["rssBytes"], 18_874_368);
    assert_eq!(daemon_json["activeAccounts"], 1);
    assert_eq!(daemon_json["nextDistillationAt"], "2026-12-04T03:00:00Z");
    assert_eq!(daemon_json["pendingApprovalCount"], 1);

    // 2. list_accounts
    let accounts = service.list_accounts().expect("accounts");
    let accounts_json = serde_json::to_value(&accounts).expect("json");
    assert_eq!(accounts_json[0]["id"], "acc-gmail");
    assert_eq!(accounts_json[0]["displayName"], "Personal Gmail");
    assert_eq!(accounts_json[0]["providerId"], "gmail");
    assert_eq!(accounts_json[0]["syncStatus"], "idle");
    assert_eq!(accounts_json[0]["unreadCount"], 1);
    assert!(accounts_json[0].get("credentialRef").is_none());

    // 3. list_categories
    let categories = service.list_categories().expect("categories");
    let verification = categories
        .iter()
        .find(|c| c.id == "verification")
        .expect("verification category");
    let cat_json = serde_json::to_value(verification).expect("json");
    assert_eq!(cat_json["id"], "verification");
    assert_eq!(cat_json["defaultUrgency"], "instant");
    assert_eq!(cat_json["unreadCount"], 1);
    assert_eq!(cat_json["totalCount"], 1);
    assert_eq!(cat_json["colorToken"], "amber");

    // 4. list_pending_approvals
    let approvals = service.list_pending_approvals().expect("approvals");
    assert_eq!(approvals.len(), 1);
    let prop_json = serde_json::to_value(&approvals[0]).expect("json");
    assert_eq!(prop_json["id"], "prop-1");
    assert_eq!(prop_json["kind"], "expungeMessages");
    assert_eq!(prop_json["title"], "Expunge 42 old promotions");
    assert_eq!(prop_json["affectedCount"], 42);
    assert_eq!(prop_json["source"], "mcpClient");
    assert_eq!(prop_json["createdAt"], "2026-12-03T10:15:00Z");
    assert_eq!(prop_json["scheduledWindow"], "12:30");

    // 5. get_ai_routing_status
    let routing = service.get_ai_routing_status().expect("routing");
    let routing_json = serde_json::to_value(&routing).expect("json");
    assert_eq!(routing_json["decisionProvider"], "laya-sidecar");
    assert_eq!(routing_json["generativeProvider"], "openai-direct");
    assert!((routing.l0_hit_rate_30d - 0.75).abs() < 1e-6);
    assert_eq!(routing_json["aiCalls30d"], 1);
}

#[test]
fn mcp_three_tier_permissions_and_batched_approval_fail_closed() {
    let policy = BatchedApprovalPolicy {
        review_windows: vec!["12:30".to_owned(), "18:30".to_owned()],
        batch_threshold: 2,
        allow_urgent_interactive: true,
        urgent_cooldown_secs: 300,
    };

    // Fail-closed headless adapters deny OS auth by default.
    let fail_closed_service = TuulikService::new(
        Storage::open_in_memory().expect("storage"),
        PlatformAdapters::headless_default(),
        policy.clone(),
        ServiceRuntimeInfo::default(),
    );

    // L1 allowed in both modes; L2 & L3 denied in --read-only.
    assert_eq!(
        fail_closed_service.evaluate_mcp_tool(
            "list_pending_approvals",
            McpAccessMode::ReadOnly,
            false,
            "10:00",
            None,
            1000,
        ),
        McpCallDecision::AllowReadOnly
    );
    assert!(matches!(
        fail_closed_service.evaluate_mcp_tool(
            "classify_messages",
            McpAccessMode::ReadOnly,
            false,
            "10:00",
            None,
            1000,
        ),
        McpCallDecision::Deny { .. }
    ));
    assert_eq!(
        fail_closed_service.evaluate_mcp_tool(
            "classify_messages",
            McpAccessMode::ReadWrite,
            false,
            "10:00",
            None,
            1000,
        ),
        McpCallDecision::AllowAuditedWrite
    );
    assert_eq!(
        fail_closed_service.evaluate_mcp_tool(
            "expunge_messages",
            McpAccessMode::ReadWrite,
            false,
            "10:00",
            None,
            1000,
        ),
        McpCallDecision::QueueForBatchApproval {
            scheduled_window: Some("12:30".to_owned()),
        }
    );
    // Urgent interactive respects cooldown.
    assert_eq!(
        fail_closed_service.evaluate_mcp_tool(
            "expunge_messages",
            McpAccessMode::ReadWrite,
            true,
            "10:00",
            Some(900),
            1000,
        ),
        McpCallDecision::QueueForBatchApproval {
            scheduled_window: Some("12:30".to_owned()),
        }
    );
    assert_eq!(
        fail_closed_service.evaluate_mcp_tool(
            "expunge_messages",
            McpAccessMode::ReadWrite,
            true,
            "10:00",
            Some(600),
            1000,
        ),
        McpCallDecision::PromptUrgentInteractive
    );

    // Submitting a destructive expunge proposal and approving via explicit
    // human click succeeds without OS Touch ID / password verification.
    fail_closed_service
        .submit_approval_proposal(
            NewApprovalProposal {
                id: "expunge-1".to_owned(),
                kind: ApprovalKind::ExpungeMessages,
                title: "Expunge spam".to_owned(),
                affected_count: 10,
                source: ApprovalSource::McpClient,
                payload_json: "{}".to_owned(),
                urgent_interactive: false,
                created_at: "2026-12-03T11:00:00Z".to_owned(),
                scheduled_window: None,
            },
            "11:00",
        )
        .expect("enqueue");

    let human_approved = fail_closed_service
        .resolve_approval(
            &ApprovalDecisionDto {
                proposal_id: "expunge-1".to_owned(),
                approved: true,
                reviewer_note: Some("confirmed via click".to_owned()),
            },
            "2026-12-03T12:30:00Z",
        )
        .expect("human click resolves without OS auth");
    assert_eq!(human_approved.status, ApprovalStatus::Approved);
    assert!(!human_approved.os_auth_verified);

    // Human-click interactive prompter also resolves batch review without OS auth.
    let mut adapters = PlatformAdapters::headless_default();
    adapters.approval_prompter = Arc::new(ApproveAllPrompter);
    adapters.os_auth_verifier = Arc::new(StubOsAuth { allow: false });

    let interactive_service = TuulikService::new(
        Storage::open_in_memory().expect("storage"),
        adapters,
        policy,
        ServiceRuntimeInfo::default(),
    );

    for id in ["p1", "p2"] {
        interactive_service
            .submit_approval_proposal(
                NewApprovalProposal {
                    id: id.to_owned(),
                    kind: ApprovalKind::ExpungeMessages,
                    title: format!("Expunge batch {id}"),
                    affected_count: 5,
                    source: ApprovalSource::McpClient,
                    payload_json: "{}".to_owned(),
                    urgent_interactive: false,
                    created_at: "2026-12-03T11:00:00Z".to_owned(),
                    scheduled_window: None,
                },
                "11:00",
            )
            .expect("enqueue");
    }

    // Threshold == 2 triggers review even outside 12:30 / 18:30.
    let resolved = interactive_service
        .flush_batch_review_if_due("11:05", "2026-12-03T11:05:00Z")
        .expect("batch review");
    assert_eq!(resolved.len(), 2);
    assert!(resolved.iter().all(|r| {
        r.status == ApprovalStatus::Approved && !r.os_auth_verified
    }));
    assert!(
        interactive_service
            .list_pending_approvals()
            .expect("empty queue")
            .is_empty()
    );
}

#[test]
fn lazy_credential_store_short_circuits_and_encrypts_with_aad() {
    let dir = TempDir::new().expect("tempdir");
    let enc_path = dir.path().join(CREDENTIALS_FILE_NAME);
    let key_store = Arc::new(CountingKeyStore::new(0x42));

    let store = LazyCredentialStore::new(
        enc_path.clone(),
        "uid:501:alex",
        key_store.clone(),
    );

    // Zero KeyStore calls on construction, get, and delete before any secret is
    // written.
    assert_eq!(key_store.call_count(), 0);
    assert_eq!(
        store
            .get(MAIL_CREDENTIAL_SERVICE, "acc-1")
            .expect("lazy get"),
        None
    );
    assert!(
        !store
            .delete(MAIL_CREDENTIAL_SERVICE, "acc-1")
            .expect("lazy delete")
    );
    assert_eq!(key_store.call_count(), 0);

    let secret = SecretString::new("sk-tuulik-super-secret-token");
    assert_eq!(format!("{secret:?}"), "SecretString(<redacted>)");

    store
        .set(AI_CREDENTIAL_SERVICE, "openai", &secret)
        .expect("set secret");
    assert!(key_store.call_count() >= 1);

    // Plaintext must never appear on disk.
    let raw_bytes = std::fs::read(&enc_path).expect("read enc file");
    assert!(!raw_bytes.windows(9).any(|w| w == b"sk-tuulik"));

    // Roundtrip decrypt succeeds with matching AAD and root key.
    let loaded = store
        .get(AI_CREDENTIAL_SERVICE, "openai")
        .expect("get secret")
        .expect("present");
    assert_eq!(loaded.expose(), "sk-tuulik-super-secret-token");

    // Wrong OS user AAD must fail decryption.
    let wrong_aad_store = LazyCredentialStore::new(
        enc_path.clone(),
        "uid:999:mallory",
        key_store,
    );
    assert!(matches!(
        wrong_aad_store.get(AI_CREDENTIAL_SERVICE, "openai"),
        Err(CoreError::Credential(_))
    ));

    // Tampered ciphertext must fail AEAD authentication.
    let mut tampered = raw_bytes;
    let last = tampered.len() - 1;
    tampered[last] ^= 0xFF;
    std::fs::write(&enc_path, tampered).expect("write tampered");
    assert!(matches!(
        store.get(AI_CREDENTIAL_SERVICE, "openai"),
        Err(CoreError::Credential(_))
    ));
}

#[test]
fn lazy_credential_store_overwrite_delete_roundtrip_and_nul_rejection() {
    let dir = TempDir::new().expect("tempdir");
    let enc_path = dir.path().join(CREDENTIALS_FILE_NAME);
    let key_store = Arc::new(CountingKeyStore::new(0x77));
    let store =
        LazyCredentialStore::new(enc_path, "uid:501:alex", key_store.clone());

    // NUL bytes in service or account must be rejected before touching KeyStore.
    assert!(matches!(
        store.set("tuulik\0mail", "acc-1", &SecretString::new("secret")),
        Err(CoreError::InvalidInput(_))
    ));
    assert!(matches!(
        store.get(MAIL_CREDENTIAL_SERVICE, "acc\x00a"),
        Err(CoreError::InvalidInput(_))
    ));
    assert!(matches!(
        store.delete(MAIL_CREDENTIAL_SERVICE, "acc\x00a"),
        Err(CoreError::InvalidInput(_))
    ));
    assert_eq!(key_store.call_count(), 0);

    // Initial set derives subkey once.
    store
        .set(
            MAIL_CREDENTIAL_SERVICE,
            "acc-1",
            &SecretString::new("v1-token"),
        )
        .expect("initial set");
    assert_eq!(key_store.call_count(), 1);

    // Overwriting existing key reuses one derived subkey across load+save.
    store
        .set(
            MAIL_CREDENTIAL_SERVICE,
            "acc-1",
            &SecretString::new("v2-token"),
        )
        .expect("overwrite set");
    assert_eq!(key_store.call_count(), 2);

    let updated = store
        .get(MAIL_CREDENTIAL_SERVICE, "acc-1")
        .expect("get after overwrite")
        .expect("present");
    assert_eq!(updated.expose(), "v2-token");
    assert_eq!(key_store.call_count(), 3);

    // Delete removes the key and reuses one derived subkey across load+save.
    assert!(
        store
            .delete(MAIL_CREDENTIAL_SERVICE, "acc-1")
            .expect("delete")
    );
    assert_eq!(key_store.call_count(), 4);
    assert_eq!(
        store
            .get(MAIL_CREDENTIAL_SERVICE, "acc-1")
            .expect("get after delete"),
        None
    );
}

#[test]
fn resolve_approval_approves_by_human_click_without_os_auth_and_prevents_double_approval()
 {
    let service = TuulikService::new(
        Storage::open_in_memory().expect("storage"),
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    );
    service
        .submit_approval_proposal(
            NewApprovalProposal {
                id: "dup-prop".to_owned(),
                kind: ApprovalKind::ExpungeMessages,
                title: "Expunge 5 messages".to_owned(),
                affected_count: 5,
                source: ApprovalSource::McpClient,
                payload_json: "{}".to_owned(),
                urgent_interactive: false,
                created_at: "2026-12-03T10:00:00Z".to_owned(),
                scheduled_window: None,
            },
            "10:00",
        )
        .expect("enqueue");

    let first = service
        .resolve_approval(
            &ApprovalDecisionDto {
                proposal_id: "dup-prop".to_owned(),
                approved: true,
                reviewer_note: Some("first".to_owned()),
            },
            "2026-12-03T12:30:00Z",
        )
        .expect("first approval succeeds");
    assert_eq!(first.status, ApprovalStatus::Approved);
    assert!(!first.os_auth_verified);
    assert_eq!(service.count_audit_logs().expect("audit count"), 1);

    let second = service.resolve_approval(
        &ApprovalDecisionDto {
            proposal_id: "dup-prop".to_owned(),
            approved: true,
            reviewer_note: Some("second".to_owned()),
        },
        "2026-12-03T12:31:00Z",
    );
    assert!(matches!(second, Err(CoreError::InvalidInput(_))));
    assert_eq!(
        service.count_audit_logs().expect("audit count unchanged"),
        1
    );
}

#[test]
fn corrupted_enum_in_sqlite_fails_closed_instead_of_defaulting() {
    let storage = Storage::open_in_memory().expect("storage");
    storage
        .enqueue_approval(&NewApprovalProposal {
            id: "corrupt-prop".to_owned(),
            kind: ApprovalKind::ExpungeMessages,
            title: "Test".to_owned(),
            affected_count: 1,
            source: ApprovalSource::McpClient,
            payload_json: "{}".to_owned(),
            urgent_interactive: false,
            created_at: "2026-12-03T10:00:00Z".to_owned(),
            scheduled_window: Some("12:30".to_owned()),
        })
        .expect("enqueue");

    storage
        .execute_raw_sql(
            "UPDATE approval_queue SET status = 'corrupted_value' WHERE id = 'corrupt-prop';",
        )
        .expect("corrupt row");

    assert!(matches!(
        storage.get_approval("corrupt-prop"),
        Err(CoreError::Storage(_))
    ));
}

#[test]
fn batched_approval_policy_orders_hhmm_numerically() {
    let policy = BatchedApprovalPolicy {
        review_windows: vec!["18:30".to_owned(), "9:30".to_owned()],
        batch_threshold: 5,
        allow_urgent_interactive: false,
        urgent_cooldown_secs: 300,
    };

    assert_eq!(policy.next_window_label("08:00").as_deref(), Some("9:30"));
    assert_eq!(policy.next_window_label("9:30").as_deref(), Some("18:30"));
    assert_eq!(policy.next_window_label("19:00").as_deref(), Some("9:30"));
    assert!(policy.should_trigger_batch_review(1, "09:30"));
    assert!(policy.should_trigger_batch_review(1, "9:30"));
}

#[test]
fn day2_credentials_contract_roundtrip_validation_and_zero_plaintext() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("tuulik.db");
    let enc_path = dir.path().join(CREDENTIALS_FILE_NAME);
    let key_store = Arc::new(CountingKeyStore::new(0x5A));
    let cred_store = Arc::new(LazyCredentialStore::new(
        enc_path.clone(),
        "uid:501:alex",
        key_store.clone(),
    ));

    let service = TuulikService::new(
        Storage::open(&db_path).expect("storage"),
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .with_credential_store(cred_store.clone());

    // Empty listing does not touch KeyStore at all.
    assert!(service.list_credentials().expect("list empty").is_empty());
    assert_eq!(key_store.call_count(), 0);

    // Invalid inputs are rejected with structured InvalidInput errors.
    for bad in [
        SaveCredentialRequest {
            id: String::new(),
            label: "OpenAI".to_owned(),
            kind: CredentialKind::AiApiKey,
            account_or_provider: "openai".to_owned(),
            secret: "sk-valid".to_owned(),
        },
        SaveCredentialRequest {
            id: "../escape".to_owned(),
            label: "OpenAI".to_owned(),
            kind: CredentialKind::AiApiKey,
            account_or_provider: "openai".to_owned(),
            secret: "sk-valid".to_owned(),
        },
        SaveCredentialRequest {
            id: "cred-1".to_owned(),
            label: "   ".to_owned(),
            kind: CredentialKind::AiApiKey,
            account_or_provider: "openai".to_owned(),
            secret: "sk-valid".to_owned(),
        },
        SaveCredentialRequest {
            id: "cred-1".to_owned(),
            label: "OpenAI".to_owned(),
            kind: CredentialKind::AiApiKey,
            account_or_provider: String::new(),
            secret: "sk-valid".to_owned(),
        },
        SaveCredentialRequest {
            id: "cred-1".to_owned(),
            label: "OpenAI".to_owned(),
            kind: CredentialKind::AiApiKey,
            account_or_provider: "openai".to_owned(),
            secret: "   ".to_owned(),
        },
    ] {
        assert!(matches!(
            service.save_credential(&bad),
            Err(CoreError::InvalidInput(_))
        ));
    }
    assert_eq!(key_store.call_count(), 0);

    let secret_plaintext = "sk-tuulik-day2-top-secret-99887766";
    let save_req = SaveCredentialRequest {
        id: "openai-main".to_owned(),
        label: "OpenAI Primary".to_owned(),
        kind: CredentialKind::AiApiKey,
        account_or_provider: "openai".to_owned(),
        secret: secret_plaintext.to_owned(),
    };
    // Debug must redact plaintext secret.
    let debug_out = format!("{save_req:?}");
    assert!(!debug_out.contains(secret_plaintext));
    assert!(debug_out.contains("[REDACTED]"));

    let summary = service.save_credential(&save_req).expect("save credential");
    let summary_json = serde_json::to_value(&summary).expect("json");
    assert_eq!(summary_json["id"], "openai-main");
    assert_eq!(summary_json["label"], "OpenAI Primary");
    assert_eq!(summary_json["kind"], "aiApiKey");
    assert_eq!(summary_json["accountOrProvider"], "openai");
    assert_eq!(summary_json["configured"], true);
    assert!(
        summary_json["updatedAt"]
            .as_str()
            .is_some_and(|s| s.ends_with('Z'))
    );
    assert!(!summary_json.to_string().contains(secret_plaintext));

    // All 4 CredentialKind variants serialize to exact camelCase strings.
    assert_eq!(
        serde_json::to_value(CredentialKind::MailPassword).expect("json"),
        "mailPassword"
    );
    assert_eq!(
        serde_json::to_value(CredentialKind::MailOauthToken).expect("json"),
        "mailOauthToken"
    );
    assert_eq!(
        serde_json::to_value(CredentialKind::AiApiKey).expect("json"),
        "aiApiKey"
    );
    assert_eq!(
        serde_json::to_value(CredentialKind::Custom).expect("json"),
        "custom"
    );

    // Listing returns metadata with configured=true and zero plaintext.
    let listed = service.list_credentials().expect("list credentials");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, "openai-main");
    assert!(listed[0].configured);
    assert!(service.credential_exists("openai-main").expect("exists"));

    // Plaintext must never appear in SQLite file or encrypted bundle.
    let db_bytes = std::fs::read(&db_path).expect("read db file");
    assert!(
        !db_bytes
            .windows(secret_plaintext.len())
            .any(|w| w == secret_plaintext.as_bytes())
    );
    let enc_bytes = std::fs::read(&enc_path).expect("read enc file");
    assert!(
        !enc_bytes
            .windows(secret_plaintext.len())
            .any(|w| w == secret_plaintext.as_bytes())
    );

    // Underlying LazyCredentialStore decrypts the stored secret.
    let decrypted = cred_store
        .get(AI_CREDENTIAL_SERVICE, "openai-main")
        .expect("decrypt")
        .expect("present");
    assert_eq!(decrypted.expose(), secret_plaintext);

    // Audit log recorded save.
    assert_eq!(service.count_audit_logs().expect("audit count"), 1);

    // Delete removes both metadata and encrypted secret; second delete is
    // idempotent `{ deleted: false }`.
    let del1 = service.delete_credential("openai-main").expect("delete 1");
    assert!(del1.deleted);
    assert!(service.list_credentials().expect("list empty").is_empty());
    assert!(
        !service
            .credential_exists("openai-main")
            .expect("not exists")
    );
    assert_eq!(
        cred_store
            .get(AI_CREDENTIAL_SERVICE, "openai-main")
            .expect("get after delete"),
        None
    );

    let del2 = service.delete_credential("openai-main").expect("delete 2");
    assert!(!del2.deleted);
    assert_eq!(service.count_audit_logs().expect("audit count"), 3);
}

#[test]
fn save_credential_kind_change_cleans_old_namespace_and_rolls_back_on_db_error()
{
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("tuulik.db");
    let enc_path = dir.path().join(CREDENTIALS_FILE_NAME);
    let key_store = Arc::new(CountingKeyStore::new(0x6B));
    let cred_store = Arc::new(LazyCredentialStore::new(
        enc_path,
        "uid:501:alex",
        key_store,
    ));
    let service = TuulikService::new(
        Storage::open(&db_path).expect("storage"),
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .with_credential_store(cred_store.clone());

    // 1. Initial save under MailPassword (`tuulik.mail`).
    service
        .save_credential(&SaveCredentialRequest {
            id: "shared-id".to_owned(),
            label: "Mail Secret".to_owned(),
            kind: CredentialKind::MailPassword,
            account_or_provider: "alex@163.com".to_owned(),
            secret: "mail-secret-v1".to_owned(),
        })
        .expect("initial mail save");
    assert_eq!(
        cred_store
            .get(MAIL_CREDENTIAL_SERVICE, "shared-id")
            .expect("get mail")
            .expect("present")
            .expose(),
        "mail-secret-v1"
    );

    // 2. Update same `id` with kind changed to AiApiKey (`tuulik.ai`).
    let updated = service
        .save_credential(&SaveCredentialRequest {
            id: "shared-id".to_owned(),
            label: "OpenAI Key".to_owned(),
            kind: CredentialKind::AiApiKey,
            account_or_provider: "openai".to_owned(),
            secret: "ai-secret-v2".to_owned(),
        })
        .expect("update kind to ai");
    assert_eq!(updated.kind, CredentialKind::AiApiKey);
    assert!(updated.configured);
    assert_eq!(
        cred_store
            .get(AI_CREDENTIAL_SERVICE, "shared-id")
            .expect("get ai")
            .expect("present")
            .expose(),
        "ai-secret-v2"
    );
    // Old namespace entry must be removed.
    assert_eq!(
        cred_store
            .get(MAIL_CREDENTIAL_SERVICE, "shared-id")
            .expect("old mail removed"),
        None
    );

    // 3. Inject a SQLite failure during a subsequent kind change
    //    (AiApiKey -> Custom) and verify the new namespace is rolled back
    //    while the old namespace stays intact.
    service
        .execute_raw_sql_for_test(
            "CREATE TRIGGER fail_cred_update
             BEFORE UPDATE ON credential_metadata
             BEGIN
                 SELECT RAISE(ABORT, 'simulated sqlite failure');
             END;",
        )
        .expect("install failing trigger");

    let failed = service.save_credential(&SaveCredentialRequest {
        id: "shared-id".to_owned(),
        label: "Custom Broken".to_owned(),
        kind: CredentialKind::Custom,
        account_or_provider: "custom-svc".to_owned(),
        secret: "custom-secret-v3".to_owned(),
    });
    assert!(matches!(failed, Err(CoreError::Storage(_))));

    // New namespace secret must have been rolled back; old AI secret remains.
    assert_eq!(
        cred_store
            .get(CUSTOM_CREDENTIAL_SERVICE, "shared-id")
            .expect("custom rolled back"),
        None
    );
    assert_eq!(
        cred_store
            .get(AI_CREDENTIAL_SERVICE, "shared-id")
            .expect("ai still intact")
            .expect("present")
            .expose(),
        "ai-secret-v2"
    );
    let listed = service.list_credentials().expect("list after rollback");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].kind, CredentialKind::AiApiKey);
    assert!(listed[0].configured);
}

#[test]
fn concurrent_save_and_delete_credential_preserves_consistency_and_accurate_audits()
 {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("tuulik.db");
    let enc_path = dir.path().join(CREDENTIALS_FILE_NAME);
    let key_store = Arc::new(CountingKeyStore::new(0x3C));
    let cred_store = Arc::new(LazyCredentialStore::new(
        enc_path,
        "uid:501:alex",
        key_store,
    ));
    let service = TuulikService::new(
        Storage::open(&db_path).expect("storage"),
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .with_credential_store(cred_store.clone())
    .into_shared();

    let mut handles = Vec::new();
    for worker in 0..6 {
        let svc = service.clone();
        handles.push(std::thread::spawn(move || {
            for iter in 0..15 {
                if (worker + iter) % 2 == 0 {
                    let kind = if iter % 3 == 0 {
                        CredentialKind::MailPassword
                    } else {
                        CredentialKind::AiApiKey
                    };
                    let _ = svc
                        .save_credential(&SaveCredentialRequest {
                            id: "race-cred".to_owned(),
                            label: format!("Worker {worker} #{iter}"),
                            kind,
                            account_or_provider: "provider".to_owned(),
                            secret: format!("secret-{worker}-{iter}"),
                        })
                        .expect("save must succeed");
                } else {
                    let _ = svc
                        .delete_credential("race-cred")
                        .expect("delete must succeed");
                }
            }
        }));
    }
    for handle in handles {
        handle.join().expect("worker thread joined");
    }

    // Metadata and encrypted store must agree with zero orphan entries.
    let listed = service.list_credentials().expect("final list");
    let configured_keys = cred_store
        .list_configured_keys()
        .expect("final configured keys");
    if listed.is_empty() {
        assert!(
            configured_keys.is_empty(),
            "orphan encrypted secret remained: {configured_keys:?}"
        );
    } else {
        assert_eq!(listed.len(), 1);
        assert!(listed[0].configured);
        assert_eq!(configured_keys.len(), 1);
    }

    // Every credential.delete audit entry must match its `deleted` boolean.
    let audits = service
        .list_audit_log_details_for_test()
        .expect("list audits");
    assert!(!audits.is_empty());
    for (action, affected_count, detail_json) in audits {
        if action == "credential.delete" {
            let parsed: serde_json::Value =
                serde_json::from_str(&detail_json).expect("valid audit json");
            let deleted = parsed["deleted"].as_bool().expect("deleted bool");
            assert_eq!(
                affected_count,
                u32::from(deleted),
                "inconsistent delete audit row: {detail_json}"
            );
        }
    }
}

#[test]
fn phase2_message_dao_and_account_creation_enforce_camel_case_and_zero_plaintext()
 {
    use crate::domain::ProviderRegion;
    use crate::dto::{
        CreateAccountRequest, ListMessagesRequest, MessageAttachmentDto,
        ProviderDetectionDto, SearchMessagesRequest,
    };

    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("tuulik.db");
    let enc_path = dir.path().join(CREDENTIALS_FILE_NAME);
    let key_store = Arc::new(CountingKeyStore::new(0x91));
    let cred_store = Arc::new(LazyCredentialStore::new(
        enc_path,
        "uid:501:alex",
        key_store,
    ));

    let service = TuulikService::new(
        Storage::open(&db_path).expect("storage"),
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .with_credential_store(cred_store.clone());

    let raw_secret = "super-secret-imap-auth-code-9988";
    let create_req = CreateAccountRequest {
        email: "dev@163.com".to_owned(),
        display_name: "Dev 163".to_owned(),
        provider_id: None,
        auth_mode: AuthMode::AppPassword,
        imap_host: None,
        imap_port: None,
        smtp_host: None,
        smtp_port: None,
        secret: raw_secret.to_owned(),
    };
    let debug_req = format!("{create_req:?}");
    assert!(!debug_req.contains(raw_secret));
    assert!(debug_req.contains("[REDACTED]"));

    let detected = ProviderDetectionDto {
        provider_id: "netease_163".to_owned(),
        display_name: "NetEase 163 Mail".to_owned(),
        region: ProviderRegion::China,
        imap_host: "imap.163.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.163.com".to_owned(),
        smtp_port: 465,
        recommended_auth: AuthMode::AppPassword,
        supported_auth_modes: vec![AuthMode::AppPassword],
        oauth_supported: false,
        auth_help_url: Some("https://help.mail.163.com/faq.htm".to_owned()),
        oauth_help_url: None,
        requires_rfc2971_id: true,
        max_concurrent_connections: 3,
        setup_hint: "Use NetEase auth code".to_owned(),
    };

    let account = service
        .create_account_with_secret(&create_req, &detected)
        .expect("create account");
    let account_json = serde_json::to_value(&account).expect("json");
    assert_eq!(account_json["email"], "dev@163.com");
    assert_eq!(account_json["displayName"], "Dev 163");
    assert_eq!(account_json["providerId"], "netease_163");
    assert!(!account_json.to_string().contains(raw_secret));

    let stored_secret = cred_store
        .get(MAIL_CREDENTIAL_SERVICE, &account.id)
        .expect("get")
        .expect("present");
    assert_eq!(stored_secret.expose(), raw_secret);

    service
        .upsert_message_record(&crate::NewMessageRecord {
            id: "msg-p2-1".to_owned(),
            account_id: account.id.clone(),
            remote_uid: 101,
            thread_id: "thr-p2-1".to_owned(),
            rfc_message_id: None,
            reply_to_email: None,
            in_reply_to: None,
            references_header: None,
            from_name: Some("Billing".to_owned()),
            from_email: "billing@example.com".to_owned(),
            from_domain: "example.com".to_owned(),
            to_emails: vec!["dev@163.com".to_owned()],
            cc_emails: vec!["finance@example.com".to_owned()],
            subject: "Invoice Q4".to_owned(),
            snippet: "Your Q4 invoice is ready".to_owned(),
            body_text: "Your Q4 invoice is ready".to_owned(),
            body_html: Some(
                "<p>Invoice</p><script>alert(1)</script><img src=\"https://cdn.example.com/logo.png\" width=\"200\" height=\"80\"><img src=\"https://track.example.com/p.gif\" width=\"1\" height=\"1\">"
                    .to_owned(),
            ),
            attachments: vec![MessageAttachmentDto {
                id: "att-1".to_owned(),
                filename: "q4.pdf".to_owned(),
                mime_type: "application/pdf".to_owned(),
                size_bytes: 2048,
            }],
            list_id: None,
            list_unsubscribe: None,
            list_unsub_post: None,
            folder_role: None,
            remote_msg_id: None,
            body_truncated: false,
            category_id: "finance".to_owned(),
            urgency: Urgency::Digest,
            triage_source: TriageSource::L1Decision,
            is_read: false,
            is_starred: true,
            received_at: 1_700_000_500,
        })
        .expect("upsert msg");

    let list = service
        .list_messages(&ListMessagesRequest {
            account_id: Some(account.id),
            category_id: Some("finance".to_owned()),
            folder_role: None,
            unread_only: Some(true),
            limit: Some(10),
            offset: Some(0),
            cursor: None,
            group_by_thread: None,
        })
        .expect("list messages");
    assert_eq!(list.total, 1);
    assert!(!list.has_more);
    assert_eq!(list.items.len(), 1);
    let list_json = serde_json::to_value(&list).expect("json");
    assert_eq!(list_json["hasMore"], false);
    assert_eq!(list_json["items"][0]["hasAttachments"], true);
    assert_eq!(list_json["items"][0]["isRead"], false);

    let detail = service.get_message_detail("msg-p2-1").expect("get detail");
    let detail_json = serde_json::to_value(&detail).expect("json");
    assert_eq!(
        detail_json["sanitizedHtmlUrl"],
        "tuulik-mail://localhost/message/msg-p2-1?remoteImages=0"
    );
    assert_eq!(detail_json["hasRemoteImages"], true);
    assert_eq!(detail_json["remoteImageCount"], 1);
    assert_eq!(detail_json["toEmails"][0], "dev@163.com");
    assert_eq!(detail_json["ccEmails"][0], "finance@example.com");
    assert_eq!(detail_json["attachments"][0]["filename"], "q4.pdf");

    let rendered_blocked = service
        .render_message_html("msg-p2-1", false)
        .expect("render blocked");
    assert!(!rendered_blocked.html.contains("<script"));
    assert!(!rendered_blocked.html.contains("track.example.com"));
    assert!(
        rendered_blocked
            .html
            .contains("data-tuulik-src=\"https://cdn.example.com/logo.png\"")
    );

    let rendered_allowed = service
        .render_message_html("msg-p2-1", true)
        .expect("render allowed");
    assert!(
        rendered_allowed
            .html
            .contains("src=\"https://cdn.example.com/logo.png\"")
    );

    let hits = service
        .search_messages_filtered(&SearchMessagesRequest {
            query: "Invoice".to_owned(),
            ..SearchMessagesRequest::default()
        })
        .expect("search");
    assert_eq!(hits.len(), 1);
    let hit_json = serde_json::to_value(&hits[0]).expect("json");
    assert_eq!(hit_json["threadId"], "thr-p2-1");
    assert!(hit_json.get("matchedSnippet").is_some());

    let marked = service
        .mark_message_read("msg-p2-1", true)
        .expect("mark read");
    assert!(marked.updated);
    assert!(
        service
            .get_message_detail("msg-p2-1")
            .expect("re-read")
            .is_read
    );
}

#[test]
fn create_account_and_sync_batch_are_atomic_and_preserve_local_triage() {
    use crate::domain::ProviderRegion;
    use crate::dto::{
        CreateAccountRequest, NewMessageRecord, ProviderDetectionDto,
    };
    use crate::storage::SyncCheckpointRecord;

    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("tuulik.db");
    let enc_path = dir.path().join(CREDENTIALS_FILE_NAME);
    let key_store = Arc::new(CountingKeyStore::new(0xA4));
    let cred_store = Arc::new(LazyCredentialStore::new(
        enc_path,
        "uid:501:alex",
        key_store,
    ));

    let service = TuulikService::new(
        Storage::open(&db_path).expect("storage"),
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .with_credential_store(cred_store.clone());

    let detected = ProviderDetectionDto {
        provider_id: "qq".to_owned(),
        display_name: "QQ Mail".to_owned(),
        region: ProviderRegion::China,
        imap_host: "imap.qq.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.qq.com".to_owned(),
        smtp_port: 465,
        recommended_auth: AuthMode::AppPassword,
        supported_auth_modes: vec![AuthMode::AppPassword],
        oauth_supported: false,
        auth_help_url: None,
        oauth_help_url: None,
        requires_rfc2971_id: false,
        max_concurrent_connections: 2,
        setup_hint: "QQ auth code".to_owned(),
    };

    // Inject a failure during `credential_metadata` insert to prove the single
    // SQLite transaction rolls back the `accounts` insert AND cleans up the
    // encrypted secret (zero orphan account rows or secrets).
    service
        .execute_raw_sql_for_test(
            "CREATE TRIGGER fail_cred_meta_insert
             BEFORE INSERT ON credential_metadata
             BEGIN
                 SELECT RAISE(ABORT, 'simulated credential_metadata failure');
             END;",
        )
        .expect("install trigger");

    let failed = service.create_account_with_secret(
        &CreateAccountRequest {
            email: "atomic@qq.com".to_owned(),
            display_name: "Atomic QQ".to_owned(),
            provider_id: None,
            auth_mode: AuthMode::AppPassword,
            imap_host: None,
            imap_port: None,
            smtp_host: None,
            smtp_port: None,
            secret: "secret-should-be-rolled-back".to_owned(),
        },
        &detected,
    );
    assert!(matches!(failed, Err(CoreError::Storage(_))));
    assert!(
        service.list_accounts().expect("list accounts").is_empty(),
        "orphan account row must not remain after rolled-back transaction"
    );
    assert!(
        cred_store.list_configured_keys().expect("keys").is_empty(),
        "encrypted secret must be cleaned up on transaction rollback"
    );

    // Drop the trigger, create the account cleanly, and verify synced batch
    // conflict updates preserve local `category_id` and `urgency`.
    service
        .execute_raw_sql_for_test("DROP TRIGGER fail_cred_meta_insert;")
        .expect("drop trigger");

    let acc = service
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "atomic@qq.com".to_owned(),
                display_name: "Atomic QQ".to_owned(),
                provider_id: None,
                auth_mode: AuthMode::AppPassword,
                imap_host: None,
                imap_port: None,
                smtp_host: None,
                smtp_port: None,
                secret: "qq-secret-ok".to_owned(),
            },
            &detected,
        )
        .expect("create account");

    let initial_msg = NewMessageRecord {
        id: "msg-preserve-1".to_owned(),
        account_id: acc.id.clone(),
        remote_uid: 77,
        thread_id: "thr-77".to_owned(),
        rfc_message_id: None,
        reply_to_email: None,
        in_reply_to: None,
        references_header: None,
        from_name: Some("Bank".to_owned()),
        from_email: "alerts@bank.example".to_owned(),
        from_domain: "bank.example".to_owned(),
        to_emails: vec!["atomic@qq.com".to_owned()],
        cc_emails: Vec::new(),
        subject: "Statement".to_owned(),
        snippet: "Monthly statement".to_owned(),
        body_text: "Monthly statement".to_owned(),
        body_html: None,
        attachments: Vec::new(),
        list_id: None,
        list_unsubscribe: None,
        list_unsub_post: None,
        folder_role: None,
        remote_msg_id: None,
        body_truncated: false,
        category_id: "finance".to_owned(),
        urgency: Urgency::Instant,
        triage_source: TriageSource::UserMark,
        is_read: false,
        is_starred: false,
        received_at: 1_700_000_100,
    };
    service
        .apply_synced_folder_batch(
            &acc.id,
            false,
            std::slice::from_ref(&initial_msg),
            &SyncCheckpointRecord {
                account_id: acc.id.clone(),
                folder: "INBOX".to_owned(),
                uid_validity: Some(10),
                highest_modseq: Some(1),
                last_seen_uid: 77,
                updated_at: 1_700_000_101,
                ..SyncCheckpointRecord::default()
            },
        )
        .expect("initial batch");

    // Re-sync same `(account_id, remote_uid = 77)` with default fallback
    // `work`/`Digest` and `is_read = true`: flag updates apply, while local
    // `finance`/`Instant` triage classification is preserved.
    let resynced = NewMessageRecord {
        id: "msg-new-uuid-ignored".to_owned(),
        category_id: "work".to_owned(),
        urgency: Urgency::Digest,
        is_read: true,
        ..initial_msg
    };
    service
        .apply_synced_folder_batch(
            &acc.id,
            false,
            &[resynced],
            &SyncCheckpointRecord {
                account_id: acc.id.clone(),
                folder: "INBOX".to_owned(),
                uid_validity: Some(10),
                highest_modseq: Some(2),
                last_seen_uid: 77,
                updated_at: 1_700_000_200,
                ..SyncCheckpointRecord::default()
            },
        )
        .expect("resync batch");

    let detail = service
        .get_message_detail("msg-preserve-1")
        .expect("preserved id");
    assert_eq!(detail.category_id, "finance");
    assert_eq!(detail.urgency, Urgency::Instant);
    assert!(detail.is_read);
}

#[test]
fn analytics_cleanup_sql_backfill_and_audit_columns() {
    use crate::analytics::RichAnalysisRecord;
    let mut storage = Storage::open_in_memory().expect("db");
    let now = 1_780_000_000_i64;
    let acc = NewAccount {
        id: "acc-sql".to_owned(),
        email: "sql@163.com".to_owned(),
        display_name: "SQL".to_owned(),
        provider_id: "netease_163".to_owned(),
        auth_mode: AuthMode::AppPassword,
        credential_ref: "cred-sql".to_owned(),
        imap_host: "imap.163.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.163.com".to_owned(),
        smtp_port: 465,
        sync_status: SyncStatus::Idle,
        last_sync_at: None,
        created_at: now,
    };
    storage.insert_account(&acc).expect("insert acc");
    storage
        .upsert_message_record(&crate::NewMessageRecord {
            id: "msg-sql-1".to_owned(),
            account_id: "acc-sql".to_owned(),
            remote_uid: 101,
            thread_id: "thr-sql".to_owned(),
            rfc_message_id: None,
            reply_to_email: None,
            in_reply_to: None,
            references_header: None,
            from_name: None,
            from_email: "news@sql.example".to_owned(),
            from_domain: "sql.example".to_owned(),
            to_emails: vec!["sql@163.com".to_owned()],
            cc_emails: Vec::new(),
            subject: "Invoice 1".to_owned(),
            snippet: "Invoice 1".to_owned(),
            body_text: "Invoice body".to_owned(),
            body_html: None,
            attachments: Vec::new(),
            list_id: Some("list.sql.example".to_owned()),
            list_unsubscribe: None,
            list_unsub_post: None,
            folder_role: None,
            remote_msg_id: None,
            body_truncated: false,
            category_id: "finance".to_owned(),
            urgency: Urgency::Digest,
            triage_source: TriageSource::L2Llm,
            is_read: false,
            is_starred: false,
            received_at: now - 1_000,
        })
        .expect("insert msg");
    storage
        .record_analysis_entry(&RichAnalysisRecord {
            id: "ar-sql-1".to_owned(),
            message_id: "msg-sql-1".to_owned(),
            account_id: "acc-sql".to_owned(),
            from_email: "news@sql.example".to_owned(),
            from_domain: "sql.example".to_owned(),
            list_id: None,
            subject_fingerprint: String::new(),
            source: TriageSource::L2Llm,
            rule_id: None,
            model_id: Some("gpt-4o-mini".to_owned()),
            predicted_category: "finance".to_owned(),
            predicted_urgency: Urgency::Digest,
            confidence: 0.95,
            was_corrected: false,
            corrected_category: None,
            corrected_urgency: None,
            latency_ms: 150,
            prompt_tokens: 400,
            completion_tokens: 80,
            opened_at: None,
            cleaned_at: None,
            created_at: now - 500,
        })
        .expect("record analysis");

    storage
        .record_message_behavior(
            "msg-sql-1",
            crate::analytics::MessageBehaviorAction::Opened,
            now - 100,
        )
        .expect("opened");
    storage
        .record_message_behavior(
            "msg-sql-1",
            crate::analytics::MessageBehaviorAction::Archived,
            now - 50,
        )
        .expect("archived");

    let (list_id, subj_fp, opened_at, cleaned_at): (
        Option<String>,
        String,
        Option<i64>,
        Option<i64>,
    ) = storage
        .conn
        .query_row(
            "SELECT list_id, subject_fingerprint, opened_at, cleaned_at
             FROM analysis_records
             WHERE id = 'ar-sql-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .expect("query analysis_records");
    assert_eq!(list_id.as_deref(), Some("list.sql.example"));
    assert!(!subj_fp.is_empty());
    assert_eq!(opened_at, Some(now - 100));
    assert_eq!(cleaned_at, Some(now - 50));
}

#[test]
fn distillation_approval_propagates_os_auth_verified_to_dto_and_audit() {
    let mut storage = Storage::open_in_memory().expect("db");
    let now = 1_780_000_000_i64;
    storage
        .enqueue_approval(&crate::NewApprovalProposal {
            id: "prop-os-auth-prop".to_owned(),
            kind: crate::ApprovalKind::HighRiskUnsubscribe,
            title: "Verify osAuthVerified propagation".to_owned(),
            affected_count: 1,
            source: crate::ApprovalSource::DaemonDistill,
            payload_json: serde_json::json!({
                "proposalType": "suggest_unsub",
                "distillationProposalId": "dp-auth-1",
                "runId": "run-auth-1"
            })
            .to_string(),
            urgent_interactive: false,
            created_at: "2026-06-01T00:00:00Z".to_owned(),
            scheduled_window: Some("02:30".to_owned()),
        })
        .expect("enqueue");
    let record = storage
        .get_approval("prop-os-auth-prop")
        .expect("get")
        .expect("record");
    let dto = storage
        .apply_approved_proposal_atomic(&record, Some("ok"), true, now)
        .expect("apply");
    assert!(dto.os_auth_verified);
    let verified_flag: i64 = storage
        .conn
        .query_row(
            "SELECT os_auth_verified FROM audit_logs ORDER BY rowid DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .expect("audit row");
    assert_eq!(verified_flag, 1);
}

/// [TC-004] Directly calling `Storage::apply_approved_proposal_atomic` on an
/// `ApprovalKind::SendEmail` proposal fails closed even when
/// `os_auth_verified == true`.
#[test]
fn tc_004_apply_approved_send_email_fails_closed_in_core() {
    let mut storage = Storage::open_in_memory().expect("open");
    let now = 1_760_000_000_i64;
    storage
        .enqueue_approval(&crate::NewApprovalProposal {
            id: "prop-send-fail-closed".to_owned(),
            kind: crate::ApprovalKind::SendEmail,
            title: "发送测试邮件".to_owned(),
            affected_count: 1,
            source: crate::ApprovalSource::McpClient,
            payload_json: serde_json::json!({
                "accountId": "acc-1",
                "accountEmail": "me@example.com",
                "to": ["bob@example.com"],
                "cc": [],
                "bcc": [],
                "subject": "Test",
                "bodyText": "Body",
                "bodyHtml": null,
                "reason": "test"
            })
            .to_string(),
            urgent_interactive: false,
            created_at: "2026-06-01T00:00:00Z".to_owned(),
            scheduled_window: Some("02:30".to_owned()),
        })
        .expect("enqueue");
    let record = storage
        .get_approval("prop-send-fail-closed")
        .expect("get")
        .expect("record");
    let dto = storage
        .apply_approved_proposal_atomic(&record, Some("ok"), true, now)
        .expect("apply");
    assert_eq!(dto.status, crate::BatchApprovalResultStatus::Failed);
    let still_pending = storage
        .get_approval("prop-send-fail-closed")
        .expect("get after")
        .expect("record after");
    assert_eq!(
        still_pending.status,
        crate::ApprovalStatus::PendingBatchReview
    );
}

#[test]
fn polish_folder_filtering_counts_starred_restore_spam_and_delete_account() {
    use crate::cleanup::{CleanupAction, ExecuteCleanupRequest};
    use crate::domain::ProviderRegion;
    use crate::dto::{
        CreateAccountRequest, ListMessagesRequest, MarkNotSpamRequest,
        MessageBatchActionStatus, NewRule, OAuthLoginStatus,
        ProviderDetectionDto, ReportSpamRequest, RestoreMessagesRequest,
        SetMessageStarredRequest, StartOAuthLoginRequest,
        StartOAuthLoginResponseDto, TestAccountConnectionRequest,
    };
    use crate::storage::SyncCheckpointRecord;

    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("polish.db");
    let enc_path = dir.path().join(CREDENTIALS_FILE_NAME);
    let key_store = Arc::new(CountingKeyStore::new(0xB7));
    let cred_store = Arc::new(LazyCredentialStore::new(
        enc_path,
        "uid:501:polish",
        key_store,
    ));

    let service = TuulikService::new(
        Storage::open(&db_path).expect("open db"),
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .with_credential_store(cred_store.clone());

    let detected = ProviderDetectionDto {
        provider_id: "qq".to_owned(),
        display_name: "QQ Mail".to_owned(),
        region: ProviderRegion::China,
        imap_host: "imap.qq.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.qq.com".to_owned(),
        smtp_port: 465,
        recommended_auth: AuthMode::AppPassword,
        supported_auth_modes: vec![AuthMode::AppPassword],
        oauth_supported: false,
        auth_help_url: Some("https://wx.mail.qq.com/".to_owned()),
        oauth_help_url: None,
        requires_rfc2971_id: false,
        max_concurrent_connections: 2,
        setup_hint: "Use QQ auth code".to_owned(),
    };

    let acc1 = service
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "one@qq.com".to_owned(),
                display_name: "Account One".to_owned(),
                provider_id: Some("qq".to_owned()),
                auth_mode: AuthMode::AppPassword,
                imap_host: None,
                imap_port: None,
                smtp_host: None,
                smtp_port: None,
                secret: "qq-secret-1".to_owned(),
            },
            &detected,
        )
        .expect("create acc1");
    let acc2 = service
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "two@qq.com".to_owned(),
                display_name: "Account Two".to_owned(),
                provider_id: Some("qq".to_owned()),
                auth_mode: AuthMode::AppPassword,
                imap_host: None,
                imap_port: None,
                smtp_host: None,
                smtp_port: None,
                secret: "qq-secret-2".to_owned(),
            },
            &detected,
        )
        .expect("create acc2");

    let insert_msg = |id: &str,
                      account_id: &str,
                      uid: i64,
                      is_read: bool,
                      is_starred: bool| {
        service
            .upsert_message_record(&crate::NewMessageRecord {
                id: id.to_owned(),
                account_id: account_id.to_owned(),
                remote_uid: uid,
                thread_id: format!("thr-{id}"),
                rfc_message_id: None,
                reply_to_email: None,
                in_reply_to: None,
                references_header: None,
                from_name: Some("Sender".to_owned()),
                from_email: "sender@example.com".to_owned(),
                from_domain: "example.com".to_owned(),
                to_emails: vec!["one@qq.com".to_owned()],
                cc_emails: Vec::new(),
                subject: format!("Subject {id}"),
                snippet: format!("Snippet {id}"),
                body_text: format!("Body {id} searchable_unique_{account_id}"),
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
                is_read,
                is_starred,
                received_at: 1_780_000_000 + uid,
            })
            .expect("upsert msg");
    };

    insert_msg("m-in-1", &acc1.id, 1, false, true);
    insert_msg("m-in-2", &acc1.id, 2, true, false);
    insert_msg("m-arch", &acc1.id, 3, false, false);
    insert_msg("m-trash", &acc1.id, 4, false, false);
    insert_msg("m-spam", &acc1.id, 5, false, true);
    insert_msg("m-acc2", &acc2.id, 6, false, false);

    // Archive m-arch, star it inside archive, Trash m-trash via execute_cleanup
    // (verifying is_deleted_local remains 0 for Trash), and report m-spam as
    // spam.
    let arch_res = service
        .execute_cleanup(&ExecuteCleanupRequest {
            action: CleanupAction::Archive,
            message_ids: vec!["m-arch".to_owned()],
            reason: None,
            urgent_interactive: None,
        })
        .expect("archive");
    assert_eq!(arch_res.affected_count, 1);
    let star_arch = service
        .set_message_starred(&SetMessageStarredRequest {
            message_ids: vec!["m-arch".to_owned()],
            is_starred: true,
        })
        .expect("star archived");
    assert_eq!(star_arch.updated_count, 1);
    let trash_res = service
        .execute_cleanup(&ExecuteCleanupRequest {
            action: CleanupAction::Trash,
            message_ids: vec!["m-trash".to_owned()],
            reason: None,
            urgent_interactive: None,
        })
        .expect("trash");
    assert_eq!(trash_res.affected_count, 1);
    let spam_res = service
        .report_spam(&ReportSpamRequest {
            message_ids: vec!["m-spam".to_owned(), "m-missing".to_owned()],
        })
        .expect("report_spam");
    assert_eq!(spam_res.status, MessageBatchActionStatus::Partial);
    assert_eq!(spam_res.affected_count, 1);
    assert_eq!(spam_res.errors.len(), 1);
    assert_eq!(spam_res.errors[0].message_id, "m-missing");

    // Star m-trash directly in DB to ensure starred view & starredTotal exclude
    // starred items inside trash/spam.
    service
        .execute_raw_sql_for_test(
            "UPDATE messages SET is_starred = 1 WHERE id = 'm-trash'",
        )
        .expect("star trashed message");

    // Default list_messages (folderRole == None) MUST return only inbox items.
    let inbox_default = service
        .list_messages(&ListMessagesRequest::default())
        .expect("default inbox");
    let inbox_ids: Vec<&str> =
        inbox_default.items.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(inbox_ids, vec!["m-acc2", "m-in-2", "m-in-1"]);
    assert_eq!(inbox_default.items[0].folder_role, "inbox");

    // Explicit folder filters match exact roles.
    let starred = service
        .list_messages(&ListMessagesRequest {
            folder_role: Some("starred".to_owned()),
            ..ListMessagesRequest::default()
        })
        .expect("starred");
    let starred_ids: Vec<&str> =
        starred.items.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(starred_ids, vec!["m-arch", "m-in-1"]);

    let archived = service
        .list_messages(&ListMessagesRequest {
            folder_role: Some("archive".to_owned()),
            ..ListMessagesRequest::default()
        })
        .expect("archive");
    assert_eq!(archived.items.len(), 1);
    assert_eq!(archived.items[0].id, "m-arch");
    assert_eq!(archived.items[0].folder_role, "archive");

    let trashed = service
        .list_messages(&ListMessagesRequest {
            folder_role: Some("trash".to_owned()),
            ..ListMessagesRequest::default()
        })
        .expect("trash");
    assert_eq!(trashed.items.len(), 1);
    assert_eq!(trashed.items[0].id, "m-trash");
    assert_eq!(trashed.items[0].folder_role, "trash");

    let spam = service
        .list_messages(&ListMessagesRequest {
            folder_role: Some("spam".to_owned()),
            ..ListMessagesRequest::default()
        })
        .expect("spam");
    assert_eq!(spam.items.len(), 1);
    assert_eq!(spam.items[0].id, "m-spam");
    assert_eq!(spam.items[0].folder_role, "spam");

    let all = service
        .list_messages(&ListMessagesRequest {
            folder_role: Some("all".to_owned()),
            ..ListMessagesRequest::default()
        })
        .expect("all");
    // Gmail "All Mail" semantics exclude trash, spam, and expunged messages.
    assert_eq!(all.total, 4);
    let all_ids: Vec<&str> = all.items.iter().map(|m| m.id.as_str()).collect();
    assert!(!all_ids.contains(&"m-trash"));
    assert!(!all_ids.contains(&"m-spam"));

    assert!(
        service
            .list_messages(&ListMessagesRequest {
                folder_role: Some("bogus".to_owned()),
                ..ListMessagesRequest::default()
            })
            .is_err(),
        "unsupported folderRole must fail closed"
    );

    // Folder counts match list_messages queries (all accounts + per-account O(1) buckets).
    let counts_all = service.get_folder_counts(None).expect("counts all");
    assert_eq!(counts_all.inbox_unread, 2);
    assert_eq!(counts_all.inbox_total, 3);
    assert_eq!(counts_all.starred_total, 2);
    assert_eq!(counts_all.archive_total, 1);
    assert_eq!(counts_all.spam_total, 1);
    assert_eq!(counts_all.trash_total, 1);
    assert_eq!(counts_all.by_account.len(), 2);
    let acc1_bucket = counts_all.by_account.get(&acc1.id).expect("acc1 bucket");
    assert_eq!(acc1_bucket.inbox_unread, 1);
    assert_eq!(acc1_bucket.inbox_total, 2);
    assert_eq!(acc1_bucket.starred_total, 2);
    assert_eq!(acc1_bucket.archive_total, 1);
    assert_eq!(acc1_bucket.spam_total, 1);
    assert_eq!(acc1_bucket.trash_total, 1);
    let acc2_bucket = counts_all.by_account.get(&acc2.id).expect("acc2 bucket");
    assert_eq!(acc2_bucket.inbox_unread, 1);
    assert_eq!(acc2_bucket.inbox_total, 1);
    assert_eq!(acc2_bucket.starred_total, 0);
    assert_eq!(acc2_bucket.archive_total, 0);
    assert_eq!(acc2_bucket.spam_total, 0);
    assert_eq!(acc2_bucket.trash_total, 0);

    let counts_acc1 = service
        .get_folder_counts(Some(&acc1.id))
        .expect("counts acc1");
    assert_eq!(counts_acc1.inbox_unread, 1);
    assert_eq!(counts_acc1.inbox_total, 2);
    assert_eq!(counts_acc1.starred_total, 2);
    assert_eq!(counts_acc1.by_account.len(), 1);
    assert!(counts_acc1.by_account.contains_key(&acc1.id));
    assert!(!counts_acc1.by_account.contains_key(&acc2.id));

    // Accounts & categories unread counts only count inbox items.
    let accts = service.list_accounts().expect("list accounts");
    let a1_summary = accts.iter().find(|a| a.id == acc1.id).expect("acc1");
    assert_eq!(a1_summary.unread_count, 1);

    // set_message_starred updates starredTotal and detail.folder_role.
    let star_res = service
        .set_message_starred(&SetMessageStarredRequest {
            message_ids: vec!["m-in-2".to_owned()],
            is_starred: true,
        })
        .expect("star m-in-2");
    assert_eq!(star_res.updated_count, 1);
    assert_eq!(service.get_folder_counts(None).expect("c").starred_total, 3);

    // restore_messages & mark_not_spam move items back to inbox cleanly.
    let restore_res = service
        .restore_messages(&RestoreMessagesRequest {
            message_ids: vec!["m-arch".to_owned(), "m-trash".to_owned()],
            target_folder: None,
        })
        .expect("restore");
    assert_eq!(restore_res.status, MessageBatchActionStatus::Completed);
    assert_eq!(restore_res.affected_count, 2);
    assert_eq!(
        service
            .get_message_detail("m-trash")
            .expect("detail")
            .folder_role,
        "inbox"
    );

    let not_spam_res = service
        .mark_not_spam(&MarkNotSpamRequest {
            message_ids: vec!["m-spam".to_owned()],
        })
        .expect("mark_not_spam");
    assert_eq!(not_spam_res.status, MessageBatchActionStatus::Completed);
    assert_eq!(not_spam_res.affected_count, 1);

    let counts_after_restore = service
        .get_folder_counts(None)
        .expect("counts after restore");
    assert_eq!(counts_after_restore.inbox_total, 6);
    assert_eq!(counts_after_restore.archive_total, 0);
    assert_eq!(counts_after_restore.spam_total, 0);
    assert_eq!(counts_after_restore.trash_total, 0);

    // Seed account-scoped rule & checkpoint for acc1, then delete_account.
    service
        .add_rule(&NewRule {
            id: "rule-acc1".to_owned(),
            match_type: RuleMatchType::Domain,
            match_value: "example.com".to_owned(),
            account_scope: Some(acc1.id.clone()),
            target_category_id: "work".to_owned(),
            urgency_override: None,
            source: RuleSource::User,
            pinned: false,
            priority: 100,
            created_at: 1_780_000_000,
        })
        .expect("add scoped rule");
    service
        .upsert_sync_checkpoint(&SyncCheckpointRecord {
            account_id: acc1.id.clone(),
            folder: "INBOX".to_owned(),
            uid_validity: Some(42),
            highest_modseq: None,
            last_seen_uid: 5,
            updated_at: 1_780_000_000,
            ..SyncCheckpointRecord::default()
        })
        .expect("upsert checkpoint");

    let del = service.delete_account(&acc1.id).expect("delete acc1");
    assert!(del.deleted);
    assert!(
        cred_store
            .get(MAIL_CREDENTIAL_SERVICE, &acc1.id)
            .expect("cred get")
            .is_none(),
        "deleted account secret must be removed from LazyCredentialStore"
    );
    assert!(
        service
            .get_sync_checkpoint(&acc1.id, "INBOX")
            .expect("cp")
            .is_none()
    );
    assert!(
        service
            .search_messages(&format!("searchable_unique_{}", acc1.id), 10)
            .expect("search")
            .is_empty(),
        "FTS5 entries for deleted account must be removed"
    );
    assert_eq!(service.list_accounts().expect("accts").len(), 1);
    assert!(
        cred_store
            .get(MAIL_CREDENTIAL_SERVICE, &acc2.id)
            .expect("acc2 secret")
            .is_some(),
        "deleting acc1 must leave acc2 untouched"
    );

    // Idempotent second delete returns deleted: false.
    assert!(
        !service
            .delete_account(&acc1.id)
            .expect("idempotent delete")
            .deleted
    );

    // Verify new auth DTOs redact secrets & serialize camelCase.
    let conn_req = TestAccountConnectionRequest {
        email: "dev@qq.com".to_owned(),
        provider_id: Some("qq".to_owned()),
        auth_mode: AuthMode::AppPassword,
        imap_host: None,
        imap_port: None,
        smtp_host: None,
        smtp_port: None,
        secret: "never-leak-conn-secret".to_owned(),
    };
    assert!(!format!("{conn_req:?}").contains("never-leak-conn-secret"));
    assert!(format!("{conn_req:?}").contains("[REDACTED]"));

    let oauth_req = StartOAuthLoginRequest {
        provider_id: "gmail".to_owned(),
        account_id: None,
        email_hint: Some("alice@gmail.com".to_owned()),
        client_id_override: Some("cid-123".to_owned()),
        client_secret_override: Some("never-leak-client-secret".to_owned()),
        session_id: None,
        open_browser: None,
    };
    assert!(!format!("{oauth_req:?}").contains("never-leak-client-secret"));

    let oauth_resp = StartOAuthLoginResponseDto {
        status: OAuthLoginStatus::ClientIdRequired,
        email: None,
        access_token_expires_at: None,
        token_payload_json: Some("never-leak-token-json".to_owned()),
        message: "client id required".to_owned(),
    };
    assert!(!format!("{oauth_resp:?}").contains("never-leak-token-json"));
    let resp_json = serde_json::to_value(&oauth_resp).expect("json");
    assert_eq!(resp_json["status"], "clientIdRequired");
}

#[test]
fn migration_v8_clears_legacy_trash_deleted_local_flag() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("legacy_v7.db");

    // Simulate a database upgraded to v8 where a legacy row in Trash had
    // `is_deleted_local = 1`: re-applying v8 backfill or opening DB keeps
    // trash visible cleanly.
    let storage = Storage::open(&db_path).expect("open db");
    storage
        .execute_raw_sql(
            "INSERT INTO accounts (
                id, email, display_name, provider_id, auth_mode,
                credential_ref, imap_host, imap_port, smtp_host, smtp_port,
                created_at, updated_at
             ) VALUES (
                'acc-legacy', 'legacy@163.com', 'Legacy', 'netease_163',
                'app_password', 'tuulik.mail:acc-legacy', 'imap.163.com',
                993, 'smtp.163.com', 465, 1, 1
             );
             INSERT INTO messages (
                id, account_id, remote_uid, thread_id, from_email, from_domain,
                subject, snippet, body_text, category_id, urgency,
                triage_source, folder_role, is_deleted_local, received_at,
                created_at
             ) VALUES (
                'm-legacy-trash', 'acc-legacy', 1, 't-1', 'a@b.com', 'b.com',
                'Legacy Trash', 's', 'b', 'work', 'digest', 'fallback',
                'trash', 1, 100, 100
             );
             DELETE FROM schema_migrations WHERE version >= 8;",
        )
        .expect("seed legacy v7 trash");
    drop(storage);

    let migrated = Storage::open(&db_path).expect("migrate v7 -> v8");
    assert_eq!(migrated.schema_version().expect("version"), 23);
    let list = migrated
        .list_messages(&crate::dto::ListMessagesRequest {
            folder_role: Some("trash".to_owned()),
            ..crate::dto::ListMessagesRequest::default()
        })
        .expect("trash visible after v8 migration");
    assert_eq!(list.items.len(), 1);
    assert_eq!(list.items[0].id, "m-legacy-trash");
}

#[test]
fn rfc3339_unix_secs_serializes_utc_and_validates_calendar_strictly() {
    use crate::dto::{
        MessageDetailDto, MessageSearchHitDto, MessageSummaryDto,
        rfc3339_unix_secs,
    };

    let summary = MessageSummaryDto {
        id: "m-ts".to_owned(),
        account_id: "acc-1".to_owned(),
        thread_id: "thr-1".to_owned(),
        from_name: None,
        from_email: "sender@example.com".to_owned(),
        subject: "Subject".to_owned(),
        snippet: "Snippet".to_owned(),
        category_id: "work".to_owned(),
        urgency: Urgency::Digest,
        is_read: false,
        is_starred: false,
        folder_role: "inbox".to_owned(),
        has_attachments: false,
        received_at: 1_796_363_333,
        thread_count: 1,
        thread_unread_count: 1,
        thread_has_starred: false,
        thread_has_attachments: false,
        thread_participants: Vec::new(),
        subject_fingerprint: String::new(),
        has_otp: false,
        merge_eligible: true,
    };

    let json = serde_json::to_value(&summary).expect("serialize summary");
    let ts_str = json["receivedAt"].as_str().expect("rfc3339 string");
    assert!(ts_str.ends_with('Z'));
    assert_eq!(ts_str, crate::service::format_unix_rfc3339(1_796_363_333));

    let roundtrip: MessageSummaryDto =
        serde_json::from_value(json).expect("roundtrip summary");
    assert_eq!(roundtrip.received_at, 1_796_363_333);

    // Backward-compatible deserialization from integer Unix seconds.
    let int_json = serde_json::json!({
        "id": "m-hit",
        "accountId": "acc-1",
        "threadId": "thr-1",
        "fromName": null,
        "fromEmail": "sender@example.com",
        "subject": "Subj",
        "snippet": "Snip",
        "matchedSnippet": "Snip",
        "categoryId": "work",
        "urgency": "instant",
        "isRead": false,
        "isStarred": false,
        "hasAttachments": false,
        "receivedAt": 1_700_000_000_i64,
        "score": 1.0
    });
    let hit: MessageSearchHitDto =
        serde_json::from_value(int_json).expect("deserialize int unix secs");
    assert_eq!(hit.received_at, 1_700_000_000);
    let hit_json = serde_json::to_value(&hit).expect("serialize hit");
    assert_eq!(hit_json["receivedAt"], "2023-11-14T22:13:20Z");

    let detail = MessageDetailDto {
        id: "m-det".to_owned(),
        account_id: "acc-1".to_owned(),
        thread_id: "thr-1".to_owned(),
        from_name: Some("Alice".to_owned()),
        from_email: "alice@example.com".to_owned(),
        to_emails: vec!["me@example.com".to_owned()],
        cc_emails: Vec::new(),
        subject: "Detail".to_owned(),
        category_id: "work".to_owned(),
        urgency: Urgency::Digest,
        is_read: true,
        is_starred: false,
        folder_role: "inbox".to_owned(),
        received_at: 1_709_164_800, // 2024-02-29T00:00:00Z (leap year)
        body_text: "Hi".to_owned(),
        sanitized_html_url:
            "tuulik-mail://localhost/message/m-det?remoteImages=0".to_owned(),
        has_remote_images: false,
        remote_image_count: 0,
        attachments: Vec::new(),
        has_otp: false,
        body_truncated: false,
    };
    let det_val = serde_json::to_value(&detail).expect("serialize detail");
    assert_eq!(det_val["receivedAt"], "2024-02-29T00:00:00Z");

    // Timezone offset & fractional seconds support.
    assert_eq!(
        rfc3339_unix_secs::parse_rfc3339_unix_secs(
            "2024-02-29T08:00:00.123+08:00"
        )
        .expect("valid leap +08:00"),
        1_709_164_800
    );

    // Invalid calendar / range / overflow cases must all be rejected.
    for invalid in [
        "2026-02-30T00:00:00Z",
        "2025-02-29T00:00:00Z",
        "2026-04-31T00:00:00Z",
        "2026-00-10T00:00:00Z",
        "2026-13-10T00:00:00Z",
        "2026-01-00T00:00:00Z",
        "2026-01-32T00:00:00Z",
        "2026-01-10T24:00:00Z",
        "2026-01-10T00:60:00Z",
        "2026-01-10T00:00:60Z",
        "2026-01-10T00:00:00+25:00",
        "2026-01-10T00:00:00.",
        "2026-01-01T00:00:€Z",
        "2026-01-01T00:00:0éZ",
        "2026-01-01T00:00:00中Z",
        "not-a-timestamp",
    ] {
        assert!(
            rfc3339_unix_secs::parse_rfc3339_unix_secs(invalid).is_err(),
            "expected invalid RFC-3339 rejection for `{invalid}`"
        );
    }
}

#[test]
fn normalize_optional_account_id_unifies_list_and_folder_counts() {
    let storage = Storage::open_in_memory().expect("db");
    for (id, email) in [("acc-a", "a@example.com"), ("acc-b", "b@example.com")]
    {
        storage
            .insert_account(&NewAccount {
                id: id.to_owned(),
                email: email.to_owned(),
                display_name: id.to_owned(),
                provider_id: "gmail".to_owned(),
                auth_mode: AuthMode::AppPassword,
                credential_ref: format!("tuulik.mail:{id}"),
                imap_host: "imap.gmail.com".to_owned(),
                imap_port: 993,
                smtp_host: "smtp.gmail.com".to_owned(),
                smtp_port: 465,
                sync_status: SyncStatus::Idle,
                last_sync_at: None,
                created_at: 1_700_000_000,
            })
            .expect("acc");
    }

    for (msg_id, acc_id, ts) in [
        ("m-a1", "acc-a", 1_700_000_100),
        ("m-b1", "acc-b", 1_700_000_200),
    ] {
        storage
            .insert_message(&NewMessage {
                id: msg_id.to_owned(),
                account_id: acc_id.to_owned(),
                remote_uid: 1,
                thread_id: format!("thr-{msg_id}"),
                from_name: None,
                from_email: "sender@example.com".to_owned(),
                from_domain: "example.com".to_owned(),
                subject: format!("Subject {msg_id}"),
                snippet: "Hi".to_owned(),
                body_text: "Hello unified inbox".to_owned(),
                category_id: "work".to_owned(),
                urgency: Urgency::Digest,
                triage_source: TriageSource::L0Rule,
                is_read: false,
                is_starred: false,
                received_at: ts,
            })
            .expect("msg");
    }

    let expected_list = storage
        .list_messages(&crate::dto::ListMessagesRequest {
            account_id: None,
            folder_role: Some("inbox".to_owned()),
            ..crate::dto::ListMessagesRequest::default()
        })
        .expect("none list");
    assert_eq!(expected_list.total, 2);

    let expected_counts = storage.get_folder_counts(None).expect("none counts");
    assert_eq!(expected_counts.inbox_total, 2);
    assert_eq!(expected_counts.inbox_unread, 2);

    for raw in [Some(""), Some("   "), Some("all"), Some(" ALL ")] {
        let list = storage
            .list_messages(&crate::dto::ListMessagesRequest {
                account_id: raw.map(str::to_owned),
                folder_role: Some("inbox".to_owned()),
                ..crate::dto::ListMessagesRequest::default()
            })
            .expect("normalized list");
        assert_eq!(list, expected_list, "mismatch for account_id={raw:?}");

        let counts = storage.get_folder_counts(raw).expect("normalized counts");
        assert_eq!(counts, expected_counts, "mismatch for account_id={raw:?}");

        let hits = storage
            .search_messages_filtered(&crate::dto::SearchMessagesRequest {
                query: "unified".to_owned(),
                account_id: raw.map(str::to_owned),
                category_id: None,
                folder_role: None,
                limit: Some(10),
            })
            .expect("normalized search");
        assert_eq!(hits.len(), 2, "search mismatch for account_id={raw:?}");
    }
}

#[test]
fn bell_payload_builders_attach_deep_link_targets_without_body_or_otp_leak() {
    use crate::adapters::NotificationTargetKind;
    use crate::bell::{
        BellMailEvent, DigestBufferItem, build_digest_summary_payload,
        build_instant_payload,
    };

    let instant = build_instant_payload(&BellMailEvent {
        message_id: "msg-99".to_owned(),
        account_id: "acc-1".to_owned(),
        from_email: "security@example.com".to_owned(),
        subject: "Login Code".to_owned(),
        category_id: "verification".to_owned(),
        category_name: "验证码".to_owned(),
        urgency: Urgency::Instant,
        ai_summary: None,
        extracted_otp: Some("123456".to_owned()),
        otp_confidence: 0.99,
        otp_action_hint: None,
        matched_pinned_silent_rule: false,
        received_at: 1_700_000_000,
        reply_capable: false,
    });
    let target = instant.target.expect("instant target");
    assert_eq!(target.kind, NotificationTargetKind::Message);
    assert_eq!(target.account_id.as_deref(), Some("acc-1"));
    assert_eq!(target.folder_role.as_deref(), Some("inbox"));
    assert_eq!(target.category_id.as_deref(), Some("verification"));
    assert_eq!(target.message_id.as_deref(), Some("msg-99"));

    let digest = build_digest_summary_payload(&[
        DigestBufferItem {
            id: "d-1".to_owned(),
            message_id: "m-1".to_owned(),
            account_id: "acc-1".to_owned(),
            category_id: "work".to_owned(),
            category_name: "工作".to_owned(),
            from_email: "a@example.com".to_owned(),
            subject: "Sub 1".to_owned(),
            ai_summary: None,
            enqueued_at: 100,
        },
        DigestBufferItem {
            id: "d-2".to_owned(),
            message_id: "m-2".to_owned(),
            account_id: "acc-2".to_owned(),
            category_id: "work".to_owned(),
            category_name: "工作".to_owned(),
            from_email: "b@example.com".to_owned(),
            subject: "Sub 2".to_owned(),
            ai_summary: None,
            enqueued_at: 200,
        },
    ])
    .expect("digest payload");
    let digest_target = digest.target.expect("digest target");
    assert_eq!(digest_target.kind, NotificationTargetKind::Digest);
    assert_eq!(digest_target.account_id, None);
    assert_eq!(digest_target.folder_role.as_deref(), Some("inbox"));
    assert_eq!(digest_target.category_id.as_deref(), Some("work"));
    assert_eq!(digest_target.message_id, None);
}

#[test]
fn account_summary_dto_propagates_and_sanitizes_last_error() {
    let service = TuulikService::new_in_memory().expect("service");
    service
        .add_account(&NewAccount {
            id: "acc-err".to_owned(),
            email: "user@gmail.com".to_owned(),
            display_name: "Gmail".to_owned(),
            provider_id: "gmail".to_owned(),
            auth_mode: AuthMode::Oauth2Pkce,
            credential_ref: "tuulik.mail:acc-err".to_owned(),
            imap_host: "imap.gmail.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.gmail.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: 1_700_000_000,
        })
        .expect("add account");

    let raw_err = "[stage=tls_handshake target=imap.gmail.com:993 proxy=socks5://alice:super-secret-pw@127.0.0.1:1080 io_kind=UnexpectedEof]\nBearer ya29.secret-tok password=hunter2 {\"access_token\": \"ya29.json-tok\"}";
    service
        .update_account_sync_status(
            "acc-err",
            SyncStatus::Error,
            None,
            Some(raw_err),
        )
        .expect("update error");

    let redacted = sanitize_account_error_message(raw_err).expect("redacted");
    assert!(redacted.contains("stage=tls_handshake"));
    assert!(redacted.contains("[REDACTED]"));

    let accounts = service.list_accounts().expect("list accounts");
    let json = serde_json::to_value(&accounts[0]).expect("serialize");
    let last_error = json["lastError"]
        .as_str()
        .expect("lastError must serialize as camelCase string");
    assert!(!last_error.contains("super-secret-pw"));
    assert!(!last_error.contains("ya29.secret-tok"));
    assert!(!last_error.contains("ya29.json-tok"));
    assert!(!last_error.contains("hunter2"));
    assert!(!last_error.contains("stage="));
    assert!(!last_error.contains("io_kind"));
    assert!(!last_error.contains("[REDACTED]"));
    assert!(last_error.contains("安全") || last_error.contains("连接"));

    service
        .update_account_sync_status(
            "acc-err",
            SyncStatus::Idle,
            Some("2026-12-04T08:00:00Z"),
            None,
        )
        .expect("clear error");
    let cleared = service.list_accounts().expect("list cleared");
    let cleared_json = serde_json::to_value(&cleared[0]).expect("serialize");
    assert!(cleared_json["lastError"].is_null());
}

#[test]
fn sqlite_v9_migration_adds_account_folder_and_starred_keyset_indexes() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("tuulik-v9.db");

    let storage = Storage::open(&db_path).expect("open db");
    storage
        .execute_raw_sql(
            "DROP INDEX IF EXISTS idx_messages_account_folder_list;
             DROP INDEX IF EXISTS idx_messages_starred_keyset;
             DELETE FROM schema_migrations WHERE version >= 9;",
        )
        .expect("downgrade to v8");
    drop(storage);

    let migrated = Storage::open(&db_path).expect("migrate v8 -> v9");
    assert_eq!(migrated.schema_version().expect("version"), 23);
    let idx_count: i64 = migrated
        .conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE type = 'index'
               AND name IN (
                 'idx_messages_account_folder_list',
                 'idx_messages_starred_keyset'
               )",
            [],
            |row| row.get(0),
        )
        .expect("query indexes");
    assert_eq!(idx_count, 2);

    // Verify EXPLAIN QUERY PLAN for single-account inbox & starred keyset queries.
    let explain = |req: &crate::dto::ListMessagesRequest,
                   cursor: (i64, String)| {
        let (sql, params) = crate::storage::build_list_messages_query_sql(
            req,
            Some(&cursor),
            41,
            0,
        )
        .expect("build query");
        let explain_sql = format!("EXPLAIN QUERY PLAN {sql}");
        let mut stmt =
            migrated.conn.prepare(&explain_sql).expect("prepare eqp");
        let rows = stmt
            .query_map(rusqlite::params_from_iter(params), |row| {
                row.get::<_, String>(3)
            })
            .expect("query eqp");
        rows.collect::<Result<Vec<_>, _>>()
            .expect("collect eqp")
            .join(" | ")
    };

    let account_plan = explain(
        &crate::dto::ListMessagesRequest {
            account_id: Some("acc-1".to_owned()),
            folder_role: Some("inbox".to_owned()),
            ..crate::dto::ListMessagesRequest::default()
        },
        (1_700_000_500, "m-5".to_owned()),
    );
    assert!(
        account_plan.contains("idx_messages_account_folder_list"),
        "expected idx_messages_account_folder_list, got: {account_plan}"
    );
    assert!(
        !account_plan.contains("TEMP B-TREE"),
        "unexpected TEMP B-TREE in account plan: {account_plan}"
    );

    let starred_plan = explain(
        &crate::dto::ListMessagesRequest {
            folder_role: Some("starred".to_owned()),
            ..crate::dto::ListMessagesRequest::default()
        },
        (1_700_000_500, "m-5".to_owned()),
    );
    assert!(
        starred_plan.contains("idx_messages_starred_keyset"),
        "expected idx_messages_starred_keyset, got: {starred_plan}"
    );
    assert!(
        !starred_plan.contains("TEMP B-TREE"),
        "unexpected TEMP B-TREE in starred plan: {starred_plan}"
    );
}

#[test]
fn list_messages_keyset_cursor_survives_top_inserts_and_mid_deletes() {
    use crate::cleanup::{CleanupAction, ExecuteCleanupRequest};
    use crate::dto::ListMessagesRequest;

    let service = TuulikService::new_in_memory().expect("service");
    service
        .add_account(&NewAccount {
            id: "acc-keyset".to_owned(),
            email: "keyset@tuulik.test".to_owned(),
            display_name: "Keyset".to_owned(),
            provider_id: "gmail".to_owned(),
            auth_mode: AuthMode::AppPassword,
            credential_ref: "tuulik.mail:acc-keyset".to_owned(),
            imap_host: "imap.gmail.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.gmail.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: 1_700_000_000,
        })
        .expect("add account");

    let insert_msg = |id: &str, uid: i64, ts: i64, starred: bool| {
        service
            .upsert_message_record(&crate::NewMessageRecord {
                id: id.to_owned(),
                account_id: "acc-keyset".to_owned(),
                remote_uid: uid,
                thread_id: format!("thr-{id}"),
                rfc_message_id: None,
                reply_to_email: None,
                in_reply_to: None,
                references_header: None,
                from_name: Some("Sender".to_owned()),
                from_email: "sender@example.com".to_owned(),
                from_domain: "example.com".to_owned(),
                to_emails: vec!["keyset@tuulik.test".to_owned()],
                cc_emails: Vec::new(),
                subject: format!("Subject {id}"),
                snippet: format!("Snippet {id}"),
                body_text: format!("Body {id}"),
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
                is_starred: starred,
                received_at: ts,
            })
            .expect("upsert");
    };

    // Seed 8 messages, including tied timestamps on m-05 and m-04.
    insert_msg("m-08", 8, 1_700_000_800, true);
    insert_msg("m-07", 7, 1_700_000_700, false);
    insert_msg("m-06", 6, 1_700_000_600, true);
    insert_msg("m-05", 5, 1_700_000_500, true);
    insert_msg("m-04", 4, 1_700_000_500, false);
    insert_msg("m-03", 3, 1_700_000_300, true);
    insert_msg("m-02", 2, 1_700_000_200, true);
    insert_msg("m-01", 1, 1_700_000_100, false);

    let page1 = service
        .list_messages(&ListMessagesRequest {
            account_id: Some("acc-keyset".to_owned()),
            limit: Some(3),
            ..ListMessagesRequest::default()
        })
        .expect("page1");
    assert_eq!(
        page1
            .items
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>(),
        vec!["m-08", "m-07", "m-06"]
    );
    assert!(page1.has_more);
    let cursor1 = page1.next_cursor.expect("cursor1");

    // Mid-pagination mutations: insert 5 newer messages at top & archive/delete m-06 + m-04.
    for i in 1..=5_i64 {
        insert_msg(&format!("m-new-{i}"), 100 + i, 1_700_001_000 + i, false);
    }
    service
        .execute_cleanup(&ExecuteCleanupRequest {
            action: CleanupAction::Archive,
            message_ids: vec!["m-06".to_owned(), "m-04".to_owned()],
            reason: None,
            urgent_interactive: None,
        })
        .expect("archive mid");

    let page2 = service
        .list_messages(&ListMessagesRequest {
            account_id: Some("acc-keyset".to_owned()),
            limit: Some(3),
            cursor: Some(cursor1),
            ..ListMessagesRequest::default()
        })
        .expect("page2");
    assert_eq!(
        page2
            .items
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>(),
        vec!["m-05", "m-03", "m-02"]
    );
    assert!(page2.has_more);
    let cursor2 = page2.next_cursor.expect("cursor2");

    let page3 = service
        .list_messages(&ListMessagesRequest {
            account_id: Some("acc-keyset".to_owned()),
            limit: Some(3),
            cursor: Some(cursor2),
            ..ListMessagesRequest::default()
        })
        .expect("page3");
    assert_eq!(
        page3
            .items
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>(),
        vec!["m-01"]
    );
    assert!(!page3.has_more);
    assert_eq!(page3.next_cursor, None);

    // Starred keyset pagination uses idx_messages_starred_keyset cleanly.
    let starred_p1 = service
        .list_messages(&ListMessagesRequest {
            folder_role: Some("starred".to_owned()),
            limit: Some(2),
            ..ListMessagesRequest::default()
        })
        .expect("starred p1");
    assert_eq!(
        starred_p1
            .items
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>(),
        vec!["m-08", "m-06"]
    );
    assert!(starred_p1.has_more);
    let starred_p2 = service
        .list_messages(&ListMessagesRequest {
            folder_role: Some("starred".to_owned()),
            limit: Some(2),
            cursor: starred_p1.next_cursor,
            ..ListMessagesRequest::default()
        })
        .expect("starred p2");
    assert_eq!(
        starred_p2
            .items
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>(),
        vec!["m-05", "m-03"]
    );
}

#[test]
fn list_messages_rejects_cursor_with_nonzero_offset_and_malformed_cursors() {
    use crate::dto::ListMessagesRequest;

    let service = TuulikService::new_in_memory().expect("service");
    let conflict = service.list_messages(&ListMessagesRequest {
        cursor: Some("v1:1700000000:bS0x".to_owned()),
        offset: Some(10),
        ..ListMessagesRequest::default()
    });
    assert!(matches!(conflict, Err(CoreError::InvalidInput(_))));

    for bad_cursor in [
        "",
        "   ",
        "v2:1700000000:bS0x",
        "v1:not-an-int:bS0x",
        "v1:+1700000000:bS0x",
        "v1:1700000000:",
        "v1:1700000000:not!base64",
        "v1:1700000000:bS0x=",
        "v1:1700000000:bS0x:extra",
    ] {
        let res = service.list_messages(&ListMessagesRequest {
            cursor: Some(bad_cursor.to_owned()),
            ..ListMessagesRequest::default()
        });
        assert!(
            matches!(res, Err(CoreError::InvalidInput(_))),
            "expected InvalidInput for cursor `{bad_cursor}`, got {res:?}"
        );
    }
}

#[test]
fn sqlite_v10_migration_upgrades_v9_idempotently_and_enforces_constraints() {
    use rusqlite::Connection;

    use crate::adapters::DigestDeliveryMode;

    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("tuulik-v10.db");

    // Simulate a genuine V9 SQLite database without any V10 columns, table, or indexes.
    {
        let storage = Storage::open(&db_path).expect("open fresh v12");
        assert_eq!(storage.schema_version().expect("v16"), 23);
    }
    {
        let conn = Connection::open(&db_path).expect("raw sqlite");
        conn.execute_batch(
            "PRAGMA foreign_keys = OFF;
             DROP INDEX IF EXISTS idx_messages_account_remote_msg_id;
             DROP INDEX IF EXISTS idx_messages_account_rfc_id;
             DROP INDEX IF EXISTS idx_messages_rfc_message_id;
             DROP INDEX IF EXISTS idx_digest_buffer_batch;
             DROP INDEX IF EXISTS idx_outbound_replies_parent_created;
             DROP TABLE IF EXISTS outbound_replies;
             ALTER TABLE messages DROP COLUMN rfc_message_id;
             ALTER TABLE messages DROP COLUMN reply_to_email;
             ALTER TABLE messages DROP COLUMN in_reply_to;
             ALTER TABLE messages DROP COLUMN references_header;
             ALTER TABLE messages DROP COLUMN remote_msg_id;
             ALTER TABLE messages DROP COLUMN body_truncated;
             ALTER TABLE sync_checkpoints DROP COLUMN initial_sync_completed;
             ALTER TABLE sync_checkpoints DROP COLUMN backfill_oldest_uid;
             ALTER TABLE sync_checkpoints DROP COLUMN backfill_target_uid;
             ALTER TABLE digest_buffer DROP COLUMN flush_batch_id;
             ALTER TABLE notification_policy DROP COLUMN digest_delivery_mode;
             DELETE FROM schema_migrations WHERE version >= 10;",
        )
        .expect("downgrade to v9");
    }

    // 1. Upgrade V9 -> V12 cleanly.
    let mut migrated = Storage::open(&db_path).expect("migrate v9 -> v12");
    assert_eq!(migrated.schema_version().expect("version"), 23);

    let tables = migrated.list_table_names().expect("tables");
    assert!(
        tables.iter().any(|t| t == "outbound_replies"),
        "expected outbound_replies table in {tables:?}"
    );

    let policy = migrated.get_notification_policy().expect("policy");
    assert_eq!(
        policy.digest_delivery_mode,
        DigestDeliveryMode::NativeThreadStack
    );

    let raw_mode: String = migrated
        .conn
        .query_row(
            "SELECT digest_delivery_mode FROM notification_policy WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .expect("raw digest_delivery_mode");
    assert_eq!(raw_mode, "nativeThreadStack");

    // Verify all 3 V10 indexes exist.
    let idx_count: i64 = migrated
        .conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE type = 'index'
               AND name IN (
                 'idx_messages_rfc_message_id',
                 'idx_digest_buffer_batch',
                 'idx_outbound_replies_parent_created'
               )",
            [],
            |row| row.get(0),
        )
        .expect("query v10 indexes");
    assert_eq!(idx_count, 3);

    // 2. Verify notification_policy digestDeliveryMode round-trip persistence.
    let saved_policy = migrated
        .save_notification_policy(
            &crate::bell::NotificationPolicyDto {
                digest_delivery_mode: DigestDeliveryMode::SingleSummaryCard,
                ..crate::bell::NotificationPolicyDto::default()
            },
            1_700_000_999,
        )
        .expect("save policy");
    assert_eq!(
        saved_policy.digest_delivery_mode,
        DigestDeliveryMode::SingleSummaryCard
    );

    // 3. Verify outbound_replies UNIQUE(idempotency_key) and ON DELETE CASCADE.
    migrated
        .insert_account(&NewAccount {
            id: "acc-reply".to_owned(),
            email: "reply@tuulik.test".to_owned(),
            display_name: "Reply".to_owned(),
            provider_id: "gmail".to_owned(),
            auth_mode: AuthMode::AppPassword,
            credential_ref: "tuulik.mail:acc-reply".to_owned(),
            imap_host: "imap.gmail.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.gmail.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: 1_700_000_000,
        })
        .expect("insert account");

    migrated
        .conn
        .execute(
            "INSERT INTO outbound_replies (
                id, idempotency_key, account_id, parent_message_id,
                recipient_email, subject, body_text, rfc_message_id,
                status, created_at
             ) VALUES (
                'rep-1', 'idem-1', 'acc-reply', 'msg-parent-1',
                'peer@example.com', 'Re: Hello', 'Got it', '<rep-1@tuulik.local>',
                'sent', 1700000100
             )",
            [],
        )
        .expect("insert outbound reply");

    let dup_idem = migrated.conn.execute(
        "INSERT INTO outbound_replies (
            id, idempotency_key, account_id, parent_message_id,
            recipient_email, subject, body_text, rfc_message_id,
            status, created_at
         ) VALUES (
            'rep-2', 'idem-1', 'acc-reply', 'msg-parent-1',
            'peer@example.com', 'Re: Hello', 'Dup', '<rep-2@tuulik.local>',
            'pending', 1700000101
         )",
        [],
    );
    assert!(dup_idem.is_err(), "idempotency_key must enforce UNIQUE");

    migrated
        .conn
        .execute("DELETE FROM accounts WHERE id = 'acc-reply'", [])
        .expect("delete account");
    let remaining_replies: i64 = migrated
        .conn
        .query_row(
            "SELECT COUNT(*) FROM outbound_replies WHERE account_id = 'acc-reply'",
            [],
            |row| row.get(0),
        )
        .expect("count replies");
    assert_eq!(
        remaining_replies, 0,
        "outbound_replies must cascade on account delete"
    );

    // 4. Re-run migration even if schema_migrations lost row 10/11 (column guard idempotency).
    migrated
        .execute_raw_sql("DELETE FROM schema_migrations WHERE version >= 10;")
        .expect("drop v10+ markers");
    drop(migrated);
    let reopened = Storage::open(&db_path).expect("idempotent re-migration");
    assert_eq!(reopened.schema_version().expect("version"), 23);
}

#[test]
fn pr0_notification_and_reply_contract_dtos_serialize_and_default_compatibly() {
    use std::sync::Mutex;

    use crate::adapters::{
        DigestBatchPayload, DigestDeliveryMode, NotificationActionIntent,
        NotificationPayload, NotificationSink, NotificationTarget,
        NotificationTargetKind,
    };
    use crate::bell::{
        DigestBatchMessageDto, FailedReplyDraftDto, ListDigestBatchResponseDto,
        NotificationPolicyDto, SendQuickReplyRequest,
        SendQuickReplyResponseDto,
    };

    #[derive(Default)]
    struct SummarySink(Mutex<Vec<NotificationPayload>>);
    impl NotificationSink for SummarySink {
        fn send(&self, payload: &NotificationPayload) -> Result<(), CoreError> {
            self.0.lock().expect("lock").push(payload.clone());
            Ok(())
        }
    }

    // Legacy JSON without PR 0 fields must deserialize cleanly via #[serde(default)].
    let legacy_payload: NotificationPayload = serde_json::from_str(
        r#"{
            "title": "Hello",
            "body": "World",
            "urgency": "instant",
            "otpCode": null,
            "target": {
                "kind": "message",
                "accountId": "acc-1",
                "messageId": "msg-1"
            }
        }"#,
    )
    .expect("deserialize legacy NotificationPayload");
    assert_eq!(legacy_payload.thread_group_id, None);
    assert!(!legacy_payload.silent_delivery);
    assert!(!legacy_payload.reply_capable);
    assert_eq!(legacy_payload.digest_batch_id, None);
    let target = legacy_payload.target.expect("target");
    assert_eq!(target.action_intent, None);
    assert_eq!(target.digest_batch_id, None);
    assert_eq!(target.failed_reply_id, None);

    let legacy_policy: NotificationPolicyDto = serde_json::from_str(
        r#"{
            "digestIntervalMinutes": 30,
            "digestFixedTimes": ["09:00"],
            "quietHoursEnabled": false,
            "quietHoursStart": "22:00",
            "quietHoursEnd": "08:00",
            "otpBypassQuietHours": true,
            "otpBypassSilent": true
        }"#,
    )
    .expect("deserialize legacy NotificationPolicyDto");
    assert_eq!(
        legacy_policy.digest_delivery_mode,
        DigestDeliveryMode::NativeThreadStack
    );

    // Default NotificationSink::send_digest_batch delegates to send(&batch.summary).
    let sink = SummarySink::default();
    let batch = DigestBatchPayload {
        batch_id: "batch-1".to_owned(),
        delivery_mode: DigestDeliveryMode::NativeThreadStack,
        max_native_stack: 5,
        summary: NotificationPayload {
            title: "Digest summary".to_owned(),
            body: "2 mails".to_owned(),
            urgency: Urgency::Digest,
            otp_code: None,
            target: Some(NotificationTarget {
                kind: NotificationTargetKind::Digest,
                account_id: Some("acc-1".to_owned()),
                folder_role: Some("inbox".to_owned()),
                category_id: None,
                message_id: None,
                action_intent: Some(NotificationActionIntent::OpenDigestBatch),
                digest_batch_id: Some("batch-1".to_owned()),
                failed_reply_id: None,
            }),
            thread_group_id: Some("tuulik-digest:acc-1".to_owned()),
            silent_delivery: false,
            reply_capable: false,
            digest_batch_id: Some("batch-1".to_owned()),
        },
        items: Vec::new(),
    };
    sink.send_digest_batch(&batch).expect("send_digest_batch");
    assert_eq!(sink.0.lock().expect("lock").len(), 1);
    assert_eq!(sink.0.lock().expect("lock")[0].title, "Digest summary");

    // Verify camelCase wire representation for quick reply & batch DTOs.
    let req_json = serde_json::to_value(&SendQuickReplyRequest {
        parent_message_id: "msg-1".to_owned(),
        body_text: "Sounds good".to_owned(),
        idempotency_key: Some("idem-1".to_owned()),
    })
    .expect("serialize SendQuickReplyRequest");
    assert_eq!(req_json["parentMessageId"], "msg-1");
    assert_eq!(req_json["bodyText"], "Sounds good");
    assert_eq!(req_json["idempotencyKey"], "idem-1");

    let resp_json = serde_json::to_value(&SendQuickReplyResponseDto {
        reply_id: "rep-1".to_owned(),
        status: "sent".to_owned(),
        recipient_email: "peer@example.com".to_owned(),
        sent_message_id: Some("msg-sent-1".to_owned()),
        rfc_message_id: Some("<rep-1@tuulik.local>".to_owned()),
        error_message: None,
    })
    .expect("serialize SendQuickReplyResponseDto");
    assert_eq!(resp_json["replyId"], "rep-1");
    assert_eq!(resp_json["recipientEmail"], "peer@example.com");

    let batch_resp_json = serde_json::to_value(&ListDigestBatchResponseDto {
        batch_id: "batch-1".to_owned(),
        items: vec![DigestBatchMessageDto {
            id: "buf-1".to_owned(),
            message_id: "msg-1".to_owned(),
            account_id: "acc-1".to_owned(),
            category_id: "collab".to_owned(),
            category_name: "协作".to_owned(),
            from_email: "alice@example.com".to_owned(),
            subject: "Review".to_owned(),
            ai_summary: Some("Please review".to_owned()),
            enqueued_at: 1_700_000_000,
            reply_capable: true,
        }],
    })
    .expect("serialize ListDigestBatchResponseDto");
    assert_eq!(batch_resp_json["batchId"], "batch-1");
    assert_eq!(batch_resp_json["items"][0]["replyCapable"], true);

    let draft_json = serde_json::to_value(&FailedReplyDraftDto {
        reply_id: "rep-err".to_owned(),
        account_id: "acc-1".to_owned(),
        parent_message_id: "msg-1".to_owned(),
        recipient_email: "alice@example.com".to_owned(),
        subject: "Re: Review".to_owned(),
        body_text: "My reply".to_owned(),
        status: "failed".to_owned(),
        error_message: Some("535 auth".to_owned()),
        created_at: 1_700_000_100,
    })
    .expect("serialize FailedReplyDraftDto");
    assert_eq!(draft_json["replyId"], "rep-err");
    assert_eq!(draft_json["errorMessage"], "535 auth");
}

#[test]
fn quick_reply_idempotency_local_sent_isolation_cleanup_guard_and_reply_capable()
 {
    use crate::{
        CleanupAction, CleanupScope, FinalizeQuickReplyInput,
        LOCAL_SENT_REMOTE_FOLDER, NewMessageRecord, PlanCleanupRequest,
        PrepareQuickReplyOutcome, SendQuickReplyRequest, SyncCheckpointRecord,
        compute_reply_capable,
    };

    let svc = TuulikService::new_in_memory().expect("svc");
    let now = 1_796_400_000_i64;
    svc.add_account(&NewAccount {
        id: "acc-qr".to_owned(),
        email: "me@example.com".to_owned(),
        display_name: "Me".to_owned(),
        provider_id: "gmail".to_owned(),
        auth_mode: AuthMode::AppPassword,
        credential_ref: "tuulik.mail:acc-qr".to_owned(),
        imap_host: "imap.gmail.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.gmail.com".to_owned(),
        smtp_port: 465,
        sync_status: SyncStatus::Idle,
        last_sync_at: None,
        created_at: now,
    })
    .expect("acc");

    // 1. Seed parent message with Reply-To + List-Unsubscribe vs normal human mail.
    svc.upsert_message_record(&NewMessageRecord {
        id: "msg-human".to_owned(),
        account_id: "acc-qr".to_owned(),
        remote_uid: 10,
        thread_id: "gm-12345".to_owned(),
        rfc_message_id: Some("<rfc-human@peer.example>".to_owned()),
        reply_to_email: Some("replyto@peer.example".to_owned()),
        in_reply_to: None,
        references_header: Some("<root-0@peer.example>".to_owned()),
        from_name: Some("Alice".to_owned()),
        from_email: "alice@peer.example".to_owned(),
        from_domain: "peer.example".to_owned(),
        to_emails: vec!["me@example.com".to_owned()],
        cc_emails: Vec::new(),
        subject: "Re: Coffee tomorrow?".to_owned(),
        snippet: "Are you free?".to_owned(),
        body_text: "Are you free?".to_owned(),
        body_html: None,
        attachments: Vec::new(),
        list_id: None,
        list_unsubscribe: None,
        list_unsub_post: None,
        folder_role: None,
        remote_msg_id: None,
        body_truncated: false,
        category_id: "work".to_owned(),
        urgency: Urgency::Instant,
        triage_source: TriageSource::Fallback,
        is_read: false,
        is_starred: false,
        received_at: now,
    })
    .expect("seed human");

    svc.upsert_message_record(&NewMessageRecord {
        id: "msg-list".to_owned(),
        account_id: "acc-qr".to_owned(),
        remote_uid: 11,
        thread_id: "thr-list".to_owned(),
        rfc_message_id: Some("<rfc-list@news.example>".to_owned()),
        reply_to_email: None,
        in_reply_to: None,
        references_header: None,
        from_name: Some("News".to_owned()),
        from_email: "editor@news.example".to_owned(),
        from_domain: "news.example".to_owned(),
        to_emails: vec!["me@example.com".to_owned()],
        cc_emails: Vec::new(),
        subject: "Weekly digest".to_owned(),
        snippet: "Digest".to_owned(),
        body_text: "Digest".to_owned(),
        body_html: None,
        attachments: Vec::new(),
        list_id: None,
        list_unsubscribe: Some("<https://news.example/unsub>".to_owned()),
        list_unsub_post: None,
        folder_role: None,
        remote_msg_id: None,
        body_truncated: false,
        category_id: "work".to_owned(),
        urgency: Urgency::Digest,
        triage_source: TriageSource::Fallback,
        is_read: false,
        is_starred: false,
        received_at: now,
    })
    .expect("seed list");

    svc.upsert_message_record(&NewMessageRecord {
        id: "msg-self".to_owned(),
        account_id: "acc-qr".to_owned(),
        remote_uid: 12,
        thread_id: "thr-self".to_owned(),
        rfc_message_id: Some("<rfc-self@example.com>".to_owned()),
        reply_to_email: None,
        in_reply_to: None,
        references_header: None,
        from_name: Some("Me".to_owned()),
        from_email: "ME@example.com".to_owned(),
        from_domain: "example.com".to_owned(),
        to_emails: vec!["me@example.com".to_owned()],
        cc_emails: Vec::new(),
        subject: "Note to self".to_owned(),
        snippet: "Note".to_owned(),
        body_text: "Note".to_owned(),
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
        received_at: now,
    })
    .expect("seed self");

    let snap_human = svc
        .get_message_for_triage("msg-human")
        .expect("q")
        .expect("human snap");
    assert_eq!(snap_human.account_email.as_deref(), Some("me@example.com"));
    assert_eq!(
        snap_human.reply_to_email.as_deref(),
        Some("replyto@peer.example")
    );
    assert!(compute_reply_capable(
        &snap_human.from_email,
        snap_human.reply_to_email.as_deref(),
        snap_human.account_email.as_deref(),
        snap_human.list_id.is_some() || snap_human.list_unsubscribe.is_some(),
        false,
    ));

    let snap_list = svc
        .get_message_for_triage("msg-list")
        .expect("q")
        .expect("list snap");
    assert!(!compute_reply_capable(
        &snap_list.from_email,
        snap_list.reply_to_email.as_deref(),
        snap_list.account_email.as_deref(),
        snap_list.list_id.is_some() || snap_list.list_unsubscribe.is_some(),
        false,
    ));

    // 2. Folded HTAB in subject unfolds cleanly rather than failing validation.
    svc.upsert_message_record(&NewMessageRecord {
        id: "msg-folded-tab".to_owned(),
        account_id: "acc-qr".to_owned(),
        remote_uid: 13,
        thread_id: "thr-folded".to_owned(),
        rfc_message_id: Some("<rfc-folded@peer.example>".to_owned()),
        reply_to_email: None,
        in_reply_to: None,
        references_header: Some(
            "<r0@peer.example>\t<r1@peer.example>".to_owned(),
        ),
        from_name: Some("Folded\tSender".to_owned()),
        from_email: "folded@peer.example".to_owned(),
        from_domain: "peer.example".to_owned(),
        to_emails: vec!["me@example.com".to_owned()],
        cc_emails: Vec::new(),
        subject: "Re:\tFolded\tSubject".to_owned(),
        snippet: "Folded".to_owned(),
        body_text: "Folded".to_owned(),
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
        received_at: now,
    })
    .expect("seed folded");
    let folded_prep = svc
        .prepare_quick_reply_send(&SendQuickReplyRequest {
            parent_message_id: "msg-folded-tab".to_owned(),
            body_text: "Tab reply ok".to_owned(),
            idempotency_key: Some("idem-folded-tab".to_owned()),
        })
        .expect("folded HTAB subject must prepare cleanly");
    match folded_prep {
        crate::PrepareQuickReplyOutcome::Ready(prepared) => {
            assert_eq!(prepared.subject, "Re: Folded Subject");
        }
        crate::PrepareQuickReplyOutcome::IdempotentExisting(other) => {
            panic!("expected Ready outcome, got {other:?}")
        }
    }

    // 3. Reject empty, over-4000-char, and self-send loops.
    assert!(
        svc.prepare_quick_reply_send(&SendQuickReplyRequest {
            parent_message_id: "msg-human".to_owned(),
            body_text: "   \n  ".to_owned(),
            idempotency_key: None,
        })
        .is_err()
    );
    assert!(
        svc.prepare_quick_reply_send(&SendQuickReplyRequest {
            parent_message_id: "msg-human".to_owned(),
            body_text: "a".repeat(4_001),
            idempotency_key: None,
        })
        .is_err()
    );
    assert!(
        svc.prepare_quick_reply_send(&SendQuickReplyRequest {
            parent_message_id: "msg-self".to_owned(),
            body_text: "loop".to_owned(),
            idempotency_key: None,
        })
        .is_err()
    );

    // 3. Reserve + idempotency hit while `sending` + finalize `sent` -> `LOCAL_SENT`.
    let PrepareQuickReplyOutcome::Ready(prepared) = svc
        .prepare_quick_reply_send(&SendQuickReplyRequest {
            parent_message_id: "msg-human".to_owned(),
            body_text: "Yes, 2pm works!".to_owned(),
            idempotency_key: Some("idem-key-1".to_owned()),
        })
        .expect("prepare")
    else {
        panic!("expected Ready");
    };
    assert_eq!(prepared.recipient_email, "replyto@peer.example");
    assert_eq!(prepared.subject, "Re: Coffee tomorrow?");

    let dup_while_sending = svc
        .prepare_quick_reply_send(&SendQuickReplyRequest {
            parent_message_id: "msg-human".to_owned(),
            body_text: "Yes, 2pm works!".to_owned(),
            idempotency_key: Some("idem-key-1".to_owned()),
        })
        .expect("dup check");
    assert!(matches!(
        dup_while_sending,
        PrepareQuickReplyOutcome::IdempotentExisting(ref r) if r.status == "sending"
    ));

    let sent_resp = svc
        .finalize_quick_reply_send(
            &prepared,
            &FinalizeQuickReplyInput::Sent {
                smtp_response: "250 OK".to_owned(),
                sent_at: now + 5,
                snippet: "Yes, 2pm works!".to_owned(),
                final_references_header: Some(
                    "<root-0@peer.example> <rfc-human@peer.example>".to_owned(),
                ),
            },
        )
        .expect("finalize sent");
    assert_eq!(sent_resp.status, "sent");
    let sent_msg_id = sent_resp.sent_message_id.expect("sent msg id");

    // 4. Verify `CleanupScope::Category` NEVER selects `sent` or `drafts`.
    let plan = svc
        .plan_cleanup(&PlanCleanupRequest {
            scope: CleanupScope::Category,
            account_id: None,
            category_id: Some("work".to_owned()),
            sender_email: None,
            message_ids: None,
            action: CleanupAction::Trash,
            older_than_days: None,
            unread_only: None,
            read_only: None,
        })
        .expect("plan cleanup");
    assert!(!plan.eligible_message_ids.contains(&sent_msg_id));

    // 5. Verify INBOX UIDVALIDITY reset NEVER deletes `LOCAL_SENT` message.
    svc.apply_synced_folder_batch(
        "acc-qr",
        true,
        &[],
        &SyncCheckpointRecord {
            account_id: "acc-qr".to_owned(),
            folder: "INBOX".to_owned(),
            uid_validity: Some(999),
            highest_modseq: None,
            last_seen_uid: 0,
            updated_at: now + 10,
            ..SyncCheckpointRecord::default()
        },
    )
    .expect("uidvalidity reset");
    let sent_detail = svc
        .get_message_detail(&sent_msg_id)
        .expect("LOCAL_SENT message must survive INBOX UIDVALIDITY reset");
    assert_eq!(sent_detail.folder_role, "sent");
    let _ = LOCAL_SENT_REMOTE_FOLDER;
}

#[test]
fn jso444_digest_three_phase_flush_handles_stale_rows_stacking_and_batch_query()
{
    use std::sync::{Arc, Mutex};

    use crate::adapters::{
        DigestBatchPayload, DigestDeliveryMode, NotificationActionIntent,
        NotificationSink, PlatformAdapters,
    };
    use crate::approval::BatchedApprovalPolicy;
    use crate::bell::NotificationPolicyDto;
    use crate::bell::{BellMailEvent, DigestFlushOutcome};
    use crate::cleanup::{CleanupAction, ExecuteCleanupRequest};
    use crate::domain::{AuthMode, SyncStatus, TriageSource, Urgency};
    use crate::dto::{NewAccount, NewMessage, ReportSpamRequest};
    use crate::service::{ServiceRuntimeInfo, TuulikService};
    use crate::storage::Storage;

    #[derive(Debug, Default)]
    struct BatchRecordingSink {
        batches: Mutex<Vec<DigestBatchPayload>>,
        summaries: Mutex<Vec<crate::adapters::NotificationPayload>>,
        simulate_partial_success: Mutex<bool>,
    }

    impl NotificationSink for BatchRecordingSink {
        fn send(
            &self,
            payload: &crate::adapters::NotificationPayload,
        ) -> Result<(), CoreError> {
            self.summaries.lock().expect("lock").push(payload.clone());
            Ok(())
        }

        fn send_digest_batch(
            &self,
            batch: &DigestBatchPayload,
        ) -> Result<(), CoreError> {
            self.batches.lock().expect("lock").push(batch.clone());
            let _partial = *self.simulate_partial_success.lock().expect("lock");
            Ok(())
        }
    }

    let sink = Arc::new(BatchRecordingSink::default());
    let adapters = PlatformAdapters {
        notification_sink: sink.clone(),
        ..PlatformAdapters::headless_default()
    };
    let service = TuulikService::new(
        Storage::open_in_memory().expect("db"),
        adapters,
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    );

    for (acc_id, email) in
        [("acc-a", "alice@example.com"), ("acc-b", "bob@example.com")]
    {
        service
            .add_account(&NewAccount {
                id: acc_id.to_owned(),
                email: email.to_owned(),
                display_name: acc_id.to_owned(),
                provider_id: "gmail".to_owned(),
                auth_mode: AuthMode::AppPassword,
                credential_ref: format!("tuulik.mail:{acc_id}"),
                imap_host: "imap.gmail.com".to_owned(),
                imap_port: 993,
                smtp_host: "smtp.gmail.com".to_owned(),
                smtp_port: 465,
                sync_status: SyncStatus::Idle,
                last_sync_at: None,
                created_at: 1_700_000_000,
            })
            .expect("add account");
    }

    // 1. All-stale rows (trashed / spam / deleted) must return Empty with NULL flush_batch_id and zero notifications.
    for (idx, msg_id) in [(0_i64, "m-stale-trash"), (1_i64, "m-stale-spam")] {
        service
            .add_message(&NewMessage {
                id: msg_id.to_owned(),
                account_id: "acc-a".to_owned(),
                remote_uid: 100 + idx,
                thread_id: format!("thr-stale-{idx}"),
                from_name: None,
                from_email: "stale@example.com".to_owned(),
                from_domain: "example.com".to_owned(),
                subject: format!("Stale {idx}"),
                snippet: "Body".to_owned(),
                body_text: "Body".to_owned(),
                category_id: "collab".to_owned(),
                urgency: Urgency::Digest,
                triage_source: TriageSource::L0Rule,
                is_read: false,
                is_starred: false,
                received_at: 1_700_000_100 + idx,
            })
            .expect("seed stale msg");
        let _ = service
            .route_bell_notification(
                &BellMailEvent {
                    message_id: msg_id.to_owned(),
                    account_id: "acc-a".to_owned(),
                    from_email: "stale@example.com".to_owned(),
                    subject: format!("Stale {idx}"),
                    category_id: "collab".to_owned(),
                    category_name: "协作".to_owned(),
                    urgency: Urgency::Digest,
                    ai_summary: None,
                    extracted_otp: None,
                    otp_confidence: 0.0,
                    otp_action_hint: None,
                    matched_pinned_silent_rule: false,
                    received_at: 1_700_000_100 + idx,
                    reply_capable: true,
                },
                "10:00",
            )
            .expect("enqueue stale");
    }
    service
        .execute_cleanup(&ExecuteCleanupRequest {
            action: CleanupAction::Trash,
            message_ids: vec!["m-stale-trash".to_owned()],
            reason: None,
            urgent_interactive: None,
        })
        .expect("trash stale");
    service
        .report_spam(&ReportSpamRequest {
            message_ids: vec!["m-stale-spam".to_owned()],
        })
        .expect("spam stale");

    let stale_outcome = service
        .flush_digest_notifications_with_key("10:30", "10:30", None, true)
        .expect("flush stale");
    assert_eq!(stale_outcome, DigestFlushOutcome::Empty);
    assert!(sink.batches.lock().expect("lock").is_empty());
    assert_eq!(service.count_pending_digest_items().expect("pending"), 0);

    // 2. K = 7 live messages across 2 accounts (plus 1 stale deleted message) ->
    //    produces DigestBatchPayload with 7 newest-first items, per-account thread_group_id,
    //    accurate reply_capable, and persisted flush_batch_id queryable via list_digest_batch_messages.
    for idx in 1..=7_i64 {
        let msg_id = format!("m-live-{idx}");
        let acc_id = if idx % 2 == 0 { "acc-b" } else { "acc-a" };
        let from_email = if idx == 7 {
            "noreply@github.com"
        } else {
            "teammate@company.com"
        };
        service
            .add_message(&NewMessage {
                id: msg_id.clone(),
                account_id: acc_id.to_owned(),
                remote_uid: 200 + idx,
                thread_id: format!("thr-live-{idx}"),
                from_name: Some("Teammate".to_owned()),
                from_email: from_email.to_owned(),
                from_domain: "company.com".to_owned(),
                subject: format!("Digest Mail {idx}"),
                snippet: format!("Snippet {idx}"),
                body_text: format!("Body {idx}"),
                category_id: "collab".to_owned(),
                urgency: Urgency::Digest,
                triage_source: TriageSource::L0Rule,
                is_read: false,
                is_starred: false,
                received_at: 1_700_000_200 + idx,
            })
            .expect("seed live");
        let _ = service
            .route_bell_notification(
                &BellMailEvent {
                    message_id: msg_id,
                    account_id: acc_id.to_owned(),
                    from_email: from_email.to_owned(),
                    subject: format!("Digest Mail {idx}"),
                    category_id: "collab".to_owned(),
                    category_name: "协作".to_owned(),
                    urgency: Urgency::Digest,
                    ai_summary: Some(format!("AI 摘要 {idx}")),
                    extracted_otp: None,
                    otp_confidence: 0.0,
                    otp_action_hint: None,
                    matched_pinned_silent_rule: false,
                    received_at: 1_700_000_200 + idx,
                    reply_capable: false,
                },
                "11:00",
            )
            .expect("enqueue live");
    }

    *sink.simulate_partial_success.lock().expect("lock") = true;
    let outcome = service
        .flush_digest_notifications_with_key("11:30", "11:30", None, true)
        .expect("flush k=7");
    let batch_id = match outcome {
        DigestFlushOutcome::Flushed {
            item_count,
            payload,
        } => {
            assert_eq!(item_count, 7);
            assert_eq!(
                payload.target.as_ref().and_then(|t| t.action_intent),
                Some(NotificationActionIntent::OpenDigestBatch)
            );
            payload.digest_batch_id.expect("batch_id on summary")
        }
        other => panic!("expected Flushed, got {other:?}"),
    };
    assert_eq!(service.count_pending_digest_items().expect("flushed"), 0);

    let batch = {
        let recorded_batches = sink.batches.lock().expect("lock");
        assert_eq!(recorded_batches.len(), 1);
        recorded_batches[0].clone()
    };
    assert_eq!(batch.delivery_mode, DigestDeliveryMode::NativeThreadStack);
    assert_eq!(batch.max_native_stack, 5);
    assert_eq!(batch.items.len(), 7);
    // Newest item first (`m-live-7` has largest id/enqueued_at), silent_delivery false on 0 only.
    assert_eq!(
        batch.items[0]
            .target
            .as_ref()
            .and_then(|t| t.message_id.as_deref()),
        Some("m-live-7")
    );
    assert!(!batch.items[0].silent_delivery);
    assert!(!batch.items[0].reply_capable, "noreply@ must be false");
    assert!(batch.items[1].silent_delivery);
    assert!(batch.items[1].reply_capable, "human sender must be true");
    for item in &batch.items {
        let acc = item
            .target
            .as_ref()
            .and_then(|t| t.account_id.as_deref())
            .expect("account_id");
        assert_eq!(
            item.thread_group_id.as_deref(),
            Some(format!("tuulik-digest:{acc}").as_str())
        );
    }

    let queried = service
        .list_digest_batch_messages(&batch_id)
        .expect("list_digest_batch_messages");
    assert_eq!(queried.batch_id, batch_id);
    assert_eq!(queried.items.len(), 7);
    assert_eq!(queried.items[0].message_id, "m-live-7");
    assert!(!queried.items[0].reply_capable);
    assert!(queried.items[1].reply_capable);

    // Moving a message to trash removes it from future batch queries.
    service
        .execute_cleanup(&ExecuteCleanupRequest {
            action: CleanupAction::Trash,
            message_ids: vec!["m-live-7".to_owned()],
            reason: None,
            urgent_interactive: None,
        })
        .expect("trash after flush");
    let after_trash = service
        .list_digest_batch_messages(&batch_id)
        .expect("list after trash");
    assert_eq!(after_trash.items.len(), 6);
    assert!(after_trash.items.iter().all(|i| i.message_id != "m-live-7"));

    // 3. SingleSummaryCard policy mode propagates to DigestBatchPayload.delivery_mode.
    service
        .save_notification_policy(&NotificationPolicyDto {
            digest_delivery_mode: DigestDeliveryMode::SingleSummaryCard,
            ..NotificationPolicyDto::default()
        })
        .expect("save SingleSummaryCard policy");
    let _ = service
        .route_bell_notification(
            &BellMailEvent {
                message_id: "m-live-6".to_owned(),
                account_id: "acc-b".to_owned(),
                from_email: "teammate@company.com".to_owned(),
                subject: "Single Card Check".to_owned(),
                category_id: "collab".to_owned(),
                category_name: "协作".to_owned(),
                urgency: Urgency::Digest,
                ai_summary: None,
                extracted_otp: None,
                otp_confidence: 0.0,
                otp_action_hint: None,
                matched_pinned_silent_rule: false,
                received_at: 1_700_000_500,
                reply_capable: true,
            },
            "12:00",
        )
        .expect("enqueue single card");
    let _ = service
        .flush_digest_notifications_with_key("12:30", "12:30", None, true)
        .expect("flush single card");
    assert_eq!(
        sink.batches
            .lock()
            .expect("lock")
            .last()
            .map(|b| b.delivery_mode),
        Some(DigestDeliveryMode::SingleSummaryCard)
    );
}

#[test]
fn jso451_schema_v11_migrates_checkpoints_messages_fts_and_enforces_foreign_keys()
 {
    use crate::{NewMessageRecord, SyncCheckpointRecord};
    use rusqlite::Connection;

    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("tuulik-v10-to-v11.db");

    // 1. Seed a genuine v10 database with accounts, sync_checkpoints,
    //    messages (including OTP + FTS5 + child rows), then downgrade to v10.
    {
        let mut storage = Storage::open(&db_path).expect("open fresh");
        assert_eq!(storage.schema_version().expect("v16"), 23);

        storage
            .insert_account(&NewAccount {
                id: "acc-v11".to_owned(),
                email: "v11@tuulik.test".to_owned(),
                display_name: "V11 User".to_owned(),
                provider_id: "gmail".to_owned(),
                auth_mode: AuthMode::AppPassword,
                credential_ref: "tuulik.mail:acc-v11".to_owned(),
                imap_host: "imap.gmail.com".to_owned(),
                imap_port: 993,
                smtp_host: "smtp.gmail.com".to_owned(),
                smtp_port: 465,
                sync_status: SyncStatus::Idle,
                last_sync_at: None,
                created_at: 1_700_000_000,
            })
            .expect("insert account");

        storage
            .upsert_sync_checkpoint(&SyncCheckpointRecord {
                account_id: "acc-v11".to_owned(),
                folder: "INBOX".to_owned(),
                uid_validity: Some(100),
                highest_modseq: Some(200),
                last_seen_uid: 55,
                updated_at: 1_700_000_100,
                initial_sync_completed: false,
                backfill_oldest_uid: None,
                backfill_target_uid: None,
            })
            .expect("insert inbox cp");
        storage
            .upsert_sync_checkpoint(&SyncCheckpointRecord {
                account_id: "acc-v11".to_owned(),
                folder: "Archive".to_owned(),
                uid_validity: Some(101),
                highest_modseq: None,
                last_seen_uid: 0,
                updated_at: 1_700_000_100,
                initial_sync_completed: false,
                backfill_oldest_uid: None,
                backfill_target_uid: None,
            })
            .expect("insert archive cp");

        storage
            .upsert_message_record(&crate::NewMessageRecord {
                id: "msg-v10-fts".to_owned(),
                account_id: "acc-v11".to_owned(),
                remote_uid: 10,
                thread_id: "thr-v10".to_owned(),
                rfc_message_id: Some("<v10@tuulik.test>".to_owned()),
                reply_to_email: None,
                in_reply_to: None,
                references_header: None,
                from_name: Some("Security".to_owned()),
                from_email: "sec@tuulik.test".to_owned(),
                from_domain: "tuulik.test".to_owned(),
                to_emails: vec!["v11@tuulik.test".to_owned()],
                cc_emails: Vec::new(),
                subject: "跨版本全文检索验证 MigrationTokenXYZ".to_owned(),
                snippet: "验证码 731904".to_owned(),
                body_text: "您的 MigrationTokenXYZ 验证码为 731904".to_owned(),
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
                received_at: 1_700_000_200,
            })
            .expect("insert v10 msg");

        storage
            .execute_raw_sql(
                "UPDATE messages SET extracted_otp = '994411' WHERE id = 'msg-v10-fts';
                 INSERT INTO message_behaviors (id, message_id, action, created_at)
                 VALUES ('beh-1', 'msg-v10-fts', 'opened', 1700000250);",
            )
            .expect("seed otp and fk child row");
        let _ = &mut storage;
    }

    // Downgrade on-disk schema to v10 layout (UNIQUE(account_id, remote_uid),
    // without v11 columns/indexes).
    {
        let conn = Connection::open(&db_path).expect("raw sqlite");
        conn.execute_batch(
            "PRAGMA foreign_keys = OFF;
             DROP INDEX IF EXISTS idx_messages_account_remote_msg_id;
             CREATE TABLE messages_v10 AS SELECT
                id, account_id, remote_uid, thread_id, from_name, from_email,
                from_domain, subject, snippet, body_text, body_html_sanitized,
                extracted_otp, is_read, is_starred, is_deleted_local,
                category_id, urgency, triage_source, ai_summary, received_at,
                opened_at, cleaned_at, created_at, to_json, cc_json,
                attachments_json, has_remote_images, remote_image_count,
                list_id, subject_fingerprint, triage_confidence, merge_eligible,
                list_unsubscribe, list_unsub_post, folder_role, remote_folder,
                remote_uid_valid, rfc_message_id, reply_to_email, in_reply_to,
                references_header
             FROM messages;
             DROP TABLE messages;
             ALTER TABLE messages_v10 RENAME TO messages;
             ALTER TABLE sync_checkpoints DROP COLUMN initial_sync_completed;
             ALTER TABLE sync_checkpoints DROP COLUMN backfill_oldest_uid;
             ALTER TABLE sync_checkpoints DROP COLUMN backfill_target_uid;
             DELETE FROM schema_migrations WHERE version >= 11;",
        )
        .expect("downgrade to v10");
    }

    // 2. Upgrade v10 -> v17 (preserving pre-v18 checkpoint assertions).
    let migrated =
        Storage::open_up_to_version(&db_path, 17).expect("migrate v10 -> v17");
    assert_eq!(migrated.schema_version().expect("version"), 17);

    // Verify PRAGMA foreign_keys = ON was restored unconditionally.
    let fk_enabled: i64 = migrated
        .conn
        .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
        .expect("pragma foreign_keys");
    assert_eq!(fk_enabled, 1, "PRAGMA foreign_keys must be restored to ON");

    // Verify legacy last_seen_uid > 0 checkpoint was marked initial_sync_completed = 1
    // and backfill_target_uid = 0, while last_seen_uid == 0 remained 0.
    let inbox_cp = migrated
        .get_sync_checkpoint("acc-v11", "INBOX")
        .expect("get inbox cp")
        .expect("inbox cp exists");
    assert!(inbox_cp.initial_sync_completed);
    assert_eq!(inbox_cp.backfill_target_uid, Some(0));

    let archive_cp = migrated
        .get_sync_checkpoint("acc-v11", "Archive")
        .expect("get archive cp")
        .expect("archive cp exists");
    assert!(!archive_cp.initial_sync_completed);
    assert_eq!(archive_cp.backfill_target_uid, None);

    // Verify all 12 messages indexes & 3 FTS triggers exist.
    let idx_count: i64 = migrated
        .conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE type = 'index' AND tbl_name = 'messages'
               AND name LIKE 'idx_messages_%'",
            [],
            |r| r.get(0),
        )
        .expect("count message indexes");
    assert_eq!(idx_count, 12, "expected all 12 idx_messages_* indexes");

    let trigger_count: i64 = migrated
        .conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE type = 'trigger' AND tbl_name = 'messages'",
            [],
            |r| r.get(0),
        )
        .expect("count triggers");
    assert_eq!(trigger_count, 3, "expected 3 FTS5 triggers on messages");

    // Verify existing messages_fts index was NOT destroyed during v11 migration.
    let hits = migrated
        .search_messages_filtered(&crate::SearchMessagesRequest {
            query: "MigrationTokenXYZ".to_owned(),
            ..crate::SearchMessagesRequest::default()
        })
        .expect("fts search after v11 migration");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, "msg-v10-fts");

    // Verify same remote_uid = 10 can coexist across different remote_folders.
    let mut migrated = migrated;
    migrated
        .apply_synced_folder_batch(
            "acc-v11",
            false,
            &[NewMessageRecord {
                id: "msg-v11-archive-uid10".to_owned(),
                account_id: "acc-v11".to_owned(),
                remote_uid: 10,
                thread_id: "thr-arch-10".to_owned(),
                rfc_message_id: None,
                reply_to_email: None,
                in_reply_to: None,
                references_header: None,
                from_name: Some("Archive".to_owned()),
                from_email: "arch@tuulik.test".to_owned(),
                from_domain: "tuulik.test".to_owned(),
                to_emails: vec!["v11@tuulik.test".to_owned()],
                cc_emails: Vec::new(),
                subject: "Archived UID 10".to_owned(),
                snippet: "Same UID different folder".to_owned(),
                body_text: "Archived body".to_owned(),
                body_html: None,
                attachments: Vec::new(),
                list_id: None,
                list_unsubscribe: None,
                list_unsub_post: None,
                folder_role: Some(crate::FolderRole::Archive),
                remote_msg_id: Some("gm-123456".to_owned()),
                body_truncated: true,
                category_id: "work".to_owned(),
                urgency: Urgency::Digest,
                triage_source: TriageSource::Fallback,
                is_read: true,
                is_starred: false,
                received_at: 1_700_000_300,
            }],
            &SyncCheckpointRecord {
                account_id: "acc-v11".to_owned(),
                folder: "Archive".to_owned(),
                uid_validity: Some(101),
                highest_modseq: None,
                last_seen_uid: 10,
                updated_at: 1_700_000_300,
                initial_sync_completed: true,
                backfill_oldest_uid: Some(5),
                backfill_target_uid: Some(1),
            },
        )
        .expect("same remote_uid in Archive must coexist with INBOX");

    let arch_detail = migrated
        .get_message_detail("msg-v11-archive-uid10")
        .expect("query arch detail")
        .expect("arch detail exists");
    assert_eq!(arch_detail.folder_role, "archive");
    assert!(arch_detail.body_truncated);
    assert!(!arch_detail.has_otp);

    let otp_detail = migrated
        .get_message_detail("msg-v10-fts")
        .expect("query otp detail")
        .expect("otp detail exists");
    assert!(otp_detail.has_otp);
    let otp_detail_json = serde_json::to_string(&otp_detail).expect("json");
    assert!(
        !otp_detail_json.contains("994411")
            && !otp_detail_json.contains("extractedOtp"),
        "MessageDetailDto JSON must NEVER contain plaintext OTP"
    );

    // 3. Re-running migration idempotently preserves everything.
    migrated
        .execute_raw_sql("DELETE FROM schema_migrations WHERE version = 11;")
        .expect("drop v11 marker");
    drop(migrated);
    let reopened = Storage::open(&db_path).expect("idempotent v11 re-run");
    assert_eq!(reopened.schema_version().expect("version"), 23);
    assert_eq!(
        reopened
            .get_message_otp_secret("msg-v10-fts")
            .expect("get otp secret")
            .as_deref()
            .map(String::as_str),
        Some("994411")
    );
}

#[test]
fn jso451_record_remote_folder_move_avoids_unique_collision_without_copyuid() {
    use std::collections::BTreeMap;

    use crate::{FolderRole, NewMessageRecord};

    let mut storage = Storage::open_in_memory().expect("open memory");
    storage
        .insert_account(&NewAccount {
            id: "acc-move".to_owned(),
            email: "move@tuulik.test".to_owned(),
            display_name: "Move User".to_owned(),
            provider_id: "gmail".to_owned(),
            auth_mode: AuthMode::AppPassword,
            credential_ref: "tuulik.mail:acc-move".to_owned(),
            imap_host: "imap.gmail.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.gmail.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: 1_700_000_000,
        })
        .expect("insert account");

    let make_msg = |id: &str, folder_role: Option<FolderRole>, uid: i64| {
        NewMessageRecord {
            id: id.to_owned(),
            account_id: "acc-move".to_owned(),
            remote_uid: uid,
            thread_id: format!("thr-{id}"),
            rfc_message_id: None,
            reply_to_email: None,
            in_reply_to: None,
            references_header: None,
            from_name: None,
            from_email: "sender@tuulik.test".to_owned(),
            from_domain: "tuulik.test".to_owned(),
            to_emails: vec!["move@tuulik.test".to_owned()],
            cc_emails: Vec::new(),
            subject: format!("Subject {id}"),
            snippet: "Snippet".to_owned(),
            body_text: "Body".to_owned(),
            body_html: None,
            attachments: Vec::new(),
            list_id: None,
            list_unsubscribe: None,
            list_unsub_post: None,
            folder_role,
            remote_msg_id: None,
            body_truncated: false,
            category_id: "work".to_owned(),
            urgency: Urgency::Digest,
            triage_source: TriageSource::Fallback,
            is_read: false,
            is_starred: false,
            received_at: 1_700_000_000,
        }
    };

    // Seed UID 10 in INBOX and UID 10 already in Trash.
    storage
        .apply_synced_folder_batch(
            "acc-move",
            false,
            &[make_msg("msg-inbox-10", Some(FolderRole::Inbox), 10)],
            &crate::SyncCheckpointRecord {
                account_id: "acc-move".to_owned(),
                folder: "INBOX".to_owned(),
                ..crate::SyncCheckpointRecord::default()
            },
        )
        .expect("seed inbox uid 10");
    storage
        .apply_synced_folder_batch(
            "acc-move",
            false,
            &[
                make_msg("msg-trash-10", Some(FolderRole::Trash), 10),
                make_msg("msg-trash-20", Some(FolderRole::Trash), 20),
            ],
            &crate::SyncCheckpointRecord {
                account_id: "acc-move".to_owned(),
                folder: "Trash".to_owned(),
                ..crate::SyncCheckpointRecord::default()
            },
        )
        .expect("seed trash uid 10 & 20");

    // Also seed whitespace-only extracted_otp and ensure has_otp stays false.
    storage
        .execute_raw_sql(
            "UPDATE messages SET extracted_otp = '   ' WHERE id = 'msg-trash-10';",
        )
        .expect("set whitespace otp");
    let trash_detail = storage
        .get_message_detail("msg-trash-10")
        .expect("detail")
        .expect("exists");
    assert!(!trash_detail.has_otp);
    assert!(
        storage
            .get_message_otp_secret("msg-trash-10")
            .expect("secret")
            .is_none()
    );

    // 1. Empty COPYUID when Trash already has remote_uid = 10 must allocate
    //    a negative placeholder UID without violating UNIQUE(account_id, remote_folder, remote_uid).
    let moved_empty = storage
        .record_remote_folder_move(
            "acc-move",
            &["msg-inbox-10".to_owned()],
            &[10],
            "Trash",
            &BTreeMap::new(),
        )
        .expect("move without copyuid must avoid unique constraint collision");
    assert_eq!(moved_empty, 1);

    let (moved_folder, moved_uid, uid_valid): (String, i64, i64) = storage
        .conn
        .query_row(
            "SELECT remote_folder, remote_uid, remote_uid_valid
             FROM messages WHERE id = 'msg-inbox-10'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .expect("query moved row");
    assert_eq!(moved_folder, "Trash");
    assert_eq!(moved_uid, -1);
    assert_eq!(uid_valid, 0);

    // 2. Also verify colliding COPYUID falls back cleanly with second negative UID.
    storage
        .apply_synced_folder_batch(
            "acc-move",
            false,
            &[make_msg("msg-inbox-20", Some(FolderRole::Inbox), 20)],
            &crate::SyncCheckpointRecord {
                account_id: "acc-move".to_owned(),
                folder: "INBOX".to_owned(),
                ..crate::SyncCheckpointRecord::default()
            },
        )
        .expect("seed inbox uid 20");
    let mut colliding_copyuid = BTreeMap::new();
    colliding_copyuid.insert(20_u32, 10_u32);
    let moved_colliding = storage
        .record_remote_folder_move(
            "acc-move",
            &["msg-inbox-20".to_owned()],
            &[20],
            "Trash",
            &colliding_copyuid,
        )
        .expect("colliding copyuid fallback must allocate -2");
    assert_eq!(moved_colliding, 1);

    let (moved_uid2, uid_valid2): (i64, i64) = storage
        .conn
        .query_row(
            "SELECT remote_uid, remote_uid_valid
             FROM messages WHERE id = 'msg-inbox-20'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("query moved row 2");
    assert_eq!(moved_uid2, -2);
    assert_eq!(uid_valid2, 0);
}

#[test]
fn jso451_service_contracts_otp_folder_sync_states_and_system_notifications() {
    use std::sync::{Arc, Condvar, Mutex};
    use std::thread;

    use crate::adapters::{
        NotificationPayload, NotificationSink, PlatformAdapters,
    };
    use crate::bell::NotificationPolicyDto;
    use crate::dto::{
        ListFolderSyncStatesRequest, TriggerAccountSyncRequest,
        TriggerSyncResponseDto,
    };
    use crate::{FolderRole, SyncCheckpointRecord, SyncErrorKind};

    #[derive(Debug, Default)]
    struct GateSink {
        sent: Mutex<Vec<NotificationPayload>>,
        state: Mutex<(bool, bool)>,
        cv: Condvar,
    }

    impl NotificationSink for GateSink {
        fn send(&self, payload: &NotificationPayload) -> Result<(), CoreError> {
            let mut st = self.state.lock().expect("lock");
            st.0 = true;
            self.cv.notify_all();
            while !st.1 {
                st = self.cv.wait(st).expect("wait");
            }
            drop(st);

            self.sent.lock().expect("lock").push(payload.clone());
            Ok(())
        }
    }

    let sink = Arc::new(GateSink::default());
    let mut adapters = PlatformAdapters::headless_default();
    adapters.notification_sink = sink.clone();

    let svc = Arc::new(TuulikService::new(
        Storage::open_in_memory().expect("db"),
        adapters,
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    ));

    // Seed account + folder sync checkpoints + OTP message.
    svc.upsert_sync_checkpoint(&SyncCheckpointRecord {
        account_id: "acc-missing".to_owned(),
        folder: "INBOX".to_owned(),
        ..SyncCheckpointRecord::default()
    })
    .expect_err("FK must reject unknown account");

    svc.add_account(&NewAccount {
        id: "acc-pr0".to_owned(),
        email: "pr0@tuulik.test".to_owned(),
        display_name: "PR0".to_owned(),
        provider_id: "gmail".to_owned(),
        auth_mode: AuthMode::AppPassword,
        credential_ref: "tuulik.mail:acc-pr0".to_owned(),
        imap_host: "imap.gmail.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.gmail.com".to_owned(),
        smtp_port: 465,
        sync_status: SyncStatus::Idle,
        last_sync_at: None,
        created_at: 1_700_000_000,
    })
    .expect("create account");

    svc.upsert_sync_checkpoint(&SyncCheckpointRecord {
        account_id: "acc-pr0".to_owned(),
        folder: "[Gmail]/All Mail".to_owned(),
        uid_validity: Some(55),
        highest_modseq: None,
        last_seen_uid: 300,
        updated_at: 1_700_000_000,
        initial_sync_completed: true,
        backfill_oldest_uid: Some(50),
        backfill_target_uid: Some(10),
    })
    .expect("upsert checkpoint");

    let states = svc
        .list_folder_sync_states(&ListFolderSyncStatesRequest {
            account_id: Some("acc-pr0".to_owned()),
        })
        .expect("list_folder_sync_states");
    assert_eq!(states.states.len(), 1);
    assert_eq!(states.states[0].folder_role, FolderRole::Archive);
    assert!(states.states[0].initial_sync_completed);
    assert!(states.states[0].has_more_remote);
    assert_eq!(states.states[0].backfill_oldest_uid, Some(50));

    // Verify TriggerSyncRequest / TriggerSyncResponseDto / SyncErrorKind camelCase.
    let req: TriggerAccountSyncRequest = serde_json::from_str(
        r#"{"accountId":"acc-1","folderRole":"spam","fetchOlder":true}"#,
    )
    .expect("parse TriggerAccountSyncRequest");
    assert_eq!(req.folder_role, Some(FolderRole::Spam));
    assert!(req.fetch_older);
    let resp: TriggerSyncResponseDto = serde_json::from_str(
        r#"{"syncedAccounts":1,"fetchedMessages":0,"errors":[],"acceptedAccounts":["acc-1"],"inProgressAccounts":[]}"#,
    )
    .expect("parse TriggerSyncResponseDto");
    assert_eq!(resp.accepted_accounts, vec!["acc-1"]);
    assert_eq!(SyncErrorKind::TlsOrNetwork.as_str(), "tls_or_network");

    // Configure quiet hours and test global_silent_mode + lock-free dispatch.
    svc.save_notification_policy(&NotificationPolicyDto {
        quiet_hours_enabled: true,
        quiet_hours_start: "22:00".to_owned(),
        quiet_hours_end: "08:00".to_owned(),
        ..NotificationPolicyDto::default()
    })
    .expect("save policy");

    let alert = NotificationPayload {
        title: "Sync Alert".to_owned(),
        body: "Need reauth".to_owned(),
        urgency: Urgency::Instant,
        otp_code: None,
        target: None,
        thread_group_id: None,
        silent_delivery: false,
        reply_capable: false,
        digest_batch_id: None,
    };

    // Suppressed during quiet hours.
    assert!(
        !svc.send_system_notification(&alert, Some("23:30"))
            .expect("quiet hours")
    );

    // Suppressed under global_silent_mode.
    svc.set_global_silent_mode(true);
    assert!(svc.is_global_silent_mode());
    assert!(
        !svc.send_system_notification(&alert, Some("12:00"))
            .expect("global silent")
    );

    // Urgency::Silent always suppressed.
    svc.set_global_silent_mode(false);
    let mut silent_alert = alert.clone();
    silent_alert.urgency = Urgency::Silent;
    assert!(
        !svc.send_system_notification(&silent_alert, Some("12:00"))
            .expect("silent urgency")
    );

    // Allowed outside quiet hours and releases DB lock before notification_sink.send!
    let svc_bg = Arc::clone(&svc);
    let handle = thread::spawn(move || {
        svc_bg
            .send_system_notification(&alert, Some("12:00"))
            .expect("send system notification")
    });

    let mut st = sink.state.lock().expect("lock");
    while !st.0 {
        st = sink.cv.wait(st).expect("wait inside");
    }
    drop(st);

    // DB lock must NOT be held while NotificationSink::send is blocked!
    let _ = svc.list_accounts().expect("storage lock must be free");

    let mut st = sink.state.lock().expect("lock");
    st.1 = true;
    sink.cv.notify_all();
    drop(st);

    assert!(handle.join().expect("join"));
    assert_eq!(sink.sent.lock().expect("lock").len(), 1);
}

#[test]
fn jso452_gmail_all_mail_dedup_in_place_update_preserves_id_and_children() {
    use crate::domain::TriageSource;
    use crate::dto::NewMessageRecord;
    use crate::triage::TriagePersistenceUpdate;

    let svc = TuulikService::new_in_memory().expect("service");
    svc.add_account(&NewAccount {
        id: "acc-gm".to_owned(),
        email: "alice@gmail.com".to_owned(),
        display_name: "Alice".to_owned(),
        provider_id: "gmail".to_owned(),
        auth_mode: AuthMode::Oauth2Pkce,
        credential_ref: "tuulik.mail:acc-gm".to_owned(),
        imap_host: "imap.gmail.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.gmail.com".to_owned(),
        smtp_port: 465,
        sync_status: SyncStatus::Idle,
        last_sync_at: None,
        created_at: 1_700_000_000,
    })
    .expect("add account");

    let msg_id_archive = "msg-orig-gm-1".to_owned();
    let rec_archive = NewMessageRecord {
        id: msg_id_archive.clone(),
        account_id: "acc-gm".to_owned(),
        remote_uid: 10,
        thread_id: "th-1".to_owned(),
        rfc_message_id: Some("<gm9001@mail.gmail.com>".to_owned()),
        remote_msg_id: Some("9001".to_owned()),
        reply_to_email: None,
        in_reply_to: None,
        references_header: None,
        from_name: Some("Sender".to_owned()),
        from_email: "sender@example.com".to_owned(),
        from_domain: "example.com".to_owned(),
        to_emails: vec!["alice@gmail.com".to_owned()],
        cc_emails: Vec::new(),
        subject: "All Mail First".to_owned(),
        snippet: "Original snippet".to_owned(),
        body_text: "Original body 123456".to_owned(),
        body_html: None,
        attachments: Vec::new(),
        list_id: None,
        list_unsubscribe: None,
        list_unsub_post: None,
        folder_role: Some(FolderRole::Archive),
        body_truncated: false,
        is_read: false,
        is_starred: false,
        category_id: "work".to_owned(),
        urgency: Urgency::Digest,
        triage_source: TriageSource::Fallback,
        received_at: 1_700_000_100,
    };
    svc.apply_synced_folder_batch(
        "acc-gm",
        false,
        &[rec_archive],
        &SyncCheckpointRecord {
            account_id: "acc-gm".to_owned(),
            folder: "[Gmail]/All Mail".to_owned(),
            uid_validity: Some(1),
            highest_modseq: None,
            last_seen_uid: 10,
            updated_at: 1_700_000_100,
            initial_sync_completed: true,
            backfill_oldest_uid: Some(10),
            backfill_target_uid: Some(0),
        },
    )
    .expect("all mail batch");

    svc.apply_triage_result(&TriagePersistenceUpdate {
        message_id: msg_id_archive.clone(),
        account_id: "acc-gm".to_owned(),
        from_email: "sender@example.com".to_owned(),
        from_domain: "example.com".to_owned(),
        subject_fingerprint: "all mail first".to_owned(),
        category_id: "work".to_owned(),
        urgency: Urgency::Instant,
        merge_eligible: false,
        source: TriageSource::L0Rule,
        rule_id: None,
        confidence: 0.99,
        extracted_otp: Some("123456".to_owned()),
        ai_summary: None,
        model_id: None,
        latency_ms: 1,
        prompt_tokens: 0,
        completion_tokens: 0,
        created_at: 1_700_000_101,
    })
    .expect("apply triage");
    assert_eq!(
        svc.count_analysis_records_for_message(&msg_id_archive)
            .expect("count"),
        1
    );

    // Sync same `remote_msg_id = 9001` from `INBOX`: updates IN-PLACE keeping `msg-orig-gm-1` and child rows.
    let mut rec_inbox = NewMessageRecord {
        id: "msg-new-uuid-should-not-replace-id".to_owned(),
        account_id: "acc-gm".to_owned(),
        remote_uid: 55,
        thread_id: "th-1".to_owned(),
        rfc_message_id: Some("<gm9001@mail.gmail.com>".to_owned()),
        remote_msg_id: Some("9001".to_owned()),
        reply_to_email: None,
        in_reply_to: None,
        references_header: None,
        from_name: Some("Sender".to_owned()),
        from_email: "sender@example.com".to_owned(),
        from_domain: "example.com".to_owned(),
        to_emails: vec!["alice@gmail.com".to_owned()],
        cc_emails: Vec::new(),
        subject: "All Mail First".to_owned(),
        snippet: "Updated from INBOX".to_owned(),
        body_text: "Updated from INBOX 123456".to_owned(),
        body_html: None,
        attachments: Vec::new(),
        list_id: None,
        list_unsubscribe: None,
        list_unsub_post: None,
        folder_role: Some(FolderRole::Inbox),
        body_truncated: false,
        is_read: true,
        is_starred: false,
        category_id: "work".to_owned(),
        urgency: Urgency::Digest,
        triage_source: TriageSource::Fallback,
        received_at: 1_700_000_100,
    };
    svc.apply_synced_folder_batch(
        "acc-gm",
        false,
        std::slice::from_ref(&rec_inbox),
        &SyncCheckpointRecord {
            account_id: "acc-gm".to_owned(),
            folder: "INBOX".to_owned(),
            uid_validity: Some(1),
            highest_modseq: None,
            last_seen_uid: 55,
            updated_at: 1_700_000_200,
            initial_sync_completed: true,
            backfill_oldest_uid: Some(55),
            backfill_target_uid: Some(0),
        },
    )
    .expect("inbox batch");

    let all_rows = svc
        .list_messages(&ListMessagesRequest {
            account_id: Some("acc-gm".to_owned()),
            folder_role: Some("all".to_owned()),
            ..ListMessagesRequest::default()
        })
        .expect("list all");
    assert_eq!(all_rows.items.len(), 1);
    assert_eq!(all_rows.items[0].id, msg_id_archive);
    assert_eq!(all_rows.items[0].folder_role, "inbox");
    assert_eq!(
        svc.count_analysis_records_for_message(&msg_id_archive)
            .expect("count after update"),
        1,
        "ON DELETE CASCADE must never fire on cross-folder update"
    );

    // Syncing [Gmail]/All Mail again MUST NOT downgrade named `inbox` back to `archive`.
    let rec_all_again = NewMessageRecord {
        id: "msg-all-again".to_owned(),
        remote_uid: 10,
        folder_role: Some(FolderRole::Archive),
        ..rec_inbox.clone()
    };
    svc.apply_synced_folder_batch(
        "acc-gm",
        false,
        &[rec_all_again],
        &SyncCheckpointRecord {
            account_id: "acc-gm".to_owned(),
            folder: "[Gmail]/All Mail".to_owned(),
            uid_validity: Some(1),
            highest_modseq: None,
            last_seen_uid: 10,
            updated_at: 1_700_000_250,
            initial_sync_completed: true,
            backfill_oldest_uid: Some(10),
            backfill_target_uid: Some(0),
        },
    )
    .expect("all mail lower priority");
    let loc = svc
        .get_message_remote_location(&msg_id_archive)
        .expect("loc")
        .expect("some");
    assert_eq!(loc.0, "INBOX");
    assert_eq!(loc.1, 55);

    // v10 collision test: an old row without remote_msg_id occupies ("Trash", 77).
    svc.apply_synced_folder_batch(
        "acc-gm",
        false,
        &[NewMessageRecord {
            id: "v10-legacy-row".to_owned(),
            remote_uid: 77,
            remote_msg_id: None,
            rfc_message_id: None,
            folder_role: Some(FolderRole::Trash),
            ..rec_inbox.clone()
        }],
        &SyncCheckpointRecord {
            account_id: "acc-gm".to_owned(),
            folder: "Trash".to_owned(),
            uid_validity: Some(1),
            highest_modseq: None,
            last_seen_uid: 77,
            updated_at: 1_700_000_260,
            initial_sync_completed: true,
            backfill_oldest_uid: Some(77),
            backfill_target_uid: Some(0),
        },
    )
    .expect("v10 legacy");

    rec_inbox.remote_uid = 77;
    rec_inbox.folder_role = Some(FolderRole::Trash);
    svc.apply_synced_folder_batch(
        "acc-gm",
        false,
        &[rec_inbox],
        &SyncCheckpointRecord {
            account_id: "acc-gm".to_owned(),
            folder: "Trash".to_owned(),
            uid_validity: Some(1),
            highest_modseq: None,
            last_seen_uid: 77,
            updated_at: 1_700_000_300,
            initial_sync_completed: true,
            backfill_oldest_uid: Some(77),
            backfill_target_uid: Some(0),
        },
    )
    .expect("in-place move over v10 legacy row without UNIQUE failure");

    let loc2 = svc
        .get_message_remote_location(&msg_id_archive)
        .expect("loc2")
        .expect("some");
    assert_eq!(loc2.0, "Trash");
    assert_eq!(loc2.1, 77);
    assert_eq!(
        svc.count_analysis_records_for_message(&msg_id_archive)
            .expect("children survive"),
        1
    );
}

#[test]
fn jso452_local_sent_merge_and_ownership_priority_with_self_heal() {
    use crate::MutationAction;
    use crate::domain::TriageSource;
    use crate::dto::NewMessageRecord;

    let svc = TuulikService::new_in_memory().expect("service");
    svc.add_account(&NewAccount {
        id: "acc-own".to_owned(),
        email: "alice@example.com".to_owned(),
        display_name: "Alice".to_owned(),
        provider_id: "gmail".to_owned(),
        auth_mode: AuthMode::AppPassword,
        credential_ref: "tuulik.mail:acc-own".to_owned(),
        imap_host: "imap.example.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.example.com".to_owned(),
        smtp_port: 465,
        sync_status: SyncStatus::Idle,
        last_sync_at: None,
        created_at: 1_700_000_000,
    })
    .expect("add account");

    // 1. Create a parent message to reply to so finalize_quick_reply_send inserts LOCAL_SENT.
    svc.apply_synced_folder_batch(
        "acc-own",
        false,
        &[NewMessageRecord {
            id: "orig-parent".to_owned(),
            account_id: "acc-own".to_owned(),
            remote_uid: 1,
            thread_id: "th-s".to_owned(),
            rfc_message_id: Some("<parent@example.com>".to_owned()),
            remote_msg_id: Some("parent-gm-1".to_owned()),
            reply_to_email: None,
            in_reply_to: None,
            references_header: None,
            from_name: None,
            from_email: "bob@example.com".to_owned(),
            from_domain: "example.com".to_owned(),
            to_emails: vec!["alice@example.com".to_owned()],
            cc_emails: Vec::new(),
            subject: "Question".to_owned(),
            snippet: "Hi".to_owned(),
            body_text: "Hi".to_owned(),
            body_html: None,
            attachments: Vec::new(),
            list_id: None,
            list_unsubscribe: None,
            list_unsub_post: None,
            folder_role: Some(FolderRole::Inbox),
            body_truncated: false,
            is_read: false,
            is_starred: false,
            category_id: "work".to_owned(),
            urgency: Urgency::Digest,
            triage_source: TriageSource::Fallback,
            received_at: 1_700_000_100,
        }],
        &SyncCheckpointRecord {
            account_id: "acc-own".to_owned(),
            folder: "INBOX".to_owned(),
            uid_validity: Some(1),
            highest_modseq: None,
            last_seen_uid: 1,
            updated_at: 1_700_000_100,
            initial_sync_completed: true,
            backfill_oldest_uid: Some(1),
            backfill_target_uid: Some(0),
        },
    )
    .expect("seed parent");

    let prepared = svc
        .prepare_quick_reply_send(&SendQuickReplyRequest {
            parent_message_id: "orig-parent".to_owned(),
            body_text: "Got it!".to_owned(),
            idempotency_key: Some("idemp-sent-1".to_owned()),
        })
        .expect("prepare");
    let prepared_reply = match prepared {
        PrepareQuickReplyOutcome::Ready(r) => r,
        other @ PrepareQuickReplyOutcome::IdempotentExisting(_) => {
            panic!("unexpected: {other:?}")
        }
    };
    let prepared_rfc_id = prepared_reply.rfc_message_id.clone();
    let finalized = svc
        .finalize_quick_reply_send(
            &prepared_reply,
            &FinalizeQuickReplyInput::Sent {
                smtp_response: "250 2.0.0 OK".to_owned(),
                sent_at: 1_700_000_160,
                snippet: "Got it!".to_owned(),
                final_references_header: None,
            },
        )
        .expect("finalize");
    let local_sent_msg_id =
        finalized.sent_message_id.expect("local sent msg id");

    // Sent folder sync discovers UID 88 with same RFC Message-ID -> merges in-place into local_sent_msg_id.
    svc.apply_synced_folder_batch(
        "acc-own",
        false,
        &[NewMessageRecord {
            id: "imap-sent-new-uuid".to_owned(),
            account_id: "acc-own".to_owned(),
            remote_uid: 88,
            thread_id: "th-s".to_owned(),
            rfc_message_id: Some(prepared_rfc_id),
            remote_msg_id: Some("8800".to_owned()),
            reply_to_email: None,
            in_reply_to: Some("<parent@example.com>".to_owned()),
            references_header: None,
            from_name: None,
            from_email: "alice@example.com".to_owned(),
            from_domain: "example.com".to_owned(),
            to_emails: vec!["bob@example.com".to_owned()],
            cc_emails: Vec::new(),
            subject: "Re: Question".to_owned(),
            snippet: "Got it!".to_owned(),
            body_text: "Got it!".to_owned(),
            body_html: None,
            attachments: Vec::new(),
            list_id: None,
            list_unsubscribe: None,
            list_unsub_post: None,
            folder_role: Some(FolderRole::Sent),
            body_truncated: false,
            is_read: true,
            is_starred: false,
            category_id: "work".to_owned(),
            urgency: Urgency::Digest,
            triage_source: TriageSource::Fallback,
            received_at: 1_700_000_160,
        }],
        &SyncCheckpointRecord {
            account_id: "acc-own".to_owned(),
            folder: "Sent".to_owned(),
            uid_validity: Some(2),
            highest_modseq: None,
            last_seen_uid: 88,
            updated_at: 1_700_000_200,
            initial_sync_completed: true,
            backfill_oldest_uid: Some(88),
            backfill_target_uid: Some(0),
        },
    )
    .expect("merge sent");

    let sent_list = svc
        .list_messages(&ListMessagesRequest {
            account_id: Some("acc-own".to_owned()),
            folder_role: Some("sent".to_owned()),
            ..ListMessagesRequest::default()
        })
        .expect("list sent");
    assert_eq!(sent_list.items.len(), 1);
    assert_eq!(sent_list.items[0].id, local_sent_msg_id);
    let sent_loc = svc
        .get_message_remote_location(&local_sent_msg_id)
        .expect("get loc")
        .expect("some");
    assert_eq!(sent_loc.0, "Sent");
    assert_eq!(sent_loc.1, 88);
    assert!(sent_loc.2);

    // 2. Local report_spam sets folder_role='spam' and remote_uid_valid=0.
    svc.report_spam(&ReportSpamRequest {
        message_ids: vec!["orig-parent".to_owned()],
    })
    .expect("report spam");
    let spam_loc = svc
        .get_message_remote_location("orig-parent")
        .expect("loc")
        .expect("some");
    assert!(!spam_loc.2, "report_spam must set remote_uid_valid = 0");

    // INBOX sync sees orig-parent while queue is empty but source role (inbox) != target (spam):
    // must preserve local `spam` role and keep remote_uid_valid = 0.
    svc.apply_synced_folder_batch(
        "acc-own",
        false,
        &[NewMessageRecord {
            id: "orig-parent-again".to_owned(),
            account_id: "acc-own".to_owned(),
            remote_uid: 1,
            thread_id: "th-s".to_owned(),
            rfc_message_id: Some("<parent@example.com>".to_owned()),
            remote_msg_id: None,
            reply_to_email: None,
            in_reply_to: None,
            references_header: None,
            from_name: None,
            from_email: "bob@example.com".to_owned(),
            from_domain: "example.com".to_owned(),
            to_emails: vec!["alice@example.com".to_owned()],
            cc_emails: Vec::new(),
            subject: "Question".to_owned(),
            snippet: "Hi".to_owned(),
            body_text: "Hi".to_owned(),
            body_html: None,
            attachments: Vec::new(),
            list_id: None,
            list_unsubscribe: None,
            list_unsub_post: None,
            folder_role: Some(FolderRole::Inbox),
            body_truncated: false,
            is_read: false,
            is_starred: false,
            category_id: "work".to_owned(),
            urgency: Urgency::Digest,
            triage_source: TriageSource::Fallback,
            received_at: 1_700_000_100,
        }],
        &SyncCheckpointRecord {
            account_id: "acc-own".to_owned(),
            folder: "INBOX".to_owned(),
            uid_validity: Some(1),
            highest_modseq: None,
            last_seen_uid: 1,
            updated_at: 1_700_000_350,
            initial_sync_completed: true,
            backfill_oldest_uid: Some(1),
            backfill_target_uid: Some(0),
        },
    )
    .expect("inbox must not clobber local spam");
    assert_eq!(
        svc.get_message_detail("orig-parent")
            .expect("detail")
            .folder_role,
        "spam"
    );

    // Spam sync with matching role and empty mutation_queue self-heals remote_uid_valid = 1!
    svc.apply_synced_folder_batch(
        "acc-own",
        false,
        &[NewMessageRecord {
            id: "orig-parent-in-spam".to_owned(),
            account_id: "acc-own".to_owned(),
            remote_uid: 501,
            thread_id: "th-s".to_owned(),
            rfc_message_id: Some("<parent@example.com>".to_owned()),
            remote_msg_id: Some("parent-gm-1".to_owned()),
            reply_to_email: None,
            in_reply_to: None,
            references_header: None,
            from_name: None,
            from_email: "bob@example.com".to_owned(),
            from_domain: "example.com".to_owned(),
            to_emails: vec!["alice@example.com".to_owned()],
            cc_emails: Vec::new(),
            subject: "Question".to_owned(),
            snippet: "Hi".to_owned(),
            body_text: "Hi".to_owned(),
            body_html: None,
            attachments: Vec::new(),
            list_id: None,
            list_unsubscribe: None,
            list_unsub_post: None,
            folder_role: Some(FolderRole::Spam),
            body_truncated: false,
            is_read: false,
            is_starred: false,
            category_id: "work".to_owned(),
            urgency: Urgency::Digest,
            triage_source: TriageSource::Fallback,
            received_at: 1_700_000_100,
        }],
        &SyncCheckpointRecord {
            account_id: "acc-own".to_owned(),
            folder: "Spam".to_owned(),
            uid_validity: Some(3),
            highest_modseq: None,
            last_seen_uid: 501,
            updated_at: 1_700_000_400,
            initial_sync_completed: true,
            backfill_oldest_uid: Some(501),
            backfill_target_uid: Some(0),
        },
    )
    .expect("spam sync self-heals");
    let healed = svc
        .get_message_remote_location("orig-parent")
        .expect("healed loc")
        .expect("some");
    assert_eq!(healed.0, "Spam");
    assert_eq!(healed.1, 501);
    assert!(
        healed.2,
        "empty queue + matching Spam role must self-heal remote_uid_valid = 1"
    );

    // 3. When a pending mutation exists in mutation_queue, even matching role keeps remote_uid_valid = 0.
    svc.mark_not_spam(&MarkNotSpamRequest {
        message_ids: vec!["orig-parent".to_owned()],
    })
    .expect("mark not spam");
    let _ = svc
        .enqueue_mutation_idempotent(
            "idemp-mut-lock-1",
            "acc-own",
            "Spam",
            MutationAction::Archive,
            &["orig-parent".to_owned()],
            &[501],
            None,
        )
        .expect("enqueue pending");
    svc.apply_synced_folder_batch(
        "acc-own",
        false,
        &[NewMessageRecord {
            id: "orig-parent-locked".to_owned(),
            account_id: "acc-own".to_owned(),
            remote_uid: 1,
            thread_id: "th-s".to_owned(),
            rfc_message_id: Some("<parent@example.com>".to_owned()),
            remote_msg_id: Some("parent-gm-1".to_owned()),
            reply_to_email: None,
            in_reply_to: None,
            references_header: None,
            from_name: None,
            from_email: "bob@example.com".to_owned(),
            from_domain: "example.com".to_owned(),
            to_emails: vec!["alice@example.com".to_owned()],
            cc_emails: Vec::new(),
            subject: "Question".to_owned(),
            snippet: "Hi".to_owned(),
            body_text: "Hi".to_owned(),
            body_html: None,
            attachments: Vec::new(),
            list_id: None,
            list_unsubscribe: None,
            list_unsub_post: None,
            folder_role: Some(FolderRole::Inbox),
            body_truncated: false,
            is_read: false,
            is_starred: false,
            category_id: "work".to_owned(),
            urgency: Urgency::Digest,
            triage_source: TriageSource::Fallback,
            received_at: 1_700_000_100,
        }],
        &SyncCheckpointRecord {
            account_id: "acc-own".to_owned(),
            folder: "INBOX".to_owned(),
            uid_validity: Some(1),
            highest_modseq: None,
            last_seen_uid: 1,
            updated_at: 1_700_000_420,
            initial_sync_completed: true,
            backfill_oldest_uid: Some(1),
            backfill_target_uid: Some(0),
        },
    )
    .expect("locked update");
    let locked_loc = svc
        .get_message_remote_location("orig-parent")
        .expect("locked loc")
        .expect("some");
    assert!(
        !locked_loc.2,
        "pending mutation must prevent resetting remote_uid_valid to 1"
    );

    // 4. Stale syncing recovery & legacy Chinese error sanitization.
    svc.update_account_sync_status("acc-own", SyncStatus::Syncing, None, None)
        .expect("set syncing");
    assert_eq!(svc.recover_stale_syncing_accounts().expect("recover"), 1);
    let accs = svc.list_accounts().expect("list");
    assert_eq!(accs[0].sync_status, SyncStatus::Idle);

    // Verify legacy DB protocol noise is translated to concise Chinese on read.
    svc.update_account_sync_status(
        "acc-own",
        SyncStatus::Error,
        None,
        Some("IPC TimedOut io_kind=TimedOut IMAP SQLite Daemon stage=tls_handshake"),
    )
    .expect("set legacy error");
    let err_txt = svc.list_accounts().expect("list")[0]
        .last_error
        .clone()
        .expect("some error");
    for forbidden in [
        "IPC", "TimedOut", "io_kind", "IMAP", "SQLite", "Daemon", "stage=",
    ] {
        assert!(
            !err_txt.contains(forbidden),
            "leaked `{forbidden}` in `{err_txt}`"
        );
    }
    assert!(
        err_txt
            .chars()
            .any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c))
    );
}

#[test]
fn jso452_mutf7_and_localized_special_use_folder_sync_states_and_gmail_all_mail_dedup()
 {
    use crate::{ListFolderSyncStatesRequest, NewMessageRecord};

    let svc = TuulikService::new_in_memory().expect("service");
    let acc_id = "acc-gm-mutf7";
    svc.add_account(&NewAccount {
        id: acc_id.to_owned(),
        email: "gm@gmail.com".to_owned(),
        display_name: "GM".to_owned(),
        provider_id: "gmail".to_owned(),
        auth_mode: AuthMode::AppPassword,
        credential_ref: "tuulik.mail:acc-gm-mutf7".to_owned(),
        imap_host: "imap.gmail.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.gmail.com".to_owned(),
        smtp_port: 465,
        sync_status: SyncStatus::Idle,
        last_sync_at: None,
        created_at: 1_700_000_000,
    })
    .expect("create");

    // Seed INBOX message with Gmail remote_msg_id = "9001".
    svc.apply_synced_folder_batch(
        acc_id,
        false,
        &[NewMessageRecord {
            id: "msg-inbox-1".to_owned(),
            account_id: acc_id.to_owned(),
            remote_uid: 10,
            thread_id: "th-9001".to_owned(),
            rfc_message_id: Some("<9001@example.com>".to_owned()),
            remote_msg_id: Some("9001".to_owned()),
            reply_to_email: None,
            in_reply_to: None,
            references_header: None,
            from_name: None,
            from_email: "alice@example.com".to_owned(),
            from_domain: "example.com".to_owned(),
            to_emails: vec!["gm@gmail.com".to_owned()],
            cc_emails: Vec::new(),
            subject: "Keep Inbox".to_owned(),
            snippet: "Hi".to_owned(),
            body_text: "Hi".to_owned(),
            body_html: None,
            attachments: Vec::new(),
            list_id: None,
            list_unsubscribe: None,
            list_unsub_post: None,
            folder_role: Some(FolderRole::Inbox),
            body_truncated: false,
            is_read: false,
            is_starred: false,
            category_id: "work".to_owned(),
            urgency: Urgency::Digest,
            triage_source: TriageSource::Fallback,
            received_at: 1_700_000_100,
        }],
        &SyncCheckpointRecord {
            account_id: acc_id.to_owned(),
            folder: "INBOX".to_owned(),
            uid_validity: Some(1),
            highest_modseq: None,
            last_seen_uid: 10,
            updated_at: 1_700_000_200,
            initial_sync_completed: true,
            backfill_oldest_uid: Some(1),
            backfill_target_uid: Some(0),
        },
    )
    .expect("seed inbox");

    // Ingest localized Chinese Gmail All Mail (`[Gmail]/&YkBnCZCuTvY-`) referencing same remote_msg_id.
    svc.apply_synced_folder_batch(
        acc_id,
        false,
        &[NewMessageRecord {
            id: "msg-allmail-dup".to_owned(),
            account_id: acc_id.to_owned(),
            remote_uid: 500,
            thread_id: "th-9001".to_owned(),
            rfc_message_id: Some("<9001@example.com>".to_owned()),
            remote_msg_id: Some("9001".to_owned()),
            reply_to_email: None,
            in_reply_to: None,
            references_header: None,
            from_name: None,
            from_email: "alice@example.com".to_owned(),
            from_domain: "example.com".to_owned(),
            to_emails: vec!["gm@gmail.com".to_owned()],
            cc_emails: Vec::new(),
            subject: "Keep Inbox".to_owned(),
            snippet: "Hi".to_owned(),
            body_text: "Hi".to_owned(),
            body_html: None,
            attachments: Vec::new(),
            list_id: None,
            list_unsubscribe: None,
            list_unsub_post: None,
            folder_role: Some(FolderRole::Archive),
            body_truncated: false,
            is_read: false,
            is_starred: false,
            category_id: "work".to_owned(),
            urgency: Urgency::Digest,
            triage_source: TriageSource::Fallback,
            received_at: 1_700_000_100,
        }],
        &SyncCheckpointRecord {
            account_id: acc_id.to_owned(),
            folder: "[Gmail]/&YkBnCZCuTvY-".to_owned(),
            uid_validity: Some(2),
            highest_modseq: None,
            last_seen_uid: 500,
            updated_at: 1_700_000_300,
            initial_sync_completed: true,
            backfill_oldest_uid: Some(100),
            backfill_target_uid: Some(1),
        },
    )
    .expect("all mail batch");

    let inbox_loc = svc
        .get_message_remote_location("msg-inbox-1")
        .expect("loc")
        .expect("exists");
    assert_eq!(
        inbox_loc.0, "INBOX",
        "localized Gmail All Mail must NOT overwrite INBOX role/folder"
    );

    // Seed MUTF-7 Spam (`&V4NXPpCuTvY-`) and MUTF-7 Trash (`&XfJSIJZk-`) on acc_id,
    // plus arbitrary localized SPECIAL-USE Trash (`Custom/MyLocalizedBin`) on both
    // a dedicated second account and acc_id to verify BTreeMap deduplication.
    let acc_id_2 = "acc-gm-mutf7-custom";
    svc.add_account(&NewAccount {
        id: acc_id_2.to_owned(),
        email: "gm2@gmail.com".to_owned(),
        display_name: "GM2".to_owned(),
        provider_id: "gmail".to_owned(),
        auth_mode: AuthMode::AppPassword,
        credential_ref: "tuulik.mail:acc-gm-mutf7-custom".to_owned(),
        imap_host: "imap.gmail.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.gmail.com".to_owned(),
        smtp_port: 465,
        sync_status: SyncStatus::Idle,
        last_sync_at: None,
        created_at: 1_700_000_000,
    })
    .expect("create second account");

    for (target_acc, fld, role, msg_id, uid) in [
        (
            acc_id,
            "&V4NXPpCuTvY-",
            FolderRole::Spam,
            "msg-spam-1",
            12_u32,
        ),
        (
            acc_id,
            "&XfJSIJZk-",
            FolderRole::Trash,
            "msg-trash-1",
            15_u32,
        ),
        (
            acc_id,
            "Custom/MyLocalizedBin",
            FolderRole::Trash,
            "msg-custom-bin-1",
            18_u32,
        ),
        (
            acc_id_2,
            "Custom/MyLocalizedBin",
            FolderRole::Trash,
            "msg-custom-bin-2",
            21_u32,
        ),
    ] {
        svc.apply_synced_folder_batch(
            target_acc,
            false,
            &[NewMessageRecord {
                id: msg_id.to_owned(),
                account_id: target_acc.to_owned(),
                remote_uid: i64::from(uid),
                thread_id: format!("th-{msg_id}"),
                rfc_message_id: Some(format!("<{msg_id}@example.com>")),
                remote_msg_id: None,
                reply_to_email: None,
                in_reply_to: None,
                references_header: None,
                from_name: None,
                from_email: "bob@example.com".to_owned(),
                from_domain: "example.com".to_owned(),
                to_emails: vec!["gm@gmail.com".to_owned()],
                cc_emails: Vec::new(),
                subject: "Msg".to_owned(),
                snippet: "S".to_owned(),
                body_text: "S".to_owned(),
                body_html: None,
                attachments: Vec::new(),
                list_id: None,
                list_unsubscribe: None,
                list_unsub_post: None,
                folder_role: Some(role),
                body_truncated: false,
                is_read: false,
                is_starred: false,
                category_id: "work".to_owned(),
                urgency: Urgency::Digest,
                triage_source: TriageSource::Fallback,
                received_at: 1_700_000_150,
            }],
            &SyncCheckpointRecord {
                account_id: target_acc.to_owned(),
                folder: fld.to_owned(),
                uid_validity: Some(5),
                highest_modseq: None,
                last_seen_uid: uid,
                updated_at: 1_700_000_400,
                initial_sync_completed: true,
                backfill_oldest_uid: Some(5),
                backfill_target_uid: Some(1),
            },
        )
        .expect("seed secondary mutf7");
    }

    let states = svc
        .list_folder_sync_states(&ListFolderSyncStatesRequest {
            account_id: Some(acc_id.to_owned()),
        })
        .expect("states")
        .states;
    assert!(
        states
            .iter()
            .any(|s| s.folder_role == FolderRole::Archive && s.has_more_remote),
        "MUTF-7 Gmail All Mail checkpoint must resolve to Archive"
    );
    assert!(
        states
            .iter()
            .any(|s| s.folder_role == FolderRole::Spam && s.has_more_remote),
        "MUTF-7 Spam (&V4NXPpCuTvY-) checkpoint must resolve to Spam"
    );
    let trash_count = states
        .iter()
        .filter(|s| s.folder_role == FolderRole::Trash && s.has_more_remote)
        .count();
    assert_eq!(
        trash_count, 1,
        "BTreeMap must deduplicate (account_id, Trash) into one authoritative state"
    );
    let custom_states = svc
        .list_folder_sync_states(&ListFolderSyncStatesRequest {
            account_id: Some(acc_id_2.to_owned()),
        })
        .expect("custom states")
        .states;
    assert!(
        custom_states
            .iter()
            .any(|s| s.folder_role == FolderRole::Trash && s.has_more_remote),
        "arbitrary SPECIAL-USE Custom/MyLocalizedBin must resolve to Trash"
    );
}

#[test]
fn jso467_absent_sentinel_dedup_and_transactional_cleanup() {
    use crate::dto::ListFolderSyncStatesRequest;

    let svc = TuulikService::new(
        Storage::open_in_memory().expect("db"),
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    );
    let acc_id = "acc-jso467-sentinel";
    svc.add_account(&NewAccount {
        id: acc_id.to_owned(),
        email: "s@example.com".to_owned(),
        display_name: "Sentinel".to_owned(),
        provider_id: "custom".to_owned(),
        auth_mode: AuthMode::AppPassword,
        credential_ref: "tuulik.mail:acc-jso467-sentinel".to_owned(),
        imap_host: "imap.example.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.example.com".to_owned(),
        smtp_port: 465,
        sync_status: SyncStatus::Idle,
        last_sync_at: None,
        created_at: 1_700_000_000,
    })
    .expect("create account");

    // 1. Write __absent__:spam sentinel checkpoint -> initial_sync_completed=true, has_more_remote=false.
    svc.apply_synced_folder_batch_with_role(
        acc_id,
        false,
        &[],
        &SyncCheckpointRecord {
            account_id: acc_id.to_owned(),
            folder: "__absent__:spam".to_owned(),
            uid_validity: None,
            highest_modseq: None,
            last_seen_uid: 0,
            updated_at: 1_700_000_100,
            initial_sync_completed: true,
            backfill_oldest_uid: None,
            backfill_target_uid: Some(0),
        },
        Some(FolderRole::Spam),
    )
    .expect("persist sentinel");

    let sentinel_states = svc
        .list_folder_sync_states(&ListFolderSyncStatesRequest {
            account_id: Some(acc_id.to_owned()),
        })
        .expect("states")
        .states;
    assert_eq!(sentinel_states.len(), 1);
    assert_eq!(sentinel_states[0].folder_role, FolderRole::Spam);
    assert!(sentinel_states[0].initial_sync_completed);
    assert!(!sentinel_states[0].has_more_remote);

    // 2. If both a real folder ("Junk") and "__absent__:spam" coexist in DB,
    //    BTreeMap deduplication must strictly prefer the real remote folder.
    svc.upsert_sync_checkpoint(&SyncCheckpointRecord {
        account_id: acc_id.to_owned(),
        folder: "Junk".to_owned(),
        uid_validity: Some(9),
        highest_modseq: None,
        last_seen_uid: 120,
        updated_at: 1_700_000_200,
        initial_sync_completed: true,
        backfill_oldest_uid: Some(42),
        backfill_target_uid: Some(1),
    })
    .expect("upsert real Junk");

    let merged_states = svc
        .list_folder_sync_states(&ListFolderSyncStatesRequest {
            account_id: Some(acc_id.to_owned()),
        })
        .expect("merged states")
        .states;
    assert_eq!(merged_states.len(), 1);
    assert_eq!(merged_states[0].folder_role, FolderRole::Spam);
    assert!(merged_states[0].initial_sync_completed);
    assert!(merged_states[0].has_more_remote);
    assert_eq!(merged_states[0].backfill_oldest_uid, Some(42));

    // 3. When a real folder slice is persisted via apply_synced_folder_batch_with_role
    //    (even an empty custom SPECIAL-USE folder), "__absent__:spam" is purged atomically.
    svc.apply_synced_folder_batch_with_role(
        acc_id,
        false,
        &[],
        &SyncCheckpointRecord {
            account_id: acc_id.to_owned(),
            folder: "CustomJunkFolder".to_owned(),
            uid_validity: Some(10),
            highest_modseq: None,
            last_seen_uid: 0,
            updated_at: 1_700_000_300,
            initial_sync_completed: true,
            backfill_oldest_uid: None,
            backfill_target_uid: Some(0),
        },
        Some(FolderRole::Spam),
    )
    .expect("persist real folder slice");

    assert!(
        svc.get_sync_checkpoint(acc_id, "__absent__:spam")
            .expect("query sentinel")
            .is_none(),
        "real folder sync batch must purge __absent__:<role> in the same transaction"
    );
    assert!(
        svc.get_sync_checkpoint(acc_id, "CustomJunkFolder")
            .expect("query real")
            .is_some()
    );
}

#[test]
fn credential_masked_preview_copy_and_legacy_fallback_work() {
    assert_eq!(
        mask_secret_preview("sk-proj-1234567890abcd"),
        "sk-p••••abcd"
    );
    assert_eq!(mask_secret_preview("abcd1234"), "ab••••34");
    assert_eq!(mask_secret_preview("short"), "••••");
    assert_eq!(
        mask_secret_preview(r#"{"access_token":"secret"}"#),
        "OAuth ••••"
    );

    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("tuulik.db");
    let cred_path = dir.path().join("device-credentials.enc");
    let storage = Storage::open(&db_path).expect("open");
    let key_store = Arc::new(CountingKeyStore::new(0x5A));
    let cred_store =
        Arc::new(LazyCredentialStore::new(cred_path, "test-aad", key_store));
    let svc = TuulikService::new(
        storage,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .with_credential_store(cred_store);

    let saved = svc
        .save_credential(&SaveCredentialRequest {
            id: "openai-main".to_owned(),
            label: "OpenAI Main".to_owned(),
            kind: CredentialKind::AiApiKey,
            account_or_provider: "openai".to_owned(),
            secret: "sk-proj-9876543210xyzw".to_owned(),
        })
        .expect("save credential");
    assert_eq!(saved.masked_preview.as_deref(), Some("sk-p••••xyzw"));

    // Simulate a pre-V13 row with NULL masked_preview and verify list_credentials
    // populates it from the encrypted store without exposing plaintext.
    svc.execute_raw_sql_for_test(
        "UPDATE credential_metadata SET masked_preview = NULL WHERE id = 'openai-main';",
    )
    .expect("clear masked_preview");
    let listed = svc.list_credentials().expect("list credentials");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].masked_preview.as_deref(), Some("sk-p••••xyzw"));

    let (copied_secret, preview) = svc
        .get_credential_secret_for_copy("openai-main")
        .expect("get for copy")
        .expect("present");
    assert_eq!(copied_secret.expose(), "sk-proj-9876543210xyzw");
    assert_eq!(preview.as_deref(), Some("sk-p••••xyzw"));
}

#[test]
fn category_crud_allows_deleting_builtin_and_keeps_triage_fallback() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("tuulik.db");
    let storage = Storage::open(&db_path).expect("open");
    storage
        .insert_account(&NewAccount {
            id: "acc-cat".to_owned(),
            email: "cat@example.com".to_owned(),
            display_name: "Cat".to_owned(),
            provider_id: "gmail".to_owned(),
            auth_mode: AuthMode::AppPassword,
            credential_ref: "ref".to_owned(),
            imap_host: "imap.example.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.example.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: 100,
        })
        .expect("add account");
    storage
        .insert_message(&NewMessage {
            id: "msg-work-1".to_owned(),
            account_id: "acc-cat".to_owned(),
            remote_uid: 1,
            thread_id: "thr-1".to_owned(),
            from_name: None,
            from_email: "boss@example.com".to_owned(),
            from_domain: "example.com".to_owned(),
            subject: "Update".to_owned(),
            snippet: "Hi".to_owned(),
            body_text: "Hi".to_owned(),
            is_read: false,
            is_starred: false,
            category_id: "work".to_owned(),
            urgency: Urgency::Instant,
            triage_source: TriageSource::Fallback,
            received_at: 200,
        })
        .expect("insert msg");
    let svc = TuulikService::new(
        storage,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    );

    let created = svc
        .create_category(&CreateCategoryRequest {
            id: Some("custom_ops".to_owned()),
            name: "Ops".to_owned(),
            description_prompt: "Operations".to_owned(),
            default_urgency: Urgency::Instant,
            default_merge: Some(false),
            color_token: Some("emerald".to_owned()),
            sort_order: Some(5),
        })
        .expect("create category");
    assert_eq!(created.id, "custom_ops");

    let updated = svc
        .update_category(&UpdateCategoryRequest {
            category_id: "work".to_owned(),
            name: Some("Renamed Work".to_owned()),
            description_prompt: None,
            default_urgency: None,
            default_merge: None,
            color_token: None,
            sort_order: None,
        })
        .expect("update work");
    assert_eq!(updated.name, "Renamed Work");

    // Delete built-in "work" category and reassign to "custom_ops".
    let deleted = svc
        .delete_category(&DeleteCategoryRequest {
            category_id: "work".to_owned(),
            fallback_category_id: Some("custom_ops".to_owned()),
        })
        .expect("delete work");
    assert!(deleted.deleted);
    assert_eq!(deleted.reassigned_message_count, 1);
    assert_eq!(
        svc.get_message_detail("msg-work-1")
            .expect("detail")
            .category_id,
        "custom_ops"
    );

    // Triage persistence with missing categoryId falls back cleanly without "work".
    svc.apply_triage_result(&TriagePersistenceUpdate {
        message_id: "msg-work-1".to_owned(),
        account_id: "acc-cat".to_owned(),
        from_email: "boss@example.com".to_owned(),
        from_domain: "example.com".to_owned(),
        subject_fingerprint: "update".to_owned(),
        category_id: "nonexistent-cat".to_owned(),
        urgency: Urgency::Digest,
        merge_eligible: true,
        source: TriageSource::Fallback,
        rule_id: None,
        model_id: None,
        confidence: 0.0,
        ai_summary: None,
        extracted_otp: None,
        latency_ms: 1,
        prompt_tokens: 0,
        completion_tokens: 0,
        created_at: 300,
    })
    .expect("apply triage fallback without work");
}

#[test]
fn acp_config_roundtrip_and_otp_forwarding_guard() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("tuulik.db");
    let storage = Storage::open(&db_path).expect("open");
    let svc = TuulikService::new(
        storage,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    );

    let initial = svc.get_acp_config().expect("default acp config");
    assert!(!initial.enabled);
    assert_eq!(initial.agent_preset, AcpAgentPreset::Agy);
    assert_eq!(initial.model, None);
    assert_eq!(initial.permission_policy, AcpPermissionPolicy::DenyAll);
    assert!(!initial.allow_verification_codes);

    let mut cfg = initial;
    cfg.enabled = true;
    cfg.agent_preset = AcpAgentPreset::Claude;
    cfg.command = "claude-agent-acp".to_owned();
    cfg.args = vec!["--stdio".to_owned()];
    cfg.model = Some("claude-sonnet-4".to_owned());
    cfg.permission_policy = AcpPermissionPolicy::AllowReadOnly;
    cfg.system_prompt = "Summarize urgent emails".to_owned();
    cfg.forward_every_message_update = true;
    let saved = svc.save_acp_config(&cfg).expect("save acp config");
    assert!(saved.enabled);
    assert_eq!(saved.agent_preset, AcpAgentPreset::Claude);
    assert_eq!(saved.model.as_deref(), Some("claude-sonnet-4"));
    assert_eq!(saved.permission_policy, AcpPermissionPolicy::AllowReadOnly);

    let mut other_cfg = saved.clone();
    other_cfg.agent_preset = AcpAgentPreset::from_db("gemini").expect("other");
    other_cfg.command = String::new();
    other_cfg.permission_policy = AcpPermissionPolicy::AllowAll;
    let saved_other = svc.save_acp_config(&other_cfg).expect("save other acp");
    assert_eq!(saved_other.agent_preset.as_str(), "gemini");
    assert_eq!(saved_other.permission_policy, AcpPermissionPolicy::AllowAll);

    // Strict OTP guard: blocks verification category or extracted OTP when false.
    assert!(!should_forward_to_acp(
        &saved,
        "verification",
        false,
        true,
        false
    ));
    assert!(!should_forward_to_acp(&saved, "work", true, true, true));
    assert!(should_forward_to_acp(&saved, "work", false, true, false));

    let mut allow_otp = saved;
    allow_otp.allow_verification_codes = true;
    assert!(should_forward_to_acp(
        &allow_otp,
        "verification",
        true,
        true,
        false
    ));
}

#[test]
fn reauthorize_account_clears_auth_expired_and_batch_triage_filters_inbox() {
    use crate::ReauthorizeAccountRequest;
    use crate::domain::{ProviderRegion, SyncStatus};
    use crate::dto::{
        CreateAccountRequest, NewMessageRecord, ProviderDetectionDto,
    };
    use crate::storage::SyncCheckpointRecord;

    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("tuulik.db");
    let enc_path = dir.path().join(CREDENTIALS_FILE_NAME);
    let key_store = Arc::new(CountingKeyStore::new(0xB7));
    let cred_store = Arc::new(LazyCredentialStore::new(
        enc_path,
        "uid:501:reauth",
        key_store,
    ));

    let svc = TuulikService::new(
        Storage::open(&db_path).expect("storage"),
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .with_credential_store(cred_store);

    let detected = ProviderDetectionDto {
        provider_id: "gmail".to_owned(),
        display_name: "Gmail".to_owned(),
        region: ProviderRegion::Overseas,
        imap_host: "imap.gmail.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.gmail.com".to_owned(),
        smtp_port: 465,
        recommended_auth: AuthMode::Oauth2Pkce,
        supported_auth_modes: vec![AuthMode::Oauth2Pkce, AuthMode::AppPassword],
        oauth_supported: true,
        auth_help_url: Some("https://support.google.com/mail".to_owned()),
        oauth_help_url: Some(
            "https://myaccount.google.com/apppasswords".to_owned(),
        ),
        requires_rfc2971_id: false,
        max_concurrent_connections: 4,
        setup_hint: "Gmail OAuth".to_owned(),
    };

    let acc = svc
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "reauth@gmail.com".to_owned(),
                display_name: "Reauth User".to_owned(),
                provider_id: None,
                auth_mode: AuthMode::Oauth2Pkce,
                imap_host: None,
                imap_port: None,
                smtp_host: None,
                smtp_port: None,
                secret: "old-token-value".to_owned(),
            },
            &detected,
        )
        .expect("create account");

    // Simulate auth expiration from sync error.
    let safe_id = acc.id.replace('\'', "''");
    svc.execute_raw_sql_for_test(&format!(
        "UPDATE accounts SET sync_status = 'auth_expired', \
         last_error = 'invalid_grant' WHERE id = '{safe_id}'"
    ))
    .expect("mark auth_expired");

    let before = svc.list_accounts().expect("list accounts");
    assert_eq!(before[0].sync_status, SyncStatus::AuthExpired);
    assert!(before[0].last_error.is_some());

    let updated = svc
        .reauthorize_account(&ReauthorizeAccountRequest {
            account_id: acc.id.clone(),
            auth_mode: Some(AuthMode::AppPassword),
            secret: "new-app-password".to_owned(),
            imap_host: None,
            imap_port: None,
            smtp_host: None,
            smtp_port: None,
        })
        .expect("reauthorize account");
    assert_eq!(updated.sync_status, SyncStatus::Idle);
    assert!(updated.last_error.is_none());

    // Verify batch triage filtering: Fallback message included in default mode;
    // L2Llm-triaged message with positive confidence only when include_all=true.
    let fallback_msg = NewMessageRecord {
        id: "msg-batch-fallback".to_owned(),
        account_id: acc.id.clone(),
        remote_uid: 101,
        thread_id: "thr-101".to_owned(),
        rfc_message_id: None,
        reply_to_email: None,
        in_reply_to: None,
        references_header: None,
        from_name: Some("Notice".to_owned()),
        from_email: "notice@example.com".to_owned(),
        from_domain: "example.com".to_owned(),
        to_emails: vec!["reauth@gmail.com".to_owned()],
        cc_emails: Vec::new(),
        subject: "Fallback item".to_owned(),
        snippet: "needs classification".to_owned(),
        body_text: "needs classification".to_owned(),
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
        received_at: 1_700_000_200,
    };
    let llm_msg = NewMessageRecord {
        id: "msg-batch-llm".to_owned(),
        account_id: acc.id.clone(),
        remote_uid: 102,
        triage_source: TriageSource::L2Llm,
        received_at: 1_700_000_210,
        ..fallback_msg.clone()
    };
    svc.apply_synced_folder_batch(
        &acc.id,
        false,
        &[fallback_msg, llm_msg],
        &SyncCheckpointRecord {
            account_id: acc.id.clone(),
            folder: "INBOX".to_owned(),
            uid_validity: Some(1),
            highest_modseq: Some(1),
            last_seen_uid: 102,
            updated_at: 1_700_000_220,
            ..SyncCheckpointRecord::default()
        },
    )
    .expect("apply synced batch");
    svc.execute_raw_sql_for_test(
        "UPDATE messages SET triage_confidence = 0.92 WHERE id = 'msg-batch-llm'",
    )
    .expect("set confidence");

    let unclassified_only = svc
        .list_messages_for_batch_triage(Some(&acc.id), false, 50)
        .expect("list unclassified");
    assert_eq!(unclassified_only, vec!["msg-batch-fallback".to_owned()]);

    let all_inbox = svc
        .list_messages_for_batch_triage(Some(&acc.id), true, 50)
        .expect("list all inbox");
    assert_eq!(
        all_inbox,
        vec!["msg-batch-llm".to_owned(), "msg-batch-fallback".to_owned()]
    );
}

#[test]
fn update_account_edits_config_without_clearing_secret_and_rotates_optional_secret()
 {
    let dir = TempDir::new().expect("tempdir");
    let ks = Arc::new(CountingKeyStore::new(0x5A));
    let store = Arc::new(LazyCredentialStore::new(
        dir.path().join("creds.enc"),
        "edit-user",
        ks,
    ));
    let svc = TuulikService::new(
        Storage::open_in_memory().expect("db"),
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .with_credential_store(store);

    let created = svc
        .create_account_with_secret(
            &crate::CreateAccountRequest {
                email: "editme@163.com".to_owned(),
                display_name: "Initial Name".to_owned(),
                provider_id: Some("netease_163".to_owned()),
                auth_mode: AuthMode::AppPassword,
                secret: "initial-auth-code".to_owned(),
                imap_host: Some("imap.163.com".to_owned()),
                imap_port: Some(993),
                smtp_host: Some("smtp.163.com".to_owned()),
                smtp_port: Some(465),
            },
            &crate::ProviderDetectionDto {
                provider_id: "netease_163".to_owned(),
                display_name: "NetEase 163".to_owned(),
                region: crate::domain::ProviderRegion::Overseas,
                imap_host: "imap.163.com".to_owned(),
                imap_port: 993,
                smtp_host: "smtp.163.com".to_owned(),
                smtp_port: 465,
                max_concurrent_connections: 4,
                recommended_auth: AuthMode::AppPassword,
                supported_auth_modes: vec![AuthMode::AppPassword],
                oauth_supported: false,
                auth_help_url: None,
                oauth_help_url: None,
                requires_rfc2971_id: true,
                setup_hint: "163".to_owned(),
            },
        )
        .expect("create account");
    assert_eq!(created.imap_host.as_deref(), Some("imap.163.com"));

    // Edit display_name and smtp_port while leaving secret untouched (`None`).
    let updated = svc
        .update_account(&crate::UpdateAccountRequest {
            account_id: created.id.clone(),
            display_name: Some("Work 163".to_owned()),
            auth_mode: None,
            secret: None,
            imap_host: Some("imap2.163.com".to_owned()),
            imap_port: Some(1993),
            smtp_host: None,
            smtp_port: Some(587),
        })
        .expect("update account metadata");
    assert_eq!(updated.display_name, "Work 163");
    assert_eq!(updated.imap_host.as_deref(), Some("imap2.163.com"));
    assert_eq!(updated.imap_port, Some(1993));
    assert_eq!(updated.smtp_port, Some(587));
    assert_eq!(
        svc.get_account_secret(&created.id)
            .expect("secret")
            .expect("present")
            .expose(),
        "initial-auth-code"
    );

    // Optional secret rotation replaces credential when non-empty.
    let rotated = svc
        .update_account(&crate::UpdateAccountRequest {
            account_id: created.id.clone(),
            display_name: None,
            auth_mode: Some(AuthMode::BasicTls),
            secret: Some("rotated-auth-code".to_owned()),
            imap_host: None,
            imap_port: None,
            smtp_host: None,
            smtp_port: None,
        })
        .expect("rotate secret");
    assert_eq!(rotated.auth_mode, Some(AuthMode::BasicTls));
    assert_eq!(
        svc.get_account_secret(&created.id)
            .expect("secret")
            .expect("present")
            .expose(),
        "rotated-auth-code"
    );
}

#[test]
fn folder_unread_counts_and_keyset_batch_triage_scopes_work_without_cap() {
    use crate::BatchTriageScope;
    use crate::NewMessageRecord;

    let svc = TuulikService::new(
        Storage::open_in_memory().expect("db"),
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    );
    svc.add_account(&NewAccount {
        id: "acc-ks".to_owned(),
        email: "ks@example.com".to_owned(),
        display_name: "KS".to_owned(),
        provider_id: "gmail".to_owned(),
        auth_mode: AuthMode::AppPassword,
        credential_ref: "tuulik.mail:acc-ks".to_owned(),
        imap_host: "imap.gmail.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.gmail.com".to_owned(),
        smtp_port: 465,
        sync_status: SyncStatus::Idle,
        last_sync_at: None,
        created_at: 1_700_000_000,
    })
    .expect("add acc");

    for i in 0..5_i64 {
        svc.upsert_message_record(&NewMessageRecord {
            id: format!("m-ks-{i}"),
            account_id: "acc-ks".to_owned(),
            remote_uid: i + 1,
            thread_id: format!("thr-{i}"),
            rfc_message_id: None,
            reply_to_email: None,
            in_reply_to: None,
            references_header: None,
            from_name: None,
            from_email: "sender@example.com".to_owned(),
            from_domain: "example.com".to_owned(),
            to_emails: vec!["ks@example.com".to_owned()],
            cc_emails: Vec::new(),
            subject: format!("Subject {i}"),
            snippet: "body".to_owned(),
            body_text: "body".to_owned(),
            body_html: None,
            attachments: Vec::new(),
            list_id: None,
            list_unsubscribe: None,
            list_unsub_post: None,
            folder_role: Some(if i == 4 {
                FolderRole::Trash
            } else {
                FolderRole::Inbox
            }),
            remote_msg_id: None,
            body_truncated: false,
            category_id: "work".to_owned(),
            urgency: Urgency::Digest,
            triage_source: if i % 2 == 0 {
                TriageSource::Fallback
            } else {
                TriageSource::L2Llm
            },
            is_read: i == 1 || i == 2,
            is_starred: i == 0 || i == 2,
            received_at: 1_700_000_100 + i,
        })
        .expect("seed");
    }
    svc.execute_raw_sql_for_test(
        "UPDATE messages SET triage_confidence = 0.9 WHERE triage_source = 'l2_llm'",
    )
    .expect("confidence");

    let counts = svc.get_folder_counts(None).expect("folder counts");
    assert_eq!(counts.inbox_unread, 2);
    assert_eq!(counts.inbox_total, 4);
    assert_eq!(counts.starred_unread, 1);
    assert_eq!(counts.starred_total, 2);
    assert_eq!(counts.trash_unread, 1);
    assert_eq!(counts.trash_total, 1);

    assert_eq!(
        svc.count_messages_for_batch_triage(
            Some("acc-ks"),
            BatchTriageScope::Unread
        )
        .expect("count unread"),
        2
    );
    assert_eq!(
        svc.count_messages_for_batch_triage(
            Some("acc-ks"),
            BatchTriageScope::Unclassified
        )
        .expect("count unclassified"),
        2
    );
    assert_eq!(
        svc.count_messages_for_batch_triage(
            Some("acc-ks"),
            BatchTriageScope::All
        )
        .expect("count all"),
        4
    );

    // Verify Keyset pagination returns all 4 inbox rows across pages of size 2 without overlap.
    let p1 = svc
        .list_triage_snapshots_page(
            Some("acc-ks"),
            BatchTriageScope::All,
            None,
            2,
        )
        .expect("page 1");
    assert_eq!(p1.len(), 2);
    let cursor = p1.last().map(|m| (m.received_at, m.id.as_str()));
    let p2 = svc
        .list_triage_snapshots_page(
            Some("acc-ks"),
            BatchTriageScope::All,
            cursor,
            2,
        )
        .expect("page 2");
    assert_eq!(p2.len(), 2);
    let ids: Vec<String> = p1.into_iter().chain(p2).map(|m| m.id).collect();
    assert_eq!(
        ids,
        vec![
            "m-ks-3".to_owned(),
            "m-ks-2".to_owned(),
            "m-ks-1".to_owned(),
            "m-ks-0".to_owned(),
        ]
    );
}

#[test]
fn compose_drafts_crud_and_attachment_context_persist_across_reopen() {
    use crate::{ComposeAttachmentDto, SaveComposeDraftRequest};

    let svc = TuulikService::new(
        Storage::open_in_memory().expect("db"),
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    );
    svc.add_account(&NewAccount {
        id: "acc-draft".to_owned(),
        email: "draft@example.com".to_owned(),
        display_name: "Draft User".to_owned(),
        provider_id: "gmail".to_owned(),
        auth_mode: AuthMode::AppPassword,
        credential_ref: "tuulik.mail:acc-draft".to_owned(),
        imap_host: "imap.gmail.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.gmail.com".to_owned(),
        smtp_port: 465,
        sync_status: SyncStatus::Idle,
        last_sync_at: None,
        created_at: 1_700_000_000,
    })
    .expect("add acc");

    let saved = svc
        .save_compose_draft(&SaveComposeDraftRequest {
            id: None,
            account_id: "acc-draft".to_owned(),
            to: vec!["alice@example.com".to_owned()],
            cc: vec!["bob@example.com".to_owned()],
            bcc: vec!["hidden@example.com".to_owned()],
            subject: "Quarterly Deck".to_owned(),
            body_html: "<p>Hello <b>Team</b></p>".to_owned(),
            body_text: "Hello Team".to_owned(),
            attachments: vec![ComposeAttachmentDto {
                id: "att-draft-1".to_owned(),
                filename: "report.pdf".to_owned(),
                mime_type: "application/pdf".to_owned(),
                size_bytes: 5,
                data_base64: "SGVsbG8=".to_owned(),
            }],
        })
        .expect("save draft");
    assert!(saved.id.starts_with("draft-"));

    let updated = svc
        .save_compose_draft(&SaveComposeDraftRequest {
            id: Some(saved.id.clone()),
            account_id: "acc-draft".to_owned(),
            to: vec!["alice@example.com".to_owned()],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: "Quarterly Deck v2".to_owned(),
            body_html: "<p>Updated</p>".to_owned(),
            body_text: "Updated".to_owned(),
            attachments: Vec::new(),
        })
        .expect("update draft");
    assert_eq!(updated.id, saved.id);
    assert_eq!(updated.subject, "Quarterly Deck v2");

    let list = svc
        .list_compose_drafts(Some("acc-draft"))
        .expect("list drafts");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].subject, "Quarterly Deck v2");

    assert!(svc.delete_compose_draft(&saved.id).expect("delete draft"));
    assert!(svc.list_compose_drafts(None).expect("empty").is_empty());
}

#[test]
fn storage_has_user_data_and_export_consistent_copy_preserve_wal_frames() {
    let tmp = TempDir::new().expect("tempdir");
    let empty_db = tmp.path().join("empty.db");
    assert!(!Storage::has_user_data(&empty_db).expect("missing db is false"));

    {
        let _storage = Storage::open(&empty_db).expect("open empty db");
    }
    assert!(
        !Storage::has_user_data(&empty_db)
            .expect("seeded categories/rules only is false")
    );

    let active_db = tmp.path().join("active.db");
    let copied_db = tmp.path().join("copied.db");
    {
        let storage = Storage::open(&active_db).expect("open active db");
        let svc = TuulikService::new(
            storage,
            PlatformAdapters::headless_default(),
            BatchedApprovalPolicy::default(),
            ServiceRuntimeInfo::default(),
        );
        svc.add_account(&NewAccount {
            id: "acc-wal".to_owned(),
            email: "wal@example.com".to_owned(),
            display_name: "WAL User".to_owned(),
            provider_id: "gmail".to_owned(),
            auth_mode: AuthMode::AppPassword,
            credential_ref: "tuulik.mail:acc-wal".to_owned(),
            imap_host: "imap.gmail.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.gmail.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: 1_700_000_000,
        })
        .expect("add acc");
        // Intentionally keep `svc` (and live WAL) open while inspecting & exporting.
        assert!(
            Storage::has_user_data(&active_db)
                .expect("has user data with active WAL")
        );
        Storage::export_consistent_copy(&active_db, &copied_db)
            .expect("export consistent copy");
    }

    assert!(Storage::has_user_data(&copied_db).expect("copied has data"));
    let copied = Storage::open_read_only(&copied_db).expect("open copied");
    let copied_svc = TuulikService::new(
        copied,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    );
    let accounts = copied_svc.list_accounts().expect("list copied accounts");
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].email, "wal@example.com");

    #[cfg(unix)]
    {
        let symlink_path = tmp.path().join("link.db");
        std::os::unix::fs::symlink(&active_db, &symlink_path).expect("symlink");
        assert!(Storage::has_user_data(&symlink_path).is_err());
        assert!(
            Storage::export_consistent_copy(
                &symlink_path,
                &tmp.path().join("out.db")
            )
            .is_err()
        );
    }
}

#[test]
fn schema_v15_migration_preserves_legacy_data_and_allows_same_email_across_providers()
 {
    use crate::{
        CreateAccountRequest, FolderRole, LazyCredentialStore,
        MAIL_CREDENTIAL_SERVICE, ProviderDetectionDto, ProviderRegion,
        SaveComposeDraftRequest, SyncCheckpointRecord, UpdateAccountRequest,
    };
    use rusqlite::Connection;
    use std::sync::Arc;

    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("tuulik-v14-to-v15.db");
    let cred_path = dir.path().join("creds.enc");

    // 1. Seed existing account + messages + sync_checkpoints + compose_drafts,
    //    then downgrade `accounts` to V14 schema (`email TEXT NOT NULL UNIQUE`).
    {
        let mut storage = Storage::open(&db_path).expect("open fresh");
        storage
            .insert_account(&NewAccount {
                id: "acc-legacy-gmail".to_owned(),
                email: "user@gmail.com".to_owned(),
                display_name: "Personal Gmail".to_owned(),
                provider_id: "gmail".to_owned(),
                auth_mode: AuthMode::Oauth2Pkce,
                credential_ref: "tuulik.mail:acc-legacy-gmail".to_owned(),
                imap_host: "imap.gmail.com".to_owned(),
                imap_port: 993,
                smtp_host: "smtp.gmail.com".to_owned(),
                smtp_port: 465,
                sync_status: SyncStatus::Idle,
                last_sync_at: None,
                created_at: 1_700_000_000,
            })
            .expect("insert legacy gmail");

        storage
            .upsert_sync_checkpoint(&SyncCheckpointRecord {
                account_id: "acc-legacy-gmail".to_owned(),
                folder: "INBOX".to_owned(),
                uid_validity: Some(42),
                highest_modseq: Some(99),
                last_seen_uid: 120,
                updated_at: 1_700_000_100,
                initial_sync_completed: true,
                backfill_oldest_uid: Some(1),
                backfill_target_uid: Some(0),
            })
            .expect("insert checkpoint");

        storage
            .upsert_message_record(&crate::NewMessageRecord {
                id: "msg-legacy-1".to_owned(),
                account_id: "acc-legacy-gmail".to_owned(),
                remote_uid: 1,
                thread_id: "thr-legacy-1".to_owned(),
                rfc_message_id: Some("<legacy@gmail.com>".to_owned()),
                reply_to_email: None,
                in_reply_to: None,
                references_header: None,
                from_name: Some("Alice".to_owned()),
                from_email: "alice@example.com".to_owned(),
                from_domain: "example.com".to_owned(),
                to_emails: vec!["user@gmail.com".to_owned()],
                cc_emails: Vec::new(),
                subject: "Legacy message survives v15".to_owned(),
                snippet: "Body".to_owned(),
                body_text: "Body text".to_owned(),
                body_html: None,
                attachments: Vec::new(),
                list_id: None,
                list_unsubscribe: None,
                list_unsub_post: None,
                folder_role: Some(FolderRole::Inbox),
                remote_msg_id: None,
                body_truncated: false,
                category_id: "work".to_owned(),
                urgency: Urgency::Digest,
                triage_source: TriageSource::L0Rule,
                is_read: false,
                is_starred: false,
                received_at: 1_700_000_200,
            })
            .expect("insert legacy message");

        storage
            .save_compose_draft(
                &SaveComposeDraftRequest {
                    id: Some("draft-legacy-1".to_owned()),
                    account_id: "acc-legacy-gmail".to_owned(),
                    to: vec!["bob@example.com".to_owned()],
                    cc: Vec::new(),
                    bcc: Vec::new(),
                    subject: "Legacy draft".to_owned(),
                    body_html: "<p>Draft</p>".to_owned(),
                    body_text: "Draft".to_owned(),
                    attachments: Vec::new(),
                },
                1_700_000_300,
            )
            .expect("insert legacy draft");
        let _ = &mut storage;
    }

    {
        let conn = Connection::open(&db_path).expect("raw sqlite");
        conn.execute_batch(
            "PRAGMA foreign_keys = OFF;
             CREATE TABLE accounts_v14 (
                 id              TEXT PRIMARY KEY,
                 email           TEXT NOT NULL UNIQUE,
                 display_name    TEXT NOT NULL,
                 provider_id     TEXT NOT NULL,
                 auth_mode       TEXT NOT NULL,
                 credential_ref  TEXT NOT NULL,
                 imap_host       TEXT NOT NULL,
                 imap_port       INTEGER NOT NULL,
                 smtp_host       TEXT NOT NULL,
                 smtp_port       INTEGER NOT NULL,
                 max_concurrency INTEGER NOT NULL DEFAULT 2,
                 idle_renew_secs INTEGER NOT NULL DEFAULT 360,
                 sync_status     TEXT NOT NULL DEFAULT 'idle',
                 last_sync_at    TEXT,
                 last_error      TEXT,
                 created_at      INTEGER NOT NULL,
                 updated_at      INTEGER NOT NULL
             );
             INSERT INTO accounts_v14 SELECT
                 id, email, display_name, provider_id, auth_mode,
                 credential_ref, imap_host, imap_port, smtp_host, smtp_port,
                 max_concurrency, idle_renew_secs, sync_status, last_sync_at,
                 last_error, created_at, updated_at
             FROM accounts;
             DROP TABLE accounts;
             ALTER TABLE accounts_v14 RENAME TO accounts;
             DELETE FROM schema_migrations WHERE version >= 15;",
        )
        .expect("downgrade accounts table to v14");
    }

    // 2. Reopen via Storage::open_up_to_version to trigger V14 -> V17
    // migration without running v18's checkpoint clear.
    let migrated =
        Storage::open_up_to_version(&db_path, 17).expect("migrate v14 -> v17");
    assert_eq!(migrated.schema_version().expect("version"), 17);
    let fk_enabled: i64 = migrated
        .conn
        .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
        .expect("pragma foreign_keys");
    assert_eq!(fk_enabled, 1, "PRAGMA foreign_keys must be ON after v15");

    // Verify all legacy data survived untouched.
    let legacy_accounts = migrated.list_accounts().expect("list accounts");
    assert_eq!(legacy_accounts.len(), 1);
    assert_eq!(legacy_accounts[0].id, "acc-legacy-gmail");
    assert_eq!(legacy_accounts[0].email, "user@gmail.com");

    let cp = migrated
        .get_sync_checkpoint("acc-legacy-gmail", "INBOX")
        .expect("get checkpoint")
        .expect("checkpoint exists");
    assert_eq!(cp.last_seen_uid, 120);

    let msgs = migrated
        .list_messages(&crate::dto::ListMessagesRequest {
            account_id: Some("acc-legacy-gmail".to_owned()),
            ..crate::dto::ListMessagesRequest::default()
        })
        .expect("list messages");
    assert_eq!(msgs.items.len(), 1);
    assert_eq!(msgs.items[0].id, "msg-legacy-1");

    let drafts = migrated.list_compose_drafts(None).expect("list drafts");
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].id, "draft-legacy-1");

    // 3. Add Outlook account with the SAME email address via TuulikService.
    let key_store = Arc::new(CountingKeyStore::new(0x95));
    let cred_store = Arc::new(LazyCredentialStore::new(
        cred_path,
        "uid:501:test",
        key_store,
    ));
    let svc = TuulikService::new(
        migrated,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .with_credential_store(cred_store.clone());

    let outlook_detected = ProviderDetectionDto {
        provider_id: "outlook".to_owned(),
        display_name: "Outlook".to_owned(),
        region: ProviderRegion::Overseas,
        imap_host: "outlook.office365.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.office365.com".to_owned(),
        smtp_port: 587,
        recommended_auth: AuthMode::Oauth2Pkce,
        supported_auth_modes: vec![AuthMode::Oauth2Pkce, AuthMode::AppPassword],
        oauth_supported: true,
        auth_help_url: None,
        oauth_help_url: None,
        requires_rfc2971_id: false,
        max_concurrent_connections: 4,
        setup_hint: "Use Outlook OAuth".to_owned(),
    };
    let outlook_acc = svc
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "user@gmail.com".to_owned(),
                display_name: "MSA Outlook".to_owned(),
                provider_id: Some("outlook".to_owned()),
                auth_mode: AuthMode::Oauth2Pkce,
                imap_host: None,
                imap_port: None,
                smtp_host: None,
                smtp_port: None,
                secret: "outlook-oauth-bundle-secret".to_owned(),
            },
            &outlook_detected,
        )
        .expect("creating same email under outlook must succeed");
    assert_eq!(outlook_acc.email, "user@gmail.com");
    assert_eq!(outlook_acc.provider_id, "outlook");
    assert_eq!(svc.list_accounts().expect("list").len(), 2);

    // 4. True duplicate (same email + provider_id + imap_host, case-insensitive)
    //    must fail with Conflict and not store an orphan credential.
    let gmail_detected = ProviderDetectionDto {
        provider_id: "gmail".to_owned(),
        display_name: "Gmail".to_owned(),
        region: ProviderRegion::Overseas,
        imap_host: "imap.gmail.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.gmail.com".to_owned(),
        smtp_port: 465,
        recommended_auth: AuthMode::Oauth2Pkce,
        supported_auth_modes: vec![AuthMode::Oauth2Pkce, AuthMode::AppPassword],
        oauth_supported: true,
        auth_help_url: None,
        oauth_help_url: None,
        requires_rfc2971_id: false,
        max_concurrent_connections: 4,
        setup_hint: "Use Gmail OAuth".to_owned(),
    };
    let dup_err = svc
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "USER@GMAIL.COM".to_owned(),
                display_name: "Duplicate Gmail".to_owned(),
                provider_id: Some("GMAIL".to_owned()),
                auth_mode: AuthMode::Oauth2Pkce,
                imap_host: Some("IMAP.GMAIL.COM".to_owned()),
                imap_port: None,
                smtp_host: None,
                smtp_port: None,
                secret: "should-not-be-persisted".to_owned(),
            },
            &gmail_detected,
        )
        .expect_err("duplicate (email, provider_id, imap_host) must fail");
    assert!(
        matches!(dup_err, CoreError::Conflict(_)),
        "expected CoreError::Conflict, got {dup_err:?}"
    );
    assert_eq!(
        svc.list_credentials().expect("list creds").len(),
        1,
        "rejected duplicate must not leave orphan credential metadata"
    );

    // 5. Same email + same custom provider with distinct IMAP hosts works, and
    //    editing one to collide with the other returns Conflict.
    let custom_detected = ProviderDetectionDto {
        provider_id: "custom".to_owned(),
        display_name: "Custom".to_owned(),
        region: ProviderRegion::Custom,
        imap_host: "imap-old.domain.test".to_owned(),
        imap_port: 993,
        smtp_host: "smtp-old.domain.test".to_owned(),
        smtp_port: 465,
        recommended_auth: AuthMode::BasicTls,
        supported_auth_modes: vec![AuthMode::BasicTls],
        oauth_supported: false,
        auth_help_url: None,
        oauth_help_url: None,
        requires_rfc2971_id: false,
        max_concurrent_connections: 2,
        setup_hint: "Custom IMAP".to_owned(),
    };
    let custom_old = svc
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "migrate@domain.test".to_owned(),
                display_name: "Old Host".to_owned(),
                provider_id: Some("custom".to_owned()),
                auth_mode: AuthMode::BasicTls,
                imap_host: Some("imap-old.domain.test".to_owned()),
                imap_port: Some(993),
                smtp_host: Some("smtp-old.domain.test".to_owned()),
                smtp_port: Some(465),
                secret: "pass-old".to_owned(),
            },
            &custom_detected,
        )
        .expect("custom old host");
    let custom_new = svc
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "migrate@domain.test".to_owned(),
                display_name: "New Host".to_owned(),
                provider_id: Some("custom".to_owned()),
                auth_mode: AuthMode::BasicTls,
                imap_host: Some("imap-new.domain.test".to_owned()),
                imap_port: Some(993),
                smtp_host: Some("smtp-new.domain.test".to_owned()),
                smtp_port: Some(465),
                secret: "pass-new".to_owned(),
            },
            &custom_detected,
        )
        .expect("custom new host");

    let update_err = svc
        .update_account(&UpdateAccountRequest {
            account_id: custom_new.id,
            display_name: None,
            auth_mode: None,
            imap_host: Some(custom_old.imap_host.unwrap_or_default()),
            imap_port: None,
            smtp_host: None,
            smtp_port: None,
            secret: None,
        })
        .expect_err("updating imap_host to collide with sibling must fail");
    assert!(
        matches!(update_err, CoreError::Conflict(_)),
        "expected CoreError::Conflict on update collision, got {update_err:?}"
    );

    let _ = cred_store.get(MAIL_CREDENTIAL_SERVICE, &outlook_acc.id);
}

#[test]
fn oauth_provider_mismatch_rejected_on_create_reauthorize_and_update() {
    use crate::{
        CreateAccountRequest, LazyCredentialStore, MAIL_CREDENTIAL_SERVICE,
        ProviderDetectionDto, ProviderRegion, ReauthorizeAccountRequest,
        UpdateAccountRequest,
    };
    use std::sync::Arc;

    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("tuulik-oauth-guard.db");
    let cred_path = dir.path().join("creds.enc");
    let key_store = Arc::new(CountingKeyStore::new(0x42));
    let cred_store = Arc::new(LazyCredentialStore::new(
        cred_path,
        "uid:501:oauth-guard",
        key_store,
    ));
    let svc = TuulikService::new(
        Storage::open(&db_path).expect("open db"),
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .with_credential_store(cred_store.clone());

    let outlook_detected = ProviderDetectionDto {
        provider_id: "outlook".to_owned(),
        display_name: "Outlook".to_owned(),
        region: ProviderRegion::Overseas,
        imap_host: "outlook.office365.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.office365.com".to_owned(),
        smtp_port: 587,
        recommended_auth: AuthMode::Oauth2Pkce,
        supported_auth_modes: vec![AuthMode::Oauth2Pkce, AuthMode::AppPassword],
        oauth_supported: true,
        auth_help_url: None,
        oauth_help_url: None,
        requires_rfc2971_id: false,
        max_concurrent_connections: 4,
        setup_hint: "Outlook OAuth".to_owned(),
    };

    let gmail_bundle = serde_json::json!({
        "accessToken": "gmail-access",
        "refreshToken": "gmail-refresh",
        "expiresAtEpoch": 2_000_000_000_i64,
        "providerId": "gmail",
    })
    .to_string();
    let outlook_bundle = serde_json::json!({
        "accessToken": "outlook-access",
        "refreshToken": "outlook-refresh",
        "expiresAtEpoch": 2_000_000_000_i64,
        "providerId": "outlook",
    })
    .to_string();

    // 1. Reject creating an outlook account with a gmail OAuth token bundle.
    let create_err = svc
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "lijunsong2@gmail.com".to_owned(),
                display_name: "Outlook MSA".to_owned(),
                provider_id: Some("outlook".to_owned()),
                auth_mode: AuthMode::Oauth2Pkce,
                imap_host: None,
                imap_port: None,
                smtp_host: None,
                smtp_port: None,
                secret: gmail_bundle.clone(),
            },
            &outlook_detected,
        )
        .expect_err("gmail OAuth bundle must be rejected for outlook account");
    assert!(
        matches!(create_err, CoreError::InvalidInput(_)),
        "expected InvalidInput, got {create_err:?}"
    );
    assert!(svc.list_accounts().expect("list").is_empty());

    // 2. Creating with matching outlook OAuth bundle succeeds.
    let outlook_acc = svc
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "lijunsong2@gmail.com".to_owned(),
                display_name: "Outlook MSA".to_owned(),
                provider_id: Some("outlook".to_owned()),
                auth_mode: AuthMode::Oauth2Pkce,
                imap_host: None,
                imap_port: None,
                smtp_host: None,
                smtp_port: None,
                secret: outlook_bundle.clone(),
            },
            &outlook_detected,
        )
        .expect("matching outlook bundle succeeds");

    // 3. Reject reauthorize_account with mismatched gmail OAuth bundle and keep
    //    existing outlook secret untouched.
    let reauth_err = svc
        .reauthorize_account(&ReauthorizeAccountRequest {
            account_id: outlook_acc.id.clone(),
            auth_mode: Some(AuthMode::Oauth2Pkce),
            secret: gmail_bundle.clone(),
            imap_host: None,
            imap_port: None,
            smtp_host: None,
            smtp_port: None,
        })
        .expect_err("reauthorize with gmail bundle on outlook must fail");
    assert!(matches!(reauth_err, CoreError::InvalidInput(_)));
    let stored_after_reauth = cred_store
        .get(MAIL_CREDENTIAL_SERVICE, &outlook_acc.id)
        .expect("read cred")
        .expect("cred present");
    assert_eq!(stored_after_reauth.expose(), outlook_bundle);

    // 4. Reject update_account secret rotation with mismatched gmail bundle.
    let update_err = svc
        .update_account(&UpdateAccountRequest {
            account_id: outlook_acc.id.clone(),
            display_name: None,
            auth_mode: Some(AuthMode::Oauth2Pkce),
            imap_host: None,
            imap_port: None,
            smtp_host: None,
            smtp_port: None,
            secret: Some(gmail_bundle),
        })
        .expect_err("update with gmail bundle on outlook must fail");
    assert!(matches!(update_err, CoreError::InvalidInput(_)));
    let stored_after_update = cred_store
        .get(MAIL_CREDENTIAL_SERVICE, &outlook_acc.id)
        .expect("read cred")
        .expect("cred present");
    assert_eq!(stored_after_update.expose(), outlook_bundle);
}

#[test]
fn migration_v16_upgrades_untouched_categories_backfills_prompt_and_disables_legacy_auto_sender_rules()
 {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("v15.db");
    {
        let storage = Storage::open(&db_path).expect("open db");
        assert_eq!(storage.schema_version().expect("version"), 23);
    }

    // Downgrade DB to simulate V15 with old V1 category prompts, an active
    // distilled profile not yet in `ai_config`, and legacy L0 rules.
    {
        let conn = rusqlite::Connection::open(&db_path).expect("raw sqlite");
        conn.execute("DELETE FROM schema_migrations WHERE version >= 16", [])
            .expect("drop v16");
        conn.execute(
            "UPDATE categories SET description_prompt = ?1 WHERE id = 'collab'",
            rusqlite::params![
                "GitHub, Linear, Jira, issue and pull request notifications"
            ],
        )
        .expect("reset collab");
        conn.execute(
            "UPDATE categories SET description_prompt = ?1 WHERE id = 'promo'",
            rusqlite::params!["Custom user promo prompt"],
        )
        .expect("custom promo");
        conn.execute(
            "INSERT INTO user_profile_prompts (prompt_text, distill_run_id, is_active, token_count, created_at)
             VALUES ('- Prioritize security alerts', NULL, 1, 10, 1700000000)",
            [],
        )
        .expect("insert active profile");
        conn.execute(
            "UPDATE ai_config SET global_preference_prompt = '' WHERE id = 1",
            [],
        )
        .expect("clear ai_config prompt");
        conn.execute_batch(
            "INSERT INTO rules (id, match_type, match_value, account_scope, target_category_id, urgency_override, source, pinned, priority, hit_count, correction_count, enabled, created_at, updated_at)
             VALUES
               ('r-auto-dom', 'domain', 'github.com', NULL, 'collab', 'digest', 'daily_distill', 0, 90, 0, 0, 1, 1, 1),
               ('r-auto-noreply', 'sender', 'noreply@github.com', NULL, 'collab', 'digest', 'daily_distill', 0, 100, 0, 0, 1, 1, 1),
               ('r-user-sender', 'sender', 'noreply@github.com', NULL, 'work', 'instant', 'user_mark', 0, 200, 0, 0, 1, 1, 1),
               ('r-pinned-dom', 'domain', 'corp.example', NULL, 'work', 'instant', 'daily_distill', 1, 100, 0, 0, 1, 1, 1),
               ('r-list', 'listId', 'repo.github.com', NULL, 'collab', 'digest', 'daily_distill', 0, 95, 0, 0, 1, 1, 1);",
        )
        .expect("seed rules");
    }

    let migrated = Storage::open(&db_path).expect("migrate v15 -> v16");
    assert_eq!(migrated.schema_version().expect("version"), 23);

    let cats = migrated.list_categories_for_prompt().expect("cats");
    let collab = cats.iter().find(|c| c.id == "collab").expect("collab");
    assert!(
        collab
            .description_prompt
            .contains("exclude platform marketing")
    );
    let promo = cats.iter().find(|c| c.id == "promo").expect("promo");
    assert_eq!(promo.description_prompt, "Custom user promo prompt");

    let cfg = migrated.get_ai_config().expect("ai_config");
    assert_eq!(cfg.global_preference_prompt, "- Prioritize security alerts");

    let enabled = migrated.list_enabled_hard_rules().expect("rules");
    assert!(!enabled.iter().any(|r| r.id == "r-auto-dom"));
    assert!(!enabled.iter().any(|r| r.id == "r-auto-noreply"));
    assert!(enabled.iter().any(|r| r.id == "r-user-sender"));
    assert!(enabled.iter().any(|r| r.id == "r-pinned-dom"));
    assert!(enabled.iter().any(|r| r.id == "r-list"));
}

#[test]
fn update_user_profile_prompt_syncs_ai_config_and_save_ai_config_preserves_distilled_profile()
 {
    let mut storage = Storage::open_in_memory().expect("db");
    let now = 1_780_000_000_i64;

    // 1. Seed a monthly distilled profile + synced ai_config.
    let res = storage
        .update_user_profile_prompt("- 银行账单统一归入 finance", now)
        .expect("manual profile update");
    let active = res.active_profile.expect("active profile");
    assert!(active.source_run_id.is_none());
    assert_eq!(
        storage
            .get_ai_config()
            .expect("cfg")
            .global_preference_prompt,
        "- 银行账单统一归入 finance"
    );

    // 2. Simulate stale UI `AiEngineConfigDto` changing model WITHOUT touching
    //    `global_preference_prompt` (e.g. if UI held empty string from before):
    //    Wait — if `ai_config` already has the synced value and caller passes
    //    that same value while modifying model, active profile MUST stay intact.
    let mut cfg = storage.get_ai_config().expect("cfg");
    cfg.generative_slot.model = "gpt-4.1".to_owned();
    storage.save_ai_config(&cfg, now + 10).expect("save model");
    let after_model_save = storage
        .get_active_user_profile()
        .expect("get profile")
        .expect("profile still active");
    assert_eq!(after_model_save.version, active.version);
    assert_eq!(after_model_save.prompt_text, "- 银行账单统一归入 finance");
}

#[test]
fn ensure_triage_bodies_cleaned_caches_html_fallback_and_refreshes_on_version_mismatch()
 {
    let mut storage = Storage::open_in_memory().expect("db");
    storage
        .insert_account(&NewAccount {
            id: "acc-clean".to_owned(),
            email: "u@example.com".to_owned(),
            display_name: "U".to_owned(),
            provider_id: "gmail".to_owned(),
            auth_mode: AuthMode::Oauth2Pkce,
            credential_ref: "cred:clean".to_owned(),
            imap_host: "imap.gmail.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.gmail.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: 1_700_000_000,
        })
        .expect("acc");

    // 1. Eager ingest cache populates cleaned HTML fallback when body_text is empty.
    storage
        .upsert_message_record(&crate::NewMessageRecord {
            id: "msg-html-only".to_owned(),
            account_id: "acc-clean".to_owned(),
            remote_uid: 1,
            thread_id: "thr-1".to_owned(),
            rfc_message_id: None,
            reply_to_email: None,
            in_reply_to: None,
            references_header: None,
            from_name: None,
            from_email: "news@figma.com".to_owned(),
            from_domain: "figma.com".to_owned(),
            to_emails: vec!["u@example.com".to_owned()],
            cc_emails: Vec::new(),
            subject: "Terms update".to_owned(),
            snippet: String::new(),
            body_text: " ".to_owned(),
            body_html: Some(
                "<p>We updated our terms &amp; conditions.</p>".to_owned(),
            ),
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
            received_at: 1_700_000_001,
        })
        .expect("upsert html msg");

    let snap = storage
        .get_message_for_triage("msg-html-only")
        .expect("get")
        .expect("exists");
    assert_eq!(snap.clean_version, crate::CURRENT_TRIAGE_CLEAN_VERSION);
    assert_eq!(snap.cleaned_body, "We updated our terms & conditions.");

    // 2. Inject a stale version row with sentinel cached text; cache hit returns sentinel,
    //    whereas version mismatch triggers re-clean and persists fresh cache.
    storage
        .conn
        .execute(
            "UPDATE messages SET triage_body_clean = 'CACHED_OK' WHERE id = 'msg-html-only'",
            [],
        )
        .expect("set sentinel");
    let hit_map = storage
        .ensure_triage_bodies_cleaned(&["msg-html-only".to_owned()])
        .expect("hit");
    assert_eq!(
        hit_map.get("msg-html-only").map(String::as_str),
        Some("CACHED_OK")
    );

    storage
        .conn
        .execute(
            "UPDATE messages SET triage_clean_version = 0 WHERE id = 'msg-html-only'",
            [],
        )
        .expect("stale version");
    let refreshed = storage
        .ensure_triage_bodies_cleaned(&["msg-html-only".to_owned()])
        .expect("refresh");
    assert_eq!(
        refreshed.get("msg-html-only").map(String::as_str),
        Some("We updated our terms & conditions.")
    );
    let snap2 = storage
        .get_message_for_triage("msg-html-only")
        .expect("get2")
        .expect("exists");
    assert_eq!(snap2.clean_version, crate::CURRENT_TRIAGE_CLEAN_VERSION);
    assert_eq!(snap2.cleaned_body, "We updated our terms & conditions.");
}

#[test]
fn apply_triage_result_resolves_category_by_name_preferring_custom() {
    let mut storage = Storage::open_in_memory().expect("db");
    storage
        .insert_account(&NewAccount {
            id: "acc-cat".to_owned(),
            email: "u@example.com".to_owned(),
            display_name: "U".to_owned(),
            provider_id: "gmail".to_owned(),
            auth_mode: AuthMode::Oauth2Pkce,
            credential_ref: "cred:cat".to_owned(),
            imap_host: "imap.gmail.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.gmail.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: 1_700_000_000,
        })
        .expect("acc");
    storage
        .insert_message(&NewMessage {
            id: "msg-cat-1".to_owned(),
            account_id: "acc-cat".to_owned(),
            remote_uid: 1,
            thread_id: "thr-1".to_owned(),
            from_name: None,
            from_email: "notifications@github.com".to_owned(),
            from_domain: "github.com".to_owned(),
            subject: "CI failed".to_owned(),
            snippet: "Run failed".to_owned(),
            body_text: "Workflow failed".to_owned(),
            is_read: false,
            is_starred: false,
            category_id: "work".to_owned(),
            urgency: Urgency::Digest,
            triage_source: TriageSource::Fallback,
            received_at: 1_700_000_001,
        })
        .expect("msg");
    storage
        .upsert_category(&crate::NewCategory {
            id: "cat-gh-cicd".to_owned(),
            name: "github发布通知".to_owned(),
            description_prompt: "github cicd通知".to_owned(),
            default_urgency: Urgency::Digest,
            color_token: "sky".to_owned(),
            is_builtin: false,
            sort_order: 100,
        })
        .expect("custom cat");

    storage
        .apply_triage_result(&TriagePersistenceUpdate {
            message_id: "msg-cat-1".to_owned(),
            account_id: "acc-cat".to_owned(),
            from_email: "notifications@github.com".to_owned(),
            from_domain: "github.com".to_owned(),
            subject_fingerprint: "ci failed".to_owned(),
            category_id: "github发布通知".to_owned(),
            urgency: Urgency::Digest,
            merge_eligible: true,
            source: TriageSource::L2Llm,
            rule_id: None,
            model_id: Some("mimo".to_owned()),
            confidence: 0.92,
            ai_summary: None,
            extracted_otp: None,
            latency_ms: 120,
            prompt_tokens: 100,
            completion_tokens: 40,
            created_at: 1_700_000_010,
        })
        .expect("apply by name");

    let snap = storage
        .get_message_for_triage("msg-cat-1")
        .expect("get")
        .expect("exists");
    assert_eq!(snap.category_id, "cat-gh-cicd");
}

#[test]
fn migration_v18_clears_real_sync_checkpoints_once_preserving_absent_and_triage()
 {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("v17.db");
    {
        let storage = Storage::open(&db_path).expect("open db");
        assert_eq!(storage.schema_version().expect("version"), 23);
        storage
            .insert_account(&NewAccount {
                id: "acc-v18".to_owned(),
                email: "v18@example.com".to_owned(),
                display_name: "V18".to_owned(),
                provider_id: "custom".to_owned(),
                auth_mode: AuthMode::BasicTls,
                credential_ref: "mail/acc-v18".to_owned(),
                imap_host: "imap.example.com".to_owned(),
                imap_port: 993,
                smtp_host: "smtp.example.com".to_owned(),
                smtp_port: 465,
                sync_status: SyncStatus::Idle,
                last_sync_at: None,
                created_at: 1_700_000_000,
            })
            .expect("acc");
        storage
            .upsert_message_record(&crate::NewMessageRecord {
                id: "msg-v18-1".to_owned(),
                account_id: "acc-v18".to_owned(),
                remote_uid: 42,
                thread_id: "thr-v18".to_owned(),
                rfc_message_id: None,
                reply_to_email: None,
                in_reply_to: None,
                references_header: None,
                from_name: Some("Sender".to_owned()),
                from_email: "sender@example.com".to_owned(),
                from_domain: "example.com".to_owned(),
                to_emails: vec!["v18@example.com".to_owned()],
                cc_emails: Vec::new(),
                subject: "Old cached email".to_owned(),
                snippet: "Old".to_owned(),
                body_text: "Old".to_owned(),
                body_html: Some("<p>Old</p>".to_owned()),
                attachments: Vec::new(),
                list_id: None,
                list_unsubscribe: None,
                list_unsub_post: None,
                folder_role: Some(FolderRole::Inbox),
                remote_msg_id: None,
                body_truncated: false,
                category_id: "finance".to_owned(),
                urgency: Urgency::Instant,
                triage_source: TriageSource::UserMark,
                is_read: false,
                is_starred: true,
                received_at: 1_700_000_001,
            })
            .expect("msg");
        storage
            .upsert_sync_checkpoint(&SyncCheckpointRecord {
                account_id: "acc-v18".to_owned(),
                folder: "INBOX".to_owned(),
                uid_validity: Some(10),
                highest_modseq: Some(99),
                last_seen_uid: 42,
                updated_at: 1_700_000_002,
                initial_sync_completed: true,
                backfill_oldest_uid: Some(1),
                backfill_target_uid: Some(0),
            })
            .expect("inbox cp");
        storage
            .upsert_sync_checkpoint(&SyncCheckpointRecord {
                account_id: "acc-v18".to_owned(),
                folder: "__absent__:spam".to_owned(),
                uid_validity: None,
                highest_modseq: None,
                last_seen_uid: 0,
                updated_at: 1_700_000_003,
                initial_sync_completed: true,
                backfill_oldest_uid: None,
                backfill_target_uid: Some(0),
            })
            .expect("absent cp");
    }

    // Simulate pre-v18 DB by deleting migration row 18.
    {
        let conn = rusqlite::Connection::open(&db_path).expect("raw sqlite");
        conn.execute("DELETE FROM schema_migrations WHERE version >= 18", [])
            .expect("downgrade to v17");
    }

    // Upgrading v17 -> v18 clears real sync_checkpoints once, keeps __absent__:,
    // and preserves messages & triage decisions.
    {
        let upgraded = Storage::open(&db_path).expect("upgrade to v18");
        assert_eq!(upgraded.schema_version().expect("version"), 23);
        assert!(
            upgraded
                .get_sync_checkpoint("acc-v18", "INBOX")
                .expect("query inbox cp")
                .is_none(),
            "real sync checkpoint must be cleared once on v18 migration"
        );
        assert!(
            upgraded
                .get_sync_checkpoint("acc-v18", "__absent__:spam")
                .expect("query absent cp")
                .is_some(),
            "__absent__ sentinel must be preserved"
        );
        let detail = upgraded
            .get_message_detail("msg-v18-1")
            .expect("detail")
            .expect("msg exists");
        assert_eq!(detail.category_id, "finance");
        assert_eq!(detail.urgency, Urgency::Instant);
        assert!(detail.is_starred);

        // Record a fresh checkpoint after upgrade.
        upgraded
            .upsert_sync_checkpoint(&SyncCheckpointRecord {
                account_id: "acc-v18".to_owned(),
                folder: "INBOX".to_owned(),
                uid_validity: Some(10),
                highest_modseq: Some(100),
                last_seen_uid: 43,
                updated_at: 1_700_000_010,
                initial_sync_completed: true,
                backfill_oldest_uid: Some(1),
                backfill_target_uid: Some(0),
            })
            .expect("fresh cp");
    }

    // Reopening an already-v18 DB must NOT clear checkpoints again.
    let reopened = Storage::open(&db_path).expect("reopen v18");
    let cp = reopened
        .get_sync_checkpoint("acc-v18", "INBOX")
        .expect("query cp")
        .expect("checkpoint must remain intact after v18");
    assert_eq!(cp.last_seen_uid, 43);
}

#[test]
fn clear_sync_checkpoints_preserves_absent_sentinels_and_triage_metadata() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("clear-cp.db");
    let storage = Storage::open(&db_path).expect("open db");

    for (id, email) in [("acc-a", "a@example.com"), ("acc-b", "b@example.com")]
    {
        storage
            .insert_account(&NewAccount {
                id: id.to_owned(),
                email: email.to_owned(),
                display_name: id.to_owned(),
                provider_id: "custom".to_owned(),
                auth_mode: AuthMode::BasicTls,
                credential_ref: format!("mail/{id}"),
                imap_host: "imap.example.com".to_owned(),
                imap_port: 993,
                smtp_host: "smtp.example.com".to_owned(),
                smtp_port: 465,
                sync_status: SyncStatus::Idle,
                last_sync_at: None,
                created_at: 1_700_000_000,
            })
            .expect("insert account");
        storage
            .upsert_sync_checkpoint(&SyncCheckpointRecord {
                account_id: id.to_owned(),
                folder: "INBOX".to_owned(),
                uid_validity: Some(1),
                highest_modseq: Some(10),
                last_seen_uid: 50,
                updated_at: 1_700_000_001,
                initial_sync_completed: true,
                backfill_oldest_uid: Some(1),
                backfill_target_uid: Some(0),
            })
            .expect("inbox cp");
        storage
            .upsert_sync_checkpoint(&SyncCheckpointRecord {
                account_id: id.to_owned(),
                folder: "__absent__:spam".to_owned(),
                uid_validity: None,
                highest_modseq: None,
                last_seen_uid: 0,
                updated_at: 1_700_000_002,
                initial_sync_completed: true,
                backfill_oldest_uid: None,
                backfill_target_uid: Some(0),
            })
            .expect("absent cp");
    }

    storage
        .upsert_message_record(&crate::NewMessageRecord {
            id: "msg-keep".to_owned(),
            account_id: "acc-a".to_owned(),
            remote_uid: 50,
            thread_id: "thr-keep".to_owned(),
            rfc_message_id: None,
            reply_to_email: None,
            in_reply_to: None,
            references_header: None,
            from_name: None,
            from_email: "sender@example.com".to_owned(),
            from_domain: "example.com".to_owned(),
            to_emails: vec!["a@example.com".to_owned()],
            cc_emails: Vec::new(),
            subject: "Keep triage".to_owned(),
            snippet: "Body".to_owned(),
            body_text: "Body".to_owned(),
            body_html: Some("<p>Body</p>".to_owned()),
            attachments: Vec::new(),
            list_id: None,
            list_unsubscribe: None,
            list_unsub_post: None,
            folder_role: Some(FolderRole::Inbox),
            remote_msg_id: None,
            body_truncated: false,
            category_id: "finance".to_owned(),
            urgency: Urgency::Instant,
            triage_source: TriageSource::UserMark,
            is_read: false,
            is_starred: true,
            received_at: 1_700_000_003,
        })
        .expect("insert msg");

    let cleared_a = storage
        .clear_sync_checkpoints(Some("acc-a"))
        .expect("clear acc-a");
    assert_eq!(cleared_a, 1);
    assert!(
        storage
            .get_sync_checkpoint("acc-a", "INBOX")
            .expect("cp")
            .is_none()
    );
    assert!(
        storage
            .get_sync_checkpoint("acc-a", "__absent__:spam")
            .expect("absent")
            .is_some()
    );
    assert!(
        storage
            .get_sync_checkpoint("acc-b", "INBOX")
            .expect("acc-b intact")
            .is_some()
    );

    let cleared_all = storage.clear_sync_checkpoints(None).expect("clear all");
    assert_eq!(cleared_all, 1);
    assert!(
        storage
            .get_sync_checkpoint("acc-b", "INBOX")
            .expect("acc-b cleared")
            .is_none()
    );
    assert!(
        storage
            .get_sync_checkpoint("acc-b", "__absent__:spam")
            .expect("acc-b absent intact")
            .is_some()
    );

    let detail = storage
        .get_message_detail("msg-keep")
        .expect("detail")
        .expect("msg exists");
    assert_eq!(detail.category_id, "finance");
    assert!(detail.is_starred);
}

fn seed_reader_message(
    service: &TuulikService,
    account_id: &str,
    msg_id: &str,
    remote_uid: i64,
    body_text: &str,
    body_html: Option<&str>,
) {
    service
        .upsert_message_record(&crate::NewMessageRecord {
            id: msg_id.to_owned(),
            account_id: account_id.to_owned(),
            remote_uid,
            thread_id: format!("thr-{msg_id}"),
            rfc_message_id: Some(format!("<{msg_id}@example.com>")),
            reply_to_email: None,
            in_reply_to: None,
            references_header: None,
            from_name: Some("Tester".to_owned()),
            from_email: "sender@example.com".to_owned(),
            from_domain: "example.com".to_owned(),
            to_emails: vec!["me@example.com".to_owned()],
            cc_emails: Vec::new(),
            subject: "测试邮件".to_owned(),
            snippet: body_text.chars().take(60).collect(),
            body_text: body_text.to_owned(),
            body_html: body_html.map(str::to_owned),
            attachments: Vec::new(),
            list_id: None,
            list_unsubscribe: None,
            list_unsub_post: None,
            folder_role: Some(FolderRole::Inbox),
            remote_msg_id: None,
            body_truncated: false,
            category_id: "work".to_owned(),
            urgency: Urgency::Digest,
            triage_source: TriageSource::Fallback,
            is_read: false,
            is_starred: false,
            received_at: 1_796_400_000 + remote_uid,
        })
        .expect("seed reader message");
}

#[test]
fn tc_004_empty_shell_html_falls_back_to_plaintext_render() {
    let storage = Storage::open_in_memory().expect("in-memory db");
    let service = TuulikService::new(
        storage,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    );
    service
        .add_account(&NewAccount {
            id: "acc-tc004".to_owned(),
            email: "me@example.com".to_owned(),
            display_name: "Me".to_owned(),
            provider_id: "gmail".to_owned(),
            auth_mode: AuthMode::AppPassword,
            credential_ref: "tuulik.mail:acc-tc004".to_owned(),
            imap_host: "imap.gmail.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.gmail.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: 1_796_400_000,
        })
        .expect("create account");

    let expected_body = "你好，这是一封测试邮件，用于验证邮件发送功能。";
    let shell_cases = [
        ("msg-shell-p", "<p></p>"),
        ("msg-shell-nbsp", "<div><br>&nbsp;</div>"),
        (
            "msg-shell-style-zw",
            "<style>body { color: red; }</style><p>&#8203;</p>",
        ),
    ];

    for (idx, (msg_id, shell_html)) in shell_cases.into_iter().enumerate() {
        seed_reader_message(
            &service,
            "acc-tc004",
            msg_id,
            i64::try_from(idx + 1).expect("uid"),
            expected_body,
            Some(shell_html),
        );
        let rendered = service
            .render_message_html_with_options(msg_id, false, false)
            .expect("render shell message");
        assert!(
            rendered.is_plaintext,
            "{msg_id} with shell HTML `{shell_html}` must fall back to plaintext"
        );
        assert!(
            rendered.html.contains(expected_body),
            "{msg_id} must render body_text fallback"
        );
        let doc = crate::wrap_email_document_with_theme(
            &rendered.html,
            crate::EmailRenderTheme::Dark,
            rendered.is_plaintext,
        );
        assert!(doc.contains("background:#0d0f14;color:#e5e7eb"));
        assert!(!doc.contains("background:#ffffff;color:#171717"));
    }
}

#[test]
fn tc_005_image_only_html_stays_html_while_tracking_pixel_only_falls_back() {
    let storage = Storage::open_in_memory().expect("in-memory db");
    let service = TuulikService::new(
        storage,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    );
    service
        .add_account(&NewAccount {
            id: "acc-tc004".to_owned(),
            email: "me@example.com".to_owned(),
            display_name: "Me".to_owned(),
            provider_id: "gmail".to_owned(),
            auth_mode: AuthMode::AppPassword,
            credential_ref: "tuulik.mail:acc-tc004".to_owned(),
            imap_host: "imap.gmail.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.gmail.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: 1_796_400_000,
        })
        .expect("create account");

    seed_reader_message(
        &service,
        "acc-tc004",
        "msg-img-only",
        10,
        "",
        Some("<img src=\"https://cdn.example/banner.png\" alt=\"banner\">"),
    );
    let img_rendered = service
        .render_message_html_with_options("msg-img-only", false, false)
        .expect("render image-only html");
    assert!(!img_rendered.is_plaintext);
    assert!(img_rendered.has_remote_images);
    assert!(
        img_rendered
            .html
            .contains("data-tuulik-src=\"https://cdn.example/banner.png\"")
    );

    seed_reader_message(
        &service,
        "acc-tc004",
        "msg-pixel-only",
        11,
        "追踪像素剥离后的纯文本正文",
        Some(
            "<p><img width=\"1\" height=\"1\" src=\"https://track.example/p.gif\"></p>",
        ),
    );
    let pixel_rendered = service
        .render_message_html_with_options("msg-pixel-only", false, false)
        .expect("render tracking-pixel-only html");
    assert!(pixel_rendered.is_plaintext);
    assert!(pixel_rendered.html.contains("追踪像素剥离后的纯文本正文"));
}

#[test]
fn tc_006_mcp_send_email_rejects_shell_only_html_and_normalizes_shell_when_text_present()
 {
    let storage = Storage::open_in_memory().expect("in-memory db");
    let service = TuulikService::new(
        storage,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    );
    service
        .add_account(&NewAccount {
            id: "acc-tc006".to_owned(),
            email: "me@example.com".to_owned(),
            display_name: "Me".to_owned(),
            provider_id: "gmail".to_owned(),
            auth_mode: AuthMode::AppPassword,
            credential_ref: "tuulik.mail:acc-tc006".to_owned(),
            imap_host: "imap.gmail.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.gmail.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: 1_796_400_000,
        })
        .expect("add account");

    for shell_html in ["<p></p>", "<div>&nbsp;</div>"] {
        let direct_err = service
            .prepare_direct_confirmed_send_email(
                &crate::mcp::types::McpSendEmailRequest {
                    account_id: Some("acc-tc006".to_owned()),
                    to: vec!["alice@example.com".to_owned()],
                    cc: Vec::new(),
                    bcc: Vec::new(),
                    subject: "S".to_owned(),
                    body_text: Some(String::new()),
                    body_html: Some(shell_html.to_owned()),
                    reason: None,
                    urgent_interactive: None,
                },
            )
            .expect_err("direct confirmed send_email must reject shell HTML");
        assert!(matches!(direct_err, CoreError::InvalidInput(_)));

        let mcp_err = service
            .call_mcp_tool(
                McpAccessMode::ReadWrite,
                "send_email",
                serde_json::json!({
                    "to": ["alice@example.com"],
                    "subject": "S",
                    "bodyText": "",
                    "bodyHtml": shell_html
                }),
                false,
            )
            .expect_err("MCP enqueue must reject shell-only HTML");
        assert!(mcp_err.message.contains("bodyText or bodyHtml"));
    }

    let (prepared, _email) = service
        .prepare_direct_confirmed_send_email(
            &crate::mcp::types::McpSendEmailRequest {
                account_id: Some("acc-tc006".to_owned()),
                to: vec!["alice@example.com".to_owned()],
                cc: Vec::new(),
                bcc: Vec::new(),
                subject: "S".to_owned(),
                body_text: Some("Hello".to_owned()),
                body_html: Some("<p></p>".to_owned()),
                reason: None,
                urgent_interactive: None,
            },
        )
        .expect("text with shell HTML succeeds and normalizes");
    assert_eq!(prepared.body_html, "");
    assert_eq!(prepared.body_text, "Hello");
}

#[test]
fn tc_007_html_has_visible_content_boundary_cases() {
    for empty_case in [
        "",
        "   ",
        "<p></p>",
        "<div><br>&nbsp;</div>",
        "<!-- <img src=\"x\"> -->",
        "<style>img{background:url(<img>)}</style>",
        "<style/><img src=\"x\"></style>",
        "<svg><img src=\"x\"></svg>",
        "<template><img src=\"x\"></template>",
        "<img>",
        "<img alt=\"missing-src\">",
        "<imgx src=\"x\">",
        "<p>&#8203;&#xfeff;</p>",
        "<!-- <img src=\"x\">",
    ] {
        assert!(
            !crate::html_has_visible_content(empty_case),
            "expected false for `{empty_case}`"
        );
    }

    for visible_case in [
        "<p>hi</p>",
        "<IMG SRC=\"cid:1\">",
        "<img data-tuulik-src=\"https://cdn.example/a.png\">",
        "<div>你好</div>",
    ] {
        assert!(
            crate::html_has_visible_content(visible_case),
            "expected true for `{visible_case}`"
        );
    }
}
