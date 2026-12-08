//! Polish Sprint cross-platform DTO contracts (`JSO-412` / ADR-004).
//!
//! Covers system folder counts, Gmail-style message folder/star mutations,
//! pre-save IMAP connection verification, `OAuth2` PKCE loopback login, and
//! full account deletion. All external payloads enforce `camelCase` JSON and
//! redact secret material from [`fmt::Debug`] with `zeroize` cleanup on drop.

use std::{collections::BTreeMap, fmt};

use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::domain::AuthMode;

/// Polish Sprint Contract #1 request payload: `get_folder_counts`.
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

/// Polish Sprint Contract #1 response payload: `get_folder_counts`.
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

/// Polish Sprint Contract #2 request payload: `set_message_starred`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetMessageStarredRequest {
    pub message_ids: Vec<String>,
    pub is_starred: bool,
}

/// Polish Sprint Contract #2 response payload: `set_message_starred`.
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

/// Polish Sprint Contract #3 request payload: `restore_messages`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreMessagesRequest {
    pub message_ids: Vec<String>,
    #[serde(default)]
    pub target_folder: Option<String>,
}

/// Polish Sprint Contract #4 request payload: `report_spam`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportSpamRequest {
    pub message_ids: Vec<String>,
}

/// Polish Sprint Contract #5 request payload: `mark_not_spam`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkNotSpamRequest {
    pub message_ids: Vec<String>,
}

/// Polish Sprint Contract #6 request payload: `test_account_connection`.
///
/// Plaintext `secret` is zeroized on drop and strictly redacted in
/// [`fmt::Debug`].
#[derive(
    Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop,
)]
#[serde(rename_all = "camelCase")]
pub struct TestAccountConnectionRequest {
    #[zeroize(skip)]
    pub email: String,
    #[serde(default)]
    #[zeroize(skip)]
    pub provider_id: Option<String>,
    #[zeroize(skip)]
    pub auth_mode: AuthMode,
    #[serde(default)]
    #[zeroize(skip)]
    pub imap_host: Option<String>,
    #[serde(default)]
    #[zeroize(skip)]
    pub imap_port: Option<u16>,
    #[serde(default)]
    #[zeroize(skip)]
    pub smtp_host: Option<String>,
    #[serde(default)]
    #[zeroize(skip)]
    pub smtp_port: Option<u16>,
    pub secret: String,
}

impl fmt::Debug for TestAccountConnectionRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestAccountConnectionRequest")
            .field("email", &self.email)
            .field("provider_id", &self.provider_id)
            .field("auth_mode", &self.auth_mode)
            .field("imap_host", &self.imap_host)
            .field("imap_port", &self.imap_port)
            .field("smtp_host", &self.smtp_host)
            .field("smtp_port", &self.smtp_port)
            .field("secret", &"[REDACTED]")
            .finish()
    }
}

/// Polish Sprint Contract #6 response payload: `test_account_connection`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestAccountConnectionResponseDto {
    pub ok: bool,
    pub imap_latency_ms: Option<u64>,
    pub detected_capabilities: Vec<String>,
    pub message: String,
}

/// Outcome status returned by `start_oauth_login`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OAuthLoginStatus {
    Authorized,
    ClientIdRequired,
    Cancelled,
    Failed,
}

/// Polish Sprint Contract #7 request payload: `start_oauth_login`.
///
/// Optional `client_secret_override` is zeroized on drop and redacted in
/// [`fmt::Debug`].
#[derive(
    Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop,
)]
#[serde(rename_all = "camelCase")]
pub struct StartOAuthLoginRequest {
    #[zeroize(skip)]
    pub provider_id: String,
    #[serde(default)]
    #[zeroize(skip)]
    pub email_hint: Option<String>,
    #[serde(default)]
    #[zeroize(skip)]
    pub client_id_override: Option<String>,
    #[serde(default)]
    pub client_secret_override: Option<String>,
    #[serde(default)]
    #[zeroize(skip)]
    pub session_id: Option<String>,
}

impl fmt::Debug for StartOAuthLoginRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StartOAuthLoginRequest")
            .field("provider_id", &self.provider_id)
            .field("email_hint", &self.email_hint)
            .field("client_id_override", &self.client_id_override)
            .field(
                "client_secret_override",
                &self.client_secret_override.as_ref().map(|_| "[REDACTED]"),
            )
            .field("session_id", &self.session_id)
            .finish()
    }
}

