//! `SQLite` & transactional domain operations backing the 18 MCP tools and the
//! atomic `list_audit_logs` / `undo_audit_action` endpoints (`JSO-392`).

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{
    OptionalExtension, ToSql, Transaction, params, params_from_iter,
};
use uuid::Uuid;

use super::types::{
    AuditLogSummaryDto, AuditUndoPayload, ClassifyUndoItem,
    ListAuditLogsRequest, ListAuditLogsResponseDto, McpApprovalProposalDto,
    McpArchiveMessagesRequest, McpBulkCrossCategoryDeleteRequest,
    McpCategoryDto, McpCategoryWriteResponseDto, McpClassifyMessagesRequest,
    McpClassifyMessagesResponseDto, McpCreateCategoryRequest,
    McpDeleteCategoryRequest, McpDigestCategoryGroupDto, McpDigestItemDto,
    McpDigestSummaryRequest, McpDigestSummaryResponseDto,
    McpDistillationProposalDto, McpExpungeMessagesRequest,
    McpGetMessageRequest, McpHighRiskUnsubscribeRequest,
    McpListPendingApprovalsRequest, McpListRulesRequest, McpMarkRuleRequest,
    McpMarkRuleResponseDto, McpPendingApprovalsResponseDto,
    McpQueuedApprovalResponseDto, McpReversibleCleanupResponseDto,
    McpRulesListResponseDto, McpSearchMessagesRequest,
    McpSearchMessagesResponseDto, McpSendEmailRequest, McpTrashMessagesRequest,
    McpUpdateCategoryRequest, ReversibleMessageSnapshot,
    UndoAuditActionResponseDto, UndoAuditStatus,
};
use crate::analytics::MessageBehaviorAction;
use crate::cleanup::guard::{
    MessageProtectionCheck, evaluate_message_protections_tx,
};
use crate::cleanup::outbox::{
    CategoryDeleteApprovalPayload, CategoryUpdateApprovalPayload,
    ExpungeCleanupApprovalPayload, McpHighRiskUnsubscribePayload,
    McpSendEmailApprovalPayload, compute_mutation_idempotency_key,
    enqueue_mutation_with_target_on_tx,
};
use crate::cleanup::{CleanupAction, CleanupMessageErrorDto, MutationAction};
use crate::domain::{
    ApprovalKind, ApprovalSource, ApprovalStatus, TriageSource, Urgency,
};
use crate::dto::{MessageDetailDto, SearchMessagesRequest};
use crate::error::CoreError;
use crate::service::{
    format_local_hhmm, format_unix_rfc3339, validate_message_id,
};
use crate::storage::{Storage, parse_db_enum};
use crate::triage::{HardRuleMatchType, HardRuleSource, HardRuleSummaryDto};

/// Outcome returned by [`Storage::execute_assistant_confirmed_cleanup`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssistantDirectCleanupOutcome {
    pub affected_count: u32,
    pub skipped_count: u32,
    pub undo_token: Option<String>,
    pub message_ids: Vec<String>,
}

const MAX_BODY_CHARS_MIN: usize = 256;
const MAX_BODY_CHARS_DEFAULT: usize = 16_384;
const MAX_BODY_CHARS_MAX: usize = 65_536;
const MAX_CATEGORY_NAME_CHARS: usize = 64;
const MAX_CATEGORY_PROMPT_CHARS: usize = 500;
const MAX_MCP_CLASSIFY_BATCH: usize = 100;
const MAX_MCP_ARCHIVE_BATCH: usize = 100;
const MAX_MCP_TRASH_BATCH: usize = 200;
const TRASH_AUTO_ESCALATE_TOTAL_LIMIT: usize = 50;
const TRASH_AUTO_ESCALATE_CROSS_CAT_LIMIT: usize = 20;

