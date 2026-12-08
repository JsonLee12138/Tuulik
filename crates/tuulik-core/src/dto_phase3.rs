//! Phase 3A locked cross-end DTO contract (AI engine configuration, slot probe,
//! triage rules & correction memory, closed-loop triage marking, and Wind Chime
//! notification policy).
//!
//! All externally serialized payloads enforce flat top-level `camelCase` field
//! names across `tuulik-core`, `tuulik-daemon` Local IPC, and `tuulik-app`
//! Tauri commands.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::adapters::DigestDeliveryMode;
use crate::domain::Urgency;
use crate::error::CoreError;

/// Default System 1 confidence threshold below which triage escalates to L2.
pub const DEFAULT_AI_CONFIDENCE_THRESHOLD: f64 = 0.85;

/// Default local Laya sidecar endpoint.
pub const DEFAULT_LAYA_ENDPOINT: &str = "http://127.0.0.1:18421";

/// Default local Laya model identifier.
pub const DEFAULT_LAYA_MODEL: &str = "laya-modernbert-email-v1";

/// Default System 2 Direct API endpoint.
pub const DEFAULT_GENERATIVE_ENDPOINT: &str = "https://api.openai.com/v1";

/// Default System 2 model identifier.
pub const DEFAULT_GENERATIVE_MODEL: &str = "gpt-4.1-mini";

/// System 1 decision slot provider identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DecisionSlotProvider {
    LayaLocal,
    JevApi,
    Disabled,
}

impl DecisionSlotProvider {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LayaLocal => "layaLocal",
            Self::JevApi => "jevApi",
            Self::Disabled => "disabled",
        }
    }

    pub fn from_db(raw: &str) -> Option<Self> {
        match raw {
            "layaLocal" | "laya_local" => Some(Self::LayaLocal),
            "jevApi" | "jev_api" => Some(Self::JevApi),
            "disabled" => Some(Self::Disabled),
            _ => None,
        }
    }
}

/// System 2 generative slot provider identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GenerativeSlotProvider {
    #[serde(rename = "openai")]
    OpenAi,
    #[serde(rename = "anthropic")]
    Anthropic,
    #[serde(rename = "openaiCompatible")]
    OpenAiCompatible,
    #[serde(rename = "ollama")]
    Ollama,
    #[serde(rename = "aiCli")]
    AiCli,
}

impl GenerativeSlotProvider {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
            Self::OpenAiCompatible => "openaiCompatible",
            Self::Ollama => "ollama",
            Self::AiCli => "aiCli",
        }
    }

    pub fn from_db(raw: &str) -> Option<Self> {
        match raw {
            "openai" => Some(Self::OpenAi),
            "anthropic" => Some(Self::Anthropic),
            "openaiCompatible" | "openai_compatible" => {
                Some(Self::OpenAiCompatible)
            }
            "ollama" => Some(Self::Ollama),
            "aiCli" | "ai_cli" => Some(Self::AiCli),
            _ => None,
        }
    }
}

/// Supported desktop local AI CLI presets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CliPreset {
    Agy,
    Pi,
    Codex,
    Custom,
}

impl CliPreset {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Agy => "agy",
            Self::Pi => "pi",
            Self::Codex => "codex",
            Self::Custom => "custom",
        }
    }

    pub fn from_db(raw: &str) -> Option<Self> {
        match raw {
            "agy" => Some(Self::Agy),
            "pi" => Some(Self::Pi),
            "codex" => Some(Self::Codex),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }
}

/// Phase 3A Contract #1/#2 nested System 1 (`DecisionSlot`) configuration.
///
/// Strictly stores only `credentialId` references — never raw API keys.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionSlotConfigDto {
    pub enabled: bool,
    pub provider: DecisionSlotProvider,
    pub endpoint: String,
    pub model: String,
    pub credential_id: Option<String>,
    pub confidence_threshold: f64,
}

impl Default for DecisionSlotConfigDto {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: DecisionSlotProvider::LayaLocal,
            endpoint: DEFAULT_LAYA_ENDPOINT.to_owned(),
            model: DEFAULT_LAYA_MODEL.to_owned(),
            credential_id: None,
            confidence_threshold: DEFAULT_AI_CONFIDENCE_THRESHOLD,
        }
    }
}

/// Phase 3A Contract #1/#2 nested System 2 (`GenerativeSlot`) configuration.
///
/// Strictly stores only `credentialId` references — never raw API keys.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerativeSlotConfigDto {
    pub provider: GenerativeSlotProvider,
    pub endpoint: String,
    pub model: String,
    pub credential_id: Option<String>,
    pub cli_preset: Option<CliPreset>,
    pub cli_command: Option<String>,
    #[serde(default)]
    pub cli_extra_args: Vec<String>,
}

