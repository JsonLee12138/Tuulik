//! Connectivity verification, model catalog discovery, and true round-trip
//! latency benchmarking (`probe_ai_slot`).
//!
//! Credentials are retrieved exclusively via [`LazyCredentialStore`] using
//! `credentialId`. Plaintext API keys are never logged, never returned in
//! response DTOs, and actively scrubbed from error strings.

use std::sync::Arc;
use std::time::{Duration, Instant};

use tuulik_core::{
    AI_CREDENTIAL_SERVICE, AiEngineConfigDto, AiModelOptionDto, AiSlotKind,
    CUSTOM_CREDENTIAL_SERVICE, DecisionSlotProvider, GenerativeSlotProvider,
    LazyCredentialStore, ListAiModelsRequest, ListAiModelsResponseDto,
    ProbeAiSlotRequest, ProbeAiSlotResponseDto, SecretString,
};

use crate::decision::{
    JevApiConfig, JevApiSlot, LayaSidecarConfig, LayaSidecarSlot,
};
use crate::error::AiError;
use crate::generative::{DirectApiConfig, DirectApiProtocol, DirectApiSlot};
use crate::http::{CancelToken, redact_secret, run_async_blocking};

/// Default timeout for `probe_ai_slot` connectivity checks (`60s`, aligned
/// with Ruum `SHORT_COMMAND_TIMEOUT_SECS` for slower self-hosted endpoints).
pub const DEFAULT_PROBE_TIMEOUT: Duration = Duration::from_mins(1);

/// Resolve an AI provider secret via [`LazyCredentialStore`], checking
/// [`AI_CREDENTIAL_SERVICE`] first and falling back to
/// [`CUSTOM_CREDENTIAL_SERVICE`] so custom-namespace credentials also resolve.
pub fn resolve_ai_api_key(
    credential_store: Option<&LazyCredentialStore>,
    credential_id: Option<&str>,
) -> Result<Option<SecretString>, AiError> {
    let Some(cred_id) = credential_id.map(str::trim).filter(|s| !s.is_empty())
    else {
        return Ok(None);
    };
    let Some(store) = credential_store else {
        return Err(AiError::InvalidConfig(format!(
            "credential store unavailable to resolve credential `{cred_id}`"
        )));
    };
    if let Some(secret) =
        store.get(AI_CREDENTIAL_SERVICE, cred_id).map_err(|err| {
            AiError::InvalidConfig(format!(
                "failed to load credential `{cred_id}`: {err}"
            ))
        })?
    {
        return Ok(Some(secret));
    }
    store
        .get(CUSTOM_CREDENTIAL_SERVICE, cred_id)
        .map_err(|err| {
            AiError::InvalidConfig(format!(
                "failed to load credential `{cred_id}`: {err}"
            ))
        })
}

async fn resolve_ai_api_key_async(
    credential_store: Option<Arc<LazyCredentialStore>>,
    credential_id: Option<String>,
) -> Result<Option<SecretString>, AiError> {
    let Some(cred_id) = credential_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
    else {
        return Ok(None);
    };
    let Some(store) = credential_store else {
        return Err(AiError::InvalidConfig(format!(
            "credential store unavailable to resolve credential `{cred_id}`"
        )));
    };
    tokio::task::spawn_blocking(move || {
        resolve_ai_api_key(Some(store.as_ref()), Some(cred_id.as_str()))
    })
    .await
    .map_err(|err| AiError::Unavailable {
        provider: "credential-store".to_owned(),
        reason: format!("credential lookup task panicked: {err}"),
    })?
}

/// Probe either the System 1 (`decision`) or System 2 (`generative`) slot.
///
/// Fetches `availableModels`, measures true round-trip `latencyMs`, offloads
/// credential store I/O onto a blocking thread, and honors cooperative
/// cancellation (`cancel`) plus a single shared `timeout` deadline.
pub async fn probe_ai_slot_async(
    config: &AiEngineConfigDto,
    credential_store: Option<Arc<LazyCredentialStore>>,
    request: &ProbeAiSlotRequest,
    cancel: &CancelToken,
    timeout: Duration,
) -> ProbeAiSlotResponseDto {
    if cancel.is_cancelled() {
        return ProbeAiSlotResponseDto {
            ok: false,
            slot: request.slot,
            provider: slot_provider_label(config, request.slot),
            model: slot_effective_model(config, request),
            latency_ms: 0,
            message: AiError::Cancelled.to_string(),
            available_models: Vec::new(),
            auth_status: None,
            auth_methods: Vec::new(),
            login_command: None,
        };
    }

    match request.slot {
        AiSlotKind::Decision => {
            probe_decision_slot(
                config,
                credential_store,
                request,
                cancel,
                timeout,
            )
            .await
        }
        AiSlotKind::Generative => {
            probe_generative_slot(
                config,
                credential_store,
                request,
                cancel,
                timeout,
            )
            .await
        }
    }
}

