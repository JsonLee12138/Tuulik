//! Idempotent `mutation_queue` outbox persistence, defense-in-depth cleanup
//! execution (`execute_cleanup`), and ADR-002 batched approval resolution.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::guard::{MessageProtectionCheck, evaluate_message_protections_tx};
use crate::approval::BatchedApprovalPolicy;
use crate::distillation::DistillationApprovalPayload;
use crate::domain::{
    ApprovalKind, ApprovalSource, ApprovalStatus, RuleMatchType, RuleSource,
    Urgency,
};
use crate::dto::ApprovalDecisionDto;
use crate::dto_phase3b_4a::{
    BatchApprovalItemResultDto, BatchApprovalResultStatus, CleanupAction,
    CleanupExecutionStatus, CleanupMessageErrorDto, ExecuteCleanupRequest,
    ExecuteCleanupResponseDto, MessageBehaviorAction, MutationAction,
    MutationQueueItem, MutationStatus,
};
use crate::error::CoreError;
use crate::service::{format_unix_rfc3339, validate_message_id};
use crate::storage::{ApprovalRecord, Storage, parse_db_enum};

/// Default maximum retry attempts before transitioning a mutation to
/// `dead_letter`.
pub const DEFAULT_MUTATION_MAX_RETRIES: u32 = 5;

const BASE_BACKOFF_SECS: i64 = 5;
const MAX_BACKOFF_SECS: i64 = 300;

/// Payload persisted in `approval_queue.payload_json` for queued `expunge`
/// cleanup requests.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpungeCleanupApprovalPayload {
    pub message_ids: Vec<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Parameters for idempotently enqueuing one remote mutation batch.
#[derive(Clone, Copy, Debug)]
pub struct NewMutationBatch<'a> {
    pub idempotency_key: &'a str,
    pub account_id: &'a str,
    pub action: MutationAction,
    pub message_ids: &'a [String],
    pub remote_uids: &'a [u32],
    pub audit_id: Option<&'a str>,
    pub now_secs: i64,
}

/// Prepared result returned by [`Storage::prepare_approval_execution`] inside
/// `TuulikService::resolve_approval_batch`.
#[derive(Clone, Debug)]
pub(crate) enum PreparedApprovalContext {
    ImmediateOutcome(BatchApprovalItemResultDto),
    NeedsExecution {
        record: ApprovalRecord,
        decision: ApprovalDecisionDto,
    },
}

