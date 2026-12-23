//! `tuulik-ai`: unified multi-AI engine combining System 1 [`DecisionSlot`],
//! System 2 [`GenerativeSlot`], [`AiRouter`], bounded L2 prompt assembly,
//! connectivity/latency benchmarking (`probe_ai_slot`), and the reserved v2
//! [`AgentBackend`] extension trait (ADR-003).
//!
//! Default builds are 100% platform-agnostic (zero subprocess dependencies) so
//! desktop and future Flutter mobile targets share the exact same crate.
//! Desktop local AI CLI execution is isolated behind `feature = "ai-cli"`.

pub mod assistant;
pub mod benchmark;
pub mod decision;
pub mod error;
pub mod generative;
pub mod http;
pub mod prompt_builder;
pub mod retry;
pub mod router;
pub mod translation;

#[cfg(feature = "ai-cli")]
pub use crate::generative::ai_cli as cli_adapter;

pub use assistant::{
    AssistantBackendConfig, AssistantMcpServer, AssistantTurnInput,
    AssistantTurnOutput, run_assistant_turn_async,
};
pub use benchmark::{
    DEFAULT_PROBE_TIMEOUT, list_ai_models_sync_with_secret,
    list_ai_models_with_secret, probe_ai_slot, probe_ai_slot_async,
    probe_ai_slot_sync_with_secret, probe_ai_slot_with_secret,
    resolve_ai_api_key,
};
#[cfg(feature = "ort-local")]
pub use decision::laya_onnx::{
    LayaChoiceResult, LayaOnnxConfig, LayaOnnxEngine,
};
pub use decision::{
    DecisionBackendKind, DecisionInput, DecisionOutput, DecisionSlot,
    JevApiConfig, JevApiSlot, JevBackend, LayaHttpSidecar, LayaSidecarConfig,
    LayaSidecarSlot, LightweightLlmDecisionSlot, SlotHealth,
    validate_loopback_http_url,
};
pub use error::AiError;
#[cfg(feature = "ai-cli")]
pub use generative::{
    AcpAgentBackend, AcpClientConfig, AiCliBackend, AiCliConfig, AiCliSlot,
    AiCliTool,
};
pub use generative::{
    AgentBackend, AgentBackendKind, AgentTurnRequest, AgentTurnResponse,
    DirectApiBackend, DirectApiConfig, DirectApiProtocol, DirectApiSlot,
    DiscoveredModel, GenerativeSlot, LocalLlmBridge, ModelLatencyResult,
    ParsedBatchTriageItem, ParsedTriageJson, RawPromptResponse,
    StructuredPromptRequest, StructuredPromptResponse, detect_local_ai_tools,
    detect_local_ai_tools_async, enforce_read_only_mcp_server,
    extract_batch_triage_json, extract_structured_triage_json,
    launch_ai_cli_login, launch_ai_cli_login_async, local_llm_bridge,
    readonly_mcp_server, register_local_llm_bridge,
    register_readonly_mcp_server, sanitize_raw_generative_text,
};
pub use http::{
    CancelToken, DEFAULT_AI_CONNECT_TIMEOUT, DEFAULT_AI_HTTP_TIMEOUT,
    DEFAULT_AI_STREAM_IDLE_TIMEOUT, HttpRequestPolicy, HttpResponse,
    MAX_HTTP_RESPONSE_BYTES, is_allowed_loopback_hostname, redact_secret,
};
pub use prompt_builder::{
    BuiltL2Prompt, CategoryPromptSpec, CorrectionMemoryExample,
    DEFAULT_TOP_K_MEMORIES, L2PromptInput, MAX_CATEGORIES_TOKENS,
    MAX_FEW_SHOT_TOKENS, MAX_GLOBAL_PREFERENCE_TOKENS, MAX_L2_PROMPT_TOKENS,
    build_l2_prompt, estimate_tokens, recall_top_k_memories,
    sanitize_prompt_inline, tokenize_keywords, truncate_utf8_to_tokens,
};
pub use retry::{
    DEFAULT_AI_MAX_RETRIES, DEFAULT_AI_RETRY_BASE_DELAY,
    DEFAULT_AI_RETRY_MAX_DELAY, RetryPolicy, backoff_with_jitter,
    run_with_retry,
};
pub use router::{
    AiRouter, DEFAULT_CONFIDENCE_THRESHOLD, RoutePath, RoutedTriageResult,
};
pub use translation::{
    BatchTranslationResult, build_translation_system_instruction,
    translate_batch_with_generative_slot,
};

#[cfg(test)]
mod tests;
