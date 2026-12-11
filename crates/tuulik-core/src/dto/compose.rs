//! Compose mail, draft persistence, and attachment download DTO contracts.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Attachment payload carried inside compose drafts and outbound send requests.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeAttachmentDto {
    pub id: String,
    pub filename: String,
    pub mime_type: String,
    pub size_bytes: u64,
    pub data_base64: String,
}

impl fmt::Debug for ComposeAttachmentDto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ComposeAttachmentDto")
            .field("id", &self.id)
            .field("filename", &self.filename)
            .field("mime_type", &self.mime_type)
            .field("size_bytes", &self.size_bytes)
            .field("data_base64_len", &self.data_base64.len())
            .finish()
    }
}

/// Persisted compose draft record returned by `list_compose_drafts` and
/// `save_compose_draft`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeDraftDto {
    pub id: String,
    pub account_id: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub subject: String,
    pub body_html: String,
    pub body_text: String,
    pub attachments: Vec<ComposeAttachmentDto>,
    #[serde(with = "crate::dto::rfc3339_unix_secs")]
    pub updated_at: i64,
    #[serde(with = "crate::dto::rfc3339_unix_secs")]
    pub created_at: i64,
}

/// Request payload for `save_compose_draft`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveComposeDraftRequest {
    #[serde(default)]
    pub id: Option<String>,
    pub account_id: String,
    #[serde(default)]
    pub to: Vec<String>,
    #[serde(default)]
    pub cc: Vec<String>,
    #[serde(default)]
    pub bcc: Vec<String>,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub body_html: String,
    #[serde(default)]
    pub body_text: String,
    #[serde(default)]
    pub attachments: Vec<ComposeAttachmentDto>,
}

/// Request payload for `delete_compose_draft`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteComposeDraftRequest {
    pub draft_id: String,
}

/// Response payload for `delete_compose_draft`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteComposeDraftResponseDto {
    pub deleted: bool,
}

/// Request payload for `send_mail` (rich HTML + plaintext + attachments).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendMailRequest {
    pub account_id: String,
    #[serde(default)]
    pub to: Vec<String>,
    #[serde(default)]
    pub cc: Vec<String>,
    #[serde(default)]
    pub bcc: Vec<String>,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub body_html: String,
    #[serde(default)]
    pub body_text: String,
    #[serde(default)]
    pub attachments: Vec<ComposeAttachmentDto>,
    #[serde(default)]
    pub draft_id: Option<String>,
}

/// Response payload for `send_mail`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendMailResponseDto {
    pub sent: bool,
    pub rfc_message_id: String,
    pub smtp_response: String,
    #[serde(default)]
    pub deleted_draft_id: Option<String>,
}

/// Request payload for `download_message_attachment`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadAttachmentRequest {
    pub message_id: String,
    pub attachment_id: String,
}

/// Response payload for `download_message_attachment`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadAttachmentResponseDto {
    pub filename: String,
    pub mime_type: String,
    pub size_bytes: u64,
    pub data_base64: String,
    #[serde(default)]
    pub saved_path: Option<String>,
}

impl fmt::Debug for DownloadAttachmentResponseDto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DownloadAttachmentResponseDto")
            .field("filename", &self.filename)
            .field("mime_type", &self.mime_type)
            .field("size_bytes", &self.size_bytes)
            .field("data_base64_len", &self.data_base64.len())
            .field("saved_path", &self.saved_path)
            .finish()
    }
}
