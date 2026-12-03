//! Immutable `analysis_records` ledger writes, user behavior signal backfill
//! (`opened_at` / `cleaned_at`), and 365-day retention archival.

use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use crate::domain::{TriageSource, Urgency};
use crate::dto_phase3b_4a::{
    MessageBehaviorAction, RecordMessageBehaviorResponseDto,
};
use crate::error::CoreError;
use crate::service::validate_message_id;
use crate::storage::Storage;
use crate::triage::compute_subject_fingerprint;

/// Default retention horizon before active `analysis_records` rows move to
/// `analysis_records_archive`.
pub const DEFAULT_LEDGER_RETENTION_DAYS: u32 = 365;

const SECONDS_PER_DAY: i64 = 86_400;

/// Full structured `analysis_records` ledger insert payload.
#[derive(Clone, Debug, PartialEq)]
pub struct RichAnalysisRecord {
    pub id: String,
    pub message_id: String,
    pub account_id: String,
    pub from_email: String,
    pub from_domain: String,
    pub list_id: Option<String>,
    pub subject_fingerprint: String,
    pub source: TriageSource,
    pub rule_id: Option<String>,
    pub model_id: Option<String>,
    pub predicted_category: String,
    pub predicted_urgency: Urgency,
    pub confidence: f64,
    pub was_corrected: bool,
    pub corrected_category: Option<String>,
    pub corrected_urgency: Option<Urgency>,
    pub latency_ms: u32,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub opened_at: Option<i64>,
    pub cleaned_at: Option<i64>,
    pub created_at: i64,
}

/// Persisted user behavior telemetry event row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageBehaviorRecord {
    pub id: String,
    pub message_id: String,
    pub action: MessageBehaviorAction,
    pub created_at: i64,
}

/// Summary returned after archiving and pruning expired ledger records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LedgerArchiveOutcome {
    pub archived_count: u64,
    pub deleted_from_active: u64,
    pub cutoff_epoch: i64,
}

