//! Wind Chime notification policy, digest batch listing, and quick-reply DTO
//! contracts.

use serde::{Deserialize, Serialize};

use crate::adapters::DigestDeliveryMode;
use crate::error::CoreError;

/// Wind Chime notification policy DTO.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationPolicyDto {
    pub digest_interval_minutes: u32,
    pub digest_fixed_times: Vec<String>,
    pub quiet_hours_enabled: bool,
    pub quiet_hours_start: String,
    pub quiet_hours_end: String,
    pub otp_bypass_quiet_hours: bool,
    pub otp_bypass_silent: bool,
    #[serde(default)]
    pub digest_delivery_mode: DigestDeliveryMode,
}

impl Default for NotificationPolicyDto {
    fn default() -> Self {
        Self {
            digest_interval_minutes: 30,
            digest_fixed_times: vec![
                "09:00".to_owned(),
                "14:00".to_owned(),
                "18:00".to_owned(),
            ],
            quiet_hours_enabled: false,
            quiet_hours_start: "22:00".to_owned(),
            quiet_hours_end: "08:00".to_owned(),
            otp_bypass_quiet_hours: true,
            otp_bypass_silent: true,
            digest_delivery_mode: DigestDeliveryMode::default(),
        }
    }
}

/// Request payload for `send_quick_reply`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendQuickReplyRequest {
    pub parent_message_id: String,
    pub body_text: String,
    #[serde(default)]
    pub idempotency_key: Option<String>,
}

/// Response payload for `send_quick_reply`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendQuickReplyResponseDto {
    pub reply_id: String,
    pub status: String,
    pub recipient_email: String,
    pub sent_message_id: Option<String>,
    pub rfc_message_id: Option<String>,
    pub error_message: Option<String>,
}

/// Request payload for `list_digest_batch_messages`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListDigestBatchRequest {
    pub batch_id: String,
}

/// Single queued message item returned by `list_digest_batch_messages`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DigestBatchMessageDto {
    pub id: String,
    pub message_id: String,
    pub account_id: String,
    pub category_id: String,
    pub category_name: String,
    pub from_email: String,
    pub subject: String,
    pub ai_summary: Option<String>,
    pub enqueued_at: i64,
    pub reply_capable: bool,
}

/// Response payload for `list_digest_batch_messages`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListDigestBatchResponseDto {
    pub batch_id: String,
    pub items: Vec<DigestBatchMessageDto>,
}

/// Request payload for `get_outbound_reply`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetOutboundReplyRequest {
    pub reply_id: String,
}

/// Failed outbound reply draft payload returned by `get_outbound_reply` so
/// activating a failed reply receipt can prefill the compose/quick-reply box.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FailedReplyDraftDto {
    pub reply_id: String,
    pub account_id: String,
    pub parent_message_id: String,
    pub recipient_email: String,
    pub subject: String,
    pub body_text: String,
    pub status: String,
    pub error_message: Option<String>,
    pub created_at: i64,
}

/// Parse an `"HH:MM"` 24-hour wall-clock time into minutes since midnight
/// (`0..1440`).
pub fn parse_hhmm_minutes(raw: &str) -> Option<u16> {
    let trimmed = raw.trim();
    if trimmed.len() != 5 {
        return None;
    }
    let bytes = trimmed.as_bytes();
    if bytes.get(2) != Some(&b':') {
        return None;
    }
    let hour: u16 = trimmed.get(0..2)?.parse().ok()?;
    let minute: u16 = trimmed.get(3..5)?.parse().ok()?;
    if hour > 23 || minute > 59 {
        return None;
    }
    Some(hour * 60 + minute)
}

/// Validate a [`NotificationPolicyDto`] before persisting.
pub fn validate_notification_policy(
    policy: &NotificationPolicyDto,
) -> Result<(), CoreError> {
    if policy.digest_interval_minutes == 0
        || policy.digest_interval_minutes > 1_440
    {
        return Err(CoreError::InvalidInput(
            "digestIntervalMinutes must be between 1 and 1440".to_owned(),
        ));
    }
    if policy.digest_fixed_times.len() > 24 {
        return Err(CoreError::InvalidInput(
            "digestFixedTimes must contain at most 24 entries".to_owned(),
        ));
    }
    for entry in &policy.digest_fixed_times {
        if parse_hhmm_minutes(entry).is_none() {
            return Err(CoreError::InvalidInput(format!(
                "invalid HH:MM digest fixed time `{entry}`"
            )));
        }
    }
    if parse_hhmm_minutes(&policy.quiet_hours_start).is_none() {
        return Err(CoreError::InvalidInput(format!(
            "invalid HH:MM quietHoursStart `{}`",
            policy.quiet_hours_start
        )));
    }
    if parse_hhmm_minutes(&policy.quiet_hours_end).is_none() {
        return Err(CoreError::InvalidInput(format!(
            "invalid HH:MM quietHoursEnd `{}`",
            policy.quiet_hours_end
        )));
    }
    Ok(())
}
