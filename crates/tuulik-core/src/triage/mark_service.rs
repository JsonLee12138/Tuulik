//! Closed-loop triage mark service (`mark_message_triage`, `list_rules`,
//! `delete_rule`) and 30-day multi-purpose sender protection (`JSO-386`).

use std::collections::BTreeSet;

use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use super::l0_engine::compute_subject_fingerprint;
use crate::domain::{TriageSource, Urgency};
use crate::dto_phase3::{
    CorrectionMemorySummaryDto, DeleteRuleResponseDto, HardRuleMatchType,
    HardRuleSource, HardRuleSummaryDto, MarkMessageTriageRequest,
    MarkMessageTriageResponseDto, RulesListResponseDto, TriageMarkScope,
};
use crate::error::CoreError;
use crate::service::{format_unix_rfc3339, validate_message_id};
use crate::storage::Storage;

const THIRTY_DAYS_SECS: i64 = 30 * 24 * 60 * 60;

struct MarkTargetMessage {
    account_id: String,
    from_email: String,
    from_domain: String,
    list_id: Option<String>,
    subject: String,
    prev_category_id: String,
    prev_urgency_raw: String,
}

impl Storage {
    /// Phase 3A Contract #4: `list_rules` returning all persisted L0 hard rules
    /// and active semantic correction memories.
    pub fn list_rules_and_memories(
        &self,
    ) -> Result<RulesListResponseDto, CoreError> {
        let hard_rules = self.query_hard_rules(true)?;
        let correction_memories = self.query_correction_memories()?;

        Ok(RulesListResponseDto {
            hard_rules,
            correction_memories,
        })
    }

    pub(crate) fn query_hard_rules(
        &self,
        enabled_only: bool,
    ) -> Result<Vec<HardRuleSummaryDto>, CoreError> {
        let sql = if enabled_only {
            "SELECT
                id, match_type, match_value, target_category_id,
                urgency_override, source, hit_count, enabled, created_at
             FROM rules
             WHERE enabled = 1
             ORDER BY created_at DESC, id ASC"
        } else {
            "SELECT
                id, match_type, match_value, target_category_id,
                urgency_override, source, hit_count, enabled, created_at
             FROM rules
             ORDER BY enabled DESC, created_at DESC, id ASC"
        };
        let mut rule_stmt = self.conn.prepare(sql)?;
        let rule_rows = rule_stmt.query_map([], |row| {
            let mt_raw: String = row.get(1)?;
            let urg_raw: Option<String> = row.get(4)?;
            let src_raw: String = row.get(5)?;
            let hit_i64: i64 = row.get(6)?;
            let enabled_i64: i64 = row.get(7)?;
            let created_epoch: i64 = row.get(8)?;

            let Some(match_type) = HardRuleMatchType::from_db(&mt_raw) else {
                return Ok(None);
            };
            let target_urgency = urg_raw
                .as_deref()
                .filter(|s| !s.is_empty())
                .and_then(Urgency::from_db);
            let source = HardRuleSource::from_db(&src_raw)
                .unwrap_or(HardRuleSource::UserMark);

            Ok(Some(HardRuleSummaryDto {
                id: row.get(0)?,
                match_type,
                match_value: row.get(2)?,
                target_category_id: row.get(3)?,
                target_urgency,
                source,
                hit_count: hit_i64.max(0) as u64,
                enabled: enabled_i64 != 0,
                created_at: format_unix_rfc3339(created_epoch),
            }))
        })?;
        let mut hard_rules = Vec::new();
        for item in rule_rows {
            if let Some(rule) = item? {
                hard_rules.push(rule);
            }
        }
        Ok(hard_rules)
    }

    pub(crate) fn query_correction_memories(
        &self,
    ) -> Result<Vec<CorrectionMemorySummaryDto>, CoreError> {
        let mut mem_stmt = self.conn.prepare(
            "SELECT
                id, from_domain, subject_fingerprint, prev_category_id,
                target_category_id, target_urgency, user_reason, created_at
             FROM correction_memory
             WHERE active = 1
             ORDER BY created_at DESC, id ASC",
        )?;
        let mem_rows = mem_stmt.query_map([], |row| {
            let urg_raw: Option<String> = row.get(5)?;
            let note_raw: String = row.get(6)?;
            let created_epoch: i64 = row.get(7)?;
            let corrected_urgency = urg_raw
                .as_deref()
                .filter(|s| !s.is_empty())
                .and_then(Urgency::from_db);
            let user_note = (!note_raw.trim().is_empty()).then_some(note_raw);
            Ok(CorrectionMemorySummaryDto {
                id: row.get(0)?,
                sender_domain: row.get(1)?,
                subject_pattern: row.get(2)?,
                original_category_id: row.get(3)?,
                corrected_category_id: row.get(4)?,
                corrected_urgency,
                user_note,
                created_at: format_unix_rfc3339(created_epoch),
            })
        })?;
        mem_rows
            .collect::<Result<Vec<_>, _>>()
            .map_err(CoreError::from)
    }

