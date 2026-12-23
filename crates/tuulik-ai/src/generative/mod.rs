//! System 2 generative slot (`GenerativeSlot`) and v2 `AgentBackend` boundary
//! (ADR-003).
//!
//! Direct API providers (`OpenAI`, `Anthropic`, `OpenAI-compatible`, `Ollama`)
//! compile on every platform. Desktop local CLI adapters live exclusively
//! behind `#[cfg(feature = "ai-cli")]`.
//!
//! [`AgentBackend`] is explicitly reserved for v2 integration with Ruum's
//! unified ACP module; v1 does not implement ACP.

#[cfg(feature = "ai-cli")]
pub mod acp;
#[cfg(feature = "ai-cli")]
pub mod ai_cli;
pub mod cli_auth;
pub mod direct_api;
pub(crate) mod dock_bridge;

use std::fmt;

use serde::{Deserialize, Serialize};
use tuulik_core::Urgency;
use zeroize::Zeroizing;

#[cfg(feature = "ai-cli")]
pub use self::acp::{AcpAgentBackend, AcpClientConfig};
#[cfg(feature = "ai-cli")]
pub use self::ai_cli::{AiCliBackend, AiCliConfig, AiCliSlot, AiCliTool};
pub use self::cli_auth::{launch_ai_cli_login, launch_ai_cli_login_async};
pub use self::direct_api::{DirectApiBackend, DirectApiSlot};
pub use self::dock_bridge::{
    LocalLlmBridge, detect_local_ai_tools, detect_local_ai_tools_async,
    enforce_read_only_mcp_server, local_llm_bridge, readonly_mcp_server,
    register_local_llm_bridge, register_readonly_mcp_server,
};
use crate::error::AiError;
use crate::http::{
    CancelToken, DEFAULT_AI_CONNECT_TIMEOUT, DEFAULT_AI_HTTP_TIMEOUT,
    DEFAULT_AI_STREAM_IDLE_TIMEOUT,
};
use crate::retry::DEFAULT_AI_MAX_RETRIES;

/// Supported Direct API wire protocols for [`DirectApiSlot`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DirectApiProtocol {
    OpenAi,
    Anthropic,
    OpenAiCompatible,
    Ollama,
    LocalLlm,
}

/// Redacted Direct API configuration.
#[derive(Clone)]
pub struct DirectApiConfig {
    pub protocol: DirectApiProtocol,
    pub base_url: String,
    pub model_id: String,
    pub timeout_ms: u64,
    pub connect_timeout_ms: u64,
    pub stream_idle_timeout_ms: u64,
    pub max_retries: u32,
    pub(crate) explicit_timeout_override: bool,
    api_key: Zeroizing<String>,
}

impl DirectApiConfig {
    pub fn new(
        protocol: DirectApiProtocol,
        base_url: impl Into<String>,
        model_id: impl Into<String>,
        api_key: impl Into<String>,
    ) -> Result<Self, AiError> {
        let base_url = base_url.into();
        if base_url.trim().is_empty() {
            return Err(AiError::InvalidConfig(
                "direct API base_url must not be empty".to_owned(),
            ));
        }
        if protocol == DirectApiProtocol::LocalLlm {
            tuulik_core::validate_loopback_http_endpoint(&base_url).map_err(
                |err| {
                    AiError::SecurityRejected(format!(
                        "localLlm base_url must be a loopback http:// URL: {err}"
                    ))
                },
            )?;
        }
        Ok(Self {
            protocol,
            base_url,
            model_id: model_id.into(),
            timeout_ms: u64::try_from(DEFAULT_AI_HTTP_TIMEOUT.as_millis())
                .unwrap_or(20_000),
            connect_timeout_ms: u64::try_from(
                DEFAULT_AI_CONNECT_TIMEOUT.as_millis(),
            )
            .unwrap_or(60_000),
            stream_idle_timeout_ms: u64::try_from(
                DEFAULT_AI_STREAM_IDLE_TIMEOUT.as_millis(),
            )
            .unwrap_or(300_000),
            max_retries: DEFAULT_AI_MAX_RETRIES,
            explicit_timeout_override: false,
            api_key: Zeroizing::new(api_key.into()),
        })
    }