impl Storage {
    /// Query audit log summaries (`audit_logs`) with optional actor/action/
    /// undoable filters for the GUI audit drawer and IPC inspect paths.
    pub fn list_audit_logs(
        &self,
        req: &ListAuditLogsRequest,
    ) -> Result<ListAuditLogsResponseDto, CoreError> {
        let mut sql = String::from(
            "SELECT
                id, actor, action, affected_count, os_auth_verified,
                detail_json, undo_token, undone_at, created_at
             FROM audit_logs
             WHERE 1 = 1",
        );
        let mut bound: Vec<Box<dyn ToSql>> = Vec::new();

        if let Some(actor) = req
            .actor
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            sql.push_str(" AND actor = ?");
            bound.push(Box::new(actor.to_owned()));
        }
        if let Some(action) = req
            .action
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            sql.push_str(" AND action = ?");
            bound.push(Box::new(action.to_owned()));
        }
        if req.undoable_only {
            sql.push_str(" AND undo_token IS NOT NULL AND undone_at IS NULL");
        }
        let limit = req.limit.unwrap_or(50).clamp(1, 200);
        sql.push_str(" ORDER BY created_at DESC, rowid DESC LIMIT ?");
        bound.push(Box::new(i64::from(limit)));

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(
            params_from_iter(bound.iter().map(AsRef::as_ref)),
            |r| {
                let affected_i64: i64 = r.get(3)?;
                let os_auth_int: i64 = r.get(4)?;
                let undo_token: Option<String> = r.get(6)?;
                let undone_epoch: Option<i64> = r.get(7)?;
                let created_epoch: i64 = r.get(8)?;
                Ok(AuditLogSummaryDto {
                    id: r.get(0)?,
                    actor: r.get(1)?,
                    action: r.get(2)?,
                    affected_count: affected_i64.max(0) as u32,
                    os_auth_verified: os_auth_int != 0,
                    detail_json: r.get(5)?,
                    can_undo: undo_token.is_some() && undone_epoch.is_none(),
                    undo_token,
                    undone_at: undone_epoch.map(format_unix_rfc3339),
                    created_at: format_unix_rfc3339(created_epoch),
                })
            },
        )?;
        let items = rows.collect::<Result<Vec<_>, _>>()?;
        Ok(ListAuditLogsResponseDto { items })
    }

    /// Atomically undo an L2 MCP action identified by its single-use
    /// `undoToken` inside a single `BEGIN IMMEDIATE` transaction.
    pub fn undo_audit_action(
        &mut self,
        undo_token: &str,
        now_secs: i64,
    ) -> Result<UndoAuditActionResponseDto, CoreError> {
        let token = undo_token.trim();
        if token.is_empty() {
            return Err(CoreError::InvalidInput(
                "undoToken must not be empty".to_owned(),
            ));
        }

        let tx = self.immediate_tx()?;

        let audit_row: Option<(String, Option<String>, Option<i64>)> = tx
            .query_row(
                "SELECT id, undo_payload_json, undone_at
                 FROM audit_logs
                 WHERE undo_token = ?1",
                params![token],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;

        let (audit_id, payload_json_opt, undone_at_opt) = audit_row
            .ok_or_else(|| {
                CoreError::NotFound(format!(
                    "audit entry for undoToken `{token}`"
                ))
            })?;

        if undone_at_opt.is_some() {
            return Err(CoreError::AlreadyUndone(format!(
                "audit `{audit_id}` was already undone"
            )));
        }

        let payload_json = payload_json_opt.ok_or_else(|| {
            CoreError::InvalidInput(format!(
                "audit `{audit_id}` does not contain a reversible undo payload"
            ))
        })?;
        let payload: AuditUndoPayload = serde_json::from_str(&payload_json)?;

        let mut cancelled_pending_mutation_ids = Vec::new();
        let mut queued_restore_mutation_ids = Vec::new();
        let restored_count: u32;
        let summary_msg: String;

        match payload {
            AuditUndoPayload::CreateCategory { category_id } => {
                ensure_category_unreferenced_tx(&tx, &category_id)?;
                let deleted = tx.execute(
                    "DELETE FROM categories WHERE id = ?1 AND is_builtin = 0",
                    params![category_id],
                )?;
                if deleted == 0 {
                    return Err(CoreError::Conflict(format!(
                        "category `{category_id}` cannot be deleted or no longer exists"
                    )));
                }
                restored_count = 1;
                summary_msg =
                    format!("removed custom category `{category_id}`");
            }
            AuditUndoPayload::UpdateCategory {
                category_id,
                prev_name,
                prev_description_prompt,
                prev_default_urgency,
                prev_default_merge,
                prev_color_token,
                prev_sort_order,
            } => {
                let updated = tx.execute(
                    "UPDATE categories
                     SET name = ?2,
                         description_prompt = ?3,
                         default_urgency = ?4,
                         default_merge = ?5,
                         color_token = ?6,
                         sort_order = ?7
                     WHERE id = ?1",
                    params![
                        category_id,
                        prev_name,
                        prev_description_prompt,
                        prev_default_urgency,
                        i32::from(prev_default_merge),
                        prev_color_token,
                        prev_sort_order,
                    ],
                )?;
                if updated == 0 {
                    return Err(CoreError::NotFound(format!(
                        "category `{category_id}`"
                    )));
                }
                restored_count = 1;
                summary_msg =
                    format!("restored category `{category_id}` metadata");
            }
            AuditUndoPayload::ClassifyMessages { items } => {
                let mut count = 0_u32;
                for item in &items {
                    let affected = tx.execute(
                        "UPDATE messages
                         SET category_id = ?2,
                             urgency = ?3,
                             merge_eligible = ?4,
                             triage_source = ?5,
                             triage_confidence = ?6
                         WHERE id = ?1 AND is_deleted_local = 0",
                        params![
                            item.message_id,
                            item.prev_category_id,
                            item.prev_urgency,
                            i32::from(item.prev_merge_eligible),
                            item.prev_triage_source,
                            item.prev_triage_confidence,
                        ],
                    )?;
                    count = count
                        .saturating_add(u32::try_from(affected).unwrap_or(0));
                }
                restored_count = count;
                summary_msg =
                    format!("reverted classification for {count} message(s)");
            }
            AuditUndoPayload::MarkRule {
                created_rule_id,
                superseded_rule_ids,
            } => {
                tx.execute(
                    "UPDATE rules SET enabled = 0, updated_at = ?2 WHERE id = ?1",
                    params![created_rule_id, now_secs],
                )?;
                for old_id in &superseded_rule_ids {
                    tx.execute(
                        "UPDATE rules SET enabled = 1, updated_at = ?2 WHERE id = ?1",
                        params![old_id, now_secs],
                    )?;
                }
                restored_count = 1;
                summary_msg = format!(
                    "disabled rule `{created_rule_id}` and restored {} superseded rule(s)",
                    superseded_rule_ids.len()
                );
            }
            AuditUndoPayload::CleanupMove {
                action: _,
                mutation_ids,
                messages,
            } => {
                let (cancelled, queued, count) = undo_cleanup_move_tx(
                    &tx,
                    &audit_id,
                    token,
                    &mutation_ids,
                    &messages,
                    now_secs,
                )?;
                cancelled_pending_mutation_ids = cancelled;
                queued_restore_mutation_ids = queued;
                restored_count = count;
                summary_msg = format!(
                    "restored {count} message(s) (cancelled {} pending, queued {} remote restore(s))",
                    cancelled_pending_mutation_ids.len(),
                    queued_restore_mutation_ids.len(),
                );
            }
        }

        tx.execute(
            "UPDATE audit_logs SET undone_at = ?2 WHERE id = ?1",
            params![audit_id, now_secs],
        )?;
        let undo_audit_id = format!("aud-{}", Uuid::new_v4());
        tx.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at, undo_token, undo_payload_json
             ) VALUES (?1, 'system', 'audit.undo', ?2, 0, ?3, ?4, NULL, NULL)",
            params![
                undo_audit_id,
                i64::from(restored_count),
                serde_json::json!({
                    "revertedAuditId": audit_id,
                    "undoToken": token,
                    "restoredCount": restored_count,
                    "cancelledPendingMutationIds": cancelled_pending_mutation_ids,
                    "queuedRestoreMutationIds": queued_restore_mutation_ids,
                })
                .to_string(),
                now_secs,
            ],
        )?;
        let _ = crate::storage::mark_assistant_surface_undone_by_token_tx(
            &tx, token, now_secs,
        )?;
        tx.commit()?;

        Ok(UndoAuditActionResponseDto {
            status: UndoAuditStatus::Undone,
            audit_id,
            undo_token: token.to_owned(),
            undone_at: format_unix_rfc3339(now_secs),
            restored_count,
            cancelled_pending_mutation_ids,
            queued_restore_mutation_ids,
            message: summary_msg,
        })
    }

    // ---------------------------------------------------------------------
    // L1 Read-Only MCP Tools
    // ---------------------------------------------------------------------

    /// L1 #2: list categories with prompts, defaults, and inbox counts.
    pub fn mcp_list_categories(
        &self,
    ) -> Result<Vec<McpCategoryDto>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT
                c.id,
                c.name,
                c.description_prompt,
                c.default_urgency,
                c.default_merge,
                COALESCE(SUM(CASE
                    WHEN m.id IS NOT NULL
                         AND m.is_deleted_local = 0
                         AND m.folder_role = 'inbox'
                         AND m.is_read = 0
                    THEN 1 ELSE 0 END), 0) AS unread_count,
                COALESCE(SUM(CASE
                    WHEN m.id IS NOT NULL
                         AND m.is_deleted_local = 0
                         AND m.folder_role = 'inbox'
                    THEN 1 ELSE 0 END), 0) AS total_count,
                c.color_token,
                c.is_builtin,
                c.sort_order
             FROM categories c
             LEFT JOIN messages m ON m.category_id = c.id
             GROUP BY c.id
             ORDER BY c.sort_order ASC, c.id ASC",
        )?;
        let rows = stmt.query_map([], map_mcp_category_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// L1 #3: search messages with optional account/category/folderRole filters
    /// and mandatory OTP redaction to `[[OTP:<messageId>]]`.
    pub fn mcp_search_messages(
        &self,
        req: &McpSearchMessagesRequest,
    ) -> Result<McpSearchMessagesResponseDto, CoreError> {
        let limit = req.limit.unwrap_or(25).clamp(1, 100);
        let mut hits =
            self.search_messages_filtered(&SearchMessagesRequest {
                query: req.query.clone(),
                account_id: req.account_id.clone(),
                category_id: req.category_id.clone(),
                folder_role: req.folder_role.clone(),
                limit: Some(limit),
            })?;
        for hit in &mut hits {
            let extracted_otp: Option<String> = self
                .conn
                .query_row(
                    "SELECT extracted_otp FROM messages WHERE id = ?1",
                    params![hit.id],
                    |r| r.get(0),
                )
                .optional()?
                .flatten();
            let token = format!("[[OTP:{}]]", hit.id);
            let subj_hint = hit.subject.clone();
            let body_hint = hit.snippet.clone();
            hit.subject = crate::triage::redact_otp_in_text(
                &hit.subject,
                extracted_otp.as_deref(),
                &token,
                &subj_hint,
                &body_hint,
            )
            .0;
            hit.snippet = crate::triage::redact_otp_in_text(
                &hit.snippet,
                extracted_otp.as_deref(),
                &token,
                &subj_hint,
                &body_hint,
            )
            .0;
            hit.matched_snippet = crate::triage::redact_otp_in_text(
                &hit.matched_snippet,
                extracted_otp.as_deref(),
                &token,
                &subj_hint,
                &body_hint,
            )
            .0;
        }
        let total_returned = hits.len();
        Ok(McpSearchMessagesResponseDto {
            hits,
            total_returned,
        })
    }

    /// L1 #4: sanitized message detail (mandatory OTP redaction to
    /// `[[OTP:<messageId>]]`, zero raw HTML), truncating `body_text` safely to
    /// `maxBodyChars` (`256..=65536`).
    pub fn mcp_get_message(
        &self,
        req: &McpGetMessageRequest,
    ) -> Result<MessageDetailDto, CoreError> {
        let message_id = validate_message_id(&req.message_id)?;
        let mut detail =
            self.get_message_detail(message_id)?.ok_or_else(|| {
                CoreError::NotFound(format!("message `{message_id}`"))
            })?;
        let extracted_otp: Option<String> = self
            .conn
            .query_row(
                "SELECT extracted_otp FROM messages WHERE id = ?1",
                params![message_id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        let token = format!("[[OTP:{message_id}]]");
        let subj_hint = detail.subject.clone();
        let body_hint = detail.body_text.clone();
        let (redacted_subj, hit_subj) = crate::triage::redact_otp_in_text(
            &detail.subject,
            extracted_otp.as_deref(),
            &token,
            &subj_hint,
            &body_hint,
        );
        let (redacted_body, hit_body) = crate::triage::redact_otp_in_text(
            &detail.body_text,
            extracted_otp.as_deref(),
            &token,
            &subj_hint,
            &body_hint,
        );
        detail.subject = redacted_subj;
        detail.body_text = redacted_body;
        if hit_subj || hit_body {
            detail.has_otp = true;
        }
        let cap = req
            .max_body_chars
            .unwrap_or(MAX_BODY_CHARS_DEFAULT)
            .clamp(MAX_BODY_CHARS_MIN, MAX_BODY_CHARS_MAX);
        if detail.body_text.chars().count() > cap {
            detail.body_text = detail.body_text.chars().take(cap).collect();
            detail.body_truncated = true;
        }
        Ok(detail)
    }

    /// L1 #5: aggregated digest summary grouped by category from `digest_buffer`.
    pub fn mcp_get_digest_summary(
        &self,
        req: &McpDigestSummaryRequest,
        now_secs: i64,
    ) -> Result<McpDigestSummaryResponseDto, CoreError> {
        let window_hours = req.window_hours.unwrap_or(24).clamp(1, 168);
        let include_flushed = req.include_flushed.unwrap_or(false);
        let cutoff = now_secs
            .saturating_sub(i64::from(window_hours).saturating_mul(3600));

        let mut sql = String::from(
            "SELECT
                d.message_id,
                d.account_id,
                d.category_id,
                COALESCE(NULLIF(d.category_name, ''), c.name, d.category_id),
                d.from_email,
                d.subject,
                d.ai_summary,
                d.enqueued_at,
                d.flushed_at
             FROM digest_buffer d
             LEFT JOIN categories c ON c.id = d.category_id
             WHERE d.enqueued_at >= ?",
        );
        let mut bound: Vec<Box<dyn ToSql>> = vec![Box::new(cutoff)];

        if let Some(account_id) = req
            .account_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            sql.push_str(" AND d.account_id = ?");
            bound.push(Box::new(account_id.to_owned()));
        }
        if !include_flushed {
            sql.push_str(" AND d.flushed_at IS NULL");
        }
        sql.push_str(" ORDER BY d.enqueued_at DESC, d.message_id ASC");

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(
            params_from_iter(bound.iter().map(AsRef::as_ref)),
            |r| {
                let enqueued_epoch: i64 = r.get(7)?;
                let flushed_epoch: Option<i64> = r.get(8)?;
                Ok((
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    enqueued_epoch,
                    McpDigestItemDto {
                        message_id: r.get(0)?,
                        account_id: r.get(1)?,
                        from_email: r.get(4)?,
                        subject: r.get(5)?,
                        ai_summary: r.get(6)?,
                        enqueued_at: format_unix_rfc3339(enqueued_epoch),
                        flushed_at: flushed_epoch.map(format_unix_rfc3339),
                    },
                ))
            },
        )?;

        let mut by_cat: BTreeMap<String, DigestAccumGroup> = BTreeMap::new();
        let mut total_items = 0_usize;
        for row in rows {
            let (cat_id, cat_name, enqueued_epoch, mut item) = row?;
            let extracted_otp: Option<String> = self
                .conn
                .query_row(
                    "SELECT extracted_otp FROM messages WHERE id = ?1",
                    params![item.message_id],
                    |r| r.get(0),
                )
                .optional()?
                .flatten();
            let token = format!("[[OTP:{}]]", item.message_id);
            let subj_hint = item.subject.clone();
            let summary_hint = item.ai_summary.clone().unwrap_or_default();
            item.subject = crate::triage::redact_otp_in_text(
                &item.subject,
                extracted_otp.as_deref(),
                &token,
                &subj_hint,
                &summary_hint,
            )
            .0;
            item.ai_summary = item.ai_summary.map(|summary| {
                crate::triage::redact_otp_in_text(
                    &summary,
                    extracted_otp.as_deref(),
                    &token,
                    &subj_hint,
                    &summary_hint,
                )
                .0
            });
            total_items += 1;
            let entry =
                by_cat.entry(cat_id).or_insert_with(|| DigestAccumGroup {
                    category_name: cat_name,
                    latest_epoch: enqueued_epoch,
                    items: Vec::new(),
                });
            if enqueued_epoch > entry.latest_epoch {
                entry.latest_epoch = enqueued_epoch;
            }
            entry.items.push(item);
        }

        let mut groups: Vec<(i64, McpDigestCategoryGroupDto)> = by_cat
            .into_iter()
            .map(|(cat_id, acc)| {
                let count = acc.items.len();
                (
                    acc.latest_epoch,
                    McpDigestCategoryGroupDto {
                        category_id: cat_id,
                        category_name: acc.category_name,
                        count,
                        latest_enqueued_at: format_unix_rfc3339(
                            acc.latest_epoch,
                        ),
                        items: acc.items,
                    },
                )
            })
            .collect();
        groups.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.1.category_id.cmp(&b.1.category_id))
        });

        Ok(McpDigestSummaryResponseDto {
            window_hours,
            include_flushed,
            total_items,
            groups: groups.into_iter().map(|(_, g)| g).collect(),
        })
    }

    /// L1 #6: list rules with optional disabled rules, correction memories, and
    /// pending distillation proposals.
    pub fn mcp_list_rules(
        &self,
        req: &McpListRulesRequest,
    ) -> Result<McpRulesListResponseDto, CoreError> {
        let enabled_only = req.enabled_only.unwrap_or(true);
        let include_memories = req.include_memories.unwrap_or(true);
        let include_proposals = req.include_pending_proposals.unwrap_or(false);

        let hard_rules = self.query_hard_rules(enabled_only)?;
        let correction_memories = if include_memories {
            self.query_correction_memories()?
        } else {
            Vec::new()
        };
        let pending_distillation_proposals = if include_proposals {
            let mut stmt = self.conn.prepare(
                "SELECT id, run_id, tier, action_type, summary, status,
                        approval_id, created_at
                 FROM distillation_proposals
                 WHERE status = 'pending'
                 ORDER BY created_at DESC, id ASC",
            )?;
            let rows = stmt.query_map([], |r| {
                let created_epoch: i64 = r.get(7)?;
                Ok(McpDistillationProposalDto {
                    id: r.get(0)?,
                    run_id: r.get(1)?,
                    tier: r.get(2)?,
                    action_type: r.get(3)?,
                    summary: r.get(4)?,
                    status: r.get(5)?,
                    approval_id: r.get(6)?,
                    created_at: format_unix_rfc3339(created_epoch),
                })
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        } else {
            Vec::new()
        };

        Ok(McpRulesListResponseDto {
            hard_rules,
            correction_memories,
            pending_distillation_proposals,
        })
    }

    /// L1 #9: list pending approvals alongside persisted `approval_policy`.
    pub fn mcp_list_pending_approvals(
        &self,
        req: &McpListPendingApprovalsRequest,
        now_secs: i64,
    ) -> Result<McpPendingApprovalsResponseDto, CoreError> {
        let include_expired = req.include_expired.unwrap_or(false);
        let sql = if include_expired {
            "SELECT id, kind, title, affected_count, source, status,
                    created_at, scheduled_window, expires_at
             FROM approval_queue
             WHERE status IN ('pending_batch_review', 'expired')
             ORDER BY created_at ASC, id ASC"
        } else {
            "SELECT id, kind, title, affected_count, source, status,
                    created_at, scheduled_window, expires_at
             FROM approval_queue
             WHERE status = 'pending_batch_review'
               AND (expires_at IS NULL OR expires_at > ?1)
             ORDER BY created_at ASC, id ASC"
        };

        let mut stmt = self.conn.prepare(sql)?;
        let map_row = |r: &rusqlite::Row<'_>| -> rusqlite::Result<McpApprovalProposalDto> {
            let kind_raw: String = r.get(1)?;
            let affected_i64: i64 = r.get(3)?;
            let source_raw: String = r.get(4)?;
            let status_raw: String = r.get(5)?;
            let expires_epoch: Option<i64> = r.get(8)?;
            Ok(McpApprovalProposalDto {
                id: r.get(0)?,
                kind: parse_db_enum(1, &kind_raw, ApprovalKind::from_db)?,
                title: r.get(2)?,
                affected_count: affected_i64.max(0) as u32,
                source: parse_db_enum(4, &source_raw, ApprovalSource::from_db)?,
                status: parse_db_enum(5, &status_raw, ApprovalStatus::from_db)?,
                created_at: r.get(6)?,
                scheduled_window: r.get(7)?,
                expires_at: expires_epoch.map(format_unix_rfc3339),
            })
        };

        let proposals = if include_expired {
            stmt.query_map([], map_row)?
                .collect::<Result<Vec<_>, _>>()?
        } else {
            stmt.query_map(params![now_secs], map_row)?
                .collect::<Result<Vec<_>, _>>()?
        };
        let policy = self.get_approval_policy()?;
        Ok(McpPendingApprovalsResponseDto { proposals, policy })
    }

    // ---------------------------------------------------------------------
    // L2 Audited Reversible Write MCP Tools (BEGIN IMMEDIATE + undo_token)
    // ---------------------------------------------------------------------

    /// L2 #10: create a non-builtin category without overwriting existing IDs.
    pub fn mcp_create_category(
        &mut self,
        req: &McpCreateCategoryRequest,
        now_secs: i64,
    ) -> Result<McpCategoryWriteResponseDto, CoreError> {
        self.create_category_with_audit(
            req,
            "mcp_client",
            "mcp.create_category",
            now_secs,
        )
    }

    /// Create a category directly after explicit user confirmation in the
    /// assistant UI, keeping `undoToken` support.
    pub fn assistant_create_category(
        &mut self,
        req: &McpCreateCategoryRequest,
        now_secs: i64,
    ) -> Result<McpCategoryWriteResponseDto, CoreError> {
        self.create_category_with_audit(
            req,
            "user_assistant_confirm",
            "category.create",
            now_secs,
        )
    }

    fn create_category_with_audit(
        &mut self,
        req: &McpCreateCategoryRequest,
        actor: &str,
        audit_action: &str,
        now_secs: i64,
    ) -> Result<McpCategoryWriteResponseDto, CoreError> {
        let name =
            validate_bounded_text("name", &req.name, MAX_CATEGORY_NAME_CHARS)?;
        let prompt = validate_bounded_text(
            "descriptionPrompt",
            &req.description_prompt,
            MAX_CATEGORY_PROMPT_CHARS,
        )?;
        let color_token = match req
            .color_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(v) => validate_bounded_text("colorToken", v, 32)?,
            None => "neutral".to_owned(),
        };

        let explicit_id = req
            .id
            .as_deref()
            .map(|raw| validate_category_id(raw))
            .transpose()?
            .map(str::to_owned);

        let tx = self.immediate_tx()?;

        let category_id = match explicit_id {
            Some(id) => {
                let exists: Option<i64> = tx
                    .query_row(
                        "SELECT 1 FROM categories WHERE id = ?1",
                        params![id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if exists.is_some() {
                    return Err(CoreError::Conflict(format!(
                        "category `{id}` already exists; refusing to overwrite"
                    )));
                }
                id
            }
            None => format!("cat-{}", Uuid::new_v4().simple()),
        };

        let sort_order = if let Some(v) = req.sort_order {
            v
        } else {
            let max_sort: Option<i32> = tx.query_row(
                "SELECT MAX(sort_order) FROM categories",
                [],
                |r| r.get(0),
            )?;
            max_sort.unwrap_or(100).saturating_add(10)
        };
        let default_merge = req.default_merge.unwrap_or(true);

        tx.execute(
            "INSERT INTO categories (
                id, name, description_prompt, default_urgency, default_merge,
                color_token, is_builtin, sort_order
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7)",
            params![
                category_id,
                name,
                prompt,
                req.default_urgency.as_str(),
                i32::from(default_merge),
                color_token,
                sort_order,
            ],
        )?;

        let undo_payload = AuditUndoPayload::CreateCategory {
            category_id: category_id.clone(),
        };
        let detail = serde_json::json!({
            "categoryId": category_id,
            "name": name,
            "defaultUrgency": req.default_urgency,
            "defaultMerge": default_merge,
        });
        let (audit_id, undo_token) = insert_audit_on_tx(
            &tx,
            actor,
            audit_action,
            1,
            &detail.to_string(),
            Some(&undo_payload),
            now_secs,
        )?;
        let category = load_mcp_category_tx(&tx, &category_id)?;
        tx.commit()?;

        Ok(McpCategoryWriteResponseDto {
            category,
            audit_id,
            undo_token: undo_token.unwrap_or_default(),
        })
    }

    /// L3 #10b: queue `update_category` into `approval_queue` for human
    /// confirmation (pops up immediately when GUI session is available).
    pub fn mcp_queue_l3_update_category_with_gui(
        &mut self,
        req: &McpUpdateCategoryRequest,
        gui_session_available: bool,
        now_secs: i64,
    ) -> Result<McpQueuedApprovalResponseDto, CoreError> {
        let cat_id = validate_category_id(&req.category_id)?;
        if req.name.is_none()
            && req.description_prompt.is_none()
            && req.default_urgency.is_none()
            && req.default_merge.is_none()
            && req.color_token.is_none()
            && req.sort_order.is_none()
        {
            return Err(CoreError::InvalidInput(
                "update_category requires at least one updated field"
                    .to_owned(),
            ));
        }
        let next_name = req
            .name
            .as_deref()
            .map(|v| validate_bounded_text("name", v, MAX_CATEGORY_NAME_CHARS))
            .transpose()?;
        let next_prompt = req
            .description_prompt
            .as_deref()
            .map(|v| {
                validate_bounded_text(
                    "descriptionPrompt",
                    v,
                    MAX_CATEGORY_PROMPT_CHARS,
                )
            })
            .transpose()?;
        let next_color = req
            .color_token
            .as_deref()
            .map(|v| validate_bounded_text("colorToken", v, 32))
            .transpose()?;

        let tx = self.immediate_tx()?;
        let current_name: Option<String> = tx
            .query_row(
                "SELECT name FROM categories WHERE id = ?1",
                params![cat_id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(current_name) = current_name else {
            return Err(CoreError::NotFound(format!("category `{cat_id}`")));
        };

        let policy = crate::storage::get_approval_policy_on_conn(&tx)?;
        let proposal_id = format!("prop-{}", Uuid::new_v4());
        let scheduled_window = policy
            .to_batched_policy()
            .next_window_label(&format_local_hhmm(now_secs));
        let expires_epoch = now_secs.saturating_add(
            i64::try_from(policy.proposal_ttl_secs).unwrap_or(i64::MAX),
        );
        let created_rfc = format_unix_rfc3339(now_secs);
        let payload_json =
            serde_json::to_string(&CategoryUpdateApprovalPayload {
                category_id: cat_id.to_owned(),
                name: next_name.clone(),
                description_prompt: next_prompt,
                default_urgency: req.default_urgency,
                default_merge: req.default_merge,
                color_token: next_color,
                sort_order: req.sort_order,
                reason: req.reason.clone(),
            })?;
        let urgent_prompted = gui_session_available;
        let title = if let Some(ref renamed) = next_name
            && renamed != &current_name
        {
            format!("修改分类「{current_name}」为「{renamed}」")
        } else {
            format!("修改分类「{current_name}」")
        };

        tx.execute(
            "INSERT INTO approval_queue (
                id, kind, title, affected_count, source, payload_json,
                status, urgent_interactive, created_at, scheduled_window,
                expires_at
             ) VALUES (?1, ?2, ?3, 1, 'mcp_client', ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                proposal_id,
                ApprovalKind::UpdateCategory.as_str(),
                title,
                payload_json,
                ApprovalStatus::PendingBatchReview.as_str(),
                i32::from(urgent_prompted),
                created_rfc,
                scheduled_window,
                expires_epoch,
            ],
        )?;

        let (audit_id, _) = insert_mcp_audit_on_tx(
            &tx,
            "mcp.update_category_queued",
            1,
            &serde_json::json!({
                "proposalId": proposal_id,
                "categoryId": cat_id,
                "urgentReviewPrompted": urgent_prompted,
                "reason": req.reason,
            })
            .to_string(),
            None,
            now_secs,
        )?;
        tx.commit()?;

        let (status, message) = if urgent_prompted {
            (
                "urgentReviewPrompted".to_owned(),
                "category update queued and desktop confirmation popup opened"
                    .to_owned(),
            )
        } else {
            (
                "queuedForReview".to_owned(),
                "category update queued in approval_queue for desktop confirmation"
                    .to_owned(),
            )
        };

        Ok(McpQueuedApprovalResponseDto {
            queued: true,
            status,
            proposal_id: Some(proposal_id),
            kind: ApprovalKind::UpdateCategory,
            affected_count: 1,
            scheduled_window,
            expires_at: Some(format_unix_rfc3339(expires_epoch)),
            audit_id,
            downgraded_urgent_interactive: false,
            downgrade_reason: None,
            errors: Vec::new(),
            message,
        })
    }

    /// L3 #10c: queue `delete_category` into `approval_queue` for human
    /// confirmation (pops up immediately when GUI session is available).
    pub fn mcp_queue_l3_delete_category_with_gui(
        &mut self,
        req: &McpDeleteCategoryRequest,
        gui_session_available: bool,
        now_secs: i64,
    ) -> Result<McpQueuedApprovalResponseDto, CoreError> {
        let cat_id = validate_category_id(&req.category_id)?;
        let tx = self.immediate_tx()?;
        let current_name: Option<String> = tx
            .query_row(
                "SELECT name FROM categories WHERE id = ?1",
                params![cat_id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(current_name) = current_name else {
            return Err(CoreError::NotFound(format!("category `{cat_id}`")));
        };

        let resolved_fallback = crate::storage::resolve_fallback_category_tx(
            &tx,
            cat_id,
            req.fallback_category_id.as_deref(),
        )?;
        let msg_count_i64: i64 = tx.query_row(
            "SELECT COUNT(*) FROM messages WHERE category_id = ?1",
            params![cat_id],
            |r| r.get(0),
        )?;
        let affected_count =
            u32::try_from(msg_count_i64.max(1)).unwrap_or(u32::MAX);

        let policy = crate::storage::get_approval_policy_on_conn(&tx)?;
        let proposal_id = format!("prop-{}", Uuid::new_v4());
        let scheduled_window = policy
            .to_batched_policy()
            .next_window_label(&format_local_hhmm(now_secs));
        let expires_epoch = now_secs.saturating_add(
            i64::try_from(policy.proposal_ttl_secs).unwrap_or(i64::MAX),
        );
        let created_rfc = format_unix_rfc3339(now_secs);
        let payload_json =
            serde_json::to_string(&CategoryDeleteApprovalPayload {
                category_id: cat_id.to_owned(),
                fallback_category_id: Some(resolved_fallback.clone()),
                reason: req.reason.clone(),
            })?;
        let urgent_prompted = gui_session_available;
        let title = format!(
            "删除分类「{current_name}」（归入「{resolved_fallback}」）"
        );

        tx.execute(
            "INSERT INTO approval_queue (
                id, kind, title, affected_count, source, payload_json,
                status, urgent_interactive, created_at, scheduled_window,
                expires_at
             ) VALUES (?1, ?2, ?3, ?4, 'mcp_client', ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                proposal_id,
                ApprovalKind::DeleteCategory.as_str(),
                title,
                i64::from(affected_count),
                payload_json,
                ApprovalStatus::PendingBatchReview.as_str(),
                i32::from(urgent_prompted),
                created_rfc,
                scheduled_window,
                expires_epoch,
            ],
        )?;

        let (audit_id, _) = insert_mcp_audit_on_tx(
            &tx,
            "mcp.delete_category_queued",
            affected_count,
            &serde_json::json!({
                "proposalId": proposal_id,
                "categoryId": cat_id,
                "fallbackCategoryId": resolved_fallback,
                "urgentReviewPrompted": urgent_prompted,
                "reason": req.reason,
            })
            .to_string(),
            None,
            now_secs,
        )?;
        tx.commit()?;

        let (status, message) = if urgent_prompted {
            (
                "urgentReviewPrompted".to_owned(),
                "category deletion queued and desktop confirmation popup opened"
                    .to_owned(),
            )
        } else {
            (
                "queuedForReview".to_owned(),
                "category deletion queued in approval_queue for desktop confirmation"
                    .to_owned(),
            )
        };

        Ok(McpQueuedApprovalResponseDto {
            queued: true,
            status,
            proposal_id: Some(proposal_id),
            kind: ApprovalKind::DeleteCategory,
            affected_count,
            scheduled_window,
            expires_at: Some(format_unix_rfc3339(expires_epoch)),
            audit_id,
            downgraded_urgent_interactive: false,
            downgrade_reason: None,
            errors: Vec::new(),
            message,
        })
    }

    /// L2 #12: classify 1..=100 messages atomically with undo snapshot.
    pub fn mcp_classify_messages(
        &mut self,
        req: &McpClassifyMessagesRequest,
        now_secs: i64,
    ) -> Result<McpClassifyMessagesResponseDto, CoreError> {
        self.classify_messages_with_audit(
            req,
            "mcp_client",
            "mcp.classify_messages",
            now_secs,
        )
    }

    /// Classify messages directly after explicit user confirmation in the
    /// assistant UI, keeping `undoToken` support.
    pub fn assistant_classify_messages(
        &mut self,
        req: &McpClassifyMessagesRequest,
        now_secs: i64,
    ) -> Result<McpClassifyMessagesResponseDto, CoreError> {
        self.classify_messages_with_audit(
            req,
            "user_assistant_confirm",
            "triage.classify_messages",
            now_secs,
        )
    }

    fn classify_messages_with_audit(
        &mut self,
        req: &McpClassifyMessagesRequest,
        actor: &str,
        audit_action: &str,
        now_secs: i64,
    ) -> Result<McpClassifyMessagesResponseDto, CoreError> {
        let deduped_ids = validate_message_id_batch(
            &req.message_ids,
            MAX_MCP_CLASSIFY_BATCH,
        )?;
        let category_id = validate_category_id(&req.category_id)?;

        let tx = self.immediate_tx()?;
        let cat_urg_raw: String = tx
            .query_row(
                "SELECT default_urgency FROM categories WHERE id = ?1",
                params![category_id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| {
                CoreError::InvalidInput(format!(
                    "unknown categoryId `{category_id}`"
                ))
            })?;
        let cat_default_urgency =
            Urgency::from_db(&cat_urg_raw).unwrap_or(Urgency::Digest);
        let eff_urgency = req.urgency.unwrap_or(cat_default_urgency);
        let eff_merge = eff_urgency == Urgency::Digest;

        let mut snapshots = Vec::with_capacity(deduped_ids.len());
        let mut stmt = tx.prepare(
            "SELECT category_id, urgency, merge_eligible, triage_source,
                    triage_confidence
             FROM messages
             WHERE id = ?1 AND is_deleted_local = 0 AND folder_role != 'expunged'",
        )?;
        for id in &deduped_ids {
            let row = stmt
                .query_row(params![id], |r| {
                    Ok(ClassifyUndoItem {
                        message_id: id.clone(),
                        prev_category_id: r.get(0)?,
                        prev_urgency: r.get(1)?,
                        prev_merge_eligible: r.get::<_, i64>(2)? != 0,
                        prev_triage_source: r.get(3)?,
                        prev_triage_confidence: r.get(4)?,
                    })
                })
                .optional()?
                .ok_or_else(|| {
                    CoreError::NotFound(format!("message `{id}`"))
                })?;
            snapshots.push(row);
        }
        drop(stmt);

        for id in &deduped_ids {
            tx.execute(
                "UPDATE messages
                 SET category_id = ?2,
                     urgency = ?3,
                     merge_eligible = ?4,
                     triage_source = ?5,
                     triage_confidence = 1.0
                 WHERE id = ?1",
                params![
                    id,
                    category_id,
                    eff_urgency.as_str(),
                    i32::from(eff_merge),
                    TriageSource::UserMark.as_str(),
                ],
            )?;
        }

        let affected_count =
            u32::try_from(deduped_ids.len()).unwrap_or(u32::MAX);
        let undo_payload =
            AuditUndoPayload::ClassifyMessages { items: snapshots };
        let detail = serde_json::json!({
            "messageIds": deduped_ids,
            "categoryId": category_id,
            "urgency": eff_urgency,
            "reason": req.reason,
        });
        let (audit_id, undo_token) = insert_audit_on_tx(
            &tx,
            actor,
            audit_action,
            affected_count,
            &detail.to_string(),
            Some(&undo_payload),
            now_secs,
        )?;
        tx.commit()?;

        Ok(McpClassifyMessagesResponseDto {
            updated_count: affected_count,
            category_id: category_id.to_owned(),
            urgency: eff_urgency,
            audit_id,
            undo_token: undo_token.unwrap_or_default(),
        })
    }

    /// L2 #13: record a new L0 rule (`source = 'mcp_client'`) while refusing to
    /// overwrite user `pinned = 1` rules.
    pub fn mcp_mark_rule(
        &mut self,
        req: &McpMarkRuleRequest,
        now_secs: i64,
    ) -> Result<McpMarkRuleResponseDto, CoreError> {
        self.mark_rule_with_audit(
            req,
            HardRuleSource::McpClient,
            "mcp_client",
            "mcp.mark_rule",
            now_secs,
        )
    }

    /// Record a rule directly after explicit user confirmation in the
    /// assistant UI (`source = 'user_mark'`), keeping `undoToken` support.
    pub fn assistant_mark_rule(
        &mut self,
        req: &McpMarkRuleRequest,
        now_secs: i64,
    ) -> Result<McpMarkRuleResponseDto, CoreError> {
        self.mark_rule_with_audit(
            req,
            HardRuleSource::UserMark,
            "user_assistant_confirm",
            "triage.mark_rule",
            now_secs,
        )
    }

    fn mark_rule_with_audit(
        &mut self,
        req: &McpMarkRuleRequest,
        rule_source: HardRuleSource,
        actor: &str,
        audit_action: &str,
        now_secs: i64,
    ) -> Result<McpMarkRuleResponseDto, CoreError> {
        let match_val =
            validate_bounded_text("matchValue", &req.match_value, 256)?;
        let normalized_match = match req.match_type {
            HardRuleMatchType::Sender
            | HardRuleMatchType::Domain
            | HardRuleMatchType::ListId => match_val.to_ascii_lowercase(),
            HardRuleMatchType::SubjectKeyword => match_val,
        };
        let target_cat = validate_category_id(&req.target_category_id)?;
        let clean_account_scope = req
            .account_scope
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let clean_msg_id = req
            .message_id
            .as_deref()
            .map(validate_message_id)
            .transpose()?
            .map(str::to_owned);

        let tx = self.immediate_tx()?;

        let cat_exists: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM categories WHERE id = ?1",
                params![target_cat],
                |r| r.get(0),
            )
            .optional()?;
        if cat_exists.is_none() {
            return Err(CoreError::InvalidInput(format!(
                "unknown targetCategoryId `{target_cat}`"
            )));
        }
        if let Some(ref acct) = clean_account_scope {
            let exists: Option<i64> = tx
                .query_row(
                    "SELECT 1 FROM accounts WHERE id = ?1",
                    params![acct],
                    |r| r.get(0),
                )
                .optional()?;
            if exists.is_none() {
                return Err(CoreError::NotFound(format!("account `{acct}`")));
            }
        }
        if let Some(ref mid) = clean_msg_id {
            let exists: Option<i64> = tx
                .query_row(
                    "SELECT 1 FROM messages WHERE id = ?1",
                    params![mid],
                    |r| r.get(0),
                )
                .optional()?;
            if exists.is_none() {
                return Err(CoreError::NotFound(format!("message `{mid}`")));
            }
        }

        // Check existing active matching rules: forbid overwriting user
        // `pinned = 1` rules.
        let mut active_stmt = tx.prepare(
            "SELECT id, source, pinned
             FROM rules
             WHERE enabled = 1
               AND match_type = ?1
               AND LOWER(match_value) = ?2
               AND COALESCE(account_scope, '') = COALESCE(?3, '')",
        )?;
        let matching_rows = active_stmt
            .query_map(
                params![
                    req.match_type.as_db_str(),
                    normalized_match.to_ascii_lowercase(),
                    clean_account_scope,
                ],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)? != 0,
                    ))
                },
            )?
            .collect::<Result<Vec<_>, _>>()?;
        drop(active_stmt);

        let mut superseded_rule_ids = Vec::new();
        for (rule_id, src, is_pinned) in matching_rows {
            if rule_source == HardRuleSource::McpClient
                && is_pinned
                && src != HardRuleSource::McpClient.as_db_str()
            {
                return Err(CoreError::Conflict(format!(
                    "cannot overwrite user-pinned rule `{rule_id}` via mcp_client"
                )));
            }
            tx.execute(
                "UPDATE rules SET enabled = 0, updated_at = ?2 WHERE id = ?1",
                params![rule_id, now_secs],
            )?;
            superseded_rule_ids.push(rule_id);
        }

        let new_rule_id = format!("rule-{}", Uuid::new_v4());
        let pinned = req.pinned.unwrap_or(false);
        tx.execute(
            "INSERT INTO rules (
                id, match_type, match_value, account_scope,
                target_category_id, urgency_override, source, pinned,
                priority, hit_count, correction_count, enabled,
                created_at, updated_at
             ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
                150, 0, 0, 1, ?9, ?9
             )",
            params![
                new_rule_id,
                req.match_type.as_db_str(),
                normalized_match,
                clean_account_scope,
                target_cat,
                req.urgency_override.map(Urgency::as_str),
                rule_source.as_db_str(),
                i32::from(pinned),
                now_secs,
            ],
        )?;

        let undo_payload = AuditUndoPayload::MarkRule {
            created_rule_id: new_rule_id.clone(),
            superseded_rule_ids: superseded_rule_ids.clone(),
        };
        let detail = serde_json::json!({
            "ruleId": new_rule_id,
            "matchType": req.match_type,
            "matchValue": normalized_match,
            "targetCategoryId": target_cat,
            "accountScope": clean_account_scope,
            "messageId": clean_msg_id,
            "userReason": req.user_reason,
            "pinned": pinned,
            "supersededRuleIds": superseded_rule_ids,
        });
        let (audit_id, undo_token) = insert_audit_on_tx(
            &tx,
            actor,
            audit_action,
            1,
            &detail.to_string(),
            Some(&undo_payload),
            now_secs,
        )?;
        tx.commit()?;

        let rule = HardRuleSummaryDto {
            id: new_rule_id,
            match_type: req.match_type,
            match_value: normalized_match,
            target_category_id: target_cat.to_owned(),
            target_urgency: req.urgency_override,
            source: rule_source,
            hit_count: 0,
            enabled: true,
            created_at: format_unix_rfc3339(now_secs),
        };
        Ok(McpMarkRuleResponseDto {
            rule,
            superseded_rule_ids,
            audit_id,
            undo_token: undo_token.unwrap_or_default(),
        })
    }

    /// L2 #14: reversible archive (`1..=100` messages) protected by
    /// `CleanupGuard` and backed by `mutation_queue` + `undoToken`.
    pub fn mcp_archive_messages(
        &mut self,
        req: &McpArchiveMessagesRequest,
        daemon_connected: bool,
        now_secs: i64,
    ) -> Result<McpReversibleCleanupResponseDto, CoreError> {
        let deduped =
            validate_message_id_batch(&req.message_ids, MAX_MCP_ARCHIVE_BATCH)?;
        self.mcp_reversible_cleanup_tx(
            &deduped,
            CleanupAction::Archive,
            req.reason.as_deref(),
            daemon_connected,
            false,
            now_secs,
        )
    }

    /// L2 #15: reversible trash (`1..=200` messages) protected by
    /// `CleanupGuard`, auto-escalating into `approval_queue`
    /// (`bulk_cross_category_delete`) when
    /// `(distinctCategories >= 2 && eligible > 20) || eligible > 50`.
    pub fn mcp_trash_messages(
        &mut self,
        req: &McpTrashMessagesRequest,
        daemon_connected: bool,
        now_secs: i64,
    ) -> Result<McpReversibleCleanupResponseDto, CoreError> {
        self.mcp_trash_messages_with_gui(req, daemon_connected, false, now_secs)
    }

    /// L2 #15 with explicit GUI session availability so auto-escalated
    /// `bulk_cross_category_delete` proposals pop up immediately in desktop mode.
    pub fn mcp_trash_messages_with_gui(
        &mut self,
        req: &McpTrashMessagesRequest,
        daemon_connected: bool,
        gui_session_available: bool,
        now_secs: i64,
    ) -> Result<McpReversibleCleanupResponseDto, CoreError> {
        let deduped =
            validate_message_id_batch(&req.message_ids, MAX_MCP_TRASH_BATCH)?;
        self.mcp_reversible_cleanup_tx(
            &deduped,
            CleanupAction::Trash,
            req.reason.as_deref(),
            daemon_connected,
            gui_session_available,
            now_secs,
        )
    }

    // ---------------------------------------------------------------------
    // L3 Queued Batched-Approval MCP Tools (JSO-392 Safe Queueing)
    // ---------------------------------------------------------------------

    /// L3 #16: queue `expunge_messages` into `approval_queue` (evaluating
    /// `urgentInteractive` against policy, cooldown, and lazy GUI session).
    pub fn mcp_queue_l3_expunge(
        &mut self,
        req: &McpExpungeMessagesRequest,
        now_secs: i64,
    ) -> Result<McpQueuedApprovalResponseDto, CoreError> {
        self.mcp_queue_l3_expunge_with_gui(req, false, now_secs)
    }

    /// L3 #16 with explicit GUI session availability for controlled
    /// `urgentInteractive = true` wake evaluation (`JSO-393`).
    pub fn mcp_queue_l3_expunge_with_gui(
        &mut self,
        req: &McpExpungeMessagesRequest,
        gui_session_available: bool,
        now_secs: i64,
    ) -> Result<McpQueuedApprovalResponseDto, CoreError> {
        let deduped =
            validate_message_id_batch(&req.message_ids, MAX_MCP_TRASH_BATCH)?;
        let tx = self.immediate_tx()?;
        let policy = crate::storage::get_approval_policy_on_conn(&tx)?;
        let res = queue_l3_cleanup_approval_tx(
            &tx,
            &deduped,
            CleanupAction::Expunge,
            ApprovalKind::ExpungeMessages,
            req.reason.as_deref(),
            req.urgent_interactive.unwrap_or(true),
            gui_session_available,
            &policy,
            now_secs,
        )?;
        tx.commit()?;
        Ok(res)
    }

    /// L3 #17: queue `bulk_cross_category_delete` (`trash` or `expunge`) into
    /// `approval_queue`.
    pub fn mcp_queue_l3_bulk_delete(
        &mut self,
        req: &McpBulkCrossCategoryDeleteRequest,
        now_secs: i64,
    ) -> Result<McpQueuedApprovalResponseDto, CoreError> {
        self.mcp_queue_l3_bulk_delete_with_gui(req, false, now_secs)
    }

    /// L3 #17 with explicit GUI session availability for controlled
    /// `urgentInteractive = true` wake evaluation (`JSO-393`).
    pub fn mcp_queue_l3_bulk_delete_with_gui(
        &mut self,
        req: &McpBulkCrossCategoryDeleteRequest,
        gui_session_available: bool,
        now_secs: i64,
    ) -> Result<McpQueuedApprovalResponseDto, CoreError> {
        let deduped =
            validate_message_id_batch(&req.message_ids, MAX_MCP_TRASH_BATCH)?;
        let action = req.action.unwrap_or(CleanupAction::Trash);
        if action == CleanupAction::Archive {
            return Err(CoreError::InvalidInput(
                "bulk_cross_category_delete only accepts `trash` or `expunge`"
                    .to_owned(),
            ));
        }
        let tx = self.immediate_tx()?;
        let policy = crate::storage::get_approval_policy_on_conn(&tx)?;
        let res = queue_l3_cleanup_approval_tx(
            &tx,
            &deduped,
            action,
            ApprovalKind::BulkCrossCategoryDelete,
            req.reason.as_deref(),
            req.urgent_interactive.unwrap_or(true),
            gui_session_available,
            &policy,
            now_secs,
        )?;
        tx.commit()?;
        Ok(res)
    }

    /// L3 #18: queue `high_risk_unsubscribe` into `approval_queue`.
    pub fn mcp_queue_l3_unsubscribe(
        &mut self,
        req: &McpHighRiskUnsubscribeRequest,
        now_secs: i64,
    ) -> Result<McpQueuedApprovalResponseDto, CoreError> {
        self.mcp_queue_l3_unsubscribe_with_gui(req, false, now_secs)
    }

    /// L3 #18 with explicit GUI session availability for controlled
    /// `urgentInteractive = true` wake evaluation (`JSO-393`).
    pub fn mcp_queue_l3_unsubscribe_with_gui(
        &mut self,
        req: &McpHighRiskUnsubscribeRequest,
        gui_session_available: bool,
        now_secs: i64,
    ) -> Result<McpQueuedApprovalResponseDto, CoreError> {
        let msg_id = validate_message_id(&req.message_id)?;
        let tx = self.immediate_tx()?;
        let policy = crate::storage::get_approval_policy_on_conn(&tx)?;

        let checks = evaluate_message_protections_tx(
            &tx,
            &[msg_id.to_owned()],
            CleanupAction::Expunge,
        )?;
        let (eligible, errors) = partition_protection_checks(checks, true);
        let urgent_requested = req.urgent_interactive.unwrap_or(true);
        let Some((eligible_id, _, _, _, _)) = eligible.first() else {
            let (audit_id, _) = insert_mcp_audit_on_tx(
                &tx,
                "mcp.high_risk_unsubscribe_rejected",
                0,
                &serde_json::json!({
                    "messageId": msg_id,
                    "reason": req.reason,
                    "errors": errors,
                })
                .to_string(),
                None,
                now_secs,
            )?;
            tx.commit()?;
            return Ok(McpQueuedApprovalResponseDto {
                queued: false,
                status: "rejected".to_owned(),
                proposal_id: None,
                kind: ApprovalKind::HighRiskUnsubscribe,
                affected_count: 0,
                scheduled_window: None,
                expires_at: None,
                audit_id,
                downgraded_urgent_interactive: urgent_requested,
                downgrade_reason: urgent_requested
                    .then(|| "target_rejected_by_cleanup_guard".to_owned()),
                errors,
                message: "message excluded by CleanupGuard or not found"
                    .to_owned(),
            });
        };

        let _ = eligible_id;
        let from_email: String = tx.query_row(
            "SELECT from_email FROM messages WHERE id = ?1",
            params![msg_id],
            |r| r.get(0),
        )?;
        let (urgent_prompted, downgraded_urgent, downgrade_reason) =
            resolve_urgent_prompt_on_tx(
                &tx,
                urgent_requested,
                gui_session_available,
                &policy,
                now_secs,
            )?;

        let proposal_id = format!("prop-{}", Uuid::new_v4());
        let scheduled_window = policy
            .to_batched_policy()
            .next_window_label(&format_local_hhmm(now_secs));
        let expires_epoch = now_secs.saturating_add(
            i64::try_from(policy.proposal_ttl_secs).unwrap_or(i64::MAX),
        );
        let created_rfc = format_unix_rfc3339(now_secs);
        let payload_json =
            serde_json::to_string(&McpHighRiskUnsubscribePayload {
                message_id: msg_id.to_owned(),
                from_email: from_email.clone(),
                reason: req.reason.clone(),
            })?;

        tx.execute(
            "INSERT INTO approval_queue (
                id, kind, title, affected_count, source, payload_json,
                status, urgent_interactive, created_at, scheduled_window,
                expires_at
             ) VALUES (?1, ?2, ?3, 1, 'mcp_client', ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                proposal_id,
                ApprovalKind::HighRiskUnsubscribe.as_str(),
                format!("退订发件人 {from_email}"),
                payload_json,
                ApprovalStatus::PendingBatchReview.as_str(),
                i32::from(urgent_prompted),
                created_rfc,
                scheduled_window,
                expires_epoch,
            ],
        )?;

        let (audit_id, _) = insert_mcp_audit_on_tx(
            &tx,
            "mcp.high_risk_unsubscribe_queued",
            1,
            &serde_json::json!({
                "proposalId": proposal_id,
                "messageId": msg_id,
                "fromEmail": from_email,
                "scheduledWindow": scheduled_window,
                "expiresAt": expires_epoch,
                "urgentReviewPrompted": urgent_prompted,
                "downgradedUrgentInteractive": downgraded_urgent,
                "downgradeReason": downgrade_reason,
                "reason": req.reason,
            })
            .to_string(),
            None,
            now_secs,
        )?;
        tx.commit()?;

        let (status, message) = if urgent_prompted {
            (
                "urgentReviewPrompted".to_owned(),
                "high-risk unsubscribe queued and urgent desktop review wake emitted"
                    .to_owned(),
            )
        } else {
            (
                "queuedForReview".to_owned(),
                "high-risk unsubscribe queued in approval_queue for batched desktop review"
                    .to_owned(),
            )
        };

        Ok(McpQueuedApprovalResponseDto {
            queued: true,
            status,
            proposal_id: Some(proposal_id),
            kind: ApprovalKind::HighRiskUnsubscribe,
            affected_count: 1,
            scheduled_window,
            expires_at: Some(format_unix_rfc3339(expires_epoch)),
            audit_id,
            downgraded_urgent_interactive: downgraded_urgent,
            downgrade_reason,
            errors,
            message,
        })
    }

    /// Prepare an explicitly UI-confirmed assistant `send_email` request
    /// without inserting into `approval_queue`.
    pub fn prepare_direct_confirmed_send_email(
        &self,
        req: &McpSendEmailRequest,
    ) -> Result<(crate::SendMailRequest, String), CoreError> {
        let to = validate_email_recipient_list(&req.to, "to", true)?;
        let cc = validate_email_recipient_list(&req.cc, "cc", false)?;
        let bcc = validate_email_recipient_list(&req.bcc, "bcc", false)?;
        let subject = validate_send_email_subject(&req.subject)?;
        let body_text = req.body_text.clone().unwrap_or_default();
        let raw_body_html = req.body_html.clone().unwrap_or_default();
        let body_html = if crate::html_has_visible_content(&raw_body_html) {
            raw_body_html
        } else {
            String::new()
        };
        if body_text.trim().is_empty() && body_html.is_empty() {
            return Err(CoreError::InvalidInput(
                "at least one of bodyText or bodyHtml must be non-empty"
                    .to_owned(),
            ));
        }

        let (account_id, account_email) = resolve_send_email_account_conn(
            &self.conn,
            req.account_id.as_deref(),
        )?;
        Ok((
            crate::SendMailRequest {
                account_id,
                to,
                cc,
                bcc,
                subject,
                body_text,
                body_html,
                draft_id: None,
                attachments: Vec::new(),
            },
            account_email,
        ))
    }

    /// Record the audit entry for an explicitly UI-confirmed `send_email`
    /// execution (success or failure).
    pub fn record_direct_confirmed_send_email_audit(
        &self,
        account_email: &str,
        req: &crate::SendMailRequest,
        outcome: Result<&crate::SendMailResponseDto, &str>,
        now_secs: i64,
    ) -> Result<String, CoreError> {
        let audit_id = format!("aud-{}", Uuid::new_v4());
        let recipient_count =
            u32::try_from(req.to.len() + req.cc.len() + req.bcc.len())
                .unwrap_or(u32::MAX);
        let (action, detail_json) = match outcome {
            Ok(resp) => (
                "send_email",
                serde_json::json!({
                    "accountId": req.account_id,
                    "accountEmail": account_email,
                    "to": req.to,
                    "subject": req.subject,
                    "rfcMessageId": resp.rfc_message_id,
                    "smtpResponse": resp.smtp_response,
                    "confirmedInAssistantUi": true,
                })
                .to_string(),
            ),
            Err(err_msg) => (
                "send_email:failed",
                serde_json::json!({
                    "accountId": req.account_id,
                    "accountEmail": account_email,
                    "to": req.to,
                    "subject": req.subject,
                    "error": err_msg,
                    "confirmedInAssistantUi": true,
                })
                .to_string(),
            ),
        };
        self.conn.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
             ) VALUES (?1, 'user_assistant_confirm', ?2, ?3, 0, ?4, ?5)",
            params![audit_id, action, recipient_count, detail_json, now_secs],
        )?;
        Ok(audit_id)
    }

    /// Queue an outbound email proposal (`send_email`) into `approval_queue`
    /// for desktop confirmation prior to SMTP delivery.
    pub fn mcp_queue_l3_send_email_with_gui(
        &mut self,
        req: &McpSendEmailRequest,
        gui_session_available: bool,
        now_secs: i64,
    ) -> Result<McpQueuedApprovalResponseDto, CoreError> {
        let to = validate_email_recipient_list(&req.to, "to", true)?;
        let cc = validate_email_recipient_list(&req.cc, "cc", false)?;
        let bcc = validate_email_recipient_list(&req.bcc, "bcc", false)?;
        let subject = validate_send_email_subject(&req.subject)?;
        let body_text = req.body_text.clone().unwrap_or_default();
        let raw_body_html = req.body_html.clone().unwrap_or_default();
        let body_html = if crate::html_has_visible_content(&raw_body_html) {
            raw_body_html
        } else {
            String::new()
        };
        if body_text.trim().is_empty() && body_html.is_empty() {
            return Err(CoreError::InvalidInput(
                "at least one of bodyText or bodyHtml must be non-empty"
                    .to_owned(),
            ));
        }

        let tx = self.immediate_tx()?;
        let (account_id, account_email) =
            resolve_send_email_account_tx(&tx, req.account_id.as_deref())?;
        let policy = crate::storage::get_approval_policy_on_conn(&tx)?;
        let urgent_requested = req.urgent_interactive.unwrap_or(true);
        let (urgent_prompted, downgraded_urgent, downgrade_reason) =
            resolve_urgent_prompt_on_tx(
                &tx,
                urgent_requested,
                gui_session_available,
                &policy,
                now_secs,
            )?;

        let total_recipients =
            u32::try_from(to.len() + cc.len() + bcc.len()).unwrap_or(u32::MAX);
        let first_to = to.first().map_or("", String::as_str);
        let title = if total_recipients > 1 {
            format!(
                "发送邮件至 {first_to}（共 {total_recipients} 人）：{subject}"
            )
        } else {
            format!("发送邮件至 {first_to}：{subject}")
        };
        let proposal_id = format!("prop-{}", Uuid::new_v4());
        let scheduled_window = policy
            .to_batched_policy()
            .next_window_label(&format_local_hhmm(now_secs));
        let expires_epoch = now_secs.saturating_add(
            i64::try_from(policy.proposal_ttl_secs).unwrap_or(i64::MAX),
        );
        let created_rfc = format_unix_rfc3339(now_secs);
        let payload_json =
            serde_json::to_string(&McpSendEmailApprovalPayload {
                account_id: account_id.clone(),
                account_email: account_email.clone(),
                to,
                cc,
                bcc,
                subject: subject.clone(),
                body_text,
                body_html,
                reason: req.reason.clone(),
            })?;

        tx.execute(
            "INSERT INTO approval_queue (
                id, kind, title, affected_count, source, payload_json,
                status, urgent_interactive, created_at, scheduled_window,
                expires_at
             ) VALUES (?1, ?2, ?3, ?4, 'mcp_client', ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                proposal_id,
                ApprovalKind::SendEmail.as_str(),
                title,
                i64::from(total_recipients),
                payload_json,
                ApprovalStatus::PendingBatchReview.as_str(),
                i32::from(urgent_prompted),
                created_rfc,
                scheduled_window,
                expires_epoch,
            ],
        )?;

        let (audit_id, _) = insert_mcp_audit_on_tx(
            &tx,
            "mcp.send_email_queued",
            total_recipients,
            &serde_json::json!({
                "proposalId": proposal_id,
                "accountId": account_id,
                "accountEmail": account_email,
                "recipientCount": total_recipients,
                "subject": subject,
                "scheduledWindow": scheduled_window,
                "expiresAt": expires_epoch,
                "urgentReviewPrompted": urgent_prompted,
                "downgradedUrgentInteractive": downgraded_urgent,
                "downgradeReason": downgrade_reason,
                "reason": req.reason,
            })
            .to_string(),
            None,
            now_secs,
        )?;
        tx.commit()?;

        let (status, message) = if urgent_prompted {
            (
                "urgentReviewPrompted".to_owned(),
                "outbound email queued and urgent desktop review wake emitted"
                    .to_owned(),
            )
        } else {
            (
                "queuedForReview".to_owned(),
                "outbound email queued in approval_queue for desktop confirmation"
                    .to_owned(),
            )
        };

        Ok(McpQueuedApprovalResponseDto {
            queued: true,
            status,
            proposal_id: Some(proposal_id),
            kind: ApprovalKind::SendEmail,
            affected_count: total_recipients,
            scheduled_window,
            expires_at: Some(format_unix_rfc3339(expires_epoch)),
            audit_id,
            downgraded_urgent_interactive: downgraded_urgent,
            downgrade_reason,
            errors: Vec::new(),
            message,
        })
    }

    /// Validate an explicitly UI-confirmed assistant unsubscribe request
    /// against `CleanupGuard` protections without enqueueing an approval.
    pub fn prepare_direct_confirmed_unsubscribe(
        &mut self,
        message_id: &str,
    ) -> Result<crate::cleanup::MessageUnsubscribeInfo, CoreError> {
        let valid_id = validate_message_id(message_id)?;
        let tx = self.conn.transaction()?;
        let checks = evaluate_message_protections_tx(
            &tx,
            &[valid_id.to_owned()],
            CleanupAction::Expunge,
        )?;
        let (eligible, errors) = partition_protection_checks(checks, true);
        if eligible.is_empty() {
            let reason = errors
                .first()
                .map_or("message excluded by CleanupGuard or not found", |e| {
                    e.message.as_str()
                });
            return Err(CoreError::InvalidInput(reason.to_owned()));
        }
        drop(tx);
        self.get_message_unsubscribe_info(valid_id)?
            .ok_or_else(|| CoreError::NotFound(format!("message `{valid_id}`")))
    }

    /// Execute `archive`, `trash`, or `expunge` directly after explicit user
    /// confirmation in the assistant UI (zero `approval_queue` insert, strict
    /// `CleanupGuard` + verified folder-scoped `remote_uid` enforcement).
    pub fn execute_assistant_confirmed_cleanup(
        &mut self,
        message_ids: &[String],
        action: CleanupAction,
        reason: Option<&str>,
        daemon_connected: bool,
        now_secs: i64,
    ) -> Result<AssistantDirectCleanupOutcome, CoreError> {
        let max_batch = match action {
            CleanupAction::Archive => MAX_MCP_ARCHIVE_BATCH,
            CleanupAction::Trash | CleanupAction::Expunge => {
                MAX_MCP_TRASH_BATCH
            }
        };
        let deduped = validate_message_id_batch(message_ids, max_batch)?;

        match action {
            CleanupAction::Archive | CleanupAction::Trash => {
                let (actor, audit_action) = match action {
                    CleanupAction::Archive => {
                        ("user_assistant_confirm", "cleanup.archive")
                    }
                    CleanupAction::Trash => {
                        ("user_assistant_confirm", "cleanup.trash")
                    }
                    CleanupAction::Expunge => unreachable!(),
                };
                let res = self.reversible_cleanup_with_actor(
                    &deduped,
                    action,
                    reason,
                    daemon_connected,
                    false,
                    false,
                    actor,
                    audit_action,
                    now_secs,
                )?;
                if res.affected_count == 0
                    && let Some(first_err) = res.errors.first()
                {
                    return Err(CoreError::InvalidInput(
                        first_err.message.clone(),
                    ));
                }
                let error_ids: BTreeSet<&str> =
                    res.errors.iter().map(|e| e.message_id.as_str()).collect();
                let executed_ids: Vec<String> = deduped
                    .into_iter()
                    .filter(|id| !error_ids.contains(id.as_str()))
                    .collect();
                Ok(AssistantDirectCleanupOutcome {
                    affected_count: res.affected_count,
                    skipped_count: u32::try_from(error_ids.len())
                        .unwrap_or(u32::MAX),
                    undo_token: res.undo_token,
                    message_ids: executed_ids,
                })
            }
            CleanupAction::Expunge => {
                let tx = self.immediate_tx()?;
                let checks = evaluate_message_protections_tx(
                    &tx,
                    &deduped,
                    CleanupAction::Expunge,
                )?;
                let (eligible, mut errors) =
                    partition_protection_checks(checks, false);
                if eligible.is_empty() {
                    let msg = errors
                        .first()
                        .map_or("no eligible messages for expunge", |e| {
                            e.message.as_str()
                        });
                    return Err(CoreError::InvalidInput(msg.to_owned()));
                }

                let mut by_account_folder: BTreeMap<
                    (String, String),
                    Vec<(String, u32)>,
                > = BTreeMap::new();
                for (
                    msg_id,
                    account_id,
                    remote_folder,
                    remote_uid,
                    remote_uid_valid,
                ) in eligible
                {
                    let folder = remote_folder.trim().to_owned();
                    if !remote_uid_valid || remote_uid == 0 || folder.is_empty()
                    {
                        errors.push(CleanupMessageErrorDto {
                            message_id: msg_id,
                            message: "fail-closed: remote folder UID is pending sync; sync folder before expunging".to_owned(),
                        });
                    } else {
                        by_account_folder
                            .entry((account_id, folder))
                            .or_default()
                            .push((msg_id, remote_uid));
                    }
                }

                if errors.iter().any(|e| {
                    e.message.contains("remote folder UID is pending sync")
                }) {
                    return Err(CoreError::InvalidInput(
                        "fail-closed: one or more messages lack a verified folder-scoped remote UID"
                            .to_owned(),
                    ));
                }

                let audit_id = format!("aud-{}", Uuid::new_v4());
                let skipped_count =
                    u32::try_from(errors.len()).unwrap_or(u32::MAX);
                let mut affected_count = 0_u32;
                let mut executed_ids = Vec::new();
                let mut queued_mutation_ids = Vec::new();
                for ((account_id, source_folder), mut pairs) in
                    by_account_folder
                {
                    pairs.sort_by(|a, b| a.0.cmp(&b.0));
                    let sorted_ids: Vec<String> =
                        pairs.iter().map(|(id, _)| id.clone()).collect();
                    let sorted_uids: Vec<u32> =
                        pairs.iter().map(|(_, uid)| *uid).collect();
                    let scope_tag = format!("assistant:{audit_id}");
                    let idempotency_key = compute_mutation_idempotency_key(
                        &scope_tag,
                        &account_id,
                        &source_folder,
                        MutationAction::Expunge,
                        &sorted_ids,
                    );
                    let (mut_id, _, was_inserted) =
                        enqueue_mutation_with_target_on_tx(
                            &tx,
                            &idempotency_key,
                            &account_id,
                            &source_folder,
                            None,
                            MutationAction::Expunge,
                            &serde_json::to_string(&sorted_ids)?,
                            &serde_json::to_string(&sorted_uids)?,
                            Some(&audit_id),
                            now_secs,
                        )?;
                    if !was_inserted {
                        continue;
                    }
                    queued_mutation_ids.push(mut_id);
                    for msg_id in &sorted_ids {
                        tx.execute(
                            "UPDATE messages
                             SET folder_role = 'expunged',
                                 is_deleted_local = 1,
                                 cleaned_at = COALESCE(cleaned_at, ?2)
                             WHERE id = ?1",
                            params![msg_id, now_secs],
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
                                MessageBehaviorAction::Deleted.as_str(),
                                now_secs,
                            ],
                        )?;
                        executed_ids.push(msg_id.clone());
                        affected_count = affected_count.saturating_add(1);
                    }
                }

                tx.execute(
                    "INSERT INTO audit_logs (
                        id, actor, action, affected_count, os_auth_verified,
                        detail_json, created_at, undo_token, undo_payload_json
                     ) VALUES (?1, 'user_assistant_confirm', 'cleanup.expunge', ?2, 0, ?3, ?4, NULL, NULL)",
                    params![
                        audit_id,
                        i64::from(affected_count),
                        serde_json::json!({
                            "action": "expunge",
                            "affectedCount": affected_count,
                            "skippedCount": skipped_count,
                            "mutationIds": queued_mutation_ids,
                            "reason": reason,
                            "confirmedInAssistantUi": true,
                        })
                        .to_string(),
                        now_secs,
                    ],
                )?;
                tx.commit()?;
                Ok(AssistantDirectCleanupOutcome {
                    affected_count,
                    skipped_count,
                    undo_token: None,
                    message_ids: executed_ids,
                })
            }
        }
    }

    fn mcp_reversible_cleanup_tx(
        &mut self,
        deduped_ids: &[String],
        action: CleanupAction,
        reason: Option<&str>,
        daemon_connected: bool,
        gui_session_available: bool,
        now_secs: i64,
    ) -> Result<McpReversibleCleanupResponseDto, CoreError> {
        let audit_action = match action {
            CleanupAction::Archive => "mcp.archive_messages",
            CleanupAction::Trash => "mcp.trash_messages",
            CleanupAction::Expunge => {
                return Err(CoreError::InvalidInput(
                    "expunge requires L3 approval queue".to_owned(),
                ));
            }
        };
        self.reversible_cleanup_with_actor(
            deduped_ids,
            action,
            reason,
            daemon_connected,
            gui_session_available,
            true,
            "mcp_client",
            audit_action,
            now_secs,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "shared reversible cleanup helper keeps actor, audit action, and escalation explicit"
    )]
    fn reversible_cleanup_with_actor(
        &mut self,
        deduped_ids: &[String],
        action: CleanupAction,
        reason: Option<&str>,
        daemon_connected: bool,
        gui_session_available: bool,
        auto_escalate: bool,
        actor: &str,
        audit_action: &str,
        now_secs: i64,
    ) -> Result<McpReversibleCleanupResponseDto, CoreError> {
        let policy = self.get_approval_policy()?;
        let tx = self.immediate_tx()?;
        let checks = evaluate_message_protections_tx(&tx, deduped_ids, action)?;
        let (eligible, mut errors) = partition_protection_checks(checks, false);

        // Check `trash_messages` auto-escalation on eligible messages ONLY
        // when called from external MCP (never for user-confirmed UI clicks).
        if auto_escalate
            && action == CleanupAction::Trash
            && !eligible.is_empty()
        {
            let mut distinct_categories = BTreeSet::new();
            let mut cat_stmt =
                tx.prepare("SELECT category_id FROM messages WHERE id = ?1")?;
            for (msg_id, _, _, _, _) in &eligible {
                if let Some(cat_id) = cat_stmt
                    .query_row(params![msg_id], |r| r.get::<_, String>(0))
                    .optional()?
                {
                    distinct_categories.insert(cat_id);
                }
            }
            drop(cat_stmt);

            let eligible_count = eligible.len();
            if eligible_count > TRASH_AUTO_ESCALATE_TOTAL_LIMIT
                || (distinct_categories.len() >= 2
                    && eligible_count > TRASH_AUTO_ESCALATE_CROSS_CAT_LIMIT)
            {
                let eligible_ids: Vec<String> = eligible
                    .iter()
                    .map(|(id, _, _, _, _)| id.clone())
                    .collect();
                let queued = enqueue_cleanup_approval_row_tx(
                    &tx,
                    &eligible_ids,
                    CleanupAction::Trash,
                    ApprovalKind::BulkCrossCategoryDelete,
                    reason,
                    &errors,
                    true,
                    gui_session_available,
                    &policy,
                    now_secs,
                    "mcp.trash_escalated",
                )?;
                tx.commit()?;
                return Ok(McpReversibleCleanupResponseDto {
                    status: queued.status,
                    escalated_to_approval: true,
                    proposal_id: queued.proposal_id,
                    scheduled_window: queued.scheduled_window,
                    expires_at: queued.expires_at,
                    affected_count: 0,
                    queued_mutation_ids: Vec::new(),
                    sync_state: "queuedForReview".to_owned(),
                    daemon_connected,
                    audit_id: queued.audit_id,
                    undo_token: None,
                    errors: queued.errors,
                });
            }
        }

        let (mut_action, target_role, beh_action) = match action {
            CleanupAction::Archive => (
                MutationAction::Archive,
                "archive",
                MessageBehaviorAction::Archived,
            ),
            CleanupAction::Trash => (
                MutationAction::Trash,
                "trash",
                MessageBehaviorAction::Trashed,
            ),
            CleanupAction::Expunge => {
                return Err(CoreError::InvalidInput(
                    "expunge requires L3 approval queue".to_owned(),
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

        if by_account_folder.is_empty() {
            let (audit_id, _) = insert_audit_on_tx(
                &tx,
                actor,
                audit_action,
                0,
                &serde_json::json!({
                    "action": action,
                    "affectedCount": 0,
                    "reason": reason,
                    "errors": errors,
                })
                .to_string(),
                None,
                now_secs,
            )?;
            tx.commit()?;
            let status = if errors.is_empty() {
                "completed"
            } else {
                "partial"
            };
            return Ok(McpReversibleCleanupResponseDto {
                status: status.to_owned(),
                escalated_to_approval: false,
                proposal_id: None,
                scheduled_window: None,
                expires_at: None,
                affected_count: 0,
                queued_mutation_ids: Vec::new(),
                sync_state: "noop".to_owned(),
                daemon_connected,
                audit_id,
                undo_token: None,
                errors,
            });
        }

        let audit_id = format!("aud-{}", Uuid::new_v4());
        let undo_token = format!("undo-{}", Uuid::new_v4());
        let mut snapshots = Vec::new();
        let mut queued_mutation_ids = Vec::new();
        let mut affected_count = 0_u32;

        for ((account_id, source_folder), mut pairs) in by_account_folder {
            pairs.sort_by(|a, b| a.0.cmp(&b.0));
            let sorted_ids: Vec<String> =
                pairs.iter().map(|(id, _)| id.clone()).collect();
            let sorted_uids: Vec<u32> =
                pairs.iter().map(|(_, uid)| *uid).collect();
            let msg_json = serde_json::to_string(&sorted_ids)?;
            let uids_json = serde_json::to_string(&sorted_uids)?;
            let scope_tag = format!("mcp:{audit_id}");
            let idempotency_key = compute_mutation_idempotency_key(
                &scope_tag,
                &account_id,
                &source_folder,
                mut_action,
                &sorted_ids,
            );
            let (mut_id, _, was_inserted) = enqueue_mutation_with_target_on_tx(
                &tx,
                &idempotency_key,
                &account_id,
                &source_folder,
                None,
                mut_action,
                &msg_json,
                &uids_json,
                Some(&audit_id),
                now_secs,
            )?;
            if !was_inserted {
                continue;
            }
            queued_mutation_ids.push(mut_id);

            for msg_id in &sorted_ids {
                let snap = capture_reversible_snapshot_tx(&tx, msg_id)?;
                snapshots.push(snap);
                tx.execute(
                    "UPDATE messages
                     SET folder_role = ?2,
                         is_deleted_local = 0,
                         cleaned_at = COALESCE(cleaned_at, ?3),
                         remote_uid_valid = 0
                     WHERE id = ?1",
                    params![msg_id, target_role, now_secs],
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
                        now_secs,
                    ],
                )?;
                affected_count = affected_count.saturating_add(1);
            }
        }

        let undo_payload = AuditUndoPayload::CleanupMove {
            action: mut_action,
            mutation_ids: queued_mutation_ids.clone(),
            messages: snapshots,
        };
        let undo_payload_json = serde_json::to_string(&undo_payload)?;
        let detail_json = serde_json::json!({
            "action": action,
            "affectedCount": affected_count,
            "mutationIds": queued_mutation_ids,
            "reason": reason,
            "errors": errors,
        })
        .to_string();
        tx.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at, undo_token, undo_payload_json
             ) VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6, ?7, ?8)",
            params![
                audit_id,
                actor,
                audit_action,
                i64::from(affected_count),
                detail_json,
                now_secs,
                undo_token,
                undo_payload_json,
            ],
        )?;
        tx.commit()?;

        let status = if errors.is_empty() {
            "completed"
        } else {
            "partial"
        };
        let sync_state = if daemon_connected {
            "syncing"
        } else {
            "queuedForOutbox"
        };
        Ok(McpReversibleCleanupResponseDto {
            status: status.to_owned(),
            escalated_to_approval: false,
            proposal_id: None,
            scheduled_window: None,
            expires_at: None,
            affected_count,
            queued_mutation_ids,
            sync_state: sync_state.to_owned(),
            daemon_connected,
            audit_id,
            undo_token: Some(undo_token),
            errors,
        })
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "transactional L3 cleanup approval helper keeps audit fields explicit"
)]
fn queue_l3_cleanup_approval_tx(
    tx: &Transaction<'_>,
    deduped_ids: &[String],
    action: CleanupAction,
    kind: ApprovalKind,
    reason: Option<&str>,
    urgent_requested: bool,
    gui_session_available: bool,
    policy: &crate::approval::ApprovalPolicyDto,
    now_secs: i64,
) -> Result<McpQueuedApprovalResponseDto, CoreError> {
    let checks = evaluate_message_protections_tx(tx, deduped_ids, action)?;
    let (eligible, errors) = partition_protection_checks(checks, false);
    let eligible_ids: Vec<String> = eligible.into_iter().map(|e| e.0).collect();

    if eligible_ids.is_empty() {
        let audit_action = match kind {
            ApprovalKind::ExpungeMessages => "mcp.expunge_rejected",
            ApprovalKind::BulkCrossCategoryDelete => "mcp.bulk_delete_rejected",
            _ => "mcp.l3_rejected",
        };
        let (audit_id, _) = insert_mcp_audit_on_tx(
            tx,
            audit_action,
            0,
            &serde_json::json!({
                "kind": kind,
                "action": action,
                "reason": reason,
                "errors": errors,
            })
            .to_string(),
            None,
            now_secs,
        )?;
        return Ok(McpQueuedApprovalResponseDto {
            queued: false,
            status: "rejected".to_owned(),
            proposal_id: None,
            kind,
            affected_count: 0,
            scheduled_window: None,
            expires_at: None,
            audit_id,
            downgraded_urgent_interactive: urgent_requested,
            downgrade_reason: urgent_requested
                .then(|| "target_rejected_by_cleanup_guard".to_owned()),
            errors,
            message: "all target messages excluded by CleanupGuard or invalid"
                .to_owned(),
        });
    }

    let audit_action = match kind {
        ApprovalKind::ExpungeMessages => "mcp.expunge_queued",
        ApprovalKind::BulkCrossCategoryDelete => "mcp.bulk_delete_queued",
        _ => "mcp.l3_queued",
    };
    enqueue_cleanup_approval_row_tx(
        tx,
        &eligible_ids,
        action,
        kind,
        reason,
        &errors,
        urgent_requested,
        gui_session_available,
        policy,
        now_secs,
        audit_action,
    )
}

