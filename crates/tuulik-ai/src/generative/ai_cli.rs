//! Desktop-only local AI CLI adapter gated behind Cargo feature `ai-cli`
//! (ADR-001 & ADR-003).
//!
//! Security & cross-OS invariants:
//! - Strict `argv` execution via `tokio::process::Command::new(bin).args(...)`
//!   — NEVER invokes `sh -c` or `cmd /C`.
//! - Rejects empty commands, NUL bytes, newlines, and ASCII control characters
//!   in executable paths, model IDs, and extra arguments.
//! - Windows safety: unconditionally plans `CREATE_NO_WINDOW` (`0x0800_0000`)
//!   and pipes prompts exceeding [`WINDOWS_CLI_STDIN_THRESHOLD`] (`5,500`
//!   chars) via `stdin` to avoid Windows command-line length limits.
//! - Cooperative cancellation via [`CancelToken`] with `kill_on_drop(true)`
//!   and explicit `child.kill().await` + `child.wait().await` so canceled or
//!   timed-out executions never leak orphan processes.

use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::sync::Notify;

use super::{
    DiscoveredModel, GenerativeSlot, ModelLatencyResult, RawPromptResponse,
    StructuredPromptRequest, StructuredPromptResponse,
    extract_structured_triage_json,
};
use crate::error::AiError;
use crate::http::{
    CancelToken, DEFAULT_AI_STREAM_IDLE_TIMEOUT, MAX_HTTP_RESPONSE_BYTES,
    run_async_blocking,
};

enum ChildOutcome {
    Exited(std::io::Result<std::process::ExitStatus>, Vec<u8>, Vec<u8>),
    Cancelled,
    TimedOut,
}

/// Windows subprocess flag preventing visible console flashes.
pub const WINDOWS_CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Prompt character threshold above which Windows invocations pipe the prompt
/// over `stdin` instead of passing it as a CLI argument.
pub const WINDOWS_CLI_STDIN_THRESHOLD: usize = 5_500;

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
        validate_cli_arg("binary", bin)?;
        Ok(bin)
    }

    /// Validate executable path, model ID, and every extra argument against
    /// command injection / control characters.
    pub fn validate(&self) -> Result<(), AiError> {
        let _ = self.resolved_binary()?;
        if let Some(model) = &self.model_id {
            validate_cli_arg("model_id", model)?;
        }
        for arg in &self.extra_args {
            validate_cli_arg("extra_args", arg)?;
        }
        Ok(())
    }
}

/// Unconditionally testable subprocess invocation plan (verifies Windows
/// `CREATE_NO_WINDOW` and `> 5,500` char `stdin` piping on every host OS).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CliInvocationPlan {
    pub program: String,
    pub args: Vec<String>,
    pub stdin_payload: Option<String>,
    pub piped_due_to_windows_limit: bool,
    pub creation_flags: Option<u32>,
}