    #[must_use]
    pub const fn with_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.timeout_ms = timeout_ms;
        self.explicit_timeout_override = true;
        self
    }

    #[must_use]
    pub const fn with_connect_timeout_ms(
        mut self,
        connect_timeout_ms: u64,
    ) -> Self {
        self.connect_timeout_ms = connect_timeout_ms;
        self
    }

    #[must_use]
    pub const fn with_stream_idle_timeout_ms(
        mut self,
        stream_idle_timeout_ms: u64,
    ) -> Self {
        self.stream_idle_timeout_ms = stream_idle_timeout_ms;
        self
    }

    #[must_use]
    pub const fn with_max_retries(mut self, max_retries: u32) -> Self {
        self.max_retries = max_retries;
        self
    }

    pub fn has_api_key(&self) -> bool {
        !self.api_key.trim().is_empty()
    }

    pub(crate) fn api_key(&self) -> &str {
        self.api_key.as_str()
    }
}

impl fmt::Debug for DirectApiConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DirectApiConfig")
            .field("protocol", &self.protocol)
            .field("base_url", &self.base_url)
            .field("model_id", &self.model_id)
            .field("timeout_ms", &self.timeout_ms)
            .field("connect_timeout_ms", &self.connect_timeout_ms)
            .field("stream_idle_timeout_ms", &self.stream_idle_timeout_ms)
            .field("max_retries", &self.max_retries)
            .field("explicit_timeout_override", &self.explicit_timeout_override)
            .field("api_key", &"<redacted>")
            .finish()
    }
}

/// Bounded prompt payload sent to a System 2 [`GenerativeSlot`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructuredPromptRequest {
    pub system_instruction: String,
    pub from_email: String,
    pub subject: String,
    pub body_preview: String,
    /// Optional explicit output token cap (`None` omits `max_tokens` for
    /// `OpenAI` & `Ollama` so reasoning models never truncate mid-thought;
    /// `Anthropic` uses `8192` when `None`).
    #[serde(default)]
    pub max_output_tokens: Option<u32>,
    /// Optional pre-rendered, token-budgeted user prompt (produced by
    /// [`crate::prompt_builder::build_l2_prompt`]). When `Some`,
    /// [`Self::render_user_prompt`] returns it verbatim without re-wrapping
    /// `From:`/`Subject:`/`Body:` headers a second time.
    #[serde(default)]
    pub pre_rendered_user_prompt: Option<String>,
}

impl StructuredPromptRequest {
    /// Format a compact user prompt combining sender, subject, and body, or
    /// return [`Self::pre_rendered_user_prompt`] verbatim when already rendered
    /// within the `<= 4,000` token L2 budget.
    pub fn render_user_prompt(&self) -> String {
        if let Some(pre) = &self.pre_rendered_user_prompt {
            return pre.clone();
        }
        format!(
            "From: {}\nSubject: {}\nBody:\n{}",
            self.from_email, self.subject, self.body_preview
        )
    }
}

/// Structured classification and summary output from System 2.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructuredPromptResponse {
    pub category_id: String,
    pub urgency: Urgency,
    pub summary: Option<String>,
    pub confidence: f32,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub latency_ms: u32,
}

/// Discovered model entry from a provider catalog.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredModel {
    pub id: String,
    pub display_name: String,
}

/// Latency benchmark measurement for a single model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelLatencyResult {
    pub model_id: String,
    pub latency_ms: u32,
}

/// Raw response text and token metrics from a System 2 generative provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawPromptResponse {
    pub raw_text: String,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub latency_ms: u32,
}

