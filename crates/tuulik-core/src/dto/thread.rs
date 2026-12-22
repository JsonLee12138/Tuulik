//! Gmail-style conversation thread query DTO contracts.

use serde::{Deserialize, Serialize};

use crate::domain::Urgency;
use crate::dto::MessageAttachmentDto;

/// Message flow direction inside a conversation thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThreadMessageDirection {
    Inbound,
    Outbound,
}

/// Request payload for `get_thread_messages`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetThreadMessagesRequest {
    #[serde(default)]
    pub message_id: Option<String>,
    #[serde(default)]
    pub thread_id: Option<String>,
    #[serde(default)]
    pub include_trashed_or_spam: bool,
}

/// Single message item ordered chronologically inside a thread response.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadMessageItemDto {
    pub id: String,
    pub account_id: String,
    pub thread_id: String,
    pub direction: ThreadMessageDirection,
    pub from_name: Option<String>,
    pub from_email: String,
    pub to_emails: Vec<String>,
    pub cc_emails: Vec<String>,
    pub subject: String,
    pub snippet: String,
    pub category_id: String,
    pub urgency: Urgency,
    pub is_read: bool,
    pub is_starred: bool,
    pub folder_role: String,
    #[serde(with = "crate::dto::rfc3339_unix_secs")]
    pub received_at: i64,
    pub body_text: String,
    pub body_text_main: String,
    #[serde(default)]
    pub body_text_quoted: Option<String>,
    pub sanitized_html_url: String,
    pub has_remote_images: bool,
    pub remote_image_count: usize,
    pub attachments: Vec<MessageAttachmentDto>,
    #[serde(default)]
    pub has_otp: bool,
    #[serde(default)]
    pub body_truncated: bool,
    #[serde(default)]
    pub cached_translation_langs: Vec<String>,
}

/// Response payload for `get_thread_messages`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadMessagesResponseDto {
    pub thread_id: String,
    pub account_id: String,
    pub subject: String,
    pub message_count: usize,
    pub participant_count: usize,
    #[serde(with = "crate::dto::rfc3339_unix_secs")]
    pub oldest_received_at: i64,
    pub messages: Vec<ThreadMessageItemDto>,
}
