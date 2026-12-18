//! Direct API System 2 generative backend (`OpenAI`, `Anthropic`,
//! `OpenAI-Compatible`, and `Ollama`) backed by `ai-dock`.

use std::time::Duration;

use ai_dock::{
    ApiProtocol, IsolationPolicy, PermissionPolicy, ProbeOptions,
    ProviderProfile, SessionMode, TaskDispatch, TaskInput,
};

use super::dock_bridge::{
    bridge_cancel_token, map_dock_error, shared_ai_dock, tokens_u32,
};
use super::{
    DirectApiConfig, DirectApiProtocol, DiscoveredModel, GenerativeSlot,
    ModelLatencyResult, RawPromptResponse, StructuredPromptRequest,
    StructuredPromptResponse, extract_structured_triage_json,
};
use crate::error::AiError;
use crate::http::{CancelToken, redact_secret, run_async_blocking};
use crate::retry::{
    DEFAULT_AI_RETRY_BASE_DELAY, DEFAULT_AI_RETRY_MAX_DELAY, RetryPolicy,
    run_with_retry,
};

/// Direct API System 2 generative slot backed by `ai-dock`'s `AdkRuntime`.
#[derive(Clone, Debug)]
pub struct DirectApiSlot {
    config: DirectApiConfig,
}

/// Backward-compatible alias for [`DirectApiSlot`].
pub type DirectApiBackend = DirectApiSlot;

impl DirectApiSlot {
    #[must_use]
    pub const fn new(config: DirectApiConfig) -> Self {
        Self { config }
    }

    #[must_use]
    pub const fn config(&self) -> &DirectApiConfig {
        &self.config
    }

    const fn retry_policy(&self) -> RetryPolicy {
        RetryPolicy {
            max_retries: self.config.max_retries,
            base_delay: DEFAULT_AI_RETRY_BASE_DELAY,
            max_delay: DEFAULT_AI_RETRY_MAX_DELAY,
        }
    }