/// Synchronous wrapper around [`probe_ai_slot_async`] safe to invoke from both
/// blocking IPC threads and inside an active Tokio runtime.
pub fn probe_ai_slot(
    config: &AiEngineConfigDto,
    credential_store: Option<&LazyCredentialStore>,
    request: &ProbeAiSlotRequest,
    cancel: &CancelToken,
    timeout: Duration,
) -> ProbeAiSlotResponseDto {
    let secret = match request.slot {
        AiSlotKind::Decision => resolve_ai_api_key(
            credential_store,
            config.decision_slot.credential_id.as_deref(),
        ),
        AiSlotKind::Generative => resolve_ai_api_key(
            credential_store,
            config.generative_slot.credential_id.as_deref(),
        ),
    };
    let resolved_secret = match secret {
        Ok(s) => s,
        Err(err) => {
            return ProbeAiSlotResponseDto {
                ok: false,
                slot: request.slot,
                provider: slot_provider_label(config, request.slot),
                model: slot_effective_model(config, request),
                latency_ms: 0,
                message: err.to_string(),
                available_models: Vec::new(),
                auth_status: None,
                auth_methods: Vec::new(),
                login_command: None,
            };
        }
    };

    probe_ai_slot_sync_with_secret(
        config,
        resolved_secret,
        request,
        cancel,
        timeout,
    )
}

/// Synchronous probe entrypoint when the caller has already resolved the slot
/// secret (for example via `TuulikService::get_ai_credential_secret`).
pub fn probe_ai_slot_sync_with_secret(
    config: &AiEngineConfigDto,
    secret: Option<SecretString>,
    request: &ProbeAiSlotRequest,
    cancel: &CancelToken,
    timeout: Duration,
) -> ProbeAiSlotResponseDto {
    let cfg = config.clone();
    let req = request.clone();
    let tok = cancel.clone();
    match run_async_blocking(async move {
        Ok(probe_ai_slot_with_secret(
            &cfg,
            secret.as_ref(),
            &req,
            &tok,
            timeout,
        )
        .await)
    }) {
        Ok(resp) => resp,
        Err(err) => ProbeAiSlotResponseDto {
            ok: false,
            slot: request.slot,
            provider: slot_provider_label(config, request.slot),
            model: slot_effective_model(config, request),
            latency_ms: 0,
            message: err.to_string(),
            available_models: Vec::new(),
            auth_status: None,
            auth_methods: Vec::new(),
            login_command: None,
        },
    }
}

/// Async probe entrypoint when the caller has already resolved the secret via
/// [`LazyCredentialStore`].
pub async fn probe_ai_slot_with_secret(
    config: &AiEngineConfigDto,
    secret: Option<&SecretString>,
    request: &ProbeAiSlotRequest,
    cancel: &CancelToken,
    timeout: Duration,
) -> ProbeAiSlotResponseDto {
    match request.slot {
        AiSlotKind::Decision => {
            probe_decision_with_secret(config, secret, request, cancel, timeout)
                .await
        }
        AiSlotKind::Generative => {
            probe_generative_with_secret(
                config, secret, request, cancel, timeout,
            )
            .await
        }
    }
}

async fn probe_decision_slot(
    config: &AiEngineConfigDto,
    credential_store: Option<Arc<LazyCredentialStore>>,
    request: &ProbeAiSlotRequest,
    cancel: &CancelToken,
    timeout: Duration,
) -> ProbeAiSlotResponseDto {
    let secret = match resolve_ai_api_key_async(
        credential_store,
        config.decision_slot.credential_id.clone(),
    )
    .await
    {
        Ok(s) => s,
        Err(err) => {
            return ProbeAiSlotResponseDto {
                ok: false,
                slot: AiSlotKind::Decision,
                provider: config.decision_slot.provider.as_str().to_owned(),
                model: slot_effective_model(config, request),
                latency_ms: 0,
                message: err.to_string(),
                available_models: Vec::new(),
                auth_status: None,
                auth_methods: Vec::new(),
                login_command: None,
            };
        }
    };
    probe_decision_with_secret(
        config,
        secret.as_ref(),
        request,
        cancel,
        timeout,
    )
    .await
}