fn resolve_urgent_prompt_on_tx(
    tx: &Transaction<'_>,
    urgent_requested: bool,
    gui_session_available: bool,
    _policy: &crate::approval::ApprovalPolicyDto,
    now_secs: i64,
) -> Result<(bool, bool, Option<String>), CoreError> {
    if !urgent_requested {
        return Ok((false, false, None));
    }
    if gui_session_available {
        tx.execute(
            "INSERT INTO approval_policy (
                id, last_urgent_prompt_epoch, updated_at
             ) VALUES (1, ?1, ?2)
             ON CONFLICT(id) DO UPDATE SET
                last_urgent_prompt_epoch = excluded.last_urgent_prompt_epoch,
                updated_at = excluded.updated_at",
            params![now_secs.max(0), now_secs],
        )?;
        Ok((true, false, None))
    } else {
        Ok((false, true, Some("no_gui_session".to_owned())))
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "transactional L3 cleanup approval helper keeps audit fields explicit"
)]
fn enqueue_cleanup_approval_row_tx(
    tx: &Transaction<'_>,
    eligible_ids: &[String],
    action: CleanupAction,
    kind: ApprovalKind,
    reason: Option<&str>,
    errors: &[CleanupMessageErrorDto],
    urgent_requested: bool,
    gui_session_available: bool,
    policy: &crate::approval::ApprovalPolicyDto,
    now_secs: i64,
    audit_action: &str,
) -> Result<McpQueuedApprovalResponseDto, CoreError> {
    let (urgent_prompted, downgraded_urgent, downgrade_reason) =
        resolve_urgent_prompt_on_tx(
            tx,
            urgent_requested,
            gui_session_available,
            policy,
            now_secs,
        )?;
    let proposal_id = format!("prop-{}", Uuid::new_v4());
    let scheduled_window = policy
        .to_batched_policy()
        .next_window_label(&format_local_hhmm(now_secs));
    let expires_epoch = now_secs.saturating_add(
        i64::try_from(policy.proposal_ttl_secs).unwrap_or(i64::MAX),
    );
    let created_rfc = format_unix_rfc3339(now_secs);
    let payload_json = serde_json::to_string(&ExpungeCleanupApprovalPayload {
        message_ids: eligible_ids.to_vec(),
        action: Some(action),
        reason: reason.map(str::to_owned),
    })?;
    let affected_count = u32::try_from(eligible_ids.len()).unwrap_or(u32::MAX);
    let title = match kind {
        ApprovalKind::ExpungeMessages => {
            format!("彻底删除 {affected_count} 封邮件")
        }
        ApprovalKind::BulkCrossCategoryDelete => match action {
            CleanupAction::Trash => {
                format!("跨分类移入回收站（{affected_count} 封邮件）")
            }
            CleanupAction::Expunge => {
                format!("跨分类彻底删除（{affected_count} 封邮件）")
            }
            CleanupAction::Archive => {
                format!("跨分类归档（{affected_count} 封邮件）")
            }
        },
        _ => format!("高危操作（{affected_count} 封邮件）"),
    };

    tx.execute(
        "INSERT INTO approval_queue (
            id, kind, title, affected_count, source, payload_json,
            status, urgent_interactive, created_at, scheduled_window, expires_at
         ) VALUES (?1, ?2, ?3, ?4, 'mcp_client', ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            proposal_id,
            kind.as_str(),
            title,
            i64::from(affected_count),
            payload_json,
            ApprovalStatus::PendingBatchReview.as_str(),
            i32::from(urgent_prompted),
            created_rfc,
            scheduled_window,
            expires_epoch,
        ],
    )?;

    let (audit_id, _) = insert_mcp_audit_on_tx(
        tx,
        audit_action,
        affected_count,
        &serde_json::json!({
            "proposalId": proposal_id,
            "kind": kind,
            "action": action,
            "eligibleMessageIds": eligible_ids,
            "scheduledWindow": scheduled_window,
            "expiresAt": expires_epoch,
            "urgentReviewPrompted": urgent_prompted,
            "downgradedUrgentInteractive": downgraded_urgent,
            "downgradeReason": downgrade_reason,
            "reason": reason,
            "errors": errors,
        })
        .to_string(),
        None,
        now_secs,
    )?;

    let (status, message) = if urgent_prompted {
        (
            "urgentReviewPrompted".to_owned(),
            "operation queued and urgent desktop review wake emitted"
                .to_owned(),
        )
    } else {
        (
            "queuedForReview".to_owned(),
            "operation queued in approval_queue for batched desktop review"
                .to_owned(),
        )
    };

    Ok(McpQueuedApprovalResponseDto {
        queued: true,
        status,
        proposal_id: Some(proposal_id),
        kind,
        affected_count,
        scheduled_window,
        expires_at: Some(format_unix_rfc3339(expires_epoch)),
        audit_id,
        downgraded_urgent_interactive: downgraded_urgent,
        downgrade_reason,
        errors: errors.to_vec(),
        message,
    })
}