/// System 2 generative AI capability slot.
pub trait GenerativeSlot: Send + Sync {
    fn provider_name(&self) -> &str;

    fn generate_structured(
        &self,
        request: &StructuredPromptRequest,
    ) -> Result<StructuredPromptResponse, AiError>;

    /// Generate a raw prompt response while observing cooperative cancellation.
    fn generate_raw_with_cancel(
        &self,
        _request: &StructuredPromptRequest,
        _cancel: &CancelToken,
    ) -> Result<RawPromptResponse, AiError> {
        Err(AiError::Unavailable {
            provider: self.provider_name().to_owned(),
            reason: "raw batch generation is not supported by this provider"
                .to_owned(),
        })
    }

    /// Generate free-form plain text (without enforcing provider JSON mode)
    /// while observing cooperative cancellation.
    fn generate_text_with_cancel(
        &self,
        request: &StructuredPromptRequest,
        cancel: &CancelToken,
    ) -> Result<RawPromptResponse, AiError> {
        self.generate_raw_with_cancel(request, cancel)
    }

    /// Whether parallel batch L2 calls (`concurrency = 2`) are safe and helpful.
    fn supports_parallel_batch(&self) -> bool {
        false
    }

    fn list_models(&self) -> Result<Vec<DiscoveredModel>, AiError>;

    fn benchmark_latency(
        &self,
        model_id: &str,
    ) -> Result<ModelLatencyResult, AiError>;
}

/// Parsed fields extracted from an LLM's JSON response text.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedTriageJson {
    pub category_id: String,
    pub urgency: Urgency,
    pub summary: Option<String>,
    pub confidence: f32,
}

/// Parsed classification entry for a single message inside a batch JSON reply.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedBatchTriageItem {
    pub message_id: String,
    pub category_id: String,
    pub urgency: Urgency,
    pub summary: Option<String>,
    pub confidence: f32,
}

#[derive(Deserialize)]
struct WireGenerativeTriage {
    #[serde(alias = "id", alias = "messageId", alias = "message_id")]
    id: Option<String>,
    #[serde(alias = "categoryId", alias = "category_id", alias = "category")]
    category: Option<String>,
    urgency: Option<String>,
    summary: Option<String>,
    confidence: Option<f32>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum WireBatchEnvelope {
    Array(Vec<WireGenerativeTriage>),
    Object {
        #[serde(alias = "items", alias = "results", alias = "classifications")]
        items: Vec<WireGenerativeTriage>,
    },
}

fn validate_wire_triage(
    parsed: WireGenerativeTriage,
) -> Result<ParsedTriageJson, AiError> {
    let category_id = parsed
        .category
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            AiError::InvalidResponse(
                "structured triage JSON missing `categoryId`".to_owned(),
            )
        })?;

    let urgency_raw = parsed
        .urgency
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .ok_or_else(|| {
            AiError::InvalidResponse(
                "structured triage JSON missing `urgency`".to_owned(),
            )
        })?;
    let urgency = Urgency::from_db(&urgency_raw).ok_or_else(|| {
        AiError::InvalidResponse(format!(
            "structured triage JSON returned invalid urgency `{urgency_raw}`"
        ))
    })?;

    let raw_conf = parsed.confidence.unwrap_or(0.8);
    if !raw_conf.is_finite() {
        return Err(AiError::InvalidResponse(
            "structured triage JSON confidence must be finite".to_owned(),
        ));
    }
    let confidence = raw_conf.clamp(0.0, 1.0);
    let summary = parsed
        .summary
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());

    Ok(ParsedTriageJson {
        category_id,
        urgency,
        summary,
        confidence,
    })
}

