//! Cross-platform 3-layer triage core primitives:
//! - [`otp`]: multilingual (Chinese + English) OTP / verification code
//!   heuristic precheck with strict false-positive rejection.
//! - [`l0_engine`]: `< 5ms` zero-token deterministic hard-rule matcher and
//!   subject fingerprinting.

pub mod l0_engine;
pub mod otp;

pub use self::l0_engine::{
    EnabledHardRule, L0EvalInput, L0RuleMatch, compute_subject_fingerprint,
    evaluate_l0_rules,
};
pub use self::otp::{
    HIGH_CONFIDENCE_OTP_THRESHOLD, OtpActionKind, OtpExtraction,
    extract_otp_heuristic,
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
    pub category_id: String,
    pub urgency: crate::domain::Urgency,
    pub triage_source: crate::domain::TriageSource,
    pub received_at: i64,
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

    use super::{
        EnabledHardRule, L0EvalInput, OtpActionKind,
        compute_subject_fingerprint, evaluate_l0_rules, extract_otp_heuristic,
    };
    use crate::domain::Urgency;
    use crate::dto_phase3::{HardRuleMatchType, HardRuleSource};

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
}
