//! 3-tier rule distillation engine (Daily tactical, Weekly strategic, Monthly
//! profile synthesis), safety valves, and atomic snapshot rollback (`JSO-389`).

pub mod daily;
pub mod dto;
pub mod monthly;
pub mod rollback;
pub mod weekly;

use std::collections::BTreeSet;

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::approval::BatchedApprovalPolicy;
use crate::domain::{
    ApprovalKind, ApprovalSource, ApprovalStatus, DistillationStatus,
    DistillationTier, RuleMatchType, RuleSource, TriageSource, Urgency,
};
use crate::error::CoreError;
use crate::service::format_unix_rfc3339;
use crate::storage::{Storage, parse_db_enum};
use crate::triage::{
    EnabledHardRule, HardRuleMatchType, HardRuleSource, L0EvalInput,
    evaluate_l0_rules,
};

pub use self::dto::{
    DistillationRunSummaryDto, ListDistillationRunsRequest,
    ListDistillationRunsResponseDto, RollbackDistillationRunRequest,
    RollbackDistillationRunResponseDto, RunDistillationRequest,
    UpdateUserProfilePromptRequest, UpdateUserProfilePromptResponseDto,
    UserProfilePromptDto,
};
pub use monthly::{
    MonthlyCategoryStat, MonthlyCorrectionNote, MonthlyDomainStat,
    MonthlyProfileContext, MonthlySubjectStat, MonthlySynthesizedProfile,
};

pub(crate) fn is_zh_locale(locale: Option<&str>) -> bool {
    locale
        .map(str::trim)
        .is_some_and(|l| l.to_ascii_lowercase().starts_with("zh"))
}

pub const SECONDS_PER_DAY: i64 = 86_400;
pub const DAILY_MIN_SAMPLES: usize = 3;
pub const DAILY_MIN_CONFIDENCE: f64 = 0.90;
pub const WEEKLY_FAILING_MIN_CORRECTIONS: u64 = 2;
pub const WEEKLY_FAILING_ERROR_RATE: f64 = 0.20;
pub const MAX_ACTIVE_CORRECTION_MEMORIES: usize = 50;
pub const MONTHLY_MIN_MESSAGES_GUARD: u64 = 30;
pub const MAX_USER_PROFILE_TOKENS: usize = 500;
pub const DORMANT_MIN_MESSAGES: usize = 5;
pub const DORMANT_MIN_UNOPENED_RATIO: f64 = 0.95;
pub const DORMANT_MIN_CLEAN_OR_IGNORE_RATIO: f64 = 0.50;
pub const MAX_MANUAL_USER_PROFILE_CHARS: usize = 4_000;

const PUBLIC_OR_PLATFORM_DOMAINS: &[&str] = &[
    // Personal webmail
    "gmail.com",
    "googlemail.com",
    "qq.com",
    "foxmail.com",
    "163.com",
    "126.com",
    "yeah.net",
    "outlook.com",
    "hotmail.com",
    "live.com",
    "msn.com",
    "icloud.com",
    "me.com",
    "mac.com",
    "yahoo.com",
    "sina.com",
    "sina.cn",
    "sohu.com",
    "139.com",
    "189.cn",
    "proton.me",
    "protonmail.com",
    "fastmail.com",
    "zoho.com",
    "aol.com",
    "yandex.com",
    // Major multi-purpose platforms
    "github.com",
    "gitlab.com",
    "linear.app",
    "atlassian.net",
    "atlassian.com",
    "notion.so",
    "slack.com",
    "feishu.cn",
    "larksuite.com",
    "dingtalk.com",
    "aliyun.com",
    "aliyuncs.com",
    "tencent.com",
    "tencentcloud.com",
    "aws.amazon.com",
    "amazon.com",
    "amazon.cn",
    "apple.com",
    "google.com",
    "microsoft.com",
    "stripe.com",
    "paypal.com",
    "alipay.com",
    "taobao.com",
    "tmall.com",
    "jd.com",
    "cloudflare.com",
    "vercel.com",
    "openai.com",
    "anthropic.com",
];

const MULTIPURPOSE_SENDER_PREFIXES: &[&str] = &[
    "noreply",
    "no-reply",
    "no_reply",
    "donotreply",
    "do-not-reply",
    "do_not_reply",
    "notifications",
    "notification",
    "notify",
    "service",
    "support",
    "info",
    "hello",
    "team",
    "mail",
    "mailer",
    "system",
    "admin",
    "notice",
    "notices",
    "account",
    "accounts",
    "robot",
    "bot",
    "postmaster",
    "message",
    "messages",
    "alert",
    "alerts",
    "news",
    "marketing",
    "newsletter",
    "contact",
    "help",
    "billing",
];

