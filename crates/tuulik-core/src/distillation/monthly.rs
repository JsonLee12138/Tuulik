//! Monthly profile distillation (`tier = "monthly"`):
//! - Cold-start guard (`< 30` effective messages -> skip profile rewrite)
//! - Versioned `user_profile_prompts` synthesis (hard `<= 500` tokens ceiling)
//! - Redundant non-pinned rule merging (strictly protecting `pinned = 1`)
//! - 30-day dormant source `Silent` / RFC 8058 unsubscribe suggestions into
//!   `approval_queue`

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use super::dto::DistillationRunSummaryDto;
use super::weekly::load_rule_snapshot_tx;
use super::{
    DORMANT_MIN_CLEAN_OR_IGNORE_RATIO, DORMANT_MIN_MESSAGES,
    DORMANT_MIN_UNOPENED_RATIO, DistillApprovalSpec, DistillProposalSpec,
    DistillationApprovalPayload, DistillationRollbackSnapshot,
    LedgerAnalysisRow, MAX_USER_PROFILE_TOKENS, MONTHLY_MIN_MESSAGES_GUARD,
    SECONDS_PER_DAY, enqueue_distill_approval_tx, estimate_text_tokens,
    insert_completed_run_tx, insert_distill_proposal_tx, insert_running_run_tx,
    is_zh_locale, load_analysis_rows_in_window, load_enabled_rules_tx,
    truncate_text_to_tokens,
};
use crate::approval::BatchedApprovalPolicy;
use crate::cleanup::guard::is_sender_whitelisted;
use crate::domain::{ApprovalKind, DistillationTier, RuleMatchType, Urgency};
use crate::error::CoreError;
use crate::storage::Storage;
use crate::triage::{EnabledHardRule, HardRuleMatchType};

/// Category volume snapshot in the 30-day monthly distillation window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonthlyCategoryStat {
    pub category_id: String,
    pub count: usize,
}

/// Top sender-domain behavior snapshot in the 30-day window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonthlyDomainStat {
    pub sender_domain: String,
    pub count: usize,
    pub top_category_id: String,
}

/// Top subject-pattern behavior snapshot in the 30-day window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonthlySubjectStat {
    pub subject_pattern: String,
    pub category_id: String,
    pub count: usize,
}

/// Recent user correction preference note used during monthly synthesis.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonthlyCorrectionNote {
    pub sender_domain: String,
    pub subject_pattern: String,
    pub from_category_id: Option<String>,
    pub to_category_id: String,
    pub user_note: Option<String>,
}

/// Pure `SQLite` context gathered by `tuulik-core` for optional L2 AI synthesis.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonthlyProfileContext {
    pub effective_messages: usize,
    pub total_records: usize,
    pub category_stats: Vec<MonthlyCategoryStat>,
    pub top_domains: Vec<MonthlyDomainStat>,
    pub top_subject_patterns: Vec<MonthlySubjectStat>,
    pub correction_notes: Vec<MonthlyCorrectionNote>,
    pub repair_lessons: Vec<String>,
    pub active_rules_count: usize,
    pub previous_profile_prompt: Option<String>,
    pub previous_profile_version: Option<u32>,
    pub previous_profile_is_manual: bool,
}

/// Pre-synthesized monthly user profile produced outside `tuulik-core`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonthlySynthesizedProfile {
    pub prompt_text: String,
    pub model_label: Option<String>,
    pub expected_profile_version: Option<u32>,
}

