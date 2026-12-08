//! Cross-platform Direct API [`GenerativeSlot`] implementation.
//!
//! Supports `OpenAI`, `Anthropic`, `OpenAI-compatible`, and `Ollama` over
//! pure-Rust HTTP/TLS with zero desktop, subprocess, or OpenSSL dependencies.

use std::time::{Duration, Instant};

use serde_json::Value;
use zeroize::Zeroizing;

use super::{
    DirectApiConfig, DirectApiProtocol, DiscoveredModel, GenerativeSlot,
    ModelLatencyResult, RawPromptResponse, StructuredPromptRequest,
    StructuredPromptResponse, extract_structured_triage_json,
};
use crate::error::AiError;
use crate::http::{
    CancelToken, HttpRequestPolicy, MAX_HTTP_RESPONSE_BYTES,
    join_endpoint_path, redact_secret, run_async_blocking, send_http_request,
};

const ANTHROPIC_VERSION: &str = "2023-06-01";

/// Cross-platform Direct API generative adapter (`OpenAI` / `Anthropic` /
/// `OpenAI-compatible` / `Ollama`).
#[derive(Clone, Debug)]
pub struct DirectApiSlot {
    config: DirectApiConfig,
    label: String,
}

/// Ergonomic alias for [`DirectApiSlot`].
pub type DirectApiBackend = DirectApiSlot;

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

    fn policy(&self) -> HttpRequestPolicy {
        HttpRequestPolicy {
            timeout: Duration::from_millis(self.config.timeout_ms.max(50)),
            loopback_only: false,
            require_https_for_remote: false,
            max_response_bytes: MAX_HTTP_RESPONSE_BYTES,
        }
    }

    fn require_key_if_needed(&self) -> Result<(), AiError> {
        if self.config.protocol != DirectApiProtocol::Ollama
            && !self.config.has_api_key()
        {
            return Err(AiError::InvalidConfig(
                "direct API key is required for non-Ollama providers"
                    .to_owned(),
            ));
        }
        Ok(())
    }

    fn sanitize_err(&self, err: AiError) -> AiError {
        let secret = Some(self.config.api_key());
        match err {
            AiError::Unavailable { provider, reason } => AiError::Unavailable {
                provider,
                reason: redact_secret(&reason, secret),
            },
            AiError::InvalidResponse(msg) => {
                AiError::InvalidResponse(redact_secret(&msg, secret))
            }
            AiError::InvalidConfig(msg) => {
                AiError::InvalidConfig(redact_secret(&msg, secret))
            }
            AiError::SecurityRejected(msg) => {
                AiError::SecurityRejected(redact_secret(&msg, secret))
            }
            other => other,
        }
    }

    /// Asynchronously invoke the configured Direct API provider and return raw
    /// response text plus token usage metrics (enforcing Ollama JSON mode).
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
        ollama_json_format: bool,
    ) -> Result<RawPromptResponse, AiError> {
        self.require_key_if_needed()?;
        let model = model_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(self.config.model_id.as_str());
        if model.is_empty() {
            return Err(AiError::InvalidConfig(
                "direct API model_id must not be empty".to_owned(),
            ));
        }

        let user_prompt = request.render_user_prompt();
        let max_tokens = request.max_output_tokens.max(32);
        let started = Instant::now();

        let (raw_text, prompt_tokens, completion_tokens) =
            match self.config.protocol {
                DirectApiProtocol::OpenAi
                | DirectApiProtocol::OpenAiCompatible => {
                    self.call_openai_chat(
                        model,
                        &request.system_instruction,
                        &user_prompt,
                        max_tokens,
                        cancel,
                    )
                    .await?
                }
                DirectApiProtocol::Anthropic => {
                    self.call_anthropic_messages(
                        model,
                        &request.system_instruction,
                        &user_prompt,
                        max_tokens,
                        cancel,
                    )
                    .await?
                }
                DirectApiProtocol::Ollama => {
                    self.call_ollama_chat_inner(
                        model,
                        &request.system_instruction,
                        &user_prompt,
                        ollama_json_format,
                        cancel,
                    )
                    .await?
                }
            };

        let latency_ms =
            u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
        Ok(RawPromptResponse {
            raw_text,
            prompt_tokens,
            completion_tokens,
            latency_ms,
        })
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
        self.require_key_if_needed()?;
        let base = self.config.base_url.trim().trim_end_matches('/');

        match self.config.protocol {
            DirectApiProtocol::OpenAi | DirectApiProtocol::OpenAiCompatible => {
                let url = join_endpoint_path(base, "/models");
                let auth = Zeroizing::new(format!(
                    "Bearer {}",
                    self.config.api_key().trim()
                ));
                let resp = send_http_request(
                    &self.label,
                    "GET",
                    &url,
                    &[("Authorization", auth.as_str())],
                    None,
                    self.policy(),
                    cancel,
                )
                .await
                .map_err(|err| self.sanitize_err(err))?;
                if !(200..=299).contains(&resp.status) {
                    return Err(AiError::Unavailable {
                        provider: self.label.clone(),
                        reason: format!(
                            "HTTP {} from models endpoint",
                            resp.status
                        ),
                    });
                }
                Ok(parse_openai_models(&resp.body, &self.config.model_id))
            }
            DirectApiProtocol::Anthropic => {
                let url = if base.ends_with("/v1") {
                    join_endpoint_path(base, "/models")
                } else {
                    join_endpoint_path(base, "/v1/models")
                };
                let resp = send_http_request(
                    &self.label,
                    "GET",
                    &url,
                    &[
                        ("x-api-key", self.config.api_key().trim()),
                        ("anthropic-version", ANTHROPIC_VERSION),
                    ],
                    None,
                    self.policy(),
                    cancel,
                )
                .await
                .map_err(|err| self.sanitize_err(err))?;
                if !(200..=299).contains(&resp.status) {
                    return Err(AiError::Unavailable {
                        provider: self.label.clone(),
                        reason: format!(
                            "HTTP {} from Anthropic models endpoint",
                            resp.status
                        ),
                    });
                }
                Ok(parse_openai_models(&resp.body, &self.config.model_id))
            }
            DirectApiProtocol::Ollama => {
                let url = join_endpoint_path(base, "/api/tags");
                let resp = send_http_request(
                    &self.label,
                    "GET",
                    &url,
                    &[],
                    None,
                    self.policy(),
                    cancel,
                )
                .await?;
                if !(200..=299).contains(&resp.status) {
                    return Err(AiError::Unavailable {
                        provider: self.label.clone(),
                        reason: format!(
                            "HTTP {} from Ollama tags endpoint",
                            resp.status
                        ),
                    });
                }
                Ok(parse_ollama_models(&resp.body, &self.config.model_id))
            }
        }
    }

    /// Measure true round-trip latency against the provider for `model_id`
    /// using a lightweight connectivity completion (tolerant of reasoning /
    /// thinking models such as `mimo-v2.6-flash` without demanding full
    /// 4-field triage JSON in the ping step).
    pub async fn benchmark_latency_async(
        &self,
        model_id: &str,
        cancel: &CancelToken,
    ) -> Result<ModelLatencyResult, AiError> {
        self.require_key_if_needed()?;
        let model = if model_id.trim().is_empty() {
            self.config.model_id.as_str()
        } else {
            model_id.trim()
        };
        if model.is_empty() {
            return Err(AiError::InvalidConfig(
                "direct API model_id must not be empty".to_owned(),
            ));
        }
        let started = Instant::now();
        let system_prompt =
            "You are a connectivity check. Reply briefly with OK.";
        let user_prompt = "ping";
        let (reply, _, _) = match self.config.protocol {
            DirectApiProtocol::OpenAi | DirectApiProtocol::OpenAiCompatible => {
                self.call_openai_chat_inner(
                    model,
                    system_prompt,
                    user_prompt,
                    256,
                    cancel,
                    true,
                )
                .await?
            }
            DirectApiProtocol::Anthropic => {
                self.call_anthropic_messages(
                    model,
                    system_prompt,
                    user_prompt,
                    256,
                    cancel,
                )
                .await?
            }
            DirectApiProtocol::Ollama => {
                self.call_ollama_chat_inner(
                    model,
                    system_prompt,
                    user_prompt,
                    false,
                    cancel,
                )
                .await?
            }
        };
        if reply.trim().is_empty() {
            return Err(AiError::InvalidResponse(
                "provider returned empty connectivity probe response"
                    .to_owned(),
            ));
        }
        let latency_ms =
            u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
        Ok(ModelLatencyResult {
            model_id: model.to_owned(),
            latency_ms,
        })
    }

    async fn call_openai_chat(
        &self,
        model: &str,
        system_instruction: &str,
        user_prompt: &str,
        max_tokens: u32,
        cancel: &CancelToken,
    ) -> Result<(String, u32, u32), AiError> {
        self.call_openai_chat_inner(
            model,
            system_instruction,
            user_prompt,
            max_tokens,
            cancel,
            false,
        )
        .await
    }

    async fn call_openai_chat_inner(
        &self,
        model: &str,
        system_instruction: &str,
        user_prompt: &str,
        max_tokens: u32,
        cancel: &CancelToken,
        allow_reasoning_only: bool,
    ) -> Result<(String, u32, u32), AiError> {
        let base = self.config.base_url.trim().trim_end_matches('/');
        let url = join_endpoint_path(base, "/chat/completions");
        let payload = serde_json::json!({
            "model": model,
            "messages": [
                { "role": "system", "content": system_instruction },
                { "role": "user", "content": user_prompt }
            ],
            "max_tokens": max_tokens,
            "temperature": 0.0
        });
        let body = serde_json::to_vec(&payload).map_err(|err| {
            AiError::InvalidConfig(format!(
                "failed to serialize OpenAI request: {err}"
            ))
        })?;
        let auth =
            Zeroizing::new(format!("Bearer {}", self.config.api_key().trim()));
        let resp = send_http_request(
            &self.label,
            "POST",
            &url,
            &[
                ("Content-Type", "application/json"),
                ("Authorization", auth.as_str()),
            ],
            Some(&body),
            self.policy(),
            cancel,
        )
        .await
        .map_err(|err| self.sanitize_err(err))?;

        if !(200..=299).contains(&resp.status) {
            return Err(AiError::Unavailable {
                provider: self.label.clone(),
                reason: format!("HTTP {} from chat completions", resp.status),
            });
        }
        let val: Value = serde_json::from_str(&resp.body).map_err(|err| {
            AiError::InvalidResponse(format!(
                "invalid OpenAI JSON envelope: {err}"
            ))
        })?;
        let message = val.pointer("/choices/0/message").ok_or_else(|| {
            AiError::InvalidResponse(
                "OpenAI response missing choices[0].message".to_owned(),
            )
        })?;
        let content =
            extract_openai_message_text(message, allow_reasoning_only)
                .ok_or_else(|| {
                    AiError::InvalidResponse(
                        "OpenAI response missing choices[0].message.content"
                            .to_owned(),
                    )
                })?;
        let prompt_tokens = val
            .pointer("/usage/prompt_tokens")
            .and_then(Value::as_u64)
            .map_or(0, |v| u32::try_from(v).unwrap_or(u32::MAX));
        let completion_tokens = val
            .pointer("/usage/completion_tokens")
            .and_then(Value::as_u64)
            .map_or(0, |v| u32::try_from(v).unwrap_or(u32::MAX));
        Ok((content, prompt_tokens, completion_tokens))
    }

    async fn call_anthropic_messages(
        &self,
        model: &str,
        system_instruction: &str,
        user_prompt: &str,
        max_tokens: u32,
        cancel: &CancelToken,
    ) -> Result<(String, u32, u32), AiError> {
        let base = self.config.base_url.trim().trim_end_matches('/');
        let url = if base.ends_with("/v1") {
            join_endpoint_path(base, "/messages")
        } else {
            join_endpoint_path(base, "/v1/messages")
        };
        let payload = serde_json::json!({
            "model": model,
            "max_tokens": max_tokens,
            "system": system_instruction,
            "messages": [
                { "role": "user", "content": user_prompt }
            ]
        });
        let body = serde_json::to_vec(&payload).map_err(|err| {
            AiError::InvalidConfig(format!(
                "failed to serialize Anthropic request: {err}"
            ))
        })?;
        let resp = send_http_request(
            &self.label,
            "POST",
            &url,
            &[
                ("Content-Type", "application/json"),
                ("x-api-key", self.config.api_key().trim()),
                ("anthropic-version", ANTHROPIC_VERSION),
            ],
            Some(&body),
            self.policy(),
            cancel,
        )
        .await
        .map_err(|err| self.sanitize_err(err))?;

        if !(200..=299).contains(&resp.status) {
            return Err(AiError::Unavailable {
                provider: self.label.clone(),
                reason: format!("HTTP {} from Anthropic messages", resp.status),
            });
        }
        let val: Value = serde_json::from_str(&resp.body).map_err(|err| {
            AiError::InvalidResponse(format!(
                "invalid Anthropic JSON envelope: {err}"
            ))
        })?;
        let text = val
            .get("content")
            .and_then(Value::as_array)
            .and_then(|blocks| {
                let mut combined = String::new();
                for block in blocks {
                    if let Some(part) =
                        block.get("text").and_then(Value::as_str)
                    {
                        combined.push_str(part);
                    }
                }
                (!combined.is_empty()).then_some(combined)
            })
            .ok_or_else(|| {
                AiError::InvalidResponse(
                    "Anthropic response missing text content block".to_owned(),
                )
            })?;
        let prompt_tokens = val
            .pointer("/usage/input_tokens")
            .and_then(Value::as_u64)
            .map_or(0, |v| u32::try_from(v).unwrap_or(u32::MAX));
        let completion_tokens = val
            .pointer("/usage/output_tokens")
            .and_then(Value::as_u64)
            .map_or(0, |v| u32::try_from(v).unwrap_or(u32::MAX));
        Ok((text, prompt_tokens, completion_tokens))
    }

    async fn call_ollama_chat_inner(
        &self,
        model: &str,
        system_instruction: &str,
        user_prompt: &str,
        json_format: bool,
        cancel: &CancelToken,
    ) -> Result<(String, u32, u32), AiError> {
        let base = self.config.base_url.trim().trim_end_matches('/');
        let url = join_endpoint_path(base, "/api/chat");
        let mut payload = serde_json::json!({
            "model": model,
            "stream": false,
            "messages": [
                { "role": "system", "content": system_instruction },
                { "role": "user", "content": user_prompt }
            ]
        });
        if json_format && let Some(obj) = payload.as_object_mut() {
            obj.insert("format".to_owned(), serde_json::json!("json"));
        }
        let body = serde_json::to_vec(&payload).map_err(|err| {
            AiError::InvalidConfig(format!(
                "failed to serialize Ollama request: {err}"
            ))
        })?;
        let resp = send_http_request(
            &self.label,
            "POST",
            &url,
            &[("Content-Type", "application/json")],
            Some(&body),
            self.policy(),
            cancel,
        )
        .await?;

        if !(200..=299).contains(&resp.status) {
            return Err(AiError::Unavailable {
                provider: self.label.clone(),
                reason: format!("HTTP {} from Ollama /api/chat", resp.status),
            });
        }
        let val: Value = serde_json::from_str(&resp.body).map_err(|err| {
            AiError::InvalidResponse(format!(
                "invalid Ollama JSON envelope: {err}"
            ))
        })?;
        let content = val
            .pointer("/message/content")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AiError::InvalidResponse(
                    "Ollama response missing message.content".to_owned(),
                )
            })?
            .to_owned();
        let prompt_tokens = val
            .get("prompt_eval_count")
            .and_then(Value::as_u64)
            .map_or(0, |v| u32::try_from(v).unwrap_or(u32::MAX));
        let completion_tokens = val
            .get("eval_count")
            .and_then(Value::as_u64)
            .map_or(0, |v| u32::try_from(v).unwrap_or(u32::MAX));
        Ok((content, prompt_tokens, completion_tokens))
    }
}