/// Returns `true` when `domain` (exact or subdomain) belongs to a public
/// webmail provider or major multi-purpose platform that sends diverse mail
/// types.
pub fn is_public_or_platform_domain(domain: &str) -> bool {
    let dom = domain.trim().trim_start_matches('.').to_ascii_lowercase();
    if dom.is_empty() {
        return false;
    }
    PUBLIC_OR_PLATFORM_DOMAINS
        .iter()
        .any(|&known| dom == known || dom.ends_with(&format!(".{known}")))
}

/// Returns `true` when `from_email` is a public/platform or automated sender.
///
/// Matches public/platform domains and generic local-parts (`noreply@`,
/// `notifications@`, `service@`, etc.) that frequently mix critical notices
/// with promotional or digest mail.
pub fn is_multipurpose_automated_sender(from_email: &str) -> bool {
    let trimmed = from_email.trim().to_ascii_lowercase();
    let Some((local_raw, domain)) = trimmed.split_once('@') else {
        return false;
    };
    if is_public_or_platform_domain(domain) {
        return true;
    }
    let local_base = local_raw.split('+').next().unwrap_or(local_raw);
    MULTIPURPOSE_SENDER_PREFIXES.iter().any(|&prefix| {
        local_base == prefix
            || local_base.starts_with(&format!("{prefix}-"))
            || local_base.starts_with(&format!("{prefix}_"))
            || local_base.starts_with(&format!("{prefix}."))
    })
}

/// Pre-mutation state of an existing `rules` row captured before distillation
/// modifies or disables it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleStateSnapshot {
    pub id: String,
    pub enabled: bool,
    pub priority: i32,
    pub target_category_id: String,
    pub urgency_override: Option<String>,
    pub pinned: bool,
    pub updated_at: i64,
}

/// Complete rollback snapshot serialized to `distillation_runs.rollback_json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DistillationRollbackSnapshot {
    #[serde(default)]
    pub created_rule_ids: Vec<String>,
    #[serde(default)]
    pub modified_rules: Vec<RuleStateSnapshot>,
    #[serde(default)]
    pub compacted_memory_ids: Vec<String>,
    #[serde(default)]
    pub modified_memory_weights: Vec<(String, f64)>,
    #[serde(default)]
    pub previous_active_profile_version: Option<u32>,
    #[serde(default)]
    pub created_profile_version: Option<u32>,
    #[serde(default)]
    pub queued_approval_ids: Vec<String>,
}

/// Structured proposal payload stored in `approval_queue.payload_json` and
/// `distillation_proposals.payload_json` so `resolve_approval_batch` can apply
/// approved proposals cleanly.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DistillationApprovalPayload {
    pub proposal_type: String,
    pub distillation_proposal_id: String,
    pub run_id: String,
    #[serde(default)]
    pub match_type: Option<RuleMatchType>,
    #[serde(default)]
    pub match_value: Option<String>,
    #[serde(default)]
    pub account_scope: Option<String>,
    #[serde(default)]
    pub target_category_id: Option<String>,
    #[serde(default)]
    pub target_urgency: Option<Urgency>,
    #[serde(default)]
    pub rule_id: Option<String>,
    #[serde(default)]
    pub sender_email: Option<String>,
    #[serde(default)]
    pub message_id: Option<String>,
    #[serde(default)]
    pub sample_message_ids: Vec<String>,
}

/// Normalized `analysis_records` row loaded for distillation scans.
#[derive(Clone, Debug)]
pub(crate) struct LedgerAnalysisRow {
    pub message_id: String,
    pub from_email: String,
    pub from_domain: String,
    pub list_id: Option<String>,
    pub subject_fingerprint: String,
    pub source: TriageSource,
    pub rule_id: Option<String>,
    pub effective_category: String,
    pub predicted_urgency: Urgency,
    pub effective_urgency: Urgency,
    pub confidence: f64,
    pub was_corrected: bool,
    pub opened_at: Option<i64>,
    pub cleaned_at: Option<i64>,
    pub has_clean_behavior: bool,
    pub has_list_unsubscribe: bool,
    pub created_at: i64,
}

/// Conservative CJK + Latin token estimator matching
/// `tuulik-ai::prompt_builder::estimate_tokens` so `token_count <= 500` holds
/// everywhere without cross-crate cycles.
pub fn estimate_text_tokens(text: &str) -> usize {
    if text.is_empty() {
        return 0;
    }
    let mut ascii_bytes = 0_usize;
    let mut non_ascii_tokens = 0_usize;
    for ch in text.chars() {
        if ch.is_ascii() {
            ascii_bytes += 1;
        } else {
            non_ascii_tokens += 2;
        }
    }
    non_ascii_tokens + ascii_bytes.div_ceil(4)
}

