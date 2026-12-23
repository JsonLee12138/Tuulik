//! Versioned cross-platform DTO contract shared by Tauri IPC and future
//! Flutter FFI/RPC bindings.
//!
//! All externally serialized payloads enforce `camelCase` field names in
//! strict alignment with `docs/ARCHITECTURE_DECISIONS.md`.

pub mod account;
pub mod ai;
pub mod assistant;
pub mod compose;
pub mod mail;
pub mod thread;
pub mod translation;

pub use self::account::{
    CancelOAuthLoginRequest, CancelOAuthLoginResponseDto, DeleteAccountRequest,
    DeleteAccountResponseDto, OAuthLoginStatus, ReauthorizeAccountRequest,
    StartOAuthLoginRequest, StartOAuthLoginResponseDto,
    TestAccountConnectionRequest, TestAccountConnectionResponseDto,
    UpdateAccountRequest,
};
pub use self::ai::{
    AiAuthStatus, AiEngineConfigDto, AiModelOptionDto, AiRoutingStatusDto,
    AiSlotKind, CancelLayaDownloadResponseDto,
    CancelLocalLlmDownloadResponseDto, CliPreset,
    DEFAULT_AI_CONFIDENCE_THRESHOLD, DEFAULT_GENERATIVE_ENDPOINT,
    DEFAULT_GENERATIVE_MODEL, DEFAULT_LAYA_ENDPOINT, DEFAULT_LAYA_MODEL,
    DEFAULT_LOCAL_LLM_ENDPOINT, DEFAULT_LOCAL_LLM_MODEL, DecisionSlotConfigDto,
    DecisionSlotProvider, DeleteLayaModelResponseDto, DeleteLocalLlmRequest,
    DeleteLocalLlmResponseDto, DetectLocalAiToolsResponseDto,
    DetectedLocalToolDto, DownloadLayaModelRequest,
    DownloadLayaModelResponseDto, DownloadLocalLlmRequest,
    DownloadLocalLlmResponseDto, GenerativeSlotConfigDto,
    GenerativeSlotProvider, LaunchAiCliLoginRequest,
    LaunchAiCliLoginResponseDto, LayaMirrorSource, LayaModelVariant,
    LayaRuntimeStatusDto, ListAiModelsRequest, ListAiModelsResponseDto,
    LocalLlmMirrorSource, LocalLlmRuntimeStatusDto, LocalLlmTier,
    LocalToolInstallStatus, ProbeAiSlotRequest, ProbeAiSlotResponseDto,
    is_cli_model_flag, validate_ai_engine_config,
    validate_http_or_https_endpoint, validate_loopback_http_endpoint,
};
pub use self::assistant::{
    A2uiSurfaceActionStateDto, AssistantBlockDto, AssistantContextSnapshotDto,
    AssistantMessageDto, AssistantMessageRole, AssistantStreamEventDto,
    AssistantStreamEventKind, AssistantThreadDetailDto,
    AssistantThreadSummaryDto, AssistantToolStatus, AssistantTurnStatus,
    CancelAssistantRunRequest, CancelAssistantRunResponseDto,
    CreateAssistantThreadRequest, DeleteAssistantThreadRequest,
    DeleteAssistantThreadResponseDto, ExecuteAssistantA2uiActionRequest,
    ExecuteAssistantA2uiActionResponseDto, GetAssistantThreadRequest,
    ListAssistantThreadsRequest, RecordAssistantRepairLessonRequest,
    RecordAssistantRepairLessonResponseDto, RevertAssistantMessageRequest,
    RevertAssistantMessageResponseDto, SendAssistantMessageRequest,
    SendAssistantMessageResponseDto,
};
pub use self::compose::{
    ComposeAttachmentDto, ComposeDraftDto, DeleteComposeDraftRequest,
    DeleteComposeDraftResponseDto, DownloadAttachmentRequest,
    DownloadAttachmentResponseDto, SaveComposeDraftRequest, SendMailRequest,
    SendMailResponseDto,
};
pub use self::mail::{
    AccountFolderCountsDto, BatchItemErrorDto, FolderCountsDto,
    GetFolderCountsRequest, MarkNotSpamRequest, MessageBatchActionStatus,
    MessageFolderActionResponseDto, ReportSpamRequest, RestoreMessagesRequest,
    SetMessageStarredRequest, SetMessageStarredResponseDto,
};
pub use self::thread::{
    GetThreadMessagesRequest, ThreadMessageDirection, ThreadMessageItemDto,
    ThreadMessagesResponseDto,
};
pub use self::translation::{
    GetMessageOtpDisplayRequest, GetMessageTranslationRequest,
    MessageOtpDisplayDto, MessageTranslationDto, PrivacySettingsDto,
    TranslateMessageRequest,
};

