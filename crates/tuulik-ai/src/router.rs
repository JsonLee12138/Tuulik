//! Unified [`AiRouter`] orchestrating [`DecisionSlot`] (System 1) and
//! [`GenerativeSlot`] (System 2) with automatic confidence escalation,
//! bounded L2 prompt injection, and smooth degradation (ADR-003).

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tracing::warn;
use tuulik_core::{
    AiEngineConfigDto, AiRoutingStatusDto, DecisionSlotProvider,
    GenerativeSlotProvider, LazyCredentialStore, SecretString, TriageSource,
    Urgency,
};

use crate::benchmark::resolve_ai_api_key;
use crate::decision::{
    DecisionBackendKind, DecisionInput, DecisionSlot, JevApiConfig, JevApiSlot,
    LayaSidecarConfig, LayaSidecarSlot,
};
use crate::error::AiError;
use crate::generative::{
    DirectApiConfig, DirectApiProtocol, DirectApiSlot, GenerativeSlot,
    ParsedBatchTriageItem, RawPromptResponse, StructuredPromptRequest,
    extract_batch_triage_json,
};
use crate::http::CancelToken;
use crate::prompt_builder::BuiltL2Prompt;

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

    /// Build a live [`AiRouter`] from persisted [`AiEngineConfigDto`] and
    /// [`LazyCredentialStore`].
    ///
    /// If the optional System 1 `DecisionSlot` fails to initialize (for
    /// example, due to an invalid endpoint or missing credential), it degrades
    /// smoothly to `None` with a warning so System 2 (`GenerativeSlot`) still
    /// triages incoming mail.
    pub fn from_engine_config(
        config: &AiEngineConfigDto,
        credential_store: Option<&LazyCredentialStore>,
    ) -> Result<Self, AiError> {
        let decision_secret = if config.decision_slot.enabled
            && config.decision_slot.provider == DecisionSlotProvider::JevApi
        {
            match resolve_ai_api_key(
                credential_store,
                config.decision_slot.credential_id.as_deref(),
            ) {
                Ok(secret) => secret,
                Err(err) => {
                    warn!(
                        provider = config.decision_slot.provider.as_str(),
                        error = %err,
                        "decision slot credential resolution failed; degrading to generative slot"
                    );
                    None
                }
            }
        } else {
            None
        };

        let generative_secret = match config.generative_slot.provider {
            GenerativeSlotProvider::OpenAi
            | GenerativeSlotProvider::Anthropic
            | GenerativeSlotProvider::OpenAiCompatible
            | GenerativeSlotProvider::Ollama => resolve_ai_api_key(
                credential_store,
                config.generative_slot.credential_id.as_deref(),
            )?,
            GenerativeSlotProvider::LocalLlm
            | GenerativeSlotProvider::AiCli => None,
        };

        Self::from_engine_config_with_secrets(
            config,
            decision_secret.as_ref(),
            generative_secret.as_ref(),
        )
    }

    /// Build a live [`AiRouter`] using pre-resolved slot secrets (for callers
    /// that resolve credentials via `TuulikService::get_ai_credential_secret`,
    /// honoring `credential_metadata.service_namespace`).
    ///
    /// If initializing the optional `DecisionSlot` fails, logs a warning and
    /// degrades to `decision = None` so `GenerativeSlot` still runs.
    pub fn from_engine_config_with_secrets(
        config: &AiEngineConfigDto,
        decision_secret: Option<&SecretString>,
        generative_secret: Option<&SecretString>,
    ) -> Result<Self, AiError> {
        let decision: Option<Arc<dyn DecisionSlot>> = if !config
            .decision_slot
            .enabled
            || config.decision_slot.provider == DecisionSlotProvider::Disabled
        {
            None
        } else {
            match build_decision_slot(config, decision_secret) {
                Ok(slot) => slot,
                Err(err) => {
                    warn!(
                        provider = config.decision_slot.provider.as_str(),
                        error = %err,
                        "decision slot initialization failed; degrading to generative slot"
                    );
                    None
                }
            }
        };

        let generative: Arc<dyn GenerativeSlot> = match config
            .generative_slot
            .provider
        {
            GenerativeSlotProvider::OpenAi
            | GenerativeSlotProvider::Anthropic
            | GenerativeSlotProvider::OpenAiCompatible
            | GenerativeSlotProvider::Ollama
            | GenerativeSlotProvider::LocalLlm => {
                let proto = match config.generative_slot.provider {
                    GenerativeSlotProvider::OpenAi => DirectApiProtocol::OpenAi,
                    GenerativeSlotProvider::Anthropic => {
                        DirectApiProtocol::Anthropic
                    }
                    GenerativeSlotProvider::OpenAiCompatible => {
                        DirectApiProtocol::OpenAiCompatible
                    }
                    GenerativeSlotProvider::Ollama => DirectApiProtocol::Ollama,
                    GenerativeSlotProvider::LocalLlm => {
                        DirectApiProtocol::LocalLlm
                    }
                    GenerativeSlotProvider::AiCli => {
                        return Err(AiError::InvalidConfig(
                            "unexpected aiCli variant".to_owned(),
                        ));
                    }
                };
                let key = generative_secret
                    .map_or_else(String::new, |s| s.expose().to_owned());
                let cfg = DirectApiConfig::new(
                    proto,
                    config.generative_slot.endpoint.clone(),
                    config.generative_slot.model.clone(),
                    key,
                )?;
                Arc::new(DirectApiSlot::new(cfg))
            }
            GenerativeSlotProvider::AiCli => {
                build_ai_cli_slot_from_config(config)?
            }
        };

        Ok(Self::new(
            decision,
            generative,
            config.decision_slot.confidence_threshold as f32,
        ))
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

    /// Borrow the underlying configured [`GenerativeSlot`] for translation or
    /// auxiliary generation tasks.
    #[must_use]
    pub const fn generative_slot(&self) -> &Arc<dyn GenerativeSlot> {
        &self.generative
    }

    /// Generate free-form plain text through the configured L2
    /// [`GenerativeSlot`] while respecting cooperative cancellation, returning
    /// `(raw_response, provider_label)`.
    pub fn generate_raw_l2(
        &self,
        request: &StructuredPromptRequest,
        cancel: &CancelToken,
    ) -> Result<(RawPromptResponse, String), AiError> {
        let resp =
            self.generative.generate_text_with_cancel(request, cancel)?;
        Ok((resp, self.generative.provider_name().to_owned()))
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
            prompt_tokens_30d: 0,
            completion_tokens_30d: 0,
            total_tokens_30d: 0,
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
        self.route_triage_with_prompt(input, None)
    }

    /// Route an email triage request, using a pre-assembled bounded
    /// [`BuiltL2Prompt`] whenever System 2 (`GenerativeSlot`) is invoked.
    pub fn route_triage_with_prompt(
        &self,
        input: &DecisionInput,
        l2_prompt: Option<&BuiltL2Prompt>,
    ) -> Result<RoutedTriageResult, AiError> {
        let Some(decision_slot) = &self.decision else {
            return self.call_generative(
                input,
                l2_prompt,
                RoutePath::FallbackNoDecisionSlot,
            );
        };

        if input.needs_deep_summary {
            return self.call_generative(
                input,
                l2_prompt,
                RoutePath::EscalatedNeedsSummary,
            );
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
            Ok(_) => self.call_generative(
                input,
                l2_prompt,
                RoutePath::EscalatedLowConfidence,
            ),
            Err(AiError::Cancelled) => Err(AiError::Cancelled),
            Err(err) if is_llm_fallback => Err(err),
            Err(_) => self.call_generative(
                input,
                l2_prompt,
                RoutePath::FallbackDecisionFailed,
            ),
        }
    }

    /// Try fast System 1 (`DecisionSlot`) classification without escalating to
    /// System 2.
    ///
    /// Returns `Ok(None)` when no local decision slot is available, when deep
    /// summarization is requested, or when confidence is below threshold so
    /// callers can group remaining emails into a single System 2 batch call.
    pub fn try_decision_only(
        &self,
        input: &DecisionInput,
    ) -> Result<Option<RoutedTriageResult>, AiError> {
        let Some(decision_slot) = &self.decision else {
            return Ok(None);
        };
        if input.needs_deep_summary
            || decision_slot.kind()
                == DecisionBackendKind::LightweightLlmFallback
        {
            return Ok(None);
        }

        match decision_slot.classify(input) {
            Ok(out) if out.confidence >= self.confidence_threshold => {
                Ok(Some(RoutedTriageResult {
                    category_id: out.category_id,
                    urgency: out.urgency,
                    summary: None,
                    confidence: out.confidence,
                    source: TriageSource::L1Decision,
                    path: RoutePath::DecisionDirect,
                    provider_name: out.provider_name,
                    latency_ms: out.latency_ms,
                    prompt_tokens: out.prompt_tokens,
                    completion_tokens: out.completion_tokens,
                }))
            }
            Err(AiError::Cancelled) => Err(AiError::Cancelled),
            Ok(_) | Err(_) => Ok(None),
        }
    }

    /// Whether parallel L2 batch calls (`concurrency = 2`) are safe for the active
    /// generative provider.
    pub fn supports_parallel_batch(&self) -> bool {
        self.generative.supports_parallel_batch()
    }

    /// Execute a multi-email System 2 classification prompt with cooperative
    /// cancellation and parse its batch JSON array output.
    pub fn classify_batch_l2(
        &self,
        request: &StructuredPromptRequest,
        cancel: &CancelToken,
    ) -> Result<(Vec<ParsedBatchTriageItem>, u32, u32, u32, String), AiError>
    {
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }
        let raw = self.generative.generate_raw_with_cancel(request, cancel)?;
        let items = extract_batch_triage_json(&raw.raw_text)?;
        Ok((
            items,
            raw.prompt_tokens,
            raw.completion_tokens,
            raw.latency_ms,
            self.generative.provider_name().to_owned(),
        ))
    }

    fn call_generative(
        &self,
        input: &DecisionInput,
        l2_prompt: Option<&BuiltL2Prompt>,
        path: RoutePath,
    ) -> Result<RoutedTriageResult, AiError> {
        let req = match l2_prompt {
            Some(built) => StructuredPromptRequest {
                system_instruction: built.system_instruction.clone(),
                from_email: input.from_email.clone(),
                subject: input.subject.clone(),
                body_preview: String::new(),
                max_output_tokens: None,
                pre_rendered_user_prompt: Some(built.user_message.clone()),
            },
            None => StructuredPromptRequest {
                system_instruction:
                    "Classify email category, urgency, and concise summary."
                        .to_owned(),
                from_email: input.from_email.clone(),
                subject: input.subject.clone(),
                body_preview: input.body_preview.clone(),
                max_output_tokens: None,
                pre_rendered_user_prompt: None,
            },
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

fn build_decision_slot(
    config: &AiEngineConfigDto,
    decision_secret: Option<&SecretString>,
) -> Result<Option<Arc<dyn DecisionSlot>>, AiError> {
    match config.decision_slot.provider {
        DecisionSlotProvider::LayaLocal => {
            let slot = LayaSidecarSlot::new(LayaSidecarConfig {
                endpoint_url: config.decision_slot.endpoint.clone(),
                model_name: config.decision_slot.model.clone(),
                ..LayaSidecarConfig::default()
            })?;
            Ok(Some(Arc::new(slot)))
        }
        DecisionSlotProvider::JevApi => {
            let key = decision_secret
                .map_or_else(String::new, |s| s.expose().to_owned());
            let cfg = JevApiConfig::new(
                config.decision_slot.endpoint.clone(),
                config.decision_slot.model.clone(),
                key,
            )?;
            Ok(Some(Arc::new(JevApiSlot::new(cfg))))
        }
        DecisionSlotProvider::Disabled => Ok(None),
    }
}

#[cfg(feature = "ai-cli")]
fn build_ai_cli_slot_from_config(
    config: &AiEngineConfigDto,
) -> Result<Arc<dyn GenerativeSlot>, AiError> {
    use crate::generative::{AiCliConfig, AiCliSlot, AiCliTool};

    let tool =
        AiCliTool::from_core_preset(config.generative_slot.cli_preset.as_ref());
    let trimmed_model = config.generative_slot.model.trim();
    let slot = AiCliSlot::new(AiCliConfig {
        tool,
        binary_override: config.generative_slot.cli_command.clone(),
        model_id: (!trimmed_model.is_empty()).then(|| trimmed_model.to_owned()),
        extra_args: config.generative_slot.cli_extra_args.clone(),
    })?;
    Ok(Arc::new(slot))
}

#[cfg(not(feature = "ai-cli"))]
fn build_ai_cli_slot_from_config(
    _config: &AiEngineConfigDto,
) -> Result<Arc<dyn GenerativeSlot>, AiError> {
    Err(AiError::InvalidConfig(
        "local AI CLI provider requires desktop `ai-cli` feature".to_owned(),
    ))
}