impl Storage {
    /// Collect aggregated 30-day context for external L2 profile synthesis.
    /// Returns `Ok(None)` while below `MONTHLY_MIN_MESSAGES_GUARD` (`30`).
    pub fn collect_monthly_profile_context(
        &self,
        now_secs: i64,
    ) -> Result<Option<MonthlyProfileContext>, CoreError> {
        let window_start = now_secs.saturating_sub(30 * SECONDS_PER_DAY);
        let rows =
            load_analysis_rows_in_window(&self.conn, window_start, now_secs)?;
        let distinct_messages: BTreeSet<&str> =
            rows.iter().map(|r| r.message_id.as_str()).collect();
        let effective_messages = distinct_messages.len();
        if (effective_messages as u64) < MONTHLY_MIN_MESSAGES_GUARD {
            return Ok(None);
        }

        let mut cat_counts: BTreeMap<&str, usize> = BTreeMap::new();
        let mut domain_cats: BTreeMap<&str, BTreeMap<&str, usize>> =
            BTreeMap::new();
        let mut subject_cats: BTreeMap<&str, BTreeMap<&str, usize>> =
            BTreeMap::new();
        for row in &rows {
            *cat_counts
                .entry(row.effective_category.as_str())
                .or_insert(0) += 1;
            let domain = row.from_domain.trim();
            if !domain.is_empty() {
                *domain_cats
                    .entry(domain)
                    .or_default()
                    .entry(row.effective_category.as_str())
                    .or_insert(0) += 1;
            }
            let fp = row.subject_fingerprint.trim();
            if fp.chars().count() >= 4 {
                *subject_cats
                    .entry(fp)
                    .or_default()
                    .entry(row.effective_category.as_str())
                    .or_insert(0) += 1;
            }
        }

        let mut category_stats: Vec<MonthlyCategoryStat> = cat_counts
            .into_iter()
            .map(|(cat, count)| MonthlyCategoryStat {
                category_id: cat.to_owned(),
                count,
            })
            .collect();
        category_stats.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then_with(|| a.category_id.cmp(&b.category_id))
        });

        let mut top_domains: Vec<MonthlyDomainStat> = domain_cats
            .into_iter()
            .filter_map(|(dom, cats)| {
                let total: usize = cats.values().sum();
                let top_cat = cats
                    .into_iter()
                    .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)))
                    .map(|(cat, _)| cat.to_owned())?;
                Some(MonthlyDomainStat {
                    sender_domain: dom.to_owned(),
                    count: total,
                    top_category_id: top_cat,
                })
            })
            .collect();
        top_domains.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then_with(|| a.sender_domain.cmp(&b.sender_domain))
        });
        top_domains.truncate(12);

        let mut top_subject_patterns: Vec<MonthlySubjectStat> = subject_cats
            .into_iter()
            .filter_map(|(fp, cats)| {
                let total: usize = cats.values().sum();
                let top_cat = cats
                    .into_iter()
                    .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)))
                    .map(|(cat, _)| cat.to_owned())?;
                Some(MonthlySubjectStat {
                    subject_pattern: fp.to_owned(),
                    category_id: top_cat,
                    count: total,
                })
            })
            .collect();
        top_subject_patterns.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then_with(|| a.subject_pattern.cmp(&b.subject_pattern))
        });
        top_subject_patterns.truncate(12);

        let mut mem_stmt = self.conn.prepare(
            "SELECT from_domain, subject_fingerprint, prev_category_id,
                    target_category_id, user_reason
             FROM correction_memory
             WHERE active = 1
             ORDER BY weight DESC, created_at DESC
             LIMIT 10",
        )?;
        let correction_notes = mem_stmt
            .query_map([], |r| {
                let reason = r.get::<_, String>(4)?;
                let trimmed = reason.trim();
                Ok(MonthlyCorrectionNote {
                    sender_domain: r.get(0)?,
                    subject_pattern: r.get(1)?,
                    from_category_id: r.get(2)?,
                    to_category_id: r.get(3)?,
                    user_note: if trimmed.is_empty() {
                        None
                    } else {
                        Some(trimmed.to_owned())
                    },
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let active_rules_raw: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM rules WHERE enabled = 1",
            [],
            |r| r.get(0),
        )?;
        let active_rules_count =
            usize::try_from(active_rules_raw.max(0)).unwrap_or(0);

        let active_row: Option<(i64, String, Option<String>)> = self
            .conn
            .query_row(
                "SELECT version, prompt_text, distill_run_id
                 FROM user_profile_prompts
                 WHERE is_active = 1
                 ORDER BY version DESC
                 LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let (
            previous_profile_version,
            previous_profile_prompt,
            previous_profile_is_manual,
        ) = match active_row {
            Some((ver, text, run_id)) => (
                Some(u32::try_from(ver.max(1)).unwrap_or(u32::MAX)),
                Some(text),
                run_id.is_none(),
            ),
            None => (None, None, false),
        };

        let repair_lessons = self
            .list_recent_assistant_repair_lessons(8)
            .unwrap_or_default();

        Ok(Some(MonthlyProfileContext {
            effective_messages,
            total_records: rows.len(),
            category_stats,
            top_domains,
            top_subject_patterns,
            correction_notes,
            repair_lessons,
            active_rules_count,
            previous_profile_prompt,
            previous_profile_version,
            previous_profile_is_manual,
        }))
    }

    pub(crate) fn run_monthly_distillation(
        &mut self,
        approval_policy: &BatchedApprovalPolicy,
        current_hhmm: &str,
        now_secs: i64,
        locale: Option<&str>,
        synthesized_profile: Option<&MonthlySynthesizedProfile>,
    ) -> Result<DistillationRunSummaryDto, CoreError> {
        let window_start = now_secs.saturating_sub(30 * SECONDS_PER_DAY);
        let run_id = format!("run-{}", Uuid::new_v4());

        let tx = self.conn.transaction()?;
        insert_running_run_tx(
            &tx,
            &run_id,
            DistillationTier::Monthly,
            window_start,
            now_secs,
            now_secs,
        )?;
        let rows = load_analysis_rows_in_window(&tx, window_start, now_secs)?;
        let records_analyzed = rows.len() as u64;
        let distinct_messages: BTreeSet<&str> =
            rows.iter().map(|r| r.message_id.as_str()).collect();
        let effective_messages = distinct_messages.len() as u64;

        let mut rollback = DistillationRollbackSnapshot::default();
        let mut rules_disabled = 0_u32;
        let mut proposals_queued = 0_u32;

        // 1. Cold-start guard + monthly user profile synthesis (<= 500 tokens),
        //    honoring optimistic CAS and preserving manual edits on fallback.
        let zh = is_zh_locale(locale);
        let profile_note = if effective_messages < MONTHLY_MIN_MESSAGES_GUARD {
            if zh {
                format!(
                    "冷启动跳过：有效邮件 {effective_messages} 封（不足 {MONTHLY_MIN_MESSAGES_GUARD} 封），保留现有用户偏好画像"
                )
            } else {
                format!(
                    "cold-start skip: {effective_messages} effective messages (< {MONTHLY_MIN_MESSAGES_GUARD}); preserved existing active profile"
                )
            }
        } else {
            let active_row: Option<(i64, String, Option<String>)> = tx
                .query_row(
                    "SELECT version, prompt_text, distill_run_id
                     FROM user_profile_prompts
                     WHERE is_active = 1
                     ORDER BY version DESC
                     LIMIT 1",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let prev_active_version = active_row.as_ref().map(|(v, _, _)| {
                u32::try_from((*v).max(1)).unwrap_or(u32::MAX)
            });
            let prev_is_manual =
                active_row.as_ref().is_some_and(|(_, txt, rid)| {
                    rid.is_none() && !txt.trim().is_empty()
                });

            let ai_candidate = synthesized_profile.and_then(|item| {
                let cleaned = item.prompt_text.trim();
                if cleaned.is_empty() {
                    None
                } else {
                    Some((
                        truncate_text_to_tokens(
                            cleaned,
                            MAX_USER_PROFILE_TOKENS,
                        ),
                        item.model_label.clone(),
                        item.expected_profile_version,
                    ))
                }
            });

            if let Some((_, _, expected_ver)) = &ai_candidate
                && *expected_ver != prev_active_version
            {
                let cur = prev_active_version.unwrap_or(0);
                if zh {
                    format!("检测到用户已手动更新偏好画像，保留最新版本 v{cur}")
                } else {
                    format!(
                        "detected concurrent profile edit; preserved active v{cur}"
                    )
                }
            } else if ai_candidate.is_none() && prev_is_manual {
                let cur = prev_active_version.unwrap_or(1);
                if zh {
                    format!("未启用 L2 AI，保留用户手动编辑的偏好画像 v{cur}")
                } else {
                    format!(
                        "L2 AI unavailable; preserved manually edited profile v{cur}"
                    )
                }
            } else {
                rollback.previous_active_profile_version = prev_active_version;
                let (profile_prompt, ai_model_label) = match ai_candidate {
                    Some((prompt, model_label, _)) => {
                        (prompt, Some(model_label))
                    }
                    None => (
                        synthesize_monthly_profile_prompt(&tx, &rows, locale)?,
                        None,
                    ),
                };
                let used_ai = ai_model_label.is_some();
                let model_label = ai_model_label.flatten();
                let token_count = estimate_text_tokens(&profile_prompt);
                debug_assert!(token_count <= MAX_USER_PROFILE_TOKENS);

                tx.execute(
                    "UPDATE user_profile_prompts
                     SET is_active = 0
                     WHERE is_active = 1",
                    [],
                )?;
                tx.execute(
                    "INSERT INTO user_profile_prompts (
                        prompt_text, distill_run_id, is_active, token_count,
                        created_at
                     ) VALUES (?1, ?2, 1, ?3, ?4)",
                    params![
                        profile_prompt,
                        run_id,
                        i64::try_from(token_count).unwrap_or(500),
                        now_secs,
                    ],
                )?;
                let new_version = u32::try_from(tx.last_insert_rowid().max(1))
                    .unwrap_or(u32::MAX);
                rollback.created_profile_version = Some(new_version);

                tx.execute(
                    "UPDATE ai_config
                     SET global_preference_prompt = ?1, updated_at = ?2
                     WHERE id = 1",
                    params![profile_prompt, now_secs],
                )?;

                let payload_json = serde_json::json!({
                    "version": new_version,
                    "tokenCount": token_count,
                    "effectiveMessages": effective_messages,
                    "aiSynthesized": used_ai,
                    "modelLabel": model_label,
                })
                .to_string();
                let proposal_summary = if zh {
                    if used_ai {
                        format!(
                            "AI 提炼用户偏好画像 v{new_version}（{token_count} tokens）"
                        )
                    } else {
                        format!(
                            "本地统计生成用户偏好画像 v{new_version}（{token_count} tokens）"
                        )
                    }
                } else if used_ai {
                    format!(
                        "AI-synthesized user preference profile v{new_version} ({token_count} tokens)"
                    )
                } else {
                    format!(
                        "Synthesized user preference profile v{new_version} ({token_count} tokens)"
                    )
                };
                insert_distill_proposal_tx(
                    &tx,
                    &DistillProposalSpec {
                        run_id: &run_id,
                        tier: DistillationTier::Monthly,
                        action_type: "update_profile",
                        summary: &proposal_summary,
                        payload_json: &payload_json,
                        status: "auto_applied",
                        now_secs,
                    },
                )?;

                if zh {
                    if used_ai {
                        match model_label.as_deref() {
                            Some(label) if !label.is_empty() => format!(
                                "已由 AI（{label}）提炼用户画像 v{new_version}（{token_count} tokens）"
                            ),
                            _ => format!(
                                "已由 AI 提炼用户画像 v{new_version}（{token_count} tokens）"
                            ),
                        }
                    } else {
                        format!(
                            "已更新本地统计用户画像 v{new_version}（{token_count} tokens，未启用 L2 AI）"
                        )
                    }
                } else if used_ai {
                    match model_label.as_deref() {
                        Some(label) if !label.is_empty() => format!(
                            "AI-synthesized user profile v{new_version} via {label} ({token_count} tokens)"
                        ),
                        _ => format!(
                            "AI-synthesized user profile v{new_version} ({token_count} tokens)"
                        ),
                    }
                } else {
                    format!(
                        "updated user profile to v{new_version} ({token_count} tokens)"
                    )
                }
            }
        };

        // 2. Merge redundant L0 rules while strictly preserving `pinned = 1`.
        let enabled_rules = load_enabled_rules_tx(&tx)?;
        let redundant_ids = find_redundant_non_pinned_rule_ids(&enabled_rules);
        for rid in redundant_ids {
            if let Some(snap) = load_rule_snapshot_tx(&tx, &rid)?
                && !snap.pinned
                && snap.enabled
            {
                tx.execute(
                    "UPDATE rules SET enabled = 0, updated_at = ?2 WHERE id = ?1",
                    params![rid, now_secs],
                )?;
                rollback.modified_rules.push(snap);
                rules_disabled = rules_disabled.saturating_add(1);
                let payload_json = serde_json::json!({
                    "disabledRuleId": rid,
                    "reason": "subsumed_by_broader_or_higher_priority_rule",
                })
                .to_string();
                insert_distill_proposal_tx(
                    &tx,
                    &DistillProposalSpec {
                        run_id: &run_id,
                        tier: DistillationTier::Monthly,
                        action_type: "merge_l0",
                        summary: &format!(
                            "Disabled redundant non-pinned L0 rule `{rid}`"
                        ),
                        payload_json: &payload_json,
                        status: "auto_applied",
                        now_secs,
                    },
                )?;
            }
        }

        // 3. Identify 30-day dormant sources (>= 5 messages, >= 95% unopened,
        //    >= 50% cleaned/ignored) -> queue `Silent` or unsubscribe proposal.
        let whitelist = Self::load_whitelist_entries_on_conn(&tx)?;
        let refreshed_rules = load_enabled_rules_tx(&tx)?;
        let mut by_sender: BTreeMap<String, Vec<&LedgerAnalysisRow>> =
            BTreeMap::new();
        for row in &rows {
            let sender = row.from_email.trim().to_ascii_lowercase();
            if !sender.is_empty() {
                by_sender.entry(sender).or_default().push(row);
            }
        }

        for (sender, bucket) in by_sender {
            if bucket.len() < DORMANT_MIN_MESSAGES {
                continue;
            }
            let domain = bucket
                .first()
                .map(|r| r.from_domain.trim().to_ascii_lowercase())
                .unwrap_or_default();
            if is_sender_whitelisted(&whitelist, &sender, &domain) {
                continue;
            }
            // Never auto-suggest silencing a sender that had Instant or
            // verification/work mail in the 30-day window.
            if bucket.iter().any(|r| {
                r.effective_urgency == Urgency::Instant
                    || matches!(
                        r.effective_category.as_str(),
                        "verification" | "work"
                    )
            }) {
                continue;
            }
            // Skip if an enabled rule already handles this sender as Silent or
            // is pinned.
            if refreshed_rules.iter().any(|r| {
                r.match_type == HardRuleMatchType::Sender
                    && r.match_value.trim().eq_ignore_ascii_case(&sender)
                    && (r.pinned || r.resolved_urgency() == Urgency::Silent)
            }) {
                continue;
            }

            let total = bucket.len();
            let mut unopened = 0_usize;
            let mut cleaned_or_ignored = 0_usize;
            let mut latest_msg_id: Option<String> = None;
            let mut latest_ts = i64::MIN;
            let mut has_unsub = false;

            for row in &bucket {
                if row.created_at >= latest_ts {
                    latest_ts = row.created_at;
                    latest_msg_id = Some(row.message_id.clone());
                    has_unsub = row.has_list_unsubscribe;
                }
                if row.opened_at.is_none() {
                    unopened += 1;
                }
                if row.cleaned_at.is_some() || row.has_clean_behavior {
                    cleaned_or_ignored += 1;
                }
            }

            let unopened_ratio = (unopened as f64) / (total as f64);
            let clean_ratio = (cleaned_or_ignored as f64) / (total as f64);
            if unopened_ratio < DORMANT_MIN_UNOPENED_RATIO
                || clean_ratio < DORMANT_MIN_CLEAN_OR_IGNORE_RATIO
            {
                continue;
            }

            let (kind, action_type, title, summary) = if has_unsub {
                (
                    ApprovalKind::HighRiskUnsubscribe,
                    "suggest_unsub",
                    format!(
                        "Dormant source `{sender}` ({total} msgs, {:.0}% unopened): unsubscribe or silence",
                        unopened_ratio * 100.0
                    ),
                    format!(
                        "30d dormant sender `{sender}`: {unopened}/{total} unopened, {cleaned_or_ignored}/{total} cleaned/ignored; List-Unsubscribe available"
                    ),
                )
            } else {
                (
                    ApprovalKind::HighRiskRuleChange,
                    "suggest_silent",
                    format!(
                        "Dormant source `{sender}` ({total} msgs, {:.0}% unopened): downgrade to Silent",
                        unopened_ratio * 100.0
                    ),
                    format!(
                        "30d dormant sender `{sender}`: {unopened}/{total} unopened, {cleaned_or_ignored}/{total} cleaned/ignored"
                    ),
                )
            };

            let dominant_cat = bucket.last().map_or_else(
                || "newsletter".to_owned(),
                |r| r.effective_category.clone(),
            );
            let sample_ids: Vec<String> = bucket
                .iter()
                .take(5)
                .map(|r| r.message_id.clone())
                .collect();

            let mut payload = DistillationApprovalPayload {
                proposal_type: action_type.to_owned(),
                distillation_proposal_id: String::new(),
                run_id: run_id.clone(),
                match_type: Some(RuleMatchType::Sender),
                match_value: Some(sender.clone()),
                account_scope: None,
                target_category_id: Some(dominant_cat),
                target_urgency: Some(Urgency::Silent),
                rule_id: None,
                sender_email: Some(sender),
                message_id: latest_msg_id,
                sample_message_ids: sample_ids,
            };
            let app_id = enqueue_distill_approval_tx(
                &tx,
                &DistillApprovalSpec {
                    approval_policy,
                    current_hhmm,
                    now_secs,
                    kind,
                    title: &title,
                    affected_count: total as u32,
                    tier: DistillationTier::Monthly,
                    action_type,
                    summary: &summary,
                },
                &mut payload,
            )?;
            if !app_id.is_empty() {
                rollback.queued_approval_ids.push(app_id);
                proposals_queued = proposals_queued.saturating_add(1);
            }
        }

        let summary = if zh {
            format!(
                "月蒸馏（{effective_messages} 封有效邮件 / {records_analyzed} 条记录）：{profile_note}；合并 {rules_disabled} 条冗余规则；入队 {proposals_queued} 条休眠/高风险审批建议"
            )
        } else {
            format!(
                "Monthly distillation ({effective_messages} effective msgs / {records_analyzed} records): {profile_note}; merged {rules_disabled} redundant rules; queued {proposals_queued} dormant/high-risk proposals"
            )
        };
        let dto = insert_completed_run_tx(
            &tx,
            &run_id,
            DistillationTier::Monthly,
            window_start,
            now_secs,
            records_analyzed,
            0,
            rules_disabled,
            proposals_queued,
            &summary,
            &rollback,
            now_secs,
        )?;
        tx.commit()?;
        Ok(dto)
    }
}

