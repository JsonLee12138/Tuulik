//! System 1 decision slot (`DecisionSlot`) for millisecond-level email triage
//! (ADR-003).
//!
//! Supports local `Laya` HTTP/Sidecar (compatible with MLX / ONNX Runtime,
//! with optional feature-gated `ort-local` boundary), hosted `Jev` API, and
//! seamless fallback to a lightweight LLM via [`LightweightLlmDecisionSlot`].

pub mod jev;
pub mod laya;
#[cfg(feature = "ort-local")]
pub mod laya_onnx;

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tuulik_core::Urgency;

pub use self::jev::{JevApiConfig, JevApiSlot, JevBackend};
pub use self::laya::{
    LayaHttpSidecar, LayaSidecarConfig, LayaSidecarSlot,
    validate_loopback_http_url,
};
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

/// Optional in-process ONNX Runtime boundary (feature `ort-local`), reserved
/// so native `ort` bindings can plug in later without pulling heavy C++ deps
/// into default or Flutter mobile builds.
#[cfg(feature = "ort-local")]
pub mod ort_boundary {
    use super::{DecisionInput, DecisionOutput};
    use crate::error::AiError;

    /// In-process ONNX Runtime inference adapter boundary.
    pub trait LocalOnnxDecisionRunner: Send + Sync {
        fn model_id(&self) -> &str;
        fn infer(
            &self,
            input: &DecisionInput,
        ) -> Result<DecisionOutput, AiError>;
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
            max_output_tokens: None,
            pre_rendered_user_prompt: None,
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

#[derive(Deserialize)]
struct WireDecisionPayload {
    #[serde(alias = "categoryId", alias = "category_id", alias = "category")]
    category: Option<String>,
    urgency: Option<String>,
    #[serde(alias = "mergeEligible", alias = "merge_eligible")]
    merge_eligible: Option<bool>,
    #[serde(alias = "isSpam", alias = "is_spam")]
    is_spam: Option<bool>,
    #[serde(alias = "isVerification", alias = "is_verification")]
    is_verification: Option<bool>,
    confidence: Option<f32>,
}

/// Parse a structured JSON response from Laya or Jev into [`DecisionOutput`],
/// validating required fields and clamping finite confidence to `0.0..=1.0`.
pub(crate) fn parse_decision_json(
    raw_body: &str,
    provider_name: &str,
    latency_ms: u32,
) -> Result<DecisionOutput, AiError> {
    let parsed: WireDecisionPayload =
        serde_json::from_str(raw_body).map_err(|err| {
            AiError::InvalidResponse(format!(
                "invalid decision JSON from `{provider_name}`: {err}"
            ))
        })?;

    let category_id = parsed
        .category
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            AiError::InvalidResponse(
                "decision response missing `category`/`categoryId`".to_owned(),
            )
        })?;

    let urgency_raw = parsed
        .urgency
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .ok_or_else(|| {
            AiError::InvalidResponse(
                "decision response missing `urgency`".to_owned(),
            )
        })?;
    let urgency = Urgency::from_db(&urgency_raw).ok_or_else(|| {
        AiError::InvalidResponse(format!(
            "decision response returned invalid urgency `{urgency_raw}`"
        ))
    })?;

    let raw_conf = parsed.confidence.ok_or_else(|| {
        AiError::InvalidResponse(
            "decision response missing `confidence`".to_owned(),
        )
    })?;
    if !raw_conf.is_finite() {
        return Err(AiError::InvalidResponse(
            "decision response confidence must be finite".to_owned(),
        ));
    }
    let confidence = raw_conf.clamp(0.0, 1.0);

    let is_spam = parsed.is_spam.unwrap_or_else(|| category_id == "spam");
    let is_verification = parsed
        .is_verification
        .unwrap_or_else(|| category_id == "verification");
    let merge_eligible =
        parsed.merge_eligible.unwrap_or(urgency == Urgency::Digest);

    Ok(DecisionOutput {
        category_id,
        urgency,
        merge_eligible,
        is_spam,
        is_verification,
        confidence,
        latency_ms,
        provider_name: provider_name.to_owned(),
        prompt_tokens: 0,
        completion_tokens: 0,
    })
}

/// Extract model IDs from standard `/v1/models` or `{ "models": [...] }` JSON.
pub(crate) fn parse_model_list_json(raw_body: &str) -> Vec<String> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw_body) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(arr) = value.get("data").and_then(serde_json::Value::as_array) {
        for item in arr {
            if let Some(id) = item.get("id").and_then(serde_json::Value::as_str)
            {
                out.push(id.to_owned());
            }
        }
    } else if let Some(arr) =
        value.get("models").and_then(serde_json::Value::as_array)
    {
        for item in arr {
            if let Some(id) = item.as_str() {
                out.push(id.to_owned());
            } else if let Some(id) = item
                .get("id")
                .or_else(|| item.get("name"))
                .and_then(serde_json::Value::as_str)
            {
                out.push(id.to_owned());
            }
        }
    }
    out
}
