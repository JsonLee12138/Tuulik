//! Approval queue and audit log persistence operations (ADR-002).

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use uuid::Uuid;

use super::{Storage, parse_db_enum};
use crate::approval::{
    ApprovalPolicyDto, ApprovalReviewTrigger, ApprovalSchedulerWake,
    BatchedApprovalPolicy, DEFAULT_PROPOSAL_TTL_SECS,
    DEFAULT_THRESHOLD_COOLDOWN_SECS, SaveApprovalPolicyRequest, parse_hhmm,
    validate_save_approval_policy,
};
use crate::domain::{ApprovalKind, ApprovalSource, ApprovalStatus};
use crate::dto::{
    ApprovalProposalSummaryDto, NewApprovalProposal, NewAuditLog,
};
use crate::error::CoreError;
use crate::service::format_unix_rfc3339;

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
            payload_preview: build_approval_payload_preview(
                proposal.kind,
                &proposal.payload_json,
            ),
        })
    }

    /// List all proposals awaiting batched review.
    pub fn list_pending_approvals(
        &self,
    ) -> Result<Vec<ApprovalProposalSummaryDto>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, title, affected_count, source, created_at,
                    scheduled_window, payload_json
             FROM approval_queue
             WHERE status = ?1
             ORDER BY created_at ASC, id ASC",
        )?;
        let rows = stmt.query_map(
            params![ApprovalStatus::PendingBatchReview.as_str()],
            |row| {
                let kind_raw: String = row.get(1)?;
                let kind = parse_db_enum(1, &kind_raw, ApprovalKind::from_db)?;
                let affected_i64: i64 = row.get(3)?;
                let source_raw: String = row.get(4)?;
                let payload_json: String = row.get(7)?;
                Ok(ApprovalProposalSummaryDto {
                    id: row.get(0)?,
                    kind,
                    title: row.get(2)?,
                    affected_count: affected_i64.max(0) as u32,
                    source: parse_db_enum(
                        4,
                        &source_raw,
                        ApprovalSource::from_db,
                    )?,
                    created_at: row.get(5)?,
                    scheduled_window: row.get(6)?,
                    payload_preview: build_approval_payload_preview(
                        kind,
                        &payload_json,
                    ),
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
                    let kind =
                        parse_db_enum(1, &kind_raw, ApprovalKind::from_db)?;
                    let payload_json: String = row.get(5)?;
                    Ok(ApprovalRecord {
                        summary: ApprovalProposalSummaryDto {
                            id: row.get(0)?,
                            kind,
                            title: row.get(2)?,
                            affected_count: affected_i64.max(0) as u32,
                            source: parse_db_enum(
                                4,
                                &source_raw,
                                ApprovalSource::from_db,
                            )?,
                            created_at: row.get(8)?,
                            scheduled_window: row.get(9)?,
                            payload_preview: build_approval_payload_preview(
                                kind,
                                &payload_json,
                            ),
                        },
                        payload_json,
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
        get_approval_policy_on_conn(&self.conn)
    }

    /// Persist [`BatchedApprovalPolicy`] fields into the singleton
    /// `approval_policy` row while preserving runtime cooldown/window markers.
    pub fn save_batched_approval_policy(
        &self,
        policy: &BatchedApprovalPolicy,
        updated_at: i64,
    ) -> Result<ApprovalPolicyDto, CoreError> {
        let current = self.get_approval_policy()?;
        let req = SaveApprovalPolicyRequest {
            review_windows: policy.review_windows.clone(),
            batch_threshold: policy.batch_threshold,
            allow_urgent_interactive: policy.allow_urgent_interactive,
            urgent_cooldown_secs: policy.urgent_cooldown_secs,
            threshold_cooldown_secs: current.threshold_cooldown_secs,
            proposal_ttl_secs: current.proposal_ttl_secs,
        };
        self.save_approval_policy(&req, updated_at)
    }

    /// Validate and persist user-configurable [`SaveApprovalPolicyRequest`]
    /// fields into the singleton `approval_policy` row while preserving runtime
    /// deduplication/cooldown markers.
    pub fn save_approval_policy(
        &self,
        req: &SaveApprovalPolicyRequest,
        updated_at: i64,
    ) -> Result<ApprovalPolicyDto, CoreError> {
        let validated = validate_save_approval_policy(req)?;
        let windows_json = serde_json::to_string(&validated.review_windows)?;
        self.conn.execute(
            "INSERT INTO approval_policy (
                id, review_windows_json, batch_threshold,
                allow_urgent_interactive, urgent_cooldown_secs,
                threshold_cooldown_secs, proposal_ttl_secs, updated_at
            ) VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(id) DO UPDATE SET
                review_windows_json = excluded.review_windows_json,
                batch_threshold = excluded.batch_threshold,
                allow_urgent_interactive = excluded.allow_urgent_interactive,
                urgent_cooldown_secs = excluded.urgent_cooldown_secs,
                threshold_cooldown_secs = excluded.threshold_cooldown_secs,
                proposal_ttl_secs = excluded.proposal_ttl_secs,
                updated_at = excluded.updated_at",
            params![
                windows_json,
                i64::from(validated.batch_threshold),
                i32::from(validated.allow_urgent_interactive),
                i64::try_from(validated.urgent_cooldown_secs)
                    .unwrap_or(i64::MAX),
                i64::try_from(validated.threshold_cooldown_secs)
                    .unwrap_or(i64::MAX),
                i64::try_from(validated.proposal_ttl_secs).unwrap_or(i64::MAX),
                updated_at,
            ],
        )?;
        self.get_approval_policy()
    }

    /// List IDs of all proposals currently in `pending_batch_review` ordered
    /// deterministically by creation time and ID.
    pub fn list_pending_approval_ids(&self) -> Result<Vec<String>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id
             FROM approval_queue
             WHERE status = ?1
             ORDER BY created_at ASC, id ASC",
        )?;
        let rows = stmt.query_map(
            params![ApprovalStatus::PendingBatchReview.as_str()],
            |row| row.get(0),
        )?;
        rows.collect::<Result<Vec<String>, _>>()
            .map_err(CoreError::from)
    }

    /// Atomically transition stale `pending_batch_review` proposals whose
    /// `expires_at <= now_secs` to `expired` and write
    /// `audit_logs (actor = 'daemon_scheduler', action = 'approval.expired')`.
    pub fn expire_stale_approvals(
        &mut self,
        now_secs: i64,
    ) -> Result<Vec<String>, CoreError> {
        let tx = self.immediate_tx()?;
        let expired_ids = expire_stale_approvals_tx(&tx, now_secs)?;
        tx.commit()?;
        Ok(expired_ids)
    }

    /// Atomically expire stale proposals and evaluate whether `approval_scheduler`
    /// should wake the desktop Review Center for either a local `HH:MM`
    /// scheduled review window or the queue `batch_threshold` with cooldown.
    ///
    /// Persists `last_triggered_window_key` or `last_threshold_prompt_epoch`
    /// inside the same transaction BEFORE returning the wake decision so
    /// duplicate ticks in the same minute or daemon restarts never re-fire.
    pub fn evaluate_approval_scheduler_tick(
        &mut self,
        local_date: &str,
        local_hhmm: &str,
        now_secs: i64,
    ) -> Result<Option<ApprovalSchedulerWake>, CoreError> {
        let tx = self.immediate_tx()?;
        let expired_ids = expire_stale_approvals_tx(&tx, now_secs)?;
        let expired_count =
            u32::try_from(expired_ids.len()).unwrap_or(u32::MAX);

        let pending_ids = {
            let mut stmt = tx.prepare(
                "SELECT id
                 FROM approval_queue
                 WHERE status = ?1
                 ORDER BY created_at ASC, id ASC",
            )?;
            let rows = stmt.query_map(
                params![ApprovalStatus::PendingBatchReview.as_str()],
                |row| row.get(0),
            )?;
            rows.collect::<Result<Vec<String>, _>>()?
        };

        if pending_ids.is_empty() {
            tx.commit()?;
            return Ok(None);
        }

        let policy = get_approval_policy_on_conn(&tx)?;
        let pending_count =
            u32::try_from(pending_ids.len()).unwrap_or(u32::MAX);
        let window_key = format!("{local_date} {local_hhmm}");

        let now_hm = parse_hhmm(local_hhmm);
        let matches_window =
            policy.review_windows.iter().any(|window| {
                match (now_hm, parse_hhmm(window)) {
                    (Some(a), Some(b)) => a == b,
                    _ => window == local_hhmm,
                }
            });

        if matches_window
            && policy.last_triggered_window_key.as_deref()
                != Some(window_key.as_str())
        {
            tx.execute(
                "INSERT INTO approval_policy (
                    id, last_triggered_window_key, updated_at
                 ) VALUES (1, ?1, ?2)
                 ON CONFLICT(id) DO UPDATE SET
                    last_triggered_window_key = excluded.last_triggered_window_key,
                    updated_at = excluded.updated_at",
                params![window_key, now_secs],
            )?;
            tx.commit()?;
            return Ok(Some(ApprovalSchedulerWake {
                trigger: ApprovalReviewTrigger::ScheduledWindow,
                proposal_ids: pending_ids,
                pending_count,
                urgent: false,
                expired_count,
            }));
        }

        if policy.batch_threshold > 0 && pending_count >= policy.batch_threshold
        {
            let now_u64 = u64::try_from(now_secs.max(0)).unwrap_or(0);
            let cooldown_elapsed =
                policy.last_threshold_prompt_epoch.is_none_or(|last| {
                    now_u64.saturating_sub(last)
                        >= policy.threshold_cooldown_secs
                });
            if cooldown_elapsed {
                tx.execute(
                    "INSERT INTO approval_policy (
                        id, last_threshold_prompt_epoch, updated_at
                     ) VALUES (1, ?1, ?2)
                     ON CONFLICT(id) DO UPDATE SET
                        last_threshold_prompt_epoch = excluded.last_threshold_prompt_epoch,
                        updated_at = excluded.updated_at",
                    params![now_secs.max(0), now_secs],
                )?;
                tx.commit()?;
                return Ok(Some(ApprovalSchedulerWake {
                    trigger: ApprovalReviewTrigger::ThresholdReached,
                    proposal_ids: pending_ids,
                    pending_count,
                    urgent: false,
                    expired_count,
                }));
            }
        }

        tx.commit()?;
        Ok(None)
    }
}

