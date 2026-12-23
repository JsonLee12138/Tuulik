//! ADR-002 batched approval preparation, rejection, fail-closed `Expunge`
//! verification, and distillation proposal application.

use std::collections::BTreeMap;

use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use super::dto::{
    BatchApprovalItemResultDto, BatchApprovalResultStatus, CleanupAction,
    MessageUnsubscribeInfo, MutationAction, UnsubscribeSenderResponseDto,
    UnsubscribeStatus,
};
use super::guard::{MessageProtectionCheck, evaluate_message_protections_tx};
use super::outbox::{
    CategoryDeleteApprovalPayload, CategoryUpdateApprovalPayload,
    ExpungeCleanupApprovalPayload, McpHighRiskUnsubscribePayload,
    McpSendEmailApprovalPayload, compute_mutation_idempotency_key,
    enqueue_mutation_on_tx,
};
use crate::analytics::MessageBehaviorAction;
use crate::distillation::DistillationApprovalPayload;
use crate::domain::{
    ApprovalKind, ApprovalSource, ApprovalStatus, RuleMatchType, RuleSource,
    Urgency,
};
use crate::dto::{
    ApprovalDecisionDto, DeleteCategoryRequest, SendMailRequest,
    SendMailResponseDto, UpdateCategoryRequest,
};
use crate::error::CoreError;
use crate::service::format_unix_rfc3339;
use crate::storage::{ApprovalRecord, Storage};

/// Prepared result returned by [`Storage::prepare_approval_decision`] inside
/// `TuulikService::resolve_approval_batch`.
#[derive(Clone, Debug)]
pub(crate) enum PreparedApprovalContext {
    ImmediateOutcome(BatchApprovalItemResultDto),
    NeedsExecution {
        record: Box<ApprovalRecord>,
        decision: ApprovalDecisionDto,
    },
}

/// Prepared MCP `high_risk_unsubscribe` proposal ready to execute RFC 8058
/// HTTP unsubscribe outside the `SQLite` lock under `IpcDispatcher`'s per-
/// `proposal_id` in-flight guard.
#[derive(Clone, Debug)]
pub struct PreparedMcpUnsubscribe {
    pub record: ApprovalRecord,
    pub unsubscribe_info: MessageUnsubscribeInfo,
    pub reviewer_note: Option<String>,
}

/// Outcome of preparing an MCP `high_risk_unsubscribe` decision.
#[derive(Clone, Debug)]
pub enum McpUnsubscribePrepareOutcome {
    Ready(Box<PreparedMcpUnsubscribe>),
    ImmediateOutcome(BatchApprovalItemResultDto),
}

/// Prepared MCP `send_email` proposal ready to execute SMTP delivery outside
/// the `SQLite` lock under `IpcDispatcher`'s per-`proposal_id` in-flight guard.
#[derive(Clone, Debug)]
pub struct PreparedMcpSendEmail {
    pub record: ApprovalRecord,
    pub request: SendMailRequest,
    pub reviewer_note: Option<String>,
}

/// Outcome of preparing an MCP `send_email` decision.
#[derive(Clone, Debug)]
pub enum McpSendEmailPrepareOutcome {
    Ready(Box<PreparedMcpSendEmail>),
    ImmediateOutcome(BatchApprovalItemResultDto),
}

