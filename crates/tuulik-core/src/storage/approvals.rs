//! Approval queue and audit log persistence operations (ADR-002).

use rusqlite::{OptionalExtension, params};

use super::{Storage, parse_db_enum};
use crate::approval::{
    ApprovalPolicyDto, BatchedApprovalPolicy, DEFAULT_PROPOSAL_TTL_SECS,
    DEFAULT_THRESHOLD_COOLDOWN_SECS,
};
use crate::domain::{ApprovalKind, ApprovalSource, ApprovalStatus};
use crate::dto::{
    ApprovalProposalSummaryDto, NewApprovalProposal, NewAuditLog,
};
use crate::error::CoreError;

/// Detailed approval queue row fetched from `SQLite`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovalRecord {
    pub summary: ApprovalProposalSummaryDto,
    pub payload_json: String,
    pub status: ApprovalStatus,
    pub urgent_interactive: bool,
}

impl Storage {
    /// Enqueue a high-risk proposal into `approval_queue` with status
    /// `pending_batch_review`.
    pub fn enqueue_approval(
        &self,
        proposal: &NewApprovalProposal,
    ) -> Result<ApprovalProposalSummaryDto, CoreError> {
        self.conn.execute(
            "INSERT INTO approval_queue (
                id, kind, title, affected_count, source, payload_json, status,
                urgent_interactive, created_at, scheduled_window
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                proposal.id,
                proposal.kind.as_str(),
                proposal.title,
                i64::from(proposal.affected_count),
                proposal.source.as_str(),
                proposal.payload_json,
                ApprovalStatus::PendingBatchReview.as_str(),
                i32::from(proposal.urgent_interactive),
                proposal.created_at,
                proposal.scheduled_window,
            ],
        )?;