    /// Phase 3A Contract #5: `mark_message_triage` closed-loop override with
    /// 30-day multi-purpose sender protection, `analysis_records.was_corrected`
    /// update, optional L0 rule or semantic memory creation, and audit trail.
    pub fn mark_message_triage(
        &mut self,
        req: &MarkMessageTriageRequest,
        now_secs: i64,
    ) -> Result<MarkMessageTriageResponseDto, CoreError> {
        let message_id = validate_message_id(&req.message_id)?;
        let category_id = req.category_id.trim();
        if category_id.is_empty() {
            return Err(CoreError::InvalidInput(
                "categoryId must not be empty".to_owned(),
            ));
        }

        let clean_user_note = req
            .user_note
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        if let Some(note) = &clean_user_note
            && note.chars().count() > 500
        {
            return Err(CoreError::InvalidInput(
                "userNote exceeds 500 characters".to_owned(),
            ));
        }

        let tx = self.conn.transaction()?;

        // 1. Validate category exists and resolve its default urgency.
        let cat_default_urg_raw: String = tx
            .query_row(
                "SELECT default_urgency FROM categories WHERE id = ?1",
                params![category_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| {
                CoreError::InvalidInput(format!(
                    "unknown categoryId `{category_id}`"
                ))
            })?;
        let category_default_urgency =
            Urgency::from_db(&cat_default_urg_raw).unwrap_or(Urgency::Digest);
        let effective_urgency = req.urgency.unwrap_or(category_default_urgency);

        // 2. Load target message metadata.
        let msg_row: Option<MarkTargetMessage> = tx
            .query_row(
                "SELECT account_id, from_email, from_domain, list_id, subject,
                        category_id, urgency
                 FROM messages
                 WHERE id = ?1 AND is_deleted_local = 0",
                params![message_id],
                |r| {
                    Ok(MarkTargetMessage {
                        account_id: r.get(0)?,
                        from_email: r.get(1)?,
                        from_domain: r.get(2)?,
                        list_id: r.get(3)?,
                        subject: r.get(4)?,
                        prev_category_id: r.get(5)?,
                        prev_urgency_raw: r.get(6)?,
                    })
                },
            )
            .optional()?;
        let MarkTargetMessage {
            account_id,
            from_email,
            from_domain,
            list_id: msg_list_id,
            subject,
            prev_category_id,
            prev_urgency_raw,
        } = msg_row.ok_or_else(|| {
            CoreError::NotFound(format!("message `{message_id}`"))
        })?;
        let prev_urgency =
            Urgency::from_db(&prev_urgency_raw).unwrap_or(Urgency::Digest);

        let sender_lc = from_email.trim().to_ascii_lowercase();
        let domain_lc = from_domain.trim().to_ascii_lowercase();
        let subject_fp = compute_subject_fingerprint(&subject);

        // 3. Multi-purpose sender protection: detect >= 2 distinct categories
        //    across past 30 days for this sender before creating a senderRule.
        let since_30d = now_secs.saturating_sub(THIRTY_DAYS_SECS);
        let distinct_cats = count_distinct_sender_categories_tx(
            &tx,
            &sender_lc,
            message_id,
            since_30d,
            category_id,
        )?;
        let multi_purpose_sender_warning = if req.scope
            == TriageMarkScope::SenderRule
            && distinct_cats >= 2
        {
            Some(format!(
                "发件人 `{from_email}` 近 30 天内出现过 {distinct_cats} 种不同分类，固化发件人硬规则可能误伤其它类型邮件，建议改用「语义记忆」按主题区分。"
            ))
        } else {
            None
        };

        // 4. Update message classification, urgency, and triage_source.
        tx.execute(
            "UPDATE messages
             SET category_id = ?2,
                 urgency = ?3,
                 merge_eligible = ?4,
                 triage_source = ?5,
                 triage_confidence = 1.0,
                 subject_fingerprint = ?6
             WHERE id = ?1",
            params![
                message_id,
                category_id,
                effective_urgency.as_str(),
                i32::from(effective_urgency == Urgency::Digest),
                TriageSource::UserMark.as_str(),
                subject_fp,
            ],
        )?;

        // 5. Mark existing analysis_records rows as corrected (or insert one
        //    if this message had no prior analysis record) and increment
        //    `rules.correction_count` for any uncorrected rule hits.
        let uncorrected_rule_ids: Vec<String> = {
            let mut stmt = tx.prepare(
                "SELECT DISTINCT rule_id
                 FROM analysis_records
                 WHERE message_id = ?1
                   AND was_corrected = 0
                   AND rule_id IS NOT NULL",
            )?;
            let rows =
                stmt.query_map(params![message_id], |r| r.get::<_, String>(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        for rid in &uncorrected_rule_ids {
            tx.execute(
                "UPDATE rules
                 SET correction_count = correction_count + 1,
                     updated_at = ?2
                 WHERE id = ?1",
                params![rid, now_secs],
            )?;
        }

        let updated_records = tx.execute(
            "UPDATE analysis_records
             SET was_corrected = 1,
                 corrected_category = ?2,
                 corrected_urgency = ?3
             WHERE message_id = ?1",
            params![message_id, category_id, effective_urgency.as_str()],
        )?;
        if updated_records == 0 {
            let anl_id = format!("anl-{}", Uuid::new_v4());
            tx.execute(
                "INSERT INTO analysis_records (
                    id, message_id, account_id, from_email, from_domain,
                    list_id, subject_fingerprint, source, predicted_category,
                    predicted_urgency, confidence, was_corrected,
                    corrected_category, corrected_urgency, created_at
                 ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 1.0, 1, ?11, ?12,
                    ?13
                 )",
                params![
                    anl_id,
                    message_id,
                    account_id,
                    from_email,
                    from_domain,
                    msg_list_id,
                    subject_fp,
                    TriageSource::UserMark.as_str(),
                    prev_category_id,
                    prev_urgency.as_str(),
                    category_id,
                    effective_urgency.as_str(),
                    now_secs,
                ],
            )?;
        }

        // 6. Apply scope-specific learning artifact (L0 rule or semantic memory).
        let mut created_rule_id = None;
        let mut created_memory_id = None;

        match req.scope {
            TriageMarkScope::SingleMessage => {}
            TriageMarkScope::SenderRule => {
                // Supersede any existing active global sender rule for the
                // same sender so re-marking replaces the prior rule cleanly.
                tx.execute(
                    "UPDATE rules
                     SET enabled = 0, updated_at = ?2
                     WHERE match_type = 'sender'
                       AND LOWER(match_value) = ?1
                       AND account_scope IS NULL
                       AND enabled = 1",
                    params![sender_lc, now_secs],
                )?;
                let rule_id = format!("rule-{}", Uuid::new_v4());
                let pinned = req.urgency == Some(Urgency::Silent);
                tx.execute(
                    "INSERT INTO rules (
                        id, match_type, match_value, account_scope,
                        target_category_id, urgency_override, source, pinned,
                        priority, hit_count, correction_count, enabled,
                        created_at, updated_at
                     ) VALUES (
                        ?1, 'sender', ?2, NULL, ?3, ?4, 'user_mark', ?5,
                        200, 0, 0, 1, ?6, ?6
                     )",
                    params![
                        rule_id,
                        sender_lc,
                        category_id,
                        req.urgency.map(Urgency::as_str),
                        i32::from(pinned),
                        now_secs,
                    ],
                )?;
                created_rule_id = Some(rule_id);
            }
            TriageMarkScope::DomainRule => {
                // Supersede any existing active global domain rule for the
                // same domain so re-marking replaces the prior rule cleanly.
                tx.execute(
                    "UPDATE rules
                     SET enabled = 0, updated_at = ?2
                     WHERE match_type = 'domain'
                       AND LOWER(match_value) = ?1
                       AND account_scope IS NULL
                       AND enabled = 1",
                    params![domain_lc, now_secs],
                )?;
                let rule_id = format!("rule-{}", Uuid::new_v4());
                let pinned = req.urgency == Some(Urgency::Silent);
                tx.execute(
                    "INSERT INTO rules (
                        id, match_type, match_value, account_scope,
                        target_category_id, urgency_override, source, pinned,
                        priority, hit_count, correction_count, enabled,
                        created_at, updated_at
                     ) VALUES (
                        ?1, 'domain', ?2, NULL, ?3, ?4, 'user_mark', ?5,
                        150, 0, 0, 1, ?6, ?6
                     )",
                    params![
                        rule_id,
                        domain_lc,
                        category_id,
                        req.urgency.map(Urgency::as_str),
                        i32::from(pinned),
                        now_secs,
                    ],
                )?;
                created_rule_id = Some(rule_id);
            }
            TriageMarkScope::SemanticMemory => {
                let mem_id = format!("mem-{}", Uuid::new_v4());
                tx.execute(
                    "INSERT INTO correction_memory (
                        id, from_email, from_domain, subject_fingerprint,
                        user_reason, prev_category_id, target_category_id,
                        target_urgency, weight, active, created_at
                     ) VALUES (
                        ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1.0, 1, ?9
                     )",
                    params![
                        mem_id,
                        from_email,
                        domain_lc,
                        subject_fp,
                        clean_user_note.as_deref().unwrap_or(""),
                        prev_category_id,
                        category_id,
                        req.urgency.map(Urgency::as_str),
                        now_secs,
                    ],
                )?;
                created_memory_id = Some(mem_id);
            }
        }

        // 7. Write audit log entry.
        let audit_id = Uuid::new_v4().to_string();
        let detail_json = serde_json::json!({
            "messageId": message_id,
            "previousCategoryId": prev_category_id,
            "categoryId": category_id,
            "urgency": req.urgency,
            "effectiveUrgency": effective_urgency,
            "scope": req.scope,
            "createdRuleId": created_rule_id,
            "createdMemoryId": created_memory_id,
            "multiPurposeSenderWarning": multi_purpose_sender_warning,
        })
        .to_string();
        tx.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
             ) VALUES (?1, 'gui_user', 'triage.mark', 1, 0, ?2, ?3)",
            params![audit_id, detail_json, now_secs],
        )?;

        tx.commit()?;

        Ok(MarkMessageTriageResponseDto {
            message_id: message_id.to_owned(),
            category_id: category_id.to_owned(),
            urgency: req.urgency,
            scope: req.scope,
            created_rule_id,
            created_memory_id,
            multi_purpose_sender_warning,
        })
    }

    /// Phase 3A Contract #6: `delete_rule` (one-click undo/delete for an L0
    /// hard rule or semantic correction memory, with audit log entry).
    pub fn delete_rule_with_audit(
        &mut self,
        rule_id: &str,
        now_secs: i64,
    ) -> Result<DeleteRuleResponseDto, CoreError> {
        let trimmed = rule_id.trim();
        if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
            return Err(CoreError::InvalidInput(
                "ruleId must be non-empty without control characters"
                    .to_owned(),
            ));
        }

        let tx = self.conn.transaction()?;
        let mut deleted_kind = "rule";
        let mut affected =
            tx.execute("DELETE FROM rules WHERE id = ?1", params![trimmed])?;
        if affected == 0 {
            affected = tx.execute(
                "DELETE FROM correction_memory WHERE id = ?1",
                params![trimmed],
            )?;
            if affected > 0 {
                deleted_kind = "correction_memory";
            }
        }
        let deleted = affected > 0;

        let audit_id = Uuid::new_v4().to_string();
        let detail_json = serde_json::json!({
            "ruleId": trimmed,
            "kind": deleted_kind,
            "deleted": deleted,
        })
        .to_string();
        tx.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
             ) VALUES (?1, 'gui_user', 'triage.delete_rule', ?2, 0, ?3, ?4)",
            params![
                audit_id,
                i64::from(u32::from(deleted)),
                detail_json,
                now_secs
            ],
        )?;
        tx.commit()?;

        Ok(DeleteRuleResponseDto { deleted })
    }
}