impl Storage {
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
            record: Box::new(record),
            decision: decision.clone(),
        })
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
                execute_expunge_approval_tx(
                    tx,
                    record,
                    reviewer_note,
                    os_auth_verified,
                    now_secs,
                    &resolved_at,
                    &audit_id,
                )
            }
            ApprovalKind::HighRiskRuleChange => execute_distill_approval_tx(
                tx,
                record,
                reviewer_note,
                os_auth_verified,
                now_secs,
                &resolved_at,
                &audit_id,
            ),
            ApprovalKind::HighRiskUnsubscribe => {
                if record.summary.source == ApprovalSource::McpClient {
                    Ok(BatchApprovalItemResultDto {
                        proposal_id: record.summary.id.clone(),
                        status: BatchApprovalResultStatus::Failed,
                        os_auth_verified: false,
                        message: "fail-closed: MCP high_risk_unsubscribe requires daemon UnsubscribeExecutor"
                            .to_owned(),
                    })
                } else {
                    execute_distill_approval_tx(
                        tx,
                        record,
                        reviewer_note,
                        os_auth_verified,
                        now_secs,
                        &resolved_at,
                        &audit_id,
                    )
                }
            }
            ApprovalKind::UpdateCategory => {
                execute_update_category_approval_tx(
                    tx,
                    record,
                    reviewer_note,
                    now_secs,
                    &resolved_at,
                    &audit_id,
                )
            }
            ApprovalKind::DeleteCategory => {
                execute_delete_category_approval_tx(
                    tx,
                    record,
                    reviewer_note,
                    now_secs,
                    &resolved_at,
                    &audit_id,
                )
            }
            ApprovalKind::SendEmail => Ok(BatchApprovalItemResultDto {
                proposal_id: record.summary.id.clone(),
                status: BatchApprovalResultStatus::Failed,
                os_auth_verified: false,
                message: "fail-closed: MCP send_email requires daemon SendMailExecutor"
                    .to_owned(),
            }),
        }
    }

    /// Return whether `proposal_id` is an MCP `send_email` proposal requiring
    /// `IpcDispatcher`'s per-`proposal_id` in-flight guard and
    /// `SendMailExecutor`.
    pub fn is_mcp_send_email_proposal(
        &self,
        proposal_id: &str,
    ) -> Result<bool, CoreError> {
        let Some(record) = self.get_approval(proposal_id)? else {
            return Ok(false);
        };
        Ok(record.summary.kind == ApprovalKind::SendEmail
            && record.summary.source == ApprovalSource::McpClient)
    }

    /// Prepare an MCP `send_email` proposal for lock-free SMTP delivery,
    /// expiring stale proposals first and validating status + account presence.
    pub fn prepare_mcp_send_email_execution(
        &mut self,
        decision: &ApprovalDecisionDto,
        now_secs: i64,
    ) -> Result<McpSendEmailPrepareOutcome, CoreError> {
        let _ = self.expire_stale_approvals(now_secs)?;
        let Some(record) = self.get_approval(&decision.proposal_id)? else {
            return Ok(McpSendEmailPrepareOutcome::ImmediateOutcome(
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
            return Ok(McpSendEmailPrepareOutcome::ImmediateOutcome(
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
            return Ok(McpSendEmailPrepareOutcome::ImmediateOutcome(outcome));
        }

        if record.summary.kind != ApprovalKind::SendEmail
            || record.summary.source != ApprovalSource::McpClient
        {
            return Ok(McpSendEmailPrepareOutcome::ImmediateOutcome(
                BatchApprovalItemResultDto {
                    proposal_id: record.summary.id,
                    status: BatchApprovalResultStatus::Failed,
                    os_auth_verified: false,
                    message: "fail-closed: proposal is not an MCP send_email"
                        .to_owned(),
                },
            ));
        }

        let payload: McpSendEmailApprovalPayload = match serde_json::from_str(
            &record.payload_json,
        ) {
            Ok(p) => p,
            Err(err) => {
                return Ok(McpSendEmailPrepareOutcome::ImmediateOutcome(
                    BatchApprovalItemResultDto {
                        proposal_id: record.summary.id,
                        status: BatchApprovalResultStatus::Failed,
                        os_auth_verified: false,
                        message: format!(
                            "fail-closed: invalid MCP send_email payload: {err}"
                        ),
                    },
                ));
            }
        };

        let account_exists: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1 FROM accounts WHERE id = ?1",
                params![payload.account_id],
                |r| r.get(0),
            )
            .optional()?;
        if account_exists.is_none() {
            return Ok(McpSendEmailPrepareOutcome::ImmediateOutcome(
                BatchApprovalItemResultDto {
                    proposal_id: record.summary.id,
                    status: BatchApprovalResultStatus::Failed,
                    os_auth_verified: false,
                    message: format!(
                        "fail-closed: sending account `{}` not found",
                        payload.account_id
                    ),
                },
            ));
        }

        let request = SendMailRequest {
            account_id: payload.account_id,
            to: payload.to,
            cc: payload.cc,
            bcc: payload.bcc,
            subject: payload.subject,
            body_html: payload.body_html,
            body_text: payload.body_text,
            attachments: Vec::new(),
            draft_id: None,
        };

        Ok(McpSendEmailPrepareOutcome::Ready(Box::new(
            PreparedMcpSendEmail {
                record,
                request,
                reviewer_note: decision.reviewer_note.clone(),
            },
        )))
    }

    /// Atomically persist the terminal state (or fail-closed error audit) of
    /// an MCP `send_email` execution via a CAS `WHERE id = ?1 AND status =
    /// 'pending_batch_review'` update.
    pub fn finalize_mcp_send_email_execution(
        &mut self,
        prepared: &PreparedMcpSendEmail,
        outcome: Result<&SendMailResponseDto, &str>,
        now_secs: i64,
    ) -> Result<BatchApprovalItemResultDto, CoreError> {
        let proposal_id = &prepared.record.summary.id;
        let resolved_at = format_unix_rfc3339(now_secs);
        let audit_id = Uuid::new_v4().to_string();
        let tx = self.immediate_tx()?;

        match outcome {
            Ok(resp) => {
                let affected = tx.execute(
                    "UPDATE approval_queue
                     SET status = ?2, resolved_at = ?3, reviewer_note = ?4
                     WHERE id = ?1 AND status = ?5",
                    params![
                        proposal_id,
                        ApprovalStatus::Executed.as_str(),
                        resolved_at,
                        prepared.reviewer_note.as_deref(),
                        ApprovalStatus::PendingBatchReview.as_str(),
                    ],
                )?;
                if affected == 0 {
                    return Ok(BatchApprovalItemResultDto {
                        proposal_id: proposal_id.clone(),
                        status: BatchApprovalResultStatus::Failed,
                        os_auth_verified: false,
                        message: format!(
                            "approval proposal `{proposal_id}` is already resolved"
                        ),
                    });
                }
                let rcpt_count = i64::try_from(
                    prepared.request.to.len()
                        + prepared.request.cc.len()
                        + prepared.request.bcc.len(),
                )
                .unwrap_or(0);
                tx.execute(
                    "INSERT INTO audit_logs (
                        id, actor, action, affected_count, os_auth_verified,
                        detail_json, created_at
                     ) VALUES (?1, 'gui_user', ?2, ?3, 0, ?4, ?5)",
                    params![
                        audit_id,
                        ApprovalKind::SendEmail.as_str(),
                        rcpt_count,
                        serde_json::json!({
                            "proposalId": proposal_id,
                            "accountId": prepared.request.account_id,
                            "rfcMessageId": resp.rfc_message_id,
                            "smtpResponse": resp.smtp_response,
                            "recipientCount": rcpt_count,
                            "subject": prepared.request.subject,
                            "status": ApprovalStatus::Executed.as_str(),
                            "reviewerNote": prepared.reviewer_note,
                        })
                        .to_string(),
                        now_secs,
                    ],
                )?;
                tx.commit()?;
                Ok(BatchApprovalItemResultDto {
                    proposal_id: proposal_id.clone(),
                    status: BatchApprovalResultStatus::Executed,
                    os_auth_verified: false,
                    message: format!("email sent ({})", resp.rfc_message_id),
                })
            }
            Err(err_msg) => {
                tx.execute(
                    "INSERT INTO audit_logs (
                        id, actor, action, affected_count, os_auth_verified,
                        detail_json, created_at
                     ) VALUES (?1, 'gui_user', 'send_email:failed', 0, 0, ?2, ?3)",
                    params![
                        audit_id,
                        serde_json::json!({
                            "proposalId": proposal_id,
                            "accountId": prepared.request.account_id,
                            "subject": prepared.request.subject,
                            "status": ApprovalStatus::PendingBatchReview.as_str(),
                            "error": err_msg,
                            "reviewerNote": prepared.reviewer_note,
                        })
                        .to_string(),
                        now_secs,
                    ],
                )?;
                tx.commit()?;
                Ok(BatchApprovalItemResultDto {
                    proposal_id: proposal_id.clone(),
                    status: BatchApprovalResultStatus::Failed,
                    os_auth_verified: false,
                    message: err_msg.to_owned(),
                })
            }
        }
    }

    /// Return whether `proposal_id` is an MCP `high_risk_unsubscribe` proposal
    /// requiring `IpcDispatcher`'s per-`proposal_id` in-flight guard and
    /// `UnsubscribeExecutor`.
    pub fn is_mcp_unsubscribe_proposal(
        &self,
        proposal_id: &str,
    ) -> Result<bool, CoreError> {
        let Some(record) = self.get_approval(proposal_id)? else {
            return Ok(false);
        };
        Ok(record.summary.kind == ApprovalKind::HighRiskUnsubscribe
            && record.summary.source == ApprovalSource::McpClient)
    }

    /// Prepare an MCP `high_risk_unsubscribe` proposal for lock-free HTTP
    /// execution, expiring stale proposals first and validating status +
    /// `CleanupGuard` protections.
    pub fn prepare_mcp_unsubscribe_execution(
        &mut self,
        decision: &ApprovalDecisionDto,
        now_secs: i64,
    ) -> Result<McpUnsubscribePrepareOutcome, CoreError> {
        let _ = self.expire_stale_approvals(now_secs)?;
        let Some(record) = self.get_approval(&decision.proposal_id)? else {
            return Ok(McpUnsubscribePrepareOutcome::ImmediateOutcome(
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
            return Ok(McpUnsubscribePrepareOutcome::ImmediateOutcome(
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
            return Ok(McpUnsubscribePrepareOutcome::ImmediateOutcome(outcome));
        }

        if record.summary.kind != ApprovalKind::HighRiskUnsubscribe
            || record.summary.source != ApprovalSource::McpClient
        {
            return Ok(McpUnsubscribePrepareOutcome::ImmediateOutcome(
                BatchApprovalItemResultDto {
                    proposal_id: record.summary.id,
                    status: BatchApprovalResultStatus::Failed,
                    os_auth_verified: false,
                    message: "fail-closed: proposal is not an MCP high_risk_unsubscribe".to_owned(),
                },
            ));
        }

        let payload: McpHighRiskUnsubscribePayload = match serde_json::from_str(
            &record.payload_json,
        ) {
            Ok(p) => p,
            Err(err) => {
                return Ok(McpUnsubscribePrepareOutcome::ImmediateOutcome(
                    BatchApprovalItemResultDto {
                        proposal_id: record.summary.id,
                        status: BatchApprovalResultStatus::Failed,
                        os_auth_verified: false,
                        message: format!(
                            "fail-closed: invalid MCP unsubscribe payload: {err}"
                        ),
                    },
                ));
            }
        };

        let protection = {
            let tx = self.conn.transaction()?;
            let checks = evaluate_message_protections_tx(
                &tx,
                std::slice::from_ref(&payload.message_id),
                CleanupAction::Expunge,
            )?;
            checks.into_iter().next()
        };
        if !matches!(protection, Some(MessageProtectionCheck::Eligible { .. }))
        {
            return Ok(McpUnsubscribePrepareOutcome::ImmediateOutcome(
                BatchApprovalItemResultDto {
                    proposal_id: record.summary.id,
                    status: BatchApprovalResultStatus::Failed,
                    os_auth_verified: false,
                    message: "fail-closed: message excluded by protection rules or not found".to_owned(),
                },
            ));
        }

        let Some(unsubscribe_info) =
            self.get_message_unsubscribe_info(&payload.message_id)?
        else {
            return Ok(McpUnsubscribePrepareOutcome::ImmediateOutcome(
                BatchApprovalItemResultDto {
                    proposal_id: record.summary.id,
                    status: BatchApprovalResultStatus::Failed,
                    os_auth_verified: false,
                    message: format!(
                        "fail-closed: message `{}` not found for unsubscribe",
                        payload.message_id
                    ),
                },
            ));
        };

        Ok(McpUnsubscribePrepareOutcome::Ready(Box::new(
            PreparedMcpUnsubscribe {
                record,
                unsubscribe_info,
                reviewer_note: decision.reviewer_note.clone(),
            },
        )))
    }

    /// Atomically persist the terminal state (or fail-closed denial audit) of
    /// an MCP `high_risk_unsubscribe` execution via a CAS `WHERE id = ?1 AND
    /// status = 'pending_batch_review'` update.
    pub fn finalize_mcp_unsubscribe_execution(
        &mut self,
        prepared: &PreparedMcpUnsubscribe,
        result: &UnsubscribeSenderResponseDto,
        now_secs: i64,
    ) -> Result<BatchApprovalItemResultDto, CoreError> {
        let proposal_id = &prepared.record.summary.id;
        let resolved_at = format_unix_rfc3339(now_secs);
        let audit_id = Uuid::new_v4().to_string();
        let tx = self.immediate_tx()?;

        match result.status {
            UnsubscribeStatus::Unsubscribed
            | UnsubscribeStatus::MailtoRequired => {
                let (db_status, batch_status, affected_count) =
                    if result.status == UnsubscribeStatus::Unsubscribed {
                        (
                            ApprovalStatus::Executed,
                            BatchApprovalResultStatus::Executed,
                            1_i64,
                        )
                    } else {
                        (
                            ApprovalStatus::Approved,
                            BatchApprovalResultStatus::Approved,
                            0_i64,
                        )
                    };
                let affected = tx.execute(
                    "UPDATE approval_queue
                     SET status = ?2, resolved_at = ?3, reviewer_note = ?4
                     WHERE id = ?1 AND status = ?5",
                    params![
                        proposal_id,
                        db_status.as_str(),
                        resolved_at,
                        prepared.reviewer_note.as_deref(),
                        ApprovalStatus::PendingBatchReview.as_str(),
                    ],
                )?;
                if affected == 0 {
                    return Ok(BatchApprovalItemResultDto {
                        proposal_id: proposal_id.clone(),
                        status: BatchApprovalResultStatus::Failed,
                        os_auth_verified: false,
                        message: format!(
                            "approval proposal `{proposal_id}` is already resolved"
                        ),
                    });
                }
                tx.execute(
                    "INSERT INTO audit_logs (
                        id, actor, action, affected_count, os_auth_verified,
                        detail_json, created_at
                     ) VALUES (?1, 'gui_user', ?2, ?3, 0, ?4, ?5)",
                    params![
                        audit_id,
                        ApprovalKind::HighRiskUnsubscribe.as_str(),
                        affected_count,
                        serde_json::json!({
                            "proposalId": proposal_id,
                            "messageId": prepared.unsubscribe_info.message_id,
                            "status": db_status.as_str(),
                            "unsubscribeStatus": result.status,
                            "method": result.method,
                            "target": result.target,
                            "message": result.message,
                            "reviewerNote": prepared.reviewer_note,
                        })
                        .to_string(),
                        now_secs,
                    ],
                )?;
                tx.commit()?;
                Ok(BatchApprovalItemResultDto {
                    proposal_id: proposal_id.clone(),
                    status: batch_status,
                    os_auth_verified: false,
                    message: result.message.clone(),
                })
            }
            UnsubscribeStatus::Unsupported | UnsubscribeStatus::Failed => {
                tx.execute(
                    "INSERT INTO audit_logs (
                        id, actor, action, affected_count, os_auth_verified,
                        detail_json, created_at
                     ) VALUES (?1, 'gui_user', 'high_risk_unsubscribe:failed', 0, 0, ?2, ?3)",
                    params![
                        audit_id,
                        serde_json::json!({
                            "proposalId": proposal_id,
                            "messageId": prepared.unsubscribe_info.message_id,
                            "status": ApprovalStatus::PendingBatchReview.as_str(),
                            "unsubscribeStatus": result.status,
                            "method": result.method,
                            "target": result.target,
                            "message": result.message,
                            "reviewerNote": prepared.reviewer_note,
                        })
                        .to_string(),
                        now_secs,
                    ],
                )?;
                tx.commit()?;
                Ok(BatchApprovalItemResultDto {
                    proposal_id: proposal_id.clone(),
                    status: BatchApprovalResultStatus::Failed,
                    os_auth_verified: false,
                    message: result.message.clone(),
                })
            }
        }
    }
}

fn execute_update_category_approval_tx(
    tx: rusqlite::Transaction<'_>,
    record: &ApprovalRecord,
    reviewer_note: Option<&str>,
    now_secs: i64,
    resolved_at: &str,
    audit_id: &str,
) -> Result<BatchApprovalItemResultDto, CoreError> {
    let payload: CategoryUpdateApprovalPayload =
        match serde_json::from_str(&record.payload_json) {
            Ok(p) => p,
            Err(err) => {
                return Ok(BatchApprovalItemResultDto {
                    proposal_id: record.summary.id.clone(),
                    status: BatchApprovalResultStatus::Failed,
                    os_auth_verified: false,
                    message: format!(
                        "fail-closed: invalid update_category payload: {err}"
                    ),
                });
            }
        };

    let req = UpdateCategoryRequest {
        category_id: payload.category_id.clone(),
        name: payload.name,
        description_prompt: payload.description_prompt,
        default_urgency: payload.default_urgency,
        default_merge: payload.default_merge,
        color_token: payload.color_token,
        sort_order: payload.sort_order,
    };
    let updated = match crate::storage::apply_category_update_tx(
        &tx, &req, "gui_user", now_secs,
    ) {
        Ok(cat) => cat,
        Err(err) => {
            return Ok(BatchApprovalItemResultDto {
                proposal_id: record.summary.id.clone(),
                status: BatchApprovalResultStatus::Failed,
                os_auth_verified: false,
                message: format!("category update failed: {err}"),
            });
        }
    };

    let affected = tx.execute(
        "UPDATE approval_queue
         SET status = ?2, resolved_at = ?3, reviewer_note = ?4
         WHERE id = ?1 AND status = ?5",
        params![
            record.summary.id,
            ApprovalStatus::Executed.as_str(),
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
        "INSERT INTO audit_logs (
            id, actor, action, affected_count, os_auth_verified,
            detail_json, created_at
         ) VALUES (?1, 'gui_user', 'update_category.executed', 1, 0, ?2, ?3)",
        params![
            audit_id,
            serde_json::json!({
                "proposalId": record.summary.id,
                "categoryId": updated.id,
                "name": updated.name,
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
        os_auth_verified: false,
        message: format!("updated category `{}`", updated.id),
    })
}

fn execute_delete_category_approval_tx(
    tx: rusqlite::Transaction<'_>,
    record: &ApprovalRecord,
    reviewer_note: Option<&str>,
    now_secs: i64,
    resolved_at: &str,
    audit_id: &str,
) -> Result<BatchApprovalItemResultDto, CoreError> {
    let payload: CategoryDeleteApprovalPayload =
        match serde_json::from_str(&record.payload_json) {
            Ok(p) => p,
            Err(err) => {
                return Ok(BatchApprovalItemResultDto {
                    proposal_id: record.summary.id.clone(),
                    status: BatchApprovalResultStatus::Failed,
                    os_auth_verified: false,
                    message: format!(
                        "fail-closed: invalid delete_category payload: {err}"
                    ),
                });
            }
        };

    let req = DeleteCategoryRequest {
        category_id: payload.category_id.clone(),
        fallback_category_id: payload.fallback_category_id,
    };
    let deleted = match crate::storage::apply_category_delete_tx(
        &tx, &req, "gui_user", now_secs,
    ) {
        Ok(res) => res,
        Err(err) => {
            return Ok(BatchApprovalItemResultDto {
                proposal_id: record.summary.id.clone(),
                status: BatchApprovalResultStatus::Failed,
                os_auth_verified: false,
                message: format!("category deletion failed: {err}"),
            });
        }
    };

    let affected = tx.execute(
        "UPDATE approval_queue
         SET status = ?2, resolved_at = ?3, reviewer_note = ?4
         WHERE id = ?1 AND status = ?5",
        params![
            record.summary.id,
            ApprovalStatus::Executed.as_str(),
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
        "INSERT INTO audit_logs (
            id, actor, action, affected_count, os_auth_verified,
            detail_json, created_at
         ) VALUES (?1, 'gui_user', 'delete_category.executed', ?2, 0, ?3, ?4)",
        params![
            audit_id,
            i64::try_from(deleted.reassigned_message_count).unwrap_or(i64::MAX),
            serde_json::json!({
                "proposalId": record.summary.id,
                "categoryId": deleted.category_id,
                "fallbackCategoryId": deleted.fallback_category_id,
                "reassignedMessageCount": deleted.reassigned_message_count,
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
        os_auth_verified: false,
        message: format!(
            "deleted category `{}` (reassigned {} messages to `{}`)",
            deleted.category_id,
            deleted.reassigned_message_count,
            deleted.fallback_category_id
        ),
    })
}

fn execute_distill_approval_tx(
    tx: rusqlite::Transaction<'_>,
    record: &ApprovalRecord,
    reviewer_note: Option<&str>,
    os_auth_verified: bool,
    now_secs: i64,
    resolved_at: &str,
    audit_id: &str,
) -> Result<BatchApprovalItemResultDto, CoreError> {
    let payload = match serde_json::from_str::<DistillationApprovalPayload>(
        &record.payload_json,
    ) {
        Ok(payload) => payload,
        Err(err) => {
            return Ok(BatchApprovalItemResultDto {
                proposal_id: record.summary.id.clone(),
                status: BatchApprovalResultStatus::Failed,
                os_auth_verified,
                message: format!(
                    "fail-closed: invalid or corrupted proposal payload: {err}"
                ),
            });
        }
    };
    let (result_status, approval_db_status, detail_msg) =
        apply_distillation_approval_payload_tx(&tx, &payload, now_secs)?;

    if result_status == BatchApprovalResultStatus::Failed {
        return Ok(BatchApprovalItemResultDto {
            proposal_id: record.summary.id.clone(),
            status: BatchApprovalResultStatus::Failed,
            os_auth_verified,
            message: detail_msg,
        });
    }

    let updated = tx.execute(
        "UPDATE approval_queue
         SET status = ?2, resolved_at = ?3, reviewer_note = ?4
         WHERE id = ?1 AND status = ?5",
        params![
            record.summary.id,
            approval_db_status.as_str(),
            resolved_at,
            reviewer_note,
            ApprovalStatus::PendingBatchReview.as_str(),
        ],
    )?;
    if updated == 0 {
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
         SET status = 'applied', resolved_at = ?2
         WHERE approval_id = ?1 AND status = 'pending'",
        params![record.summary.id, now_secs],
    )?;
    tx.execute(
        "INSERT INTO audit_logs (
            id, actor, action, affected_count, os_auth_verified,
            detail_json, created_at
         ) VALUES (?1, 'gui_user', ?2, ?3, ?4, ?5, ?6)",
        params![
            audit_id,
            record.summary.kind.as_str(),
            i64::from(record.summary.affected_count),
            i32::from(os_auth_verified),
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
        os_auth_verified,
        message: detail_msg,
    })
}

fn execute_expunge_approval_tx(
    tx: rusqlite::Transaction<'_>,
    record: &ApprovalRecord,
    reviewer_note: Option<&str>,
    os_auth_verified: bool,
    now_secs: i64,
    resolved_at: &str,
    audit_id: &str,
) -> Result<BatchApprovalItemResultDto, CoreError> {
    let payload = match serde_json::from_str::<ExpungeCleanupApprovalPayload>(
        &record.payload_json,
    ) {
        Ok(payload) => payload,
        Err(err) => {
            return Ok(BatchApprovalItemResultDto {
                proposal_id: record.summary.id.clone(),
                status: BatchApprovalResultStatus::Failed,
                os_auth_verified,
                message: format!(
                    "fail-closed: invalid or corrupted cleanup proposal payload: {err}"
                ),
            });
        }
    };

    let cleanup_action = match record.summary.kind {
        ApprovalKind::ExpungeMessages => match payload.action {
            None | Some(CleanupAction::Expunge) => CleanupAction::Expunge,
            Some(other) => {
                return Ok(BatchApprovalItemResultDto {
                    proposal_id: record.summary.id.clone(),
                    status: BatchApprovalResultStatus::Failed,
                    os_auth_verified,
                    message: format!(
                        "fail-closed: expunge proposal cannot carry action `{}`",
                        other.as_str()
                    ),
                });
            }
        },
        ApprovalKind::BulkCrossCategoryDelete => match payload.action {
            Some(CleanupAction::Trash) => CleanupAction::Trash,
            Some(CleanupAction::Expunge) => CleanupAction::Expunge,
            Some(CleanupAction::Archive) => {
                return Ok(BatchApprovalItemResultDto {
                    proposal_id: record.summary.id.clone(),
                    status: BatchApprovalResultStatus::Failed,
                    os_auth_verified,
                    message: "fail-closed: bulk_cross_category_delete does not support `archive`".to_owned(),
                });
            }
            None => {
                return Ok(BatchApprovalItemResultDto {
                    proposal_id: record.summary.id.clone(),
                    status: BatchApprovalResultStatus::Failed,
                    os_auth_verified,
                    message: "fail-closed: bulk_cross_category_delete proposal missing `action` (`trash` or `expunge`)".to_owned(),
                });
            }
        },
        other => {
            return Ok(BatchApprovalItemResultDto {
                proposal_id: record.summary.id.clone(),
                status: BatchApprovalResultStatus::Failed,
                os_auth_verified,
                message: format!(
                    "fail-closed: unexpected proposal kind `{}`",
                    other.as_str()
                ),
            });
        }
    };

    let (mutation_action, target_role, is_deleted_local, beh_action) =
        match cleanup_action {
            CleanupAction::Trash => (
                MutationAction::Trash,
                "trash",
                0_i32,
                MessageBehaviorAction::Trashed,
            ),
            CleanupAction::Expunge => (
                MutationAction::Expunge,
                "expunged",
                1_i32,
                MessageBehaviorAction::Deleted,
            ),
            CleanupAction::Archive => unreachable!("archive rejected above"),
        };

    let checks = evaluate_message_protections_tx(
        &tx,
        &payload.message_ids,
        cleanup_action,
    )?;
    let mut by_account_folder: BTreeMap<(String, String), Vec<(String, u32)>> =
        BTreeMap::new();
    let mut skipped_count = 0_u32;
    let mut unverified_uid_count = 0_u32;

    for check in checks {
        match check {
            MessageProtectionCheck::Eligible {
                message_id,
                account_id,
                remote_folder,
                remote_uid,
                remote_uid_valid,
                ..
            } => {
                let folder = remote_folder.trim().to_owned();
                if !remote_uid_valid || remote_uid == 0 || folder.is_empty() {
                    unverified_uid_count =
                        unverified_uid_count.saturating_add(1);
                } else {
                    by_account_folder
                        .entry((account_id, folder))
                        .or_default()
                        .push((message_id, remote_uid));
                }
            }
            MessageProtectionCheck::ProtectedStarred { .. }
            | MessageProtectionCheck::ProtectedWhitelist { .. }
            | MessageProtectionCheck::NotFoundOrExpunged { .. }
            | MessageProtectionCheck::AlreadyInTargetRole { .. } => {
                skipped_count = skipped_count.saturating_add(1);
            }
        }
    }

    // Fail-closed: NEVER expunge or guess a Trash UID when any candidate lacks a
    // verified folder-scoped `remote_uid` for its `remote_folder`.
    if unverified_uid_count > 0 {
        tx.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
             ) VALUES (?1, 'gui_user', 'cleanup.expunge_deferred', 0, ?2, ?3, ?4)",
            params![
                audit_id,
                i32::from(os_auth_verified),
                serde_json::json!({
                    "proposalId": record.summary.id,
                    "status": "deferred_unverified_uid",
                    "unverifiedUidCount": unverified_uid_count,
                    "skippedProtectedCount": skipped_count,
                    "reviewerNote": reviewer_note,
                })
                .to_string(),
                now_secs,
            ],
        )?;
        tx.commit()?;
        return Ok(BatchApprovalItemResultDto {
            proposal_id: record.summary.id.clone(),
            status: BatchApprovalResultStatus::Failed,
            os_auth_verified,
            message: format!(
                "fail-closed: {unverified_uid_count} message(s) lack a verified folder-scoped remote UID; sync target folder before expunging"
            ),
        });
    }

    let mut executed_count = 0_u32;
    let mut mutation_ids = Vec::new();
    for ((account_id, source_folder), mut pairs) in by_account_folder {
        pairs.sort_by(|a, b| a.0.cmp(&b.0));
        let sorted_ids: Vec<String> =
            pairs.iter().map(|(id, _)| id.clone()).collect();
        let sorted_uids: Vec<u32> = pairs.iter().map(|(_, uid)| *uid).collect();
        let idempotency_key = compute_mutation_idempotency_key(
            &format!("approval:{}", record.summary.id),
            &account_id,
            &source_folder,
            mutation_action,
            &sorted_ids,
        );
        let (mut_id, _existing_audit, was_inserted) = enqueue_mutation_on_tx(
            &tx,
            &idempotency_key,
            &account_id,
            &source_folder,
            mutation_action,
            &serde_json::to_string(&sorted_ids)?,
            &serde_json::to_string(&sorted_uids)?,
            Some(audit_id),
            now_secs,
        )?;
        mutation_ids.push(mut_id);

        if was_inserted {
            for message_id in &sorted_ids {
                if cleanup_action == CleanupAction::Trash {
                    tx.execute(
                        "UPDATE messages
                         SET folder_role = ?2,
                             is_deleted_local = ?3,
                             cleaned_at = COALESCE(cleaned_at, ?4),
                             remote_uid_valid = 0
                         WHERE id = ?1",
                        params![
                            message_id,
                            target_role,
                            is_deleted_local,
                            now_secs
                        ],
                    )?;
                } else {
                    tx.execute(
                        "UPDATE messages
                         SET folder_role = ?2,
                             is_deleted_local = ?3,
                             cleaned_at = COALESCE(cleaned_at, ?4)
                         WHERE id = ?1",
                        params![
                            message_id,
                            target_role,
                            is_deleted_local,
                            now_secs
                        ],
                    )?;
                }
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
                        beh_action.as_str(),
                        now_secs,
                    ],
                )?;
                executed_count = executed_count.saturating_add(1);
            }
        }
    }

    let updated = tx.execute(
        "UPDATE approval_queue
         SET status = ?2, resolved_at = ?3, reviewer_note = ?4
         WHERE id = ?1 AND status = ?5",
        params![
            record.summary.id,
            ApprovalStatus::Executed.as_str(),
            resolved_at,
            reviewer_note,
            ApprovalStatus::PendingBatchReview.as_str(),
        ],
    )?;
    if updated == 0 {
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
            "executed {} for {executed_count} message(s) (skipped {skipped_count} protected)",
            cleanup_action.as_str()
        ),
    })
}