impl Storage {
    /// Append a full structured entry into `analysis_records`.
    ///
    /// Automatically populates `list_id` and `subject_fingerprint` from
    /// `messages` when omitted by the caller.
    pub fn record_analysis_entry(
        &self,
        record: &RichAnalysisRecord,
    ) -> Result<(), CoreError> {
        let msg_meta: Option<(Option<String>, String)> = self
            .conn
            .query_row(
                "SELECT list_id, subject FROM messages WHERE id = ?1",
                params![record.message_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let list_id = record
            .list_id
            .clone()
            .or_else(|| msg_meta.as_ref().and_then(|(lid, _)| lid.clone()));
        let subject_fp = if record.subject_fingerprint.trim().is_empty() {
            msg_meta
                .as_ref()
                .map(|(_, subj)| compute_subject_fingerprint(subj))
                .unwrap_or_default()
        } else {
            record.subject_fingerprint.clone()
        };

        self.conn.execute(
            "INSERT INTO analysis_records (
                id, message_id, account_id, from_email, from_domain, list_id,
                subject_fingerprint, source, rule_id, model_id,
                predicted_category, predicted_urgency, confidence,
                was_corrected, corrected_category, corrected_urgency,
                latency_ms, prompt_tokens, completion_tokens, opened_at,
                cleaned_at, created_at
             ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22
             )",
            params![
                record.id,
                record.message_id,
                record.account_id,
                record.from_email,
                record.from_domain,
                list_id,
                subject_fp,
                record.source.as_str(),
                record.rule_id,
                record.model_id,
                record.predicted_category,
                record.predicted_urgency.as_str(),
                record.confidence,
                i32::from(record.was_corrected),
                record.corrected_category,
                record.corrected_urgency.map(Urgency::as_str),
                i64::from(record.latency_ms),
                i64::from(record.prompt_tokens),
                i64::from(record.completion_tokens),
                record.opened_at,
                record.cleaned_at,
                record.created_at,
            ],
        )?;
        Ok(())
    }

    /// Record a user behavior signal (`opened` / `archived` / `trashed` /
    /// `deleted` / `ignored`) and idempotently backfill `opened_at` or
    /// `cleaned_at` onto `messages` and historical `analysis_records`.
    ///
    /// Returns `{ recorded: false }` when `message_id` does not exist (or has
    /// already been permanently expunged).
    pub fn record_message_behavior(
        &mut self,
        message_id: &str,
        action: MessageBehaviorAction,
        now_secs: i64,
    ) -> Result<RecordMessageBehaviorResponseDto, CoreError> {
        let clean_id = validate_message_id(message_id)?;
        let tx = self.conn.transaction()?;
        let exists: Option<i64> = tx
            .query_row(
                "SELECT 1
                 FROM messages
                 WHERE id = ?1 AND folder_role != 'expunged'",
                params![clean_id],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Ok(RecordMessageBehaviorResponseDto { recorded: false });
        }

        let behavior_id = format!("beh-{}", Uuid::new_v4());
        tx.execute(
            "INSERT INTO message_behaviors (id, message_id, action, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![behavior_id, clean_id, action.as_str(), now_secs],
        )?;

        match action {
            MessageBehaviorAction::Opened => {
                tx.execute(
                    "UPDATE messages
                     SET opened_at = COALESCE(opened_at, ?2),
                         is_read = 1
                     WHERE id = ?1",
                    params![clean_id, now_secs],
                )?;
                tx.execute(
                    "UPDATE analysis_records
                     SET opened_at = COALESCE(opened_at, ?2)
                     WHERE message_id = ?1",
                    params![clean_id, now_secs],
                )?;
            }
            MessageBehaviorAction::Archived
            | MessageBehaviorAction::Trashed
            | MessageBehaviorAction::Deleted => {
                tx.execute(
                    "UPDATE messages
                     SET cleaned_at = COALESCE(cleaned_at, ?2)
                     WHERE id = ?1",
                    params![clean_id, now_secs],
                )?;
                tx.execute(
                    "UPDATE analysis_records
                     SET cleaned_at = COALESCE(cleaned_at, ?2)
                     WHERE message_id = ?1",
                    params![clean_id, now_secs],
                )?;
            }
            MessageBehaviorAction::Ignored => {}
        }

        tx.commit()?;
        Ok(RecordMessageBehaviorResponseDto { recorded: true })
    }

    /// List recorded behavior signals for a message in chronological order.
    pub fn list_message_behaviors(
        &self,
        message_id: &str,
    ) -> Result<Vec<MessageBehaviorRecord>, CoreError> {
        let clean_id = validate_message_id(message_id)?;
        let mut stmt = self.conn.prepare(
            "SELECT id, message_id, action, created_at
             FROM message_behaviors
             WHERE message_id = ?1
             ORDER BY created_at ASC, id ASC",
        )?;
        let rows = stmt.query_map(params![clean_id], |row| {
            let raw_action: String = row.get(2)?;
            let action = crate::storage::parse_db_enum(
                2,
                &raw_action,
                MessageBehaviorAction::from_db,
            )?;
            Ok(MessageBehaviorRecord {
                id: row.get(0)?,
                message_id: row.get(1)?,
                action,
                created_at: row.get(3)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Atomically archive `analysis_records` older than `retention_days` (365
    /// by default) into `analysis_records_archive` and prune them from the hot
    /// active ledger table.
    pub fn archive_and_prune_analysis_ledger(
        &mut self,
        retention_days: u32,
        now_secs: i64,
    ) -> Result<LedgerArchiveOutcome, CoreError> {
        if !(1..=3_650).contains(&retention_days) {
            return Err(CoreError::InvalidInput(
                "retentionDays must be between 1 and 3650".to_owned(),
            ));
        }
        let cutoff_epoch = now_secs.saturating_sub(
            i64::from(retention_days).saturating_mul(SECONDS_PER_DAY),
        );
        let tx = self.conn.transaction()?;
        let archived = tx.execute(
            "INSERT OR IGNORE INTO analysis_records_archive (
                id, message_id, account_id, from_email, from_domain, list_id,
                subject_fingerprint, source, rule_id, model_id,
                predicted_category, predicted_urgency, confidence,
                was_corrected, corrected_category, corrected_urgency,
                latency_ms, prompt_tokens, completion_tokens, opened_at,
                cleaned_at, created_at, archived_at
             )
             SELECT
                id, message_id, account_id, from_email, from_domain, list_id,
                subject_fingerprint, source, rule_id, model_id,
                predicted_category, predicted_urgency, confidence,
                was_corrected, corrected_category, corrected_urgency,
                latency_ms, prompt_tokens, completion_tokens, opened_at,
                cleaned_at, created_at, ?2
             FROM analysis_records
             WHERE created_at < ?1",
            params![cutoff_epoch, now_secs],
        )?;
        let deleted = tx.execute(
            "DELETE FROM analysis_records WHERE created_at < ?1",
            params![cutoff_epoch],
        )?;
        tx.commit()?;

        Ok(LedgerArchiveOutcome {
            archived_count: archived as u64,
            deleted_from_active: deleted as u64,
            cutoff_epoch,
        })
    }

    /// Count rows archived in `analysis_records_archive`.
    pub fn count_archived_analysis_records(&self) -> Result<u64, CoreError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM analysis_records_archive",
            [],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as u64)
    }
}