/// Compute a deterministic SHA-256 `idempotency_key` for a remote mutation
/// batch.
pub fn compute_mutation_idempotency_key(
    scope_tag: &str,
    account_id: &str,
    action: MutationAction,
    message_ids: &[String],
) -> String {
    let mut sorted = message_ids.to_vec();
    sorted.sort_unstable();
    sorted.dedup();

    let mut hasher = Sha256::new();
    hasher.update(scope_tag.as_bytes());
    hasher.update(b"|");
    hasher.update(account_id.as_bytes());
    hasher.update(b"|");
    hasher.update(action.as_str().as_bytes());
    for mid in &sorted {
        hasher.update(b"|");
        hasher.update(mid.as_bytes());
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

/// Compute bounded exponential backoff delay in seconds (`5, 10, 20, 40, ...`
/// capped at `300s`).
pub fn compute_mutation_backoff_secs(next_retry_count: u32) -> i64 {
    let shift = next_retry_count.saturating_sub(1).min(10);
    let factor = 1_i64 << shift;
    BASE_BACKOFF_SECS
        .saturating_mul(factor)
        .min(MAX_BACKOFF_SECS)
}

impl Storage {
    /// Execute a cleanup action (`archive` | `trash` | `expunge`) with
    /// defense-in-depth `CleanupGuard` checks, atomic local state updates,
    /// per-account idempotent `mutation_queue` insertion, ADR-002 `approval_queue`
    /// enforcement for `expunge`, and full `audit_logs` recording.
    pub fn execute_cleanup(
        &mut self,
        req: &ExecuteCleanupRequest,
        approval_policy: &BatchedApprovalPolicy,
        current_hhmm: &str,
        now_secs: i64,
    ) -> Result<ExecuteCleanupResponseDto, CoreError> {
        if req.message_ids.is_empty() {
            return Err(CoreError::InvalidInput(
                "messageIds must not be empty".to_owned(),
            ));
        }

        let mut deduped_ids = Vec::with_capacity(req.message_ids.len());
        let mut seen = BTreeSet::new();
        for raw_id in &req.message_ids {
            let valid = validate_message_id(raw_id)?.to_owned();
            if seen.insert(valid.clone()) {
                deduped_ids.push(valid);
            }
        }

        let audit_id = Uuid::new_v4().to_string();
        let tx = self.conn.transaction()?;
        let checks = evaluate_message_protections_tx(&tx, &deduped_ids)?;

        let mut eligible: Vec<(String, String, u32)> = Vec::new();
        let mut errors: Vec<CleanupMessageErrorDto> = Vec::new();

        for check in checks {
            match check {
                MessageProtectionCheck::Eligible {
                    message_id,
                    account_id,
                    remote_uid,
                    ..
                } => eligible.push((message_id, account_id, remote_uid)),
                MessageProtectionCheck::ProtectedStarred { message_id } => {
                    errors.push(CleanupMessageErrorDto {
                        message_id,
                        message:
                            "protected by CleanupGuard: message is starred"
                                .to_owned(),
                    });
                }
                MessageProtectionCheck::ProtectedWhitelist {
                    message_id,
                    from_email,
                } => {
                    errors.push(CleanupMessageErrorDto {
                        message_id,
                        message: format!(
                            "protected by CleanupGuard: sender `{from_email}` is whitelisted"
                        ),
                    });
                }
                MessageProtectionCheck::NotFoundOrExpunged { message_id } => {
                    errors.push(CleanupMessageErrorDto {
                        message_id,
                        message: "message not found or already expunged"
                            .to_owned(),
                    });
                }
            }
        }

        // ADR-002 invariant: `expunge` NEVER deletes immediately (even if
        // `urgentInteractive == true`). Eligible items are queued into
        // `approval_queue` (`pending_batch_review`).
        if req.action == CleanupAction::Expunge {
            if eligible.is_empty() {
                tx.execute(
                    "INSERT INTO audit_logs (
                        id, actor, action, affected_count, os_auth_verified,
                        detail_json, created_at
                     ) VALUES (?1, 'gui_user', 'cleanup.expunge_rejected', 0, 0, ?2, ?3)",
                    params![
                        audit_id,
                        serde_json::json!({
                            "reason": req.reason,
                            "errors": errors,
                        })
                        .to_string(),
                        now_secs,
                    ],
                )?;
                tx.commit()?;
                return Ok(ExecuteCleanupResponseDto {
                    status: CleanupExecutionStatus::Partial,
                    affected_count: 0,
                    queued_proposal_id: None,
                    scheduled_window: None,
                    audit_id,
                    errors,
                });
            }

            let eligible_ids: Vec<String> =
                eligible.iter().map(|(id, _, _)| id.clone()).collect();
            let proposal_id = format!("prop-{}", Uuid::new_v4());
            let scheduled_window =
                approval_policy.next_window_label(current_hhmm);
            let created_rfc = format_unix_rfc3339(now_secs);
            let payload_json =
                serde_json::to_string(&ExpungeCleanupApprovalPayload {
                    message_ids: eligible_ids.clone(),
                    reason: req.reason.clone(),
                })?;

            tx.execute(
                "INSERT INTO approval_queue (
                    id, kind, title, affected_count, source, payload_json,
                    status, urgent_interactive, created_at, scheduled_window
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    proposal_id,
                    ApprovalKind::ExpungeMessages.as_str(),
                    format!("Expunge {} message(s)", eligible_ids.len()),
                    i64::try_from(eligible_ids.len()).unwrap_or(i64::MAX),
                    ApprovalSource::BulkCleanup.as_str(),
                    payload_json,
                    ApprovalStatus::PendingBatchReview.as_str(),
                    i32::from(req.urgent_interactive.unwrap_or(false)),
                    created_rfc,
                    scheduled_window,
                ],
            )?;

            tx.execute(
                "INSERT INTO audit_logs (
                    id, actor, action, affected_count, os_auth_verified,
                    detail_json, created_at
                 ) VALUES (?1, 'gui_user', 'cleanup.expunge_queued', ?2, 0, ?3, ?4)",
                params![
                    audit_id,
                    i64::try_from(eligible_ids.len()).unwrap_or(i64::MAX),
                    serde_json::json!({
                        "proposalId": proposal_id,
                        "eligibleMessageIds": eligible_ids,
                        "scheduledWindow": scheduled_window,
                        "reason": req.reason,
                        "errors": errors,
                    })
                    .to_string(),
                    now_secs,
                ],
            )?;

            tx.commit()?;
            return Ok(ExecuteCleanupResponseDto {
                status: CleanupExecutionStatus::QueuedForReview,
                affected_count: 0,
                queued_proposal_id: Some(proposal_id),
                scheduled_window,
                audit_id,
                errors,
            });
        }

        // Reversible actions: `archive` and `trash`.
        let (
            mut_action,
            target_role,
            is_deleted_local,
            beh_action,
            audit_action,
        ) = match req.action {
            CleanupAction::Archive => (
                MutationAction::Archive,
                "archive",
                0_i32,
                MessageBehaviorAction::Archived,
                "cleanup.archive",
            ),
            CleanupAction::Trash => (
                MutationAction::Trash,
                "trash",
                1_i32,
                MessageBehaviorAction::Trashed,
                "cleanup.trash",
            ),
            CleanupAction::Expunge => {
                return Err(CoreError::InvalidInput(
                    "unexpected expunge in reversible path".to_owned(),
                ));
            }
        };

        let mut by_account: BTreeMap<String, (Vec<String>, Vec<u32>)> =
            BTreeMap::new();
        let mut affected_count = 0_u32;

        for (msg_id, account_id, remote_uid) in eligible {
            tx.execute(
                "UPDATE messages
                 SET folder_role = ?2,
                     is_deleted_local = ?3,
                     cleaned_at = COALESCE(cleaned_at, ?4)
                 WHERE id = ?1",
                params![msg_id, target_role, is_deleted_local, now_secs],
            )?;
            tx.execute(
                "UPDATE analysis_records
                 SET cleaned_at = COALESCE(cleaned_at, ?2)
                 WHERE message_id = ?1",
                params![msg_id, now_secs],
            )?;
            tx.execute(
                "INSERT INTO message_behaviors (id, message_id, action, created_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    format!("beh-{}", Uuid::new_v4()),
                    msg_id,
                    beh_action.as_str(),
                    now_secs
                ],
            )?;

            let entry = by_account.entry(account_id).or_default();
            entry.0.push(msg_id);
            entry.1.push(remote_uid);
            affected_count = affected_count.saturating_add(1);
        }

        let mut queued_mutation_ids = Vec::new();
        for (account_id, (msg_ids, uids)) in by_account {
            let mut pairs: Vec<(String, u32)> =
                msg_ids.into_iter().zip(uids).collect();
            pairs.sort_by(|a, b| a.0.cmp(&b.0));
            let sorted_ids: Vec<String> =
                pairs.iter().map(|(id, _)| id.clone()).collect();
            let sorted_uids: Vec<u32> =
                pairs.iter().map(|(_, uid)| *uid).collect();
            let msg_json = serde_json::to_string(&sorted_ids)?;
            let uids_json = serde_json::to_string(&sorted_uids)?;
            let scope_tag = format!("cleanup:{audit_id}");
            let idempotency_key = compute_mutation_idempotency_key(
                &scope_tag,
                &account_id,
                mut_action,
                &sorted_ids,
            );
            let mut_id = enqueue_mutation_on_tx(
                &tx,
                &idempotency_key,
                &account_id,
                mut_action,
                &msg_json,
                &uids_json,
                Some(&audit_id),
                now_secs,
            )?;
            queued_mutation_ids.push(mut_id);
        }

        tx.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
             ) VALUES (?1, 'gui_user', ?2, ?3, 0, ?4, ?5)",
            params![
                audit_id,
                audit_action,
                i64::from(affected_count),
                serde_json::json!({
                    "action": req.action,
                    "affectedCount": affected_count,
                    "mutationIds": queued_mutation_ids,
                    "reason": req.reason,
                    "errors": errors,
                })
                .to_string(),
                now_secs,
            ],
        )?;
        tx.commit()?;

        let status = if errors.is_empty() {
            CleanupExecutionStatus::Completed
        } else {
            CleanupExecutionStatus::Partial
        };

        Ok(ExecuteCleanupResponseDto {
            status,
            affected_count,
            queued_proposal_id: None,
            scheduled_window: None,
            audit_id,
            errors,
        })
    }

    /// Directly enqueue a remote mutation batch with explicit `idempotency_key`
    /// deduplication (`INSERT OR IGNORE`). Returns `Some(id)` when inserted, or
    /// `None` when an identical `idempotency_key` was already present.
    pub fn enqueue_mutation_idempotent(
        &self,
        batch: &NewMutationBatch<'_>,
    ) -> Result<Option<String>, CoreError> {
        let mut sorted_ids = batch.message_ids.to_vec();
        sorted_ids.sort_unstable();
        let mut sorted_uids = batch.remote_uids.to_vec();
        sorted_uids.sort_unstable();

        let msg_json = serde_json::to_string(&sorted_ids)?;
        let uids_json = serde_json::to_string(&sorted_uids)?;
        let id = format!("mut-{}", Uuid::new_v4());
        let inserted = self.conn.execute(
            "INSERT OR IGNORE INTO mutation_queue (
                id, idempotency_key, account_id, action, message_ids_json,
                remote_uids_json, status, retry_count, max_retries,
                next_attempt_at, audit_id, created_at, updated_at
             ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, 'pending', 0, ?7, ?8, ?9, ?8, ?8
             )",
            params![
                id,
                batch.idempotency_key,
                batch.account_id,
                batch.action.as_str(),
                msg_json,
                uids_json,
                i64::from(DEFAULT_MUTATION_MAX_RETRIES),
                batch.now_secs,
                batch.audit_id,
            ],
        )?;
        if inserted == 0 {
            Ok(None)
        } else {
            Ok(Some(id))
        }
    }

    /// Crash recovery hook executed on daemon startup: resets any stale
    /// `in_flight` rows back to `pending` so interrupted outbox sync resumes
    /// without touching `completed` rows.
    pub fn recover_in_flight_mutations(
        &self,
        now_secs: i64,
    ) -> Result<u64, CoreError> {
        let affected = self.conn.execute(
            "UPDATE mutation_queue
             SET status = 'pending',
                 next_attempt_at = ?1,
                 updated_at = ?1
             WHERE status = 'in_flight'",
            params![now_secs],
        )?;
        Ok(affected as u64)
    }

    /// Return distinct `account_id`s that currently have at least one due
    /// `pending` mutation ready to process.
    pub fn list_accounts_with_due_mutations(
        &self,
        now_secs: i64,
    ) -> Result<Vec<String>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT account_id
             FROM mutation_queue
             WHERE status = 'pending' AND next_attempt_at <= ?1
             ORDER BY account_id ASC",
        )?;
        let rows =
            stmt.query_map(params![now_secs], |r| r.get::<_, String>(0))?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Atomically claim the oldest due `pending` mutation for `account_id` if
    /// and only if no other mutation for that account is currently `in_flight`
    /// (preserving per-account FIFO ordering and cross-account isolation).
    pub fn claim_next_due_mutation_for_account(
        &mut self,
        account_id: &str,
        now_secs: i64,
    ) -> Result<Option<MutationQueueItem>, CoreError> {
        let tx = self.conn.transaction()?;
        let has_in_flight: Option<i64> = tx
            .query_row(
                "SELECT 1
                 FROM mutation_queue
                 WHERE account_id = ?1 AND status = 'in_flight'
                 LIMIT 1",
                params![account_id],
                |r| r.get(0),
            )
            .optional()?;
        if has_in_flight.is_some() {
            return Ok(None);
        }

        let next_id: Option<String> = tx
            .query_row(
                "SELECT id
                 FROM mutation_queue
                 WHERE account_id = ?1
                   AND status = 'pending'
                   AND next_attempt_at <= ?2
                 ORDER BY created_at ASC, rowid ASC
                 LIMIT 1",
                params![account_id, now_secs],
                |r| r.get(0),
            )
            .optional()?;
        let Some(id) = next_id else {
            return Ok(None);
        };

        let claimed = tx.execute(
            "UPDATE mutation_queue
             SET status = 'in_flight', updated_at = ?2
             WHERE id = ?1 AND status = 'pending'",
            params![id, now_secs],
        )?;
        if claimed == 0 {
            return Ok(None);
        }

        let item = tx.query_row(
            "SELECT
                id, idempotency_key, account_id, action, message_ids_json,
                remote_uids_json, status, retry_count, max_retries,
                next_attempt_at, last_error, audit_id, created_at, updated_at,
                completed_at
             FROM mutation_queue
             WHERE id = ?1",
            params![id],
            map_mutation_row,
        )?;
        tx.commit()?;
        Ok(Some(item))
    }

    /// Mark an `in_flight` mutation as `completed`.
    pub fn mark_mutation_completed(
        &self,
        mutation_id: &str,
        now_secs: i64,
    ) -> Result<bool, CoreError> {
        let affected = self.conn.execute(
            "UPDATE mutation_queue
             SET status = 'completed',
                 last_error = NULL,
                 updated_at = ?2,
                 completed_at = ?2
             WHERE id = ?1 AND status = 'in_flight'",
            params![mutation_id, now_secs],
        )?;
        Ok(affected > 0)
    }

    /// Record a failed remote sync attempt with exponential backoff or promote
    /// to `dead_letter` once `max_retries` is exhausted.
    pub fn mark_mutation_failed(
        &mut self,
        mutation_id: &str,
        error_msg: &str,
        now_secs: i64,
    ) -> Result<MutationStatus, CoreError> {
        let tx = self.conn.transaction()?;
        let row: Option<(i64, i64)> = tx
            .query_row(
                "SELECT retry_count, max_retries
                 FROM mutation_queue
                 WHERE id = ?1",
                params![mutation_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (retry_i64, max_i64) = row.ok_or_else(|| {
            CoreError::NotFound(format!("mutation `{mutation_id}`"))
        })?;
        let next_retry = retry_i64.max(0) as u32 + 1;
        let max_retries = max_i64.max(1) as u32;

        let new_status = if next_retry >= max_retries {
            MutationStatus::DeadLetter
        } else {
            MutationStatus::Pending
        };
        let next_attempt_at = if new_status == MutationStatus::DeadLetter {
            now_secs
        } else {
            now_secs.saturating_add(compute_mutation_backoff_secs(next_retry))
        };

        tx.execute(
            "UPDATE mutation_queue
             SET status = ?2,
                 retry_count = ?3,
                 next_attempt_at = ?4,
                 last_error = ?5,
                 updated_at = ?6
             WHERE id = ?1",
            params![
                mutation_id,
                new_status.as_str(),
                i64::from(next_retry),
                next_attempt_at,
                error_msg,
                now_secs,
            ],
        )?;

        if new_status == MutationStatus::DeadLetter {
            tx.execute(
                "INSERT INTO audit_logs (
                    id, actor, action, affected_count, os_auth_verified,
                    detail_json, created_at
                 ) VALUES (?1, 'daemon_outbox', 'outbox.dead_letter', 1, 0, ?2, ?3)",
                params![
                    Uuid::new_v4().to_string(),
                    serde_json::json!({
                        "mutationId": mutation_id,
                        "retryCount": next_retry,
                        "error": error_msg,
                    })
                    .to_string(),
                    now_secs,
                ],
            )?;
        }

        tx.commit()?;
        Ok(new_status)
    }

    /// List queued mutations optionally filtered by `account_id`.
    pub fn list_mutations(
        &self,
        account_id: Option<&str>,
    ) -> Result<Vec<MutationQueueItem>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT
                id, idempotency_key, account_id, action, message_ids_json,
                remote_uids_json, status, retry_count, max_retries,
                next_attempt_at, last_error, audit_id, created_at, updated_at,
                completed_at
             FROM mutation_queue
             WHERE (?1 IS NULL OR account_id = ?1)
             ORDER BY created_at ASC, rowid ASC",
        )?;
        let rows = stmt.query_map(params![account_id], map_mutation_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Prepare a single decision inside `resolve_approval_batch` without
    /// calling `OsAuthVerifier` while holding the `Storage` lock.
    pub(crate) fn prepare_approval_decision(
        &mut self,
        decision: &ApprovalDecisionDto,
        now_secs: i64,
    ) -> Result<PreparedApprovalContext, CoreError> {
        let Some(record) = self.get_approval(&decision.proposal_id)? else {
            return Ok(PreparedApprovalContext::ImmediateOutcome(
                BatchApprovalItemResultDto {
                    proposal_id: decision.proposal_id.clone(),
                    status: BatchApprovalResultStatus::Failed,
                    os_auth_verified: false,
                    message: format!(
                        "approval proposal `{}` not found",
                        decision.proposal_id
                    ),
                },
            ));
        };

        if record.status != ApprovalStatus::PendingBatchReview {
            return Ok(PreparedApprovalContext::ImmediateOutcome(
                BatchApprovalItemResultDto {
                    proposal_id: decision.proposal_id.clone(),
                    status: BatchApprovalResultStatus::Failed,
                    os_auth_verified: false,
                    message: format!(
                        "approval proposal `{}` is already resolved ({})",
                        decision.proposal_id,
                        record.status.as_str()
                    ),
                },
            ));
        }

        if !decision.approved {
            let outcome = self.reject_approval_item_atomic(
                &record,
                decision.reviewer_note.as_deref(),
                now_secs,
            )?;
            return Ok(PreparedApprovalContext::ImmediateOutcome(outcome));
        }

        Ok(PreparedApprovalContext::NeedsExecution {
            record,
            decision: decision.clone(),
        })
    }

    pub(crate) fn record_os_auth_denial_audit(
        &self,
        record: &ApprovalRecord,
        reason: &str,
        now_secs: i64,
    ) -> Result<(), CoreError> {
        let audit_id = Uuid::new_v4().to_string();
        self.conn.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
             ) VALUES (?1, 'gui_user', ?2, ?3, 0, ?4, ?5)",
            params![
                audit_id,
                format!("{}:os_auth_denied", record.summary.kind.as_str()),
                i64::from(record.summary.affected_count),
                serde_json::json!({
                    "proposalId": record.summary.id,
                    "status": ApprovalStatus::PendingBatchReview,
                    "reason": reason,
                })
                .to_string(),
                now_secs,
            ],
        )?;
        Ok(())
    }

    fn reject_approval_item_atomic(
        &mut self,
        record: &ApprovalRecord,
        reviewer_note: Option<&str>,
        now_secs: i64,
    ) -> Result<BatchApprovalItemResultDto, CoreError> {
        let resolved_at = format_unix_rfc3339(now_secs);
        let tx = self.conn.transaction()?;
        let affected = tx.execute(
            "UPDATE approval_queue
             SET status = ?2, resolved_at = ?3, reviewer_note = ?4
             WHERE id = ?1 AND status = ?5",
            params![
                record.summary.id,
                ApprovalStatus::Rejected.as_str(),
                resolved_at,
                reviewer_note,
                ApprovalStatus::PendingBatchReview.as_str(),
            ],
        )?;
        if affected == 0 {
            return Ok(BatchApprovalItemResultDto {
                proposal_id: record.summary.id.clone(),
                status: BatchApprovalResultStatus::Failed,
                os_auth_verified: false,
                message: format!(
                    "approval proposal `{}` is already resolved",
                    record.summary.id
                ),
            });
        }
        tx.execute(
            "UPDATE distillation_proposals
             SET status = 'rejected', resolved_at = ?2
             WHERE approval_id = ?1 AND status = 'pending'",
            params![record.summary.id, now_secs],
        )?;
        tx.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
             ) VALUES (?1, 'gui_user', ?2, ?3, 0, ?4, ?5)",
            params![
                Uuid::new_v4().to_string(),
                format!("{}.rejected", record.summary.kind.as_str()),
                i64::from(record.summary.affected_count),
                serde_json::json!({
                    "proposalId": record.summary.id,
                    "status": "rejected",
                    "reviewerNote": reviewer_note,
                })
                .to_string(),
                now_secs,
            ],
        )?;
        tx.commit()?;

        Ok(BatchApprovalItemResultDto {
            proposal_id: record.summary.id.clone(),
            status: BatchApprovalResultStatus::Rejected,
            os_auth_verified: false,
            message: "proposal rejected".to_owned(),
        })
    }

    pub(crate) fn apply_approved_proposal_atomic(
        &mut self,
        record: &ApprovalRecord,
        reviewer_note: Option<&str>,
        os_auth_verified: bool,
        now_secs: i64,
    ) -> Result<BatchApprovalItemResultDto, CoreError> {
        if record.summary.kind.requires_os_auth() && !os_auth_verified {
            return Ok(BatchApprovalItemResultDto {
                proposal_id: record.summary.id.clone(),
                status: BatchApprovalResultStatus::Failed,
                os_auth_verified: false,
                message: "OS authentication required (fail-closed)".to_owned(),
            });
        }

        let resolved_at = format_unix_rfc3339(now_secs);
        let audit_id = Uuid::new_v4().to_string();
        let tx = self.conn.transaction()?;

        // Guarded status lock check prevents TOCTOU double execution.
        let still_pending: Option<i64> = tx
            .query_row(
                "SELECT 1
                 FROM approval_queue
                 WHERE id = ?1 AND status = ?2",
                params![
                    record.summary.id,
                    ApprovalStatus::PendingBatchReview.as_str(),
                ],
                |r| r.get(0),
            )
            .optional()?;
        if still_pending.is_none() {
            return Ok(BatchApprovalItemResultDto {
                proposal_id: record.summary.id.clone(),
                status: BatchApprovalResultStatus::Failed,
                os_auth_verified: false,
                message: format!(
                    "approval proposal `{}` is already resolved",
                    record.summary.id
                ),
            });
        }

        match record.summary.kind {
            ApprovalKind::ExpungeMessages
            | ApprovalKind::BulkCrossCategoryDelete => {
                let payload = serde_json::from_str::<
                    ExpungeCleanupApprovalPayload,
                >(&record.payload_json)
                .map_err(|err| {
                    CoreError::InvalidInput(format!(
                        "invalid expunge proposal payload: {err}"
                    ))
                })?;

                let checks =
                    evaluate_message_protections_tx(&tx, &payload.message_ids)?;
                let mut by_account: BTreeMap<String, (Vec<String>, Vec<u32>)> =
                    BTreeMap::new();
                let mut executed_count = 0_u32;
                let mut skipped_count = 0_u32;

                for check in checks {
                    match check {
                        MessageProtectionCheck::Eligible {
                            message_id,
                            account_id,
                            remote_uid,
                            ..
                        } => {
                            tx.execute(
                                "UPDATE messages
                                 SET folder_role = 'expunged',
                                     is_deleted_local = 1,
                                     cleaned_at = COALESCE(cleaned_at, ?2)
                                 WHERE id = ?1",
                                params![message_id, now_secs],
                            )?;
                            tx.execute(
                                "UPDATE analysis_records
                                 SET cleaned_at = COALESCE(cleaned_at, ?2)
                                 WHERE message_id = ?1",
                                params![message_id, now_secs],
                            )?;
                            tx.execute(
                                "INSERT INTO message_behaviors (
                                    id, message_id, action, created_at
                                 ) VALUES (?1, ?2, ?3, ?4)",
                                params![
                                    format!("beh-{}", Uuid::new_v4()),
                                    message_id,
                                    MessageBehaviorAction::Deleted.as_str(),
                                    now_secs
                                ],
                            )?;
                            let entry =
                                by_account.entry(account_id).or_default();
                            entry.0.push(message_id);
                            entry.1.push(remote_uid);
                            executed_count = executed_count.saturating_add(1);
                        }
                        MessageProtectionCheck::ProtectedStarred { .. }
                        | MessageProtectionCheck::ProtectedWhitelist {
                            ..
                        }
                        | MessageProtectionCheck::NotFoundOrExpunged {
                            ..
                        } => {
                            skipped_count = skipped_count.saturating_add(1);
                        }
                    }
                }

                let mut mutation_ids = Vec::new();
                for (account_id, (msg_ids, uids)) in by_account {
                    let mut pairs: Vec<(String, u32)> =
                        msg_ids.into_iter().zip(uids).collect();
                    pairs.sort_by(|a, b| a.0.cmp(&b.0));
                    let sorted_ids: Vec<String> =
                        pairs.iter().map(|(id, _)| id.clone()).collect();
                    let sorted_uids: Vec<u32> =
                        pairs.iter().map(|(_, uid)| *uid).collect();
                    let idempotency_key = compute_mutation_idempotency_key(
                        &format!("approval:{}", record.summary.id),
                        &account_id,
                        MutationAction::Expunge,
                        &sorted_ids,
                    );
                    let mut_id = enqueue_mutation_on_tx(
                        &tx,
                        &idempotency_key,
                        &account_id,
                        MutationAction::Expunge,
                        &serde_json::to_string(&sorted_ids)?,
                        &serde_json::to_string(&sorted_uids)?,
                        Some(&audit_id),
                        now_secs,
                    )?;
                    mutation_ids.push(mut_id);
                }

                tx.execute(
                    "UPDATE approval_queue
                     SET status = ?2, resolved_at = ?3, reviewer_note = ?4
                     WHERE id = ?1",
                    params![
                        record.summary.id,
                        ApprovalStatus::Executed.as_str(),
                        resolved_at,
                        reviewer_note,
                    ],
                )?;

                tx.execute(
                    "INSERT INTO audit_logs (
                        id, actor, action, affected_count, os_auth_verified,
                        detail_json, created_at
                     ) VALUES (?1, 'gui_user', ?2, ?3, ?4, ?5, ?6)",
                    params![
                        audit_id,
                        record.summary.kind.as_str(),
                        i64::from(executed_count),
                        i32::from(os_auth_verified),
                        serde_json::json!({
                            "proposalId": record.summary.id,
                            "status": "executed",
                            "executedCount": executed_count,
                            "skippedProtectedCount": skipped_count,
                            "mutationIds": mutation_ids,
                            "reviewerNote": reviewer_note,
                        })
                        .to_string(),
                        now_secs,
                    ],
                )?;
                tx.commit()?;

                Ok(BatchApprovalItemResultDto {
                    proposal_id: record.summary.id.clone(),
                    status: BatchApprovalResultStatus::Executed,
                    os_auth_verified,
                    message: format!(
                        "executed expunge for {executed_count} message(s) (skipped {skipped_count} protected)"
                    ),
                })
            }
            ApprovalKind::HighRiskRuleChange
            | ApprovalKind::HighRiskUnsubscribe => {
                let parsed =
                    serde_json::from_str::<DistillationApprovalPayload>(
                        &record.payload_json,
                    )
                    .ok();
                let (result_status, approval_db_status, detail_msg) =
                    if let Some(payload) = parsed {
                        apply_distillation_approval_payload_tx(
                            &tx, &payload, now_secs,
                        )?
                    } else {
                        (
                            BatchApprovalResultStatus::Approved,
                            ApprovalStatus::Approved,
                            "proposal approved".to_owned(),
                        )
                    };

                if result_status == BatchApprovalResultStatus::Failed {
                    return Ok(BatchApprovalItemResultDto {
                        proposal_id: record.summary.id.clone(),
                        status: BatchApprovalResultStatus::Failed,
                        os_auth_verified: false,
                        message: detail_msg,
                    });
                }

                tx.execute(
                    "UPDATE approval_queue
                     SET status = ?2, resolved_at = ?3, reviewer_note = ?4
                     WHERE id = ?1",
                    params![
                        record.summary.id,
                        approval_db_status.as_str(),
                        resolved_at,
                        reviewer_note,
                    ],
                )?;
                tx.execute(
                    "UPDATE distillation_proposals
                     SET status = 'applied', resolved_at = ?2
                     WHERE approval_id = ?1 AND status = 'pending'",
                    params![record.summary.id, now_secs],
                )?;
                tx.execute(
                    "INSERT INTO audit_logs (
                        id, actor, action, affected_count, os_auth_verified,
                        detail_json, created_at
                     ) VALUES (?1, 'gui_user', ?2, ?3, 0, ?4, ?5)",
                    params![
                        audit_id,
                        record.summary.kind.as_str(),
                        i64::from(record.summary.affected_count),
                        serde_json::json!({
                            "proposalId": record.summary.id,
                            "status": approval_db_status.as_str(),
                            "message": detail_msg,
                            "reviewerNote": reviewer_note,
                        })
                        .to_string(),
                        now_secs,
                    ],
                )?;
                tx.commit()?;

                Ok(BatchApprovalItemResultDto {
                    proposal_id: record.summary.id.clone(),
                    status: result_status,
                    os_auth_verified: false,
                    message: detail_msg,
                })
            }
        }
    }
}