async fn probe_decision_with_secret(
    config: &AiEngineConfigDto,
    secret: Option<&SecretString>,
    request: &ProbeAiSlotRequest,
    cancel: &CancelToken,
    timeout: Duration,
) -> ProbeAiSlotResponseDto {
    let provider = config.decision_slot.provider.as_str().to_owned();
    let model = slot_effective_model(config, request);
    let timeout_ms = u64::try_from(timeout.as_millis()).unwrap_or(10_000);
    let started = Instant::now();

    if !config.decision_slot.enabled
        || config.decision_slot.provider == DecisionSlotProvider::Disabled
    {
        return ProbeAiSlotResponseDto {
            ok: false,
            slot: AiSlotKind::Decision,
            provider,
            model,
            latency_ms: 0,
            message: "decision slot is disabled; triage falls back to generative slot"
                .to_owned(),
            available_models: Vec::new(),
            auth_status: None,
            auth_methods: Vec::new(),
            login_command: None,
        };
    }

    match config.decision_slot.provider {
        DecisionSlotProvider::LayaLocal => {
            let slot = match LayaSidecarSlot::new(LayaSidecarConfig {
                endpoint_url: config.decision_slot.endpoint.clone(),
                model_name: model.clone(),
                timeout_ms,
            }) {
                Ok(s) => s,
                Err(err) => {
                    return ProbeAiSlotResponseDto {
                        ok: false,
                        slot: AiSlotKind::Decision,
                        provider,
                        model,
                        latency_ms: 0,
                        message: err.to_string(),
                        available_models: Vec::new(),
                        auth_status: None,
                        auth_methods: Vec::new(),
                        login_command: None,
                    };
                }
            };
            match slot.probe_models_async(cancel).await {
                Ok((health, models)) => ProbeAiSlotResponseDto {
                    ok: health.healthy,
                    slot: AiSlotKind::Decision,
                    provider,
                    model,
                    latency_ms: u64::try_from(started.elapsed().as_millis())
                        .unwrap_or(u64::MAX),
                    message: health.detail,
                    available_models: models,
                    auth_status: None,
                    auth_methods: Vec::new(),
                    login_command: None,
                },
                Err(err) => ProbeAiSlotResponseDto {
                    ok: false,
                    slot: AiSlotKind::Decision,
                    provider,
                    model,
                    latency_ms: u64::try_from(started.elapsed().as_millis())
                        .unwrap_or(u64::MAX),
                    message: err.to_string(),
                    available_models: Vec::new(),
                    auth_status: None,
                    auth_methods: Vec::new(),
                    login_command: None,
                },
            }
        }
        DecisionSlotProvider::JevApi => {
            let api_key = secret.map_or("", SecretString::expose);
            let jev_cfg = match JevApiConfig::new(
                config.decision_slot.endpoint.clone(),
                model.clone(),
                api_key,
            ) {
                Ok(cfg) => cfg.with_timeout_ms(timeout_ms),
                Err(err) => {
                    return ProbeAiSlotResponseDto {
                        ok: false,
                        slot: AiSlotKind::Decision,
                        provider,
                        model,
                        latency_ms: 0,
                        message: redact_secret(&err.to_string(), Some(api_key)),
                        available_models: Vec::new(),
                        auth_status: None,
                        auth_methods: Vec::new(),
                        login_command: None,
                    };
                }
            };
            let slot = JevApiSlot::new(jev_cfg);
            match slot.probe_models_async(cancel).await {
                Ok((health, models)) => ProbeAiSlotResponseDto {
                    ok: health.healthy,
                    slot: AiSlotKind::Decision,
                    provider,
                    model,
                    latency_ms: u64::try_from(started.elapsed().as_millis())
                        .unwrap_or(u64::MAX),
                    message: redact_secret(&health.detail, Some(api_key)),
                    available_models: models,
                    auth_status: None,
                    auth_methods: Vec::new(),
                    login_command: None,
                },
                Err(err) => ProbeAiSlotResponseDto {
                    ok: false,
                    slot: AiSlotKind::Decision,
                    provider,
                    model,
                    latency_ms: u64::try_from(started.elapsed().as_millis())
                        .unwrap_or(u64::MAX),
                    message: redact_secret(&err.to_string(), Some(api_key)),
                    available_models: Vec::new(),
                    auth_status: None,
                    auth_methods: Vec::new(),
                    login_command: None,
                },
            }
        }
        DecisionSlotProvider::Disabled => ProbeAiSlotResponseDto {
            ok: false,
            slot: AiSlotKind::Decision,
            provider,
            model,
            latency_ms: 0,
            message: "decision slot is disabled".to_owned(),
            available_models: Vec::new(),
            auth_status: None,
            auth_methods: Vec::new(),
            login_command: None,
        },
    }
}

