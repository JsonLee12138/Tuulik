//! Shared `ai-dock` registry initialization, cancellation bridging, and error
//! mapping helpers for System 2 (`DirectApiSlot`, `AiCliSlot`) and ACP
//! (`AcpAgentBackend`).

use std::sync::OnceLock;

use ai_dock::{AiDock, AiRegistry, ApiPreset, ApiProtocol, TokenUsage};
use tuulik_core::DetectLocalAiToolsResponseDto;

use crate::error::AiError;
use crate::http::{CancelToken, redact_secret};

static SHARED_DOCK: OnceLock<Result<AiDock, String>> = OnceLock::new();

/// Return the process-wide `ai_dock::AiDock` instance configured with built-in
/// and common API presets, Tuulik's HTTP endpoint policy, and desktop ACP
/// specs.
pub fn shared_ai_dock() -> Result<&'static AiDock, AiError> {
    let entry = SHARED_DOCK.get_or_init(|| {
        #[cfg_attr(not(feature = "ai-cli"), allow(unused_mut))]
        let mut builder = AiRegistry::with_builtins()
            .with_common_api_presets()
            .register_api_preset(
                ApiPreset::new("openai", "OpenAI", ApiProtocol::OpenAi)
                    .with_base_url("https://api.openai.com/v1")
                    .with_env_api_key("OPENAI_API_KEY")
                    .with_allow_insecure_http(true),
            )
            .register_api_preset(
                ApiPreset::new(
                    "anthropic",
                    "Anthropic",
                    ApiProtocol::Anthropic,
                )
                .with_base_url("https://api.anthropic.com")
                .with_env_api_key("ANTHROPIC_API_KEY")
                .with_allow_insecure_http(true),
            )
            .register_api_preset(
                ApiPreset::new("custom", "Custom API", ApiProtocol::OpenAi)
                    .with_requires_api_key(false)
                    .with_allow_insecure_http(true),
            )
            .register_api_preset(
                ApiPreset::new("ollama", "Ollama (Local)", ApiProtocol::OpenAi)
                    .with_base_url("http://127.0.0.1:11434/v1")
                    .with_requires_api_key(false)
                    .with_allow_insecure_http(true),
            );

        #[cfg(feature = "ai-cli")]
        {
            use ai_dock::{AcpLaunchKind, AcpSpec};
            builder = builder.register_acp_spec(
                AcpSpec::new("grok", "Grok ACP", "grok")
                    .with_default_args(["--acp"])
                    .with_launch_kind(AcpLaunchKind::Native),
            );
        }

        AiDock::new(builder.build()).map_err(|err| err.to_string())
    });

    entry.as_ref().map_err(|reason| AiError::Unavailable {
        provider: "ai-dock".to_owned(),
        reason: reason.clone(),
    })
}

/// RAII guard that aborts the background cancellation-forwarding task on drop
/// so completed or timed-out dispatches never leak Tokio tasks.
#[derive(Debug)]
pub struct CancelBridgeGuard {
    handle: Option<tokio::task::JoinHandle<()>>,
}

impl Drop for CancelBridgeGuard {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            handle.abort();
        }
    }
}

/// Bridge a `tuulik_ai::CancelToken` into an `ai_dock::CancelToken`.
pub fn bridge_cancel_token(
    cancel: &CancelToken,
) -> (ai_dock::CancelToken, CancelBridgeGuard) {
    let dock_cancel = ai_dock::CancelToken::new();
    if cancel.is_cancelled() {
        dock_cancel.cancel();
        return (dock_cancel, CancelBridgeGuard { handle: None });
    }

    let handle = if let Ok(rt) = tokio::runtime::Handle::try_current() {
        let src = cancel.clone();
        let dst = dock_cancel.clone();
        Some(rt.spawn(async move {
            src.cancelled().await;
            dst.cancel();
        }))
    } else {
        None
    };

    (dock_cancel, CancelBridgeGuard { handle })
}