fn apply_distillation_approval_payload_tx(
    tx: &rusqlite::Transaction<'_>,
    payload: &DistillationApprovalPayload,
    now_secs: i64,
) -> Result<(BatchApprovalResultStatus, ApprovalStatus, String), CoreError> {
    match payload.proposal_type.as_str() {
        "add_l0" | "suggest_silent" => {
            let Some(match_type) = payload.match_type else {
                return Ok((
                    BatchApprovalResultStatus::Failed,
                    ApprovalStatus::PendingBatchReview,
                    "missing matchType in rule proposal".to_owned(),
                ));
            };
            let Some(match_value) = payload.match_value.as_deref() else {
                return Ok((
                    BatchApprovalResultStatus::Failed,
                    ApprovalStatus::PendingBatchReview,
                    "missing matchValue in rule proposal".to_owned(),
                ));
            };
            let target_cat = payload
                .target_category_id
                .as_deref()
                .unwrap_or("newsletter");
            let urgency = payload.target_urgency.unwrap_or(Urgency::Silent);
            let rule_id = format!("rule-{}", Uuid::new_v4());
            let source = if payload.proposal_type == "suggest_silent" {
                RuleSource::MonthlyDistill
            } else {
                RuleSource::DailyDistill
            };

            tx.execute(
                "UPDATE rules
                 SET enabled = 0, updated_at = ?3
                 WHERE match_type = ?1
                   AND LOWER(match_value) = ?2
                   AND pinned = 0
                   AND enabled = 1",
                params![
                    match_type.as_str(),
                    match_value.trim().to_ascii_lowercase(),
                    now_secs,
                ],
            )?;

            tx.execute(
                "INSERT INTO rules (
                    id, match_type, match_value, account_scope,
                    target_category_id, urgency_override, source, pinned,
                    priority, hit_count, correction_count, enabled,
                    distill_run_id, created_at, updated_at
                 ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, 120, 0, 0, 1, ?8, ?9, ?9
                 )",
                params![
                    rule_id,
                    match_type.as_str(),
                    match_value.trim().to_ascii_lowercase(),
                    payload.account_scope,
                    target_cat,
                    urgency.as_str(),
                    source.as_str(),
                    payload.run_id,
                    now_secs,
                ],
            )?;
            Ok((
                BatchApprovalResultStatus::Executed,
                ApprovalStatus::Executed,
                format!("applied L0 rule `{rule_id}` for `{match_value}`"),
            ))
        }
        "demote_l0" => {
            let Some(rule_id) = payload.rule_id.as_deref() else {
                return Ok((
                    BatchApprovalResultStatus::Failed,
                    ApprovalStatus::PendingBatchReview,
                    "missing ruleId in demote_l0 proposal".to_owned(),
                ));
            };
            let pinned: Option<i64> = tx
                .query_row(
                    "SELECT pinned FROM rules WHERE id = ?1",
                    params![rule_id],
                    |r| r.get(0),
                )
                .optional()?;
            if pinned == Some(1) {
                return Ok((
                    BatchApprovalResultStatus::Failed,
                    ApprovalStatus::PendingBatchReview,
                    format!("rule `{rule_id}` is pinned and cannot be demoted"),
                ));
            }
            tx.execute(
                "UPDATE rules SET enabled = 0, updated_at = ?2 WHERE id = ?1",
                params![rule_id, now_secs],
            )?;
            Ok((
                BatchApprovalResultStatus::Executed,
                ApprovalStatus::Executed,
                format!("disabled failing L0 rule `{rule_id}`"),
            ))
        }
        "suggest_unsub" => {
            if let Some(sender) = payload.sender_email.as_deref() {
                let target_cat = payload
                    .target_category_id
                    .as_deref()
                    .unwrap_or("newsletter");
                let rule_id = format!("rule-{}", Uuid::new_v4());
                tx.execute(
                    "INSERT INTO rules (
                        id, match_type, match_value, account_scope,
                        target_category_id, urgency_override, source, pinned,
                        priority, hit_count, correction_count, enabled,
                        distill_run_id, created_at, updated_at
                     ) VALUES (
                        ?1, ?2, ?3, ?4, ?5, 'silent', 'monthly_distill', 0,
                        110, 0, 0, 1, ?6, ?7, ?7
                     )",
                    params![
                        rule_id,
                        RuleMatchType::Sender.as_str(),
                        sender.trim().to_ascii_lowercase(),
                        payload.account_scope,
                        target_cat,
                        payload.run_id,
                        now_secs,
                    ],
                )?;
            }
            Ok((
                BatchApprovalResultStatus::Approved,
                ApprovalStatus::Approved,
                "approved unsubscribe / silence recommendation".to_owned(),
            ))
        }
        _ => Ok((
            BatchApprovalResultStatus::Approved,
            ApprovalStatus::Approved,
            "proposal approved".to_owned(),
        )),
    }
}