pub(crate) fn get_approval_policy_on_conn(
    conn: &Connection,
) -> Result<ApprovalPolicyDto, CoreError> {
    let row = conn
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
                    serde_json::from_str(&windows_json).unwrap_or_else(|_| {
                        BatchedApprovalPolicy::default().review_windows
                    });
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

pub(crate) fn expire_stale_approvals_tx(
    tx: &Transaction<'_>,
    now_secs: i64,
) -> Result<Vec<String>, CoreError> {
    let stale: Vec<(String, String, i64, i64)> = {
        let mut stmt = tx.prepare(
            "SELECT id, kind, affected_count, expires_at
             FROM approval_queue
             WHERE status = ?1
               AND expires_at IS NOT NULL
               AND expires_at <= ?2
             ORDER BY created_at ASC, id ASC",
        )?;
        let rows = stmt.query_map(
            params![ApprovalStatus::PendingBatchReview.as_str(), now_secs],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        rows.collect::<Result<Vec<_>, _>>()?
    };

    if stale.is_empty() {
        return Ok(Vec::new());
    }

    let resolved_at = format_unix_rfc3339(now_secs);
    let mut expired_ids = Vec::with_capacity(stale.len());
    for (id, kind, affected_count, expires_at) in stale {
        let updated = tx.execute(
            "UPDATE approval_queue
             SET status = ?2, resolved_at = ?3
             WHERE id = ?1 AND status = ?4",
            params![
                id,
                ApprovalStatus::Expired.as_str(),
                resolved_at,
                ApprovalStatus::PendingBatchReview.as_str(),
            ],
        )?;
        if updated == 0 {
            continue;
        }
        tx.execute(
            "UPDATE distillation_proposals
             SET status = 'expired', resolved_at = ?2
             WHERE approval_id = ?1 AND status = 'pending'",
            params![id, now_secs],
        )?;
        tx.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
             ) VALUES (?1, 'daemon_scheduler', 'approval.expired', ?2, 0, ?3, ?4)",
            params![
                Uuid::new_v4().to_string(),
                affected_count.max(0),
                serde_json::json!({
                    "proposalId": id,
                    "kind": kind,
                    "expiresAt": expires_at,
                    "expiredAt": now_secs,
                })
                .to_string(),
                now_secs,
            ],
        )?;
        expired_ids.push(id);
    }

    Ok(expired_ids)
}

