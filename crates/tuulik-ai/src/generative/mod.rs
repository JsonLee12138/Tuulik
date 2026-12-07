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
pub mod direct_api;
#[cfg(feature = "ai-cli")]
pub(crate) mod exec_path;

use std::fmt;

use serde::{Deserialize, Serialize};
use tuulik_core::Urgency;
use zeroize::Zeroizing;

#[cfg(feature = "ai-cli")]
pub use self::acp::{AcpAgentBackend, AcpClientConfig};
#[cfg(feature = "ai-cli")]
pub use self::ai_cli::{
    AiCliBackend, AiCliConfig, AiCliSlot, AiCliTool, CliInvocationPlan,
    WINDOWS_CLI_STDIN_THRESHOLD, WINDOWS_CREATE_NO_WINDOW,
};
pub use self::direct_api::{DirectApiBackend, DirectApiSlot};
use crate::error::AiError;
use crate::http::DEFAULT_AI_HTTP_TIMEOUT;

/// Supported Direct API wire protocols for [`DirectApiSlot`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DirectApiProtocol {
    OpenAi,
    Anthropic,
    OpenAiCompatible,
    Ollama,
}

/// Redacted Direct API configuration.
#[derive(Clone)]
pub struct DirectApiConfig {
    pub protocol: DirectApiProtocol,
    pub base_url: String,
    pub model_id: String,
    pub timeout_ms: u64,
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
        Ok(Self {
            protocol,
            base_url,
            model_id: model_id.into(),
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

impl fmt::Debug for DirectApiConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DirectApiConfig")
            .field("protocol", &self.protocol)
            .field("base_url", &self.base_url)
            .field("model_id", &self.model_id)
            .field("timeout_ms", &self.timeout_ms)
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
    pub max_output_tokens: u32,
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

/// System 2 generative AI capability slot.
pub trait GenerativeSlot: Send + Sync {
    fn provider_name(&self) -> &str;

    fn generate_structured(
        &self,
        request: &StructuredPromptRequest,
    ) -> Result<StructuredPromptResponse, AiError>;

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

#[derive(Deserialize)]
struct WireGenerativeTriage {
    #[serde(alias = "categoryId", alias = "category_id", alias = "category")]
    category: Option<String>,
    urgency: Option<String>,
    summary: Option<String>,
    confidence: Option<f32>,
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
    let json_slice = extract_first_json_object(&cleaned).ok_or_else(|| {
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

fn extract_first_json_object(input: &str) -> Option<&str> {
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
        match ch {
            '"' if start.is_some() => in_string = true,
            '{' => {
                if start.is_none() {
                    start = Some(idx);
                }
                depth += 1;
            }
            '}' if start.is_some() => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    let s = start?;
                    return Some(&input[s..=idx]);
                }
            }
            _ => {}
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
