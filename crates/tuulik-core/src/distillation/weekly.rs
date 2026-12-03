//! Weekly strategic distillation (`tier = "weekly"`):
//! - Cross-sender subject-fingerprint & domain pattern abstraction
//! - High-correction-rate failing L0 rule detection (strictly protecting
//!   `pinned = 1` rules) -> `demote_l0` proposals in `approval_queue`
//! - `correction_memory` deduplication and compaction

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::params;
use uuid::Uuid;

use super::daily::{ConsistentBucketEval, evaluate_consistent_bucket};
use super::{
    DAILY_MIN_SAMPLES, DistillApprovalSpec, DistillProposalSpec,
    DistillationApprovalPayload, DistillationRollbackSnapshot,
    LedgerAnalysisRow, MAX_ACTIVE_CORRECTION_MEMORIES, NewDistilledRuleSpec,
    RuleStateSnapshot, SECONDS_PER_DAY, WEEKLY_FAILING_ERROR_RATE,
    WEEKLY_FAILING_MIN_CORRECTIONS, category_default_urgency_tx,
    enqueue_distill_approval_tx, has_enabled_matching_rule,
    insert_completed_run_tx, insert_distill_proposal_tx,
    insert_distilled_rule_tx, insert_running_run_tx, is_high_risk_rule_change,
    is_multipurpose_in_30d_tx, load_analysis_rows_in_window,
    load_enabled_rules_tx,
};
use crate::approval::BatchedApprovalPolicy;
use crate::domain::{
    ApprovalKind, DistillationTier, RuleMatchType, RuleSource, TriageSource,
    Urgency,
};
use crate::dto_phase3::HardRuleSource;
use crate::dto_phase3b_4a::DistillationRunSummaryDto;
use crate::error::CoreError;
use crate::storage::Storage;

#[derive(Clone, Debug)]
struct CorrectionMemoryRow {
    id: String,
    from_domain: String,
    subject_fingerprint: String,
    user_reason: String,
    target_category_id: String,
    target_urgency: Option<String>,
    weight: f64,
    created_at: i64,
}