struct DigestAccumGroup {
    category_name: String,
    latest_epoch: i64,
    items: Vec<McpDigestItemDto>,
}

struct CompletedMoveTarget {
    account_id: String,
    current_folder: String,
    current_uid: u32,
    target_folder: String,
    message_id: String,
}

struct MutationLookupRow {
    id: String,
    status: String,
    account_id: String,
    message_ids: Vec<String>,
}

fn undo_cleanup_move_tx(
    tx: &Transaction<'_>,
    audit_id: &str,
    undo_token: &str,
    mutation_ids: &[String],
    snapshots: &[ReversibleMessageSnapshot],
    now_secs: i64,
) -> Result<(Vec<String>, Vec<String>, u32), CoreError> {
    let mut snap_by_id: BTreeMap<&str, &ReversibleMessageSnapshot> =
        BTreeMap::new();
    for s in snapshots {
        snap_by_id.insert(s.message_id.as_str(), s);
    }

    let mut mut_rows = Vec::with_capacity(mutation_ids.len());
    let mut mut_stmt = tx.prepare(
        "SELECT id, status, account_id, message_ids_json
         FROM mutation_queue
         WHERE id = ?1",
    )?;
    for mid in mutation_ids {
        let row = mut_stmt
            .query_row(params![mid], |r| {
                let ids_json: String = r.get(3)?;
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    ids_json,
                ))
            })
            .optional()?;
        if let Some((id, status, account_id, ids_json)) = row {
            let message_ids: Vec<String> = serde_json::from_str(&ids_json)?;
            mut_rows.push(MutationLookupRow {
                id,
                status,
                account_id,
                message_ids,
            });
        }
    }
    drop(mut_stmt);

    // Phase 1 validation across ALL linked `mutation_queue` rows BEFORE any
    // DB write so partial states rollback cleanly.
    for row in &mut_rows {
        if row.status == "in_flight" {
            return Err(CoreError::UndoConflictInFlight(format!(
                "mutation `{}` for audit `{audit_id}` is currently in_flight; retry undo after sync completes",
                row.id
            )));
        }
    }

    let mut completed_targets = Vec::new();
    let mut completed_check_stmt = tx.prepare(
        "SELECT remote_uid, remote_uid_valid, remote_folder, is_deleted_local
         FROM messages
         WHERE id = ?1",
    )?;
    for row in &mut_rows {
        if row.status == "completed" {
            for msg_id in &row.message_ids {
                let msg_row: Option<(i64, bool, String, bool)> =
                    completed_check_stmt
                        .query_row(params![msg_id], |r| {
                            Ok((
                                r.get(0)?,
                                r.get::<_, i64>(1)? != 0,
                                r.get(2)?,
                                r.get::<_, i64>(3)? != 0,
                            ))
                        })
                        .optional()?;
                let Some((uid_i64, uid_valid, current_folder, deleted_local)) =
                    msg_row
                else {
                    return Err(CoreError::UndoRequiresSync(format!(
                        "message `{msg_id}` is missing locally; sync required before undoing"
                    )));
                };
                let uid_u32 = u32::try_from(uid_i64).unwrap_or(0);
                if deleted_local || !uid_valid || uid_u32 == 0 {
                    return Err(CoreError::UndoRequiresSync(format!(
                        "message `{msg_id}` has pending remote UID sync; sync target folder before undoing"
                    )));
                }
                let target_folder = snap_by_id
                    .get(msg_id.as_str())
                    .map(|s| s.prev_remote_folder.trim())
                    .filter(|f| !f.is_empty())
                    .unwrap_or("INBOX")
                    .to_owned();
                let current_folder_trimmed = current_folder.trim();
                if current_folder_trimmed.is_empty() {
                    return Err(CoreError::UndoRequiresSync(format!(
                        "message `{msg_id}` has blank current remote_folder; sync required before undoing"
                    )));
                }
                let current_folder_clean = current_folder_trimmed.to_owned();
                completed_targets.push(CompletedMoveTarget {
                    account_id: row.account_id.clone(),
                    current_folder: current_folder_clean,
                    current_uid: uid_u32,
                    target_folder,
                    message_id: msg_id.clone(),
                });
            }
        }
    }
    drop(completed_check_stmt);

    // Phase 2 mutations: every pre-check passed.
    let mut cancelled_pending_mutation_ids = Vec::new();
    let mut queued_restore_mutation_ids = Vec::new();
    let mut restored_ids = BTreeSet::new();

    for row in &mut_rows {
        match row.status.as_str() {
            "pending" => {
                let deleted = tx.execute(
                    "DELETE FROM mutation_queue WHERE id = ?1 AND status = 'pending'",
                    params![row.id],
                )?;
                if deleted == 0 {
                    return Err(CoreError::UndoConflictInFlight(format!(
                        "mutation `{}` transitioned while undoing",
                        row.id
                    )));
                }
                cancelled_pending_mutation_ids.push(row.id.clone());
                for msg_id in &row.message_ids {
                    if let Some(snap) = snap_by_id.get(msg_id.as_str()) {
                        restore_local_snapshot_tx(tx, snap, true)?;
                        restored_ids.insert(msg_id.clone());
                    }
                }
            }
            "dead_letter" => {
                for msg_id in &row.message_ids {
                    if let Some(snap) = snap_by_id.get(msg_id.as_str()) {
                        restore_local_snapshot_tx(tx, snap, true)?;
                        restored_ids.insert(msg_id.clone());
                    }
                }
            }
            "completed" => {
                for msg_id in &row.message_ids {
                    if let Some(snap) = snap_by_id.get(msg_id.as_str()) {
                        // Restore local visibility/folder fields; keep
                        // `remote_uid_valid = 0` until the queued `Restore`
                        // remote `UID MOVE` completes.
                        restore_local_snapshot_tx(tx, snap, false)?;
                        restored_ids.insert(msg_id.clone());
                    }
                }
            }
            other => {
                return Err(CoreError::Conflict(format!(
                    "unexpected mutation status `{other}` on `{}`",
                    row.id
                )));
            }
        }
    }

    // Group completed remote moves by `(account_id, current_folder, target_folder)`
    // and enqueue `MutationAction::Restore`.
    let mut restore_groups: BTreeMap<
        (String, String, String),
        Vec<(String, u32)>,
    > = BTreeMap::new();
    for item in completed_targets {
        restore_groups
            .entry((item.account_id, item.current_folder, item.target_folder))
            .or_default()
            .push((item.message_id, item.current_uid));
    }

    for ((account_id, source_folder, target_folder), mut pairs) in
        restore_groups
    {
        pairs.sort_by(|a, b| a.0.cmp(&b.0));
        let msg_ids: Vec<String> =
            pairs.iter().map(|(id, _)| id.clone()).collect();
        let uids: Vec<u32> = pairs.iter().map(|(_, u)| *u).collect();
        let msg_json = serde_json::to_string(&msg_ids)?;
        let uids_json = serde_json::to_string(&uids)?;
        let scope_tag = format!("undo:{undo_token}");
        let idem_key = compute_mutation_idempotency_key(
            &scope_tag,
            &account_id,
            &source_folder,
            MutationAction::Restore,
            &msg_ids,
        );
        let (restore_mut_id, _, was_inserted) =
            enqueue_mutation_with_target_on_tx(
                tx,
                &idem_key,
                &account_id,
                &source_folder,
                Some(&target_folder),
                MutationAction::Restore,
                &msg_json,
                &uids_json,
                Some(audit_id),
                now_secs,
            )?;
        if was_inserted {
            queued_restore_mutation_ids.push(restore_mut_id);
        }
    }

    let restored_count = u32::try_from(restored_ids.len()).unwrap_or(u32::MAX);
    Ok((
        cancelled_pending_mutation_ids,
        queued_restore_mutation_ids,
        restored_count,
    ))
}