async fn probe_generative_slot(
    config: &AiEngineConfigDto,
    credential_store: Option<Arc<LazyCredentialStore>>,
    request: &ProbeAiSlotRequest,
    cancel: &CancelToken,
    timeout: Duration,
) -> ProbeAiSlotResponseDto {
    let secret = match resolve_ai_api_key_async(
        credential_store,
        config.generative_slot.credential_id.clone(),
    )
    .await
    {
        Ok(s) => s,
        Err(err) => {
            return ProbeAiSlotResponseDto {
                ok: false,
                slot: AiSlotKind::Generative,
                provider: config.generative_slot.provider.as_str().to_owned(),
                model: slot_effective_model(config, request),
                latency_ms: 0,
                message: err.to_string(),
                available_models: Vec::new(),
                auth_status: None,
                auth_methods: Vec::new(),
                login_command: None,
            };
        }
    };
    probe_generative_with_secret(
        config,
        secret.as_ref(),
        request,
        cancel,
        timeout,
    )
    .await
}

async fn probe_generative_with_secret(
    config: &AiEngineConfigDto,
    secret: Option<&SecretString>,
    request: &ProbeAiSlotRequest,
    cancel: &CancelToken,
    timeout: Duration,
) -> ProbeAiSlotResponseDto {
    let provider = config.generative_slot.provider.as_str().to_owned();
    let model = slot_effective_model(config, request);
    let timeout_ms = u64::try_from(timeout.as_millis()).unwrap_or(10_000);
    let started = Instant::now();
    let deadline = started + timeout;

    let protocol = match config.generative_slot.provider {
        GenerativeSlotProvider::OpenAi => Some(DirectApiProtocol::OpenAi),
        GenerativeSlotProvider::Anthropic => Some(DirectApiProtocol::Anthropic),
        GenerativeSlotProvider::OpenAiCompatible => {
            Some(DirectApiProtocol::OpenAiCompatible)
        }
        GenerativeSlotProvider::Ollama => Some(DirectApiProtocol::Ollama),
        GenerativeSlotProvider::LocalLlm => Some(DirectApiProtocol::LocalLlm),
        GenerativeSlotProvider::AiCli => None,
    };

    if config.generative_slot.provider == GenerativeSlotProvider::LocalLlm {
        let model_opt = (!model.trim().is_empty()).then_some(model.as_str());
        let is_installed = crate::generative::local_llm_bridge()
            .is_some_and(|bridge| bridge.is_installed(model_opt));
        if !is_installed {
            return ProbeAiSlotResponseDto {
                ok: false,
                slot: AiSlotKind::Generative,
                provider,
                model,
                latency_ms: 0,
                message: "内置本地模型尚未下载，请先下载一档模型后再测试或启用"
                    .to_owned(),
                available_models: Vec::new(),
                auth_status: None,
                auth_methods: Vec::new(),
                login_command: None,
            };
        }
    }

    if let Some(proto) = protocol {
        let api_key = secret.map_or("", SecretString::expose);
        let direct_cfg = match DirectApiConfig::new(
            proto,
            config.generative_slot.endpoint.clone(),
            model.clone(),
            api_key,
        ) {
            Ok(cfg) => cfg.with_timeout_ms(timeout_ms),
            Err(err) => {
                return ProbeAiSlotResponseDto {
                    ok: false,
                    slot: AiSlotKind::Generative,
                    provider,
                    model,
                    latency_ms: 0,
                    message: redact_secret(&err.to_string(), Some(api_key)),
                    available_models: Vec::new(),
                    auth_status: None,
                    auth_methods: Vec::new(),
                    login_command: None,
                };
            }
        };
        let slot = DirectApiSlot::new(direct_cfg.clone());
        let list_timeout = deadline.saturating_duration_since(Instant::now());
        if list_timeout.is_zero() {
            return ProbeAiSlotResponseDto {
                ok: false,
                slot: AiSlotKind::Generative,
                provider,
                model,
                latency_ms: u64::try_from(started.elapsed().as_millis())
                    .unwrap_or(u64::MAX),
                message: AiError::Timeout { timeout_ms }.to_string(),
                available_models: Vec::new(),
                auth_status: None,
                auth_methods: Vec::new(),
                login_command: None,
            };
        }
        let available_models = match tokio::time::timeout(
            list_timeout,
            slot.list_models_async(cancel),
        )
        .await
        {
            Ok(Ok(models)) => {
                models.into_iter().map(|m| m.id).collect::<Vec<_>>()
            }
            Ok(Err(AiError::Cancelled)) => {
                return ProbeAiSlotResponseDto {
                    ok: false,
                    slot: AiSlotKind::Generative,
                    provider,
                    model,
                    latency_ms: u64::try_from(started.elapsed().as_millis())
                        .unwrap_or(u64::MAX),
                    message: AiError::Cancelled.to_string(),
                    available_models: Vec::new(),
                    auth_status: None,
                    auth_methods: Vec::new(),
                    login_command: None,
                };
            }
            Ok(Err(err)) => {
                return ProbeAiSlotResponseDto {
                    ok: false,
                    slot: AiSlotKind::Generative,
                    provider,
                    model,
                    latency_ms: u64::try_from(started.elapsed().as_millis())
                        .unwrap_or(u64::MAX),
                    message: redact_secret(&err.to_string(), Some(api_key)),
                    available_models: Vec::new(),
                    auth_status: None,
                    auth_methods: Vec::new(),
                    login_command: None,
                };
            }
            Err(_) => {
                return ProbeAiSlotResponseDto {
                    ok: false,
                    slot: AiSlotKind::Generative,
                    provider,
                    model,
                    latency_ms: u64::try_from(started.elapsed().as_millis())
                        .unwrap_or(u64::MAX),
                    message: AiError::Timeout { timeout_ms }.to_string(),
                    available_models: Vec::new(),
                    auth_status: None,
                    auth_methods: Vec::new(),
                    login_command: None,
                };
            }
        };

        let probe_model = if model.is_empty() {
            available_models.first().cloned().unwrap_or_default()
        } else {
            model.clone()
        };
        if probe_model.is_empty() {
            return ProbeAiSlotResponseDto {
                ok: true,
                slot: AiSlotKind::Generative,
                provider,
                model: probe_model,
                latency_ms: u64::try_from(started.elapsed().as_millis())
                    .unwrap_or(u64::MAX),
                message: format!(
                    "connected ({} model(s) discovered)",
                    available_models.len()
                ),
                available_models,
                auth_status: None,
                auth_methods: Vec::new(),
                login_command: None,
            };
        }

        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return ProbeAiSlotResponseDto {
                ok: false,
                slot: AiSlotKind::Generative,
                provider,
                model: probe_model,
                latency_ms: u64::try_from(started.elapsed().as_millis())
                    .unwrap_or(u64::MAX),
                message: AiError::Timeout { timeout_ms }.to_string(),
                available_models,
                auth_status: None,
                auth_methods: Vec::new(),
                login_command: None,
            };
        }
        let remaining_ms = u64::try_from(remaining.as_millis())
            .unwrap_or(timeout_ms)
            .max(1);
        let bench_slot =
            DirectApiSlot::new(direct_cfg.with_timeout_ms(remaining_ms));

        match tokio::time::timeout(
            remaining,
            bench_slot.benchmark_latency_async(&probe_model, cancel),
        )
        .await
        {
            Ok(Ok(bench)) => ProbeAiSlotResponseDto {
                ok: true,
                slot: AiSlotKind::Generative,
                provider,
                model: bench.model_id,
                latency_ms: u64::from(bench.latency_ms),
                message: format!(
                    "verified model `{}` in {}ms ({} model(s) available)",
                    probe_model,
                    bench.latency_ms,
                    available_models.len()
                ),
                available_models,
                auth_status: None,
                auth_methods: Vec::new(),
                login_command: None,
            },
            Ok(Err(err)) => ProbeAiSlotResponseDto {
                ok: false,
                slot: AiSlotKind::Generative,
                provider,
                model: probe_model,
                latency_ms: u64::try_from(started.elapsed().as_millis())
                    .unwrap_or(u64::MAX),
                message: redact_secret(&err.to_string(), Some(api_key)),
                available_models,
                auth_status: None,
                auth_methods: Vec::new(),
                login_command: None,
            },
            Err(_) => ProbeAiSlotResponseDto {
                ok: false,
                slot: AiSlotKind::Generative,
                provider,
                model: probe_model,
                latency_ms: u64::try_from(started.elapsed().as_millis())
                    .unwrap_or(u64::MAX),
                message: AiError::Timeout { timeout_ms }.to_string(),
                available_models,
                auth_status: None,
                auth_methods: Vec::new(),
                login_command: None,
            },
        }
    } else {
        probe_ai_cli_slot(config, &provider, &model, cancel, timeout).await
    }
}