impl Default for GenerativeSlotConfigDto {
    fn default() -> Self {
        Self {
            provider: GenerativeSlotProvider::OpenAi,
            endpoint: DEFAULT_GENERATIVE_ENDPOINT.to_owned(),
            model: DEFAULT_GENERATIVE_MODEL.to_owned(),
            credential_id: None,
            cli_preset: None,
            cli_command: None,
            cli_extra_args: Vec::new(),
        }
    }
}

/// Phase 3A Contract #1/#2: `get_ai_config` / `save_ai_config` DTO.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiEngineConfigDto {
    pub decision_slot: DecisionSlotConfigDto,
    pub generative_slot: GenerativeSlotConfigDto,
    #[serde(default)]
    pub global_preference_prompt: String,
    pub otp_bypass_silent: bool,
}

impl Default for AiEngineConfigDto {
    fn default() -> Self {
        Self {
            decision_slot: DecisionSlotConfigDto::default(),
            generative_slot: GenerativeSlotConfigDto::default(),
            global_preference_prompt: String::new(),
            otp_bypass_silent: true,
        }
    }
}

/// Target slot selector for `probe_ai_slot`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AiSlotKind {
    Decision,
    Generative,
}

impl AiSlotKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Decision => "decision",
            Self::Generative => "generative",
        }
    }
}

/// Phase 3A Contract #3 request payload: `probe_ai_slot`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeAiSlotRequest {
    pub slot: AiSlotKind,
    #[serde(default)]
    pub model_override: Option<String>,
}

/// Phase 3A Contract #3 response payload: `probe_ai_slot`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeAiSlotResponseDto {
    pub ok: bool,
    pub slot: AiSlotKind,
    pub provider: String,
    pub model: String,
    pub latency_ms: u64,
    pub message: String,
    pub available_models: Vec<String>,
}

/// Model catalog discovery request (`list_ai_models`) using either an
/// inline unsaved API key (redacted from Debug/logs) or saved `credentialId`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListAiModelsRequest {
    pub slot: AiSlotKind,
    pub provider: String,
    pub endpoint: String,
    #[serde(default)]
    pub credential_id: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
}

impl fmt::Debug for ListAiModelsRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ListAiModelsRequest")
            .field("slot", &self.slot)
            .field("provider", &self.provider)
            .field("endpoint", &self.endpoint)
            .field("credential_id", &self.credential_id)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
}

/// Model catalog discovery response (`list_ai_models`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListAiModelsResponseDto {
    pub models: Vec<String>,
    pub latency_ms: u64,
}

/// External wire match type for L0 hard rules in `list_rules`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HardRuleMatchType {
    Sender,
    Domain,
    ListId,
    SubjectKeyword,
}

impl HardRuleMatchType {
    pub const fn as_db_str(self) -> &'static str {
        match self {
            Self::Sender => "sender",
            Self::Domain => "domain",
            Self::ListId => "list_id",
            Self::SubjectKeyword => "subject_keyword",
        }
    }

    pub fn from_db(raw: &str) -> Option<Self> {
        match raw {
            "sender" => Some(Self::Sender),
            "domain" => Some(Self::Domain),
            "list_id" | "listId" => Some(Self::ListId),
            "subject_keyword" | "subjectKeyword" | "subject_pattern"
            | "subjectPattern" => Some(Self::SubjectKeyword),
            _ => None,
        }
    }
}

/// External wire provenance for L0 hard rules in `list_rules`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HardRuleSource {
    UserMark,
    DailyDistill,
    WeeklyDistill,
    MonthlyDistill,
    McpClient,
}

impl HardRuleSource {
    pub const fn as_db_str(self) -> &'static str {
        match self {
            Self::UserMark => "user_mark",
            Self::DailyDistill => "daily_distill",
            Self::WeeklyDistill => "weekly_distill",
            Self::MonthlyDistill => "monthly_distill",
            Self::McpClient => "mcp_client",
        }
    }

    pub fn from_db(raw: &str) -> Option<Self> {
        match raw {
            "user" | "user_mark" | "userMark" => Some(Self::UserMark),
            "daily_distill" | "dailyDistill" => Some(Self::DailyDistill),
            "weekly_distill" | "weeklyDistill" => Some(Self::WeeklyDistill),
            "monthly_distill" | "monthlyDistill" => Some(Self::MonthlyDistill),
            "mcp_client" | "mcpClient" => Some(Self::McpClient),
            _ => None,
        }
    }
}

