//! Cross-platform 3-layer triage core primitives:
//! - [`otp`]: multilingual (Chinese + English) OTP / verification code
//!   heuristic precheck with strict false-positive rejection.
//! - [`l0_engine`]: `< 5ms` zero-token deterministic hard-rule matcher and
//!   subject fingerprinting.

pub mod dto;
pub mod l0_engine;
pub mod mark_service;
pub mod otp;
pub mod text_clean;

pub use self::dto::{
    BatchTriageScope, BatchTriageStatusDto, CancelBatchTriageResponseDto,
    CorrectionMemorySummaryDto, DeleteRuleRequest, DeleteRuleResponseDto,
    HardRuleMatchType, HardRuleSource, HardRuleSummaryDto,
    MarkMessageTriageRequest, MarkMessageTriageResponseDto,
    RulesListResponseDto, TriageAllMessagesRequest,
    TriageAllMessagesResponseDto, TriageMarkScope,
};
pub use self::l0_engine::{
    EnabledHardRule, L0EvalInput, L0RuleMatch, compute_subject_fingerprint,
    evaluate_l0_rules,
};
pub use self::otp::{
    HIGH_CONFIDENCE_OTP_THRESHOLD, OTP_DISPLAY_MASK, OtpActionKind,
    OtpExtraction, extract_otp_heuristic, mask_otp_in_html, redact_otp_in_text,
};
pub use self::text_clean::{
    CURRENT_TRIAGE_CLEAN_VERSION, MAX_CACHED_CLEAN_BODY_CHARS,
    clean_body_for_triage, clean_message_body_for_triage,
    strip_html_to_plain_text,
};

/// Persisted message fields loaded for triage pipeline evaluation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TriageMessageSnapshot {
    pub id: String,
    pub account_id: String,
    pub remote_uid: i64,
    pub from_email: String,
    pub from_domain: String,
    pub list_id: Option<String>,
    pub subject: String,
    pub body_text: String,
    pub cleaned_body: String,
    pub clean_version: i64,
    pub category_id: String,
    pub urgency: crate::domain::Urgency,
    pub triage_source: crate::domain::TriageSource,
    pub received_at: i64,
    pub account_email: Option<String>,
    pub reply_to_email: Option<String>,
    pub list_unsubscribe: Option<String>,
}

/// Structured triage result persisted atomically to `messages` and
/// `analysis_records`.
#[derive(Clone, Debug, PartialEq)]
pub struct TriagePersistenceUpdate {
    pub message_id: String,
    pub account_id: String,
    pub from_email: String,
    pub from_domain: String,
    pub subject_fingerprint: String,
    pub category_id: String,
    pub urgency: crate::domain::Urgency,
    pub merge_eligible: bool,
    pub source: crate::domain::TriageSource,
    pub rule_id: Option<String>,
    pub model_id: Option<String>,
    pub confidence: f64,
    pub ai_summary: Option<String>,
    pub extracted_otp: Option<String>,
    pub latency_ms: u32,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub created_at: i64,
}

/// Natural-language category prompt metadata loaded from `categories`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CategoryPromptRecord {
    pub id: String,
    pub name: String,
    pub description_prompt: String,
    pub default_urgency: crate::domain::Urgency,
    pub is_builtin: bool,
}