impl Storage {
    pub(crate) fn run_weekly_distillation(
        &mut self,
        approval_policy: &BatchedApprovalPolicy,
        current_hhmm: &str,
        now_secs: i64,
    ) -> Result<DistillationRunSummaryDto, CoreError> {
        let window_start = now_secs.saturating_sub(7 * SECONDS_PER_DAY);
        let since_30d = now_secs.saturating_sub(30 * SECONDS_PER_DAY);
        let run_id = format!("run-{}", Uuid::new_v4());

        let tx = self.conn.transaction()?;
        insert_running_run_tx(
            &tx,
            &run_id,
            DistillationTier::Weekly,
            window_start,
            now_secs,
            now_secs,
        )?;
        let rows = load_analysis_rows_in_window(&tx, window_start, now_secs)?;
        let records_analyzed = rows.len() as u64;
        let mut enabled_rules = load_enabled_rules_tx(&tx)?;

        let mut rollback = DistillationRollbackSnapshot::default();
        let mut rules_created = 0_u32;
        let mut rules_disabled = 0_u32;
        let mut proposals_queued = 0_u32;

        // 1. Cross-sender subject-fingerprint patterns.
        let mut fp_buckets: BTreeMap<String, Vec<&LedgerAnalysisRow>> =
            BTreeMap::new();
        let mut domain_buckets: BTreeMap<String, Vec<&LedgerAnalysisRow>> =
            BTreeMap::new();

        for row in &rows {
            if row.source == TriageSource::L0Rule && !row.was_corrected {
                continue;
            }
            let fp = row.subject_fingerprint.trim().to_ascii_lowercase();
            if is_informative_subject_pattern(&fp) {
                fp_buckets.entry(fp).or_default().push(row);
            }
            let dom = row.from_domain.trim().to_ascii_lowercase();
            if !dom.is_empty() {
                domain_buckets.entry(dom).or_default().push(row);
            }
        }

        for (fp, bucket) in &fp_buckets {
            let distinct_senders: BTreeSet<String> = bucket
                .iter()
                .map(|r| r.from_email.trim().to_ascii_lowercase())
                .collect();
            if distinct_senders.len() < 2 {
                continue;
            }
            let Some(ConsistentBucketEval {
                category_id: cat,
                urgency: urg,
                avg_confidence: avg_conf,
                historical_urgencies: hist_urgs,
                sample_ids,
            }) = evaluate_consistent_bucket(bucket, DAILY_MIN_SAMPLES)
            else {
                continue;
            };
            if is_multipurpose_in_30d_tx(
                &tx,
                RuleMatchType::SubjectPattern,
                fp,
                since_30d,
                now_secs,
            )? {
                continue;
            }
            if has_enabled_matching_rule(
                &enabled_rules,
                RuleMatchType::SubjectPattern,
                fp,
                None,
                None,
                None,
                Some(fp),
            ) {
                continue;
            }
            let Some(cat_default_urg) = category_default_urgency_tx(&tx, &cat)?
            else {
                continue;
            };

            if is_high_risk_rule_change(
                &cat,
                urg,
                cat_default_urg,
                &hist_urgs,
                None,
            ) {
                let title = format!(
                    "Weekly distillation: template `{fp}` -> {cat} ({})",
                    urg.as_str()
                );
                let summary = format!(
                    "Cross-sender subject template `{fp}` across {} senders (avg confidence {avg_conf:.2})",
                    distinct_senders.len()
                );
                let mut payload = DistillationApprovalPayload {
                    proposal_type: "add_l0".to_owned(),
                    distillation_proposal_id: String::new(),
                    run_id: run_id.clone(),
                    match_type: Some(RuleMatchType::SubjectPattern),
                    match_value: Some(fp.clone()),
                    account_scope: None,
                    target_category_id: Some(cat),
                    target_urgency: Some(urg),
                    rule_id: None,
                    sender_email: None,
                    message_id: sample_ids.first().cloned(),
                    sample_message_ids: sample_ids,
                };
                let app_id = enqueue_distill_approval_tx(
                    &tx,
                    &DistillApprovalSpec {
                        approval_policy,
                        current_hhmm,
                        now_secs,
                        kind: ApprovalKind::HighRiskRuleChange,
                        title: &title,
                        affected_count: bucket.len() as u32,
                        tier: DistillationTier::Weekly,
                        action_type: "add_l0",
                        summary: &summary,
                    },
                    &mut payload,
                )?;
                if !app_id.is_empty() {
                    rollback.queued_approval_ids.push(app_id);
                    proposals_queued = proposals_queued.saturating_add(1);
                }
            } else {
                let rule_id = insert_distilled_rule_tx(
                    &tx,
                    &NewDistilledRuleSpec {
                        match_type: RuleMatchType::SubjectPattern,
                        match_value: fp,
                        account_scope: None,
                        target_category_id: &cat,
                        urgency_override: urg,
                        source: RuleSource::WeeklyDistill,
                        priority: 85,
                        run_id: &run_id,
                        now_secs,
                    },
                )?;
                let payload_json = serde_json::json!({
                    "ruleId": rule_id,
                    "matchType": "subjectPattern",
                    "matchValue": fp,
                    "targetCategoryId": cat,
                    "targetUrgency": urg,
                    "sampleMessageIds": sample_ids,
                })
                .to_string();
                insert_distill_proposal_tx(
                    &tx,
                    &DistillProposalSpec {
                        run_id: &run_id,
                        tier: DistillationTier::Weekly,
                        action_type: "add_l0",
                        summary: &format!(
                            "Weekly cross-sender template rule `{fp}` -> {cat}/{}",
                            urg.as_str()
                        ),
                        payload_json: &payload_json,
                        status: "auto_applied",
                        now_secs,
                    },
                )?;
                rollback.created_rule_ids.push(rule_id);
                rules_created = rules_created.saturating_add(1);
                enabled_rules = load_enabled_rules_tx(&tx)?;
            }
        }

        // Cross-sender domain patterns over 7d window.
        for (domain, bucket) in &domain_buckets {
            let distinct_senders: BTreeSet<String> = bucket
                .iter()
                .map(|r| r.from_email.trim().to_ascii_lowercase())
                .collect();
            if distinct_senders.len() < 2 {
                continue;
            }
            let Some(ConsistentBucketEval {
                category_id: cat,
                urgency: urg,
                avg_confidence: avg_conf,
                historical_urgencies: hist_urgs,
                sample_ids,
            }) = evaluate_consistent_bucket(bucket, DAILY_MIN_SAMPLES)
            else {
                continue;
            };
            if is_multipurpose_in_30d_tx(
                &tx,
                RuleMatchType::Domain,
                domain,
                since_30d,
                now_secs,
            )? {
                continue;
            }
            if has_enabled_matching_rule(
                &enabled_rules,
                RuleMatchType::Domain,
                domain,
                None,
                Some(domain),
                None,
                None,
            ) {
                continue;
            }
            let Some(cat_default_urg) = category_default_urgency_tx(&tx, &cat)?
            else {
                continue;
            };
            if is_high_risk_rule_change(
                &cat,
                urg,
                cat_default_urg,
                &hist_urgs,
                None,
            ) {
                let title = format!(
                    "Weekly distillation: domain `{domain}` -> {cat} ({})",
                    urg.as_str()
                );
                let summary = format!(
                    "Weekly cross-sender domain `{domain}` ({} senders, avg confidence {avg_conf:.2})",
                    distinct_senders.len()
                );
                let mut payload = DistillationApprovalPayload {
                    proposal_type: "add_l0".to_owned(),
                    distillation_proposal_id: String::new(),
                    run_id: run_id.clone(),
                    match_type: Some(RuleMatchType::Domain),
                    match_value: Some(domain.clone()),
                    account_scope: None,
                    target_category_id: Some(cat),
                    target_urgency: Some(urg),
                    rule_id: None,
                    sender_email: None,
                    message_id: sample_ids.first().cloned(),
                    sample_message_ids: sample_ids,
                };
                let app_id = enqueue_distill_approval_tx(
                    &tx,
                    &DistillApprovalSpec {
                        approval_policy,
                        current_hhmm,
                        now_secs,
                        kind: ApprovalKind::HighRiskRuleChange,
                        title: &title,
                        affected_count: bucket.len() as u32,
                        tier: DistillationTier::Weekly,
                        action_type: "add_l0",
                        summary: &summary,
                    },
                    &mut payload,
                )?;
                if !app_id.is_empty() {
                    rollback.queued_approval_ids.push(app_id);
                    proposals_queued = proposals_queued.saturating_add(1);
                }
            } else {
                let rule_id = insert_distilled_rule_tx(
                    &tx,
                    &NewDistilledRuleSpec {
                        match_type: RuleMatchType::Domain,
                        match_value: domain,
                        account_scope: None,
                        target_category_id: &cat,
                        urgency_override: urg,
                        source: RuleSource::WeeklyDistill,
                        priority: 90,
                        run_id: &run_id,
                        now_secs,
                    },
                )?;
                let payload_json = serde_json::json!({
                    "ruleId": rule_id,
                    "matchType": "domain",
                    "matchValue": domain,
                    "targetCategoryId": cat,
                    "targetUrgency": urg,
                    "sampleMessageIds": sample_ids,
                })
                .to_string();
                insert_distill_proposal_tx(
                    &tx,
                    &DistillProposalSpec {
                        run_id: &run_id,
                        tier: DistillationTier::Weekly,
                        action_type: "add_l0",
                        summary: &format!(
                            "Weekly domain rule `{domain}` -> {cat}/{}",
                            urg.as_str()
                        ),
                        payload_json: &payload_json,
                        status: "auto_applied",
                        now_secs,
                    },
                )?;
                rollback.created_rule_ids.push(rule_id);
                rules_created = rules_created.saturating_add(1);
                enabled_rules = load_enabled_rules_tx(&tx)?;
            }
        }

        // 2. Detect failing L0 rules (`pinned = 1` MUST NEVER be disabled).
        let mut rule_hits_7d: BTreeMap<String, (u64, u64, Vec<String>)> =
            BTreeMap::new();
        for row in &rows {
            if let Some(rid) = row.rule_id.as_deref() {
                let entry = rule_hits_7d
                    .entry(rid.to_owned())
                    .or_insert_with(|| (0, 0, Vec::new()));
                entry.0 = entry.0.saturating_add(1);
                if row.was_corrected {
                    entry.1 = entry.1.saturating_add(1);
                    if entry.2.len() < 3 && !entry.2.contains(&row.message_id) {
                        entry.2.push(row.message_id.clone());
                    }
                }
            }
        }

        for rule in &enabled_rules {
            if rule.pinned {
                // Strictly skip pinned rules — never auto-disable or demote.
                continue;
            }

            let rule_corr_db: i64 = tx.query_row(
                "SELECT correction_count FROM rules WHERE id = ?1",
                params![rule.id],
                |r| r.get(0),
            )?;
            let (hits_7d, corr_7d, mut sample_ids) = rule_hits_7d
                .get(&rule.id)
                .cloned()
                .unwrap_or((0, 0, Vec::new()));
            let effective_hits = hits_7d.max(rule.hit_count);
            let effective_corr = corr_7d.max(rule_corr_db.max(0) as u64);

            if effective_corr < WEEKLY_FAILING_MIN_CORRECTIONS
                || effective_hits == 0
            {
                continue;
            }
            let error_rate = (effective_corr as f64) / (effective_hits as f64);
            if error_rate <= WEEKLY_FAILING_ERROR_RATE {
                continue;
            }

            if sample_ids.is_empty() {
                let mut sample_stmt = tx.prepare(
                    "SELECT message_id
                     FROM analysis_records
                     WHERE rule_id = ?1 AND was_corrected = 1
                     ORDER BY created_at DESC
                     LIMIT 3",
                )?;
                for id_row in sample_stmt
                    .query_map(params![rule.id], |r| r.get::<_, String>(0))?
                {
                    sample_ids.push(id_row?);
                }
            }

            let title = format!(
                "Demote failing L0 rule `{}` ({effective_corr}/{effective_hits} corrected)",
                rule.match_value
            );
            let summary = format!(
                "L0 rule `{}` (`{}`) had {effective_corr} corrections over {effective_hits} hits ({:.0}%)",
                rule.id,
                rule.match_value,
                error_rate * 100.0
            );
            let mut payload = DistillationApprovalPayload {
                proposal_type: "demote_l0".to_owned(),
                distillation_proposal_id: String::new(),
                run_id: run_id.clone(),
                match_type: None,
                match_value: None,
                account_scope: rule.account_scope.clone(),
                target_category_id: Some(rule.target_category_id.clone()),
                target_urgency: rule.target_urgency,
                rule_id: Some(rule.id.clone()),
                sender_email: None,
                message_id: sample_ids.first().cloned(),
                sample_message_ids: sample_ids.clone(),
            };
            let app_id = enqueue_distill_approval_tx(
                &tx,
                &DistillApprovalSpec {
                    approval_policy,
                    current_hhmm,
                    now_secs,
                    kind: ApprovalKind::HighRiskRuleChange,
                    title: &title,
                    affected_count: effective_corr as u32,
                    tier: DistillationTier::Weekly,
                    action_type: "demote_l0",
                    summary: &summary,
                },
                &mut payload,
            )?;
            if !app_id.is_empty() {
                rollback.queued_approval_ids.push(app_id);
                proposals_queued = proposals_queued.saturating_add(1);
            }

            // Auto-distilled non-pinned, non-Instant failing rules can also be
            // safely suspended immediately with full snapshot rollback.
            let is_auto_distilled = matches!(
                rule.source,
                HardRuleSource::DailyDistill
                    | HardRuleSource::WeeklyDistill
                    | HardRuleSource::MonthlyDistill
            );
            if is_auto_distilled && rule.resolved_urgency() != Urgency::Instant
            {
                let prev = load_rule_snapshot_tx(&tx, &rule.id)?;
                if let Some(snap) = prev {
                    tx.execute(
                        "UPDATE rules SET enabled = 0, updated_at = ?2 WHERE id = ?1",
                        params![rule.id, now_secs],
                    )?;
                    rollback.modified_rules.push(snap);
                    rules_disabled = rules_disabled.saturating_add(1);
                }
            }
        }

        // 3. Deduplicate and compact `correction_memory`.
        let compacted_count = compact_correction_memory_tx(
            &tx,
            &run_id,
            &mut rollback,
            now_secs,
        )?;

        let summary = format!(
            "Weekly distillation scanned {records_analyzed} records: created {rules_created} rules, disabled {rules_disabled} failing rules, queued {proposals_queued} proposals, compacted {compacted_count} duplicate memories"
        );
        let dto = insert_completed_run_tx(
            &tx,
            &run_id,
            DistillationTier::Weekly,
            window_start,
            now_secs,
            records_analyzed,
            rules_created,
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

pub(crate) fn load_rule_snapshot_tx(
    tx: &rusqlite::Transaction<'_>,
    rule_id: &str,
) -> Result<Option<RuleStateSnapshot>, CoreError> {
    use rusqlite::OptionalExtension;
    tx.query_row(
        "SELECT id, enabled, priority, target_category_id, urgency_override,
                pinned, updated_at
         FROM rules
         WHERE id = ?1",
        params![rule_id],
        |row| {
            let enabled_i: i64 = row.get(1)?;
            let pinned_i: i64 = row.get(5)?;
            Ok(RuleStateSnapshot {
                id: row.get(0)?,
                enabled: enabled_i != 0,
                priority: row.get(2)?,
                target_category_id: row.get(3)?,
                urgency_override: row.get(4)?,
                pinned: pinned_i != 0,
                updated_at: row.get(6)?,
            })
        },
    )
    .optional()
    .map_err(CoreError::from)
}

fn compact_correction_memory_tx(
    tx: &rusqlite::Transaction<'_>,
    run_id: &str,
    rollback: &mut DistillationRollbackSnapshot,
    now_secs: i64,
) -> Result<u32, CoreError> {
    let entries = load_active_memories_tx(tx)?;
    if entries.len() <= 1 {
        return Ok(0);
    }

    let mut groups: BTreeMap<
        (String, String, String, String),
        Vec<CorrectionMemoryRow>,
    > = BTreeMap::new();
    for entry in entries {
        let key = (
            entry.from_domain.trim().to_ascii_lowercase(),
            entry.subject_fingerprint.trim().to_ascii_lowercase(),
            entry.target_category_id.clone(),
            entry.target_urgency.clone().unwrap_or_default(),
        );
        groups.entry(key).or_default().push(entry);
    }

    let mut compacted = 0_u32;
    for (_key, mut group) in groups {
        if group.len() <= 1 {
            continue;
        }
        sort_memories_by_value(&mut group);
        let rep = &group[0];
        let dup_count = group.len() - 1;
        let new_weight =
            0.25_f64.mul_add(dup_count as f64, rep.weight).min(5.0_f64);
        if (new_weight - rep.weight).abs() > f64::EPSILON {
            rollback
                .modified_memory_weights
                .push((rep.id.clone(), rep.weight));
            tx.execute(
                "UPDATE correction_memory SET weight = ?2 WHERE id = ?1",
                params![rep.id, new_weight],
            )?;
        }
        for dup in &group[1..] {
            tx.execute(
                "UPDATE correction_memory
                 SET active = 0, compacted_into_id = ?2
                 WHERE id = ?1",
                params![dup.id, rep.id],
            )?;
            rollback.compacted_memory_ids.push(dup.id.clone());
            compacted = compacted.saturating_add(1);
        }
    }

    // Second pass if active count still exceeds `MAX_ACTIVE_CORRECTION_MEMORIES`:
    // collapse lowest-value entries within the same `(from_domain, target_category_id)`.
    let remaining = load_active_memories_tx(tx)?;
    if remaining.len() > MAX_ACTIVE_CORRECTION_MEMORIES {
        let mut excess = remaining.len() - MAX_ACTIVE_CORRECTION_MEMORIES;
        let mut by_dom_cat: BTreeMap<
            (String, String),
            Vec<CorrectionMemoryRow>,
        > = BTreeMap::new();
        for entry in remaining {
            by_dom_cat
                .entry((
                    entry.from_domain.trim().to_ascii_lowercase(),
                    entry.target_category_id.clone(),
                ))
                .or_default()
                .push(entry);
        }
        for (_key, mut group) in by_dom_cat {
            if excess == 0 {
                break;
            }
            if group.len() <= 1 {
                continue;
            }
            sort_memories_by_value(&mut group);
            let rep_id = group[0].id.clone();
            for dup in group.into_iter().skip(1) {
                if excess == 0 {
                    break;
                }
                tx.execute(
                    "UPDATE correction_memory
                     SET active = 0, compacted_into_id = ?2
                     WHERE id = ?1",
                    params![dup.id, rep_id],
                )?;
                rollback.compacted_memory_ids.push(dup.id);
                compacted = compacted.saturating_add(1);
                excess -= 1;
            }
        }
    }

    if compacted > 0 {
        let payload_json = serde_json::json!({
            "compactedMemoryIds": rollback.compacted_memory_ids,
            "compactedCount": compacted,
        })
        .to_string();
        insert_distill_proposal_tx(
            tx,
            &DistillProposalSpec {
                run_id,
                tier: DistillationTier::Weekly,
                action_type: "compact_memory",
                summary: &format!(
                    "Compacted {compacted} redundant correction_memory rows"
                ),
                payload_json: &payload_json,
                status: "auto_applied",
                now_secs,
            },
        )?;
    }

    Ok(compacted)
}

fn load_active_memories_tx(
    tx: &rusqlite::Transaction<'_>,
) -> Result<Vec<CorrectionMemoryRow>, CoreError> {
    let mut stmt = tx.prepare(
        "SELECT id, from_domain, subject_fingerprint, user_reason,
                target_category_id, target_urgency, weight, created_at
         FROM correction_memory
         WHERE active = 1
         ORDER BY created_at DESC, id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(CorrectionMemoryRow {
            id: row.get(0)?,
            from_domain: row.get(1)?,
            subject_fingerprint: row.get(2)?,
            user_reason: row.get(3)?,
            target_category_id: row.get(4)?,
            target_urgency: row.get(5)?,
            weight: row.get(6)?,
            created_at: row.get(7)?,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
}

fn sort_memories_by_value(group: &mut [CorrectionMemoryRow]) {
    group.sort_by(|a, b| {
        let a_has_note = !a.user_reason.trim().is_empty();
        let b_has_note = !b.user_reason.trim().is_empty();
        b_has_note
            .cmp(&a_has_note)
            .then_with(|| {
                b.user_reason.trim().len().cmp(&a.user_reason.trim().len())
            })
            .then_with(|| {
                b.weight
                    .partial_cmp(&a.weight)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| b.created_at.cmp(&a.created_at))
            .then_with(|| a.id.cmp(&b.id))
    });
}

fn is_informative_subject_pattern(fp: &str) -> bool {
    let trimmed = fp.trim();
    if trimmed.chars().count() < 4 {
        return false;
    }
    let meaningful_chars =
        trimmed.chars().filter(|c| c.is_alphabetic()).count();
    meaningful_chars >= 3
}
