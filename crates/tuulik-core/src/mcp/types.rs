//! DTOs, tool schemas, error types, and internal undo snapshot contracts for
//! the headless MCP server and audit-undo flow (`JSO-392`).

use serde::{Deserialize, Serialize};

use crate::approval::ApprovalPolicyDto;
use crate::cleanup::{CleanupAction, CleanupMessageErrorDto, MutationAction};
use crate::domain::{ApprovalKind, ApprovalSource, ApprovalStatus, Urgency};
use crate::dto::{AccountSummaryDto, MessageSearchHitDto};
use crate::error::CoreError;
use crate::triage::{
    CorrectionMemorySummaryDto, HardRuleMatchType, HardRuleSummaryDto,
};

/// Structured MCP tool / backend error preserving a machine-readable uppercase
/// error code alongside a human-readable diagnostic message.
#[derive(
    Clone, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error,
)]
#[serde(rename_all = "camelCase")]
#[error("[{code}] {message}")]
pub struct McpToolError {
    pub code: String,
    pub message: String,
}

impl McpToolError {
    /// Construct an error with an explicit code and message.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    /// Fail-closed rejection when an L2/L3 tool is called under `--read-only`.
    pub fn read_only(tool: &str) -> Self {
        Self::new(
            "READ_ONLY_MODE",
            format!(
                "tool `{tool}` is disabled while running in --read-only mode"
            ),
        )
    }

    /// Invalid input parameter error.
    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new("INVALID_PARAMS", message)
    }

    /// Internal server error wrapper.
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new("INTERNAL_ERROR", message)
    }

    /// Convert a [`CoreError`] preserving semantic error codes (`NOT_FOUND`,
    /// `STORAGE_NOT_INITIALIZED`, `CONFLICT`, `UNDO_*`, etc.).
    pub fn from_core(err: &CoreError) -> Self {
        Self::new(err.error_code(), err.to_string())
    }
}

/// Summary of an `audit_logs` record exposed to `list_audit_logs` callers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditLogSummaryDto {
    pub id: String,
    pub actor: String,
    pub action: String,
    pub affected_count: u32,
    pub os_auth_verified: bool,
    pub detail_json: String,
    pub undo_token: Option<String>,
    pub can_undo: bool,
    pub undone_at: Option<String>,
    pub created_at: String,
}

/// Filter parameters for `list_audit_logs`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListAuditLogsRequest {
    #[serde(default)]
    pub actor: Option<String>,
    #[serde(default)]
    pub action: Option<String>,
    #[serde(default)]
    pub undoable_only: bool,
    #[serde(default)]
    pub limit: Option<u32>,
}

/// Response payload for `list_audit_logs`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListAuditLogsResponseDto {
    pub items: Vec<AuditLogSummaryDto>,
}

/// Request payload for `undo_audit_action`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoAuditActionRequest {
    pub undo_token: String,
}

/// Outcome status of `undo_audit_action`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UndoAuditStatus {
    Undone,
}

/// Response payload for a successful atomic `undo_audit_action`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoAuditActionResponseDto {
    pub status: UndoAuditStatus,
    pub audit_id: String,
    pub undo_token: String,
    pub undone_at: String,
    pub restored_count: u32,
    pub cancelled_pending_mutation_ids: Vec<String>,
    pub queued_restore_mutation_ids: Vec<String>,
    pub message: String,
}

/// Category summary with prompt & ordering metadata returned by MCP `list_categories`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpCategoryDto {
    pub id: String,
    pub name: String,
    pub description_prompt: String,
    pub default_urgency: Urgency,
    pub default_merge: bool,
    pub unread_count: u32,
    pub total_count: u32,
    pub color_token: String,
    pub is_builtin: bool,
    pub sort_order: i32,
}

/// Response for L1 `list_accounts`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpListAccountsResponseDto {
    pub accounts: Vec<AccountSummaryDto>,
}

/// Response for L1 `list_categories`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpListCategoriesResponseDto {
    pub categories: Vec<McpCategoryDto>,
}

/// Request for L1 `search_messages`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpSearchMessagesRequest {
    pub query: String,
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub category_id: Option<String>,
    #[serde(default)]
    pub folder_role: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
}

/// Response for L1 `search_messages`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpSearchMessagesResponseDto {
    pub hits: Vec<MessageSearchHitDto>,
    pub total_returned: usize,
}

/// Request for L1 `get_message`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpGetMessageRequest {
    pub message_id: String,
    #[serde(default)]
    pub max_body_chars: Option<usize>,
}