/// Map an `ai_dock::AiError` into Tuulik's typed [`AiError`] while redacting
/// any sensitive credential material.
pub fn map_dock_error(
    err: ai_dock::AiError,
    provider: &str,
    secret: Option<&str>,
) -> AiError {
    match err {
        ai_dock::AiError::Cancelled => AiError::Cancelled,
        ai_dock::AiError::InvalidConfig(msg)
        | ai_dock::AiError::UnknownSpec(msg)
        | ai_dock::AiError::UnsupportedCapability(msg) => {
            AiError::InvalidConfig(redact_secret(&msg, secret))
        }
        ai_dock::AiError::UnsupportedFeature(feat) => AiError::InvalidConfig(
            format!("feature `{feat}` is not enabled in ai-dock"),
        ),
        ai_dock::AiError::InsecureEndpoint(msg) => {
            AiError::SecurityRejected(redact_secret(&msg, secret))
        }
        ai_dock::AiError::Timeout(dur) => AiError::Timeout {
            timeout_ms: u64::try_from(dur.as_millis()).unwrap_or(u64::MAX),
        },
        ai_dock::AiError::Unauthorized { status, message } => {
            AiError::HttpStatus {
                provider: provider.to_owned(),
                status,
                reason: redact_secret(&message, secret),
                retryable: false,
            }
        }
        ai_dock::AiError::Http {
            status: Some(429),
            message,
        } => AiError::RateLimited {
            provider: provider.to_owned(),
            retry_after_ms: None,
            reason: redact_secret(&message, secret),
        },
        ai_dock::AiError::Http {
            status: Some(status),
            message,
        } => AiError::HttpStatus {
            provider: provider.to_owned(),
            status,
            reason: redact_secret(&message, secret),
            retryable: status >= 500 || status == 408,
        },
        ai_dock::AiError::Http {
            status: None,
            message,
        } => AiError::Unavailable {
            provider: provider.to_owned(),
            reason: redact_secret(&message, secret),
        },
        ai_dock::AiError::Protocol(msg) => {
            AiError::InvalidResponse(redact_secret(&msg, secret))
        }
        ai_dock::AiError::Process(msg) => {
            let clean = redact_secret(&msg, secret);
            let lower = clean.to_ascii_lowercase();
            if lower.contains("exceeded")
                && (lower.contains("output") || lower.contains("byte"))
            {
                AiError::InvalidResponse(clean)
            } else {
                AiError::Unavailable {
                    provider: provider.to_owned(),
                    reason: clean,
                }
            }
        }
        ai_dock::AiError::Runtime(msg) => {
            let clean = redact_secret(&msg, secret);
            let lower = clean.to_ascii_lowercase();
            if lower.contains("output-token limit")
                || lower.contains("finish reason: maxtokens")
            {
                AiError::ResponseTruncated {
                    provider: provider.to_owned(),
                    finish_reason: "max_tokens".to_owned(),
                    reasoning_only: lower.contains("went to thinking")
                        || lower.contains("reasoning"),
                }
            } else {
                AiError::Unavailable {
                    provider: provider.to_owned(),
                    reason: clean,
                }
            }
        }
        ai_dock::AiError::Provision(msg) => AiError::Unavailable {
            provider: provider.to_owned(),
            reason: redact_secret(&msg, secret),
        },
        ai_dock::AiError::Io(io_err) => AiError::Unavailable {
            provider: provider.to_owned(),
            reason: redact_secret(&io_err.to_string(), secret),
        },
    }
}

/// Convert `ai_dock::TokenUsage` into saturating `(prompt_tokens,
/// completion_tokens)` `u32` counters.
pub fn tokens_u32(usage: Option<TokenUsage>) -> (u32, u32) {
    match usage {
        Some(u) => (
            u32::try_from(u.prompt_tokens).unwrap_or(u32::MAX),
            u32::try_from(u.completion_tokens).unwrap_or(u32::MAX),
        ),
        None => (0, 0),
    }
}

