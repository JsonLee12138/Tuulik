//! Versioned cross-platform DTO contract shared by Tauri IPC and future
//! Flutter FFI/RPC bindings.
//!
//! All externally serialized payloads enforce `camelCase` field names in
//! strict alignment with `docs/ARCHITECTURE_DECISIONS.md` (Day-1 Contract).

use std::fmt;

use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::domain::{
    ApprovalKind, ApprovalSource, ApprovalStatus, AuthMode, CredentialKind,
    DistillationStatus, DistillationTier, ProviderRegion, RuleMatchType,
    RuleSource, SyncStatus, TriageSource, Urgency,
};

/// Monotonic schema version for cross-platform DTO compatibility checks.
pub const DTO_SCHEMA_VERSION: u32 = 1;

/// Day-1 Contract #1: `get_daemon_status`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DaemonStatusDto {
    pub connected: bool,
    pub daemon_version: String,
    pub rss_bytes: u64,
    pub active_accounts: u32,
    pub next_distillation_at: Option<String>,
    pub pending_approval_count: u32,
}

/// Phase 2B Autostart Contract: `get_autostart_status` /
/// `set_autostart_enabled` response.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutostartStatusDto {
    pub enabled: bool,
    pub supported: bool,
    pub platform: String,
    pub method: String,
    pub target: String,
    pub requires_approval: bool,
}

/// Phase 2B Autostart Contract: `set_autostart_enabled` request payload.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetAutostartEnabledRequest {
    pub enabled: bool,
}

/// Phase 2B System Tray multi-account sync status summary.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraySyncSummaryDto {
    pub total_accounts: u32,
    pub idling_accounts: u32,
    pub syncing_accounts: u32,
    pub reconnecting_accounts: u32,
    pub suspended_accounts: u32,
    pub auth_expired_accounts: u32,
    pub last_sync_at: Option<String>,
    pub status_line: String,
    pub tooltip: String,
}

/// Phase 2 Contract #1: `detect_mail_provider`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderDetectionDto {
    pub provider_id: String,
    pub display_name: String,
    pub region: ProviderRegion,
    pub imap_host: String,
    pub imap_port: u16,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub recommended_auth: AuthMode,
    #[serde(default)]
    pub supported_auth_modes: Vec<AuthMode>,
    #[serde(default)]
    pub oauth_supported: bool,
    #[serde(default)]
    pub auth_help_url: Option<String>,
    pub requires_rfc2971_id: bool,
    pub max_concurrent_connections: u8,
    pub setup_hint: String,
}

/// Day-1 Contract #2: `list_accounts` element.
///
/// Strictly excludes credentials, passwords, and OAuth tokens.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountSummaryDto {
    pub id: String,
    pub email: String,
    pub display_name: String,
    pub provider_id: String,
    pub sync_status: SyncStatus,
    pub unread_count: u32,
    pub last_sync_at: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
}

/// Day-1 Contract #3: `list_categories` element.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategorySummaryDto {
    pub id: String,
    pub name: String,
    pub default_urgency: Urgency,
    pub unread_count: u32,
    pub total_count: u32,
    pub color_token: String,
}

/// Day-1 Contract #4: `list_pending_approvals` element.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalProposalSummaryDto {
    pub id: String,
    pub kind: ApprovalKind,
    pub title: String,
    pub affected_count: u32,
    pub source: ApprovalSource,
    pub created_at: String,
    pub scheduled_window: Option<String>,
}

/// Day-1 Contract #5: `get_ai_routing_status`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiRoutingStatusDto {
    pub decision_provider: String,
    pub generative_provider: String,
    pub l0_hit_rate_30d: f64,
    pub ai_calls_30d: u64,
}

/// Day-2 Credentials Contract: sanitized credential summary returned by
/// `list_credentials` and `save_credential`.
///
/// Never contains plaintext passwords, tokens, or API keys.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CredentialSummaryDto {
    pub id: String,
    pub label: String,
    pub kind: CredentialKind,
    pub account_or_provider: String,
    pub updated_at: String,
    pub configured: bool,
}

/// Day-2 Credentials Contract: request payload for `save_credential`.
///
/// Plaintext `secret` is zeroized on drop and strictly redacted in
/// [`fmt::Debug`].
#[derive(
    Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop,
)]
#[serde(rename_all = "camelCase")]
pub struct SaveCredentialRequest {
    #[zeroize(skip)]
    pub id: String,
    #[zeroize(skip)]
    pub label: String,
    #[zeroize(skip)]
    pub kind: CredentialKind,
    #[zeroize(skip)]
    pub account_or_provider: String,
    pub secret: String,
}

impl fmt::Debug for SaveCredentialRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SaveCredentialRequest")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("kind", &self.kind)
            .field("account_or_provider", &self.account_or_provider)
            .field("secret", &"[REDACTED]")
            .finish()
    }
}

/// Day-2 Credentials Contract: request payload for `delete_credential`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteCredentialRequest {
    pub id: String,
}