fn truncate_chars(raw: &str, max_chars: usize) -> String {
    let trimmed = raw.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_owned();
    }
    let mut out: String = trimmed.chars().take(max_chars).collect();
    out.push('…');
    out
}

fn build_approval_payload_preview(
    kind: ApprovalKind,
    payload_json: &str,
) -> Option<serde_json::Value> {
    let raw: serde_json::Value = serde_json::from_str(payload_json).ok()?;
    let obj = raw.as_object()?;
    let preview = match kind {
        ApprovalKind::SendEmail => {
            let body_src = obj
                .get("bodyText")
                .and_then(serde_json::Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .or_else(|| {
                    obj.get("bodyHtml").and_then(serde_json::Value::as_str)
                })
                .unwrap_or("");
            serde_json::json!({
                "kind": "send_email",
                "accountId": obj.get("accountId").cloned().unwrap_or(serde_json::Value::Null),
                "accountEmail": obj.get("accountEmail").cloned().unwrap_or(serde_json::Value::Null),
                "to": obj.get("to").cloned().unwrap_or_else(|| serde_json::json!([])),
                "cc": obj.get("cc").cloned().unwrap_or_else(|| serde_json::json!([])),
                "bcc": obj.get("bcc").cloned().unwrap_or_else(|| serde_json::json!([])),
                "subject": obj.get("subject").cloned().unwrap_or_else(|| serde_json::json!("")),
                "bodyPreview": truncate_chars(body_src, 300),
                "reason": obj.get("reason").cloned().unwrap_or(serde_json::Value::Null),
            })
        }
        ApprovalKind::ExpungeMessages
        | ApprovalKind::BulkCrossCategoryDelete => {
            let ids: Vec<serde_json::Value> = obj
                .get("messageIds")
                .and_then(serde_json::Value::as_array)
                .map(|arr| arr.iter().take(10).cloned().collect())
                .unwrap_or_default();
            let total_count = obj
                .get("messageIds")
                .and_then(serde_json::Value::as_array)
                .map_or(0_usize, Vec::len);
            serde_json::json!({
                "kind": kind.as_str(),
                "action": obj.get("action").cloned().unwrap_or_else(|| serde_json::json!(kind.as_str())),
                "messageIds": ids,
                "totalCount": total_count,
                "reason": obj.get("reason").cloned().unwrap_or(serde_json::Value::Null),
            })
        }
        ApprovalKind::HighRiskUnsubscribe => serde_json::json!({
            "kind": "high_risk_unsubscribe",
            "messageId": obj.get("messageId").cloned().unwrap_or(serde_json::Value::Null),
            "fromEmail": obj.get("fromEmail").cloned().unwrap_or(serde_json::Value::Null),
            "reason": obj.get("reason").cloned().unwrap_or(serde_json::Value::Null),
        }),
        ApprovalKind::UpdateCategory | ApprovalKind::DeleteCategory => {
            serde_json::json!({
                "kind": kind.as_str(),
                "categoryId": obj.get("categoryId").cloned().unwrap_or(serde_json::Value::Null),
                "name": obj.get("name").cloned().unwrap_or(serde_json::Value::Null),
                "fallbackCategoryId": obj.get("fallbackCategoryId").cloned().unwrap_or(serde_json::Value::Null),
                "reason": obj.get("reason").cloned().unwrap_or(serde_json::Value::Null),
            })
        }
        ApprovalKind::HighRiskRuleChange => return None,
    };
    Some(preview)
}

fn sanitize_repair_lesson_field(raw: &str, max_chars: usize) -> String {
    let without_ctl: String = raw
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    let scrubbed =
        crate::diagnostics::scrub_diagnostic_text(&without_ctl, max_chars);
    truncate_chars(&scrubbed, max_chars)
}

impl Storage {
    /// Persist a PII-scrubbed assistant A2UI repair lesson inside `audit_logs`.
    pub fn record_assistant_repair_lesson(
        &self,
        req: &crate::RecordAssistantRepairLessonRequest,
        now_secs: i64,
    ) -> Result<crate::RecordAssistantRepairLessonResponseDto, CoreError> {
        let kind = sanitize_repair_lesson_field(&req.kind, 48);
        let target = sanitize_repair_lesson_field(&req.target, 80);
        let lesson = sanitize_repair_lesson_field(&req.lesson, 240);
        let error_code = req
            .error_code
            .as_deref()
            .map(|c| sanitize_repair_lesson_field(c, 80))
            .filter(|s| !s.is_empty());

        if target.is_empty() || lesson.is_empty() {
            return Err(CoreError::InvalidInput(
                "repair lesson `target` and `lesson` must not be empty"
                    .to_owned(),
            ));
        }

        let audit_id = format!("aud-{}", Uuid::new_v4());
        let detail_json = serde_json::json!({
            "kind": if kind.is_empty() { "a2ui_error" } else { &kind },
            "target": target,
            "errorCode": error_code,
            "lesson": lesson,
        })
        .to_string();

        self.conn.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
             ) VALUES (?1, 'user_assistant_repair', 'assistant.a2ui_repair_lesson', 1, 0, ?2, ?3)",
            params![audit_id, detail_json, now_secs],
        )?;

        Ok(crate::RecordAssistantRepairLessonResponseDto {
            audit_id,
            stored: true,
        })
    }

    /// Fetch the most recent deduplicated A2UI repair lessons for prompt
    /// injection and monthly distillation.
    pub fn list_recent_assistant_repair_lessons(
        &self,
        limit: usize,
    ) -> Result<Vec<String>, CoreError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT detail_json
             FROM audit_logs
             WHERE action = 'assistant.a2ui_repair_lesson'
             ORDER BY created_at DESC, rowid DESC
             LIMIT 25",
        )?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::with_capacity(limit.min(rows.len()));
        for raw in rows {
            let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
            else {
                continue;
            };
            let target = val
                .get("target")
                .and_then(serde_json::Value::as_str)
                .map_or("", str::trim);
            let lesson = val
                .get("lesson")
                .and_then(serde_json::Value::as_str)
                .map_or("", str::trim);
            if target.is_empty() || lesson.is_empty() {
                continue;
            }
            let entry = format!("[{target}] {lesson}");
            let dedup_key = entry.to_ascii_lowercase();
            if seen.insert(dedup_key) {
                out.push(entry);
                if out.len() >= limit {
                    break;
                }
            }
        }
        Ok(out)
    }
}
