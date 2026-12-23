//! Shared `ai-dock` registry initialization, cancellation bridging, and error
//! mapping helpers for System 2 (`DirectApiSlot`, `AiCliSlot`) and ACP
//! (`AcpAgentBackend`).

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock, RwLock};

use ai_dock::{
    AiDock, AiRegistry, ApiCallContext, ApiPreset, ApiProbeHooks, ApiProtocol,
    ApiRequestContext, ApiRequestHook, DiscoveredModel, ModelSpeedResult,
    TaskResult, TokenUsage,
};
use tuulik_core::{
    DEFAULT_LOCAL_LLM_ENDPOINT, DEFAULT_LOCAL_LLM_MODEL,
    DetectLocalAiToolsResponseDto,
};

use crate::assistant::AssistantMcpServer;
use crate::error::AiError;
use crate::http::{CancelToken, redact_secret};

static SHARED_DOCK: OnceLock<Result<AiDock, String>> = OnceLock::new();
static LOCAL_LLM_BRIDGE: RwLock<Option<Arc<dyn LocalLlmBridge>>> =
    RwLock::new(None);
static READONLY_MCP_SERVER: RwLock<Option<AssistantMcpServer>> =
    RwLock::new(None);

/// Ensure `args` contains `"--read-only"` exactly once before any `--`
/// argument separator (preserving ordering and deduplicating repeats).
#[must_use]
pub fn enforce_read_only_mcp_server(
    server: &AssistantMcpServer,
) -> AssistantMcpServer {
    let mut normalized = server.clone();
    let mut out = Vec::with_capacity(normalized.args.len() + 1);
    let mut seen_ro = false;
    let mut after_sep = false;
    for arg in normalized.args.drain(..) {
        if after_sep {
            out.push(arg);
            continue;
        }
        if arg == "--" {
            if !seen_ro {
                out.push("--read-only".to_owned());
                seen_ro = true;
            }
            after_sep = true;
            out.push(arg);
            continue;
        }
        if arg == "--read-only" {
            if !seen_ro {
                out.push(arg);
                seen_ro = true;
            }
            continue;
        }
        out.push(arg);
    }
    if !seen_ro {
        out.push("--read-only".to_owned());
    }
    normalized.args = out;
    normalized
}

/// Register the process-wide read-only MCP server specification injected into
/// interactive/agent `ai-dock` dispatches (`assistant`, `acp`, `ai_cli`).
pub fn register_readonly_mcp_server(server: &AssistantMcpServer) {
    let enforced = enforce_read_only_mcp_server(server);
    if let Ok(mut guard) = READONLY_MCP_SERVER.write() {
        *guard = Some(enforced);
    }
}

/// Return the currently registered read-only MCP server specification, if any.
#[must_use]
pub fn readonly_mcp_server() -> Option<AssistantMcpServer> {
    READONLY_MCP_SERVER
        .read()
        .ok()
        .and_then(|guard| guard.clone())
}

/// Clear the process-wide read-only MCP server specification (for tests).
#[cfg(test)]
pub(crate) fn clear_readonly_mcp_server() {
    if let Ok(mut guard) = READONLY_MCP_SERVER.write() {
        *guard = None;
    }
}

/// Attach `override_server` (or the registered process-wide read-only MCP
/// server) to an `ai-dock` task, forcing `--read-only` and capping permissions
/// at `PermissionPolicy::AllowReadOnly`.
#[cfg(feature = "ai-cli")]
pub(crate) fn apply_readonly_mcp_to_task(
    mut task: ai_dock::TaskDispatch,
    override_server: Option<&AssistantMcpServer>,
) -> (ai_dock::TaskDispatch, bool) {
    let Some(raw) = override_server.cloned().or_else(readonly_mcp_server)
    else {
        return (task, false);
    };
    let ro = enforce_read_only_mcp_server(&raw);
    task = task
        .with_mcp_server(ai_dock::McpServerSpec::Stdio {
            name: ro.name,
            command: ro.command,
            args: ro.args,
            env: ro.env,
        })
        .with_permissions(ai_dock::PermissionPolicy::AllowReadOnly);
    (task, true)
}