use std::fmt;

use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::domain::{
    ApprovalKind, ApprovalSource, ApprovalStatus, AuthMode, CredentialKind,
    DistillationStatus, DistillationTier, FolderRole, ProviderRegion,
    RuleMatchType, RuleSource, SyncStatus, TriageSource, Urgency,
};

/// Monotonic schema version for cross-platform DTO compatibility checks.
pub const DTO_SCHEMA_VERSION: u32 = 1;

/// Serde adapter for `i64` Unix epoch seconds and UTC RFC-3339 timestamps.
///
/// Serializes Unix seconds as UTC RFC-3339 (`YYYY-MM-DDTHH:MM:SSZ`) and
/// deserializes both RFC-3339 strings (with strict calendar & overflow
/// validation) and integer Unix seconds.
pub mod rfc3339_unix_secs {
    use std::fmt;

    use serde::de::{self, Visitor};
    use serde::{Deserializer, Serializer};

    pub fn serialize<S>(
        epoch_secs: &i64,
        serializer: S,
    ) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let formatted = crate::service::format_unix_rfc3339(*epoch_secs);
        serializer.serialize_str(&formatted)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<i64, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct UnixOrRfc3339Visitor;

        impl Visitor<'_> for UnixOrRfc3339Visitor {
            type Value = i64;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an RFC-3339 timestamp string or i64 Unix seconds")
            }

            fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Ok(value)
            }

            fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                i64::try_from(value).map_err(|_| {
                    E::custom("unix timestamp seconds overflow i64")
                })
            }

            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                parse_rfc3339_unix_secs(value).map_err(E::custom)
            }
        }

        deserializer.deserialize_any(UnixOrRfc3339Visitor)
    }

    /// Parse a strict RFC-3339 UTC/offset timestamp into `i64` Unix seconds.
    ///
    /// Rejects invalid calendar dates (e.g., `02-30`, non-leap `02-29`,
    /// out-of-range months/hours/minutes/seconds) and arithmetic overflow.
    pub fn parse_rfc3339_unix_secs(raw: &str) -> Result<i64, &'static str> {
        let s = raw.trim();
        if !s.is_ascii() {
            return Err("RFC-3339 timestamp must be ASCII");
        }
        let bytes = s.as_bytes();
        // Minimum: `YYYY-MM-DDTHH:MM:SSZ` (20 bytes)
        let Some((fixed, mut tz_part)) = s.split_at_checked(19) else {
            return Err("invalid RFC-3339 timestamp length");
        };
        if bytes.len() < 20 {
            return Err("invalid RFC-3339 timestamp length");
        }
        if bytes.get(4) != Some(&b'-')
            || bytes.get(7) != Some(&b'-')
            || !matches!(bytes.get(10), Some(b'T' | b't'))
            || bytes.get(13) != Some(&b':')
            || bytes.get(16) != Some(&b':')
        {
            return Err("invalid RFC-3339 separator format");
        }

        let year = parse_digits(
            fixed.get(0..4).ok_or("invalid RFC-3339 timestamp length")?,
        )?;
        let month = parse_digits(
            fixed.get(5..7).ok_or("invalid RFC-3339 timestamp length")?,
        )?;
        let day = parse_digits(
            fixed
                .get(8..10)
                .ok_or("invalid RFC-3339 timestamp length")?,
        )?;
        let hour = parse_digits(
            fixed
                .get(11..13)
                .ok_or("invalid RFC-3339 timestamp length")?,
        )?;
        let minute = parse_digits(
            fixed
                .get(14..16)
                .ok_or("invalid RFC-3339 timestamp length")?,
        )?;
        let second = parse_digits(
            fixed
                .get(17..19)
                .ok_or("invalid RFC-3339 timestamp length")?,
        )?;

        if !(1..=12).contains(&month) {
            return Err("RFC-3339 month out of range (1..=12)");
        }
        let max_day = days_in_month(year, month);
        if day == 0 || day > max_day {
            return Err("RFC-3339 day out of range for month/year");
        }
        if hour > 23 || minute > 59 || second > 59 {
            return Err("RFC-3339 time component out of range");
        }

        if let Some(rest) = tz_part.strip_prefix('.') {
            let frac_len = rest.bytes().take_while(u8::is_ascii_digit).count();
            if frac_len == 0 {
                return Err("RFC-3339 fractional seconds missing digits");
            }
            tz_part = rest
                .get(frac_len..)
                .ok_or("invalid RFC-3339 fractional seconds")?;
        }

        let tz_offset_secs: i64 = match tz_part {
            "Z" | "z" => 0,
            _ => {
                let tb = tz_part.as_bytes();
                let &[sign_byte, _, _, b':', _, _] = tb else {
                    return Err("invalid RFC-3339 timezone offset");
                };
                let sign: i64 = match sign_byte {
                    b'+' => 1,
                    b'-' => -1,
                    _ => return Err("invalid RFC-3339 timezone sign"),
                };
                let off_h = i64::from(parse_digits(
                    tz_part
                        .get(1..3)
                        .ok_or("invalid RFC-3339 timezone offset")?,
                )?);
                let off_m = i64::from(parse_digits(
                    tz_part
                        .get(4..6)
                        .ok_or("invalid RFC-3339 timezone offset")?,
                )?);
                if off_h > 23 || off_m > 59 {
                    return Err("RFC-3339 timezone offset out of range");
                }
                sign * (off_h * 3_600 + off_m * 60)
            }
        };

        let days =
            days_from_civil(i64::from(year), i64::from(month), i64::from(day));
        let day_secs = days
            .checked_mul(86_400)
            .ok_or("RFC-3339 timestamp seconds overflow")?;
        let time_secs = i64::from(hour) * 3_600
            + i64::from(minute) * 60
            + i64::from(second);
        day_secs
            .checked_add(time_secs)
            .and_then(|v| v.checked_sub(tz_offset_secs))
            .ok_or("RFC-3339 timestamp arithmetic overflow")
    }

    fn parse_digits(slice: &str) -> Result<u32, &'static str> {
        if slice.is_empty() || !slice.bytes().all(|b| b.is_ascii_digit()) {
            return Err("expected ASCII digits in RFC-3339 timestamp");
        }
        slice
            .parse::<u32>()
            .map_err(|_| "digit parse overflow in RFC-3339 timestamp")
    }

    const fn is_leap_year(year: u32) -> bool {
        (year.is_multiple_of(4) && !year.is_multiple_of(100))
            || year.is_multiple_of(400)
    }

    const fn days_in_month(year: u32, month: u32) -> u32 {
        match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 => {
                if is_leap_year(year) {
                    29
                } else {
                    28
                }
            }
            _ => 0,
        }
    }

    // Howard Hinnant's civil-to-days algorithm (proleptic Gregorian).
    const fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
        let y = if month <= 2 { year - 1 } else { year };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let m_adj = if month > 2 { month - 3 } else { month + 9 };
        let doy = (153 * m_adj + 2) / 5 + day - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }
}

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
    #[serde(default)]
    pub oauth_help_url: Option<String>,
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
    #[serde(default)]
    pub auth_mode: Option<AuthMode>,
    #[serde(default)]
    pub imap_host: Option<String>,
    #[serde(default)]
    pub imap_port: Option<u16>,
    #[serde(default)]
    pub smtp_host: Option<String>,
    #[serde(default)]
    pub smtp_port: Option<u16>,
}

