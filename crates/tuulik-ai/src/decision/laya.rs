//! Local `Laya` HTTP/Sidecar System 1 decision adapter (compatible with Apple
//! Silicon MLX and cross-platform ONNX Runtime HTTP sidecars).
//!
//! Enforces strict loopback SSRF prevention:
//! - Only `http://localhost`, `http://127.0.0.1`, or `http://[::1]` permitted.
//! - Rejects userinfo (`@`), non-loopback hosts, and `https://`/other schemes.
//! - Resolves DNS explicitly and verifies EVERY returned IP is loopback before
//!   connecting directly to the verified socket address (defeats DNS rebinding).
//! - Rejects all HTTP `3xx` redirects.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tuulik_core::validate_loopback_http_endpoint;

use super::{
    DecisionBackendKind, DecisionInput, DecisionOutput, DecisionSlot,
    SlotHealth, parse_decision_json, parse_model_list_json,
};
use crate::error::AiError;
use crate::http::{
    CancelToken, HttpRequestPolicy, MAX_HTTP_RESPONSE_BYTES,
    join_endpoint_path, run_async_blocking, send_http_request,
};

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
            timeout_ms: 1_500,
        }
    }
}

/// Validate that a Laya sidecar endpoint targets loopback over `http://`.
///
/// Allows only `localhost`, `127.0.0.1`, or `[::1]` with no userinfo (`@`) and
/// an optional valid `u16` port, preventing SSRF prefix bypasses.
pub fn validate_loopback_http_url(url: &str) -> Result<(), AiError> {
    validate_loopback_http_endpoint(url)
        .map_err(|err| AiError::InvalidConfig(err.to_string()))
}

/// Local Laya HTTP/Sidecar decision adapter.
#[derive(Clone, Debug)]
pub struct LayaSidecarSlot {
    config: LayaSidecarConfig,
}

/// Ergonomic alias for [`LayaSidecarSlot`].
pub type LayaHttpSidecar = LayaSidecarSlot;

impl LayaSidecarSlot {
    pub fn new(config: LayaSidecarConfig) -> Result<Self, AiError> {
        validate_loopback_http_url(&config.endpoint_url)?;
        Ok(Self { config })
    }

    pub const fn config(&self) -> &LayaSidecarConfig {
        &self.config
    }

    fn policy(&self) -> HttpRequestPolicy {
        HttpRequestPolicy {
            timeout: Duration::from_millis(self.config.timeout_ms.max(50)),
            loopback_only: true,
            require_https_for_remote: false,
            max_response_bytes: MAX_HTTP_RESPONSE_BYTES,
            ..HttpRequestPolicy::default()
        }
    }

    fn classify_url(&self) -> String {
        let trimmed = self.config.endpoint_url.trim().trim_end_matches('/');
        if trimmed.ends_with("/classify") {
            trimmed.to_owned()
        } else {
            join_endpoint_path(trimmed, "/v1/classify")
        }
    }

    fn base_origin_url(&self) -> String {
        let trimmed = self.config.endpoint_url.trim().trim_end_matches('/');
        trimmed
            .strip_suffix("/v1/classify")
            .or_else(|| trimmed.strip_suffix("/classify"))
            .unwrap_or(trimmed)
            .to_owned()
    }

    /// Asynchronously classify an email via the local loopback Laya sidecar.
    pub async fn classify_async(
        &self,
        input: &DecisionInput,
        cancel: &CancelToken,
    ) -> Result<DecisionOutput, AiError> {
        let payload = serde_json::json!({
            "model": self.config.model_name,
            "fromEmail": input.from_email,
            "subject": input.subject,
            "bodyPreview": input.body_preview,
        });
        let body = serde_json::to_vec(&payload).map_err(|err| {
            AiError::InvalidConfig(format!(
                "failed to serialize Laya request: {err}"
            ))
        })?;
        let url = self.classify_url();
        let started = Instant::now();
        let resp = send_http_request(
            self.provider_name(),
            "POST",
            &url,
            &[("Content-Type", "application/json")],
            Some(&body),
            self.policy(),
            cancel,
        )
        .await?;
        let latency_ms =
            u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);

        if !(200..=299).contains(&resp.status) {
            return Err(AiError::Unavailable {
                provider: self.provider_name().to_owned(),
                reason: format!("HTTP {} from Laya sidecar", resp.status),
            });
        }
        parse_decision_json(&resp.body, self.provider_name(), latency_ms)
    }

    /// Probe Laya sidecar health and discover available local models.
    pub async fn probe_models_async(
        &self,
        cancel: &CancelToken,
    ) -> Result<(SlotHealth, Vec<String>), AiError> {
        let base = self.base_origin_url();
        let models_url = join_endpoint_path(&base, "/v1/models");
        let started = Instant::now();
        let models_resp = send_http_request(
            self.provider_name(),
            "GET",
            &models_url,
            &[],
            None,
            self.policy(),
            cancel,
        )
        .await;

        match models_resp {
            Ok(resp) if (200..=299).contains(&resp.status) => {
                let latency_ms = u32::try_from(started.elapsed().as_millis())
                    .unwrap_or(u32::MAX);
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
            Ok(resp) if resp.status == 404 => {
                // Fallback to `/health` for lightweight sidecars without `/v1/models`.
                let health_url = join_endpoint_path(&base, "/health");
                let health_resp = send_http_request(
                    self.provider_name(),
                    "GET",
                    &health_url,
                    &[],
                    None,
                    self.policy(),
                    cancel,
                )
                .await?;
                let latency_ms = u32::try_from(started.elapsed().as_millis())
                    .unwrap_or(u32::MAX);
                let healthy = (200..=299).contains(&health_resp.status);
                let models = if self.config.model_name.is_empty() {
                    Vec::new()
                } else {
                    vec![self.config.model_name.clone()]
                };
                Ok((
                    SlotHealth {
                        provider_name: self.provider_name().to_owned(),
                        healthy,
                        latency_ms,
                        detail: if healthy {
                            format!("healthy sidecar at {base}")
                        } else {
                            format!(
                                "HTTP {} from {health_url}",
                                health_resp.status
                            )
                        },
                    },
                    models,
                ))
            }
            Ok(resp) => Err(AiError::Unavailable {
                provider: self.provider_name().to_owned(),
                reason: format!("HTTP {} from {models_url}", resp.status),
            }),
            Err(err) => Err(err),
        }
    }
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