#[cfg(feature = "ai-cli")]
async fn probe_ai_cli_slot(
    config: &AiEngineConfigDto,
    provider: &str,
    model: &str,
    cancel: &CancelToken,
    timeout: Duration,
) -> ProbeAiSlotResponseDto {
    use tuulik_core::AiAuthStatus;

    use crate::generative::cli_auth::{
        is_auth_error_text, probe_cli_auth_async,
    };
    use crate::generative::{AiCliConfig, AiCliSlot, AiCliTool};

    let started = Instant::now();
    let deadline = started + timeout;
    let tool =
        AiCliTool::from_core_preset(config.generative_slot.cli_preset.as_ref());
    let spec_id = tool.spec_id().to_owned();
    let binary_override = config.generative_slot.cli_command.clone();
    let cli_cfg = AiCliConfig {
        tool,
        binary_override: binary_override.clone(),
        model_id: (!model.is_empty()).then(|| model.to_owned()),
        extra_args: config.generative_slot.cli_extra_args.clone(),
    };
    let slot = match AiCliSlot::new(cli_cfg) {
        Ok(s) => s.with_timeout(timeout),
        Err(err) => {
            return ProbeAiSlotResponseDto {
                ok: false,
                slot: AiSlotKind::Generative,
                provider: provider.to_owned(),
                model: model.to_owned(),
                latency_ms: 0,
                message: err.to_string(),
                available_models: Vec::new(),
                auth_status: None,
                auth_methods: Vec::new(),
                login_command: None,
            };
        }
    };
    if let Err(err) = slot.test_connection_async(cancel).await {
        return ProbeAiSlotResponseDto {
            ok: false,
            slot: AiSlotKind::Generative,
            provider: provider.to_owned(),
            model: model.to_owned(),
            latency_ms: u64::try_from(started.elapsed().as_millis())
                .unwrap_or(u64::MAX),
            message: err.to_string(),
            available_models: Vec::new(),
            auth_status: None,
            auth_methods: Vec::new(),
            login_command: None,
        };
    }

    let auth_remaining = deadline.saturating_duration_since(Instant::now());
    let auth_report = probe_cli_auth_async(
        &spec_id,
        binary_override.as_deref(),
        auth_remaining,
        cancel,
    )
    .await;

    if auth_report.status == AiAuthStatus::Unauthenticated {
        return ProbeAiSlotResponseDto {
            ok: false,
            slot: AiSlotKind::Generative,
            provider: provider.to_owned(),
            model: model.to_owned(),
            latency_ms: u64::try_from(started.elapsed().as_millis())
                .unwrap_or(u64::MAX),
            message: "CLI 工具尚未登录，请先发起登录鉴权后再试".to_owned(),
            available_models: Vec::new(),
            auth_status: Some(AiAuthStatus::Unauthenticated),
            auth_methods: auth_report.auth_methods,
            login_command: auth_report.login_command,
        };
    }

    let mut available_models = match slot.discover_models_async(cancel).await {
        Ok((discovered, _note)) => {
            discovered.into_iter().map(|m| m.id).collect::<Vec<_>>()
        }
        Err(_) => Vec::new(),
    };
    if !model.is_empty() && !available_models.iter().any(|id| id == model) {
        available_models.push(model.to_owned());
    }

    match slot.benchmark_latency_async(model, cancel).await {
        Ok(bench) => ProbeAiSlotResponseDto {
            ok: true,
            slot: AiSlotKind::Generative,
            provider: provider.to_owned(),
            model: if bench.model_id.trim().is_empty() {
                model.to_owned()
            } else {
                bench.model_id
            },
            latency_ms: u64::from(bench.latency_ms),
            message: format!("verified AI CLI in {}ms", bench.latency_ms),
            available_models,
            auth_status: Some(AiAuthStatus::Authenticated),
            auth_methods: Vec::new(),
            login_command: None,
        },
        Err(err) => {
            let message = err.to_string();
            let unauth = is_auth_error_text(&message);
            ProbeAiSlotResponseDto {
                ok: false,
                slot: AiSlotKind::Generative,
                provider: provider.to_owned(),
                model: model.to_owned(),
                latency_ms: u64::try_from(started.elapsed().as_millis())
                    .unwrap_or(u64::MAX),
                message,
                available_models,
                auth_status: if unauth {
                    Some(AiAuthStatus::Unauthenticated)
                } else {
                    Some(auth_report.status)
                },
                auth_methods: if unauth {
                    auth_report.auth_methods
                } else {
                    Vec::new()
                },
                login_command: if unauth {
                    auth_report.login_command
                } else {
                    None
                },
            }
        }
    }
}