fn deactivate_superseded_rules_tx(
    tx: &rusqlite::Transaction<'_>,
    match_type: RuleMatchType,
    match_value_lc: &str,
    account_scope: Option<&str>,
    now_secs: i64,
) -> Result<(), CoreError> {
    tx.execute(
        "UPDATE rules
         SET enabled = 0, updated_at = ?4
         WHERE match_type = ?1
           AND LOWER(match_value) = ?2
           AND account_scope IS ?3
           AND pinned = 0
           AND enabled = 1",
        params![match_type.as_str(), match_value_lc, account_scope, now_secs],
    )?;
    Ok(())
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
            let normalized = match_value.trim().to_ascii_lowercase();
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

            deactivate_superseded_rules_tx(
                tx,
                match_type,
                &normalized,
                payload.account_scope.as_deref(),
                now_secs,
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
                    normalized,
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
                let sender_lc = sender.trim().to_ascii_lowercase();
                let target_cat = payload
                    .target_category_id
                    .as_deref()
                    .unwrap_or("newsletter");
                deactivate_superseded_rules_tx(
                    tx,
                    RuleMatchType::Sender,
                    &sender_lc,
                    payload.account_scope.as_deref(),
                    now_secs,
                )?;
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
                        sender_lc,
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
        unknown => Ok((
            BatchApprovalResultStatus::Failed,
            ApprovalStatus::PendingBatchReview,
            format!(
                "fail-closed: unsupported distillation proposalType `{unknown}`"
            ),
        )),
    }
}