/// Day-2 Credentials Contract: response payload for `delete_credential`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteCredentialResponse {
    pub deleted: bool,
}

/// Attachment metadata included in [`MessageDetailDto`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageAttachmentDto {
    pub id: String,
    pub filename: String,
    pub mime_type: String,
    pub size_bytes: u64,
}

/// Phase 2 Contract #4 element: `list_messages`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageSummaryDto {
    pub id: String,
    pub account_id: String,
    pub thread_id: String,
    pub from_name: Option<String>,
    pub from_email: String,
    pub subject: String,
    pub snippet: String,
    pub category_id: String,
    pub urgency: Urgency,
    pub is_read: bool,
    pub is_starred: bool,
    pub folder_role: String,
    pub has_attachments: bool,
    pub received_at: i64,
}

/// Phase 2 Contract #4 response: `list_messages`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageListResponseDto {
    pub items: Vec<MessageSummaryDto>,
    pub total: u64,
    pub has_more: bool,
}

/// Phase 2 Contract #4 request payload: `list_messages`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListMessagesRequest {
    pub account_id: Option<String>,
    pub category_id: Option<String>,
    #[serde(default)]
    pub folder_role: Option<String>,
    pub unread_only: Option<bool>,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

/// Phase 2 Contract #5 request payload: `search_messages`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchMessagesRequest {
    pub query: String,
    pub account_id: Option<String>,
    pub category_id: Option<String>,
    pub limit: Option<u32>,
}

/// Phase 2 Contract #5 element: message search hit returned from FTS5
/// (`trigram`) / short-query fallback search.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageSearchHitDto {
    pub id: String,
    pub account_id: String,
    pub thread_id: String,
    pub from_name: Option<String>,
    pub from_email: String,
    pub subject: String,
    pub snippet: String,
    pub matched_snippet: String,
    pub category_id: String,
    pub urgency: Urgency,
    pub is_read: bool,
    pub is_starred: bool,
    pub has_attachments: bool,
    pub received_at: i64,
    pub score: f64,
}

/// Phase 2 Contract #6 request payload: `get_message_detail`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetMessageDetailRequest {
    pub message_id: String,
}

/// Phase 2 Contract #6 response: `get_message_detail`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageDetailDto {
    pub id: String,
    pub account_id: String,
    pub thread_id: String,
    pub from_name: Option<String>,
    pub from_email: String,
    pub to_emails: Vec<String>,
    pub cc_emails: Vec<String>,
    pub subject: String,
    pub category_id: String,
    pub urgency: Urgency,
    pub is_read: bool,
    pub is_starred: bool,
    pub folder_role: String,
    pub received_at: i64,
    pub body_text: String,
    pub sanitized_html_url: String,
    pub has_remote_images: bool,
    pub remote_image_count: usize,
    pub attachments: Vec<MessageAttachmentDto>,
}

/// Phase 2 Contract #7 request payload: `mark_message_read`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkMessageReadRequest {
    pub message_id: String,
    pub is_read: bool,
}

/// Phase 2 Contract #7 response: `mark_message_read`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkMessageReadResponseDto {
    pub updated: bool,
}

/// Phase 2 Contract #1 request payload: `detect_mail_provider`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectMailProviderRequest {
    pub email: String,
}

/// Phase 2 Contract #2 request payload: `create_account`.
///
/// Plaintext `secret` is zeroized on drop and strictly redacted in
/// [`fmt::Debug`].
#[derive(
    Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop,
)]
#[serde(rename_all = "camelCase")]
pub struct CreateAccountRequest {
    #[zeroize(skip)]
    pub email: String,
    #[zeroize(skip)]
    pub display_name: String,
    #[zeroize(skip)]
    pub provider_id: Option<String>,
    #[zeroize(skip)]
    pub auth_mode: AuthMode,
    #[zeroize(skip)]
    pub imap_host: Option<String>,
    #[zeroize(skip)]
    pub imap_port: Option<u16>,
    #[zeroize(skip)]
    pub smtp_host: Option<String>,
    #[zeroize(skip)]
    pub smtp_port: Option<u16>,
    pub secret: String,
}

impl fmt::Debug for CreateAccountRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreateAccountRequest")
            .field("email", &self.email)
            .field("display_name", &self.display_name)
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

/// Phase 2 Contract #3 request payload: `trigger_account_sync`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerAccountSyncRequest {
    pub account_id: Option<String>,
}

/// Per-account error detail inside [`TriggerSyncResponseDto`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountSyncErrorDto {
    pub account_id: String,
    pub message: String,
}

/// Phase 2 Contract #3 response: `trigger_account_sync`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerSyncResponseDto {
    pub synced_accounts: u32,
    pub fetched_messages: u32,
    pub errors: Vec<AccountSyncErrorDto>,
}

/// Internal IPC request for rendering sanitized email HTML via `tuulik-mail://`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderMessageHtmlRequest {
    pub message_id: String,
    pub allow_remote_images: bool,
}