/// Desktop-side runtime bridge implemented by `tuulik-daemon::LocalLlmManager`
/// so `tuulik-ai` stays 100% pure Rust with zero subprocess or C++ deps.
pub trait LocalLlmBridge: Send + Sync {
    /// Ensure `model_id` is downloaded on disk and `llama-server` is running
    /// with that model loaded; fails closed when no model is downloaded.
    fn ensure_ready(&self, model_id: &str) -> Result<(), AiError>;

    /// Return currently downloaded tiers without spawning `llama-server`.
    fn installed_models(&self) -> Vec<crate::generative::DiscoveredModel>;

    /// Return `true` if `model_id` (or any tier when `None`) is downloaded.
    fn is_installed(&self, model_id: Option<&str>) -> bool;

    /// Return `true` if `model_id` (or any tier when `None`) is both
    /// downloaded and explicitly activated via saved configuration.
    fn is_active(&self, model_id: Option<&str>) -> bool {
        self.is_installed(model_id)
    }

    /// Reset the idle-unload timer after an inference turn completes.
    fn on_request_finished(&self);
}

/// Register the process-wide [`LocalLlmBridge`] (called once by `tuulik-daemon`).
pub fn register_local_llm_bridge(bridge: Arc<dyn LocalLlmBridge>) {
    if let Ok(mut guard) = LOCAL_LLM_BRIDGE.write() {
        *guard = Some(bridge);
    }
}

/// Clear the process-wide [`LocalLlmBridge`] (primarily for tests).
#[cfg(test)]
pub(crate) fn clear_local_llm_bridge() {
    if let Ok(mut guard) = LOCAL_LLM_BRIDGE.write() {
        *guard = None;
    }
}

/// Return the currently registered [`LocalLlmBridge`], if any.
pub fn local_llm_bridge() -> Option<Arc<dyn LocalLlmBridge>> {
    LOCAL_LLM_BRIDGE
        .read()
        .ok()
        .and_then(|guard| guard.as_ref().map(Arc::clone))
}

struct LocalLlmRequestHook;

impl ApiRequestHook for LocalLlmRequestHook {
    fn before_request<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        ctx: &'life1 mut ApiRequestContext<'life2>,
    ) -> Pin<
        Box<
            dyn Future<Output = Result<(), ai_dock::AiError>>
                + Send
                + 'async_trait,
        >,
    >
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let Some(bridge) = local_llm_bridge() else {
                return Err(ai_dock::AiError::InvalidConfig(
                    "内置本地模型尚未下载，请先在设置中下载一档模型后再启用该预设"
                        .to_owned(),
                ));
            };
            let model_id = ctx.model.to_owned();
            let ready = tokio::task::spawn_blocking(move || {
                bridge.ensure_ready(&model_id)
            })
            .await
            .map_err(|err| {
                ai_dock::AiError::Runtime(format!(
                    "local LLM worker join failed: {err}"
                ))
            })?;
            if let Err(err) = ready {
                return Err(match err {
                    AiError::InvalidConfig(msg) => {
                        ai_dock::AiError::InvalidConfig(msg)
                    }
                    other => ai_dock::AiError::Runtime(other.to_string()),
                });
            }

            if let Some(obj) = ctx.body.as_object_mut() {
                obj.insert(
                    "cache_prompt".to_owned(),
                    serde_json::Value::Bool(true),
                );
                if !obj.contains_key("chat_template_kwargs") {
                    obj.insert(
                        "chat_template_kwargs".to_owned(),
                        serde_json::json!({ "enable_thinking": false }),
                    );
                }
            }
            Ok(())
        })
    }

    fn should_retry_http(&self, status: u16, _body: &str) -> bool {
        status == 503
    }
}

struct LocalLlmProbeHooks;

