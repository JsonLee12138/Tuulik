//! Cross-platform Direct API [`GenerativeSlot`] implementation.
//!
//! Supports `OpenAI`, `Anthropic`, `OpenAI-compatible`, and `Ollama` over
//! pure-Rust HTTP/TLS with zero desktop, subprocess, or OpenSSL dependencies.

use std::time::{Duration, Instant};

use serde_json::{Map, Value};
use zeroize::Zeroizing;

use super::{
    DirectApiConfig, DirectApiProtocol, DiscoveredModel, GenerativeSlot,
    ModelLatencyResult, RawPromptResponse, StructuredPromptRequest,
    StructuredPromptResponse, extract_structured_triage_json,
};
use crate::error::AiError;
use crate::http::{
    CancelToken, HttpRequestPolicy, HttpResponse, MAX_HTTP_RESPONSE_BYTES,
    join_endpoint_path, redact_secret, run_async_blocking, send_http_request,
};
use crate::retry::{
    DEFAULT_AI_RETRY_BASE_DELAY, DEFAULT_AI_RETRY_MAX_DELAY, RetryPolicy,
    run_with_retry,
};

const ANTHROPIC_VERSION: &str = "2023-06-01";
const DEFAULT_ANTHROPIC_MAX_TOKENS: u32 = 8_192;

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

    /// Policy for bounded control-plane RPCs (`/models`, latency probe).
    fn rpc_policy(&self) -> HttpRequestPolicy {
        HttpRequestPolicy {
            timeout: Duration::from_millis(self.config.timeout_ms.max(50)),
            loopback_only: false,
            require_https_for_remote: false,
            max_response_bytes: MAX_HTTP_RESPONSE_BYTES,
            ..HttpRequestPolicy::default()
        }
    }

    /// Phased connect + per-read stream idle watchdog for AI inference (no
    /// total wall-clock ceiling unless `with_timeout_ms` explicitly overrode).
    fn inference_policy(&self) -> HttpRequestPolicy {
        if self.config.explicit_timeout_override {
            let t = Duration::from_millis(self.config.timeout_ms.max(50));
            return HttpRequestPolicy::streaming_inference(t, t);
        }
        let connect =
            Duration::from_millis(self.config.connect_timeout_ms.max(50));
        let idle =
            Duration::from_millis(self.config.stream_idle_timeout_ms.max(50));
        HttpRequestPolicy::streaming_inference(connect, idle)
    }

    const fn retry_policy(&self) -> RetryPolicy {
        RetryPolicy {
            max_retries: self.config.max_retries,
            base_delay: DEFAULT_AI_RETRY_BASE_DELAY,
            max_delay: DEFAULT_AI_RETRY_MAX_DELAY,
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
        let max_tokens = request.max_output_tokens.map(|n| n.max(32));
        let started = Instant::now();
        let retry_policy = self.retry_policy();

        let (raw_text, prompt_tokens, completion_tokens) =
            run_with_retry(retry_policy, cancel, |_attempt| async {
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
                        .await
                    }
                    DirectApiProtocol::Anthropic => {
                        self.call_anthropic_messages(
                            model,
                            &request.system_instruction,
                            &user_prompt,
                            max_tokens,
                            true,
                            self.inference_policy(),
                            cancel,
                        )
                        .await
                    }
                    DirectApiProtocol::Ollama => {
                        self.call_ollama_chat_inner(
                            model,
                            &request.system_instruction,
                            &user_prompt,
                            max_tokens,
                            true,
                            ollama_json_format,
                            self.inference_policy(),
                            cancel,
                        )
                        .await
                    }
                }
            })
            .await?;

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
                    self.rpc_policy(),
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
                    self.rpc_policy(),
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
                    self.rpc_policy(),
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
                    Some(256),
                    false,
                    self.rpc_policy(),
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
                    Some(256),
                    false,
                    self.rpc_policy(),
                    cancel,
                )
                .await?
            }
            DirectApiProtocol::Ollama => {
                self.call_ollama_chat_inner(
                    model,
                    system_prompt,
                    user_prompt,
                    Some(256),
                    false,
                    false,
                    self.rpc_policy(),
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
        max_tokens: Option<u32>,
        cancel: &CancelToken,
    ) -> Result<(String, u32, u32), AiError> {
        self.call_openai_chat_inner(
            model,
            system_instruction,
            user_prompt,
            max_tokens,
            true,
            self.inference_policy(),
            cancel,
            false,
        )
        .await
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "OpenAI chat completion helper threads stream, policy, and reasoning flags cleanly"
    )]
    async fn call_openai_chat_inner(
        &self,
        model: &str,
        system_instruction: &str,
        user_prompt: &str,
        max_tokens: Option<u32>,
        stream: bool,
        policy: HttpRequestPolicy,
        cancel: &CancelToken,
        allow_reasoning_only: bool,
    ) -> Result<(String, u32, u32), AiError> {
        let base = self.config.base_url.trim().trim_end_matches('/');
        let url = join_endpoint_path(base, "/chat/completions");
        let mut payload_obj = Map::new();
        payload_obj.insert("model".to_owned(), Value::String(model.to_owned()));
        payload_obj.insert(
            "messages".to_owned(),
            serde_json::json!([
                { "role": "system", "content": system_instruction },
                { "role": "user", "content": user_prompt }
            ]),
        );
        payload_obj.insert("stream".to_owned(), Value::Bool(stream));
        if stream {
            payload_obj.insert(
                "stream_options".to_owned(),
                serde_json::json!({ "include_usage": true }),
            );
        }
        if let Some(limit) = max_tokens {
            payload_obj.insert(
                "max_tokens".to_owned(),
                Value::Number(serde_json::Number::from(limit)),
            );
        }
        let body =
            serde_json::to_vec(&Value::Object(payload_obj)).map_err(|err| {
                AiError::InvalidConfig(format!(
                    "failed to serialize OpenAI request: {err}"
                ))
            })?;
        let auth =
            Zeroizing::new(format!("Bearer {}", self.config.api_key().trim()));
        let accept = if stream {
            "text/event-stream, application/json"
        } else {
            "application/json"
        };
        let mut resp = send_http_request(
            &self.label,
            "POST",
            &url,
            &[
                ("Content-Type", "application/json"),
                ("Accept", accept),
                ("Authorization", auth.as_str()),
            ],
            Some(&body),
            policy,
            cancel,
        )
        .await
        .map_err(|err| self.sanitize_err(err))?;

        // Older OpenAI-compatible proxies may reject `stream_options` with 400;
        // retry once without `stream_options` before failing.
        if stream
            && resp.status == 400
            && resp.body.to_ascii_lowercase().contains("stream_options")
            && let Ok(mut fallback_obj) =
                serde_json::from_slice::<Map<String, Value>>(&body)
        {
            fallback_obj.remove("stream_options");
            if let Ok(fallback_body) =
                serde_json::to_vec(&Value::Object(fallback_obj))
            {
                resp = send_http_request(
                    &self.label,
                    "POST",
                    &url,
                    &[
                        ("Content-Type", "application/json"),
                        ("Accept", accept),
                        ("Authorization", auth.as_str()),
                    ],
                    Some(&fallback_body),
                    policy,
                    cancel,
                )
                .await
                .map_err(|err| self.sanitize_err(err))?;
            }
        }

        if !(200..=299).contains(&resp.status) {
            return Err(self.sanitize_err(map_http_status_error(
                &self.label,
                &resp,
                "chat completions",
            )));
        }

        if is_sse_payload(&resp) {
            parse_openai_sse_response(
                &self.label,
                &resp.body,
                allow_reasoning_only,
            )
            .map_err(|err| self.sanitize_err(err))
        } else {
            parse_openai_json_response(
                &self.label,
                &resp.body,
                allow_reasoning_only,
            )
            .map_err(|err| self.sanitize_err(err))
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "Anthropic messages helper threads stream and policy parameters cleanly"
    )]
    async fn call_anthropic_messages(
        &self,
        model: &str,
        system_instruction: &str,
        user_prompt: &str,
        max_tokens: Option<u32>,
        stream: bool,
        policy: HttpRequestPolicy,
        cancel: &CancelToken,
    ) -> Result<(String, u32, u32), AiError> {
        let base = self.config.base_url.trim().trim_end_matches('/');
        let url = if base.ends_with("/v1") {
            join_endpoint_path(base, "/messages")
        } else {
            join_endpoint_path(base, "/v1/messages")
        };
        let effective_max = max_tokens.unwrap_or(DEFAULT_ANTHROPIC_MAX_TOKENS);
        let payload = serde_json::json!({
            "model": model,
            "max_tokens": effective_max,
            "stream": stream,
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
        let accept = if stream {
            "text/event-stream, application/json"
        } else {
            "application/json"
        };
        let resp = send_http_request(
            &self.label,
            "POST",
            &url,
            &[
                ("Content-Type", "application/json"),
                ("Accept", accept),
                ("x-api-key", self.config.api_key().trim()),
                ("anthropic-version", ANTHROPIC_VERSION),
            ],
            Some(&body),
            policy,
            cancel,
        )
        .await
        .map_err(|err| self.sanitize_err(err))?;

        if !(200..=299).contains(&resp.status) {
            return Err(self.sanitize_err(map_http_status_error(
                &self.label,
                &resp,
                "Anthropic messages",
            )));
        }

        if is_sse_payload(&resp) {
            parse_anthropic_sse_response(&self.label, &resp.body)
                .map_err(|err| self.sanitize_err(err))
        } else {
            parse_anthropic_json_response(&self.label, &resp.body)
                .map_err(|err| self.sanitize_err(err))
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "Ollama chat helper threads stream, format, and policy parameters cleanly"
    )]
    async fn call_ollama_chat_inner(
        &self,
        model: &str,
        system_instruction: &str,
        user_prompt: &str,
        max_tokens: Option<u32>,
        stream: bool,
        json_format: bool,
        policy: HttpRequestPolicy,
        cancel: &CancelToken,
    ) -> Result<(String, u32, u32), AiError> {
        let base = self.config.base_url.trim().trim_end_matches('/');
        let url = join_endpoint_path(base, "/api/chat");
        let mut payload = serde_json::json!({
            "model": model,
            "stream": stream,
            "messages": [
                { "role": "system", "content": system_instruction },
                { "role": "user", "content": user_prompt }
            ]
        });
        if let Some(obj) = payload.as_object_mut() {
            if json_format {
                obj.insert("format".to_owned(), serde_json::json!("json"));
            }
            if let Some(limit) = max_tokens {
                obj.insert(
                    "options".to_owned(),
                    serde_json::json!({ "num_predict": limit }),
                );
            }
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
            policy,
            cancel,
        )
        .await?;

        if !(200..=299).contains(&resp.status) {
            return Err(map_http_status_error(
                &self.label,
                &resp,
                "Ollama /api/chat",
            ));
        }

        parse_ollama_chat_response(&self.label, &resp)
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

fn is_sse_payload(resp: &HttpResponse) -> bool {
    if resp
        .content_type
        .as_deref()
        .is_some_and(|ct| ct.to_ascii_lowercase().contains("text/event-stream"))
    {
        return true;
    }
    let trimmed = resp.body.trim_start();
    trimmed.starts_with("data:") || trimmed.starts_with("event:")
}

fn extract_api_error_detail(body: &str) -> Option<String> {
    let val = serde_json::from_str::<Value>(body).ok()?;
    let msg = val
        .pointer("/error/message")
        .or_else(|| val.get("message"))
        .or_else(|| val.get("error"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let mut short = msg.to_owned();
    if short.len() > 240
        && let Some((idx, _)) = short.char_indices().nth(120)
    {
        short.truncate(idx);
    }
    Some(short)
}

fn map_http_status_error(
    provider: &str,
    resp: &HttpResponse,
    op_label: &str,
) -> AiError {
    let detail = extract_api_error_detail(&resp.body);
    let reason = detail.map_or_else(
        || format!("HTTP {} from {op_label}", resp.status),
        |msg| format!("HTTP {} from {op_label}: {msg}", resp.status),
    );
    if resp.status == 429 {
        return AiError::RateLimited {
            provider: provider.to_owned(),
            retry_after_ms: resp.retry_after_ms,
            reason,
        };
    }
    let retryable = matches!(resp.status, 500 | 502 | 503 | 529);
    AiError::HttpStatus {
        provider: provider.to_owned(),
        status: resp.status,
        reason,
        retryable,
    }
}

fn parse_sse_inline_error(provider: &str, val: &Value) -> AiError {
    let err_obj = val.get("error").unwrap_or(val);
    let msg = err_obj
        .get("message")
        .and_then(Value::as_str)
        .or_else(|| err_obj.as_str())
        .unwrap_or("upstream SSE stream returned error")
        .to_owned();
    let status = err_obj
        .get("status")
        .and_then(Value::as_u64)
        .and_then(|n| u16::try_from(n).ok());
    if status == Some(429) {
        return AiError::RateLimited {
            provider: provider.to_owned(),
            retry_after_ms: None,
            reason: msg,
        };
    }
    AiError::HttpStatus {
        provider: provider.to_owned(),
        status: status.unwrap_or(502),
        reason: msg,
        retryable: matches!(status, Some(500 | 502 | 503 | 529)),
    }
}

fn parse_openai_sse_response(
    provider: &str,
    body: &str,
    allow_reasoning_only: bool,
) -> Result<(String, u32, u32), AiError> {
    let mut content = String::new();
    let mut reasoning = String::new();
    let mut finish_reason: Option<String> = None;
    let mut prompt_tokens = 0_u32;
    let mut completion_tokens = 0_u32;
    let mut saw_terminal = false;

    for raw_line in body.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with(':') {
            continue;
        }
        let Some(payload) = trimmed.strip_prefix("data:") else {
            continue;
        };
        let data = payload.trim();
        if data.is_empty() {
            continue;
        }
        if data == "[DONE]" {
            saw_terminal = true;
            break;
        }
        let val: Value = serde_json::from_str(data).map_err(|err| {
            AiError::InvalidResponse(format!(
                "invalid OpenAI SSE JSON chunk: {err}"
            ))
        })?;
        if val.get("error").is_some_and(|e| !e.is_null()) {
            return Err(parse_sse_inline_error(provider, &val));
        }
        if let Some(p) =
            val.pointer("/usage/prompt_tokens").and_then(Value::as_u64)
        {
            prompt_tokens = u32::try_from(p).unwrap_or(u32::MAX);
        }
        if let Some(c) = val
            .pointer("/usage/completion_tokens")
            .and_then(Value::as_u64)
        {
            completion_tokens = u32::try_from(c).unwrap_or(u32::MAX);
        }
        let Some(choice) = val
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
        else {
            continue;
        };
        if let Some(delta) = choice.get("delta") {
            append_openai_text_parts(delta.get("content"), &mut content);
            if let Some(r) = delta
                .get("reasoning_content")
                .or_else(|| delta.get("reasoning"))
                .and_then(Value::as_str)
            {
                reasoning.push_str(r);
            }
        } else if let Some(msg) = choice.get("message") {
            append_openai_text_parts(msg.get("content"), &mut content);
            if let Some(r) = msg
                .get("reasoning_content")
                .or_else(|| msg.get("reasoning"))
                .and_then(Value::as_str)
            {
                reasoning.push_str(r);
            }
        }
        if let Some(fr) = choice.get("finish_reason").and_then(Value::as_str) {
            finish_reason = Some(fr.to_owned());
            saw_terminal = true;
        }
    }

    if !saw_terminal {
        return Err(AiError::StreamDisconnected {
            provider: provider.to_owned(),
            reason: "OpenAI SSE stream ended before [DONE] or finish_reason"
                .to_owned(),
        });
    }

    finalize_openai_text(
        provider,
        content,
        reasoning,
        finish_reason.as_deref(),
        allow_reasoning_only,
        prompt_tokens,
        completion_tokens,
    )
}

fn parse_openai_json_response(
    provider: &str,
    body: &str,
    allow_reasoning_only: bool,
) -> Result<(String, u32, u32), AiError> {
    let val: Value = serde_json::from_str(body).map_err(|err| {
        AiError::InvalidResponse(format!("invalid OpenAI JSON envelope: {err}"))
    })?;
    let choice = val
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .ok_or_else(|| {
            AiError::InvalidResponse(
                "OpenAI response missing choices[0]".to_owned(),
            )
        })?;
    let message = choice.get("message").ok_or_else(|| {
        AiError::InvalidResponse(
            "OpenAI response missing choices[0].message".to_owned(),
        )
    })?;
    let finish_reason = choice.get("finish_reason").and_then(Value::as_str);
    let mut content = String::new();
    append_openai_text_parts(message.get("content"), &mut content);
    let reasoning = message
        .get("reasoning_content")
        .or_else(|| message.get("reasoning"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let prompt_tokens = val
        .pointer("/usage/prompt_tokens")
        .and_then(Value::as_u64)
        .map_or(0, |v| u32::try_from(v).unwrap_or(u32::MAX));
    let completion_tokens = val
        .pointer("/usage/completion_tokens")
        .and_then(Value::as_u64)
        .map_or(0, |v| u32::try_from(v).unwrap_or(u32::MAX));

    finalize_openai_text(
        provider,
        content,
        reasoning,
        finish_reason,
        allow_reasoning_only,
        prompt_tokens,
        completion_tokens,
    )
}

fn append_openai_text_parts(value: Option<&Value>, out: &mut String) {
    let Some(val) = value else {
        return;
    };
    if let Some(s) = val.as_str() {
        out.push_str(s);
        return;
    }
    if let Some(parts) = val.as_array() {
        for part in parts {
            if let Some(text) = part.get("text").and_then(Value::as_str) {
                out.push_str(text);
            } else if let Some(text) = part.as_str() {
                out.push_str(text);
            }
        }
    }
}

fn finalize_openai_text(
    provider: &str,
    content: String,
    reasoning: String,
    finish_reason: Option<&str>,
    allow_reasoning_only: bool,
    prompt_tokens: u32,
    completion_tokens: u32,
) -> Result<(String, u32, u32), AiError> {
    if !content.trim().is_empty() {
        return Ok((content, prompt_tokens, completion_tokens));
    }
    if allow_reasoning_only && !reasoning.trim().is_empty() {
        return Ok((reasoning, prompt_tokens, completion_tokens));
    }
    if finish_reason == Some("length") {
        return Err(AiError::ResponseTruncated {
            provider: provider.to_owned(),
            finish_reason: "length".to_owned(),
            reasoning_only: !reasoning.trim().is_empty(),
        });
    }
    if !content.is_empty() {
        return Ok((content, prompt_tokens, completion_tokens));
    }
    Err(AiError::InvalidResponse(
        "OpenAI response missing choices[0].message.content".to_owned(),
    ))
}

fn parse_anthropic_sse_response(
    provider: &str,
    body: &str,
) -> Result<(String, u32, u32), AiError> {
    let mut text = String::new();
    let mut stop_reason: Option<String> = None;
    let mut saw_terminal = false;
    let mut prompt_tokens = 0_u32;
    let mut completion_tokens = 0_u32;

    for raw_line in body.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with(':') {
            continue;
        }
        let Some(payload) = trimmed.strip_prefix("data:") else {
            continue;
        };
        let data = payload.trim();
        if data.is_empty() {
            continue;
        }
        let val: Value = serde_json::from_str(data).map_err(|err| {
            AiError::InvalidResponse(format!(
                "invalid Anthropic SSE JSON event: {err}"
            ))
        })?;
        match val.get("type").and_then(Value::as_str).unwrap_or("") {
            "error" => return Err(parse_sse_inline_error(provider, &val)),
            "message_start" => {
                if let Some(inp) = val
                    .pointer("/message/usage/input_tokens")
                    .and_then(Value::as_u64)
                {
                    prompt_tokens = u32::try_from(inp).unwrap_or(u32::MAX);
                }
            }
            "content_block_delta" => {
                if let Some(delta) = val.get("delta") {
                    let dtype =
                        delta.get("type").and_then(Value::as_str).unwrap_or("");
                    if (dtype == "text_delta" || dtype.is_empty())
                        && let Some(piece) =
                            delta.get("text").and_then(Value::as_str)
                    {
                        text.push_str(piece);
                    }
                }
            }
            "message_delta" => {
                if let Some(sr) =
                    val.pointer("/delta/stop_reason").and_then(Value::as_str)
                {
                    stop_reason = Some(sr.to_owned());
                    saw_terminal = true;
                }
                if let Some(out) =
                    val.pointer("/usage/output_tokens").and_then(Value::as_u64)
                {
                    completion_tokens = u32::try_from(out).unwrap_or(u32::MAX);
                }
            }
            "message_stop" => {
                saw_terminal = true;
            }
            _ => {}
        }
    }

    if !saw_terminal {
        return Err(AiError::StreamDisconnected {
            provider: provider.to_owned(),
            reason: "Anthropic SSE stream ended before message_stop".to_owned(),
        });
    }
    if text.trim().is_empty() {
        if stop_reason.as_deref() == Some("max_tokens") {
            return Err(AiError::ResponseTruncated {
                provider: provider.to_owned(),
                finish_reason: "max_tokens".to_owned(),
                reasoning_only: false,
            });
        }
        return Err(AiError::InvalidResponse(
            "Anthropic SSE stream returned empty text content".to_owned(),
        ));
    }
    Ok((text, prompt_tokens, completion_tokens))
}

fn parse_anthropic_json_response(
    provider: &str,
    body: &str,
) -> Result<(String, u32, u32), AiError> {
    let val: Value = serde_json::from_str(body).map_err(|err| {
        AiError::InvalidResponse(format!(
            "invalid Anthropic JSON envelope: {err}"
        ))
    })?;
    let stop_reason = val.get("stop_reason").and_then(Value::as_str);
    let mut combined = String::new();
    if let Some(blocks) = val.get("content").and_then(Value::as_array) {
        for block in blocks {
            if let Some(part) = block.get("text").and_then(Value::as_str) {
                combined.push_str(part);
            }
        }
    }
    if combined.trim().is_empty() {
        if stop_reason == Some("max_tokens") {
            return Err(AiError::ResponseTruncated {
                provider: provider.to_owned(),
                finish_reason: "max_tokens".to_owned(),
                reasoning_only: false,
            });
        }
        return Err(AiError::InvalidResponse(
            "Anthropic response missing text content block".to_owned(),
        ));
    }
    let prompt_tokens = val
        .pointer("/usage/input_tokens")
        .and_then(Value::as_u64)
        .map_or(0, |v| u32::try_from(v).unwrap_or(u32::MAX));
    let completion_tokens = val
        .pointer("/usage/output_tokens")
        .and_then(Value::as_u64)
        .map_or(0, |v| u32::try_from(v).unwrap_or(u32::MAX));
    Ok((combined, prompt_tokens, completion_tokens))
}

fn parse_ollama_chat_response(
    provider: &str,
    resp: &HttpResponse,
) -> Result<(String, u32, u32), AiError> {
    // Non-streaming mock / proxy fallback (single complete JSON object).
    if let Ok(val) = serde_json::from_str::<Value>(&resp.body) {
        if let Some(err_str) = val.get("error").and_then(Value::as_str) {
            return Err(AiError::Unavailable {
                provider: provider.to_owned(),
                reason: err_str.to_owned(),
            });
        }
        let content = val
            .pointer("/message/content")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AiError::InvalidResponse(
                    "Ollama response missing message.content".to_owned(),
                )
            })?
            .to_owned();
        if content.trim().is_empty()
            && val.get("done_reason").and_then(Value::as_str) == Some("length")
        {
            return Err(AiError::ResponseTruncated {
                provider: provider.to_owned(),
                finish_reason: "length".to_owned(),
                reasoning_only: false,
            });
        }
        let prompt_tokens = val
            .get("prompt_eval_count")
            .and_then(Value::as_u64)
            .map_or(0, |v| u32::try_from(v).unwrap_or(u32::MAX));
        let completion_tokens = val
            .get("eval_count")
            .and_then(Value::as_u64)
            .map_or(0, |v| u32::try_from(v).unwrap_or(u32::MAX));
        return Ok((content, prompt_tokens, completion_tokens));
    }

    // NDJSON streaming chunks (requiring terminal `"done": true`).
    let mut combined = String::new();
    let mut saw_done = false;
    let mut done_reason: Option<String> = None;
    let mut prompt_tokens = 0_u32;
    let mut completion_tokens = 0_u32;

    for raw_line in resp.body.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let val: Value = serde_json::from_str(trimmed).map_err(|err| {
            AiError::InvalidResponse(format!(
                "invalid Ollama NDJSON chunk: {err}"
            ))
        })?;
        if let Some(err_str) = val.get("error").and_then(Value::as_str) {
            return Err(AiError::Unavailable {
                provider: provider.to_owned(),
                reason: err_str.to_owned(),
            });
        }
        if let Some(piece) =
            val.pointer("/message/content").and_then(Value::as_str)
        {
            combined.push_str(piece);
        }
        if let Some(p) = val.get("prompt_eval_count").and_then(Value::as_u64) {
            prompt_tokens = u32::try_from(p).unwrap_or(u32::MAX);
        }
        if let Some(c) = val.get("eval_count").and_then(Value::as_u64) {
            completion_tokens = u32::try_from(c).unwrap_or(u32::MAX);
        }
        if val.get("done").and_then(Value::as_bool) == Some(true) {
            saw_done = true;
            done_reason = val
                .get("done_reason")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
        }
    }

    if !saw_done {
        return Err(AiError::StreamDisconnected {
            provider: provider.to_owned(),
            reason: "Ollama NDJSON stream ended before done=true".to_owned(),
        });
    }
    if combined.trim().is_empty() && done_reason.as_deref() == Some("length") {
        return Err(AiError::ResponseTruncated {
            provider: provider.to_owned(),
            finish_reason: "length".to_owned(),
            reasoning_only: false,
        });
    }
    if combined.trim().is_empty() {
        return Err(AiError::InvalidResponse(
            "Ollama NDJSON stream returned empty message.content".to_owned(),
        ));
    }
    Ok((combined, prompt_tokens, completion_tokens))
}
