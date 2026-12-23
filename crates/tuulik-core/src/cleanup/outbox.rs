//! Idempotent `mutation_queue` outbox persistence and defense-in-depth cleanup
//! execution (`execute_cleanup`).

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::dto::{
    CleanupAction, CleanupExecutionStatus, CleanupMessageErrorDto,
    ExecuteCleanupRequest, ExecuteCleanupResponseDto, MutationAction,
    MutationQueueItem, MutationStatus,
};
use super::guard::{MessageProtectionCheck, evaluate_message_protections_tx};
use crate::analytics::MessageBehaviorAction;
use crate::approval::BatchedApprovalPolicy;
use crate::domain::{ApprovalKind, ApprovalSource, ApprovalStatus};
use crate::error::CoreError;
use crate::service::{format_unix_rfc3339, validate_message_id};
use crate::storage::{Storage, parse_db_enum};

/// Default maximum retry attempts before transitioning a mutation to
/// `dead_letter`.
pub const DEFAULT_MUTATION_MAX_RETRIES: u32 = 5;

const BASE_BACKOFF_SECS: i64 = 5;
const MAX_BACKOFF_SECS: i64 = 300;

/// Payload persisted in `approval_queue.payload_json` for queued `expunge`
/// or `bulk_cross_category_delete` cleanup requests.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpungeCleanupApprovalPayload {
    pub message_ids: Vec<String>,
    #[serde(default)]
    pub action: Option<CleanupAction>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Payload persisted in `approval_queue.payload_json` for MCP
/// `high_risk_unsubscribe` proposals (`JSO-392` / `JSO-393`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpHighRiskUnsubscribePayload {
    pub message_id: String,
    pub from_email: String,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Payload persisted in `approval_queue.payload_json` for MCP
/// `update_category` proposals requiring human confirmation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryUpdateApprovalPayload {
    pub category_id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description_prompt: Option<String>,
    #[serde(default)]
    pub default_urgency: Option<crate::domain::Urgency>,
    #[serde(default)]
    pub default_merge: Option<bool>,
    #[serde(default)]
    pub color_token: Option<String>,
    #[serde(default)]
    pub sort_order: Option<i32>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Payload persisted in `approval_queue.payload_json` for MCP
/// `delete_category` proposals requiring human confirmation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryDeleteApprovalPayload {
    pub category_id: String,
    #[serde(default)]
    pub fallback_category_id: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Payload persisted in `approval_queue.payload_json` for MCP `send_email`
/// proposals requiring human confirmation prior to SMTP delivery.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpSendEmailApprovalPayload {
    pub account_id: String,
    pub account_email: String,
    pub to: Vec<String>,
    #[serde(default)]
    pub cc: Vec<String>,
    #[serde(default)]
    pub bcc: Vec<String>,
    pub subject: String,
    #[serde(default)]
    pub body_text: String,
    #[serde(default)]
    pub body_html: String,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Parameters for idempotently enqueuing one remote mutation batch.
#[derive(Clone, Copy, Debug)]
pub struct NewMutationBatch<'a> {
    pub idempotency_key: &'a str,
    pub account_id: &'a str,
    pub source_folder: &'a str,
    pub action: MutationAction,
    pub message_ids: &'a [String],
    pub remote_uids: &'a [u32],
    pub audit_id: Option<&'a str>,
    pub now_secs: i64,
}