fn restore_local_snapshot_tx(
    tx: &Transaction<'_>,
    snap: &ReversibleMessageSnapshot,
    restore_remote_uid: bool,
) -> Result<(), CoreError> {
    if restore_remote_uid {
        tx.execute(
            "UPDATE messages
             SET folder_role = ?2,
                 is_deleted_local = ?3,
                 cleaned_at = ?4,
                 remote_folder = ?5,
                 remote_uid = ?6,
                 remote_uid_valid = ?7
             WHERE id = ?1",
            params![
                snap.message_id,
                snap.prev_folder_role,
                i32::from(snap.prev_is_deleted_local),
                snap.prev_cleaned_at,
                snap.prev_remote_folder,
                i64::from(snap.prev_remote_uid),
                i32::from(snap.prev_remote_uid_valid),
            ],
        )?;
    } else {
        tx.execute(
            "UPDATE messages
             SET folder_role = ?2,
                 is_deleted_local = ?3,
                 cleaned_at = ?4,
                 remote_uid_valid = 0
             WHERE id = ?1",
            params![
                snap.message_id,
                snap.prev_folder_role,
                i32::from(snap.prev_is_deleted_local),
                snap.prev_cleaned_at,
            ],
        )?;
    }
    tx.execute(
        "UPDATE analysis_records
         SET cleaned_at = ?2
         WHERE message_id = ?1",
        params![snap.message_id, snap.prev_analysis_cleaned_at],
    )?;
    Ok(())
}