/// Robustly extract structured triage JSON from raw LLM output.
///
/// Strips `<think>...</think>` reasoning blocks, strips markdown code fences
/// (```` ```json ... ``` ````), locates the first balanced `{ ... }` JSON
/// object inside surrounding prose, and strictly validates schema fields.
pub fn extract_structured_triage_json(
    raw_text: &str,
) -> Result<ParsedTriageJson, AiError> {
    let without_think = strip_think_blocks(raw_text);
    let cleaned = strip_markdown_fences(&without_think);
    let json_slice = extract_first_balanced_json(&cleaned, '{', '}')
        .ok_or_else(|| {
            AiError::InvalidResponse(
                "model output did not contain a valid JSON object".to_owned(),
            )
        })?;

    let parsed: WireGenerativeTriage = serde_json::from_str(json_slice)
        .map_err(|err| {
            AiError::InvalidResponse(format!(
                "failed to parse structured triage JSON: {err}"
            ))
        })?;

    validate_wire_triage(parsed)
}

/// Extract batch triage JSON classifications (`{"items":[...]}` or `[...]`)
/// from raw LLM output.
pub fn extract_batch_triage_json(
    raw_text: &str,
) -> Result<Vec<ParsedBatchTriageItem>, AiError> {
    let without_think = strip_think_blocks(raw_text);
    let cleaned = strip_markdown_fences(&without_think);

    let first_obj = cleaned.find('{');
    let first_arr = cleaned.find('[');
    let json_slice = match (first_obj, first_arr) {
        (Some(obj_idx), Some(arr_idx)) if arr_idx < obj_idx => {
            extract_first_balanced_json(&cleaned, '[', ']')
        }
        (None, Some(_)) => extract_first_balanced_json(&cleaned, '[', ']'),
        (Some(_), _) => extract_first_balanced_json(&cleaned, '{', '}'),
        (None, None) => None,
    }
    .ok_or_else(|| {
        AiError::InvalidResponse(
            "model output did not contain a batch JSON payload".to_owned(),
        )
    })?;

    let envelope: WireBatchEnvelope = serde_json::from_str(json_slice)
        .map_err(|err| {
            AiError::InvalidResponse(format!(
                "failed to parse batch triage JSON: {err}"
            ))
        })?;
    let raw_items = match envelope {
        WireBatchEnvelope::Array(items)
        | WireBatchEnvelope::Object { items } => items,
    };

    let mut out = Vec::with_capacity(raw_items.len());
    for mut item in raw_items {
        let Some(message_id) = item
            .id
            .take()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if let Ok(valid) = validate_wire_triage(item) {
            out.push(ParsedBatchTriageItem {
                message_id,
                category_id: valid.category_id,
                urgency: valid.urgency,
                summary: valid.summary,
                confidence: valid.confidence,
            });
        }
    }

    if out.is_empty() {
        return Err(AiError::InvalidResponse(
            "batch triage JSON returned zero valid classified items".to_owned(),
        ));
    }
    Ok(out)
}

/// Strip `<think>...</think>` blocks and outer markdown code fences from raw
/// plain-text LLM output so downstream consumers receive clean prose.
pub fn sanitize_raw_generative_text(raw: &str) -> String {
    let without_think = strip_think_blocks(raw);
    let trimmed = without_think.trim();
    if trimmed.starts_with("```") {
        strip_markdown_fences(trimmed)
    } else {
        trimmed.to_owned()
    }
}

fn strip_think_blocks(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    loop {
        let lower = rest.to_ascii_lowercase();
        let Some(start) = lower.find("<think>") else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..start]);
        let after_open = &rest[start + "<think>".len()..];
        let lower_after = after_open.to_ascii_lowercase();
        if let Some(end) = lower_after.find("</think>") {
            rest = &after_open[end + "</think>".len()..];
        } else {
            // Unclosed think block: discard remainder.
            break;
        }
    }
    out
}