/// Phase 3A Contract #4 element: L0 hard rule summary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HardRuleSummaryDto {
    pub id: String,
    pub match_type: HardRuleMatchType,
    pub match_value: String,
    pub target_category_id: String,
    pub target_urgency: Option<Urgency>,
    pub source: HardRuleSource,
    pub hit_count: u64,
    pub enabled: bool,
    pub created_at: String,
}

/// Phase 3A Contract #4 element: semantic correction memory summary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionMemorySummaryDto {
    pub id: String,
    pub sender_domain: String,
    pub subject_pattern: String,
    pub original_category_id: Option<String>,
    pub corrected_category_id: String,
    pub corrected_urgency: Option<Urgency>,
    pub user_note: Option<String>,
    pub created_at: String,
}

/// Phase 3A Contract #4 response payload: `list_rules`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RulesListResponseDto {
    pub hard_rules: Vec<HardRuleSummaryDto>,
    pub correction_memories: Vec<CorrectionMemorySummaryDto>,
}

/// Scope of a closed-loop user triage correction (`mark_message_triage`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TriageMarkScope {
    SingleMessage,
    SenderRule,
    DomainRule,
    SemanticMemory,
}

/// Phase 3A Contract #5 request payload: `mark_message_triage`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkMessageTriageRequest {
    pub message_id: String,
    pub category_id: String,
    #[serde(default)]
    pub urgency: Option<Urgency>,
    pub scope: TriageMarkScope,
    #[serde(default)]
    pub user_note: Option<String>,
}

/// Phase 3A Contract #5 response payload: `mark_message_triage`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkMessageTriageResponseDto {
    pub message_id: String,
    pub category_id: String,
    pub urgency: Option<Urgency>,
    pub scope: TriageMarkScope,
    pub created_rule_id: Option<String>,
    pub created_memory_id: Option<String>,
    pub multi_purpose_sender_warning: Option<String>,
}

/// Phase 3A Contract #6 request payload: `delete_rule`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteRuleRequest {
    pub rule_id: String,
}

/// Phase 3A Contract #6 response payload: `delete_rule`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteRuleResponseDto {
    pub deleted: bool,
}

/// Phase 3A Contract #7/#8: Wind Chime notification policy DTO.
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

/// Request payload for `send_quick_reply` (`JSO-442` / `JSO-445`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendQuickReplyRequest {
    pub parent_message_id: String,
    pub body_text: String,
    #[serde(default)]
    pub idempotency_key: Option<String>,
}

/// Response payload for `send_quick_reply` (`JSO-442` / `JSO-445`).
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

/// Request payload for `list_digest_batch_messages` (`JSO-442` / `JSO-444`).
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

/// Response payload for `list_digest_batch_messages` (`JSO-442` / `JSO-444`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListDigestBatchResponseDto {
    pub batch_id: String,
    pub items: Vec<DigestBatchMessageDto>,
}

/// Request payload for `get_outbound_reply` (`JSO-442` / `JSO-445`).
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
    if bytes[2] != b':' {
        return None;
    }
    let hour: u16 = trimmed[0..2].parse().ok()?;
    let minute: u16 = trimmed[3..5].parse().ok()?;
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

/// Validate that a URL targets strictly loopback over `http://` (`localhost`,
/// `127.0.0.1`, or `[::1]`) with no userinfo, whitespace, or invalid port.
pub fn validate_loopback_http_endpoint(raw: &str) -> Result<(), CoreError> {
    let trimmed = raw.trim();
    let Some(after_scheme) = trimmed.strip_prefix("http://") else {
        return Err(CoreError::InvalidInput(
            "Laya local endpoint must use http:// loopback URL".to_owned(),
        ));
    };
    if after_scheme
        .chars()
        .any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(CoreError::InvalidInput(
            "endpoint must not contain whitespace or control characters"
                .to_owned(),
        ));
    }
    let authority = after_scheme
        .split_once('/')
        .map_or(after_scheme, |(auth, _)| auth);
    if authority.is_empty()
        || authority.contains('@')
        || authority.contains('?')
        || authority.contains('#')
    {
        return Err(CoreError::InvalidInput(
            "loopback endpoint has invalid authority".to_owned(),
        ));
    }

    let port_rest = if let Some(rest) = authority.strip_prefix("[::1]") {
        rest
    } else if let Some(rest) = authority.strip_prefix("127.0.0.1") {
        rest
    } else if authority
        .as_bytes()
        .get(..9)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"localhost"))
    {
        &authority[9..]
    } else {
        return Err(CoreError::InvalidInput(
            "Laya local endpoint must target loopback host (localhost, 127.0.0.1, or [::1])"
                .to_owned(),
        ));
    };

    if port_rest.is_empty() {
        return Ok(());
    }
    let Some(port_str) = port_rest.strip_prefix(':') else {
        return Err(CoreError::InvalidInput(
            "loopback endpoint has unexpected trailing host characters"
                .to_owned(),
        ));
    };
    if port_str.is_empty()
        || !port_str.bytes().all(|b| b.is_ascii_digit())
        || port_str.parse::<u16>().map_or(true, |p| p == 0)
    {
        return Err(CoreError::InvalidInput(format!(
            "loopback endpoint has invalid port `{port_str}`"
        )));
    }
    Ok(())
}