fn capture_reversible_snapshot_tx(
    tx: &Transaction<'_>,
    message_id: &str,
) -> Result<ReversibleMessageSnapshot, CoreError> {
    let (
        prev_folder_role,
        prev_remote_folder,
        remote_uid_i64,
        prev_remote_uid_valid,
        prev_is_deleted_local,
        prev_cleaned_at,
    ): (String, String, i64, bool, bool, Option<i64>) = tx.query_row(
        "SELECT folder_role, remote_folder, remote_uid, remote_uid_valid,
                is_deleted_local, cleaned_at
         FROM messages
         WHERE id = ?1",
        params![message_id],
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get::<_, i64>(3)? != 0,
                r.get::<_, i64>(4)? != 0,
                r.get(5)?,
            ))
        },
    )?;
    let prev_analysis_cleaned_at: Option<i64> = tx
        .query_row(
            "SELECT cleaned_at FROM analysis_records WHERE message_id = ?1 LIMIT 1",
            params![message_id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();

    Ok(ReversibleMessageSnapshot {
        message_id: message_id.to_owned(),
        prev_folder_role,
        prev_remote_folder,
        prev_remote_uid: u32::try_from(remote_uid_i64).unwrap_or(0),
        prev_remote_uid_valid,
        prev_is_deleted_local,
        prev_cleaned_at,
        prev_analysis_cleaned_at,
    })
}

fn validate_email_recipient_list(
    raw_list: &[String],
    field: &str,
    required: bool,
) -> Result<Vec<String>, CoreError> {
    let mut out = Vec::with_capacity(raw_list.len());
    for raw in raw_list {
        if raw.chars().any(char::is_control) {
            return Err(CoreError::InvalidInput(format!(
                "recipient in `{field}` contains forbidden control characters"
            )));
        }
        let trimmed_raw = raw.trim();
        let addr = extract_rfc5322_addr(trimmed_raw);
        if addr.is_empty() {
            return Err(CoreError::InvalidInput(format!(
                "recipient in `{field}` must not be empty"
            )));
        }
        let Some((local, domain)) = addr.split_once('@') else {
            return Err(CoreError::InvalidInput(format!(
                "invalid email address in `{field}`"
            )));
        };
        if local.is_empty()
            || domain.is_empty()
            || !domain.contains('.')
            || domain.contains('@')
            || addr.chars().any(char::is_whitespace)
        {
            return Err(CoreError::InvalidInput(format!(
                "invalid email address in `{field}`"
            )));
        }
        out.push(addr.to_owned());
    }
    if required && out.is_empty() {
        return Err(CoreError::InvalidInput(format!(
            "`{field}` must contain at least one recipient"
        )));
    }
    Ok(out)
}

fn validate_send_email_subject(raw: &str) -> Result<String, CoreError> {
    if raw.chars().any(char::is_control) {
        return Err(CoreError::InvalidInput(
            "email subject contains forbidden control characters".to_owned(),
        ));
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidInput(
            "email subject must not be empty".to_owned(),
        ));
    }
    Ok(trimmed.to_owned())
}

