//! Phase 3B + 4A locked cross-end DTO contracts.
//!
//! Covers analytics ledger & behavior telemetry (`JSO-388`), 3-tier rule
//! distillation & rollback (`JSO-389`), and `CleanupGuard` + idempotent outbox +
//! batched approval + RFC 8058 unsubscribe (`JSO-390`).
//!
//! All externally serialized payloads enforce flat top-level `camelCase` field
//! names across `tuulik-core`, `tuulik-daemon` Local IPC, and `tuulik-app`
//! Tauri commands.

use serde::{Deserialize, Serialize};

use crate::domain::{DistillationStatus, DistillationTier};
use crate::dto::ApprovalDecisionDto;

/// Locked behavior signal action for `record_message_behavior`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MessageBehaviorAction {
    Opened,
    Archived,
    Trashed,
    Deleted,
    Ignored,
}

impl MessageBehaviorAction {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Opened => "opened",
            Self::Archived => "archived",
            Self::Trashed => "trashed",
            Self::Deleted => "deleted",
            Self::Ignored => "ignored",
        }
    }

    pub fn from_db(value: &str) -> Option<Self> {
        match value {
            "opened" => Some(Self::Opened),
            "archived" => Some(Self::Archived),
            "trashed" => Some(Self::Trashed),
            "deleted" => Some(Self::Deleted),
            "ignored" => Some(Self::Ignored),
            _ => None,
        }
    }
}

/// Phase 3B Contract #1 request payload: `record_message_behavior`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordMessageBehaviorRequest {
    pub message_id: String,
    pub action: MessageBehaviorAction,
}

/// Phase 3B Contract #1 response payload: `record_message_behavior`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordMessageBehaviorResponseDto {
    pub recorded: bool,
}

/// Phase 3B Contract #2 request payload: `get_analysis_stats`.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct GetAnalysisStatsRequest {
    #[serde(default)]
    pub window_days: Option<u32>,
}

/// Phase 3B Contract #2 response payload: `get_analysis_stats`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisStatsDto {
    pub window_days: u32,
    pub total_analyzed: u64,
    pub l0_rule_hits: u64,
    pub l1_decision_calls: u64,
    pub l2_llm_calls: u64,
    pub user_marks: u64,
    pub corrected_count: u64,
    pub l0_hit_rate: f64,
    pub estimated_tokens_saved: u64,
    pub total_prompt_tokens: u64,
    pub total_completion_tokens: u64,
    pub avg_latency_ms: f64,
}

/// Phase 3B Contract #3 request payload: `list_distillation_runs`.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct ListDistillationRunsRequest {
    #[serde(default)]
    pub limit: Option<u32>,
}

/// Phase 3B Contract #3/#4 summary item for a distillation execution.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DistillationRunSummaryDto {
    pub id: String,
    pub tier: DistillationTier,
    pub status: DistillationStatus,
    pub records_analyzed: u64,
    pub rules_created: u32,
    pub rules_disabled: u32,
    pub proposals_queued: u32,
    pub rollback_available: bool,
    pub rolled_back_at: Option<String>,
    pub summary: String,
    pub created_at: String,
}

/// Phase 3B Contract #3 active versioned user preference prompt DTO.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserProfilePromptDto {
    pub id: String,
    pub version: u32,
    pub prompt_text: String,
    pub token_count: u32,
    pub source_run_id: Option<String>,
    pub created_at: String,
}

/// Phase 3B Contract #3 response payload: `list_distillation_runs`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListDistillationRunsResponseDto {
    pub runs: Vec<DistillationRunSummaryDto>,
    pub active_profile: Option<UserProfilePromptDto>,
}

/// Phase 3B Contract #4 request payload: `run_distillation`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunDistillationRequest {
    pub tier: DistillationTier,
    #[serde(default)]
    pub locale: Option<String>,
}

/// Phase 3B Contract #5 request payload: `rollback_distillation_run`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RollbackDistillationRunRequest {
    pub run_id: String,
}