/// Day-1 Contract #3: `list_categories` element.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategorySummaryDto {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description_prompt: String,
    pub default_urgency: Urgency,
    #[serde(default = "default_true")]
    pub default_merge: bool,
    pub unread_count: u32,
    pub total_count: u32,
    pub color_token: String,
    #[serde(default)]
    pub is_builtin: bool,
    #[serde(default)]
    pub sort_order: i32,
}

const fn default_true() -> bool {
    true
}

/// Request payload for UI `create_category`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateCategoryRequest {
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

/// Request payload for UI `update_category`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCategoryRequest {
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
}

/// Request payload for UI `delete_category`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteCategoryRequest {
    pub category_id: String,
    #[serde(default)]
    pub fallback_category_id: Option<String>,
}

/// Response payload for `delete_category`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteCategoryResponseDto {
    pub deleted: bool,
    pub category_id: String,
    pub fallback_category_id: String,
    pub reassigned_message_count: u64,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload_preview: Option<serde_json::Value>,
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
    #[serde(default)]
    pub masked_preview: Option<String>,
}

/// Response payload for `copy_credential_secret` (never returns plaintext).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyCredentialSecretResponseDto {
    pub copied: bool,
    #[serde(default)]
    pub masked_preview: Option<String>,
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
    #[serde(with = "crate::dto::rfc3339_unix_secs")]
    pub received_at: i64,
    #[serde(default = "default_thread_count")]
    pub thread_count: u32,
    #[serde(default)]
    pub thread_unread_count: u32,
    #[serde(default)]
    pub thread_has_starred: bool,
    #[serde(default)]
    pub thread_has_attachments: bool,
    #[serde(default)]
    pub thread_participants: Vec<String>,
    #[serde(default)]
    pub subject_fingerprint: String,
    #[serde(default)]
    pub has_otp: bool,
    #[serde(default = "default_merge_eligible")]
    pub merge_eligible: bool,
}

const fn default_thread_count() -> u32 {
    1
}