fn extract_rfc5322_addr(trimmed: &str) -> &str {
    if let Some(without_gt) = trimmed.strip_suffix('>')
        && let Some((_, inside)) = without_gt.rsplit_once('<')
        && !inside.contains('<')
        && !inside.contains('>')
    {
        return inside.trim();
    }
    trimmed
}

fn resolve_send_email_account_conn(
    conn: &rusqlite::Connection,
    explicit_id: Option<&str>,
) -> Result<(String, String), CoreError> {
    if let Some(id) = explicit_id.map(str::trim).filter(|s| !s.is_empty()) {
        let row: Option<(String, String)> = conn
            .query_row(
                "SELECT id, email FROM accounts
                 WHERE id = ?1 OR lower(email) = lower(?1)
                 LIMIT 1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        return row
            .ok_or_else(|| CoreError::NotFound(format!("account `{id}`")));
    }
    let mut stmt =
        conn.prepare("SELECT id, email FROM accounts ORDER BY created_at ASC")?;
    let rows = stmt
        .query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    match rows.len() {
        0 => Err(CoreError::NotFound(
            "no mail account configured for send_email".to_owned(),
        )),
        1 => Ok(rows.into_iter().next().unwrap_or_default()),
        _ => Err(CoreError::InvalidInput(
            "multiple mail accounts configured; please specify `accountId`"
                .to_owned(),
        )),
    }
}

fn resolve_send_email_account_tx(
    tx: &Transaction<'_>,
    explicit_id: Option<&str>,
) -> Result<(String, String), CoreError> {
    resolve_send_email_account_conn(tx, explicit_id)
}

fn insert_mcp_audit_on_tx(
    tx: &Transaction<'_>,
    action: &str,
    affected_count: u32,
    detail_json: &str,
    undo_payload: Option<&AuditUndoPayload>,
    now_secs: i64,
) -> Result<(String, Option<String>), CoreError> {
    insert_audit_on_tx(
        tx,
        "mcp_client",
        action,
        affected_count,
        detail_json,
        undo_payload,
        now_secs,
    )
}

fn insert_audit_on_tx(
    tx: &Transaction<'_>,
    actor: &str,
    action: &str,
    affected_count: u32,
    detail_json: &str,
    undo_payload: Option<&AuditUndoPayload>,
    now_secs: i64,
) -> Result<(String, Option<String>), CoreError> {
    let audit_id = format!("aud-{}", Uuid::new_v4());
    let (undo_token, undo_payload_json) = match undo_payload {
        Some(payload) => (
            Some(format!("undo-{}", Uuid::new_v4())),
            Some(serde_json::to_string(payload)?),
        ),
        None => (None, None),
    };
    tx.execute(
        "INSERT INTO audit_logs (
            id, actor, action, affected_count, os_auth_verified,
            detail_json, created_at, undo_token, undo_payload_json
         ) VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6, ?7, ?8)",
        params![
            audit_id,
            actor,
            action,
            i64::from(affected_count),
            detail_json,
            now_secs,
            undo_token,
            undo_payload_json,
        ],
    )?;
    Ok((audit_id, undo_token))
}