#[allow(clippy::too_many_arguments)]
fn enqueue_mutation_on_tx(
    tx: &rusqlite::Transaction<'_>,
    idempotency_key: &str,
    account_id: &str,
    action: MutationAction,
    message_ids_json: &str,
    remote_uids_json: &str,
    audit_id: Option<&str>,
    now_secs: i64,
) -> Result<String, CoreError> {
    if let Some(existing_id) = tx
        .query_row(
            "SELECT id
             FROM mutation_queue
             WHERE account_id = ?1
               AND action = ?2
               AND message_ids_json = ?3
               AND status IN ('pending', 'in_flight')
             LIMIT 1",
            params![account_id, action.as_str(), message_ids_json],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    {
        return Ok(existing_id);
    }

    let id = format!("mut-{}", Uuid::new_v4());
    let inserted = tx.execute(
        "INSERT OR IGNORE INTO mutation_queue (
            id, idempotency_key, account_id, action, message_ids_json,
            remote_uids_json, status, retry_count, max_retries,
            next_attempt_at, audit_id, created_at, updated_at
         ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6, 'pending', 0, ?7, ?8, ?9, ?8, ?8
         )",
        params![
            id,
            idempotency_key,
            account_id,
            action.as_str(),
            message_ids_json,
            remote_uids_json,
            i64::from(DEFAULT_MUTATION_MAX_RETRIES),
            now_secs,
            audit_id,
        ],
    )?;
    if inserted == 0 {
        let existing_by_key: String = tx.query_row(
            "SELECT id FROM mutation_queue WHERE idempotency_key = ?1",
            params![idempotency_key],
            |r| r.get(0),
        )?;
        Ok(existing_by_key)
    } else {
        Ok(id)
    }
}

fn map_mutation_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<MutationQueueItem> {
    let action_raw: String = row.get(3)?;
    let msg_json: String = row.get(4)?;
    let uids_json: String = row.get(5)?;
    let status_raw: String = row.get(6)?;
    let retry_i64: i64 = row.get(7)?;
    let max_i64: i64 = row.get(8)?;

    let message_ids: Vec<String> =
        serde_json::from_str(&msg_json).unwrap_or_default();
    let remote_uids: Vec<u32> =
        serde_json::from_str(&uids_json).unwrap_or_default();

    Ok(MutationQueueItem {
        id: row.get(0)?,
        idempotency_key: row.get(1)?,
        account_id: row.get(2)?,
        action: parse_db_enum(3, &action_raw, MutationAction::from_db)?,
        message_ids,
        remote_uids,
        status: parse_db_enum(6, &status_raw, MutationStatus::from_db)?,
        retry_count: retry_i64.max(0) as u32,
        max_retries: max_i64.max(1) as u32,
        next_attempt_at: row.get(9)?,
        last_error: row.get(10)?,
        audit_id: row.get(11)?,
        created_at: row.get(12)?,
        updated_at: row.get(13)?,
        completed_at: row.get(14)?,
    })
}