/// Internal IPC response for rendering sanitized email HTML via `tuulik-mail://`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderedMessageHtmlDto {
    pub message_id: String,
    pub html: String,
    pub has_remote_images: bool,
    pub remote_image_count: usize,
}

/// Rich message upsert payload used by sync ingestion and Phase 2 tests.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewMessageRecord {
    pub id: String,
    pub account_id: String,
    pub remote_uid: i64,
    pub thread_id: String,
    pub from_name: Option<String>,
    pub from_email: String,
    pub from_domain: String,
    pub to_emails: Vec<String>,
    pub cc_emails: Vec<String>,
    pub subject: String,
    pub snippet: String,
    pub body_text: String,
    pub body_html: Option<String>,
    pub attachments: Vec<MessageAttachmentDto>,
    #[serde(default)]
    pub list_id: Option<String>,
    #[serde(default)]
    pub list_unsubscribe: Option<String>,
    #[serde(default)]
    pub list_unsub_post: Option<String>,
    pub category_id: String,
    pub urgency: Urgency,
    pub triage_source: TriageSource,
    pub is_read: bool,
    pub is_starred: bool,
    pub received_at: i64,
}

/// Operator review decision for a queued approval proposal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalDecisionDto {
    pub proposal_id: String,
    pub approved: bool,
    #[serde(default)]
    pub reviewer_note: Option<String>,
}

/// Result of resolving an approval proposal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalResolutionDto {
    pub proposal_id: String,
    pub status: ApprovalStatus,
    pub os_auth_verified: bool,
}

/// Insert payload for creating an account record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewAccount {
    pub id: String,
    pub email: String,
    pub display_name: String,
    pub provider_id: String,
    pub auth_mode: AuthMode,
    pub credential_ref: String,
    pub imap_host: String,
    pub imap_port: u16,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub sync_status: SyncStatus,
    pub last_sync_at: Option<String>,
    pub created_at: i64,
}

/// Insert payload for creating a category record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewCategory {
    pub id: String,
    pub name: String,
    pub description_prompt: String,
    pub default_urgency: Urgency,
    pub color_token: String,
    pub is_builtin: bool,
    pub sort_order: i32,
}

/// Insert payload for storing an indexed message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewMessage {
    pub id: String,
    pub account_id: String,
    pub remote_uid: i64,
    pub thread_id: String,
    pub from_name: Option<String>,
    pub from_email: String,
    pub from_domain: String,
    pub subject: String,
    pub snippet: String,
    pub body_text: String,
    pub category_id: String,
    pub urgency: Urgency,
    pub triage_source: TriageSource,
    pub is_read: bool,
    pub is_starred: bool,
    pub received_at: i64,
}

/// Insert payload for an L0 deterministic rule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewRule {
    pub id: String,
    pub match_type: RuleMatchType,
    pub match_value: String,
    pub account_scope: Option<String>,
    pub target_category_id: String,
    pub urgency_override: Option<Urgency>,
    pub source: RuleSource,
    pub pinned: bool,
    pub priority: i32,
    pub created_at: i64,
}

/// Insert payload for `analysis_records` ledger.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewAnalysisRecord {
    pub id: String,
    pub message_id: String,
    pub account_id: String,
    pub from_email: String,
    pub from_domain: String,
    pub subject_fingerprint: String,
    pub source: TriageSource,
    pub predicted_category: String,
    pub predicted_urgency: Urgency,
    pub confidence: f64,
    pub latency_ms: u32,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub created_at: i64,
}

/// Insert payload for `correction_memory`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewCorrectionMemory {
    pub id: String,
    pub from_email: Option<String>,
    pub from_domain: String,
    pub subject_fingerprint: String,
    pub user_reason: String,
    pub target_category_id: String,
    pub target_urgency: Option<Urgency>,
    pub created_at: i64,
}

/// Insert payload for `user_profile_prompts`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewUserProfilePrompt {
    pub prompt_text: String,
    pub distill_run_id: Option<String>,
    pub is_active: bool,
    pub created_at: i64,
}

/// Insert payload for `distillation_runs`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewDistillationRun {
    pub id: String,
    pub tier: DistillationTier,
    pub window_start: i64,
    pub window_end: i64,
    pub status: DistillationStatus,
    pub stats_json: String,
    pub started_at: i64,
    pub finished_at: Option<i64>,
}

/// Insert payload for `approval_queue`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewApprovalProposal {
    pub id: String,
    pub kind: ApprovalKind,
    pub title: String,
    pub affected_count: u32,
    pub source: ApprovalSource,
    pub payload_json: String,
    pub urgent_interactive: bool,
    pub created_at: String,
    pub scheduled_window: Option<String>,
}

/// Insert payload for `audit_logs`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewAuditLog {
    pub id: String,
    pub actor: String,
    pub action: String,
    pub affected_count: u32,
    pub os_auth_verified: bool,
    pub detail_json: String,
    pub created_at: i64,
}