/// Fetch available models for either AI slot using the caller-provided
/// endpoint + provider + unsaved inline `apiKey` (falling back to the saved
/// `credentialId` secret resolved in process).
pub fn list_ai_models_sync_with_secret(
    request: &ListAiModelsRequest,
    stored_secret: Option<SecretString>,
    cancel: &CancelToken,
    timeout: Duration,
) -> Result<ListAiModelsResponseDto, AiError> {
    let owned_req = request.clone();
    let tok = cancel.clone();
    let inline = request
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(SecretString::new);
    let effective_secret = inline.or(stored_secret);
    run_async_blocking(async move {
        list_ai_models_with_secret(
            &owned_req,
            effective_secret.as_ref(),
            &tok,
            timeout,
        )
        .await
    })
}

/// Async model catalog fetch (`list_ai_models`) using explicit endpoint and
/// inline or stored secret (or local CLI discovery when `provider == "aiCli"`).
pub async fn list_ai_models_with_secret(
    request: &ListAiModelsRequest,
    secret: Option<&SecretString>,
    cancel: &CancelToken,
    timeout: Duration,
) -> Result<ListAiModelsResponseDto, AiError> {
    let started = Instant::now();
    let timeout_ms = u64::try_from(timeout.as_millis()).unwrap_or(10_000);
    let provider = request.provider.trim();
    let endpoint = request.endpoint.trim();

    let api_key = secret.map_or("", SecretString::expose);
    if matches!(request.slot, AiSlotKind::Decision) {
        return match provider {
            "jevApi" => {
                let cfg =
                    JevApiConfig::new(endpoint.to_owned(), "default", api_key)?
                        .with_timeout_ms(timeout_ms);
                let slot = JevApiSlot::new(cfg);
                let (_health, models) = tokio::time::timeout(
                    timeout,
                    slot.probe_models_async(cancel),
                )
                .await
                .map_err(|_| AiError::Timeout { timeout_ms })?
                .map_err(|err| AiError::Unavailable {
                    provider: "jevApi".to_owned(),
                    reason: redact_secret(&err.to_string(), Some(api_key)),
                })?;
                let model_items = plain_model_items(&models, provider);
                Ok(ListAiModelsResponseDto {
                    models,
                    latency_ms: u64::try_from(started.elapsed().as_millis())
                        .unwrap_or(u64::MAX),
                    model_items,
                    note: None,
                })
            }
            "layaLocal" => {
                let slot = LayaSidecarSlot::new(LayaSidecarConfig {
                    endpoint_url: endpoint.to_owned(),
                    model_name: "default".to_owned(),
                    timeout_ms,
                })?;
                let (_health, models) = tokio::time::timeout(
                    timeout,
                    slot.probe_models_async(cancel),
                )
                .await
                .map_err(|_| AiError::Timeout { timeout_ms })??;
                let model_items = plain_model_items(&models, provider);
                Ok(ListAiModelsResponseDto {
                    models,
                    latency_ms: u64::try_from(started.elapsed().as_millis())
                        .unwrap_or(u64::MAX),
                    model_items,
                    note: None,
                })
            }
            _ => Ok(ListAiModelsResponseDto {
                models: Vec::new(),
                latency_ms: 0,
                model_items: Vec::new(),
                note: None,
            }),
        };
    }

    if provider == "aiCli" {
        return list_ai_cli_models(request, cancel, timeout, started).await;
    }

    if provider == "localLlm" {
        let entries = crate::generative::local_llm_bridge()
            .map_or_else(Vec::new, |bridge| bridge.installed_models());
        let ids = entries.iter().map(|m| m.id.clone()).collect::<Vec<_>>();
        let note = ids
            .is_empty()
            .then(|| "内置本地模型尚未下载，请先下载任意一档模型".to_owned());
        let model_items = entries
            .into_iter()
            .map(|m| AiModelOptionDto {
                id: m.id,
                label: m.display_name,
                provider: Some(provider.to_owned()),
            })
            .collect();
        return Ok(ListAiModelsResponseDto {
            models: ids,
            latency_ms: u64::try_from(started.elapsed().as_millis())
                .unwrap_or(u64::MAX),
            model_items,
            note,
        });
    }

    let protocol = match provider {
        "openai" => DirectApiProtocol::OpenAi,
        "anthropic" => DirectApiProtocol::Anthropic,
        "openaiCompatible" => DirectApiProtocol::OpenAiCompatible,
        "ollama" => DirectApiProtocol::Ollama,
        _ => {
            return Ok(ListAiModelsResponseDto {
                models: Vec::new(),
                latency_ms: 0,
                model_items: Vec::new(),
                note: None,
            });
        }
    };
    let direct_cfg = DirectApiConfig::new(
        protocol,
        endpoint.to_owned(),
        "placeholder-probe-model",
        api_key,
    )?
    .with_timeout_ms(timeout_ms);
    let slot = DirectApiSlot::new(direct_cfg);
    let models = tokio::time::timeout(timeout, slot.list_models_async(cancel))
        .await
        .map_err(|_| AiError::Timeout { timeout_ms })?
        .map_err(|err| AiError::Unavailable {
            provider: provider.to_owned(),
            reason: redact_secret(&err.to_string(), Some(api_key)),
        })?;
    let mut entries = models
        .into_iter()
        .filter(|m| m.id != "placeholder-probe-model")
        .collect::<Vec<_>>();
    entries.sort_by(|a, b| a.id.cmp(&b.id));
    entries.dedup_by(|a, b| a.id == b.id);
    let ids = entries.iter().map(|m| m.id.clone()).collect::<Vec<_>>();
    let model_items = entries
        .into_iter()
        .map(|m| AiModelOptionDto {
            id: m.id,
            label: m.display_name,
            provider: Some(provider.to_owned()),
        })
        .collect();
    Ok(ListAiModelsResponseDto {
        models: ids,
        latency_ms: u64::try_from(started.elapsed().as_millis())
            .unwrap_or(u64::MAX),
        model_items,
        note: None,
    })
}