/// Request payload for `cancel_oauth_login`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelOAuthLoginRequest {
    pub session_id: String,
}

/// Response payload for `cancel_oauth_login`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelOAuthLoginResponseDto {
    pub cancelled: bool,
}

/// Polish Sprint Contract #7 response payload: `start_oauth_login`.
///
/// `token_payload_json` is zeroized on drop and strictly redacted in
/// [`fmt::Debug`].
#[derive(
    Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop,
)]
#[serde(rename_all = "camelCase")]
pub struct StartOAuthLoginResponseDto {
    #[zeroize(skip)]
    pub status: OAuthLoginStatus,
    #[zeroize(skip)]
    pub email: Option<String>,
    #[zeroize(skip)]
    pub access_token_expires_at: Option<String>,
    pub token_payload_json: Option<String>,
    #[zeroize(skip)]
    pub message: String,
}

impl fmt::Debug for StartOAuthLoginResponseDto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StartOAuthLoginResponseDto")
            .field("status", &self.status)
            .field("email", &self.email)
            .field("access_token_expires_at", &self.access_token_expires_at)
            .field(
                "token_payload_json",
                &self.token_payload_json.as_ref().map(|_| "[REDACTED]"),
            )
            .field("message", &self.message)
            .finish()
    }
}

/// Polish Sprint Contract #8 request payload: `delete_account`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteAccountRequest {
    pub account_id: String,
}

/// Polish Sprint Contract #8 response payload: `delete_account`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteAccountResponseDto {
    pub deleted: bool,
}

/// Request payload for `reauthorize_account`: replaces encrypted credential
/// secret (and optional server overrides) while resetting `AuthExpired` state.
#[derive(
    Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop,
)]
#[serde(rename_all = "camelCase")]
pub struct ReauthorizeAccountRequest {
    #[zeroize(skip)]
    pub account_id: String,
    #[serde(default)]
    #[zeroize(skip)]
    pub auth_mode: Option<AuthMode>,
    pub secret: String,
    #[serde(default)]
    #[zeroize(skip)]
    pub imap_host: Option<String>,
    #[serde(default)]
    #[zeroize(skip)]
    pub imap_port: Option<u16>,
    #[serde(default)]
    #[zeroize(skip)]
    pub smtp_host: Option<String>,
    #[serde(default)]
    #[zeroize(skip)]
    pub smtp_port: Option<u16>,
}

impl fmt::Debug for ReauthorizeAccountRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReauthorizeAccountRequest")
            .field("account_id", &self.account_id)
            .field("auth_mode", &self.auth_mode)
            .field("secret", &"[REDACTED]")
            .field("imap_host", &self.imap_host)
            .field("imap_port", &self.imap_port)
            .field("smtp_host", &self.smtp_host)
            .field("smtp_port", &self.smtp_port)
            .finish()
    }
}

/// Request payload for `update_account`: edits display name, auth mode,
/// server endpoints, and optionally rotates encrypted credential secret.
#[derive(
    Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop,
)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAccountRequest {
    #[zeroize(skip)]
    pub account_id: String,
    #[serde(default)]
    #[zeroize(skip)]
    pub display_name: Option<String>,
    #[serde(default)]
    #[zeroize(skip)]
    pub auth_mode: Option<AuthMode>,
    #[serde(default)]
    pub secret: Option<String>,
    #[serde(default)]
    #[zeroize(skip)]
    pub imap_host: Option<String>,
    #[serde(default)]
    #[zeroize(skip)]
    pub imap_port: Option<u16>,
    #[serde(default)]
    #[zeroize(skip)]
    pub smtp_host: Option<String>,
    #[serde(default)]
    #[zeroize(skip)]
    pub smtp_port: Option<u16>,
}

impl fmt::Debug for UpdateAccountRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UpdateAccountRequest")
            .field("account_id", &self.account_id)
            .field("display_name", &self.display_name)
            .field("auth_mode", &self.auth_mode)
            .field("secret", &self.secret.as_ref().map(|_| "[REDACTED]"))
            .field("imap_host", &self.imap_host)
            .field("imap_port", &self.imap_port)
            .field("smtp_host", &self.smtp_host)
            .field("smtp_port", &self.smtp_port)
            .finish()
    }
}