/// Truncate `text` safely on a UTF-8 char boundary so that
/// `estimate_text_tokens(result) <= max_tokens`.
pub fn truncate_text_to_tokens(text: &str, max_tokens: usize) -> String {
    if max_tokens == 0 || text.is_empty() {
        return String::new();
    }
    if estimate_text_tokens(text) <= max_tokens {
        return text.to_owned();
    }
    let mut ascii_bytes = 0_usize;
    let mut non_ascii_tokens = 0_usize;
    let mut end_byte = 0_usize;
    for (idx, ch) in text.char_indices() {
        let next_ascii = ascii_bytes + usize::from(ch.is_ascii());
        let next_non_ascii =
            non_ascii_tokens + if ch.is_ascii() { 0 } else { 2 };
        let next_tokens = next_non_ascii + next_ascii.div_ceil(4);
        if next_tokens > max_tokens {
            break;
        }
        ascii_bytes = next_ascii;
        non_ascii_tokens = next_non_ascii;
        end_byte = idx + ch.len_utf8();
    }
    text[..end_byte].trim_end().to_owned()
}

/// Safety valve detecting high-risk urgency transitions.
///
/// Flags any promotion to `Instant`, any downgrade away from `Instant` such as
/// `Instant -> Silent`, silencing a non-silent default category, or downgrading
/// `verification`.
pub fn is_high_risk_rule_change(
    target_category_id: &str,
    target_urgency: Urgency,
    category_default_urgency: Urgency,
    historical_urgencies: &[Urgency],
    existing_rule_urgency: Option<Urgency>,
) -> bool {
    if target_urgency == Urgency::Instant {
        return true;
    }
    if existing_rule_urgency == Some(Urgency::Instant)
        && target_urgency != Urgency::Instant
    {
        return true;
    }
    if historical_urgencies.contains(&Urgency::Instant)
        && target_urgency != Urgency::Instant
    {
        return true;
    }
    if target_urgency == Urgency::Silent
        && category_default_urgency != Urgency::Silent
    {
        return true;
    }
    if target_category_id == "verification"
        && target_urgency != Urgency::Instant
    {
        return true;
    }
    false
}

impl Storage {
    /// Execute one distillation pass (`daily` | `weekly` | `monthly`) and
    /// persist run summary, rollback snapshot, rules/proposals, and audit logs.
    pub fn run_distillation(
        &mut self,
        tier: DistillationTier,
        approval_policy: &BatchedApprovalPolicy,
        current_hhmm: &str,
        now_secs: i64,
    ) -> Result<DistillationRunSummaryDto, CoreError> {
        self.run_distillation_with_options(
            tier,
            approval_policy,
            current_hhmm,
            now_secs,
            None,
            None,
        )
    }

    /// Execute one distillation pass with explicit UI locale formatting and an
    /// optional L2-synthesized monthly user profile prompt.
    pub fn run_distillation_with_options(
        &mut self,
        tier: DistillationTier,
        approval_policy: &BatchedApprovalPolicy,
        current_hhmm: &str,
        now_secs: i64,
        locale: Option<&str>,
        synthesized_profile: Option<&MonthlySynthesizedProfile>,
    ) -> Result<DistillationRunSummaryDto, CoreError> {
        match tier {
            DistillationTier::Daily => self.run_daily_distillation(
                approval_policy,
                current_hhmm,
                now_secs,
                locale,
            ),
            DistillationTier::Weekly => self.run_weekly_distillation(
                approval_policy,
                current_hhmm,
                now_secs,
                locale,
            ),
            DistillationTier::Monthly => self.run_monthly_distillation(
                approval_policy,
                current_hhmm,
                now_secs,
                locale,
                synthesized_profile,
            ),
        }
    }

    /// List recent distillation runs newest-first alongside the currently
    /// active `user_profile_prompts` entry (`list_distillation_runs`).
    pub fn list_distillation_runs(
        &self,
        limit: u32,
    ) -> Result<ListDistillationRunsResponseDto, CoreError> {
        let bounded = i64::from(limit.clamp(1, 200));
        let mut stmt = self.conn.prepare(
            "SELECT
                id, tier, status, records_analyzed, rules_created,
                rules_disabled, proposals_queued, rollback_json,
                rolled_back_at, summary, started_at
             FROM distillation_runs
             ORDER BY started_at DESC, rowid DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![bounded], |row| {
            let tier_raw: String = row.get(1)?;
            let status_raw: String = row.get(2)?;
            let analyzed: i64 = row.get(3)?;
            let created: i64 = row.get(4)?;
            let disabled: i64 = row.get(5)?;
            let queued: i64 = row.get(6)?;
            let rollback_json: Option<String> = row.get(7)?;
            let rolled_back_at: Option<String> = row.get(8)?;
            let summary: String = row.get(9)?;
            let started_at: i64 = row.get(10)?;

            let rollback_available = rolled_back_at.is_none()
                && rollback_json
                    .as_deref()
                    .is_some_and(|raw| !raw.trim().is_empty());

            Ok(DistillationRunSummaryDto {
                id: row.get(0)?,
                tier: parse_db_enum(1, &tier_raw, DistillationTier::from_db)?,
                status: parse_db_enum(
                    2,
                    &status_raw,
                    DistillationStatus::from_db,
                )?,
                records_analyzed: analyzed.max(0) as u64,
                rules_created: created.max(0) as u32,
                rules_disabled: disabled.max(0) as u32,
                proposals_queued: queued.max(0) as u32,
                rollback_available,
                rolled_back_at,
                summary,
                created_at: format_unix_rfc3339(started_at),
            })
        })?;
        let runs = rows.collect::<Result<Vec<_>, _>>()?;
        let active_profile = self.get_active_user_profile()?;
        Ok(ListDistillationRunsResponseDto {
            runs,
            active_profile,
        })
    }

