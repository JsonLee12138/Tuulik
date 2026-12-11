//! System folder counts and Gmail-style message folder/star/spam mutation DTO
//! contracts.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Request payload for `get_folder_counts`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetFolderCountsRequest {
    #[serde(default)]
    pub account_id: Option<String>,
}

/// Per-account system folder counts returned inside
/// [`FolderCountsDto::by_account`].
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct AccountFolderCountsDto {
    pub inbox_unread: u64,
    pub inbox_total: u64,
    #[serde(default)]
    pub starred_unread: u64,
    pub starred_total: u64,
    #[serde(default)]
    pub archive_unread: u64,
    pub archive_total: u64,
    #[serde(default)]
    pub spam_unread: u64,
    pub spam_total: u64,
    #[serde(default)]
    pub trash_unread: u64,
    pub trash_total: u64,
}

/// Response payload for `get_folder_counts`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderCountsDto {
    pub inbox_unread: u64,
    pub inbox_total: u64,
    #[serde(default)]
    pub starred_unread: u64,
    pub starred_total: u64,
    #[serde(default)]
    pub archive_unread: u64,
    pub archive_total: u64,
    #[serde(default)]
    pub spam_unread: u64,
    pub spam_total: u64,
    #[serde(default)]
    pub trash_unread: u64,
    pub trash_total: u64,
    #[serde(default)]
    pub by_account: BTreeMap<String, AccountFolderCountsDto>,
}

/// Request payload for `set_message_starred`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetMessageStarredRequest {
    pub message_ids: Vec<String>,
    pub is_starred: bool,
}

/// Response payload for `set_message_starred`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetMessageStarredResponseDto {
    pub updated_count: usize,
}

/// Batch outcome status for folder action commands (`restore_messages`,
/// `report_spam`, `mark_not_spam`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MessageBatchActionStatus {
    Completed,
    Partial,
}

/// Per-message error detail returned by folder action commands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchItemErrorDto {
    pub message_id: String,
    pub message: String,
}

/// Shared audited response payload for `restore_messages`, `report_spam`, and
/// `mark_not_spam`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageFolderActionResponseDto {
    pub status: MessageBatchActionStatus,
    pub affected_count: usize,
    pub audit_id: String,
    pub errors: Vec<BatchItemErrorDto>,
}

/// Request payload for `restore_messages`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreMessagesRequest {
    pub message_ids: Vec<String>,
    #[serde(default)]
    pub target_folder: Option<String>,
}

/// Request payload for `report_spam`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportSpamRequest {
    pub message_ids: Vec<String>,
}

/// Request payload for `mark_not_spam`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkNotSpamRequest {
    pub message_ids: Vec<String>,
}
