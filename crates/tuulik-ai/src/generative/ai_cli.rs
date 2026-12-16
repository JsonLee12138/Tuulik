//! Desktop-only local AI CLI backend (`AiCliSlot`) backed by `ai-dock`.
//!
//! Only compiled when the `ai-cli` Cargo feature is enabled. Core crates
//! (`tuulik-ai` default features) stay 100% portable with zero `tokio::process`
//! or desktop CLI dependencies.

use std::collections::HashSet;
use std::process::Command;
use std::time::Duration;

use ai_dock::{
    IsolationPolicy, PermissionPolicy, ProbeOptions, ProviderProfile,
    SessionMode, TaskDispatch, TaskInput,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::dock_bridge::{
    bridge_cancel_token, map_dock_error, shared_ai_dock, tokens_u32,
};
use super::{
    DiscoveredModel, GenerativeSlot, ModelLatencyResult, RawPromptResponse,
    StructuredPromptRequest, StructuredPromptResponse,
    extract_structured_triage_json,
};
use crate::error::AiError;
use crate::http::{
    CancelToken, DEFAULT_AI_STREAM_IDLE_TIMEOUT, run_async_blocking,
};

/// Win32 `CREATE_NO_WINDOW` (`0x0800_0000`) process creation flag used to
/// prevent desktop CLI invocations from flashing console windows on Windows.
pub const WINDOWS_CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Maximum prompt character count passed on Windows `CreateProcessW`
/// command lines before piping the prompt through `stdin` instead.
pub const WINDOWS_CLI_STDIN_THRESHOLD: usize = 5_500;

/// Supported local AI CLI tool presets (including dynamic `ai-dock` spec IDs
/// via [`Self::Other`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AiCliTool {
    Agy,
    Pi,
    Codex,
    Custom,
    Other(String),
}

impl AiCliTool {
    #[must_use]
    pub const fn default_binary(&self) -> &str {
        match self {
            Self::Agy => "agy",
            Self::Pi => "pi",
            Self::Codex => "codex",
            Self::Custom => "",
            Self::Other(id) => id.as_str(),
        }
    }

    #[must_use]
    pub const fn spec_id(&self) -> &str {
        match self {
            Self::Agy => "agy",
            Self::Pi => "pi",
            Self::Codex => "codex",
            Self::Custom => "custom",
            Self::Other(id) => id.as_str(),
        }
    }

    #[must_use]
    pub fn from_core_preset(preset: Option<&tuulik_core::CliPreset>) -> Self {
        match preset {
            Some(tuulik_core::CliPreset::Agy) => Self::Agy,
            Some(tuulik_core::CliPreset::Pi) => Self::Pi,
            Some(tuulik_core::CliPreset::Codex) => Self::Codex,
            Some(tuulik_core::CliPreset::Other(id)) => Self::Other(id.clone()),
            Some(tuulik_core::CliPreset::Custom) | None => Self::Custom,
        }
    }
}

impl Serialize for AiCliTool {
    fn serialize<S: Serializer>(
        &self,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.spec_id())
    }
}

impl<'de> Deserialize<'de> for AiCliTool {
    fn deserialize<D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        let normalized = raw.trim().to_ascii_lowercase();
        if normalized.is_empty() {
            return Err(serde::de::Error::custom(
                "AI CLI tool spec_id must not be empty",
            ));
        }
        Ok(match normalized.as_str() {
            "agy" => Self::Agy,
            "pi" => Self::Pi,
            "codex" => Self::Codex,
            "custom" => Self::Custom,
            _ => Self::Other(normalized),
        })
    }
}

