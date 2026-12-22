//! AI engine configuration, slot probing, model discovery, routing status,
//! and embedded Laya ONNX runtime DTO contracts.

use std::fmt;

use serde::{Deserialize, Serialize};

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

/// Default local System 2 LLM (`llama-server`) loopback OpenAI-compatible base URL.
pub const DEFAULT_LOCAL_LLM_ENDPOINT: &str = "http://127.0.0.1:18422/v1";

/// Default local System 2 LLM tier model identifier (`Qwen3.5-2B-Q4_K_M`, 8G RAM).
pub const DEFAULT_LOCAL_LLM_MODEL: &str = "qwen3.5-2b-q4_k_m";

/// Routing summary status returned by `get_ai_routing_status`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiRoutingStatusDto {
    pub decision_provider: String,
    pub generative_provider: String,
    pub l0_hit_rate_30d: f64,
    pub ai_calls_30d: u64,
    #[serde(default)]
    pub prompt_tokens_30d: u64,
    #[serde(default)]
    pub completion_tokens_30d: u64,
    #[serde(default)]
    pub total_tokens_30d: u64,
}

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
    #[serde(rename = "localLlm")]
    LocalLlm,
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
            Self::LocalLlm => "localLlm",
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
            "localLlm" | "local_llm" => Some(Self::LocalLlm),
            "aiCli" | "ai_cli" => Some(Self::AiCli),
            _ => None,
        }
    }
}

/// Supported desktop local AI CLI presets (including dynamic `ai-dock` spec
/// IDs via [`Self::Other`]).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum CliPreset {
    Agy,
    Pi,
    Codex,
    Custom,
    Other(String),
}

impl CliPreset {
    #[must_use]
    pub const fn as_str(&self) -> &str {
        match self {
            Self::Agy => "agy",
            Self::Pi => "pi",
            Self::Codex => "codex",
            Self::Custom => "custom",
            Self::Other(id) => id.as_str(),
        }
    }

    pub fn from_db(raw: &str) -> Option<Self> {
        let normalized = raw.trim().to_ascii_lowercase();
        if normalized.is_empty()
            || normalized.len() > 64
            || normalized
                .chars()
                .any(|c| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_')))
        {
            return None;
        }
        Some(match normalized.as_str() {
            "agy" => Self::Agy,
            "pi" => Self::Pi,
            "codex" => Self::Codex,
            "custom" => Self::Custom,
            _ => Self::Other(normalized),
        })
    }
}

impl Serialize for CliPreset {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for CliPreset {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::from_db(&raw).ok_or_else(|| {
            serde::de::Error::custom(format!("invalid CLI preset `{raw}`"))
        })
    }
}

/// Nested System 1 (`DecisionSlot`) configuration.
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

/// Nested System 2 (`GenerativeSlot`) configuration.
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
            provider: GenerativeSlotProvider::LocalLlm,
            endpoint: DEFAULT_LOCAL_LLM_ENDPOINT.to_owned(),
            model: DEFAULT_LOCAL_LLM_MODEL.to_owned(),
            credential_id: None,
            cli_preset: None,
            cli_command: None,
            cli_extra_args: Vec::new(),
        }
    }
}

/// `get_ai_config` / `save_ai_config` DTO.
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

/// Request payload for `probe_ai_slot`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeAiSlotRequest {
    pub slot: AiSlotKind,
    #[serde(default)]
    pub model_override: Option<String>,
}

/// Authentication readiness status detected for a local AI CLI tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AiAuthStatus {
    Authenticated,
    Unauthenticated,
    Unknown,
}

/// Request payload for `launch_ai_cli_login`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchAiCliLoginRequest {
    pub spec_id: String,
    #[serde(default)]
    pub command_override: Option<String>,
    #[serde(default)]
    pub auth_method_id: Option<String>,
}

/// Response payload for `launch_ai_cli_login`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchAiCliLoginResponseDto {
    pub ok: bool,
    pub authenticated: bool,
    pub launched_terminal: bool,
    #[serde(default)]
    pub login_command: Option<String>,
    pub message: String,
}