/// Request for L1 `get_digest_summary`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpDigestSummaryRequest {
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub window_hours: Option<u32>,
    #[serde(default)]
    pub include_flushed: Option<bool>,
}

/// Individual digest entry in `get_digest_summary`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpDigestItemDto {
    pub message_id: String,
    pub account_id: String,
    pub from_email: String,
    pub subject: String,
    pub ai_summary: Option<String>,
    pub enqueued_at: String,
    pub flushed_at: Option<String>,
}

/// Category group in `get_digest_summary`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpDigestCategoryGroupDto {
    pub category_id: String,
    pub category_name: String,
    pub count: usize,
    pub latest_enqueued_at: String,
    pub items: Vec<McpDigestItemDto>,
}

/// Response for L1 `get_digest_summary`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpDigestSummaryResponseDto {
    pub window_hours: u32,
    pub include_flushed: bool,
    pub total_items: usize,
    pub groups: Vec<McpDigestCategoryGroupDto>,
}

/// Summary of a pending distillation proposal returned when
/// `list_rules({ includePendingProposals: true })`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpDistillationProposalDto {
    pub id: String,
    pub run_id: String,
    pub tier: String,
    pub action_type: String,
    pub summary: String,
    pub status: String,
    pub approval_id: Option<String>,
    pub created_at: String,
}

/// Request for L1 `list_rules`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpListRulesRequest {
    #[serde(default)]
    pub enabled_only: Option<bool>,
    #[serde(default)]
    pub include_memories: Option<bool>,
    #[serde(default)]
    pub include_pending_proposals: Option<bool>,
}

/// Response for L1 `list_rules`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpRulesListResponseDto {
    pub hard_rules: Vec<HardRuleSummaryDto>,
    pub correction_memories: Vec<CorrectionMemorySummaryDto>,
    pub pending_distillation_proposals: Vec<McpDistillationProposalDto>,
}

/// Request for L1 `get_analysis_stats`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpAnalysisStatsRequest {
    #[serde(default)]
    pub window_days: Option<u32>,
}

/// Extended approval proposal summary including status and expiration metadata.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpApprovalProposalDto {
    pub id: String,
    pub kind: ApprovalKind,
    pub title: String,
    pub affected_count: u32,
    pub source: ApprovalSource,
    pub status: ApprovalStatus,
    pub created_at: String,
    pub scheduled_window: Option<String>,
    pub expires_at: Option<String>,
}

/// Request for L1 `list_pending_approvals`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpListPendingApprovalsRequest {
    #[serde(default)]
    pub include_expired: Option<bool>,
}

/// Response for L1 `list_pending_approvals`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpPendingApprovalsResponseDto {
    pub proposals: Vec<McpApprovalProposalDto>,
    pub policy: ApprovalPolicyDto,
}

/// Request for L2 `create_category`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpCreateCategoryRequest {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub description_prompt: String,
    pub default_urgency: Urgency,
    #[serde(default)]
    pub default_merge: Option<bool>,
    #[serde(default)]
    pub color_token: Option<String>,
    #[serde(default)]
    pub sort_order: Option<i32>,
}

/// Request for L3 `update_category` (queued for human confirmation).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpUpdateCategoryRequest {
    pub category_id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description_prompt: Option<String>,
    #[serde(default)]
    pub default_urgency: Option<Urgency>,
    #[serde(default)]
    pub default_merge: Option<bool>,
    #[serde(default)]
    pub color_token: Option<String>,
    #[serde(default)]
    pub sort_order: Option<i32>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub urgent_interactive: Option<bool>,
}

/// Request for L3 `delete_category` (queued for human confirmation).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpDeleteCategoryRequest {
    pub category_id: String,
    #[serde(default)]
    pub fallback_category_id: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub urgent_interactive: Option<bool>,
}

/// Response for L2 `create_category`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpCategoryWriteResponseDto {
    pub category: McpCategoryDto,
    pub audit_id: String,
    pub undo_token: String,
}

/// Request for L2 `classify_messages`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpClassifyMessagesRequest {
    pub message_ids: Vec<String>,
    pub category_id: String,
    #[serde(default)]
    pub urgency: Option<Urgency>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Response for L2 `classify_messages`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpClassifyMessagesResponseDto {
    pub updated_count: u32,
    pub category_id: String,
    pub urgency: Urgency,
    pub audit_id: String,
    pub undo_token: String,
}

