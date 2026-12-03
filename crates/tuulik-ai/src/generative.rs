//! System 2 generative slot (`GenerativeSlot`) and v2 `AgentBackend` boundary
//! (ADR-003).
//!
//! Direct API providers (`OpenAI`, `Anthropic`, `OpenAI-compatible`, `Ollama`)
//! compile on every platform. Desktop local CLI adapters live exclusively
//! behind `#[cfg(feature = "ai-cli")]`.
//!
//! [`AgentBackend`] is explicitly reserved for v2 integration with Ruum's
//! unified ACP module; v1 does not implement ACP.

use std::fmt;

use serde::{Deserialize, Serialize};
use tuulik_core::Urgency;
use zeroize::Zeroizing;

use crate::error::AiError;

/// Supported Direct API wire protocols for [`DirectApiSlot`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DirectApiProtocol {
    OpenAi,
    Anthropic,
    OpenAiCompatible,
    Ollama,
}

/// Redacted Direct API configuration.
#[derive(Clone)]
pub struct DirectApiConfig {
    pub protocol: DirectApiProtocol,
    pub base_url: String,
    pub model_id: String,
    api_key: Zeroizing<String>,
}

impl DirectApiConfig {
    pub fn new(
        protocol: DirectApiProtocol,
        base_url: impl Into<String>,
        model_id: impl Into<String>,
        api_key: impl Into<String>,
    ) -> Result<Self, AiError> {
        let base_url = base_url.into();
        if base_url.trim().is_empty() {
            return Err(AiError::InvalidConfig(
                "direct API base_url must not be empty".to_owned(),
            ));
        }
        Ok(Self {
            protocol,
            base_url,
            model_id: model_id.into(),
            api_key: Zeroizing::new(api_key.into()),
        })
    }

    pub fn has_api_key(&self) -> bool {
        !self.api_key.trim().is_empty()
    }
}

impl fmt::Debug for DirectApiConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DirectApiConfig")
            .field("protocol", &self.protocol)
            .field("base_url", &self.base_url)
            .field("model_id", &self.model_id)
            .field("api_key", &"<redacted>")
            .finish()
    }
}

/// Bounded prompt payload sent to a System 2 [`GenerativeSlot`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructuredPromptRequest {
    pub system_instruction: String,
    pub from_email: String,
    pub subject: String,
    pub body_preview: String,
    pub max_output_tokens: u32,
}

/// Structured classification and summary output from System 2.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructuredPromptResponse {
    pub category_id: String,
    pub urgency: Urgency,
    pub summary: Option<String>,
    pub confidence: f32,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub latency_ms: u32,
}

/// Discovered model entry from a provider catalog.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredModel {
    pub id: String,
    pub display_name: String,
}

/// Latency benchmark measurement for a single model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelLatencyResult {
    pub model_id: String,
    pub latency_ms: u32,
}

/// System 2 generative AI capability slot.
pub trait GenerativeSlot: Send + Sync {
    fn provider_name(&self) -> &str;

    fn generate_structured(
        &self,
        request: &StructuredPromptRequest,
    ) -> Result<StructuredPromptResponse, AiError>;

    fn list_models(&self) -> Result<Vec<DiscoveredModel>, AiError>;

    fn benchmark_latency(
        &self,
        model_id: &str,
    ) -> Result<ModelLatencyResult, AiError>;
}

/// Cross-platform Direct API generative adapter skeleton.
#[derive(Clone, Debug)]
pub struct DirectApiSlot {
    config: DirectApiConfig,
    label: String,
}

impl DirectApiSlot {
    pub fn new(config: DirectApiConfig) -> Self {
        let proto = match config.protocol {
            DirectApiProtocol::OpenAi => "openai",
            DirectApiProtocol::Anthropic => "anthropic",
            DirectApiProtocol::OpenAiCompatible => "openai-compat",
            DirectApiProtocol::Ollama => "ollama",
        };
        let label = format!("direct:{proto}:{}", config.model_id);
        Self { config, label }
    }

    pub const fn config(&self) -> &DirectApiConfig {
        &self.config
    }
}

impl GenerativeSlot for DirectApiSlot {
    fn provider_name(&self) -> &str {
        &self.label
    }

    fn generate_structured(
        &self,
        _request: &StructuredPromptRequest,
    ) -> Result<StructuredPromptResponse, AiError> {
        if self.config.protocol != DirectApiProtocol::Ollama
            && !self.config.has_api_key()
        {
            return Err(AiError::InvalidConfig(
                "direct API key is required for non-Ollama providers"
                    .to_owned(),
            ));
        }
        Err(AiError::Unavailable {
            provider: self.label.clone(),
            reason: format!(
                "direct API HTTP transport not yet connected to {}",
                self.config.base_url
            ),
        })
    }

    fn list_models(&self) -> Result<Vec<DiscoveredModel>, AiError> {
        Ok(vec![DiscoveredModel {
            id: self.config.model_id.clone(),
            display_name: self.config.model_id.clone(),
        }])
    }

    fn benchmark_latency(
        &self,
        model_id: &str,
    ) -> Result<ModelLatencyResult, AiError> {
        Err(AiError::Unavailable {
            provider: self.label.clone(),
            reason: format!("benchmark not yet wired for model `{model_id}`"),
        })
    }
}

/// Backend family for [`AgentBackend`].
///
/// v1 supports `DirectApi` and desktop feature-gated `AiCli`. ACP is
/// intentionally omitted in v1 and reserved for v2 integration with Ruum's
/// unified ACP module.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentBackendKind {
    DirectApi,
    AiCli,
    /// Reserved for v2 integration with Ruum's unified ACP module.
    AcpReserved,
}

/// Request envelope for future multi-turn / ACP agent backends (v2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTurnRequest {
    pub session_id: String,
    pub prompt: String,
    pub allow_tools: bool,
}

/// Response envelope for [`AgentBackend`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTurnResponse {
    pub session_id: String,
    pub output_text: String,
    pub latency_ms: u32,
}

/// Reserved v2 extension trait for unifying Direct API, local CLI, and Ruum's
/// ACP backend without modifying upper layers (ADR-003).
pub trait AgentBackend: Send + Sync {
    fn kind(&self) -> AgentBackendKind;

    fn execute_turn(
        &self,
        request: &AgentTurnRequest,
    ) -> Result<AgentTurnResponse, AiError>;
}
