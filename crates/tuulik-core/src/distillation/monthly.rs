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

use super::weekly::load_rule_snapshot_tx;
use super::{
    DORMANT_MIN_CLEAN_OR_IGNORE_RATIO, DORMANT_MIN_MESSAGES,
    DORMANT_MIN_UNOPENED_RATIO, DistillApprovalSpec, DistillProposalSpec,
    DistillationApprovalPayload, DistillationRollbackSnapshot,
    LedgerAnalysisRow, MAX_USER_PROFILE_TOKENS, MONTHLY_MIN_MESSAGES_GUARD,
    SECONDS_PER_DAY, enqueue_distill_approval_tx, estimate_text_tokens,
    insert_completed_run_tx, insert_distill_proposal_tx, insert_running_run_tx,
    load_analysis_rows_in_window, load_enabled_rules_tx,
    truncate_text_to_tokens,
};
use crate::approval::BatchedApprovalPolicy;
use crate::cleanup::guard::is_sender_whitelisted;
use crate::domain::{ApprovalKind, DistillationTier, RuleMatchType, Urgency};
use crate::dto_phase3::HardRuleMatchType;
use crate::dto_phase3b_4a::DistillationRunSummaryDto;
use crate::error::CoreError;
use crate::storage::Storage;
use crate::triage::EnabledHardRule;

impl Storage {
    pub(crate) fn run_monthly_distillation(
        &mut self,
        approval_policy: &BatchedApprovalPolicy,
        current_hhmm: &str,
        now_secs: i64,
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

        // 1. Cold-start guard + monthly user profile synthesis (<= 500 tokens).
        let profile_note = if effective_messages < MONTHLY_MIN_MESSAGES_GUARD {
            format!(
                "cold-start skip: {effective_messages} effective messages (< {MONTHLY_MIN_MESSAGES_GUARD}); preserved existing active profile"
            )
        } else {
            let prev_active_version: Option<u32> = tx
                .query_row(
                    "SELECT version
                     FROM user_profile_prompts
                     WHERE is_active = 1
                     ORDER BY version DESC
                     LIMIT 1",
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .optional()?
                .map(|v| u32::try_from(v.max(1)).unwrap_or(u32::MAX));
            rollback.previous_active_profile_version = prev_active_version;

            let profile_prompt = synthesize_monthly_profile_prompt(&tx, &rows)?;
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

            let payload_json = serde_json::json!({
                "version": new_version,
                "tokenCount": token_count,
                "effectiveMessages": effective_messages,
            })
            .to_string();
            insert_distill_proposal_tx(
                &tx,
                &DistillProposalSpec {
                    run_id: &run_id,
                    tier: DistillationTier::Monthly,
                    action_type: "update_profile",
                    summary: &format!(
                        "Synthesized user preference profile v{new_version} ({token_count} tokens)"
                    ),
                    payload_json: &payload_json,
                    status: "auto_applied",
                    now_secs,
                },
            )?;

            format!(
                "updated user profile to v{new_version} ({token_count} tokens)"
            )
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

            for row in &bucket {
                if row.created_at >= latest_ts {
                    latest_ts = row.created_at;
                    latest_msg_id = Some(row.message_id.clone());
                }
                let msg_signals: Option<(Option<i64>, Option<i64>, bool)> = tx
                    .query_row(
                        "SELECT
                            opened_at,
                            cleaned_at,
                            EXISTS (
                                SELECT 1 FROM message_behaviors mb
                                WHERE mb.message_id = messages.id
                                  AND mb.action IN ('archived', 'trashed', 'deleted', 'ignored')
                            )
                         FROM messages
                         WHERE id = ?1",
                        params![row.message_id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0)),
                    )
                    .optional()?;
                let (msg_opened, msg_cleaned, has_clean_beh) =
                    msg_signals.unwrap_or((None, None, false));
                if row.opened_at.is_none() && msg_opened.is_none() {
                    unopened += 1;
                }
                if row.cleaned_at.is_some()
                    || msg_cleaned.is_some()
                    || has_clean_beh
                {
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

            let has_unsub = if let Some(mid) = &latest_msg_id {
                tx.query_row(
                    "SELECT list_unsubscribe FROM messages WHERE id = ?1",
                    params![mid],
                    |r| r.get::<_, Option<String>>(0),
                )
                .optional()?
                .flatten()
                .is_some_and(|s| !s.trim().is_empty())
            } else {
                false
            };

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

        let summary = format!(
            "Monthly distillation ({effective_messages} effective msgs / {records_analyzed} records): {profile_note}; merged {rules_disabled} redundant rules; queued {proposals_queued} dormant/high-risk proposals"
        );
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
) -> Result<String, CoreError> {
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

    let mut prompt = String::from("Monthly Mail Preference Profile:\n");
    for (cat, total, opened, cleaned) in sorted_cats.into_iter().take(6) {
        let open_pct = (opened * 100) / total.max(1);
        let clean_pct = (cleaned * 100) / total.max(1);
        let _ = writeln!(
            prompt,
            "- {cat}: {total} msgs, {open_pct}% opened, {clean_pct}% cleaned"
        );
    }

    let mut mem_stmt = tx.prepare(
        "SELECT from_domain, target_category_id, user_reason
         FROM correction_memory
         WHERE active = 1 AND TRIM(user_reason) != ''
         ORDER BY weight DESC, created_at DESC
         LIMIT 4",
    )?;
    let notes = mem_stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;

    if !notes.is_empty() {
        prompt.push_str("Key Corrections:\n");
        for (dom, cat, reason) in notes {
            let short_reason = truncate_text_to_tokens(reason.trim(), 24);
            let _ = writeln!(prompt, "- {dom} -> {cat}: {short_reason}");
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
