//! Hosted `Jev` System 1 decision API adapter.
//!
//! Enforces `https://` for remote hosts while permitting `http://` strictly
//! on loopback addresses (`127.0.0.1`, `localhost`, `[::1]`) for deterministic
//! local mock testing. API keys are wrapped in [`Zeroizing`], redacted in
//! [`fmt::Debug`], and scrubbed from error strings.

use std::fmt;
use std::time::{Duration, Instant};

use tuulik_core::validate_http_or_https_endpoint;
use zeroize::Zeroizing;

use super::{
    DecisionBackendKind, DecisionInput, DecisionOutput, DecisionSlot,
    SlotHealth, parse_decision_json, parse_model_list_json,
};
use crate::error::AiError;
use crate::http::{
    CancelToken, DEFAULT_AI_HTTP_TIMEOUT, HttpRequestPolicy,
    MAX_HTTP_RESPONSE_BYTES, join_endpoint_path, redact_secret,
    run_async_blocking, send_http_request,
};

/// Configuration for hosted Jev decision API.
#[derive(Clone)]
pub struct JevApiConfig {
    pub base_url: String,
    pub model_name: String,
    pub timeout_ms: u64,
    api_key: Zeroizing<String>,
}

impl JevApiConfig {
    pub fn new(
        base_url: impl Into<String>,
        model_name: impl Into<String>,
        api_key: impl Into<String>,
    ) -> Result<Self, AiError> {
        let base_url = base_url.into();
        validate_http_or_https_endpoint("Jev API base_url", &base_url, true)
            .map_err(|err| AiError::InvalidConfig(err.to_string()))?;
        Ok(Self {
            base_url,
            model_name: model_name.into(),
            timeout_ms: u64::try_from(DEFAULT_AI_HTTP_TIMEOUT.as_millis())
                .unwrap_or(20_000),
            api_key: Zeroizing::new(api_key.into()),
        })
    }

    #[must_use]
    pub const fn with_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.timeout_ms = timeout_ms;
        self
    }

    pub fn has_api_key(&self) -> bool {
        !self.api_key.trim().is_empty()
    }

    pub(crate) fn api_key(&self) -> &str {
        self.api_key.as_str()
    }
}

impl fmt::Debug for JevApiConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JevApiConfig")
            .field("base_url", &self.base_url)
            .field("model_name", &self.model_name)
            .field("timeout_ms", &self.timeout_ms)
            .field("api_key", &"<redacted>")
            .finish()
    }
}

/// Hosted Jev decision API adapter.
#[derive(Clone, Debug)]
pub struct JevApiSlot {
    config: JevApiConfig,
}

/// Ergonomic alias for [`JevApiSlot`].
pub type JevBackend = JevApiSlot;

impl JevApiSlot {
    pub const fn new(config: JevApiConfig) -> Self {
        Self { config }
    }

    pub const fn config(&self) -> &JevApiConfig {
        &self.config
    }

    fn policy(&self) -> HttpRequestPolicy {
        HttpRequestPolicy {
            timeout: Duration::from_millis(self.config.timeout_ms.max(50)),
            loopback_only: false,
            require_https_for_remote: true,
            max_response_bytes: MAX_HTTP_RESPONSE_BYTES,
            ..HttpRequestPolicy::default()
        }
    }

    fn classify_url(&self) -> String {
        let trimmed = self.config.base_url.trim().trim_end_matches('/');
        if trimmed.ends_with("/classify") {
            trimmed.to_owned()
        } else {
            join_endpoint_path(trimmed, "/v1/classify")
        }
    }

    fn base_origin_url(&self) -> String {
        let trimmed = self.config.base_url.trim().trim_end_matches('/');
        trimmed
            .strip_suffix("/v1/classify")
            .or_else(|| trimmed.strip_suffix("/classify"))
            .unwrap_or(trimmed)
            .to_owned()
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

    /// Asynchronously classify an email via Jev HTTP API.
    pub async fn classify_async(
        &self,
        input: &DecisionInput,
        cancel: &CancelToken,
    ) -> Result<DecisionOutput, AiError> {
        if !self.config.has_api_key() {
            return Err(AiError::InvalidConfig(
                "Jev API key is missing".to_owned(),
            ));
        }

        let payload = serde_json::json!({
            "model": self.config.model_name,
            "fromEmail": input.from_email,
            "subject": input.subject,
            "bodyPreview": input.body_preview,
        });
        let body = serde_json::to_vec(&payload).map_err(|err| {
            AiError::InvalidConfig(format!(
                "failed to serialize Jev request: {err}"
            ))
        })?;
        let auth_header =
            Zeroizing::new(format!("Bearer {}", self.config.api_key().trim()));
        let url = self.classify_url();
        let started = Instant::now();
        let resp = send_http_request(
            self.provider_name(),
            "POST",
            &url,
            &[
                ("Content-Type", "application/json"),
                ("Authorization", auth_header.as_str()),
            ],
            Some(&body),
            self.policy(),
            cancel,
        )
        .await
        .map_err(|err| self.sanitize_err(err))?;
        let latency_ms =
            u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);

        if !(200..=299).contains(&resp.status) {
            return Err(AiError::Unavailable {
                provider: self.provider_name().to_owned(),
                reason: format!("HTTP {} from Jev API", resp.status),
            });
        }
        parse_decision_json(&resp.body, self.provider_name(), latency_ms)
            .map_err(|err| self.sanitize_err(err))
    }

    /// Probe Jev API connectivity and discover available models.
    pub async fn probe_models_async(
        &self,
        cancel: &CancelToken,
    ) -> Result<(SlotHealth, Vec<String>), AiError> {
        if !self.config.has_api_key() {
            return Err(AiError::InvalidConfig(
                "Jev API key is missing".to_owned(),
            ));
        }
        let base = self.base_origin_url();
        let models_url = join_endpoint_path(&base, "/v1/models");
        let auth_header =
            Zeroizing::new(format!("Bearer {}", self.config.api_key().trim()));
        let started = Instant::now();
        let resp = send_http_request(
            self.provider_name(),
            "GET",
            &models_url,
            &[("Authorization", auth_header.as_str())],
            None,
            self.policy(),
            cancel,
        )
        .await
        .map_err(|err| self.sanitize_err(err))?;
        let latency_ms =
            u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);

        if !(200..=299).contains(&resp.status) {
            return Err(AiError::Unavailable {
                provider: self.provider_name().to_owned(),
                reason: format!(
                    "HTTP {} from Jev models endpoint",
                    resp.status
                ),
            });
        }
        let mut models = parse_model_list_json(&resp.body);
        if models.is_empty() && !self.config.model_name.is_empty() {
            models.push(self.config.model_name.clone());
        }
        Ok((
            SlotHealth {
                provider_name: self.provider_name().to_owned(),
                healthy: true,
                latency_ms,
                detail: format!(
                    "connected to {} ({} model(s))",
                    base,
                    models.len()
                ),
            },
            models,
        ))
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
        input: &DecisionInput,
    ) -> Result<DecisionOutput, AiError> {
        let slot = self.clone();
        let owned = input.clone();
        run_async_blocking(async move {
            slot.classify_async(&owned, &CancelToken::new()).await
        })
    }

    fn health_check(&self) -> Result<SlotHealth, AiError> {
        let slot = self.clone();
        run_async_blocking(async move {
            let (health, _) =
                slot.probe_models_async(&CancelToken::new()).await?;
            Ok(health)
        })
    }
}