/// Phase 3B Contract #5 response payload: `rollback_distillation_run`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RollbackDistillationRunResponseDto {
    pub rolled_back: bool,
    pub restored_rules_count: u32,
    pub restored_profile_version: Option<u32>,
}

/// Cleanup candidate selection scope for `plan_cleanup`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CleanupScope {
    Trash,
    Category,
    SelectedMessages,
}

/// Cleanup execution action for `plan_cleanup` and `execute_cleanup`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CleanupAction {
    Archive,
    Trash,
    Expunge,
}

impl CleanupAction {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Archive => "archive",
            Self::Trash => "trash",
            Self::Expunge => "expunge",
        }
    }

    pub fn from_db(value: &str) -> Option<Self> {
        match value {
            "archive" => Some(Self::Archive),
            "trash" => Some(Self::Trash),
            "expunge" => Some(Self::Expunge),
            _ => None,
        }
    }
}

/// Phase 4A Contract #6 request payload: `plan_cleanup`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanCleanupRequest {
    pub scope: CleanupScope,
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub category_id: Option<String>,
    #[serde(default)]
    pub message_ids: Option<Vec<String>>,
    #[serde(default)]
    pub older_than_days: Option<u32>,
    #[serde(default)]
    pub sender_email: Option<String>,
    #[serde(default)]
    pub unread_only: Option<bool>,
    #[serde(default)]
    pub read_only: Option<bool>,
    pub action: CleanupAction,
}

/// Top-sender distribution entry inside [`CleanupPlanDto`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupSenderCountDto {
    pub sender_email: String,
    pub count: u32,
}

/// Phase 4A Contract #6 response payload: `plan_cleanup`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupPlanDto {
    pub plan_id: String,
    pub action: CleanupAction,
    pub candidate_count: u32,
    pub eligible_count: u32,
    pub excluded_starred_count: u32,
    pub excluded_whitelist_count: u32,
    pub eligible_message_ids: Vec<String>,
    pub top_senders: Vec<CleanupSenderCountDto>,
    pub requires_approval_queue: bool,
    pub warning: Option<String>,
}

/// Execution outcome status returned by `execute_cleanup`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CleanupExecutionStatus {
    Completed,
    QueuedForReview,
    Partial,
}

/// Per-message error detail returned by `execute_cleanup`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupMessageErrorDto {
    pub message_id: String,
    pub message: String,
}

/// Phase 4A Contract #7 request payload: `execute_cleanup`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecuteCleanupRequest {
    pub action: CleanupAction,
    pub message_ids: Vec<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub urgent_interactive: Option<bool>,
}

/// Phase 4A Contract #7 response payload: `execute_cleanup`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecuteCleanupResponseDto {
    pub status: CleanupExecutionStatus,
    pub affected_count: u32,
    pub queued_proposal_id: Option<String>,
    pub scheduled_window: Option<String>,
    pub audit_id: String,
    pub errors: Vec<CleanupMessageErrorDto>,
}

/// Per-proposal status returned by `resolve_approval_batch`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BatchApprovalResultStatus {
    Approved,
    Rejected,
    Executed,
    Failed,
}

/// Per-proposal outcome item inside [`ResolveApprovalBatchResponseDto`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchApprovalItemResultDto {
    pub proposal_id: String,
    pub status: BatchApprovalResultStatus,
    pub os_auth_verified: bool,
    pub message: String,
}

/// Phase 4A Contract #8 request payload: `resolve_approval_batch`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolveApprovalBatchRequest {
    pub decisions: Vec<ApprovalDecisionDto>,
}

/// Phase 4A Contract #8 response payload: `resolve_approval_batch`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolveApprovalBatchResponseDto {
    pub results: Vec<BatchApprovalItemResultDto>,
}

/// Outcome status returned by `unsubscribe_sender`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UnsubscribeStatus {
    Unsubscribed,
    MailtoRequired,
    Unsupported,
    Failed,
}

