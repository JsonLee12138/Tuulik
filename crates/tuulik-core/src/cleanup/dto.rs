//! Cleanup planning/execution, batched approval, remote outbox mutations,
//! whitelist, and RFC 8058 unsubscribe DTO contracts.

use serde::{Deserialize, Serialize};

use crate::dto::ApprovalDecisionDto;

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

/// Request payload for `plan_cleanup`.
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

/// Response payload for `plan_cleanup`.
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

/// Request payload for `execute_cleanup`.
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

/// Response payload for `execute_cleanup`.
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

/// Request payload for `resolve_approval_batch`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolveApprovalBatchRequest {
    pub decisions: Vec<ApprovalDecisionDto>,
}

/// Response payload for `resolve_approval_batch`.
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

/// Request payload for `unsubscribe_sender`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnsubscribeSenderRequest {
    pub message_id: String,
}

/// Response payload for `unsubscribe_sender`.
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
