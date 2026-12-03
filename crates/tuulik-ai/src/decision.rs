//! System 1 decision slot (`DecisionSlot`) for millisecond-level email triage
//! (ADR-003).
//!
//! Supports local `Laya` HTTP/Sidecar (compatible with MLX / ONNX Runtime),
//! hosted `Jev` API, and seamless fallback to a lightweight LLM via
//! [`LightweightLlmDecisionSlot`].

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tuulik_core::Urgency;
use zeroize::Zeroizing;

use crate::error::AiError;
use crate::generative::{GenerativeSlot, StructuredPromptRequest};

/// System 1 decision backend kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DecisionBackendKind {
    LayaSidecar,
    JevApi,
    LightweightLlmFallback,
}

/// Bounded input fed into a [`DecisionSlot`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionInput {
    pub from_email: String,
    pub subject: String,
    pub body_preview: String,
    pub needs_deep_summary: bool,
}

/// Typed System 1 decision output without free-form JSON hallucination.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionOutput {
    pub category_id: String,
    pub urgency: Urgency,
    pub merge_eligible: bool,
    pub is_spam: bool,
    pub is_verification: bool,
    pub confidence: f32,
    pub latency_ms: u32,
    pub provider_name: String,
    #[serde(default)]
    pub prompt_tokens: u32,
    #[serde(default)]
    pub completion_tokens: u32,
}

/// Health probe metrics for an AI slot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlotHealth {
    pub provider_name: String,
    pub healthy: bool,
    pub latency_ms: u32,
    pub detail: String,
}

/// Unified System 1 fast decision slot trait.
pub trait DecisionSlot: Send + Sync {
    fn kind(&self) -> DecisionBackendKind;
    fn provider_name(&self) -> &str;
    fn classify(
        &self,
        input: &DecisionInput,
    ) -> Result<DecisionOutput, AiError>;
    fn health_check(&self) -> Result<SlotHealth, AiError>;
}

/// Configuration for a local Laya HTTP/Sidecar inference server (MLX / ONNX
/// Runtime).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayaSidecarConfig {
    pub endpoint_url: String,
    pub model_name: String,
    pub timeout_ms: u64,
}

impl Default for LayaSidecarConfig {
    fn default() -> Self {
        Self {
            endpoint_url: "http://127.0.0.1:18421".to_owned(),
            model_name: "laya-modernbert-email-v1".to_owned(),
            timeout_ms: 1500,
        }
    }
}

/// Local Laya HTTP/Sidecar decision adapter skeleton.
#[derive(Clone, Debug)]
pub struct LayaSidecarSlot {
    config: LayaSidecarConfig,
}

impl LayaSidecarSlot {
    pub fn new(config: LayaSidecarConfig) -> Result<Self, AiError> {
        validate_loopback_http_url(&config.endpoint_url)?;
        Ok(Self { config })
    }

    pub const fn config(&self) -> &LayaSidecarConfig {
        &self.config
    }
}