/// Response payload for `probe_ai_slot`.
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
    #[serde(default)]
    pub auth_status: Option<AiAuthStatus>,
    #[serde(default)]
    pub auth_methods: Vec<crate::AcpAuthMethodDto>,
    #[serde(default)]
    pub login_command: Option<String>,
}

/// Structured model option metadata returned by model discovery.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiModelOptionDto {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub provider: Option<String>,
}

/// Model catalog discovery request (`list_ai_models`).
///
/// Uses an inline unsaved API key (redacted from `Debug`/logs), a saved
/// `credentialId`, or local CLI preset/command overrides when `provider == "aiCli"`.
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
    #[serde(default)]
    pub cli_preset: Option<CliPreset>,
    #[serde(default)]
    pub cli_command: Option<String>,
}

impl fmt::Debug for ListAiModelsRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ListAiModelsRequest")
            .field("slot", &self.slot)
            .field("provider", &self.provider)
            .field("endpoint", &self.endpoint)
            .field("credential_id", &self.credential_id)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .field("cli_preset", &self.cli_preset)
            .field("cli_command", &self.cli_command)
            .finish()
    }
}

/// Model catalog discovery response (`list_ai_models`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListAiModelsResponseDto {
    pub models: Vec<String>,
    pub latency_ms: u64,
    #[serde(default)]
    pub model_items: Vec<AiModelOptionDto>,
    #[serde(default)]
    pub note: Option<String>,
}

/// Host installation status for a detected local AI CLI or ACP agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LocalToolInstallStatus {
    Installed,
    NeedsAdapter,
    NotFound,
}

/// Metadata for a single host-detected local AI CLI tool or ACP agent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedLocalToolDto {
    pub spec_id: String,
    pub display_name: String,
    pub status: LocalToolInstallStatus,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub adapter_hint: Option<String>,
    #[serde(default)]
    pub default_command: Option<String>,
    #[serde(default)]
    pub is_domestic: bool,
}

/// Host local AI CLI and ACP detection response (`detect_local_ai_tools`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectLocalAiToolsResponseDto {
    #[serde(default)]
    pub cli_tools: Vec<DetectedLocalToolDto>,
    #[serde(default)]
    pub acp_agents: Vec<DetectedLocalToolDto>,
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

/// Supported 3-tier local System 2 LLM presets (`Qwen3.5` GGUF).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum LocalLlmTier {
    /// Legacy / low-RAM machines (`Qwen3.5-0.8B-Q8_0`, ~774 MB).
    Lite,
    /// Default balanced preset for 8 GB+ machines (`Qwen3.5-2B-Q4_K_M`, ~1.22 GB).
    #[default]
    Balanced,
    /// High-quality preset for 16 GB+ machines (`Qwen3.5-4B-Q4_K_M`, ~2.55 GB).
    Pro,
}

impl LocalLlmTier {
    /// All supported tiers in ascending resource order.
    pub const ALL: [Self; 3] = [Self::Lite, Self::Balanced, Self::Pro];