    const fn preset_id(&self) -> &'static str {
        match self.config.protocol {
            DirectApiProtocol::OpenAi => "openai",
            DirectApiProtocol::Anthropic => "anthropic",
            DirectApiProtocol::OpenAiCompatible => "custom",
            DirectApiProtocol::Ollama => "ollama",
            DirectApiProtocol::LocalLlm => "tuulik-local",
        }
    }

    const fn api_protocol(&self) -> ApiProtocol {
        match self.config.protocol {
            DirectApiProtocol::Anthropic => ApiProtocol::Anthropic,
            DirectApiProtocol::OpenAi
            | DirectApiProtocol::OpenAiCompatible
            | DirectApiProtocol::Ollama
            | DirectApiProtocol::LocalLlm => ApiProtocol::OpenAi,
        }
    }

    const fn provider_label(&self) -> &'static str {
        match self.config.protocol {
            DirectApiProtocol::OpenAi => "OpenAI",
            DirectApiProtocol::Anthropic => "Anthropic",
            DirectApiProtocol::OpenAiCompatible => "OpenAI-Compatible",
            DirectApiProtocol::Ollama => "Ollama",
            DirectApiProtocol::LocalLlm => "Tuulik Local LLM",
        }
    }

    fn secret_opt(&self) -> Option<&str> {
        let key = self.config.api_key();
        (!key.is_empty()).then_some(key)
    }

    fn require_key_if_needed(&self) -> Result<(), AiError> {
        if !matches!(
            self.config.protocol,
            DirectApiProtocol::Ollama | DirectApiProtocol::LocalLlm
        ) && self.config.api_key().trim().is_empty()
        {
            return Err(AiError::InvalidConfig(format!(
                "{} API key must not be empty",
                self.provider_label()
            )));
        }
        Ok(())
    }

    fn sanitize_err(&self, err: AiError) -> AiError {
        let secret = self.secret_opt();
        match err {
            AiError::Unavailable { provider, reason } => AiError::Unavailable {
                provider,
                reason: redact_secret(&reason, secret),
            },
            AiError::HttpStatus {
                provider,
                status,
                reason,
                retryable,
            } => AiError::HttpStatus {
                provider,
                status,
                reason: redact_secret(&reason, secret),
                retryable,
            },
            AiError::RateLimited {
                provider,
                retry_after_ms,
                reason,
            } => AiError::RateLimited {
                provider,
                retry_after_ms,
                reason: redact_secret(&reason, secret),
            },
            AiError::StreamDisconnected { provider, reason } => {
                AiError::StreamDisconnected {
                    provider,
                    reason: redact_secret(&reason, secret),
                }
            }
            AiError::InvalidConfig(msg) => {
                AiError::InvalidConfig(redact_secret(&msg, secret))
            }
            AiError::InvalidResponse(msg) => {
                AiError::InvalidResponse(redact_secret(&msg, secret))
            }
            AiError::SecurityRejected(msg) => {
                AiError::SecurityRejected(redact_secret(&msg, secret))
            }
            other @ (AiError::ResponseTruncated { .. }
            | AiError::Timeout { .. }
            | AiError::Cancelled) => other,
        }
    }

    fn build_profile(&self, model_override: Option<&str>) -> ProviderProfile {
        let chosen = model_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.config.model_id.trim());
        let model = (!chosen.is_empty()).then(|| chosen.to_owned());
        let api_key = (!self.config.api_key().trim().is_empty())
            .then(|| self.config.api_key().to_owned());

        let trimmed_url = self.config.base_url.trim();
        let base_url_override = if self.config.protocol
            == DirectApiProtocol::LocalLlm
            && trimmed_url == tuulik_core::DEFAULT_LOCAL_LLM_ENDPOINT
        {
            None
        } else {
            Some(trimmed_url.to_owned())
        };

        ProviderProfile::AdkApi {
            preset_id: self.preset_id().to_owned(),
            protocol_override: Some(self.api_protocol()),
            base_url_override,
            api_key,
            model,
            extra_headers: Vec::new(),
        }
    }

    fn inference_timeout(&self) -> Duration {
        let millis = if self.config.explicit_timeout_override {
            self.config.timeout_ms.max(50)
        } else {
            self.config
                .stream_idle_timeout_ms
                .max(self.config.timeout_ms)
                .max(50)
        };
        Duration::from_millis(millis)
    }

    fn control_timeout(&self) -> Duration {
        Duration::from_millis(self.config.timeout_ms.max(50))
    }

    /// Asynchronously invoke the configured Direct API provider and return raw
    /// assistant text + token metrics without running structured triage JSON
    /// extraction.
    pub async fn generate_raw_async(
        &self,
        request: &StructuredPromptRequest,
        model_override: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<RawPromptResponse, AiError> {
        self.generate_raw_inner(request, model_override, cancel, true)
            .await
    }

    async fn generate_raw_inner(
        &self,
        request: &StructuredPromptRequest,
        model_override: Option<&str>,
        cancel: &CancelToken,
        allow_reasoning_only: bool,
    ) -> Result<RawPromptResponse, AiError> {
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }
        self.require_key_if_needed()?;

        let chosen = model_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.config.model_id.trim());
        if chosen.is_empty() {
            return Err(AiError::InvalidConfig(
                "direct API model_id must not be empty".to_owned(),
            ));
        }

        let dock = shared_ai_dock()?;
        let profile = self.build_profile(Some(chosen));
        let user_prompt = request.render_user_prompt();
        let timeout = self.inference_timeout();
        let max_output_tokens = request.max_output_tokens.map(|n| n.max(32));
        let provider = self.provider_name();
        let secret = self.secret_opt();

        let res = run_with_retry(self.retry_policy(), cancel, |_attempt| {
            let dock_ref = dock;
            let profile_owned = profile.clone();
            let system = request.system_instruction.as_str();
            let input_text = user_prompt.clone();
            async move {
                let (dock_cancel, _guard) = bridge_cancel_token(cancel);
                let mut task = TaskDispatch::new("tuulik_inference", system)
                    .with_input(TaskInput::text(input_text))
                    .with_isolation(IsolationPolicy::Isolated)
                    .with_permissions(PermissionPolicy::DenyAll)
                    .with_session_mode(SessionMode::OneShot)
                    .with_timeout(timeout)
                    .with_cancel(dock_cancel);
                if let Some(tokens) = max_output_tokens {
                    task = task.with_max_output_tokens(tokens);
                }

                dock_ref
                    .dispatch(&profile_owned, task)
                    .await
                    .map_err(|err| map_dock_error(err, provider, secret))
            }
        })
        .await?;

        let (prompt_tokens, completion_tokens) = tokens_u32(res.usage);
        let latency_ms = u32::try_from(res.latency_ms).unwrap_or(u32::MAX);

        if !res.text.trim().is_empty() {
            return Ok(RawPromptResponse {
                raw_text: res.text,
                prompt_tokens,
                completion_tokens,
                latency_ms,
            });
        }

        let reasoning = res.reasoning.unwrap_or_default();
        let has_reasoning = !reasoning.trim().is_empty();
        if let Some(reason) = res.finish_reason.as_deref()
            && matches!(reason, "max_tokens" | "length")
        {
            return Err(AiError::ResponseTruncated {
                provider: provider.to_owned(),
                finish_reason: reason.to_owned(),
                reasoning_only: has_reasoning,
            });
        }

        if allow_reasoning_only && has_reasoning {
            return Ok(RawPromptResponse {
                raw_text: reasoning,
                prompt_tokens,
                completion_tokens,
                latency_ms,
            });
        }

        Err(AiError::InvalidResponse(format!(
            "{} returned an empty response body",
            self.provider_label()
        )))
    }

    /// Asynchronously invoke the configured Direct API provider and parse its
    /// structured triage JSON output.
    pub async fn generate_structured_async(
        &self,
        request: &StructuredPromptRequest,
        model_override: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<StructuredPromptResponse, AiError> {
        let raw = self
            .generate_raw_async(request, model_override, cancel)
            .await?;
        let parsed = extract_structured_triage_json(&raw.raw_text)
            .map_err(|err| self.sanitize_err(err))?;

        Ok(StructuredPromptResponse {
            category_id: parsed.category_id,
            urgency: parsed.urgency,
            summary: parsed.summary,
            confidence: parsed.confidence,
            prompt_tokens: raw.prompt_tokens,
            completion_tokens: raw.completion_tokens,
            latency_ms: raw.latency_ms,
        })
    }

    /// Asynchronously query the provider's model catalog endpoint.
    pub async fn list_models_async(
        &self,
        cancel: &CancelToken,
    ) -> Result<Vec<DiscoveredModel>, AiError> {
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }
        self.require_key_if_needed()?;

        let dock = shared_ai_dock()?;
        let profile = self.build_profile(None);
        let (dock_cancel, _guard) = bridge_cancel_token(cancel);
        let opts = ProbeOptions::default()
            .with_timeout(self.control_timeout())
            .with_cancel(dock_cancel);

        let discovery = dock
            .discover_models_with_options(&profile, opts)
            .await
            .map_err(|err| {
                map_dock_error(err, self.provider_name(), self.secret_opt())
            })?;

        let mut models: Vec<DiscoveredModel> = discovery
            .models
            .into_iter()
            .map(|entry| DiscoveredModel {
                id: entry.id,
                display_name: entry.label,
            })
            .collect();

        if models.is_empty()
            && self.config.protocol != DirectApiProtocol::LocalLlm
            && !self.config.model_id.trim().is_empty()
        {
            let fallback = self.config.model_id.trim().to_owned();
            models.push(DiscoveredModel {
                id: fallback.clone(),
                display_name: fallback,
            });
        }

        Ok(models)
    }

    /// Asynchronously measure request round-trip latency for `model_id` using a
    /// minimal 1-token chat completion request.
    pub async fn benchmark_latency_async(
        &self,
        model_id: &str,
        cancel: &CancelToken,
    ) -> Result<ModelLatencyResult, AiError> {
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }
        self.require_key_if_needed()?;

        let target = model_id.trim();
        let resolved_model = if target.is_empty() {
            self.config.model_id.trim()
        } else {
            target
        };
        if resolved_model.is_empty() {
            return Err(AiError::InvalidConfig(
                "direct API benchmark model_id must not be empty".to_owned(),
            ));
        }

        let dock = shared_ai_dock()?;
        let profile = self.build_profile(Some(resolved_model));
        let (dock_cancel, _guard) = bridge_cancel_token(cancel);
        let model_owned = resolved_model.to_owned();
        let fut = dock.benchmark_models(
            &profile,
            std::slice::from_ref(&model_owned),
            1,
            Some(&dock_cancel),
            |_| {},
        );

        let results = if self.config.explicit_timeout_override {
            let timeout = self.control_timeout();
            tokio::time::timeout(timeout, fut).await.map_err(|_| {
                AiError::Timeout {
                    timeout_ms: u64::try_from(timeout.as_millis())
                        .unwrap_or(u64::MAX),
                }
            })?
        } else {
            fut.await
        };

        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }

        let Some(first) = results.into_iter().next() else {
            return Err(AiError::Unavailable {
                provider: self.provider_name().to_owned(),
                reason: "model latency benchmark returned no result".to_owned(),
            });
        };

        if first.ok {
            return Ok(ModelLatencyResult {
                model_id: first.model,
                latency_ms: u32::try_from(first.elapsed_ms).unwrap_or(u32::MAX),
            });
        }

        let detail = redact_secret(&first.detail, self.secret_opt());
        let lower = detail.to_ascii_lowercase();
        if lower.contains("cancel") {
            return Err(AiError::Cancelled);
        }
        if lower.contains("timed out") || lower.contains("timeout") {
            return Err(AiError::Timeout {
                timeout_ms: self.config.timeout_ms.max(50),
            });
        }

        Err(AiError::Unavailable {
            provider: self.provider_name().to_owned(),
            reason: if detail.is_empty() {
                "latency probe failed".to_owned()
            } else {
                detail
            },
        })
    }
}