fn map_mcp_category_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<McpCategoryDto> {
    let urg_raw: String = row.get(3)?;
    let merge_int: i64 = row.get(4)?;
    let unread_i64: i64 = row.get(5)?;
    let total_i64: i64 = row.get(6)?;
    let builtin_int: i64 = row.get(8)?;
    Ok(McpCategoryDto {
        id: row.get(0)?,
        name: row.get(1)?,
        description_prompt: row.get(2)?,
        default_urgency: parse_db_enum(3, &urg_raw, Urgency::from_db)?,
        default_merge: merge_int != 0,
        unread_count: unread_i64.max(0) as u32,
        total_count: total_i64.max(0) as u32,
        color_token: row.get(7)?,
        is_builtin: builtin_int != 0,
        sort_order: row.get(9)?,
    })
}

fn load_mcp_category_tx(
    tx: &Transaction<'_>,
    category_id: &str,
) -> Result<McpCategoryDto, CoreError> {
    tx.query_row(
        "SELECT
            c.id,
            c.name,
            c.description_prompt,
            c.default_urgency,
            c.default_merge,
            COALESCE(SUM(CASE
                WHEN m.id IS NOT NULL
                     AND m.is_deleted_local = 0
                     AND m.folder_role = 'inbox'
                     AND m.is_read = 0
                THEN 1 ELSE 0 END), 0) AS unread_count,
            COALESCE(SUM(CASE
                WHEN m.id IS NOT NULL
                     AND m.is_deleted_local = 0
                     AND m.folder_role = 'inbox'
                THEN 1 ELSE 0 END), 0) AS total_count,
            c.color_token,
            c.is_builtin,
            c.sort_order
         FROM categories c
         LEFT JOIN messages m ON m.category_id = c.id
         WHERE c.id = ?1
         GROUP BY c.id",
        params![category_id],
        map_mcp_category_row,
    )
    .map_err(CoreError::from)
}

fn ensure_category_unreferenced_tx(
    tx: &Transaction<'_>,
    category_id: &str,
) -> Result<(), CoreError> {
    let tables = [
        ("messages", "category_id"),
        ("rules", "target_category_id"),
        ("correction_memory", "target_category_id"),
        ("digest_buffer", "category_id"),
    ];
    for (table, col) in tables {
        let sql = format!("SELECT 1 FROM {table} WHERE {col} = ?1 LIMIT 1");
        let used: Option<i64> = tx
            .query_row(&sql, params![category_id], |r| r.get(0))
            .optional()?;
        if used.is_some() {
            return Err(CoreError::Conflict(format!(
                "category `{category_id}` is still referenced by `{table}`; revert those records first"
            )));
        }
    }
    Ok(())
}

type EligibleProtectionRow = (String, String, String, u32, bool);

fn partition_protection_checks(
    checks: Vec<MessageProtectionCheck>,
    include_already_in_role: bool,
) -> (Vec<EligibleProtectionRow>, Vec<CleanupMessageErrorDto>) {
    let mut eligible = Vec::new();
    let mut errors = Vec::new();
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
                eligible.push((
                    message_id,
                    account_id,
                    remote_folder,
                    remote_uid,
                    remote_uid_valid,
                ));
            }
            MessageProtectionCheck::AlreadyInTargetRole {
                message_id, ..
            } => {
                if include_already_in_role {
                    eligible.push((
                        message_id,
                        String::new(),
                        String::new(),
                        0,
                        false,
                    ));
                }
            }
            MessageProtectionCheck::ProtectedStarred { message_id } => {
                errors.push(CleanupMessageErrorDto {
                    message_id,
                    message: "protected by CleanupGuard: message is starred"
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
                    message: "message not found or already expunged".to_owned(),
                });
            }
        }
    }
    (eligible, errors)
}

fn validate_bounded_text(
    field: &str,
    raw: &str,
    max_chars: usize,
) -> Result<String, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidInput(format!(
            "`{field}` must not be empty"
        )));
    }
    if trimmed.chars().count() > max_chars {
        return Err(CoreError::InvalidInput(format!(
            "`{field}` exceeds {max_chars} characters"
        )));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(CoreError::InvalidInput(format!(
            "`{field}` must not contain control characters"
        )));
    }
    Ok(trimmed.to_owned())
}

fn validate_category_id(raw: &str) -> Result<&str, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err(CoreError::InvalidInput(
            "category id must be 1..=64 characters".to_owned(),
        ));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err(CoreError::InvalidInput(
            "category id may only contain ASCII alphanumeric, `-`, or `_`"
                .to_owned(),
        ));
    }
    Ok(trimmed)
}

fn validate_message_id_batch(
    ids: &[String],
    max_len: usize,
) -> Result<Vec<String>, CoreError> {
    if ids.is_empty() {
        return Err(CoreError::InvalidInput(
            "messageIds must contain at least 1 id".to_owned(),
        ));
    }
    if ids.len() > max_len {
        return Err(CoreError::InvalidInput(format!(
            "messageIds exceeds batch limit of {max_len}"
        )));
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(ids.len());
    for raw in ids {
        let valid = validate_message_id(raw)?.to_owned();
        if seen.insert(valid.clone()) {
            out.push(valid);
        }
    }
    Ok(out)
}