/// Method resolved by `unsubscribe_sender`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UnsubscribeMethod {
    Rfc8058OneClick,
    Mailto,
    None,
}

/// Phase 4A Contract #9 request payload: `unsubscribe_sender`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnsubscribeSenderRequest {
    pub message_id: String,
}

/// Phase 4A Contract #9 response payload: `unsubscribe_sender`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnsubscribeSenderResponseDto {
    pub status: UnsubscribeStatus,
    pub method: UnsubscribeMethod,
    pub target: Option<String>,
    pub message: String,
}

/// Whitelist rule match strategy protecting VIP senders/domains from cleanup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WhitelistMatchType {
    Sender,
    Domain,
    Vip,
}

impl WhitelistMatchType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sender => "sender",
            Self::Domain => "domain",
            Self::Vip => "vip",
        }
    }

    pub fn from_db(value: &str) -> Option<Self> {
        match value {
            "sender" => Some(Self::Sender),
            "domain" => Some(Self::Domain),
            "vip" => Some(Self::Vip),
            _ => None,
        }
    }
}

/// Persisted whitelist entry record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WhitelistEntryDto {
    pub id: String,
    pub match_type: WhitelistMatchType,
    pub match_value: String,
    pub note: String,
    pub created_at: i64,
}

/// Insert payload for adding a protected whitelist entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewWhitelistEntry {
    pub id: String,
    pub match_type: WhitelistMatchType,
    pub match_value: String,
    pub note: String,
    pub created_at: i64,
}

/// Remote mailbox mutation kind queued in `mutation_queue`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MutationAction {
    Archive,
    Trash,
    Restore,
    Expunge,
    MarkRead,
    MarkUnread,
}

impl MutationAction {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Archive => "archive",
            Self::Trash => "trash",
            Self::Restore => "restore",
            Self::Expunge => "expunge",
            Self::MarkRead => "mark_read",
            Self::MarkUnread => "mark_unread",
        }
    }

    pub fn from_db(value: &str) -> Option<Self> {
        match value {
            "archive" => Some(Self::Archive),
            "trash" => Some(Self::Trash),
            "restore" => Some(Self::Restore),
            "expunge" => Some(Self::Expunge),
            "mark_read" => Some(Self::MarkRead),
            "mark_unread" => Some(Self::MarkUnread),
            _ => None,
        }
    }
}

/// Lifecycle state of an outbox row in `mutation_queue`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MutationStatus {
    Pending,
    InFlight,
    Completed,
    DeadLetter,
}

impl MutationStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::InFlight => "in_flight",
            Self::Completed => "completed",
            Self::DeadLetter => "dead_letter",
        }
    }

    pub fn from_db(value: &str) -> Option<Self> {
        match value {
            "pending" => Some(Self::Pending),
            "in_flight" => Some(Self::InFlight),
            "completed" => Some(Self::Completed),
            "dead_letter" => Some(Self::DeadLetter),
            _ => None,
        }
    }
}

fn default_source_folder() -> String {
    "INBOX".to_owned()
}

/// Persistent outbox job loaded from `mutation_queue`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MutationQueueItem {
    pub id: String,
    pub idempotency_key: String,
    pub account_id: String,
    #[serde(default = "default_source_folder")]
    pub source_folder: String,
    #[serde(default)]
    pub target_folder: Option<String>,
    pub action: MutationAction,
    pub message_ids: Vec<String>,
    pub remote_uids: Vec<u32>,
    pub status: MutationStatus,
    pub retry_count: u32,
    pub max_retries: u32,
    pub next_attempt_at: i64,
    pub last_error: Option<String>,
    pub audit_id: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub completed_at: Option<i64>,
}

/// Persisted message headers needed for RFC 8058 unsubscribe execution.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageUnsubscribeInfo {
    pub message_id: String,
    pub account_id: String,
    pub from_email: String,
    pub list_unsubscribe: Option<String>,
    pub list_unsub_post: Option<String>,
}