impl GenerativeSlot for DirectApiSlot {
    fn provider_name(&self) -> &str {
        self.preset_id()
    }

    fn generate_structured(
        &self,
        request: &StructuredPromptRequest,
    ) -> Result<StructuredPromptResponse, AiError> {
        let slot = self.clone();
        let owned = request.clone();
        run_async_blocking(async move {
            slot.generate_structured_async(&owned, None, &CancelToken::new())
                .await
        })
    }

    fn generate_raw_with_cancel(
        &self,
        request: &StructuredPromptRequest,
        cancel: &CancelToken,
    ) -> Result<RawPromptResponse, AiError> {
        let slot = self.clone();
        let owned = request.clone();
        let cancel_owned = cancel.clone();
        run_async_blocking(async move {
            slot.generate_raw_async(&owned, None, &cancel_owned).await
        })
    }

    fn generate_text_with_cancel(
        &self,
        request: &StructuredPromptRequest,
        cancel: &CancelToken,
    ) -> Result<RawPromptResponse, AiError> {
        let slot = self.clone();
        let owned = request.clone();
        let cancel_owned = cancel.clone();
        run_async_blocking(async move {
            slot.generate_raw_inner(&owned, None, &cancel_owned, false)
                .await
        })
    }

    fn supports_parallel_batch(&self) -> bool {
        true
    }

    fn list_models(&self) -> Result<Vec<DiscoveredModel>, AiError> {
        let slot = self.clone();
        run_async_blocking(async move {
            slot.list_models_async(&CancelToken::new()).await
        })
    }

    fn benchmark_latency(
        &self,
        model_id: &str,
    ) -> Result<ModelLatencyResult, AiError> {
        let slot = self.clone();
        let owned = model_id.to_owned();
        run_async_blocking(async move {
            slot.benchmark_latency_async(&owned, &CancelToken::new())
                .await
        })
    }
}