/// Validate a remote HTTPS or loopback HTTP endpoint URL.
pub fn validate_http_or_https_endpoint(
    field: &str,
    raw: &str,
    require_https_for_remote: bool,
) -> Result<(), CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidInput(format!(
            "`{field}` must not be empty"
        )));
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(CoreError::InvalidInput(format!(
            "`{field}` must not contain whitespace or control characters"
        )));
    }
    if let Some(after_https) = trimmed.strip_prefix("https://") {
        let authority = after_https
            .split_once('/')
            .map_or(after_https, |(auth, _)| auth);
        if authority.is_empty()
            || authority.contains('@')
            || authority.contains('?')
            || authority.contains('#')
        {
            return Err(CoreError::InvalidInput(format!(
                "`{field}` has invalid authority"
            )));
        }
        return Ok(());
    }
    if let Some(after_http) = trimmed.strip_prefix("http://") {
        if require_https_for_remote {
            validate_loopback_http_endpoint(trimmed).map_err(|_| {
                CoreError::InvalidInput(format!(
                    "`{field}` must use https:// for remote hosts (http:// is allowed only for loopback)"
                ))
            })?;
        } else {
            let authority = after_http
                .split_once('/')
                .map_or(after_http, |(auth, _)| auth);
            if authority.is_empty()
                || authority.contains('@')
                || authority.contains('?')
                || authority.contains('#')
            {
                return Err(CoreError::InvalidInput(format!(
                    "`{field}` has invalid authority"
                )));
            }
        }
        return Ok(());
    }
    Err(CoreError::InvalidInput(format!(
        "`{field}` must start with https:// or http://"
    )))
}

/// Validate an [`AiEngineConfigDto`] before persisting (endpoints, thresholds,
/// CLI command/arg safety, and credential reference hygiene).
pub fn validate_ai_engine_config(
    config: &AiEngineConfigDto,
) -> Result<(), CoreError> {
    if !config.decision_slot.confidence_threshold.is_finite()
        || !(0.0..=1.0).contains(&config.decision_slot.confidence_threshold)
    {
        return Err(CoreError::InvalidInput(
            "decisionSlot.confidenceThreshold must be a finite number in 0.0..=1.0"
                .to_owned(),
        ));
    }

    if config.decision_slot.enabled {
        match config.decision_slot.provider {
            DecisionSlotProvider::LayaLocal => {
                validate_loopback_http_endpoint(
                    &config.decision_slot.endpoint,
                )?;
            }
            DecisionSlotProvider::JevApi => {
                validate_http_or_https_endpoint(
                    "decisionSlot.endpoint",
                    &config.decision_slot.endpoint,
                    true,
                )?;
            }
            DecisionSlotProvider::Disabled => {}
        }
    }

    if let Some(cred_id) = &config.decision_slot.credential_id {
        validate_optional_cred_ref("decisionSlot.credentialId", cred_id)?;
    }

    match config.generative_slot.provider {
        GenerativeSlotProvider::OpenAi
        | GenerativeSlotProvider::Anthropic
        | GenerativeSlotProvider::OpenAiCompatible
        | GenerativeSlotProvider::Ollama => {
            validate_http_or_https_endpoint(
                "generativeSlot.endpoint",
                &config.generative_slot.endpoint,
                false,
            )?;
        }
        GenerativeSlotProvider::AiCli => {
            if let Some(cmd) = &config.generative_slot.cli_command {
                validate_cli_token("generativeSlot.cliCommand", cmd)?;
            }
            if matches!(
                config.generative_slot.cli_preset,
                None | Some(CliPreset::Custom)
            ) && config
                .generative_slot
                .cli_command
                .as_deref()
                .map(str::trim)
                .is_none_or(str::is_empty)
            {
                return Err(CoreError::InvalidInput(
                    "generativeSlot.cliCommand is required when cliPreset is missing or `custom`"
                        .to_owned(),
                ));
            }
            for arg in &config.generative_slot.cli_extra_args {
                validate_cli_token("generativeSlot.cliExtraArgs", arg)?;
            }
        }
    }

    if let Some(cred_id) = &config.generative_slot.credential_id {
        validate_optional_cred_ref("generativeSlot.credentialId", cred_id)?;
    }

    if config.global_preference_prompt.chars().count() > 4_000 {
        return Err(CoreError::InvalidInput(
            "globalPreferencePrompt exceeds 4000 characters".to_owned(),
        ));
    }

    Ok(())
}