/// Configuration for invoking a local desktop AI CLI executable.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiCliConfig {
    pub tool: AiCliTool,
    #[serde(default)]
    pub binary_override: Option<String>,
    #[serde(default)]
    pub model_id: Option<String>,
    #[serde(default)]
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
        validate_cli_arg("binary", bin)?;
        Ok(bin)
    }

    pub fn validate(&self) -> Result<(), AiError> {
        let _ = self.resolved_binary()?;
        if let Some(model) = self.model_id.as_deref()
            && !model.trim().is_empty()
        {
            validate_cli_arg("model_id", model)?;
        }
        for arg in &self.extra_args {
            validate_cli_arg("extra_args", arg)?;
            if tuulik_core::is_cli_model_flag(arg) {
                return Err(AiError::InvalidConfig(
                    "cli extra_args must not include `--model` or `-m`; set `model_id` instead"
                        .to_owned(),
                ));
            }
        }
        Ok(())
    }
}

/// Platform-aware command & `stdin` execution plan returned by
/// [`AiCliSlot::plan_invocation`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CliInvocationPlan {
    pub program: String,
    pub args: Vec<String>,
    pub stdin_payload: Option<String>,
    pub piped_due_to_windows_limit: bool,
    pub creation_flags: Option<u32>,
}

/// Desktop local CLI [`GenerativeSlot`] implementation backed by `ai-dock`.
#[derive(Clone, Debug)]
pub struct AiCliSlot {
    config: AiCliConfig,
    label: String,
    timeout: Duration,
}

/// Ergonomic alias for [`AiCliSlot`].
pub type AiCliBackend = AiCliSlot;

impl AiCliSlot {
    pub fn new(config: AiCliConfig) -> Result<Self, AiError> {
        config.validate()?;
        let binary = config.resolved_binary()?.to_owned();
        let label = format!("ai-cli:{binary}");
        Ok(Self {
            config,
            label,
            timeout: DEFAULT_AI_STREAM_IDLE_TIMEOUT,
        })
    }

    #[must_use]
    pub const fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    #[must_use]
    pub const fn config(&self) -> &AiCliConfig {
        &self.config
    }

