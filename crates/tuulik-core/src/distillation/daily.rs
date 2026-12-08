//! Daily tactical rule distillation (`tier = "daily"`, 0 tokens).
//!
//! Scans the last 24h of `analysis_records` + user corrections, discovers
//! high-frequency consistent `sender` / `list_id` / `domain` buckets, blocks
//! multi-purpose senders/domains (`>= 2` distinct categories in 30d), routes
//! high-risk urgency transitions (`Instant` <-> `Silent` or silencing non-silent
//! categories) into `approval_queue`, and records a full rollback snapshot.

use std::collections::{BTreeMap, BTreeSet};

use uuid::Uuid;

use super::{
    DAILY_MIN_CONFIDENCE, DAILY_MIN_SAMPLES, DistillApprovalSpec,
    DistillProposalSpec, DistillationApprovalPayload,
    DistillationRollbackSnapshot, LedgerAnalysisRow, NewDistilledRuleSpec,
    SECONDS_PER_DAY, category_default_urgency_tx, enqueue_distill_approval_tx,
    has_enabled_matching_rule, insert_completed_run_tx,
    insert_distill_proposal_tx, insert_distilled_rule_tx,
    insert_running_run_tx, is_high_risk_rule_change, is_multipurpose_in_30d_tx,
    is_zh_locale, load_analysis_rows_in_window, load_enabled_rules_tx,
};
use crate::approval::BatchedApprovalPolicy;
use crate::domain::{
    ApprovalKind, DistillationTier, RuleMatchType, RuleSource, TriageSource,
    Urgency,
};
use crate::dto_phase3b_4a::DistillationRunSummaryDto;
use crate::error::CoreError;
use crate::storage::Storage;