/// Validate that a Laya sidecar endpoint targets loopback over `http://`.
///
/// Allows only `localhost`, `127.0.0.1`, or `[::1]` with no userinfo (`@`) and
/// an optional valid `u16` port, preventing SSRF prefix bypasses.
pub fn validate_loopback_http_url(url: &str) -> Result<(), AiError> {
    let trimmed = url.trim();
    let Some(after_scheme) = trimmed.strip_prefix("http://") else {
        return Err(AiError::InvalidConfig(
            "Laya sidecar endpoint must use http:// loopback URL".to_owned(),
        ));
    };

    // Split authority from path. Reject query/fragment directly after host
    // without a `/` separator or any whitespace/control characters.
    if after_scheme.chars().any(char::is_whitespace) {
        return Err(AiError::InvalidConfig(
            "Laya sidecar endpoint must not contain whitespace".to_owned(),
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
        return Err(AiError::InvalidConfig(
            "Laya sidecar endpoint has invalid authority".to_owned(),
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
        return Err(AiError::InvalidConfig(
            "Laya sidecar endpoint must target loopback host".to_owned(),
        ));
    };

    if port_rest.is_empty() {
        return Ok(());
    }
    let Some(port_str) = port_rest.strip_prefix(':') else {
        return Err(AiError::InvalidConfig(
            "Laya sidecar endpoint host has unexpected trailing characters"
                .to_owned(),
        ));
    };
    if port_str.is_empty()
        || !port_str.bytes().all(|b| b.is_ascii_digit())
        || port_str.parse::<u16>().map_or(true, |p| p == 0)
    {
        return Err(AiError::InvalidConfig(format!(
            "Laya sidecar endpoint has invalid port `{port_str}`"
        )));
    }
    Ok(())
}

impl DecisionSlot for LayaSidecarSlot {
    fn kind(&self) -> DecisionBackendKind {
        DecisionBackendKind::LayaSidecar
    }

    fn provider_name(&self) -> &'static str {
        "laya-sidecar"
    }

    fn classify(
        &self,
        _input: &DecisionInput,
    ) -> Result<DecisionOutput, AiError> {
        Err(AiError::Unavailable {
            provider: self.provider_name().to_owned(),
            reason: format!(
                "Laya sidecar HTTP client not yet connected to {}",
                self.config.endpoint_url
            ),
        })
    }

    fn health_check(&self) -> Result<SlotHealth, AiError> {
        Ok(SlotHealth {
            provider_name: self.provider_name().to_owned(),
            healthy: false,
            latency_ms: 0,
            detail: format!(
                "configured for {} ({})",
                self.config.endpoint_url, self.config.model_name
            ),
        })
    }
}

/// Configuration for hosted Jev decision API.
#[derive(Clone)]
pub struct JevApiConfig {
    pub base_url: String,
    pub model_name: String,
    api_key: Zeroizing<String>,
}

impl JevApiConfig {
    pub fn new(
        base_url: impl Into<String>,
        model_name: impl Into<String>,
        api_key: impl Into<String>,
    ) -> Result<Self, AiError> {
        let base_url = base_url.into();
        if !base_url.starts_with("https://") {
            return Err(AiError::InvalidConfig(
                "Jev API base_url must use https://".to_owned(),
            ));
        }
        Ok(Self {
            base_url,
            model_name: model_name.into(),
            api_key: Zeroizing::new(api_key.into()),
        })
    }

    pub fn has_api_key(&self) -> bool {
        !self.api_key.trim().is_empty()
    }
}

impl fmt::Debug for JevApiConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JevApiConfig")
            .field("base_url", &self.base_url)
            .field("model_name", &self.model_name)
            .field("api_key", &"<redacted>")
            .finish()
    }
}

/// Hosted Jev decision API adapter skeleton.
#[derive(Clone, Debug)]
pub struct JevApiSlot {
    config: JevApiConfig,
}

impl JevApiSlot {
    pub const fn new(config: JevApiConfig) -> Self {
        Self { config }
    }

    pub const fn config(&self) -> &JevApiConfig {
        &self.config
    }
}

impl DecisionSlot for JevApiSlot {
    fn kind(&self) -> DecisionBackendKind {
        DecisionBackendKind::JevApi
    }

    fn provider_name(&self) -> &'static str {
        "jev-api"
    }

    fn classify(
        &self,
        _input: &DecisionInput,
    ) -> Result<DecisionOutput, AiError> {
        if !self.config.has_api_key() {
            return Err(AiError::InvalidConfig(
                "Jev API key is missing".to_owned(),
            ));
        }
        Err(AiError::Unavailable {
            provider: self.provider_name().to_owned(),
            reason: format!(
                "Jev API transport not yet connected to {}",
                self.config.base_url
            ),
        })
    }

    fn health_check(&self) -> Result<SlotHealth, AiError> {
        Ok(SlotHealth {
            provider_name: self.provider_name().to_owned(),
            healthy: false,
            latency_ms: 0,
            detail: format!(
                "configured for {} (key_present={})",
                self.config.base_url,
                self.config.has_api_key()
            ),
        })
    }
}

/// Lightweight LLM fallback implementing [`DecisionSlot`] by delegating to a
/// [`GenerativeSlot`] when no dedicated System 1 decision model is configured.
pub struct LightweightLlmDecisionSlot {
    generative: Arc<dyn GenerativeSlot>,
    provider_label: String,
}

impl fmt::Debug for LightweightLlmDecisionSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LightweightLlmDecisionSlot")
            .field("provider_label", &self.provider_label)
            .finish_non_exhaustive()
    }
}

impl LightweightLlmDecisionSlot {
    pub fn new(generative: Arc<dyn GenerativeSlot>) -> Self {
        let provider_label =
            format!("llm-fallback:{}", generative.provider_name());
        Self {
            generative,
            provider_label,
        }
    }
}

impl DecisionSlot for LightweightLlmDecisionSlot {
    fn kind(&self) -> DecisionBackendKind {
        DecisionBackendKind::LightweightLlmFallback
    }

    fn provider_name(&self) -> &str {
        &self.provider_label
    }

    fn classify(
        &self,
        input: &DecisionInput,
    ) -> Result<DecisionOutput, AiError> {
        let prompt = StructuredPromptRequest {
            system_instruction: "Classify email category and urgency."
                .to_owned(),
            from_email: input.from_email.clone(),
            subject: input.subject.clone(),
            body_preview: input.body_preview.clone(),
            max_output_tokens: 128,
        };
        let response = self.generative.generate_structured(&prompt)?;
        Ok(DecisionOutput {
            is_spam: response.category_id == "spam",
            is_verification: response.category_id == "verification",
            merge_eligible: response.urgency == Urgency::Digest,
            category_id: response.category_id,
            urgency: response.urgency,
            confidence: response.confidence,
            latency_ms: response.latency_ms,
            provider_name: self.provider_label.clone(),
            prompt_tokens: response.prompt_tokens,
            completion_tokens: response.completion_tokens,
        })
    }

    fn health_check(&self) -> Result<SlotHealth, AiError> {
        Ok(SlotHealth {
            provider_name: self.provider_label.clone(),
            healthy: true,
            latency_ms: 0,
            detail: "delegating to lightweight generative slot".to_owned(),
        })
    }
}