fn plain_model_items(ids: &[String], provider: &str) -> Vec<AiModelOptionDto> {
    ids.iter()
        .map(|id| AiModelOptionDto {
            id: id.clone(),
            label: id.clone(),
            provider: Some(provider.to_owned()),
        })
        .collect()
}

#[cfg(feature = "ai-cli")]
async fn list_ai_cli_models(
    request: &ListAiModelsRequest,
    cancel: &CancelToken,
    timeout: Duration,
    started: Instant,
) -> Result<ListAiModelsResponseDto, AiError> {
    use crate::generative::{AiCliConfig, AiCliSlot, AiCliTool};

    let tool = AiCliTool::from_core_preset(request.cli_preset.as_ref());
    let slot = AiCliSlot::new(AiCliConfig {
        tool,
        binary_override: request.cli_command.clone(),
        model_id: None,
        extra_args: Vec::new(),
    })?
    .with_timeout(timeout);

    let (discovered, note) = slot.discover_models_async(cancel).await?;
    let ids = discovered.iter().map(|m| m.id.clone()).collect::<Vec<_>>();
    let model_items = discovered
        .into_iter()
        .map(|m| AiModelOptionDto {
            id: m.id,
            label: m.display_name,
            provider: Some("aiCli".to_owned()),
        })
        .collect();
    Ok(ListAiModelsResponseDto {
        models: ids,
        latency_ms: u64::try_from(started.elapsed().as_millis())
            .unwrap_or(u64::MAX),
        model_items,
        note,
    })
}

