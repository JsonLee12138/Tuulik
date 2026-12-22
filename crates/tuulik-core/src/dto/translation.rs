//! Email AI translation cache and privacy OTP display DTO contracts.

use serde::{Deserialize, Serialize};

/// Request payload for `translate_message`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranslateMessageRequest {
    pub message_id: String,
    #[serde(default)]
    pub target_lang: Option<String>,
    #[serde(default)]
    pub force: bool,
}

/// Request payload for `get_message_translation`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetMessageTranslationRequest {
    pub message_id: String,
    pub target_lang: String,
}

/// Cached or freshly computed translation returned for a single message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageTranslationDto {
    pub message_id: String,
    pub target_lang: String,
    pub translated_subject: String,
    pub translated_body_text: String,
    pub has_translated_html: bool,
    pub cached: bool,
    pub provider: String,
    pub model: String,
    #[serde(with = "crate::dto::rfc3339_unix_secs")]
    pub updated_at: i64,
}

/// Privacy settings controlling local OTP masking and anonymous diagnostics.
const fn default_diagnostics_enabled() -> bool {
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrivacySettingsDto {
    /// When `true`, verification codes are masked as `••••••` in lists,
    /// reading panes, translations, notifications, and assistant echoes;
    /// users can still obtain the real code via Copy OTP.
    #[serde(default)]
    pub mask_otp_in_display: bool,
    /// When `true` (default), allowlisted and PII-scrubbed diagnostic/crash
    /// reports may be sent to Sentry when a DSN is configured.
    #[serde(default = "default_diagnostics_enabled")]
    pub diagnostics_enabled: bool,
}

impl Default for PrivacySettingsDto {
    fn default() -> Self {
        Self {
            mask_otp_in_display: false,
            diagnostics_enabled: true,
        }
    }
}

/// Request payload for `get_message_otp_display`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetMessageOtpDisplayRequest {
    pub message_id: String,
}

/// Response payload for `get_message_otp_display`.
///
/// Returns `code: Some(...)` only when `mask_otp_in_display` is `false`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageOtpDisplayDto {
    pub message_id: String,
    pub has_otp: bool,
    pub masked: bool,
    #[serde(default)]
    pub code: Option<String>,
}