fn validate_optional_cred_ref(field: &str, raw: &str) -> Result<(), CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed != raw {
        return Err(CoreError::InvalidInput(format!(
            "`{field}` must not be empty or have surrounding whitespace"
        )));
    }
    if trimmed.len() > 128
        || trimmed.contains("..")
        || !trimmed.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(c, '.' | '_' | ':' | '@' | '-')
        })
    {
        return Err(CoreError::InvalidInput(format!(
            "`{field}` contains illegal characters"
        )));
    }
    Ok(())
}

fn validate_cli_token(field: &str, raw: &str) -> Result<(), CoreError> {
    if raw.contains('\0')
        || raw.contains('\n')
        || raw.contains('\r')
        || raw.chars().any(char::is_control)
    {
        return Err(CoreError::InvalidInput(format!(
            "`{field}` must not contain NUL, newline, or control characters"
        )));
    }
    Ok(())
}

/// Scope selector for user-triggered background batch AI triage.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum BatchTriageScope {
    #[default]
    Unclassified,
    Unread,
    All,
}

/// Request payload for `triage_all_messages`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriageAllMessagesRequest {
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub include_already_triaged: bool,
    #[serde(default)]
    pub scope: Option<BatchTriageScope>,
    #[serde(default)]
    pub limit: Option<u32>,
}

impl TriageAllMessagesRequest {
    /// Resolve the requested scope while staying backward-compatible with
    /// older callers that only pass `includeAlreadyTriaged`.
    pub const fn resolved_scope(&self) -> BatchTriageScope {
        if let Some(scope) = self.scope {
            scope
        } else if self.include_already_triaged {
            BatchTriageScope::All
        } else {
            BatchTriageScope::Unclassified
        }
    }
}

/// Response payload for `triage_all_messages`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriageAllMessagesResponseDto {
    pub started: bool,
    pub job_id: Option<String>,
    pub total: u32,
    pub ai_configured: bool,
    pub message: String,
}

/// Live status snapshot returned by `get_batch_triage_status` for instant UI
/// hydration across route navigation.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchTriageStatusDto {
    pub running: bool,
    pub job_id: Option<String>,
    pub scope: Option<BatchTriageScope>,
    pub processed: u32,
    pub total: u32,
    pub succeeded: u32,
    pub failed: u32,
}

/// Response payload for `cancel_batch_triage`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelBatchTriageResponseDto {
    pub cancelled: bool,
}

/// Supported ONNX quantization precision variants for the embedded Laya model.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum LayaModelVariant {
    #[default]
    Int8,
    Fp32,
}

/// Download mirror source for Laya model weights and ONNX Runtime binaries.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum LayaMirrorSource {
    #[default]
    HuggingFace,
    HfMirror,
}

/// Runtime status of the zero-Python in-process Laya ONNX service.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayaRuntimeStatusDto {
    pub installed: bool,
    pub running: bool,
    pub downloading: bool,
    pub variant: Option<LayaModelVariant>,
    pub endpoint: String,
    pub model_name: String,
    pub disk_bytes: u64,
    pub ort_ready: bool,
    pub last_error: Option<String>,
    #[serde(default)]
    pub progress_stage: Option<String>,
    #[serde(default)]
    pub progress_percent: Option<u8>,
    #[serde(default)]
    pub downloaded_bytes: Option<u64>,
    #[serde(default)]
    pub total_bytes: Option<u64>,
}

/// Request payload for `download_laya_model`.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct DownloadLayaModelRequest {
    #[serde(default)]
    pub variant: LayaModelVariant,
    #[serde(default)]
    pub mirror: LayaMirrorSource,
}

/// Response payload for `download_laya_model`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadLayaModelResponseDto {
    pub started: bool,
    pub message: String,
}

/// Response payload for `cancel_laya_download`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelLayaDownloadResponseDto {
    pub cancelled: bool,
}

/// Response payload for `delete_laya_model`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteLayaModelResponseDto {
    pub deleted: bool,
}