fn strip_markdown_fences(input: &str) -> String {
    let trimmed = input.trim();
    if let Some(after_open) = trimmed.strip_prefix("```") {
        // Drop optional language tag on the opening fence line.
        let body = after_open
            .find('\n')
            .map_or(after_open, |nl| &after_open[nl + 1..]);
        let without_close = body
            .rfind("```")
            .map_or(body, |close_idx| &body[..close_idx]);
        return without_close.trim().to_owned();
    }
    // Also handle prose containing a fenced ```json ... ``` block.
    if let Some(fence_start) = trimmed.find("```") {
        let after_fence = &trimmed[fence_start + 3..];
        let after_tag = after_fence
            .find('\n')
            .map_or(after_fence, |nl| &after_fence[nl + 1..]);
        if let Some(fence_end) = after_tag.find("```") {
            let candidate = after_tag[..fence_end].trim();
            if candidate.contains('{') && candidate.contains('}') {
                return candidate.to_owned();
            }
        }
    }
    trimmed.to_owned()
}

fn extract_first_balanced_json(
    input: &str,
    open: char,
    close: char,
) -> Option<&str> {
    let mut start = None;
    let mut depth = 0_usize;
    let mut in_string = false;
    let mut escaped = false;

    for (idx, ch) in input.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        if ch == '"' && start.is_some() {
            in_string = true;
        } else if ch == open {
            if start.is_none() {
                start = Some(idx);
            }
            depth += 1;
        } else if ch == close && start.is_some() {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                let s = start?;
                return Some(&input[s..=idx]);
            }
        }
    }
    None
}

/// Backend family for [`AgentBackend`].
///
/// v1 supports `DirectApi` and desktop feature-gated `AiCli`. ACP is
/// intentionally omitted in v1 and reserved for v2 integration with Ruum's
/// unified ACP module.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentBackendKind {
    DirectApi,
    AiCli,
    Acp,
    /// Reserved alias retained for backward compatibility.
    AcpReserved,
}

/// Request envelope for future multi-turn / ACP agent backends (v2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTurnRequest {
    pub session_id: String,
    pub prompt: String,
    pub allow_tools: bool,
}

/// Response envelope for [`AgentBackend`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTurnResponse {
    pub session_id: String,
    pub output_text: String,
    pub latency_ms: u32,
}

/// Reserved v2 extension trait for unifying Direct API, local CLI, and Ruum's
/// ACP backend without modifying upper layers (ADR-003).
pub trait AgentBackend: Send + Sync {
    fn kind(&self) -> AgentBackendKind;

    fn execute_turn(
        &self,
        request: &AgentTurnRequest,
    ) -> Result<AgentTurnResponse, AiError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_batch_triage_json_parses_object_and_array_and_strips_think() {
        let wrapped = r#"<think>grouping messages carefully</think>
```json
{"items":[
  {"id":"m1","categoryId":"verification","urgency":"instant","confidence":0.97},
  {"messageId":"m2","category":"finance","urgency":"digest","summary":"Invoice ready","confidence":0.84},
  {"id":"","categoryId":"work","urgency":"digest"},
  {"id":"m3","categoryId":"work","urgency":"bogus"}
]}
```"#;
        let parsed = extract_batch_triage_json(wrapped).expect("batch object");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].message_id, "m1");
        assert_eq!(parsed[0].category_id, "verification");
        assert_eq!(parsed[0].urgency, Urgency::Instant);
        assert_eq!(parsed[1].message_id, "m2");
        assert_eq!(parsed[1].category_id, "finance");
        assert_eq!(parsed[1].summary.as_deref(), Some("Invoice ready"));

        let top_array = r#"Here is the classification:
[{"message_id":"m9","category_id":"newsletter","urgency":"silent","confidence":0.91}]"#;
        let parsed_arr =
            extract_batch_triage_json(top_array).expect("batch array");
        assert_eq!(parsed_arr.len(), 1);
        assert_eq!(parsed_arr[0].message_id, "m9");
        assert_eq!(parsed_arr[0].category_id, "newsletter");
        assert_eq!(parsed_arr[0].urgency, Urgency::Silent);
    }
}