impl Storage {
    pub(crate) fn run_daily_distillation(
        &mut self,
        approval_policy: &BatchedApprovalPolicy,
        current_hhmm: &str,
        now_secs: i64,
        locale: Option<&str>,
    ) -> Result<DistillationRunSummaryDto, CoreError> {
        let window_start = now_secs.saturating_sub(SECONDS_PER_DAY);
        let since_30d = now_secs.saturating_sub(30 * SECONDS_PER_DAY);
        let run_id = format!("run-{}", Uuid::new_v4());

        let tx = self.conn.transaction()?;
        insert_running_run_tx(
            &tx,
            &run_id,
            DistillationTier::Daily,
            window_start,
            now_secs,
            now_secs,
        )?;
        let rows = load_analysis_rows_in_window(&tx, window_start, now_secs)?;
        let records_analyzed = rows.len() as u64;
        let mut enabled_rules = load_enabled_rules_tx(&tx)?;

        let mut rollback = DistillationRollbackSnapshot::default();
        let mut rules_created = 0_u32;
        let mut proposals_queued = 0_u32;
        let mut blocked_multipurpose = 0_u32;

        // Collect candidate non-L0 (or user-corrected) rows grouped by sender,
        // list_id, and domain.
        let mut sender_buckets: BTreeMap<String, Vec<&LedgerAnalysisRow>> =
            BTreeMap::new();
        let mut list_buckets: BTreeMap<String, Vec<&LedgerAnalysisRow>> =
            BTreeMap::new();
        let mut domain_buckets: BTreeMap<String, Vec<&LedgerAnalysisRow>> =
            BTreeMap::new();

        for row in &rows {
            let eligible_source = matches!(
                row.source,
                TriageSource::L1Decision
                    | TriageSource::L2Llm
                    | TriageSource::UserMark
            ) || row.was_corrected;
            if !eligible_source {
                continue;
            }
            let sender = row.from_email.trim().to_ascii_lowercase();
            if !sender.is_empty() {
                sender_buckets.entry(sender).or_default().push(row);
            }
            if let Some(lid) = row.list_id.as_deref() {
                let lid_lc = lid.trim().to_ascii_lowercase();
                if !lid_lc.is_empty() {
                    list_buckets.entry(lid_lc).or_default().push(row);
                }
            }
            let domain = row.from_domain.trim().to_ascii_lowercase();
            if !domain.is_empty() {
                domain_buckets.entry(domain).or_default().push(row);
            }
        }

        let mut handled_senders: BTreeSet<String> = BTreeSet::new();

        // 1. Sender candidates.
        for (sender, bucket) in &sender_buckets {
            if let Some(ConsistentBucketEval {
                category_id: cat,
                urgency: urg,
                avg_confidence: avg_conf,
                historical_urgencies: hist_urgs,
                sample_ids,
            }) = evaluate_consistent_bucket(bucket, DAILY_MIN_SAMPLES)
            {
                if is_multipurpose_in_30d_tx(
                    &tx,
                    RuleMatchType::Sender,
                    sender,
                    since_30d,
                    now_secs,
                )? {
                    blocked_multipurpose =
                        blocked_multipurpose.saturating_add(1);
                    handled_senders.insert(sender.clone());
                    continue;
                }
                let sample_domain =
                    bucket.first().map(|r| r.from_domain.as_str());
                if has_enabled_matching_rule(
                    &enabled_rules,
                    RuleMatchType::Sender,
                    sender,
                    Some(sender),
                    sample_domain,
                    None,
                    None,
                ) {
                    handled_senders.insert(sender.clone());
                    continue;
                }

                let Some(cat_default_urg) =
                    category_default_urgency_tx(&tx, &cat)?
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
                        "Daily distillation: sender `{sender}` -> {cat} ({})",
                        urg.as_str()
                    );
                    let summary = format!(
                        "High-risk rule proposal for `{sender}` ({} samples, avg confidence {avg_conf:.2}) -> {cat}/{}",
                        bucket.len(),
                        urg.as_str()
                    );
                    let mut payload = DistillationApprovalPayload {
                        proposal_type: "add_l0".to_owned(),
                        distillation_proposal_id: String::new(),
                        run_id: run_id.clone(),
                        match_type: Some(RuleMatchType::Sender),
                        match_value: Some(sender.clone()),
                        account_scope: None,
                        target_category_id: Some(cat.clone()),
                        target_urgency: Some(urg),
                        rule_id: None,
                        sender_email: Some(sender.clone()),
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
                            tier: DistillationTier::Daily,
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
                            match_type: RuleMatchType::Sender,
                            match_value: sender,
                            account_scope: None,
                            target_category_id: &cat,
                            urgency_override: urg,
                            source: RuleSource::DailyDistill,
                            priority: 100,
                            run_id: &run_id,
                            now_secs,
                        },
                    )?;
                    let payload_json = serde_json::json!({
                        "ruleId": rule_id,
                        "matchType": "sender",
                        "matchValue": sender,
                        "targetCategoryId": cat,
                        "targetUrgency": urg,
                        "sampleMessageIds": sample_ids,
                    })
                    .to_string();
                    insert_distill_proposal_tx(
                        &tx,
                        &DistillProposalSpec {
                            run_id: &run_id,
                            tier: DistillationTier::Daily,
                            action_type: "add_l0",
                            summary: &format!(
                                "Auto-solidified sender rule `{sender}` -> {cat}/{}",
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
                handled_senders.insert(sender.clone());
            }
        }

        // 2. List-Id candidates (for messages not already covered by a sender
        //    rule).
        for (list_id, bucket) in &list_buckets {
            let remaining: Vec<&LedgerAnalysisRow> = bucket
                .iter()
                .copied()
                .filter(|r| {
                    !handled_senders
                        .contains(&r.from_email.trim().to_ascii_lowercase())
                })
                .collect();
            if let Some(ConsistentBucketEval {
                category_id: cat,
                urgency: urg,
                avg_confidence: avg_conf,
                historical_urgencies: hist_urgs,
                sample_ids,
            }) = evaluate_consistent_bucket(&remaining, DAILY_MIN_SAMPLES)
            {
                if is_multipurpose_in_30d_tx(
                    &tx,
                    RuleMatchType::ListId,
                    list_id,
                    since_30d,
                    now_secs,
                )? {
                    blocked_multipurpose =
                        blocked_multipurpose.saturating_add(1);
                    continue;
                }
                if has_enabled_matching_rule(
                    &enabled_rules,
                    RuleMatchType::ListId,
                    list_id,
                    None,
                    None,
                    Some(list_id),
                    None,
                ) {
                    continue;
                }
                let Some(cat_default_urg) =
                    category_default_urgency_tx(&tx, &cat)?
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
                        "Daily distillation: list `{list_id}` -> {cat} ({})",
                        urg.as_str()
                    );
                    let summary = format!(
                        "High-risk List-Id proposal `{list_id}` ({} samples, avg confidence {avg_conf:.2})",
                        remaining.len()
                    );
                    let mut payload = DistillationApprovalPayload {
                        proposal_type: "add_l0".to_owned(),
                        distillation_proposal_id: String::new(),
                        run_id: run_id.clone(),
                        match_type: Some(RuleMatchType::ListId),
                        match_value: Some(list_id.clone()),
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
                            affected_count: remaining.len() as u32,
                            tier: DistillationTier::Daily,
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
                            match_type: RuleMatchType::ListId,
                            match_value: list_id,
                            account_scope: None,
                            target_category_id: &cat,
                            urgency_override: urg,
                            source: RuleSource::DailyDistill,
                            priority: 95,
                            run_id: &run_id,
                            now_secs,
                        },
                    )?;
                    let payload_json = serde_json::json!({
                        "ruleId": rule_id,
                        "matchType": "listId",
                        "matchValue": list_id,
                        "targetCategoryId": cat,
                        "targetUrgency": urg,
                        "sampleMessageIds": sample_ids,
                    })
                    .to_string();
                    insert_distill_proposal_tx(
                        &tx,
                        &DistillProposalSpec {
                            run_id: &run_id,
                            tier: DistillationTier::Daily,
                            action_type: "add_l0",
                            summary: &format!(
                                "Auto-solidified List-Id rule `{list_id}` -> {cat}/{}",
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
                for row in &remaining {
                    handled_senders
                        .insert(row.from_email.trim().to_ascii_lowercase());
                }
            }
        }

        // 3. Domain candidates (for domains with >= 2 distinct senders not
        //    already handled by sender rules).
        for (domain, bucket) in &domain_buckets {
            let remaining: Vec<&LedgerAnalysisRow> = bucket
                .iter()
                .copied()
                .filter(|r| {
                    !handled_senders
                        .contains(&r.from_email.trim().to_ascii_lowercase())
                })
                .collect();
            let distinct_senders: BTreeSet<String> = remaining
                .iter()
                .map(|r| r.from_email.trim().to_ascii_lowercase())
                .collect();
            if distinct_senders.len() < 2 {
                continue;
            }
            if let Some(ConsistentBucketEval {
                category_id: cat,
                urgency: urg,
                avg_confidence: avg_conf,
                historical_urgencies: hist_urgs,
                sample_ids,
            }) = evaluate_consistent_bucket(&remaining, DAILY_MIN_SAMPLES)
            {
                if is_multipurpose_in_30d_tx(
                    &tx,
                    RuleMatchType::Domain,
                    domain,
                    since_30d,
                    now_secs,
                )? {
                    blocked_multipurpose =
                        blocked_multipurpose.saturating_add(1);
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
                let Some(cat_default_urg) =
                    category_default_urgency_tx(&tx, &cat)?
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
                        "Daily distillation: domain `{domain}` -> {cat} ({})",
                        urg.as_str()
                    );
                    let summary = format!(
                        "High-risk domain proposal `{domain}` ({} samples, avg confidence {avg_conf:.2})",
                        remaining.len()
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
                            affected_count: remaining.len() as u32,
                            tier: DistillationTier::Daily,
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
                            source: RuleSource::DailyDistill,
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
                            tier: DistillationTier::Daily,
                            action_type: "add_l0",
                            summary: &format!(
                                "Auto-solidified domain rule `{domain}` -> {cat}/{}",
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
                for row in &remaining {
                    handled_senders
                        .insert(row.from_email.trim().to_ascii_lowercase());
                }
            }
        }

        let summary = if is_zh_locale(locale) {
            format!(
                "日蒸馏已扫描 {records_analyzed} 条记录：新增 {rules_created} 条低风险规则，入队 {proposals_queued} 条高风险审批建议，拦截 {blocked_multipurpose} 个多用途发件组"
            )
        } else {
            format!(
                "Daily distillation scanned {records_analyzed} records: created {rules_created} low-risk L0 rules, queued {proposals_queued} high-risk proposals, blocked {blocked_multipurpose} multi-purpose buckets"
            )
        };
        let dto = insert_completed_run_tx(
            &tx,
            &run_id,
            DistillationTier::Daily,
            window_start,
            now_secs,
            records_analyzed,
            rules_created,
            0,
            proposals_queued,
            &summary,
            &rollback,
            now_secs,
        )?;
        tx.commit()?;
        Ok(dto)
    }
}

pub(crate) struct ConsistentBucketEval {
    pub category_id: String,
    pub urgency: Urgency,
    pub avg_confidence: f64,
    pub historical_urgencies: Vec<Urgency>,
    pub sample_ids: Vec<String>,
}

pub(crate) fn evaluate_consistent_bucket(
    bucket: &[&LedgerAnalysisRow],
    min_samples: usize,
) -> Option<ConsistentBucketEval> {
    if bucket.len() < min_samples {
        return None;
    }
    let first_cat = &bucket[0].effective_category;
    let first_urg = bucket[0].effective_urgency;
    if !bucket.iter().all(|r| {
        r.effective_category == *first_cat && r.effective_urgency == first_urg
    }) {
        return None;
    }

    let mut conf_sum = 0.0_f64;
    let mut conf_count = 0_usize;
    let mut hist_urgs = Vec::with_capacity(bucket.len());
    let mut sample_ids = Vec::with_capacity(bucket.len().min(5));

    for row in bucket {
        hist_urgs.push(row.predicted_urgency);
        hist_urgs.push(row.effective_urgency);
        if sample_ids.len() < 5 && !sample_ids.contains(&row.message_id) {
            sample_ids.push(row.message_id.clone());
        }
        if !row.was_corrected && row.source != TriageSource::UserMark {
            if !row.confidence.is_finite()
                || row.confidence < DAILY_MIN_CONFIDENCE
            {
                return None;
            }
            conf_sum += row.confidence;
            conf_count += 1;
        }
    }

    let avg_conf = if conf_count > 0 {
        conf_sum / (conf_count as f64)
    } else {
        1.0
    };
    if avg_conf < DAILY_MIN_CONFIDENCE {
        return None;
    }

    Some(ConsistentBucketEval {
        category_id: first_cat.clone(),
        urgency: first_urg,
        avg_confidence: avg_conf,
        historical_urgencies: hist_urgs,
        sample_ids,
    })
}