        Ok(ApprovalProposalSummaryDto {
            id: proposal.id.clone(),
            kind: proposal.kind,
            title: proposal.title.clone(),
            affected_count: proposal.affected_count,
            source: proposal.source,
            created_at: proposal.created_at.clone(),
            scheduled_window: proposal.scheduled_window.clone(),
        })
    }

    /// List all proposals awaiting batched review.
    pub fn list_pending_approvals(
        &self,
    ) -> Result<Vec<ApprovalProposalSummaryDto>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, title, affected_count, source, created_at,
                    scheduled_window
             FROM approval_queue
             WHERE status = ?1
             ORDER BY created_at ASC, id ASC",
        )?;
        let rows = stmt.query_map(
            params![ApprovalStatus::PendingBatchReview.as_str()],
            |row| {
                let kind_raw: String = row.get(1)?;
                let affected_i64: i64 = row.get(3)?;
                let source_raw: String = row.get(4)?;
                Ok(ApprovalProposalSummaryDto {
                    id: row.get(0)?,
                    kind: parse_db_enum(1, &kind_raw, ApprovalKind::from_db)?,
                    title: row.get(2)?,
                    affected_count: affected_i64.max(0) as u32,
                    source: parse_db_enum(
                        4,
                        &source_raw,
                        ApprovalSource::from_db,
                    )?,
                    created_at: row.get(5)?,
                    scheduled_window: row.get(6)?,
                })
            },
        )?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Count proposals currently in `pending_batch_review`.
    pub fn count_pending_approvals(&self) -> Result<u32, CoreError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM approval_queue WHERE status = ?1",
            params![ApprovalStatus::PendingBatchReview.as_str()],
            |row| row.get(0),
        )?;
        Ok(count.max(0) as u32)
    }

    /// Fetch a single approval queue entry by ID.
    pub fn get_approval(
        &self,
        proposal_id: &str,
    ) -> Result<Option<ApprovalRecord>, CoreError> {
        self.conn
            .query_row(
                "SELECT id, kind, title, affected_count, source, payload_json,
                        status, urgent_interactive, created_at, scheduled_window
                 FROM approval_queue
                 WHERE id = ?1",
                params![proposal_id],
                |row| {
                    let kind_raw: String = row.get(1)?;
                    let affected_i64: i64 = row.get(3)?;
                    let source_raw: String = row.get(4)?;
                    let status_raw: String = row.get(6)?;
                    let urgent_int: i64 = row.get(7)?;
                    Ok(ApprovalRecord {
                        summary: ApprovalProposalSummaryDto {
                            id: row.get(0)?,
                            kind: parse_db_enum(
                                1,
                                &kind_raw,
                                ApprovalKind::from_db,
                            )?,
                            title: row.get(2)?,
                            affected_count: affected_i64.max(0) as u32,
                            source: parse_db_enum(
                                4,
                                &source_raw,
                                ApprovalSource::from_db,
                            )?,
                            created_at: row.get(8)?,
                            scheduled_window: row.get(9)?,
                        },
                        payload_json: row.get(5)?,
                        status: parse_db_enum(
                            6,
                            &status_raw,
                            ApprovalStatus::from_db,
                        )?,
                        urgent_interactive: urgent_int != 0,
                    })
                },
            )
            .optional()
            .map_err(CoreError::from)
    }

    /// Atomically transition a `pending_batch_review` approval proposal and
    /// append its corresponding audit log inside a single `SQLite` transaction.
    ///
    /// Rejects duplicate or concurrent resolutions via a guarded `WHERE status
    /// = 'pending_batch_review'` clause so TOCTOU double-approval is
    /// impossible.
    pub fn resolve_approval_atomic(
        &mut self,
        proposal_id: &str,
        status: ApprovalStatus,
        resolved_at: &str,
        reviewer_note: Option<&str>,
        audit: &NewAuditLog,
    ) -> Result<(), CoreError> {
        let tx = self.conn.transaction()?;
        let affected = tx.execute(
            "UPDATE approval_queue
             SET status = ?2, resolved_at = ?3, reviewer_note = ?4
             WHERE id = ?1 AND status = ?5",
            params![
                proposal_id,
                status.as_str(),
                resolved_at,
                reviewer_note,
                ApprovalStatus::PendingBatchReview.as_str(),
            ],
        )?;
        if affected == 0 {
            let exists: Option<i64> = tx
                .query_row(
                    "SELECT 1 FROM approval_queue WHERE id = ?1",
                    params![proposal_id],
                    |row| row.get(0),
                )
                .optional()?;
            return if exists.is_some() {
                Err(CoreError::InvalidInput(format!(
                    "approval proposal `{proposal_id}` is already resolved"
                )))
            } else {
                Err(CoreError::NotFound(format!(
                    "approval proposal `{proposal_id}`"
                )))
            };
        }

        tx.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                audit.id,
                audit.actor,
                audit.action,
                i64::from(audit.affected_count),
                i32::from(audit.os_auth_verified),
                audit.detail_json,
                audit.created_at,
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Append an audit log record.
    pub fn insert_audit_log(&self, log: &NewAuditLog) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                log.id,
                log.actor,
                log.action,
                i64::from(log.affected_count),
                i32::from(log.os_auth_verified),
                log.detail_json,
                log.created_at,
            ],
        )?;
        Ok(())
    }

    /// Count rows in `audit_logs`.
    pub fn count_audit_logs(&self) -> Result<u64, CoreError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM audit_logs",
            [],
            |row| row.get(0),
        )?;
        Ok(count.max(0) as u64)
    }

    #[cfg(test)]
    pub(crate) fn list_audit_log_details(
        &self,
    ) -> Result<Vec<(String, u32, String)>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT action, affected_count, detail_json
             FROM audit_logs
             ORDER BY rowid ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let affected: i64 = row.get(1)?;
            Ok((row.get(0)?, affected.max(0) as u32, row.get(2)?))
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Load the singleton `approval_policy` row from `SQLite`.
    pub fn get_approval_policy(&self) -> Result<ApprovalPolicyDto, CoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT
                    review_windows_json, batch_threshold,
                    allow_urgent_interactive, urgent_cooldown_secs,
                    threshold_cooldown_secs, proposal_ttl_secs,
                    last_urgent_prompt_epoch, last_triggered_window_key,
                    last_threshold_prompt_epoch, updated_at
                 FROM approval_policy
                 WHERE id = 1",
                [],
                |r| {
                    let windows_json: String = r.get(0)?;
                    let batch_threshold: i64 = r.get(1)?;
                    let allow_urgent: i64 = r.get(2)?;
                    let urgent_cd: i64 = r.get(3)?;
                    let threshold_cd: i64 = r.get(4)?;
                    let ttl: i64 = r.get(5)?;
                    let last_urgent: Option<i64> = r.get(6)?;
                    let last_window: Option<String> = r.get(7)?;
                    let last_threshold: Option<i64> = r.get(8)?;
                    let updated_at: i64 = r.get(9)?;
                    let review_windows: Vec<String> =
                        serde_json::from_str(&windows_json).unwrap_or_else(
                            |_| BatchedApprovalPolicy::default().review_windows,
                        );
                    Ok(ApprovalPolicyDto {
                        review_windows,
                        batch_threshold: batch_threshold.max(0) as u32,
                        allow_urgent_interactive: allow_urgent != 0,
                        urgent_cooldown_secs: urgent_cd.max(0) as u64,
                        threshold_cooldown_secs: if threshold_cd >= 0 {
                            threshold_cd as u64
                        } else {
                            DEFAULT_THRESHOLD_COOLDOWN_SECS
                        },
                        proposal_ttl_secs: if ttl > 0 {
                            ttl as u64
                        } else {
                            DEFAULT_PROPOSAL_TTL_SECS
                        },
                        last_urgent_prompt_epoch: last_urgent
                            .filter(|&v| v >= 0)
                            .map(|v| v as u64),
                        last_triggered_window_key: last_window,
                        last_threshold_prompt_epoch: last_threshold
                            .filter(|&v| v >= 0)
                            .map(|v| v as u64),
                        updated_at,
                    })
                },
            )
            .optional()?;
        Ok(row.unwrap_or_default())
    }

    /// Persist [`BatchedApprovalPolicy`] fields into the singleton
    /// `approval_policy` row while preserving runtime cooldown/window markers.
    pub fn save_batched_approval_policy(
        &self,
        policy: &BatchedApprovalPolicy,
        updated_at: i64,
    ) -> Result<ApprovalPolicyDto, CoreError> {
        let windows_json = serde_json::to_string(&policy.review_windows)?;
        self.conn.execute(
            "INSERT INTO approval_policy (
                id, review_windows_json, batch_threshold,
                allow_urgent_interactive, urgent_cooldown_secs, updated_at
            ) VALUES (1, ?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(id) DO UPDATE SET
                review_windows_json = excluded.review_windows_json,
                batch_threshold = excluded.batch_threshold,
                allow_urgent_interactive = excluded.allow_urgent_interactive,
                urgent_cooldown_secs = excluded.urgent_cooldown_secs,
                updated_at = excluded.updated_at",
            params![
                windows_json,
                i64::from(policy.batch_threshold),
                i32::from(policy.allow_urgent_interactive),
                i64::try_from(policy.urgent_cooldown_secs).unwrap_or(i64::MAX),
                updated_at,
            ],
        )?;
        self.get_approval_policy()
    }
}