    /// Return the currently active `user_profile_prompts` version, if any.
    pub fn get_active_user_profile(
        &self,
    ) -> Result<Option<UserProfilePromptDto>, CoreError> {
        get_active_user_profile_on_conn(&self.conn)
    }

    /// Manually update (or clear) the active user preference profile prompt,
    /// inserting a new versioned row (`distill_run_id = NULL`), synchronizing
    /// `ai_config.global_preference_prompt`, and recording an audit log entry.
    pub fn update_user_profile_prompt(
        &mut self,
        prompt_text: &str,
        now_secs: i64,
    ) -> Result<UpdateUserProfilePromptResponseDto, CoreError> {
        if prompt_text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        {
            return Err(CoreError::InvalidInput(
                "promptText must not contain forbidden control characters"
                    .to_owned(),
            ));
        }
        let trimmed = prompt_text.trim();
        if trimmed.chars().count() > MAX_MANUAL_USER_PROFILE_CHARS {
            return Err(CoreError::InvalidInput(format!(
                "promptText exceeds {MAX_MANUAL_USER_PROFILE_CHARS} characters"
            )));
        }

        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE user_profile_prompts SET is_active = 0 WHERE is_active = 1",
            [],
        )?;

        let mut new_version: Option<u32> = None;
        let mut token_count = 0_usize;
        if !trimmed.is_empty() {
            token_count = estimate_text_tokens(trimmed);
            tx.execute(
                "INSERT INTO user_profile_prompts (
                    prompt_text, distill_run_id, is_active, token_count,
                    created_at
                 ) VALUES (?1, NULL, 1, ?2, ?3)",
                params![
                    trimmed,
                    i64::try_from(token_count).unwrap_or(i64::MAX),
                    now_secs,
                ],
            )?;
            new_version = Some(
                u32::try_from(tx.last_insert_rowid().max(1))
                    .unwrap_or(u32::MAX),
            );
        }

        tx.execute(
            "UPDATE ai_config
             SET global_preference_prompt = ?1, updated_at = ?2
             WHERE id = 1",
            params![trimmed, now_secs],
        )?;

        let audit_id = Uuid::new_v4().to_string();
        let detail_json = serde_json::json!({
            "version": new_version,
            "tokenCount": token_count,
            "cleared": trimmed.is_empty(),
        })
        .to_string();
        tx.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
             ) VALUES (?1, 'gui_user', 'distill.update_profile', 1, 0, ?2, ?3)",
            params![audit_id, detail_json, now_secs],
        )?;

        let active_profile = get_active_user_profile_on_conn(&tx)?;
        tx.commit()?;
        Ok(UpdateUserProfilePromptResponseDto { active_profile })
    }
}

pub(crate) fn get_active_user_profile_on_conn(
    conn: &rusqlite::Connection,
) -> Result<Option<UserProfilePromptDto>, CoreError> {
    conn.query_row(
        "SELECT version, prompt_text, token_count, distill_run_id, created_at
         FROM user_profile_prompts
         WHERE is_active = 1
         ORDER BY version DESC
         LIMIT 1",
        [],
        |row| {
            let version_i64: i64 = row.get(0)?;
            let prompt_text: String = row.get(1)?;
            let stored_tokens: i64 = row.get(2)?;
            let created_at: i64 = row.get(4)?;
            let computed_tokens = if stored_tokens > 0 {
                stored_tokens as u32
            } else {
                estimate_text_tokens(&prompt_text) as u32
            };
            let version = version_i64.max(1) as u32;
            Ok(UserProfilePromptDto {
                id: format!("profile-v{version}"),
                version,
                prompt_text,
                token_count: computed_tokens,
                source_run_id: row.get(3)?,
                created_at: format_unix_rfc3339(created_at),
            })
        },
    )
    .optional()
    .map_err(CoreError::from)
}