fn count_distinct_sender_categories_tx(
    tx: &rusqlite::Transaction<'_>,
    sender_lower: &str,
    target_message_id: &str,
    since_epoch: i64,
    new_category_id: &str,
) -> Result<usize, CoreError> {
    let mut cats = BTreeSet::new();
    cats.insert(new_category_id.to_owned());
    {
        let mut stmt = tx.prepare(
            "SELECT DISTINCT category_id
             FROM messages
             WHERE LOWER(from_email) = ?1
               AND id != ?2
               AND received_at >= ?3
               AND is_deleted_local = 0",
        )?;
        let rows = stmt.query_map(
            params![sender_lower, target_message_id, since_epoch],
            |r| r.get::<_, String>(0),
        )?;
        for row in rows {
            cats.insert(row?);
        }
    }
    {
        let mut stmt = tx.prepare(
            "SELECT DISTINCT COALESCE(corrected_category, predicted_category)
             FROM analysis_records
             WHERE LOWER(from_email) = ?1
               AND message_id != ?2
               AND created_at >= ?3",
        )?;
        let rows = stmt.query_map(
            params![sender_lower, target_message_id, since_epoch],
            |r| r.get::<_, String>(0),
        )?;
        for row in rows {
            cats.insert(row?);
        }
    }
    Ok(cats.len())
}
