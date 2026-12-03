//! Unified [`AiRouter`] orchestrating [`DecisionSlot`] (System 1) and
//! [`GenerativeSlot`] (System 2) with automatic confidence escalation and
//! fallback (ADR-003).

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tuulik_core::{AiRoutingStatusDto, TriageSource, Urgency};

use crate::decision::{DecisionBackendKind, DecisionInput, DecisionSlot};
use crate::error::AiError;
use crate::generative::{GenerativeSlot, StructuredPromptRequest};

/// Default minimum System 1 confidence required to skip System 2 escalation.
pub const DEFAULT_CONFIDENCE_THRESHOLD: f32 = 0.85;

/// Explanation of which routing path produced a triage decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RoutePath {
    DecisionDirect,
    EscalatedLowConfidence,
    EscalatedNeedsSummary,
    FallbackDecisionFailed,
    FallbackNoDecisionSlot,
}

/// Final triage outcome produced by [`AiRouter::route_triage`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoutedTriageResult {
    pub category_id: String,
    pub urgency: Urgency,
    pub summary: Option<String>,
    pub confidence: f32,
    pub source: TriageSource,
    pub path: RoutePath,
    pub provider_name: String,
    pub latency_ms: u32,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
}

/// Unified multi-AI router combining System 1 (`DecisionSlot`) and System 2
/// (`GenerativeSlot`).
pub struct AiRouter {
    decision: Option<Arc<dyn DecisionSlot>>,
    generative: Arc<dyn GenerativeSlot>,
    confidence_threshold: f32,
}

impl fmt::Debug for AiRouter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AiRouter")
            .field("decision_provider", &self.decision_provider_name())
            .field("generative_provider", &self.generative.provider_name())
            .field("confidence_threshold", &self.confidence_threshold)
            .finish_non_exhaustive()
    }
}

impl AiRouter {
    /// Create a router with an optional dedicated `DecisionSlot` and a required
    /// `GenerativeSlot`. Non-finite thresholds (`NaN`, `±inf`) normalize to
    /// [`DEFAULT_CONFIDENCE_THRESHOLD`] before clamping to `[0.0, 1.0]`.
    pub fn new(
        decision: Option<Arc<dyn DecisionSlot>>,
        generative: Arc<dyn GenerativeSlot>,
        confidence_threshold: f32,
    ) -> Self {
        let normalized = if confidence_threshold.is_finite() {
            confidence_threshold.clamp(0.0, 1.0)
        } else {
            DEFAULT_CONFIDENCE_THRESHOLD
        };
        Self {
            decision,
            generative,
            confidence_threshold: normalized,
        }
    }

    /// Create a router with no dedicated System 1 model, routing directly
    /// through the generative slot once per request (`TriageSource::L2Llm`)
    /// without double-calling the LLM on low confidence or errors.
    pub fn with_lightweight_fallback(
        generative: Arc<dyn GenerativeSlot>,
    ) -> Self {
        Self::new(None, generative, DEFAULT_CONFIDENCE_THRESHOLD)
    }

    pub const fn confidence_threshold(&self) -> f32 {
        self.confidence_threshold
    }

    pub fn decision_provider_name(&self) -> String {
        self.decision.as_ref().map_or_else(
            || format!("llm-fallback:{}", self.generative.provider_name()),
            |slot| slot.provider_name().to_owned(),
        )
    }

    pub fn generative_provider_name(&self) -> &str {
        self.generative.provider_name()
    }

    /// Build the Day-1 `AiRoutingStatusDto` snapshot.
    pub fn routing_status(
        &self,
        l0_hit_rate_30d: f64,
        ai_calls_30d: u64,
    ) -> AiRoutingStatusDto {
        AiRoutingStatusDto {
            decision_provider: self.decision_provider_name(),
            generative_provider: self.generative.provider_name().to_owned(),
            l0_hit_rate_30d,
            ai_calls_30d,
        }
    }

    /// Route an email triage request through System 1 (`DecisionSlot`) and
    /// escalate or fall back to System 2 (`GenerativeSlot`) when needed.
    ///
    /// [`AiError::Cancelled`] is always propagated immediately.
    pub fn route_triage(
        &self,
        input: &DecisionInput,
    ) -> Result<RoutedTriageResult, AiError> {
        let Some(decision_slot) = &self.decision else {
            return self
                .call_generative(input, RoutePath::FallbackNoDecisionSlot);
        };

        if input.needs_deep_summary {
            return self
                .call_generative(input, RoutePath::EscalatedNeedsSummary);
        }

        let is_llm_fallback =
            decision_slot.kind() == DecisionBackendKind::LightweightLlmFallback;

        match decision_slot.classify(input) {
            Ok(out)
                if is_llm_fallback
                    || out.confidence >= self.confidence_threshold =>
            {
                Ok(RoutedTriageResult {
                    category_id: out.category_id,
                    urgency: out.urgency,
                    summary: None,
                    confidence: out.confidence,
                    source: if is_llm_fallback {
                        TriageSource::L2Llm
                    } else {
                        TriageSource::L1Decision
                    },
                    path: if is_llm_fallback {
                        RoutePath::FallbackNoDecisionSlot
                    } else {
                        RoutePath::DecisionDirect
                    },
                    provider_name: out.provider_name,
                    latency_ms: out.latency_ms,
                    prompt_tokens: out.prompt_tokens,
                    completion_tokens: out.completion_tokens,
                })
            }
            Ok(_) => {
                self.call_generative(input, RoutePath::EscalatedLowConfidence)
            }
            Err(AiError::Cancelled) => Err(AiError::Cancelled),
            Err(err) if is_llm_fallback => Err(err),
            Err(_) => {
                self.call_generative(input, RoutePath::FallbackDecisionFailed)
            }
        }
    }

    fn call_generative(
        &self,
        input: &DecisionInput,
        path: RoutePath,
    ) -> Result<RoutedTriageResult, AiError> {
        let req = StructuredPromptRequest {
            system_instruction:
                "Classify email category, urgency, and concise summary."
                    .to_owned(),
            from_email: input.from_email.clone(),
            subject: input.subject.clone(),
            body_preview: input.body_preview.clone(),
            max_output_tokens: 256,
        };
        let resp = self.generative.generate_structured(&req)?;
        Ok(RoutedTriageResult {
            category_id: resp.category_id,
            urgency: resp.urgency,
            summary: resp.summary,
            confidence: resp.confidence,
            source: TriageSource::L2Llm,
            path,
            provider_name: self.generative.provider_name().to_owned(),
            latency_ms: resp.latency_ms,
            prompt_tokens: resp.prompt_tokens,
            completion_tokens: resp.completion_tokens,
        })
    }
}