pub(crate) fn load_analysis_rows_in_window(
    conn: &rusqlite::Connection,
    window_start: i64,
    window_end: i64,
) -> Result<Vec<LedgerAnalysisRow>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT
            ar.message_id,
            ar.from_email,
            ar.from_domain,
            ar.list_id,
            ar.subject_fingerprint,
            ar.source,
            ar.rule_id,
            ar.predicted_category,
            ar.predicted_urgency,
            ar.confidence,
            ar.was_corrected,
            ar.corrected_category,
            ar.corrected_urgency,
            COALESCE(ar.opened_at, m.opened_at),
            COALESCE(ar.cleaned_at, m.cleaned_at),
            EXISTS (
                SELECT 1 FROM message_behaviors mb
                WHERE mb.message_id = ar.message_id
                  AND mb.action IN ('archived', 'trashed', 'deleted', 'ignored')
            ),
            CASE
                WHEN m.list_unsubscribe IS NOT NULL
                     AND TRIM(m.list_unsubscribe) != ''
                THEN 1 ELSE 0
            END,
            ar.created_at
         FROM analysis_records ar
         LEFT JOIN messages m ON m.id = ar.message_id
         WHERE ar.created_at >= ?1 AND ar.created_at <= ?2
         ORDER BY ar.created_at ASC, ar.id ASC",
    )?;
    let rows = stmt.query_map(params![window_start, window_end], |row| {
        let src_raw: String = row.get(5)?;
        let pred_cat: String = row.get(7)?;
        let pred_urg_raw: String = row.get(8)?;
        let was_corr: i64 = row.get(10)?;
        let corr_cat: Option<String> = row.get(11)?;
        let corr_urg_raw: Option<String> = row.get(12)?;
        let has_clean_beh: i64 = row.get(15)?;
        let has_list_unsub: i64 = row.get(16)?;

        let predicted_urgency =
            parse_db_enum(8, &pred_urg_raw, Urgency::from_db)?;
        let effective_urgency = corr_urg_raw
            .as_deref()
            .filter(|s| !s.is_empty())
            .and_then(Urgency::from_db)
            .unwrap_or(predicted_urgency);
        let effective_category = corr_cat
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(pred_cat);

        Ok(LedgerAnalysisRow {
            message_id: row.get(0)?,
            from_email: row.get(1)?,
            from_domain: row.get(2)?,
            list_id: row.get(3)?,
            subject_fingerprint: row.get(4)?,
            source: parse_db_enum(5, &src_raw, TriageSource::from_db)?,
            rule_id: row.get(6)?,
            effective_category,
            predicted_urgency,
            effective_urgency,
            confidence: row.get(9)?,
            was_corrected: was_corr != 0,
            opened_at: row.get(13)?,
            cleaned_at: row.get(14)?,
            has_clean_behavior: has_clean_beh != 0,
            has_list_unsubscribe: has_list_unsub != 0,
            created_at: row.get(17)?,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
}

pub(crate) fn load_enabled_rules_tx(
    tx: &rusqlite::Transaction<'_>,
) -> Result<Vec<EnabledHardRule>, CoreError> {
    let mut stmt = tx.prepare(
        "SELECT
            r.id, r.match_type, r.match_value, r.account_scope,
            r.target_category_id, r.urgency_override, c.default_urgency,
            r.source, r.pinned, r.priority, r.hit_count, r.created_at
         FROM rules r
         INNER JOIN categories c ON c.id = r.target_category_id
         WHERE r.enabled = 1
         ORDER BY r.priority DESC, r.pinned DESC, r.created_at ASC, r.id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        let mt_raw: String = row.get(1)?;
        let urg_raw: Option<String> = row.get(5)?;
        let cat_urg_raw: String = row.get(6)?;
        let src_raw: String = row.get(7)?;
        let pinned_int: i64 = row.get(8)?;
        let hit_i64: i64 = row.get(10)?;

        let Some(match_type) = HardRuleMatchType::from_db(&mt_raw) else {
            return Ok(None);
        };
        let target_urgency = urg_raw
            .as_deref()
            .filter(|s| !s.is_empty())
            .and_then(Urgency::from_db);
        let category_default_urgency =
            parse_db_enum(6, &cat_urg_raw, Urgency::from_db)?;
        let source = HardRuleSource::from_db(&src_raw)
            .unwrap_or(HardRuleSource::UserMark);

        Ok(Some(EnabledHardRule {
            id: row.get(0)?,
            match_type,
            match_value: row.get(2)?,
            account_scope: row.get(3)?,
            target_category_id: row.get(4)?,
            target_urgency,
            category_default_urgency,
            source,
            pinned: pinned_int != 0,
            priority: row.get(9)?,
            hit_count: hit_i64.max(0) as u64,
            created_at: row.get(11)?,
        }))
    })?;
    let mut out = Vec::new();
    for item in rows {
        if let Some(rule) = item? {
            out.push(rule);
        }
    }
    Ok(out)
}

pub(crate) fn category_default_urgency_tx(
    tx: &rusqlite::Transaction<'_>,
    category_id: &str,
) -> Result<Option<Urgency>, CoreError> {
    let raw: Option<String> = tx
        .query_row(
            "SELECT default_urgency FROM categories WHERE id = ?1",
            params![category_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(raw.as_deref().and_then(Urgency::from_db))
}

pub(crate) fn is_multipurpose_in_30d_tx(
    tx: &rusqlite::Transaction<'_>,
    match_type: RuleMatchType,
    match_value_lower: &str,
    since_30d: i64,
    now_secs: i64,
) -> Result<bool, CoreError> {
    let mut cats = BTreeSet::new();
    match match_type {
        RuleMatchType::Sender => {
            let mut s1 = tx.prepare(
                "SELECT DISTINCT COALESCE(corrected_category, predicted_category)
                 FROM analysis_records
                 WHERE created_at >= ?1 AND created_at <= ?2
                   AND LOWER(from_email) = ?3",
            )?;
            for row in s1.query_map(
                params![since_30d, now_secs, match_value_lower],
                |r| r.get::<_, String>(0),
            )? {
                cats.insert(row?);
            }
            let mut s2 = tx.prepare(
                "SELECT DISTINCT category_id
                 FROM messages
                 WHERE LOWER(from_email) = ?1
                   AND received_at >= ?2
                   AND is_deleted_local = 0",
            )?;
            for row in s2
                .query_map(params![match_value_lower, since_30d], |r| {
                    r.get::<_, String>(0)
                })?
            {
                cats.insert(row?);
            }
        }
        RuleMatchType::Domain => {
            let mut s1 = tx.prepare(
                "SELECT DISTINCT COALESCE(corrected_category, predicted_category)
                 FROM analysis_records
                 WHERE created_at >= ?1 AND created_at <= ?2
                   AND LOWER(from_domain) = ?3",
            )?;
            for row in s1.query_map(
                params![since_30d, now_secs, match_value_lower],
                |r| r.get::<_, String>(0),
            )? {
                cats.insert(row?);
            }
            let mut s2 = tx.prepare(
                "SELECT DISTINCT category_id
                 FROM messages
                 WHERE LOWER(from_domain) = ?1
                   AND received_at >= ?2
                   AND is_deleted_local = 0",
            )?;
            for row in s2
                .query_map(params![match_value_lower, since_30d], |r| {
                    r.get::<_, String>(0)
                })?
            {
                cats.insert(row?);
            }
        }
        RuleMatchType::ListId => {
            let mut s1 = tx.prepare(
                "SELECT DISTINCT COALESCE(corrected_category, predicted_category)
                 FROM analysis_records
                 WHERE created_at >= ?1 AND created_at <= ?2
                   AND LOWER(COALESCE(list_id, '')) = ?3",
            )?;
            for row in s1.query_map(
                params![since_30d, now_secs, match_value_lower],
                |r| r.get::<_, String>(0),
            )? {
                cats.insert(row?);
            }
            let mut s2 = tx.prepare(
                "SELECT DISTINCT category_id
                 FROM messages
                 WHERE LOWER(COALESCE(list_id, '')) = ?1
                   AND received_at >= ?2
                   AND is_deleted_local = 0",
            )?;
            for row in s2
                .query_map(params![match_value_lower, since_30d], |r| {
                    r.get::<_, String>(0)
                })?
            {
                cats.insert(row?);
            }
        }
        RuleMatchType::SubjectPattern | RuleMatchType::SubjectKeyword => {
            let mut s1 = tx.prepare(
                "SELECT DISTINCT COALESCE(corrected_category, predicted_category)
                 FROM analysis_records
                 WHERE created_at >= ?1 AND created_at <= ?2
                   AND LOWER(subject_fingerprint) = ?3",
            )?;
            for row in s1.query_map(
                params![since_30d, now_secs, match_value_lower],
                |r| r.get::<_, String>(0),
            )? {
                cats.insert(row?);
            }
        }
        RuleMatchType::Header => {}
    }
    Ok(cats.len() >= 2)
}

pub(crate) fn has_enabled_matching_rule(
    rules: &[EnabledHardRule],
    match_type: RuleMatchType,
    match_value_lower: &str,
    from_email: Option<&str>,
    from_domain: Option<&str>,
    list_id: Option<&str>,
    subject: Option<&str>,
) -> bool {
    let exact = rules.iter().any(|r| {
        let same_type = matches!(
            (r.match_type, match_type),
            (HardRuleMatchType::Sender, RuleMatchType::Sender)
                | (HardRuleMatchType::Domain, RuleMatchType::Domain)
                | (HardRuleMatchType::ListId, RuleMatchType::ListId)
                | (
                    HardRuleMatchType::SubjectKeyword,
                    RuleMatchType::SubjectPattern
                        | RuleMatchType::SubjectKeyword
                )
        );
        same_type
            && r.match_value.trim().eq_ignore_ascii_case(match_value_lower)
    });
    if exact {
        return true;
    }
    evaluate_l0_rules(
        rules,
        &L0EvalInput {
            account_id: "",
            from_email: from_email.unwrap_or(""),
            from_domain: from_domain.unwrap_or(""),
            list_id,
            subject: subject.unwrap_or(""),
        },
    )
    .is_some()
}

pub(crate) struct NewDistilledRuleSpec<'a> {
    pub match_type: RuleMatchType,
    pub match_value: &'a str,
    pub account_scope: Option<&'a str>,
    pub target_category_id: &'a str,
    pub urgency_override: Urgency,
    pub source: RuleSource,
    pub priority: i32,
    pub run_id: &'a str,
    pub now_secs: i64,
}

pub(crate) struct DistillApprovalSpec<'a> {
    pub approval_policy: &'a BatchedApprovalPolicy,
    pub current_hhmm: &'a str,
    pub now_secs: i64,
    pub kind: ApprovalKind,
    pub title: &'a str,
    pub affected_count: u32,
    pub tier: DistillationTier,
    pub action_type: &'a str,
    pub summary: &'a str,
}

pub(crate) struct DistillProposalSpec<'a> {
    pub run_id: &'a str,
    pub tier: DistillationTier,
    pub action_type: &'a str,
    pub summary: &'a str,
    pub payload_json: &'a str,
    pub status: &'a str,
    pub now_secs: i64,
}

pub(crate) fn insert_distilled_rule_tx(
    tx: &rusqlite::Transaction<'_>,
    spec: &NewDistilledRuleSpec<'_>,
) -> Result<String, CoreError> {
    let rule_id = format!("rule-{}", Uuid::new_v4());
    tx.execute(
        "INSERT INTO rules (
            id, match_type, match_value, account_scope, target_category_id,
            urgency_override, source, pinned, priority, hit_count,
            correction_count, enabled, distill_run_id, created_at, updated_at
         ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, 0, 0, 1, ?9, ?10, ?10
         )",
        params![
            rule_id,
            spec.match_type.as_str(),
            spec.match_value,
            spec.account_scope,
            spec.target_category_id,
            spec.urgency_override.as_str(),
            spec.source.as_str(),
            spec.priority,
            spec.run_id,
            spec.now_secs,
        ],
    )?;
    Ok(rule_id)
}