impl GenerativeSlot for DirectApiSlot {
    fn provider_name(&self) -> &str {
        &self.label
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
        self.config.protocol != DirectApiProtocol::Ollama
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

fn parse_openai_models(
    body: &str,
    fallback_model: &str,
) -> Vec<DiscoveredModel> {
    let mut out = Vec::new();
    if let Ok(val) = serde_json::from_str::<Value>(body)
        && let Some(data) = val.get("data").and_then(Value::as_array)
    {
        for item in data {
            if let Some(id) = item.get("id").and_then(Value::as_str) {
                let display_name = item
                    .get("display_name")
                    .and_then(Value::as_str)
                    .unwrap_or(id)
                    .to_owned();
                out.push(DiscoveredModel {
                    id: id.to_owned(),
                    display_name,
                });
            }
        }
    }
    if out.is_empty() && !fallback_model.trim().is_empty() {
        out.push(DiscoveredModel {
            id: fallback_model.to_owned(),
            display_name: fallback_model.to_owned(),
        });
    }
    out
}

fn parse_ollama_models(
    body: &str,
    fallback_model: &str,
) -> Vec<DiscoveredModel> {
    let mut out = Vec::new();
    if let Ok(val) = serde_json::from_str::<Value>(body)
        && let Some(models) = val.get("models").and_then(Value::as_array)
    {
        for item in models {
            if let Some(name) = item.get("name").and_then(Value::as_str) {
                out.push(DiscoveredModel {
                    id: name.to_owned(),
                    display_name: name.to_owned(),
                });
            }
        }
    }
    if out.is_empty() && !fallback_model.trim().is_empty() {
        out.push(DiscoveredModel {
            id: fallback_model.to_owned(),
            display_name: fallback_model.to_owned(),
        });
    }
    out
}

fn extract_openai_message_text(
    message: &Value,
    allow_reasoning_only: bool,
) -> Option<String> {
    if let Some(content) = message.get("content") {
        if let Some(s) = content.as_str()
            && !s.trim().is_empty()
        {
            return Some(s.to_owned());
        }
        if let Some(parts) = content.as_array() {
            let mut combined = String::new();
            for part in parts {
                if let Some(text) = part.get("text").and_then(Value::as_str) {
                    combined.push_str(text);
                } else if let Some(text) = part.as_str() {
                    combined.push_str(text);
                }
            }
            if !combined.trim().is_empty() {
                return Some(combined);
            }
        }
    }
    if allow_reasoning_only {
        for key in ["reasoning_content", "reasoning"] {
            if let Some(s) = message.get(key).and_then(Value::as_str)
                && !s.trim().is_empty()
            {
                return Some(s.to_owned());
            }
        }
    }
    if let Some(s) = message.get("content").and_then(Value::as_str) {
        return Some(s.to_owned());
    }
    None
}