fn synthesize_monthly_profile_prompt(
    tx: &rusqlite::Transaction<'_>,
    rows: &[LedgerAnalysisRow],
    locale: Option<&str>,
) -> Result<String, CoreError> {
    let zh = is_zh_locale(locale);
    let mut cat_counts: BTreeMap<&str, (usize, usize, usize)> = BTreeMap::new();
    for row in rows {
        let entry = cat_counts
            .entry(row.effective_category.as_str())
            .or_insert((0, 0, 0));
        entry.0 += 1;
        if row.opened_at.is_some() {
            entry.1 += 1;
        }
        if row.cleaned_at.is_some() {
            entry.2 += 1;
        }
    }

    let mut sorted_cats: Vec<(&str, usize, usize, usize)> = cat_counts
        .into_iter()
        .map(|(cat, (total, opened, cleaned))| (cat, total, opened, cleaned))
        .collect();
    sorted_cats.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));

    let mut prompt = if zh {
        String::from("月度邮件偏好画像（本地统计）：\n")
    } else {
        String::from("Monthly Mail Preference Profile:\n")
    };
    for (cat, total, opened, cleaned) in sorted_cats.into_iter().take(6) {
        let open_pct = (opened * 100) / total.max(1);
        let clean_pct = (cleaned * 100) / total.max(1);
        if zh {
            let _ = writeln!(
                prompt,
                "- {cat}：{total} 封邮件，打开率 {open_pct}%，清理率 {clean_pct}%"
            );
        } else {
            let _ = writeln!(
                prompt,
                "- {cat}: {total} msgs, {open_pct}% opened, {clean_pct}% cleaned"
            );
        }
    }

    let mut mem_stmt = tx.prepare(
        "SELECT from_domain, subject_fingerprint, target_category_id, user_reason
         FROM correction_memory
         WHERE active = 1 AND (TRIM(user_reason) != '' OR TRIM(subject_fingerprint) != '')
         ORDER BY weight DESC, created_at DESC
         LIMIT 4",
    )?;
    let notes = mem_stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;

    if !notes.is_empty() {
        prompt.push_str(if zh {
            "关键纠偏偏好：\n"
        } else {
            "Key Corrections:\n"
        });
        for (dom, subj, cat, reason) in notes {
            let short_subj = truncate_text_to_tokens(subj.trim(), 20);
            let short_reason = truncate_text_to_tokens(reason.trim(), 24);
            if short_reason.is_empty() {
                let _ = writeln!(prompt, "- {dom} [{short_subj}] -> {cat}");
            } else {
                let _ = writeln!(
                    prompt,
                    "- {dom} [{short_subj}] -> {cat}: {short_reason}"
                );
            }
        }
    }

    Ok(truncate_text_to_tokens(&prompt, MAX_USER_PROFILE_TOKENS))
}