/// Active `correction_memory` record loaded for Top-K few-shot recall.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CorrectionMemoryRecord {
    pub id: String,
    pub from_domain: String,
    pub subject_fingerprint: String,
    pub prev_category_id: Option<String>,
    pub target_category_id: String,
    pub target_urgency: Option<crate::domain::Urgency>,
    pub user_reason: String,
    pub created_at: i64,
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::dto::{HardRuleMatchType, HardRuleSource};
    use super::{
        EnabledHardRule, L0EvalInput, OtpActionKind,
        compute_subject_fingerprint, evaluate_l0_rules, extract_otp_heuristic,
    };
    use crate::domain::Urgency;

    #[test]
    fn otp_extracts_chinese_and_english_codes_with_action_hints() {
        let zh = extract_otp_heuristic(
            "【风铃云】登录验证码",
            "您好，您正在登录风铃云，您的验证码：482910，5分钟内有效。",
            "noreply@tuulik.cn",
        )
        .expect("extract Chinese OTP");
        assert_eq!(zh.code, "482910");
        assert_eq!(zh.action, OtpActionKind::Login);
        assert!(zh.confidence >= 0.95);
        assert!(zh.action_hint.contains("一键复制验证码"));

        let en = extract_otp_heuristic(
            "Reset your password",
            "Use verification code 73910428 to complete password reset.",
            "security@github.com",
        )
        .expect("extract English OTP");
        assert_eq!(en.code, "73910428");
        assert_eq!(en.action, OtpActionKind::ResetPassword);
        assert!(en.confidence >= 0.95);

        let reg = extract_otp_heuristic(
            "Activate your account",
            "Your 4-digit activation code: 9182.",
            "auth@service.io",
        )
        .expect("extract 4-digit activation code");
        assert_eq!(reg.code, "9182");
        assert_eq!(reg.action, OtpActionKind::Register);
    }

    #[test]
    fn otp_rejects_years_phones_currency_orders_and_css_hex() {
        // Calendar years (2024–2030) in verification/security context.
        assert!(
            extract_otp_heuristic(
                "Security notice 2026",
                "Copyright © 2026 Tuulik Inc. Date: 2026-12-03. Verify your account via link.",
                "security@example.com",
            )
            .is_none()
        );

        // Phone numbers.
        assert!(
            extract_otp_heuristic(
                "账号安全提醒",
                "如非本人操作，请致电客服电话 400-800-1234 或 +86-13800138。",
                "alert@bank.cn",
            )
            .is_none()
        );

        // Currency amounts.
        assert!(
            extract_otp_heuristic(
                "Verify your payment receipt",
                "Amount paid: $2499.00 (¥18888元). Confirm your email if unrecognized.",
                "billing@shop.com",
            )
            .is_none()
        );

        // Order IDs & CSS hex colors.
        assert!(
            extract_otp_heuristic(
                "Verify your order shipment",
                "Order #847291 has shipped. <div style='color:#123456;width=1200'>订单号 991234</div>",
                "orders@store.com",
            )
            .is_none()
        );
    }

    #[test]
    fn l0_engine_matches_deterministically_under_5ms_by_specificity_and_priority()
     {
        let rules = vec![
            EnabledHardRule {
                id: "r-subject".to_owned(),
                match_type: HardRuleMatchType::SubjectKeyword,
                match_value: "invoice".to_owned(),
                account_scope: None,
                target_category_id: "order".to_owned(),
                target_urgency: Some(Urgency::Digest),
                category_default_urgency: Urgency::Digest,
                source: HardRuleSource::UserMark,
                pinned: false,
                priority: 500,
                hit_count: 0,
                created_at: 10,
            },
            EnabledHardRule {
                id: "r-domain".to_owned(),
                match_type: HardRuleMatchType::Domain,
                match_value: "stripe.com".to_owned(),
                account_scope: None,
                target_category_id: "finance".to_owned(),
                target_urgency: Some(Urgency::Digest),
                category_default_urgency: Urgency::Digest,
                source: HardRuleSource::DailyDistill,
                pinned: false,
                priority: 100,
                hit_count: 0,
                created_at: 20,
            },
            EnabledHardRule {
                id: "r-sender".to_owned(),
                match_type: HardRuleMatchType::Sender,
                match_value: "alerts@stripe.com".to_owned(),
                account_scope: None,
                target_category_id: "work".to_owned(),
                target_urgency: Some(Urgency::Instant),
                category_default_urgency: Urgency::Instant,
                source: HardRuleSource::UserMark,
                pinned: true,
                priority: 50,
                hit_count: 0,
                created_at: 30,
            },
        ];

        let started = Instant::now();
        let hit = evaluate_l0_rules(
            &rules,
            &L0EvalInput {
                account_id: "acc-1",
                from_email: "ALERTS@stripe.com",
                from_domain: "stripe.com",
                list_id: None,
                subject: "Monthly Invoice #4421",
            },
        )
        .expect("sender rule wins");
        assert!(
            started.elapsed().as_millis() < 5,
            "L0 rule evaluation must stay under 5ms"
        );
        assert_eq!(hit.rule_id, "r-sender");
        assert_eq!(hit.target_category_id, "work");
        assert_eq!(hit.urgency, Urgency::Instant);
        assert!(hit.pinned);

        // Non-sender from same domain falls through to domain rule.
        let dom_hit = evaluate_l0_rules(
            &rules,
            &L0EvalInput {
                account_id: "acc-1",
                from_email: "billing@mail.stripe.com",
                from_domain: "mail.stripe.com",
                list_id: None,
                subject: "Monthly Invoice #4422",
            },
        )
        .expect("domain rule wins over subject");
        assert_eq!(dom_hit.rule_id, "r-domain");
        assert_eq!(dom_hit.target_category_id, "finance");
    }

    #[test]
    fn subject_fingerprint_strips_prefixes_and_numbers_utf8_safely() {
        assert_eq!(
            compute_subject_fingerprint("Re: 回复：您的订单 20261203 已发货！"),
            "您的订单 # 已发货！"
        );
        assert_eq!(
            compute_subject_fingerprint("Fwd: Invoice #99812 for Q4"),
            "invoice ## for q#"
        );
    }

    #[test]
    fn mark_service_handles_all_four_scopes_multi_purpose_warning_and_delete_rule()
     {
        use super::dto::{MarkMessageTriageRequest, TriageMarkScope};
        use crate::domain::{AuthMode, SyncStatus, TriageSource};
        use crate::dto::{NewAccount, NewMessage};
        use crate::service::TuulikService;

        let service = TuulikService::new_in_memory().expect("svc");
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("time")
            .as_secs()
            .cast_signed();

        service
            .add_account(&NewAccount {
                id: "acc-mark".to_owned(),
                email: "user@example.com".to_owned(),
                display_name: "User".to_owned(),
                provider_id: "gmail".to_owned(),
                auth_mode: AuthMode::AppPassword,
                credential_ref: "tuulik.mail:acc-mark".to_owned(),
                imap_host: "imap.gmail.com".to_owned(),
                imap_port: 993,
                smtp_host: "smtp.gmail.com".to_owned(),
                smtp_port: 465,
                sync_status: SyncStatus::Idle,
                last_sync_at: None,
                created_at: now - 100,
            })
            .expect("acc");

        // Multi-purpose sender `noreply@cloud.com`: one verification email + one promo email.
        for (id, uid, from, domain, cat, subj) in [
            (
                "m-1",
                1,
                "noreply@cloud.com",
                "cloud.com",
                "verification",
                "Your OTP 482910",
            ),
            (
                "m-2",
                2,
                "noreply@cloud.com",
                "cloud.com",
                "work",
                "Cloud Summer Sale",
            ),
            (
                "m-3",
                3,
                "vip@partner.io",
                "partner.io",
                "newsletter",
                "Contract draft",
            ),
            (
                "m-4",
                4,
                "news@blog.dev",
                "blog.dev",
                "work",
                "Weekly roundup",
            ),
        ] {
            service
                .add_message(&NewMessage {
                    id: id.to_owned(),
                    account_id: "acc-mark".to_owned(),
                    remote_uid: uid,
                    thread_id: format!("thr-{uid}"),
                    from_name: None,
                    from_email: from.to_owned(),
                    from_domain: domain.to_owned(),
                    subject: subj.to_owned(),
                    snippet: "Body".to_owned(),
                    body_text: "Body".to_owned(),
                    category_id: cat.to_owned(),
                    urgency: Urgency::Digest,
                    triage_source: TriageSource::L2Llm,
                    is_read: false,
                    is_starred: false,
                    received_at: now - 60,
                })
                .expect("seed msg");
        }

        // 1. SingleMessage scope (urgency = None follows category default).
        let single = service
            .mark_message_triage(&MarkMessageTriageRequest {
                message_id: "m-3".to_owned(),
                category_id: "work".to_owned(),
                urgency: None,
                scope: TriageMarkScope::SingleMessage,
                user_note: None,
            })
            .expect("single mark");
        assert_eq!(single.category_id, "work");
        assert_eq!(single.urgency, None);
        assert!(single.created_rule_id.is_none());
        assert!(single.created_memory_id.is_none());
        assert!(single.multi_purpose_sender_warning.is_none());

        // 2. SenderRule on multi-purpose sender (`noreply@cloud.com`) returns Some(warning)
        //    and creates a pinned Silent rule when urgency == Some(Silent).
        let sender_res = service
            .mark_message_triage(&MarkMessageTriageRequest {
                message_id: "m-2".to_owned(),
                category_id: "promo".to_owned(),
                urgency: Some(Urgency::Silent),
                scope: TriageMarkScope::SenderRule,
                user_note: None,
            })
            .expect("sender mark");
        assert!(sender_res.multi_purpose_sender_warning.is_some());
        assert_eq!(sender_res.urgency, Some(Urgency::Silent));
        let sender_rule_id =
            sender_res.created_rule_id.expect("created sender rule");

        // 3. DomainRule on single-purpose sender (`blog.dev`) -> no warning.
        let domain_res = service
            .mark_message_triage(&MarkMessageTriageRequest {
                message_id: "m-4".to_owned(),
                category_id: "newsletter".to_owned(),
                urgency: Some(Urgency::Silent),
                scope: TriageMarkScope::DomainRule,
                user_note: None,
            })
            .expect("domain mark");
        assert!(domain_res.multi_purpose_sender_warning.is_none());
        assert!(domain_res.created_rule_id.is_some());

        // 4. SemanticMemory scope inserts into correction_memory with Option<String> userNote.
        let mem_res = service
            .mark_message_triage(&MarkMessageTriageRequest {
                message_id: "m-2".to_owned(),
                category_id: "promo".to_owned(),
                urgency: Some(Urgency::Silent),
                scope: TriageMarkScope::SemanticMemory,
                user_note: Some("Cloud sales are promotional".to_owned()),
            })
            .expect("semantic memory mark");
        assert!(mem_res.multi_purpose_sender_warning.is_none());
        let mem_id = mem_res.created_memory_id.expect("created memory");

        // 5. list_rules returns both hard rules and correction memories.
        let listed = service.list_rules().expect("list_rules");
        assert_eq!(listed.hard_rules.len(), 2);
        assert_eq!(listed.correction_memories.len(), 1);
        assert_eq!(listed.correction_memories[0].id, mem_id);
        assert_eq!(
            listed.correction_memories[0].user_note.as_deref(),
            Some("Cloud sales are promotional")
        );

        // 6. delete_rule removes the rule and writes an audit log.
        let before_audit = service.count_audit_logs().expect("audits");
        let del = service.delete_rule(&sender_rule_id).expect("delete rule");
        assert!(del.deleted);
        let del_again = service
            .delete_rule(&sender_rule_id)
            .expect("idempotent delete");
        assert!(!del_again.deleted);
        assert!(service.count_audit_logs().expect("audits") > before_audit);
        assert_eq!(
            service.list_rules().expect("after delete").hard_rules.len(),
            1
        );
    }

    #[test]
    fn remarking_same_sender_supersedes_old_rule_and_preserves_original_predicted_urgency()
     {
        use super::dto::{MarkMessageTriageRequest, TriageMarkScope};
        use crate::domain::{AuthMode, SyncStatus, TriageSource};
        use crate::dto::{
            AiEngineConfigDto, DecisionSlotConfigDto, GenerativeSlotConfigDto,
            GenerativeSlotProvider,
        };
        use crate::dto::{NewAccount, NewMessage};
        use crate::service::TuulikService;

        let service = TuulikService::new_in_memory().expect("svc");
        service
            .add_account(&NewAccount {
                id: "acc-remark".to_owned(),
                email: "user@example.com".to_owned(),
                display_name: "User".to_owned(),
                provider_id: "gmail".to_owned(),
                auth_mode: AuthMode::AppPassword,
                credential_ref: "tuulik.mail:acc-remark".to_owned(),
                imap_host: "imap.gmail.com".to_owned(),
                imap_port: 993,
                smtp_host: "smtp.gmail.com".to_owned(),
                smtp_port: 465,
                sync_status: SyncStatus::Idle,
                last_sync_at: None,
                created_at: 1_700_000_000,
            })
            .expect("acc");
        service
            .add_message(&NewMessage {
                id: "m-remark".to_owned(),
                account_id: "acc-remark".to_owned(),
                remote_uid: 1,
                thread_id: "thr-1".to_owned(),
                from_name: None,
                from_email: "alerts@vendor.io".to_owned(),
                from_domain: "vendor.io".to_owned(),
                subject: "Monthly invoice".to_owned(),
                snippet: "Body".to_owned(),
                body_text: "Body".to_owned(),
                category_id: "newsletter".to_owned(),
                urgency: Urgency::Silent,
                triage_source: TriageSource::L2Llm,
                is_read: false,
                is_starred: false,
                received_at: 1_700_000_100,
            })
            .expect("seed");

        // Mark #1: sender -> work (Instant)
        let first = service
            .mark_message_triage(&MarkMessageTriageRequest {
                message_id: "m-remark".to_owned(),
                category_id: "work".to_owned(),
                urgency: Some(Urgency::Instant),
                scope: TriageMarkScope::SenderRule,
                user_note: None,
            })
            .expect("first mark");
        let first_rule_id = first.created_rule_id.expect("first rule");

        // Backfilled analysis_records row must preserve the original urgency
        // (`silent`), not overwrite it with corrected urgency (`instant`).
        let (pred_urg, corr_urg): (String, Option<String>) = service
            .query_analysis_urgencies_for_test("m-remark")
            .expect("query analysis");
        assert_eq!(pred_urg, "silent");
        assert_eq!(corr_urg.as_deref(), Some("instant"));

        // Mark #2: re-mark same sender -> finance (Digest)
        let second = service
            .mark_message_triage(&MarkMessageTriageRequest {
                message_id: "m-remark".to_owned(),
                category_id: "finance".to_owned(),
                urgency: Some(Urgency::Digest),
                scope: TriageMarkScope::SenderRule,
                user_note: None,
            })
            .expect("second mark");
        let second_rule_id = second.created_rule_id.expect("second rule");
        assert_ne!(first_rule_id, second_rule_id);

        // L0 evaluation must now match the newer rule (`finance`).
        let hit = service
            .evaluate_and_record_l0_rule(&L0EvalInput {
                account_id: "acc-remark",
                from_email: "alerts@vendor.io",
                from_domain: "vendor.io",
                list_id: None,
                subject: "Next invoice",
            })
            .expect("eval")
            .expect("l0 hit");
        assert_eq!(hit.rule_id, second_rule_id);
        assert_eq!(hit.target_category_id, "finance");
        assert_eq!(hit.urgency, Urgency::Digest);

        // list_rules exposes only 1 active rule for that sender.
        let rules = service.list_rules().expect("list_rules");
        let matching: Vec<_> = rules
            .hard_rules
            .iter()
            .filter(|r| r.match_value == "alerts@vendor.io")
            .collect();
        assert_eq!(matching.len(), 1);
        assert_eq!(matching[0].id, second_rule_id);

        // Optional #3 validation hardening checks:
        for bad_http in [
            "http://user@localhost:11434",
            "http:///v1",
            "http://host?x=1",
        ] {
            let cfg = AiEngineConfigDto {
                decision_slot: DecisionSlotConfigDto::default(),
                generative_slot: GenerativeSlotConfigDto {
                    provider: GenerativeSlotProvider::Ollama,
                    endpoint: bad_http.to_owned(),
                    model: "qwen2.5:7b".to_owned(),
                    credential_id: None,
                    cli_preset: None,
                    cli_command: None,
                    cli_extra_args: Vec::new(),
                },
                global_preference_prompt: String::new(),
                otp_bypass_silent: true,
            };
            assert!(
                service.save_ai_config(&cfg).is_err(),
                "expected invalid http endpoint `{bad_http}` to fail validation"
            );
        }

        let bad_cli = AiEngineConfigDto {
            decision_slot: DecisionSlotConfigDto::default(),
            generative_slot: GenerativeSlotConfigDto {
                provider: GenerativeSlotProvider::AiCli,
                endpoint: String::new(),
                model: String::new(),
                credential_id: None,
                cli_preset: None,
                cli_command: None,
                cli_extra_args: Vec::new(),
            },
            global_preference_prompt: String::new(),
            otp_bypass_silent: true,
        };
        assert!(
            service.save_ai_config(&bad_cli).is_err(),
            "aiCli with neither cliPreset nor cliCommand must be rejected"
        );

        for forbidden_arg in ["--model", "-m", "--model=gpt-5", "-m=o4-mini"] {
            let cli_with_model_flag = AiEngineConfigDto {
                decision_slot: DecisionSlotConfigDto::default(),
                generative_slot: GenerativeSlotConfigDto {
                    provider: GenerativeSlotProvider::AiCli,
                    endpoint: String::new(),
                    model: String::new(),
                    credential_id: None,
                    cli_preset: Some(crate::CliPreset::Codex),
                    cli_command: Some("codex".to_owned()),
                    cli_extra_args: vec![forbidden_arg.to_owned()],
                },
                global_preference_prompt: String::new(),
                otp_bypass_silent: true,
            };
            assert!(
                crate::validate_ai_engine_config(&cli_with_model_flag).is_err(),
                "expected `{forbidden_arg}` in cliExtraArgs to be rejected"
            );
        }

        let valid_cli = AiEngineConfigDto {
            decision_slot: DecisionSlotConfigDto::default(),
            generative_slot: GenerativeSlotConfigDto {
                provider: GenerativeSlotProvider::AiCli,
                endpoint: String::new(),
                model: "o4-mini".to_owned(),
                credential_id: None,
                cli_preset: Some(crate::CliPreset::Codex),
                cli_command: Some("codex".to_owned()),
                cli_extra_args: vec!["--json".to_owned()],
            },
            global_preference_prompt: String::new(),
            otp_bypass_silent: true,
        };
        crate::validate_ai_engine_config(&valid_cli)
            .expect("non-model cliExtraArgs should pass");
    }
}