/// Request for L2 `mark_rule`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpMarkRuleRequest {
    pub match_type: HardRuleMatchType,
    pub match_value: String,
    pub target_category_id: String,
    #[serde(default)]
    pub urgency_override: Option<Urgency>,
    #[serde(default)]
    pub account_scope: Option<String>,
    #[serde(default)]
    pub message_id: Option<String>,
    #[serde(default)]
    pub user_reason: Option<String>,
    #[serde(default)]
    pub pinned: Option<bool>,
}

/// Response for L2 `mark_rule`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpMarkRuleResponseDto {
    pub rule: HardRuleSummaryDto,
    pub superseded_rule_ids: Vec<String>,
    pub audit_id: String,
    pub undo_token: String,
}

/// Request for L2 `archive_messages`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpArchiveMessagesRequest {
    pub message_ids: Vec<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Request for L2 `trash_messages`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpTrashMessagesRequest {
    pub message_ids: Vec<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Response for L2 `archive_messages` / `trash_messages` (including
/// auto-escalation to `approval_queue` when cross-category/volume thresholds
/// trigger).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpReversibleCleanupResponseDto {
    pub status: String,
    pub escalated_to_approval: bool,
    pub proposal_id: Option<String>,
    pub scheduled_window: Option<String>,
    pub expires_at: Option<String>,
    pub affected_count: u32,
    pub queued_mutation_ids: Vec<String>,
    pub sync_state: String,
    pub daemon_connected: bool,
    pub audit_id: String,
    pub undo_token: Option<String>,
    pub errors: Vec<CleanupMessageErrorDto>,
}

/// Request for L3 `expunge_messages`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpExpungeMessagesRequest {
    pub message_ids: Vec<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub urgent_interactive: Option<bool>,
}

/// Request for L3 `bulk_cross_category_delete`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpBulkCrossCategoryDeleteRequest {
    pub message_ids: Vec<String>,
    #[serde(default)]
    pub action: Option<CleanupAction>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub urgent_interactive: Option<bool>,
}

/// Request for L3 `high_risk_unsubscribe`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpHighRiskUnsubscribeRequest {
    pub message_id: String,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub urgent_interactive: Option<bool>,
}

/// Request for L3 `send_email` (queued for desktop confirmation prior to SMTP
/// delivery).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpSendEmailRequest {
    #[serde(default)]
    pub account_id: Option<String>,
    pub to: Vec<String>,
    #[serde(default)]
    pub cc: Vec<String>,
    #[serde(default)]
    pub bcc: Vec<String>,
    pub subject: String,
    #[serde(default)]
    pub body_text: Option<String>,
    #[serde(default)]
    pub body_html: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub urgent_interactive: Option<bool>,
}

/// Response for L3 queued operations in `JSO-392` / `JSO-393` (Batched Approval queue).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpQueuedApprovalResponseDto {
    pub queued: bool,
    pub status: String,
    pub proposal_id: Option<String>,
    pub kind: ApprovalKind,
    pub affected_count: u32,
    pub scheduled_window: Option<String>,
    pub expires_at: Option<String>,
    pub audit_id: String,
    pub downgraded_urgent_interactive: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downgrade_reason: Option<String>,
    pub errors: Vec<CleanupMessageErrorDto>,
    pub message: String,
}

/// Pre-mutation state captured in `audit_logs.undo_payload_json` for atomic
/// rollback via `undo_audit_action`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum AuditUndoPayload {
    CreateCategory {
        category_id: String,
    },
    UpdateCategory {
        category_id: String,
        prev_name: String,
        prev_description_prompt: String,
        prev_default_urgency: String,
        prev_default_merge: bool,
        prev_color_token: String,
        prev_sort_order: i32,
    },
    ClassifyMessages {
        items: Vec<ClassifyUndoItem>,
    },
    MarkRule {
        created_rule_id: String,
        superseded_rule_ids: Vec<String>,
    },
    CleanupMove {
        action: MutationAction,
        mutation_ids: Vec<String>,
        messages: Vec<ReversibleMessageSnapshot>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ClassifyUndoItem {
    pub message_id: String,
    pub prev_category_id: String,
    pub prev_urgency: String,
    pub prev_merge_eligible: bool,
    pub prev_triage_source: String,
    pub prev_triage_confidence: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReversibleMessageSnapshot {
    pub message_id: String,
    pub prev_folder_role: String,
    pub prev_remote_folder: String,
    pub prev_remote_uid: u32,
    pub prev_remote_uid_valid: bool,
    pub prev_is_deleted_local: bool,
    pub prev_cleaned_at: Option<i64>,
    pub prev_analysis_cleaned_at: Option<i64>,
}