    /// Canonical model identifier exposed over `ai-dock` and `generativeSlot.model`.
    pub const fn model_id(self) -> &'static str {
        match self {
            Self::Lite => "qwen3.5-0.8b-q8_0",
            Self::Balanced => "qwen3.5-2b-q4_k_m",
            Self::Pro => "qwen3.5-4b-q4_k_m",
        }
    }

    /// Upstream repository path shared on `ModelScope` and `HuggingFace`.
    pub const fn repo_id(self) -> &'static str {
        match self {
            Self::Lite => "unsloth/Qwen3.5-0.8B-GGUF",
            Self::Balanced => "unsloth/Qwen3.5-2B-GGUF",
            Self::Pro => "unsloth/Qwen3.5-4B-GGUF",
        }
    }

    /// Exact GGUF filename inside the repository.
    pub const fn filename(self) -> &'static str {
        match self {
            Self::Lite => "Qwen3.5-0.8B-Q8_0.gguf",
            Self::Balanced => "Qwen3.5-2B-Q4_K_M.gguf",
            Self::Pro => "Qwen3.5-4B-Q4_K_M.gguf",
        }
    }

    /// Exact verified byte size of the GGUF artifact.
    pub const fn size_bytes(self) -> u64 {
        match self {
            Self::Lite => 811_843_840,
            Self::Balanced => 1_280_835_840,
            Self::Pro => 2_740_937_888,
        }
    }

    /// Exact SHA-256 hex digest verified against `ModelScope` / `HuggingFace`.
    pub const fn sha256(self) -> &'static str {
        match self {
            Self::Lite => {
                "0ad885ffd4bb022fc4f0d33a3308fa108ef8613159d3b3a67e23abca056b7a6c"
            }
            Self::Balanced => {
                "aaf42c8b7c3cab2bf3d69c355048d4a0ee9973d48f16c731c0520ee914699223"
            }
            Self::Pro => {
                "00fe7986ff5f6b463e62455821146049db6f9313603938a70800d1fb69ef11a4"
            }
        }
    }

    /// Minimum recommended host RAM in GiB.
    pub const fn recommended_ram_gb(self) -> u32 {
        match self {
            Self::Lite => 4,
            Self::Balanced => 8,
            Self::Pro => 16,
        }
    }

    /// Resolve a tier from its canonical `model_id` or GGUF filename.
    pub fn from_model_id(raw: &str) -> Option<Self> {
        let key = raw.trim().to_ascii_lowercase();
        match key.as_str() {
            "qwen3.5-0.8b-q8_0" | "qwen3.5-0.8b-q8_0.gguf" | "lite" => {
                Some(Self::Lite)
            }
            "qwen3.5-2b-q4_k_m" | "qwen3.5-2b-q4_k_m.gguf" | "balanced" => {
                Some(Self::Balanced)
            }
            "qwen3.5-4b-q4_k_m" | "qwen3.5-4b-q4_k_m.gguf" | "pro" => {
                Some(Self::Pro)
            }
            _ => None,
        }
    }
}

/// Download mirror source for local System 2 LLM weights and `llama-server`.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum LocalLlmMirrorSource {
    #[default]
    ModelScope,
    HfMirror,
    HuggingFace,
}

/// Runtime status of the embedded local System 2 LLM (`llama-server`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalLlmRuntimeStatusDto {
    pub installed: bool,
    pub running: bool,
    pub downloading: bool,
    pub active_tier: Option<LocalLlmTier>,
    #[serde(default)]
    pub installed_tiers: Vec<LocalLlmTier>,
    #[serde(default)]
    pub downloading_tier: Option<LocalLlmTier>,
    pub endpoint: String,
    pub model_name: String,
    pub disk_bytes: u64,
    pub runtime_ready: bool,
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

/// Request payload for `download_local_llm`.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct DownloadLocalLlmRequest {
    #[serde(default)]
    pub tier: LocalLlmTier,
    #[serde(default)]
    pub mirror: LocalLlmMirrorSource,
}

/// Response payload for `download_local_llm`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadLocalLlmResponseDto {
    pub started: bool,
    pub message: String,
}

/// Response payload for `cancel_local_llm_download`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelLocalLlmDownloadResponseDto {
    pub cancelled: bool,
}

/// Request payload for `delete_local_llm`.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct DeleteLocalLlmRequest {
    #[serde(default)]
    pub tier: Option<LocalLlmTier>,
}

