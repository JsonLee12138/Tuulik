//! `SQLite` DAO methods for the 3-layer triage pipeline (L0 rules, hit count
//! updates, prompt inputs, and atomic message + `analysis_records` updates).

use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use super::{Storage, parse_db_enum};
use crate::domain::{TriageSource, Urgency};
use crate::dto_phase3::{HardRuleMatchType, HardRuleSource};
use crate::error::CoreError;
use crate::triage::{
    CategoryPromptRecord, CorrectionMemoryRecord, EnabledHardRule, L0EvalInput,
    L0RuleMatch, TriageMessageSnapshot, TriagePersistenceUpdate,
    evaluate_l0_rules,
};

impl Storage {
    /// Load all enabled L0 hard rules joined with their target category's
    /// default urgency.
    pub fn list_enabled_hard_rules(
        &self,
    ) -> Result<Vec<EnabledHardRule>, CoreError> {
        let mut stmt = self.conn.prepare(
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
            let urg_override_raw: Option<String> = row.get(5)?;
            let cat_urg_raw: String = row.get(6)?;
            let src_raw: String = row.get(7)?;
            let pinned_int: i64 = row.get(8)?;
            let hit_i64: i64 = row.get(10)?;

            let Some(match_type) = HardRuleMatchType::from_db(&mt_raw) else {
                // Skip non-L0 legacy match types like `header` cleanly via
                // fallback conversion below.
                return Ok(None);
            };
            let target_urgency = match urg_override_raw {
                Some(raw) if !raw.is_empty() => {
                    Some(parse_db_enum(5, &raw, Urgency::from_db)?)
                }
                _ => None,
            };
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

    /// Evaluate enabled L0 hard rules against `input` and atomically increment
    /// `rules.hit_count` when a rule matches.
    pub fn evaluate_and_record_l0_rule(
        &self,
        input: &L0EvalInput<'_>,
        now_secs: i64,
    ) -> Result<Option<L0RuleMatch>, CoreError> {
        let rules = self.list_enabled_hard_rules()?;
        let Some(hit) = evaluate_l0_rules(&rules, input) else {
            return Ok(None);
        };
        self.conn.execute(
            "UPDATE rules
             SET hit_count = hit_count + 1, updated_at = ?2
             WHERE id = ?1",
            params![hit.rule_id, now_secs],
        )?;
        Ok(Some(hit))
    }

    /// List category natural-language prompt specifications ordered by
    /// `sort_order`.
    pub fn list_categories_for_prompt(
        &self,
    ) -> Result<Vec<CategoryPromptRecord>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, description_prompt, default_urgency
             FROM categories
             ORDER BY sort_order ASC, name ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let urg_raw: String = row.get(3)?;
            Ok(CategoryPromptRecord {
                id: row.get(0)?,
                name: row.get(1)?,
                description_prompt: row.get(2)?,
                default_urgency: parse_db_enum(3, &urg_raw, Urgency::from_db)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Fetch a category's name and default urgency by `category_id`.
    pub fn get_category_meta(
        &self,
        category_id: &str,
    ) -> Result<Option<(String, Urgency)>, CoreError> {
        self.conn
            .query_row(
                "SELECT name, default_urgency
                 FROM categories
                 WHERE id = ?1",
                params![category_id],
                |row| {
                    let urg_raw: String = row.get(1)?;
                    Ok((
                        row.get(0)?,
                        parse_db_enum(1, &urg_raw, Urgency::from_db)?,
                    ))
                },
            )
            .optional()
            .map_err(CoreError::from)
    }

    /// List active `correction_memory` records for Top-K few-shot prompt recall.
    pub fn list_active_correction_memories(
        &self,
    ) -> Result<Vec<CorrectionMemoryRecord>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT
                id, from_domain, subject_fingerprint, prev_category_id,
                target_category_id, target_urgency, user_reason, created_at
             FROM correction_memory
             WHERE active = 1
             ORDER BY created_at DESC, id ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let urg_raw: Option<String> = row.get(5)?;
            let target_urgency = match urg_raw {
                Some(raw) if !raw.is_empty() => {
                    Some(parse_db_enum(5, &raw, Urgency::from_db)?)
                }
                _ => None,
            };
            Ok(CorrectionMemoryRecord {
                id: row.get(0)?,
                from_domain: row.get(1)?,
                subject_fingerprint: row.get(2)?,
                prev_category_id: row.get(3)?,
                target_category_id: row.get(4)?,
                target_urgency,
                user_reason: row.get(6)?,
                created_at: row.get(7)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Load a single message snapshot by `message_id` for triage evaluation.
    pub fn get_message_for_triage(
        &self,
        message_id: &str,
    ) -> Result<Option<TriageMessageSnapshot>, CoreError> {
        self.conn
            .query_row(
                "SELECT
                    m.id, m.account_id, m.remote_uid, m.from_email, m.from_domain,
                    m.list_id, m.subject, m.body_text, m.category_id, m.urgency,
                    m.triage_source, m.received_at,
                    a.email, m.reply_to_email, m.list_unsubscribe
                 FROM messages m
                 LEFT JOIN accounts a ON a.id = m.account_id
                 WHERE m.id = ?1 AND m.is_deleted_local = 0",
                params![message_id],
                map_triage_snapshot_row,
            )
            .optional()
            .map_err(CoreError::from)
    }

    /// Load messages for an account matching `(remote_folder, remote_uids)`
    /// arrived in a sync batch (prevents cross-folder UID collisions).
    pub fn list_messages_for_triage_by_folder_uids(
        &self,
        account_id: &str,
        remote_folder: &str,
        remote_uids: &[u32],
    ) -> Result<Vec<TriageMessageSnapshot>, CoreError> {
        if remote_uids.is_empty() {
            return Ok(Vec::new());
        }
        let folder = if remote_folder.trim().is_empty() {
            "INBOX"
        } else {
            remote_folder.trim()
        };
        let mut out = Vec::with_capacity(remote_uids.len());
        let mut stmt = self.conn.prepare(
            "SELECT
                m.id, m.account_id, m.remote_uid, m.from_email, m.from_domain,
                m.list_id, m.subject, m.body_text, m.category_id, m.urgency,
                m.triage_source, m.received_at,
                a.email, m.reply_to_email, m.list_unsubscribe
             FROM messages m
             LEFT JOIN accounts a ON a.id = m.account_id
             WHERE m.account_id = ?1
               AND m.remote_folder = ?2
               AND m.remote_uid = ?3
               AND m.is_deleted_local = 0",
        )?;
        for &uid in remote_uids {
            if let Some(msg) = stmt
                .query_row(
                    params![account_id, folder, i64::from(uid)],
                    map_triage_snapshot_row,
                )
                .optional()?
            {
                out.push(msg);
            }
        }
        Ok(out)
    }

    /// Load messages for an account matching any of `remote_uids` (used by
    /// daemon triage pipeline when handling [`NewMailEvent`]).
    pub fn list_messages_for_triage_by_uids(
        &self,
        account_id: &str,
        remote_uids: &[u32],
    ) -> Result<Vec<TriageMessageSnapshot>, CoreError> {
        if remote_uids.is_empty() {
            return Ok(Vec::new());
        }
        let mut out = Vec::with_capacity(remote_uids.len());
        let mut stmt = self.conn.prepare(
            "SELECT
                m.id, m.account_id, m.remote_uid, m.from_email, m.from_domain,
                m.list_id, m.subject, m.body_text, m.category_id, m.urgency,
                m.triage_source, m.received_at,
                a.email, m.reply_to_email, m.list_unsubscribe
             FROM messages m
             LEFT JOIN accounts a ON a.id = m.account_id
             WHERE m.account_id = ?1 AND m.remote_uid = ?2 AND m.is_deleted_local = 0",
        )?;
        for &uid in remote_uids {
            if let Some(msg) = stmt
                .query_row(
                    params![account_id, i64::from(uid)],
                    map_triage_snapshot_row,
                )
                .optional()?
            {
                out.push(msg);
            }
        }
        Ok(out)
    }

    /// Atomically persist a triage pipeline outcome into `messages` and append
    /// its telemetry entry to `analysis_records`.
    ///
    /// If `update.category_id` does not exist in `categories` (e.g., an LLM
    /// returned an unknown slug), safely falls back to `"work"` so foreign-key
    /// constraints never block ingestion.
    pub fn apply_triage_result(
        &mut self,
        update: &TriagePersistenceUpdate,
    ) -> Result<String, CoreError> {
        let tx = self.conn.transaction()?;
        let valid_category = match tx
            .query_row(
                "SELECT id FROM categories WHERE id = ?1",
                params![update.category_id],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        {
            Some(id) => id,
            None => {
                if let Some(work_id) = tx
                    .query_row(
                        "SELECT id FROM categories WHERE id = 'work'",
                        [],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()?
                {
                    work_id
                } else {
                    tx.query_row(
                        "SELECT id FROM categories
                         ORDER BY sort_order ASC, id ASC LIMIT 1",
                        [],
                        |r| r.get::<_, String>(0),
                    )?
                }
            }
        };

        let msg_list_id: Option<String> = tx
            .query_row(
                "SELECT list_id FROM messages WHERE id = ?1",
                params![update.message_id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();

        tx.execute(
            "UPDATE messages
             SET category_id = ?2,
                 urgency = ?3,
                 merge_eligible = ?4,
                 triage_source = ?5,
                 triage_confidence = ?6,
                 ai_summary = COALESCE(?7, ai_summary),
                 extracted_otp = COALESCE(?8, extracted_otp),
                 subject_fingerprint = ?9
             WHERE id = ?1",
            params![
                update.message_id,
                valid_category,
                update.urgency.as_str(),
                i32::from(update.merge_eligible),
                update.source.as_str(),
                update.confidence,
                update.ai_summary,
                update.extracted_otp,
                update.subject_fingerprint,
            ],
        )?;

        let analysis_id = format!("anl-{}", Uuid::new_v4());
        tx.execute(
            "INSERT INTO analysis_records (
                id, message_id, account_id, from_email, from_domain, list_id,
                subject_fingerprint, source, rule_id, model_id,
                predicted_category, predicted_urgency, confidence,
                latency_ms, prompt_tokens, completion_tokens, created_at
             ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                ?15, ?16, ?17
             )",
            params![
                analysis_id,
                update.message_id,
                update.account_id,
                update.from_email,
                update.from_domain,
                msg_list_id,
                update.subject_fingerprint,
                update.source.as_str(),
                update.rule_id,
                update.model_id,
                valid_category,
                update.urgency.as_str(),
                update.confidence,
                i64::from(update.latency_ms),
                i64::from(update.prompt_tokens),
                i64::from(update.completion_tokens),
                update.created_at,
            ],
        )?;
        tx.commit()?;
        Ok(analysis_id)
    }

    /// Count analysis records for a specific `message_id` (useful for
    /// verification and tests).
    pub fn count_analysis_records_for_message(
        &self,
        message_id: &str,
    ) -> Result<u64, CoreError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM analysis_records WHERE message_id = ?1",
            params![message_id],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as u64)
    }
}

fn map_triage_snapshot_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<TriageMessageSnapshot> {
    let urg_raw: String = row.get(9)?;
    let src_raw: String = row.get(10)?;
    Ok(TriageMessageSnapshot {
        id: row.get(0)?,
        account_id: row.get(1)?,
        remote_uid: row.get(2)?,
        from_email: row.get(3)?,
        from_domain: row.get(4)?,
        list_id: row.get(5)?,
        subject: row.get(6)?,
        body_text: row.get(7)?,
        category_id: row.get(8)?,
        urgency: parse_db_enum(9, &urg_raw, Urgency::from_db)?,
        triage_source: parse_db_enum(10, &src_raw, TriageSource::from_db)?,
        received_at: row.get(11)?,
        account_email: row.get(12)?,
        reply_to_email: row.get(13)?,
        list_unsubscribe: row.get(14)?,
    })
}