#[cfg(not(feature = "ai-cli"))]
#[expect(
    clippy::unused_async,
    reason = "matches async signature of the `ai-cli` feature implementation"
)]
async fn list_ai_cli_models(
    _request: &ListAiModelsRequest,
    _cancel: &CancelToken,
    _timeout: Duration,
    _started: Instant,
) -> Result<ListAiModelsResponseDto, AiError> {
    Err(AiError::InvalidConfig(
        "local AI CLI requires desktop `ai-cli` feature".to_owned(),
    ))
}

#[cfg(not(feature = "ai-cli"))]
#[expect(
    clippy::unused_async,
    reason = "matches async signature of the `ai-cli` feature implementation"
)]
async fn probe_ai_cli_slot(
    _config: &AiEngineConfigDto,
    provider: &str,
    model: &str,
    _cancel: &CancelToken,
    _timeout: Duration,
) -> ProbeAiSlotResponseDto {
    ProbeAiSlotResponseDto {
        ok: false,
        slot: AiSlotKind::Generative,
        provider: provider.to_owned(),
        model: model.to_owned(),
        latency_ms: 0,
        message: "local AI CLI requires desktop `ai-cli` feature".to_owned(),
        available_models: Vec::new(),
        auth_status: None,
        auth_methods: Vec::new(),
        login_command: None,
    }
}

fn slot_provider_label(config: &AiEngineConfigDto, slot: AiSlotKind) -> String {
    match slot {
        AiSlotKind::Decision => {
            config.decision_slot.provider.as_str().to_owned()
        }
        AiSlotKind::Generative => {
            config.generative_slot.provider.as_str().to_owned()
        }
    }
}

fn slot_effective_model(
    config: &AiEngineConfigDto,
    request: &ProbeAiSlotRequest,
) -> String {
    request
        .model_override
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(
            || match request.slot {
                AiSlotKind::Decision => config.decision_slot.model.clone(),
                AiSlotKind::Generative => config.generative_slot.model.clone(),
            },
            str::to_owned,
        )
}