/// Response payload for `delete_local_llm`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteLocalLlmResponseDto {
    pub deleted: bool,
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
        GenerativeSlotProvider::LocalLlm => {
            validate_loopback_http_endpoint(&config.generative_slot.endpoint)
                .map_err(|err| {
                CoreError::InvalidInput(format!(
                    "generativeSlot.endpoint invalid for localLlm: {err}"
                ))
            })?;
            if config.generative_slot.model.trim().is_empty() {
                return Err(CoreError::InvalidInput(
                    "generativeSlot.model is required when provider is `localLlm`"
                        .to_owned(),
                ));
            }
        }
        GenerativeSlotProvider::AiCli => {
            if let Some(cmd) = &config.generative_slot.cli_command {
                validate_cli_token("generativeSlot.cliCommand", cmd)?;
            }
            if matches!(
                config.generative_slot.cli_preset.as_ref(),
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
                if is_cli_model_flag(arg) {
                    return Err(CoreError::InvalidInput(
                        "generativeSlot.cliExtraArgs must not include `--model` or `-m`; configure the model in generativeSlot.model instead"
                            .to_owned(),
                    ));
                }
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

/// Returns `true` when `raw` specifies a CLI model flag (`--model`, `-m`,
/// `--model=...`, or `-m=...`), which must be configured via `model` instead of
/// trailing extra arguments.
#[must_use]
pub fn is_cli_model_flag(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed == "-m"
        || trimmed.eq_ignore_ascii_case("--model")
        || trimmed.starts_with("-m=")
        || trimmed
            .get(..8)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("--model="))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generative_provider_local_llm_roundtrips_db_and_serde() {
        assert_eq!(GenerativeSlotProvider::LocalLlm.as_str(), "localLlm");
        assert_eq!(
            GenerativeSlotProvider::from_db("localLlm"),
            Some(GenerativeSlotProvider::LocalLlm)
        );
        assert_eq!(
            GenerativeSlotProvider::from_db("local_llm"),
            Some(GenerativeSlotProvider::LocalLlm)
        );
        let json = serde_json::to_string(&GenerativeSlotProvider::LocalLlm)
            .expect("serialize");
        assert_eq!(json, "\"localLlm\"");
    }

    #[test]
    fn local_llm_tier_metadata_and_lookup_work() {
        for tier in LocalLlmTier::ALL {
            assert_eq!(
                LocalLlmTier::from_model_id(tier.model_id()),
                Some(tier)
            );
            assert_eq!(
                LocalLlmTier::from_model_id(tier.filename()),
                Some(tier)
            );
            assert_eq!(tier.sha256().len(), 64);
            assert!(tier.size_bytes() > 500_000_000);
        }
        assert_eq!(LocalLlmTier::default(), LocalLlmTier::Balanced);
        assert_eq!(LocalLlmTier::Balanced.model_id(), DEFAULT_LOCAL_LLM_MODEL);
    }

    #[test]
    fn generative_slot_default_targets_built_in_local_llm() {
        let slot = GenerativeSlotConfigDto::default();
        assert_eq!(slot.provider, GenerativeSlotProvider::LocalLlm);
        assert_eq!(slot.endpoint, DEFAULT_LOCAL_LLM_ENDPOINT);
        assert_eq!(slot.model, DEFAULT_LOCAL_LLM_MODEL);
        assert!(slot.credential_id.is_none());
    }

    #[test]
    fn validate_ai_config_enforces_loopback_and_model_for_local_llm() {
        let mut cfg = AiEngineConfigDto::default();
        cfg.generative_slot.provider = GenerativeSlotProvider::LocalLlm;
        cfg.generative_slot.endpoint = DEFAULT_LOCAL_LLM_ENDPOINT.to_owned();
        cfg.generative_slot.model = DEFAULT_LOCAL_LLM_MODEL.to_owned();
        validate_ai_engine_config(&cfg).expect("valid localLlm config");

        let mut remote_cfg = cfg.clone();
        remote_cfg.generative_slot.endpoint =
            "https://example.com/v1".to_owned();
        assert!(validate_ai_engine_config(&remote_cfg).is_err());

        let mut empty_model_cfg = cfg;
        empty_model_cfg.generative_slot.model = "   ".to_owned();
        assert!(validate_ai_engine_config(&empty_model_cfg).is_err());
    }
}
