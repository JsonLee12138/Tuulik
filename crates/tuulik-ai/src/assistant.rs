//! Unified bottom-right AI assistant turn runner powered by `ai-dock`.
//!
//! Streams `AiEvent::{Stage, ThinkingDelta, TextDelta, ToolCall}` and mounts
//! optional desktop stdio `tuulik mcp` integration (`feature = "ai-cli"`).

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ai_dock::{
    AiEvent, AiStage, IsolationPolicy, PermissionPolicy, SessionMode,
    TaskDispatch, TaskInput, ToolCallStatus,
};
use tuulik_core::{AssistantStreamEventKind, AssistantToolStatus};

use crate::error::AiError;
use crate::generative::dock_bridge::{
    bridge_cancel_token, map_dock_error, shared_ai_dock,
};
use crate::generative::{DirectApiConfig, DirectApiProtocol};
use crate::http::{CancelToken, DEFAULT_AI_STREAM_IDLE_TIMEOUT};

/// Optional stdio MCP server specification attached during assistant turns
/// on desktop builds (`feature = "ai-cli"`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssistantMcpServer {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

/// Selected backend configuration for an assistant turn, derived strictly from
/// Settings **AI Engine (`GenerativeSlot`)**.
#[derive(Clone, Debug)]
pub enum AssistantBackendConfig {
    DirectApi(DirectApiConfig),
    #[cfg(feature = "ai-cli")]
    Cli(crate::generative::AiCliConfig),
}

/// Request payload passed to [`run_assistant_turn_async`].
#[derive(Clone, Debug)]
pub struct AssistantTurnInput {
    pub system_instruction: String,
    pub user_prompt: String,
    pub session_key: Option<String>,
    pub max_iterations: u32,
    pub max_output_tokens: Option<u32>,
    pub timeout: Duration,
    pub mcp_server: Option<AssistantMcpServer>,
    pub allow_mcp_writes: bool,
}

impl AssistantTurnInput {
    #[must_use]
    pub fn new(system_instruction: String, user_prompt: String) -> Self {
        Self {
            system_instruction,
            user_prompt,
            session_key: None,
            max_iterations: 8,
            max_output_tokens: Some(2048),
            timeout: DEFAULT_AI_STREAM_IDLE_TIMEOUT
                .max(Duration::from_secs(90)),
            mcp_server: None,
            allow_mcp_writes: false,
        }
    }
}

/// Final result returned after an assistant streaming turn completes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssistantTurnOutput {
    pub text: String,
    pub reasoning: Option<String>,
    pub model: String,
    pub tool_calls_made: usize,
    pub warnings: Vec<String>,
}

fn direct_api_profile(
    cfg: &DirectApiConfig,
) -> (ai_dock::ProviderProfile, &'static str, Option<&str>) {
    let (preset_id, api_protocol, label) = match cfg.protocol {
        DirectApiProtocol::OpenAi => {
            ("openai", ai_dock::ApiProtocol::OpenAi, "OpenAI")
        }
        DirectApiProtocol::Anthropic => {
            ("anthropic", ai_dock::ApiProtocol::Anthropic, "Anthropic")
        }
        DirectApiProtocol::OpenAiCompatible => {
            ("custom", ai_dock::ApiProtocol::OpenAi, "OpenAI-Compatible")
        }
        DirectApiProtocol::Ollama => {
            ("ollama", ai_dock::ApiProtocol::OpenAi, "Ollama")
        }
        DirectApiProtocol::LocalLlm => (
            "tuulik-local",
            ai_dock::ApiProtocol::OpenAi,
            "Tuulik Local LLM",
        ),
    };
    let model = (!cfg.model_id.trim().is_empty())
        .then(|| cfg.model_id.trim().to_owned());
    let api_key =
        (!cfg.api_key().trim().is_empty()).then(|| cfg.api_key().to_owned());
    let trimmed_url = cfg.base_url.trim();
    let base_url_override = if cfg.protocol == DirectApiProtocol::LocalLlm
        && trimmed_url == tuulik_core::DEFAULT_LOCAL_LLM_ENDPOINT
    {
        None
    } else {
        Some(trimmed_url.to_owned())
    };
    let profile = ai_dock::ProviderProfile::AdkApi {
        preset_id: preset_id.to_owned(),
        protocol_override: Some(api_protocol),
        base_url_override,
        api_key,
        model,
        extra_headers: Vec::new(),
    };
    let secret = (!cfg.api_key().is_empty()).then(|| cfg.api_key());
    (profile, label, secret)
}