pub(crate) fn enqueue_distill_approval_tx(
    tx: &rusqlite::Transaction<'_>,
    spec: &DistillApprovalSpec<'_>,
    payload: &mut DistillationApprovalPayload,
) -> Result<String, CoreError> {
    let existing_pending: Option<i64> = tx
        .query_row(
            "SELECT 1
             FROM approval_queue
             WHERE status = ?1 AND kind = ?2 AND title = ?3
             LIMIT 1",
            params![
                ApprovalStatus::PendingBatchReview.as_str(),
                spec.kind.as_str(),
                spec.title,
            ],
            |r| r.get(0),
        )
        .optional()?;
    if existing_pending.is_some() {
        return Ok(String::new());
    }

    // 30-day cooldown after a user explicitly rejects the same `add_l0`
    // proposal so declined sender/domain rules do not nag daily.
    if spec.action_type == "add_l0" {
        let cooldown_cutoff =
            spec.now_secs.saturating_sub(30 * SECONDS_PER_DAY);
        let mut rejected_stmt = tx.prepare(
            "SELECT resolved_at, created_at
             FROM approval_queue
             WHERE status = ?1 AND kind = ?2 AND title = ?3
             ORDER BY created_at DESC
             LIMIT 5",
        )?;
        let rejected_rows = rejected_stmt.query_map(
            params![
                ApprovalStatus::Rejected.as_str(),
                spec.kind.as_str(),
                spec.title,
            ],
            |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?)),
        )?;
        for row in rejected_rows {
            let (resolved_at, created_at) = row?;
            let ts_opt = resolved_at
                .as_deref()
                .or(Some(created_at.as_str()))
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.timestamp());
            if ts_opt.is_some_and(|ts| ts >= cooldown_cutoff) {
                return Ok(String::new());
            }
        }
    }

    let approval_id = format!("prop-{}", Uuid::new_v4());
    let prop_id = format!("dprop-{}", Uuid::new_v4());
    payload.distillation_proposal_id.clone_from(&prop_id);
    let payload_json = serde_json::to_string(payload)?;
    let scheduled_window =
        spec.approval_policy.next_window_label(spec.current_hhmm);
    let expires_epoch = spec
        .now_secs
        .max(crate::service::unix_now_secs())
        .saturating_add(
            i64::try_from(
                crate::storage::get_approval_policy_on_conn(tx)?
                    .proposal_ttl_secs,
            )
            .unwrap_or(i64::MAX),
        );
    let created_rfc = format_unix_rfc3339(spec.now_secs);

    tx.execute(
        "INSERT INTO approval_queue (
            id, kind, title, affected_count, source, payload_json, status,
            urgent_interactive, created_at, scheduled_window, expires_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?9, ?10)",
        params![
            approval_id,
            spec.kind.as_str(),
            spec.title,
            i64::from(spec.affected_count),
            ApprovalSource::DaemonDistill.as_str(),
            payload_json,
            ApprovalStatus::PendingBatchReview.as_str(),
            created_rfc,
            scheduled_window,
            expires_epoch,
        ],
    )?;

    tx.execute(
        "INSERT INTO distillation_proposals (
            id, run_id, tier, action_type, summary, payload_json, rollback_json,
            status, approval_id, created_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, 'pending', ?7, ?8)",
        params![
            prop_id,
            payload.run_id,
            spec.tier.as_str(),
            spec.action_type,
            spec.summary,
            payload_json,
            approval_id,
            spec.now_secs,
        ],
    )?;

    Ok(approval_id)
}