fn find_redundant_non_pinned_rule_ids(
    rules: &[EnabledHardRule],
) -> Vec<String> {
    let mut redundant = BTreeSet::new();

    // 1. Exact duplicate rules `(match_type, match_value_lower, account_scope)`:
    //    `rules` is pre-ordered by `priority DESC, pinned DESC, created_at ASC`.
    let mut seen_exact: BTreeSet<(&'static str, String, Option<String>)> =
        BTreeSet::new();
    for rule in rules {
        let key = (
            rule.match_type.as_db_str(),
            rule.match_value.trim().to_ascii_lowercase(),
            rule.account_scope.clone(),
        );
        if !seen_exact.insert(key) && !rule.pinned {
            redundant.insert(rule.id.clone());
        }
    }

    // 2. Non-pinned `sender` rules completely subsumed by an enabled `domain`
    //    rule with identical category, urgency, and compatible scope.
    let domain_rules: Vec<&EnabledHardRule> = rules
        .iter()
        .filter(|r| {
            r.match_type == HardRuleMatchType::Domain
                && !redundant.contains(&r.id)
        })
        .collect();

    for rule in rules {
        if rule.pinned
            || rule.match_type != HardRuleMatchType::Sender
            || redundant.contains(&rule.id)
        {
            continue;
        }
        let sender_lc = rule.match_value.trim().to_ascii_lowercase();
        let Some((_, sender_dom)) = sender_lc.split_once('@') else {
            continue;
        };
        let subsumed = domain_rules.iter().any(|dom| {
            let dom_val = dom.match_value.trim().to_ascii_lowercase();
            let domain_matches = sender_dom == dom_val
                || sender_dom.ends_with(&format!(".{dom_val}"));
            let scope_compatible = dom.account_scope.is_none()
                || dom.account_scope == rule.account_scope;
            domain_matches
                && scope_compatible
                && dom.target_category_id == rule.target_category_id
                && dom.resolved_urgency() == rule.resolved_urgency()
        });
        if subsumed {
            redundant.insert(rule.id.clone());
        }
    }

    redundant.into_iter().collect()
}