#[derive(Default)]
struct ToolCallIdTracker {
    next_seq: usize,
    open_by_name: HashMap<String, VecDeque<String>>,
}

impl ToolCallIdTracker {
    fn next_id(&mut self, name: &str, started: bool) -> String {
        if started {
            self.next_seq = self.next_seq.saturating_add(1);
            let id = format!("tool-{name}-{}", self.next_seq);
            self.open_by_name
                .entry(name.to_owned())
                .or_default()
                .push_back(id.clone());
            return id;
        }

        if let Some(queue) = self.open_by_name.get_mut(name) {
            let popped = queue.pop_front();
            if queue.is_empty() {
                self.open_by_name.remove(name);
            }
            if let Some(id) = popped {
                return id;
            }
        }

        self.next_seq = self.next_seq.saturating_add(1);
        format!("tool-{name}-{}", self.next_seq)
    }
}

fn map_ai_event_to_stream_kind(
    event: AiEvent,
    tracker: &Mutex<ToolCallIdTracker>,
) -> AssistantStreamEventKind {
    match event {
        AiEvent::Stage(stage) => {
            let label = match stage {
                AiStage::Queued => "queued",
                AiStage::Connecting => "connecting",
                AiStage::Thinking => "thinking",
                AiStage::Generating => "generating",
                AiStage::ToolRunning => "tool_running",
                AiStage::Completed => "completed",
            };
            AssistantStreamEventKind::StageChanged {
                stage: label.to_owned(),
            }
        }
        AiEvent::ThinkingDelta(delta) => {
            AssistantStreamEventKind::ThinkingDelta { delta }
        }
        AiEvent::TextDelta(delta) => {
            AssistantStreamEventKind::TextDelta { delta }
        }
        AiEvent::ToolCall { name, status } => {
            let started = matches!(status, ToolCallStatus::Started);
            let tool_call_id = tracker.lock().map_or_else(
                |_| format!("tool-{name}-fallback"),
                |mut guard| guard.next_id(&name, started),
            );
            let (mapped_status, summary) = match status {
                ToolCallStatus::Started => (AssistantToolStatus::Running, None),
                ToolCallStatus::Completed => {
                    (AssistantToolStatus::Completed, None)
                }
                ToolCallStatus::Failed(msg) => {
                    (AssistantToolStatus::Error, Some(msg))
                }
            };
            AssistantStreamEventKind::ToolCall {
                tool_call_id,
                title: name.clone(),
                name,
                status: mapped_status,
                summary,
                undo_token: None,
            }
        }
    }
}