/// Detect installed local AI CLIs and ACP agents on the host via `ai-dock`,
/// returning only tools/agents actually present (never returning `NotFound` or
/// `custom` placeholders).
#[cfg(feature = "ai-cli")]
pub async fn detect_local_ai_tools_async(
    cancel: &CancelToken,
) -> Result<DetectLocalAiToolsResponseDto, AiError> {
    use std::time::Duration;

    use ai_dock::detect::{DetectOptions, DetectionReport, InstallStatus};
    use tuulik_core::{DetectedLocalToolDto, LocalToolInstallStatus};

    if cancel.is_cancelled() {
        return Err(AiError::Cancelled);
    }

    let dock = shared_ai_dock()?;
    let (dock_cancel, _guard) = bridge_cancel_token(cancel);
    let opts = DetectOptions {
        check_version: true,
        concurrency: 6,
        extra_paths: Vec::new(),
        cancel: Some(dock_cancel),
        timeout: Duration::from_secs(3),
    };

    let (cli_reports, acp_reports) = tokio::join!(
        dock.detect_cli_tools(opts.clone()),
        dock.detect_acp_agents(opts),
    );

    if cancel.is_cancelled() {
        return Err(AiError::Cancelled);
    }

    let cli_tools = cli_reports
        .into_iter()
        .filter(|rep| rep.spec_id != "custom")
        .filter_map(|rep| match rep.status {
            InstallStatus::Installed { path, version } => {
                let default_command = dock
                    .registry()
                    .cli_spec(&rep.spec_id)
                    .and_then(|s| s.executables.first().cloned());
                Some(DetectedLocalToolDto {
                    spec_id: rep.spec_id,
                    display_name: rep.display_name,
                    status: LocalToolInstallStatus::Installed,
                    path: Some(path.display().to_string()),
                    version,
                    adapter_hint: None,
                    default_command,
                    is_domestic: rep.is_domestic,
                })
            }
            InstallStatus::NeedsAdapter { .. } | InstallStatus::NotFound => {
                None
            }
        })
        .collect();

    let acp_agents = acp_reports
        .into_iter()
        .filter(|rep| rep.spec_id != "custom")
        .filter_map(|rep: DetectionReport| {
            let default_command = dock
                .registry()
                .acp_spec(&rep.spec_id)
                .and_then(|s| s.executables.first().cloned());
            match rep.status {
                InstallStatus::Installed { path, version } => {
                    Some(DetectedLocalToolDto {
                        spec_id: rep.spec_id,
                        display_name: rep.display_name,
                        status: LocalToolInstallStatus::Installed,
                        path: Some(path.display().to_string()),
                        version,
                        adapter_hint: None,
                        default_command,
                        is_domestic: rep.is_domestic,
                    })
                }
                InstallStatus::NeedsAdapter {
                    cli_path,
                    adapter_hint,
                } => Some(DetectedLocalToolDto {
                    spec_id: rep.spec_id,
                    display_name: rep.display_name,
                    status: LocalToolInstallStatus::NeedsAdapter,
                    path: Some(cli_path.display().to_string()),
                    version: None,
                    adapter_hint: Some(adapter_hint),
                    default_command,
                    is_domestic: rep.is_domestic,
                }),
                InstallStatus::NotFound => None,
            }
        })
        .collect();

    Ok(DetectLocalAiToolsResponseDto {
        cli_tools,
        acp_agents,
    })
}

/// Core stub when `ai-cli` is disabled (mobile / core-only targets).
#[cfg(not(feature = "ai-cli"))]
#[allow(
    clippy::unused_async,
    reason = "matches async signature of the `ai-cli` feature implementation"
)]
pub async fn detect_local_ai_tools_async(
    cancel: &CancelToken,
) -> Result<DetectLocalAiToolsResponseDto, AiError> {
    if cancel.is_cancelled() {
        return Err(AiError::Cancelled);
    }
    Ok(DetectLocalAiToolsResponseDto::default())
}

/// Blocking wrapper around [`detect_local_ai_tools_async`].
pub fn detect_local_ai_tools() -> Result<DetectLocalAiToolsResponseDto, AiError>
{
    crate::http::run_async_blocking(async {
        detect_local_ai_tools_async(&CancelToken::new()).await
    })
}