const fn default_merge_eligible() -> bool {
    true
}

/// Phase 2 Contract #4 response: `list_messages`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageListResponseDto {
    pub items: Vec<MessageSummaryDto>,
    pub total: u64,
    pub has_more: bool,
    #[serde(default)]
    pub next_cursor: Option<String>,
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
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub group_by_thread: Option<bool>,
}

/// Phase 2 Contract #5 request payload: `search_messages`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchMessagesRequest {
    pub query: String,
    pub account_id: Option<String>,
    pub category_id: Option<String>,
    #[serde(default)]
    pub folder_role: Option<String>,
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
    #[serde(with = "crate::dto::rfc3339_unix_secs")]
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
    #[serde(with = "crate::dto::rfc3339_unix_secs")]
    pub received_at: i64,
    pub body_text: String,
    pub sanitized_html_url: String,
    pub has_remote_images: bool,
    pub remote_image_count: usize,
    pub attachments: Vec<MessageAttachmentDto>,
    #[serde(default)]
    pub has_otp: bool,
    #[serde(default)]
    pub body_truncated: bool,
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
    #[serde(default)]
    pub provider_id: Option<String>,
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
    #[serde(default)]
    pub folder_role: Option<FolderRole>,
    #[serde(default)]
    pub fetch_older: bool,
}

/// Type alias matching PR 0 contract documentation (`TriggerSyncRequest`).
pub type TriggerSyncRequest = TriggerAccountSyncRequest;

/// Per-account error detail inside [`TriggerSyncResponseDto`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountSyncErrorDto {
    pub account_id: String,
    pub message: String,
}

/// Phase 2 Contract #3 response: `trigger_account_sync`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerSyncResponseDto {
    pub synced_accounts: u32,
    pub fetched_messages: u32,
    pub errors: Vec<AccountSyncErrorDto>,
    #[serde(default)]
    pub accepted_accounts: Vec<String>,
    #[serde(default)]
    pub in_progress_accounts: Vec<String>,
}

/// Request payload for `reset_message_cache`: clears persisted real-folder
/// sync checkpoints so the next sync re-fetches and re-sanitizes messages.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetMessageCacheRequest {
    #[serde(default)]
    pub account_id: Option<String>,
}

/// Response payload for `reset_message_cache`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetMessageCacheResponseDto {
    pub cleared_checkpoints: u64,
    pub sync: TriggerSyncResponseDto,
}

/// Sync/backfill checkpoint state for a single `(account_id, folder_role)`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderSyncStateDto {
    pub account_id: String,
    pub folder_role: FolderRole,
    pub initial_sync_completed: bool,
    pub has_more_remote: bool,
    pub backfill_oldest_uid: Option<u32>,
}

/// Request payload for `list_folder_sync_states`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListFolderSyncStatesRequest {
    #[serde(default)]
    pub account_id: Option<String>,
}

/// Response payload for `list_folder_sync_states`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListFolderSyncStatesResponseDto {
    pub states: Vec<FolderSyncStateDto>,
}

/// Response payload for `copy_message_otp`.
///
/// Strictly contains status flags and never carries plaintext OTP secrets over
/// IPC JSON or into `WebView` DOM.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct CopyMessageOtpResponseDto {
    pub copied: bool,
    #[serde(default)]
    pub native_notice_sent: bool,
    #[serde(default)]
    pub fallback_toast_required: bool,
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
    #[serde(default)]
    pub is_plaintext: bool,
}

/// Rich message upsert payload used by sync ingestion and Phase 2 tests.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewMessageRecord {
    pub id: String,
    pub account_id: String,
    pub remote_uid: i64,
    pub thread_id: String,
    #[serde(default)]
    pub rfc_message_id: Option<String>,
    #[serde(default)]
    pub reply_to_email: Option<String>,
    #[serde(default)]
    pub in_reply_to: Option<String>,
    #[serde(default)]
    pub references_header: Option<String>,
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
    #[serde(default)]
    pub folder_role: Option<FolderRole>,
    #[serde(default)]
    pub remote_msg_id: Option<String>,
    #[serde(default)]
    pub body_truncated: bool,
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

/// Persisted self-update preferences and check throttle metadata.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSettingsDto {
    pub auto_check: bool,
    pub include_beta: bool,
    pub skipped_version: Option<String>,
    pub last_checked_at_secs: Option<u64>,
    pub client_id: String,
}

/// Partial update payload for `update_settings`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveUpdateSettingsRequest {
    pub auto_check: Option<bool>,
    pub include_beta: Option<bool>,
    pub skipped_version: Option<String>,
    pub clear_skipped_version: Option<bool>,
    pub last_checked_at_secs: Option<u64>,
}