    fn effective_model<'a>(
        &'a self,
        model_override: Option<&'a str>,
    ) -> Result<Option<&'a str>, AiError> {
        let model = model_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.config
                    .model_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            });
        if let Some(m) = model {
            validate_cli_arg("model_override", m)?;
        }
        Ok(model)
    }

    fn build_profile(
        &self,
        model_override: Option<&str>,
        request: Option<&StructuredPromptRequest>,
    ) -> Result<ProviderProfile, AiError> {
        self.config.validate()?;
        let model = self.effective_model(model_override)?.map(str::to_owned);
        let command_override = self
            .config
            .binary_override
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let env = request.map_or_else(Vec::new, |req| {
            vec![
                (
                    "TUULIK_AI_FROM".to_owned(),
                    sanitize_env_value(&req.from_email),
                ),
                (
                    "TUULIK_AI_SUBJECT".to_owned(),
                    sanitize_env_value(&req.subject),
                ),
            ]
        });

        Ok(ProviderProfile::Cli {
            spec_id: self.config.tool.spec_id().to_owned(),
            command_override,
            args_override: None,
            model,
            working_dir: None,
            extra_args: self.config.extra_args.clone(),
            env,
        })
    }

    /// Build a cross-platform invocation plan for a prompt without spawning.
    ///
    /// When `is_windows` is `true`, sets `creation_flags` to
    /// [`WINDOWS_CREATE_NO_WINDOW`] and pipes prompts exceeding
    /// [`WINDOWS_CLI_STDIN_THRESHOLD`] characters via `stdin` (avoiding the
    /// Win32 `32,767`-character command-line length limit).
    pub fn plan_invocation(
        &self,
        prompt: &str,
        model_override: Option<&str>,
        is_windows: bool,
    ) -> Result<CliInvocationPlan, AiError> {
        self.config.validate()?;
        let program = self.config.resolved_binary()?.to_owned();
        let effective_model = self.effective_model(model_override)?;

        let piped_due_to_windows_limit =
            is_windows && prompt.chars().count() > WINDOWS_CLI_STDIN_THRESHOLD;
        let stdin_payload = piped_due_to_windows_limit
            .then(|| compress_whitespace_for_stdin(prompt));

        let mut args = Vec::new();
        match self.config.tool {
            AiCliTool::Agy => {
                args.push("-p".to_owned());
                if piped_due_to_windows_limit {
                    args.push("-".to_owned());
                } else {
                    args.push(prompt.to_owned());
                }
                args.push("--disable-slash-commands".to_owned());
            }
            AiCliTool::Pi => {
                args.push("-p".to_owned());
                if piped_due_to_windows_limit {
                    args.push("-".to_owned());
                } else {
                    args.push(prompt.to_owned());
                }
                args.push("--no-session".to_owned());
                args.push("--offline".to_owned());
            }
            AiCliTool::Codex => {
                args.push("exec".to_owned());
                if piped_due_to_windows_limit {
                    args.push("-".to_owned());
                } else {
                    args.push(prompt.to_owned());
                }
                args.push("--skip-git-repo-check".to_owned());
                args.push("--ephemeral".to_owned());
            }
            AiCliTool::Custom | AiCliTool::Other(_) => {
                if !piped_due_to_windows_limit {
                    args.push(prompt.to_owned());
                }
            }
        }

        if let Some(model) = effective_model {
            args.push("--model".to_owned());
            args.push(model.to_owned());
        }
        args.extend(self.config.extra_args.iter().cloned());

        Ok(CliInvocationPlan {
            program,
            args,
            stdin_payload,
            piped_due_to_windows_limit,
            creation_flags: is_windows.then_some(WINDOWS_CREATE_NO_WINDOW),
        })
    }

    /// Construct an isolated, argument-safe [`std::process::Command`] without
    /// spawning it (`cargo xtask check-core` & unit tests verify this path).
    pub fn build_command(
        &self,
        request: &StructuredPromptRequest,
    ) -> Result<Command, AiError> {
        let prompt = format!(
            "{}\n\n{}",
            request.system_instruction,
            request.render_user_prompt()
        );
        let plan = self.plan_invocation(&prompt, None, cfg!(windows))?;
        let mut cmd = Command::new(&plan.program);
        cmd.args(&plan.args);
        cmd.env("TUULIK_AI_FROM", sanitize_env_value(&request.from_email));
        cmd.env("TUULIK_AI_SUBJECT", sanitize_env_value(&request.subject));
        Ok(cmd)
    }

    /// Verify CLI executable availability and health via `ai-dock`.
    pub async fn test_connection_async(
        &self,
        cancel: &CancelToken,
    ) -> Result<String, AiError> {
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }
        let dock = shared_ai_dock()?;
        let profile = self.build_profile(None, None)?;
        let (dock_cancel, _guard) = bridge_cancel_token(cancel);
        let opts = ProbeOptions::default()
            .with_timeout(self.timeout.max(Duration::from_millis(50)))
            .with_cancel(dock_cancel);

        let conn = dock
            .test_connection_with_options(&profile, opts)
            .await
            .map_err(|err| map_dock_error(err, &self.label, None))?;

        if conn.ok {
            Ok(conn.summary)
        } else {
            Err(AiError::Unavailable {
                provider: self.label.clone(),
                reason: if conn.summary.trim().is_empty() {
                    "AI CLI binary is unavailable".to_owned()
                } else {
                    conn.summary
                },
            })
        }
    }

    /// Discover supported models for the configured CLI preset (`agy`, `pi`,
    /// `codex`) or return an empty list with an explanatory note (`custom`).
    pub async fn discover_models_async(
        &self,
        cancel: &CancelToken,
    ) -> Result<(Vec<DiscoveredModel>, Option<String>), AiError> {
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }
        let dock = shared_ai_dock()?;
        let profile = self.build_profile(None, None)?;
        let (dock_cancel, _guard) = bridge_cancel_token(cancel);
        let opts = ProbeOptions::default()
            .with_timeout(self.timeout.max(Duration::from_millis(50)))
            .with_cancel(dock_cancel);

        let discovery = dock
            .discover_models_with_options(&profile, opts)
            .await
            .map_err(|err| map_dock_error(err, &self.label, None))?;

        let mut seen = HashSet::new();
        let mut models = Vec::new();
        for item in discovery.models {
            let trimmed = item.id.trim().to_owned();
            if trimmed.is_empty() || !seen.insert(trimmed.clone()) {
                continue;
            }
            let display_name = if item.label.trim().is_empty() {
                trimmed.clone()
            } else {
                item.label
            };
            models.push(DiscoveredModel {
                id: trimmed,
                display_name,
            });
        }

        if let Some(configured) = self
            .config
            .model_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            && seen.insert(configured.to_owned())
        {
            models.push(DiscoveredModel {
                id: configured.to_owned(),
                display_name: configured.to_owned(),
            });
        }

        Ok((models, discovery.note))
    }

    /// Measure CLI round-trip latency for `model_id` (or the CLI's default
    /// model when `model_id` is empty).
    pub async fn benchmark_latency_async(
        &self,
        model_id: &str,
        cancel: &CancelToken,
    ) -> Result<ModelLatencyResult, AiError> {
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }
        let trimmed = model_id.trim();
        let probe_target = if trimmed.is_empty() { "" } else { trimmed };
        let dock = shared_ai_dock()?;
        let profile = self.build_profile(
            (!probe_target.is_empty()).then_some(probe_target),
            None,
        )?;
        let (dock_cancel, _guard) = bridge_cancel_token(cancel);
        let models = vec![probe_target.to_owned()];

        let results = tokio::time::timeout(
            self.timeout.max(Duration::from_millis(50)),
            dock.benchmark_models(
                &profile,
                &models,
                1,
                Some(&dock_cancel),
                |_| {},
            ),
        )
        .await
        .map_err(|_| AiError::Timeout {
            timeout_ms: u64::try_from(self.timeout.as_millis())
                .unwrap_or(u64::MAX),
        })?;

        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }

        let Some(first) = results.into_iter().next() else {
            return Err(AiError::Unavailable {
                provider: self.label.clone(),
                reason: "CLI latency probe returned no result".to_owned(),
            });
        };

        if first.ok {
            return Ok(ModelLatencyResult {
                model_id: first.model,
                latency_ms: u32::try_from(first.elapsed_ms).unwrap_or(u32::MAX),
            });
        }

        let detail = first.detail;
        let lower = detail.to_ascii_lowercase();
        if lower.contains("cancel") {
            return Err(AiError::Cancelled);
        }
        if lower.contains("timed out") || lower.contains("timeout") {
            return Err(AiError::Timeout {
                timeout_ms: u64::try_from(self.timeout.as_millis())
                    .unwrap_or(u64::MAX),
            });
        }

        Err(AiError::Unavailable {
            provider: self.label.clone(),
            reason: if detail.trim().is_empty() {
                "CLI latency probe failed".to_owned()
            } else {
                detail
            },
        })
    }

    /// Asynchronously execute the configured local AI CLI binary and return raw
    /// stdout text with cooperative cancellation and bounded timeout.
    pub async fn generate_raw_async(
        &self,
        request: &StructuredPromptRequest,
        model_override: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<RawPromptResponse, AiError> {
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }
        let dock = shared_ai_dock()?;
        let profile = self.build_profile(model_override, Some(request))?;
        let (dock_cancel, _guard) = bridge_cancel_token(cancel);
        let mut task = TaskDispatch::new(
            "tuulik_cli_inference",
            request.system_instruction.as_str(),
        )
        .with_input(TaskInput::text(request.render_user_prompt()))
        .with_isolation(IsolationPolicy::Isolated)
        .with_permissions(PermissionPolicy::DenyAll)
        .with_session_mode(SessionMode::OneShot)
        .with_timeout(self.timeout.max(Duration::from_millis(50)))
        .with_cancel(dock_cancel);
        if let Some(max_tokens) = request.max_output_tokens {
            task = task.with_max_output_tokens(max_tokens.max(32));
        }

        let res = dock
            .dispatch(&profile, task)
            .await
            .map_err(|err| map_dock_error(err, &self.label, None))?;

        if res.text.trim().is_empty() {
            return Err(AiError::InvalidResponse(format!(
                "AI CLI `{}` produced empty stdout",
                self.label
            )));
        }

        let (prompt_tokens, completion_tokens) = tokens_u32(res.usage);
        let latency_ms = u32::try_from(res.latency_ms).unwrap_or(u32::MAX);

        Ok(RawPromptResponse {
            raw_text: res.text,
            prompt_tokens,
            completion_tokens,
            latency_ms,
        })
    }

    /// Asynchronously execute the local AI CLI binary and parse its structured
    /// triage JSON output.
    pub async fn generate_structured_async(
        &self,
        request: &StructuredPromptRequest,
        model_override: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<StructuredPromptResponse, AiError> {
        let raw = self
            .generate_raw_async(request, model_override, cancel)
            .await?;
        let parsed = extract_structured_triage_json(&raw.raw_text)?;
        Ok(StructuredPromptResponse {
            category_id: parsed.category_id,
            urgency: parsed.urgency,
            summary: parsed.summary,
            confidence: parsed.confidence,
            prompt_tokens: raw.prompt_tokens,
            completion_tokens: raw.completion_tokens,
            latency_ms: raw.latency_ms,
        })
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
        let slot = self.clone();
        let owned = request.clone();
        run_async_blocking(async move {
            slot.generate_structured_async(&owned, None, &CancelToken::new())
                .await
        })
    }

    fn generate_raw_with_cancel(
        &self,
        request: &StructuredPromptRequest,
        cancel: &CancelToken,
    ) -> Result<RawPromptResponse, AiError> {
        let slot = self.clone();
        let owned = request.clone();
        let cancel_owned = cancel.clone();
        run_async_blocking(async move {
            slot.generate_raw_async(&owned, None, &cancel_owned).await
        })
    }

    fn list_models(&self) -> Result<Vec<DiscoveredModel>, AiError> {
        let slot = self.clone();
        run_async_blocking(async move {
            slot.discover_models_async(&CancelToken::new())
                .await
                .map(|(models, _)| models)
        })
    }

    fn benchmark_latency(
        &self,
        model_id: &str,
    ) -> Result<ModelLatencyResult, AiError> {
        let slot = self.clone();
        let owned = model_id.to_owned();
        run_async_blocking(async move {
            slot.benchmark_latency_async(&owned, &CancelToken::new())
                .await
        })
    }
}

/// Reject NUL, newline, carriage return, or ASCII control characters in CLI
/// binary paths or arguments.
pub fn validate_cli_arg(field: &str, value: &str) -> Result<(), AiError> {
    if value.contains('\0')
        || value.contains('\n')
        || value.contains('\r')
        || value.chars().any(char::is_control)
    {
        return Err(AiError::InvalidConfig(format!(
            "AI CLI `{field}` contains forbidden control characters"
        )));
    }
    Ok(())
}

fn sanitize_env_value(raw: &str) -> String {
    raw.replace('\0', "")
}

fn compress_whitespace_for_stdin(prompt: &str) -> String {
    let mut out = String::with_capacity(prompt.len());
    let mut prev_blank = false;
    for line in prompt.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !prev_blank {
                out.push('\n');
                prev_blank = true;
            }
        } else {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(trimmed);
            out.push('\n');
            prev_blank = false;
        }
    }
    out
}
