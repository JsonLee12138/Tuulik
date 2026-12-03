//! Desktop-only local AI CLI adapter gated behind Cargo feature `ai-cli`
//! (ADR-001 & ADR-003).
//!
//! When `ai-cli` is disabled (default / Flutter mobile builds), this entire
//! module is omitted so no subprocess types enter the cross-platform core.

use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::error::AiError;
use crate::generative::{
    DiscoveredModel, GenerativeSlot, ModelLatencyResult,
    StructuredPromptRequest, StructuredPromptResponse,
};

/// Supported local AI CLI tool presets aligned with Ruum's `ai_cli` design.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AiCliTool {
    Agy,
    Pi,
    Codex,
    Custom,
}

impl AiCliTool {
    pub const fn default_binary(self) -> &'static str {
        match self {
            Self::Agy => "agy",
            Self::Pi => "pi",
            Self::Codex => "codex",
            Self::Custom => "",
        }
    }
}

/// Configuration for invoking a local desktop AI CLI executable.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiCliConfig {
    pub tool: AiCliTool,
    pub binary_override: Option<String>,
    pub model_id: Option<String>,
    pub extra_args: Vec<String>,
}

impl AiCliConfig {
    pub fn resolved_binary(&self) -> Result<&str, AiError> {
        let bin = self
            .binary_override
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.tool.default_binary());
        if bin.is_empty() {
            return Err(AiError::InvalidConfig(
                "custom AI CLI requires binary_override".to_owned(),
            ));
        }
        Ok(bin)
    }
}

/// Desktop local CLI [`GenerativeSlot`] implementation.
#[derive(Clone, Debug)]
pub struct AiCliSlot {
    config: AiCliConfig,
    label: String,
}

impl AiCliSlot {
    pub fn new(config: AiCliConfig) -> Result<Self, AiError> {
        let binary = config.resolved_binary()?.to_owned();
        let label = format!("ai-cli:{binary}");
        Ok(Self { config, label })
    }

    pub const fn config(&self) -> &AiCliConfig {
        &self.config
    }

    /// Build the subprocess [`Command`] without executing it (useful for unit
    /// testing argument layout and escaping).
    pub fn build_command(
        &self,
        request: &StructuredPromptRequest,
    ) -> Result<Command, AiError> {
        let binary = self.config.resolved_binary()?;
        let mut cmd = Command::new(binary);
        cmd.args(&self.config.extra_args);
        if let Some(model) = &self.config.model_id {
            cmd.args(["--model", model]);
        }
        cmd.env("TUULIK_AI_FROM", &request.from_email);
        cmd.env("TUULIK_AI_SUBJECT", &request.subject);
        Ok(cmd)
    }
}

impl GenerativeSlot for AiCliSlot {
    fn provider_name(&self) -> &str {
        &self.label
    }

    fn generate_structured(
        &self,
        request: &StructuredPromptRequest,
    ) -> Result<StructuredPromptResponse, AiError> {
        let _cmd = self.build_command(request)?;
        Err(AiError::Unavailable {
            provider: self.label.clone(),
            reason: "local AI CLI runner execution wired in Phase 3A"
                .to_owned(),
        })
    }

    fn list_models(&self) -> Result<Vec<DiscoveredModel>, AiError> {
        Ok(self
            .config
            .model_id
            .iter()
            .map(|id| DiscoveredModel {
                id: id.clone(),
                display_name: id.clone(),
            })
            .collect())
    }

    fn benchmark_latency(
        &self,
        model_id: &str,
    ) -> Result<ModelLatencyResult, AiError> {
        Err(AiError::Unavailable {
            provider: self.label.clone(),
            reason: format!(
                "CLI latency benchmark wired in Phase 3A for `{model_id}`"
            ),
        })
    }
}