impl ApiProbeHooks for LocalLlmProbeHooks {
    fn discover_models<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        _ctx: &'life1 ApiCallContext<'life2>,
    ) -> Pin<
        Box<
            dyn Future<
                    Output = Option<
                        Result<Vec<DiscoveredModel>, ai_dock::AiError>,
                    >,
                > + Send
                + 'async_trait,
        >,
    >
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let models = local_llm_bridge().map_or_else(Vec::new, |bridge| {
                bridge
                    .installed_models()
                    .into_iter()
                    .map(|m| DiscoveredModel {
                        id: m.id,
                        label: m.display_name,
                        provider: Some("tuulik-local".to_owned()),
                    })
                    .collect()
            });
            Some(Ok(models))
        })
    }

    fn probe_model<'life0, 'life1, 'life2, 'life3, 'async_trait>(
        &'life0 self,
        _ctx: &'life1 ApiCallContext<'life2>,
        _model: &'life3 str,
    ) -> Pin<
        Box<
            dyn Future<
                    Output = Option<Result<ModelSpeedResult, ai_dock::AiError>>,
                > + Send
                + 'async_trait,
        >,
    >
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        'life3: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move { None })
    }

    fn after_run<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _outcome: &'life1 Result<TaskResult, ai_dock::AiError>,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            if let Some(bridge) = local_llm_bridge() {
                bridge.on_request_finished();
            }
        })
    }
}