/// Compute a deterministic SHA-256 `idempotency_key` for a remote mutation
/// batch scoped by `(scope_tag, account_id, source_folder, action, sorted message_ids)`.
pub fn compute_mutation_idempotency_key(
    scope_tag: &str,
    account_id: &str,
    source_folder: &str,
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
    hasher.update(source_folder.as_bytes());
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
    /// `(account_id, source_folder)` deterministic idempotent `mutation_queue`
    /// insertion, ADR-002 `approval_queue` enforcement for `expunge`, and
    /// `audit_logs` recording.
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
        let checks =
            evaluate_message_protections_tx(&tx, &deduped_ids, req.action)?;

        let mut eligible: Vec<(String, String, String, u32, bool)> = Vec::new();
        let mut errors: Vec<CleanupMessageErrorDto> = Vec::new();

        for check in checks {
            match check {
                MessageProtectionCheck::Eligible {
                    message_id,
                    account_id,
                    remote_folder,
                    remote_uid,
                    remote_uid_valid,
                    ..
                } => eligible.push((
                    message_id,
                    account_id,
                    remote_folder,
                    remote_uid,
                    remote_uid_valid,
                )),
                MessageProtectionCheck::AlreadyInTargetRole { .. } => {}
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
                eligible.iter().map(|(id, _, _, _, _)| id.clone()).collect();
            let proposal_id = format!("prop-{}", Uuid::new_v4());
            let scheduled_window =
                approval_policy.next_window_label(current_hhmm);
            let created_rfc = format_unix_rfc3339(now_secs);
            let ttl_secs = crate::storage::get_approval_policy_on_conn(&tx)?
                .proposal_ttl_secs;
            let expires_epoch = now_secs
                .saturating_add(i64::try_from(ttl_secs).unwrap_or(i64::MAX));
            let payload_json =
                serde_json::to_string(&ExpungeCleanupApprovalPayload {
                    message_ids: eligible_ids.clone(),
                    action: Some(CleanupAction::Expunge),
                    reason: req.reason.clone(),
                })?;

            tx.execute(
                "INSERT INTO approval_queue (
                    id, kind, title, affected_count, source, payload_json,
                    status, urgent_interactive, created_at, scheduled_window,
                    expires_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    proposal_id,
                    ApprovalKind::ExpungeMessages.as_str(),
                    format!("彻底删除 {} 封邮件", eligible_ids.len()),
                    i64::try_from(eligible_ids.len()).unwrap_or(i64::MAX),
                    ApprovalSource::BulkCleanup.as_str(),
                    payload_json,
                    ApprovalStatus::PendingBatchReview.as_str(),
                    i32::from(req.urgent_interactive.unwrap_or(false)),
                    created_rfc,
                    scheduled_window,
                    expires_epoch,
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
                0_i32,
                MessageBehaviorAction::Trashed,
                "cleanup.trash",
            ),
            CleanupAction::Expunge => {
                return Err(CoreError::InvalidInput(
                    "unexpected expunge in reversible path".to_owned(),
                ));
            }
        };

        let mut by_account_folder: BTreeMap<
            (String, String),
            Vec<(String, u32)>,
        > = BTreeMap::new();
        for (msg_id, account_id, remote_folder, remote_uid, remote_uid_valid) in
            eligible
        {
            let folder = remote_folder.trim().to_owned();
            if !remote_uid_valid || remote_uid == 0 || folder.is_empty() {
                errors.push(CleanupMessageErrorDto {
                    message_id: msg_id,
                    message:
                        "remote folder UID is pending sync; sync folder before moving"
                            .to_owned(),
                });
            } else {
                by_account_folder
                    .entry((account_id, folder))
                    .or_default()
                    .push((msg_id, remote_uid));
            }
        }

        let mut queued_mutation_ids = Vec::new();
        let mut affected_count = 0_u32;
        let mut replayed_audit_id: Option<String> = None;

        for ((account_id, source_folder), mut pairs) in by_account_folder {
            pairs.sort_by(|a, b| a.0.cmp(&b.0));
            let sorted_ids: Vec<String> =
                pairs.iter().map(|(id, _)| id.clone()).collect();
            let sorted_uids: Vec<u32> =
                pairs.iter().map(|(_, uid)| *uid).collect();
            let msg_json = serde_json::to_string(&sorted_ids)?;
            let uids_json = serde_json::to_string(&sorted_uids)?;
            let idempotency_key = compute_mutation_idempotency_key(
                "cleanup",
                &account_id,
                &source_folder,
                mut_action,
                &sorted_ids,
            );
            let (mut_id, existing_audit_id, was_inserted) =
                enqueue_mutation_on_tx(
                    &tx,
                    &idempotency_key,
                    &account_id,
                    &source_folder,
                    mut_action,
                    &msg_json,
                    &uids_json,
                    Some(&audit_id),
                    now_secs,
                )?;
            if !was_inserted {
                if replayed_audit_id.is_none() {
                    replayed_audit_id = existing_audit_id;
                }
                continue;
            }

            queued_mutation_ids.push(mut_id);
            for msg_id in &sorted_ids {
                // Local folder changed ahead of remote IMAP completion; mark
                // `remote_uid_valid = 0` until `COPYUID` or target-folder sync
                // refreshes the folder-scoped UID.
                tx.execute(
                    "UPDATE messages
                     SET folder_role = ?2,
                         is_deleted_local = ?3,
                         cleaned_at = COALESCE(cleaned_at, ?4),
                         remote_uid_valid = 0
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
                    "INSERT INTO message_behaviors (
                        id, message_id, action, created_at
                     ) VALUES (?1, ?2, ?3, ?4)",
                    params![
                        format!("beh-{}", Uuid::new_v4()),
                        msg_id,
                        beh_action.as_str(),
                        now_secs
                    ],
                )?;
                affected_count = affected_count.saturating_add(1);
            }
        }

        // Pure idempotent replay (already in target role or matched existing
        // `UNIQUE(idempotency_key)`): emit zero duplicate mutations, zero
        // duplicate behavior events, and zero duplicate audit rows.
        if affected_count == 0 && errors.is_empty() {
            return Ok(ExecuteCleanupResponseDto {
                status: CleanupExecutionStatus::Completed,
                affected_count: 0,
                queued_proposal_id: None,
                scheduled_window: None,
                audit_id: replayed_audit_id.unwrap_or_default(),
                errors,
            });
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
        let (sorted_ids, sorted_uids) =
            if batch.message_ids.len() == batch.remote_uids.len() {
                let mut pairs: Vec<(String, u32)> = batch
                    .message_ids
                    .iter()
                    .cloned()
                    .zip(batch.remote_uids.iter().copied())
                    .collect();
                pairs.sort_by(|a, b| a.0.cmp(&b.0));
                (
                    pairs.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>(),
                    pairs.iter().map(|(_, uid)| *uid).collect::<Vec<_>>(),
                )
            } else {
                let mut ids = batch.message_ids.to_vec();
                ids.sort_unstable();
                let mut uids = batch.remote_uids.to_vec();
                uids.sort_unstable();
                (ids, uids)
            };

        let source_folder = if batch.source_folder.trim().is_empty() {
            "INBOX"
        } else {
            batch.source_folder.trim()
        };
        let msg_json = serde_json::to_string(&sorted_ids)?;
        let uids_json = serde_json::to_string(&sorted_uids)?;
        let id = format!("mut-{}", Uuid::new_v4());
        let inserted = self.conn.execute(
            "INSERT OR IGNORE INTO mutation_queue (
                id, idempotency_key, account_id, source_folder, target_folder,
                action, message_ids_json, remote_uids_json, status, retry_count,
                max_retries, next_attempt_at, audit_id, created_at, updated_at
             ) VALUES (
                ?1, ?2, ?3, ?4, NULL, ?5, ?6, ?7, 'pending', 0, ?8, ?9, ?10, ?9,
                ?9
             )",
            params![
                id,
                batch.idempotency_key,
                batch.account_id,
                source_folder,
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
                id, idempotency_key, account_id, source_folder, action,
                message_ids_json, remote_uids_json, status, retry_count,
                max_retries, next_attempt_at, last_error, audit_id, created_at,
                updated_at, completed_at, target_folder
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
                id, idempotency_key, account_id, source_folder, action,
                message_ids_json, remote_uids_json, status, retry_count,
                max_retries, next_attempt_at, last_error, audit_id, created_at,
                updated_at, completed_at, target_folder
             FROM mutation_queue
             WHERE (?1 IS NULL OR account_id = ?1)
             ORDER BY created_at ASC, rowid ASC",
        )?;
        let rows = stmt.query_map(params![account_id], map_mutation_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "transactional outbox enqueue mirrors mutation_queue columns directly"
)]
pub(super) fn enqueue_mutation_on_tx(
    tx: &rusqlite::Transaction<'_>,
    idempotency_key: &str,
    account_id: &str,
    source_folder: &str,
    action: MutationAction,
    message_ids_json: &str,
    remote_uids_json: &str,
    audit_id: Option<&str>,
    now_secs: i64,
) -> Result<(String, Option<String>, bool), CoreError> {
    enqueue_mutation_with_target_on_tx(
        tx,
        idempotency_key,
        account_id,
        source_folder,
        None,
        action,
        message_ids_json,
        remote_uids_json,
        audit_id,
        now_secs,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "transactional outbox enqueue mirrors mutation_queue columns directly"
)]
pub(crate) fn enqueue_mutation_with_target_on_tx(
    tx: &rusqlite::Transaction<'_>,
    idempotency_key: &str,
    account_id: &str,
    source_folder: &str,
    target_folder: Option<&str>,
    action: MutationAction,
    message_ids_json: &str,
    remote_uids_json: &str,
    audit_id: Option<&str>,
    now_secs: i64,
) -> Result<(String, Option<String>, bool), CoreError> {
    let id = format!("mut-{}", Uuid::new_v4());
    let inserted = tx.execute(
        "INSERT OR IGNORE INTO mutation_queue (
            id, idempotency_key, account_id, source_folder, target_folder,
            action, message_ids_json, remote_uids_json, status, retry_count,
            max_retries, next_attempt_at, audit_id, created_at, updated_at
         ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'pending', 0, ?9, ?10, ?11, ?10,
            ?10
         )",
        params![
            id,
            idempotency_key,
            account_id,
            source_folder,
            target_folder,
            action.as_str(),
            message_ids_json,
            remote_uids_json,
            i64::from(DEFAULT_MUTATION_MAX_RETRIES),
            now_secs,
            audit_id,
        ],
    )?;
    if inserted == 0 {
        let (existing_id, existing_audit_id): (String, Option<String>) = tx
            .query_row(
                "SELECT id, audit_id FROM mutation_queue WHERE idempotency_key = ?1",
                params![idempotency_key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
        Ok((existing_id, existing_audit_id, false))
    } else {
        Ok((id, audit_id.map(str::to_owned), true))
    }
}

fn map_mutation_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<MutationQueueItem> {
    let action_raw: String = row.get(4)?;
    let msg_json: String = row.get(5)?;
    let uids_json: String = row.get(6)?;
    let status_raw: String = row.get(7)?;
    let retry_i64: i64 = row.get(8)?;
    let max_i64: i64 = row.get(9)?;

    let message_ids: Vec<String> =
        serde_json::from_str(&msg_json).unwrap_or_default();
    let remote_uids: Vec<u32> =
        serde_json::from_str(&uids_json).unwrap_or_default();

    Ok(MutationQueueItem {
        id: row.get(0)?,
        idempotency_key: row.get(1)?,
        account_id: row.get(2)?,
        source_folder: row.get(3)?,
        target_folder: row.get(16)?,
        action: parse_db_enum(4, &action_raw, MutationAction::from_db)?,
        message_ids,
        remote_uids,
        status: parse_db_enum(7, &status_raw, MutationStatus::from_db)?,
        retry_count: retry_i64.max(0) as u32,
        max_retries: max_i64.max(1) as u32,
        next_attempt_at: row.get(10)?,
        last_error: row.get(11)?,
        audit_id: row.get(12)?,
        created_at: row.get(13)?,
        updated_at: row.get(14)?,
        completed_at: row.get(15)?,
    })
}