pub(crate) fn insert_distill_proposal_tx(
    tx: &rusqlite::Transaction<'_>,
    spec: &DistillProposalSpec<'_>,
) -> Result<String, CoreError> {
    let prop_id = format!("dprop-{}", Uuid::new_v4());
    tx.execute(
        "INSERT INTO distillation_proposals (
            id, run_id, tier, action_type, summary, payload_json, rollback_json,
            status, approval_id, created_at, resolved_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, ?7, NULL, ?8, ?8)",
        params![
            prop_id,
            spec.run_id,
            spec.tier.as_str(),
            spec.action_type,
            spec.summary,
            spec.payload_json,
            spec.status,
            spec.now_secs,
        ],
    )?;
    Ok(prop_id)
}

pub(crate) fn insert_running_run_tx(
    tx: &rusqlite::Transaction<'_>,
    run_id: &str,
    tier: DistillationTier,
    window_start: i64,
    window_end: i64,
    now_secs: i64,
) -> Result<(), CoreError> {
    tx.execute(
        "INSERT INTO distillation_runs (
            id, tier, window_start, window_end, status, stats_json,
            started_at
         ) VALUES (?1, ?2, ?3, ?4, 'running', '{}', ?5)",
        params![run_id, tier.as_str(), window_start, window_end, now_secs],
    )?;
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    reason = "transactional distillation ledger insert mirrors table columns directly"
)]
pub(crate) fn insert_completed_run_tx(
    tx: &rusqlite::Transaction<'_>,
    run_id: &str,
    tier: DistillationTier,
    window_start: i64,
    window_end: i64,
    records_analyzed: u64,
    rules_created: u32,
    rules_disabled: u32,
    proposals_queued: u32,
    summary: &str,
    rollback: &DistillationRollbackSnapshot,
    now_secs: i64,
) -> Result<DistillationRunSummaryDto, CoreError> {
    let rollback_json = serde_json::to_string(rollback)?;
    let stats_json = serde_json::json!({
        "recordsAnalyzed": records_analyzed,
        "rulesCreated": rules_created,
        "rulesDisabled": rules_disabled,
        "proposalsQueued": proposals_queued,
        "summary": summary,
    })
    .to_string();

    tx.execute(
        "INSERT INTO distillation_runs (
            id, tier, window_start, window_end, status, stats_json,
            records_analyzed, rules_created, rules_disabled, proposals_queued,
            summary, rollback_json, rolled_back_at, started_at, finished_at
         ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, NULL, ?13, ?13
         )
         ON CONFLICT(id) DO UPDATE SET
            tier = excluded.tier,
            window_start = excluded.window_start,
            window_end = excluded.window_end,
            status = excluded.status,
            stats_json = excluded.stats_json,
            records_analyzed = excluded.records_analyzed,
            rules_created = excluded.rules_created,
            rules_disabled = excluded.rules_disabled,
            proposals_queued = excluded.proposals_queued,
            summary = excluded.summary,
            rollback_json = excluded.rollback_json,
            rolled_back_at = NULL,
            finished_at = excluded.finished_at",
        params![
            run_id,
            tier.as_str(),
            window_start,
            window_end,
            DistillationStatus::Completed.as_str(),
            stats_json,
            i64::try_from(records_analyzed).unwrap_or(i64::MAX),
            i64::from(rules_created),
            i64::from(rules_disabled),
            i64::from(proposals_queued),
            summary,
            rollback_json,
            now_secs,
        ],
    )?;

    let audit_id = Uuid::new_v4().to_string();
    tx.execute(
        "INSERT INTO audit_logs (
            id, actor, action, affected_count, os_auth_verified, detail_json,
            created_at
         ) VALUES (?1, 'daemon_distill', ?2, ?3, 0, ?4, ?5)",
        params![
            audit_id,
            format!("distill.{}", tier.as_str()),
            i64::from(rules_created + rules_disabled + proposals_queued),
            serde_json::json!({
                "runId": run_id,
                "tier": tier,
                "recordsAnalyzed": records_analyzed,
                "rulesCreated": rules_created,
                "rulesDisabled": rules_disabled,
                "proposalsQueued": proposals_queued,
            })
            .to_string(),
            now_secs,
        ],
    )?;

    Ok(DistillationRunSummaryDto {
        id: run_id.to_owned(),
        tier,
        status: DistillationStatus::Completed,
        records_analyzed,
        rules_created,
        rules_disabled,
        proposals_queued,
        rollback_available: true,
        rolled_back_at: None,
        summary: summary.to_owned(),
        created_at: format_unix_rfc3339(now_secs),
    })
}