/// Desktop local CLI [`GenerativeSlot`] implementation.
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

    pub const fn config(&self) -> &AiCliConfig {
        &self.config
    }

    /// Build a deterministic [`CliInvocationPlan`] for either Unix or Windows.
    ///
    /// Never uses `sh -c` or `cmd /C`. On Windows, sets
    /// [`WINDOWS_CREATE_NO_WINDOW`] and pipes prompts exceeding
    /// [`WINDOWS_CLI_STDIN_THRESHOLD`] characters via `stdin` (avoiding the
    /// `CreateProcess` command-line length ceiling). All prompts are delivered
    /// over `stdin` so untrusted email text can never be parsed as CLI flags.
    pub fn plan_invocation(
        &self,
        prompt: &str,
        model_override: Option<&str>,
        is_windows: bool,
    ) -> Result<CliInvocationPlan, AiError> {
        self.config.validate()?;
        let program = self.config.resolved_binary()?.to_owned();
        let mut args = self.config.extra_args.clone();
        let effective_model = model_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.config
                    .model_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            });
        if let Some(model) = effective_model {
            validate_cli_arg("model_override", model)?;
            args.push("--model".to_owned());
            args.push(model.to_owned());
        }

        let piped_due_to_windows_limit =
            is_windows && prompt.chars().count() > WINDOWS_CLI_STDIN_THRESHOLD;
        let stdin_payload = Some(if piped_due_to_windows_limit {
            compress_whitespace_for_stdin(prompt)
        } else {
            prompt.to_owned()
        });

        Ok(CliInvocationPlan {
            program,
            args,
            stdin_payload,
            piped_due_to_windows_limit,
            creation_flags: is_windows.then_some(WINDOWS_CREATE_NO_WINDOW),
        })
    }

    /// Build the subprocess [`Command`] without executing it (useful for unit
    /// testing argument layout and escaping).
    pub fn build_command(
        &self,
        request: &StructuredPromptRequest,
    ) -> Result<Command, AiError> {
        self.config.validate()?;
        let binary = self.config.resolved_binary()?;
        let mut cmd = Command::new(binary);
        cmd.args(&self.config.extra_args);
        if let Some(model) = &self.config.model_id {
            cmd.args(["--model", model]);
        }
        cmd.env("TUULIK_AI_FROM", sanitize_env_value(&request.from_email));
        cmd.env("TUULIK_AI_SUBJECT", sanitize_env_value(&request.subject));
        Ok(cmd)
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
        let combined_prompt = format!(
            "{}\n\n{}",
            request.system_instruction,
            request.render_user_prompt()
        );
        let plan = self.plan_invocation(
            &combined_prompt,
            model_override,
            cfg!(windows),
        )?;

        let started = Instant::now();
        let raw_text = self.run_planned_cli(&plan, request, cancel).await?;
        let latency_ms =
            u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);

        Ok(RawPromptResponse {
            raw_text,
            prompt_tokens: 0,
            completion_tokens: 0,
            latency_ms,
        })
    }

    /// Asynchronously execute the configured local AI CLI binary with strict
    /// `argv` isolation, `kill_on_drop(true)`, cooperative cancellation, and
    /// bounded timeout.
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

    /// Measure real CLI round-trip latency for `probe_ai_slot`.
    pub async fn benchmark_latency_async(
        &self,
        model_id: &str,
        cancel: &CancelToken,
    ) -> Result<ModelLatencyResult, AiError> {
        let probe_req = StructuredPromptRequest {
            system_instruction: "Return ONLY JSON: {\"categoryId\":\"work\",\"urgency\":\"digest\",\"summary\":\"ok\",\"confidence\":0.99}.".to_owned(),
            from_email: "probe@tuulik.local".to_owned(),
            subject: "CLI connectivity probe".to_owned(),
            body_preview: "ping".to_owned(),
            max_output_tokens: Some(64),
            pre_rendered_user_prompt: None,
        };
        let started = Instant::now();
        let _ = self
            .generate_structured_async(&probe_req, Some(model_id), cancel)
            .await?;
        let latency_ms =
            u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
        Ok(ModelLatencyResult {
            model_id: model_id.to_owned(),
            latency_ms,
        })
    }

    async fn run_planned_cli(
        &self,
        plan: &CliInvocationPlan,
        request: &StructuredPromptRequest,
        cancel: &CancelToken,
    ) -> Result<String, AiError> {
        let resolved =
            super::exec_path::resolve_executable_and_path(&plan.program);
        let mut cmd = tokio::process::Command::new(&resolved.program);
        cmd.args(&plan.args)
            .env("PATH", &resolved.path_env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .env("TUULIK_AI_FROM", sanitize_env_value(&request.from_email))
            .env("TUULIK_AI_SUBJECT", sanitize_env_value(&request.subject));

        #[cfg(windows)]
        {
            if let Some(flags) = plan.creation_flags {
                cmd.creation_flags(flags);
            }
        }

        let mut child = cmd.spawn().map_err(|err| AiError::Unavailable {
            provider: self.label.clone(),
            reason: format!("failed to spawn `{}`: {err}", plan.program),
        })?;

        let mut stdin_pipe = child.stdin.take();
        let mut stdout_pipe = child.stdout.take();
        let mut stderr_pipe = child.stderr.take();
        let stdin_payload = plan.stdin_payload.as_deref();
        let max_pipe_bytes = MAX_HTTP_RESPONSE_BYTES.saturating_add(1);
        let idle_timeout = self.timeout.max(Duration::from_millis(50));
        let timeout_ms =
            u64::try_from(idle_timeout.as_millis()).unwrap_or(u64::MAX);
        let activity = Arc::new(Notify::new());

        let outcome = {
            let act_out = Arc::clone(&activity);
            let act_err = Arc::clone(&activity);
            let wait_fut = async {
                let write_stdin = async {
                    if let Some(mut stdin) = stdin_pipe.take() {
                        if let Some(payload) = stdin_payload {
                            let _ = stdin.write_all(payload.as_bytes()).await;
                        }
                        let _ = stdin.shutdown().await;
                    }
                };
                let read_stdout = async {
                    if let Some(mut out) = stdout_pipe.take() {
                        read_pipe_with_activity(
                            &mut out,
                            max_pipe_bytes,
                            &act_out,
                        )
                        .await
                    } else {
                        Vec::new()
                    }
                };
                let read_stderr = async {
                    if let Some(mut err) = stderr_pipe.take() {
                        read_pipe_with_activity(
                            &mut err,
                            max_pipe_bytes,
                            &act_err,
                        )
                        .await
                    } else {
                        Vec::new()
                    }
                };
                let (status_res, (), out, err) = tokio::join!(
                    child.wait(),
                    write_stdin,
                    read_stdout,
                    read_stderr
                );
                (status_res, out, err)
            };

            tokio::pin!(wait_fut);
            let idle_timer = tokio::time::sleep(idle_timeout);
            tokio::pin!(idle_timer);

            loop {
                tokio::select! {
                    biased;
                    () = cancel.cancelled() => break ChildOutcome::Cancelled,
                    (status, out, err) = &mut wait_fut => {
                        break ChildOutcome::Exited(status, out, err);
                    }
                    () = activity.notified() => {
                        idle_timer
                            .as_mut()
                            .reset(tokio::time::Instant::now() + idle_timeout);
                    }
                    () = &mut idle_timer => break ChildOutcome::TimedOut,
                }
            }
        };

        match outcome {
            ChildOutcome::Cancelled => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                Err(AiError::Cancelled)
            }
            ChildOutcome::TimedOut => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                Err(AiError::Timeout { timeout_ms })
            }
            ChildOutcome::Exited(status_res, stdout_bytes, stderr_bytes) => {
                if stdout_bytes.len() > MAX_HTTP_RESPONSE_BYTES
                    || stderr_bytes.len() > MAX_HTTP_RESPONSE_BYTES
                {
                    return Err(AiError::InvalidResponse(format!(
                        "CLI output exceeded {MAX_HTTP_RESPONSE_BYTES} byte ceiling"
                    )));
                }
                let status =
                    status_res.map_err(|err| AiError::Unavailable {
                        provider: self.label.clone(),
                        reason: format!(
                            "failed waiting on `{}`: {err}",
                            plan.program
                        ),
                    })?;
                if !status.success() {
                    let stderr = String::from_utf8_lossy(&stderr_bytes);
                    return Err(AiError::Unavailable {
                        provider: self.label.clone(),
                        reason: format!(
                            "`{}` exited with {:?}: {}",
                            plan.program,
                            status.code(),
                            stderr.trim()
                        ),
                    });
                }
                Ok(String::from_utf8_lossy(&stdout_bytes).into_owned())
            }
        }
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
        let slot = self.clone();
        let owned = model_id.to_owned();
        run_async_blocking(async move {
            slot.benchmark_latency_async(&owned, &CancelToken::new())
                .await
        })
    }
}

async fn read_pipe_with_activity<R>(
    pipe: &mut R,
    max_bytes: usize,
    activity: &Notify,
) -> Vec<u8>
where
    R: AsyncRead + Unpin,
{
    let mut out = Vec::new();
    let mut chunk = [0_u8; 4096];
    loop {
        match pipe.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                activity.notify_one();
                let remaining = max_bytes.saturating_sub(out.len());
                if remaining == 0 {
                    break;
                }
                let take = n.min(remaining);
                out.extend_from_slice(&chunk[..take]);
                if out.len() >= max_bytes {
                    break;
                }
            }
        }
    }
    out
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