/// Return the process-wide `ai_dock::AiDock` instance configured with built-in
/// and common API presets, Tuulik's HTTP endpoint policy, and desktop ACP
/// specs.
pub(crate) fn shared_ai_dock() -> Result<&'static AiDock, AiError> {
    let entry = SHARED_DOCK.get_or_init(|| {
        #[cfg_attr(
            not(feature = "ai-cli"),
            expect(
                unused_mut,
                reason = "builder is mutated only when `ai-cli` registers ACP specs"
            )
        )]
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
            )
            .register_api_preset(
                ApiPreset::new(
                    "tuulik-local",
                    "Tuulik Local LLM",
                    ApiProtocol::OpenAi,
                )
                .with_base_url(DEFAULT_LOCAL_LLM_ENDPOINT)
                .with_default_model(DEFAULT_LOCAL_LLM_MODEL)
                .with_requires_api_key(false)
                .with_allow_insecure_http(true)
                .with_request_hook(Arc::new(LocalLlmRequestHook))
                .with_probe_hooks(Arc::new(LocalLlmProbeHooks)),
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
pub(crate) struct CancelBridgeGuard {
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
pub(crate) fn bridge_cancel_token(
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
pub(crate) fn map_dock_error(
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
pub(crate) fn tokens_u32(usage: Option<TokenUsage>) -> (u32, u32) {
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

#[cfg(test)]
pub(crate) mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use ai_dock::{ApiCallContext, ApiProbeHooks};

    use super::*;
    use crate::generative::{
        DirectApiConfig, DirectApiProtocol, DirectApiSlot,
        StructuredPromptRequest,
    };

    static BRIDGE_TEST_LOCK: tokio::sync::Mutex<()> =
        tokio::sync::Mutex::const_new(());
    pub(crate) static READONLY_MCP_TEST_LOCK: std::sync::Mutex<()> =
        std::sync::Mutex::new(());

    struct StubBridge {
        installed: bool,
    }

    impl LocalLlmBridge for StubBridge {
        fn ensure_ready(&self, model_id: &str) -> Result<(), AiError> {
            if self.installed {
                Ok(())
            } else {
                Err(AiError::InvalidConfig(format!(
                    "model `{model_id}` not downloaded"
                )))
            }
        }

        fn installed_models(&self) -> Vec<crate::generative::DiscoveredModel> {
            if self.installed {
                vec![crate::generative::DiscoveredModel {
                    id: DEFAULT_LOCAL_LLM_MODEL.to_owned(),
                    display_name: "Qwen3.5-2B (Q4_K_M)".to_owned(),
                }]
            } else {
                Vec::new()
            }
        }

        fn is_installed(&self, _model_id: Option<&str>) -> bool {
            self.installed
        }

        fn on_request_finished(&self) {}
    }

    #[test]
    fn shared_ai_dock_registers_tuulik_local_preset() {
        let dock = shared_ai_dock().expect("shared dock");
        let preset = dock
            .registry()
            .api_preset("tuulik-local")
            .expect("tuulik-local preset registered");
        let meta = preset.meta();
        assert!(!meta.requires_api_key);
        assert!(meta.allow_insecure_http);
        assert_eq!(meta.base_url.as_deref(), Some(DEFAULT_LOCAL_LLM_ENDPOINT));
        assert_eq!(
            meta.default_model.as_deref(),
            Some(DEFAULT_LOCAL_LLM_MODEL)
        );
    }

    #[tokio::test]
    async fn local_llm_hooks_enforce_download_before_use_and_inject_params() {
        let _guard = BRIDGE_TEST_LOCK.lock().await;
        clear_local_llm_bridge();

        let probe_hooks = LocalLlmProbeHooks;
        let call_ctx = ApiCallContext {
            preset_id: "tuulik-local",
            protocol: ApiProtocol::OpenAi,
            base_url: DEFAULT_LOCAL_LLM_ENDPOINT,
            api_key: "",
            model: Some(DEFAULT_LOCAL_LLM_MODEL),
        };

        // 1. No bridge -> discover_models is empty, DirectApiSlot::LocalLlm fails closed.
        let empty = probe_hooks
            .discover_models(&call_ctx)
            .await
            .expect("hook handled")
            .expect("ok vec");
        assert!(empty.is_empty());

        let cfg = DirectApiConfig::new(
            DirectApiProtocol::LocalLlm,
            "http://127.0.0.1:18422/v1",
            DEFAULT_LOCAL_LLM_MODEL,
            "",
        )
        .expect("localLlm config");
        let slot = DirectApiSlot::new(cfg);
        let req = StructuredPromptRequest {
            system_instruction: "classify".to_owned(),
            from_email: "a@b.com".to_owned(),
            subject: "hello".to_owned(),
            body_preview: "world".to_owned(),
            max_output_tokens: None,
            pre_rendered_user_prompt: None,
        };
        assert!(
            slot.generate_raw_async(&req, None, &CancelToken::new())
                .await
                .is_err()
        );

        // 2. Installed bridge -> discover_models returns tier and wire body contains injected params.
        register_local_llm_bridge(Arc::new(StubBridge { installed: true }));
        let found = probe_hooks
            .discover_models(&call_ctx)
            .await
            .expect("hook handled")
            .expect("ok vec");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, DEFAULT_LOCAL_LLM_MODEL);

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let captured = Arc::new(Mutex::new(String::new()));
        let captured_srv = Arc::clone(&captured);
        let srv_thread = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buf = [0_u8; 8192];
            let n = stream.read(&mut buf).expect("read");
            let raw = String::from_utf8_lossy(&buf[..n]).into_owned();
            *captured_srv.lock().expect("lock") = raw;
            let body = r#"{"id":"c1","object":"chat.completion","choices":[{"index":0,"message":{"role":"assistant","content":"ok"},"finish_reason":"stop"}]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(resp.as_bytes()).expect("write");
        });

        let wire_cfg = DirectApiConfig::new(
            DirectApiProtocol::LocalLlm,
            format!("http://{addr}/v1"),
            DEFAULT_LOCAL_LLM_MODEL,
            "",
        )
        .expect("wire config");
        let wire_slot = DirectApiSlot::new(wire_cfg);
        let out = wire_slot
            .generate_raw_async(&req, None, &CancelToken::new())
            .await
            .expect("wire call ok");
        assert_eq!(out.raw_text, "ok");
        srv_thread.join().expect("server thread");

        let req_text = captured.lock().expect("lock").clone();
        assert!(req_text.contains("\"cache_prompt\":true"));
        assert!(req_text.contains("\"enable_thinking\":false"));

        clear_local_llm_bridge();
    }

    #[test]
    fn tc_001_enforce_and_apply_readonly_mcp_server_forces_flag_and_policy() {
        let _guard = READONLY_MCP_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        clear_readonly_mcp_server();

        let raw = crate::assistant::AssistantMcpServer {
            name: "tuulik".to_owned(),
            command: "/usr/local/bin/tuulik".to_owned(),
            args: vec!["mcp".to_owned()],
            env: vec![("TUULIK_DATA_DIR".to_owned(), "/tmp/t".to_owned())],
        };
        let enforced = enforce_read_only_mcp_server(&raw);
        assert_eq!(enforced.args, vec!["mcp", "--read-only"]);

        let already = enforce_read_only_mcp_server(&enforced);
        assert_eq!(
            already.args.iter().filter(|a| *a == "--read-only").count(),
            1
        );

        register_readonly_mcp_server(&raw);
        let registered = readonly_mcp_server().expect("registered mcp server");
        assert!(registered.args.contains(&"--read-only".to_owned()));

        #[cfg(feature = "ai-cli")]
        {
            let task = ai_dock::TaskDispatch::new("test_task", "sys");
            let (updated, attached) = apply_readonly_mcp_to_task(task, None);
            assert!(attached);
            assert!(matches!(
                updated.permissions,
                ai_dock::PermissionPolicy::AllowReadOnly
            ));
            assert_eq!(updated.mcp_servers.len(), 1);
            match &updated.mcp_servers[0] {
                ai_dock::McpServerSpec::Stdio { args, .. } => {
                    assert!(args.contains(&"--read-only".to_owned()));
                }
                other @ ai_dock::McpServerSpec::StreamableHttp { .. } => {
                    panic!("expected stdio MCP spec, got {other:?}")
                }
            }
        }

        clear_readonly_mcp_server();
    }

    /// [TC-010][HOLDOUT] (d) Spoofed or repeated MCP args never drop or
    /// duplicate `--read-only` across registry and override task injection.
    #[test]
    fn tc_010_holdout_readonly_mcp_spoofed_args_never_drop_or_duplicate() {
        let _guard = READONLY_MCP_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        clear_readonly_mcp_server();

        let cases = [
            vec!["mcp"],
            vec!["mcp", "--read-only"],
            vec!["mcp", "--read-only", "--read-only"],
            vec!["mcp", "--data-dir", "/tmp/x"],
            vec!["mcp", "--", "--read-only"],
        ];
        for args in cases {
            let server = crate::assistant::AssistantMcpServer {
                name: "tuulik".to_owned(),
                command: "/usr/local/bin/tuulik".to_owned(),
                args: args.into_iter().map(str::to_owned).collect(),
                env: vec![],
            };
            register_readonly_mcp_server(&server);
            let reg = readonly_mcp_server().expect("registered");
            let flag_slice = reg
                .args
                .iter()
                .position(|a| a == "--")
                .map_or(reg.args.as_slice(), |sep| &reg.args[..sep]);
            assert_eq!(
                flag_slice.iter().filter(|a| *a == "--read-only").count(),
                1,
                "registry args before `--` must contain exactly one --read-only: {:?}",
                reg.args
            );

            #[cfg(feature = "ai-cli")]
            for ovr in [None, Some(&server)] {
                let task = ai_dock::TaskDispatch::new("holdout_task", "sys");
                let (updated, attached) = apply_readonly_mcp_to_task(task, ovr);
                assert!(attached);
                assert!(matches!(
                    updated.permissions,
                    ai_dock::PermissionPolicy::AllowReadOnly
                ));
                match &updated.mcp_servers[0] {
                    ai_dock::McpServerSpec::Stdio { args, .. } => {
                        let flag_slice = args
                            .iter()
                            .position(|a| a == "--")
                            .map_or(args.as_slice(), |sep| &args[..sep]);
                        assert_eq!(
                            flag_slice
                                .iter()
                                .filter(|a| *a == "--read-only")
                                .count(),
                            1,
                            "task MCP args before `--` must contain exactly one --read-only: {args:?}"
                        );
                    }
                    other @ ai_dock::McpServerSpec::StreamableHttp {
                        ..
                    } => {
                        panic!("expected stdio MCP spec, got {other:?}")
                    }
                }
            }
        }

        clear_readonly_mcp_server();
    }
}