/// Run a streaming assistant turn through `ai-dock`, emitting structured
/// [`AssistantStreamEventKind`] updates for every stage, thinking delta, text
/// delta, and tool call.
pub async fn run_assistant_turn_async<F>(
    backend: &AssistantBackendConfig,
    input: AssistantTurnInput,
    cancel: &CancelToken,
    on_event: F,
) -> Result<AssistantTurnOutput, AiError>
where
    F: Fn(AssistantStreamEventKind) + Send + Sync + 'static,
{
    if cancel.is_cancelled() {
        return Err(AiError::Cancelled);
    }

    let dock = shared_ai_dock()?;
    let (profile, provider_label, secret) = match backend {
        AssistantBackendConfig::DirectApi(cfg) => {
            if !matches!(
                cfg.protocol,
                DirectApiProtocol::Ollama | DirectApiProtocol::LocalLlm
            ) && cfg.api_key().trim().is_empty()
            {
                return Err(AiError::InvalidConfig(
                    "AI Engine API key must not be empty".to_owned(),
                ));
            }
            let (p, l, s) = direct_api_profile(cfg);
            (p, l.to_owned(), s)
        }
        #[cfg(feature = "ai-cli")]
        AssistantBackendConfig::Cli(cfg) => {
            cfg.validate()?;
            let command_override = cfg
                .binary_override
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let model = cfg
                .model_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let p = ai_dock::ProviderProfile::Cli {
                spec_id: cfg.tool.spec_id().to_owned(),
                command_override,
                args_override: None,
                model,
                working_dir: None,
                extra_args: cfg.extra_args.clone(),
                env: Vec::new(),
            };
            (p, format!("ai-cli:{}", cfg.tool.spec_id()), None)
        }
    };

    let (dock_cancel, _guard) = bridge_cancel_token(cancel);
    let session_mode = match input.session_key {
        Some(key) if !key.trim().is_empty() => SessionMode::Persistent {
            session_key: key.trim().to_owned(),
            idle_timeout: Some(Duration::from_mins(10)),
        },
        _ => SessionMode::OneShot,
    };
    let on_event = Arc::new(on_event);
    let tool_tracker = Arc::new(Mutex::new(ToolCallIdTracker::default()));

    let mut task =
        TaskDispatch::new("tuulik_assistant", input.system_instruction)
            .with_input(TaskInput::text(input.user_prompt))
            .with_isolation(IsolationPolicy::Isolated)
            .with_session_mode(session_mode)
            .with_timeout(input.timeout.max(Duration::from_secs(5)))
            .with_max_iterations(input.max_iterations.max(1))
            .with_cancel(dock_cancel)
            .with_on_event(move |ev| {
                let mapped = map_ai_event_to_stream_kind(ev, &tool_tracker);
                on_event(mapped);
            });

    if let Some(max_tok) = input.max_output_tokens {
        task = task.with_max_output_tokens(max_tok.max(64));
    }

    let is_ai_cli = !matches!(backend, AssistantBackendConfig::DirectApi(_));
    if input.mcp_server.is_some() {
        task = task.with_permissions(if input.allow_mcp_writes && !is_ai_cli {
            PermissionPolicy::AllowAll
        } else {
            PermissionPolicy::AllowReadOnly
        });
    } else {
        task = task.with_permissions(PermissionPolicy::DenyAll);
    }

    #[cfg(feature = "ai-cli")]
    if let Some(mcp) = input.mcp_server {
        let spec = ai_dock::McpServerSpec::Stdio {
            name: mcp.name,
            command: mcp.command,
            args: mcp.args,
            env: mcp.env,
        };
        task = task.with_mcp_server(spec);
    }

    let result = dock
        .dispatch(&profile, task)
        .await
        .map_err(|err| map_dock_error(err, &provider_label, secret))?;

    Ok(AssistantTurnOutput {
        text: result.text,
        reasoning: result.reasoning,
        model: result.model,
        tool_calls_made: result.tool_calls_made,
        warnings: result.warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extract_tool_call_id(ev: AssistantStreamEventKind) -> String {
        match ev {
            AssistantStreamEventKind::ToolCall { tool_call_id, .. } => {
                tool_call_id
            }
            other => panic!("expected ToolCall event, got {other:?}"),
        }
    }

    #[test]
    fn tool_call_id_tracker_pairs_started_and_terminal_events_fifo() {
        let tracker = Mutex::new(ToolCallIdTracker::default());
        let s1 = extract_tool_call_id(map_ai_event_to_stream_kind(
            AiEvent::ToolCall {
                name: "search_messages".to_owned(),
                status: ToolCallStatus::Started,
            },
            &tracker,
        ));
        let s2 = extract_tool_call_id(map_ai_event_to_stream_kind(
            AiEvent::ToolCall {
                name: "search_messages".to_owned(),
                status: ToolCallStatus::Started,
            },
            &tracker,
        ));
        let c1 = extract_tool_call_id(map_ai_event_to_stream_kind(
            AiEvent::ToolCall {
                name: "search_messages".to_owned(),
                status: ToolCallStatus::Completed,
            },
            &tracker,
        ));
        let f2 = extract_tool_call_id(map_ai_event_to_stream_kind(
            AiEvent::ToolCall {
                name: "search_messages".to_owned(),
                status: ToolCallStatus::Failed("boom".to_owned()),
            },
            &tracker,
        ));
        assert_ne!(s1, s2);
        assert_eq!(c1, s1);
        assert_eq!(f2, s2);

        // Unpaired terminal event allocates a fresh ID rather than panicking.
        let orphan = extract_tool_call_id(map_ai_event_to_stream_kind(
            AiEvent::ToolCall {
                name: "search_messages".to_owned(),
                status: ToolCallStatus::Completed,
            },
            &tracker,
        ));
        assert_ne!(orphan, s1);
        assert_ne!(orphan, s2);
    }
}
