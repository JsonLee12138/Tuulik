//! Desktop-only Agent Client Protocol (ACP) JSON-RPC 2.0 over `stdio`
//! client gated behind Cargo feature `ai-cli` (ADR-001 & ADR-003).
//!
//! Security & cross-OS invariants:
//! - Strict `argv` execution via `tokio::process::Command::new(cmd).args(...)`
//!   — NEVER invokes `sh -c` or `cmd /C`.
//! - Rejects NUL bytes, newlines, and ASCII control characters in commands,
//!   arguments, and working directory paths.
//! - Windows safety: unconditionally plans `CREATE_NO_WINDOW` (`0x0800_0000`).
//! - Bounded NDJSON reads (`MAX_HTTP_RESPONSE_BYTES`), cooperative
//!   cancellation via [`CancelToken`], `kill_on_drop(true)`, and explicit
//!   `child.kill().await` + `child.wait().await` on timeout/cancel/error.
//! - Fail-closed: any unexpected agent->client permission/filesystem/terminal
//!   request during event forwarding is answered with a JSON-RPC denial.

use std::process::Stdio;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tuulik_core::{
    AcpAuthMethodDto, AcpConfigDto, AuthenticateAcpResponseDto,
    ProbeAcpConnectionResponseDto, validate_acp_config,
};

#[cfg(windows)]
use super::ai_cli::WINDOWS_CREATE_NO_WINDOW;
use super::exec_path::resolve_executable_and_path;
use super::{
    AgentBackend, AgentBackendKind, AgentTurnRequest, AgentTurnResponse,
};
use crate::error::AiError;
use crate::http::{
    CancelToken, DEFAULT_AI_HTTP_TIMEOUT, MAX_HTTP_RESPONSE_BYTES,
    run_async_blocking,
};

const ACP_PROTOCOL_VERSION: u64 = 1;
const ACP_CLIENT_NAME: &str = "tuulik";

/// Configuration for invoking an ACP-compliant agent subprocess over `stdio`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpClientConfig {
    pub command: String,
    pub args: Vec<String>,
    pub working_dir: Option<String>,
    pub timeout_ms: u64,
}

impl AcpClientConfig {
    /// Construct and validate an [`AcpClientConfig`] from persisted
    /// [`AcpConfigDto`].
    pub fn from_acp_config(cfg: &AcpConfigDto) -> Result<Self, AiError> {
        let mut normalized = cfg.clone();
        // Force non-empty command check regardless of `enabled` during probe.
        normalized.enabled = true;
        let validated = validate_acp_config(&normalized)
            .map_err(|err| AiError::InvalidConfig(err.to_string()))?;
        Ok(Self {
            command: validated.command,
            args: validated.args,
            working_dir: validated.working_dir,
            timeout_ms: u64::try_from(DEFAULT_AI_HTTP_TIMEOUT.as_millis())
                .unwrap_or(20_000),
        })
    }

    #[must_use]
    pub const fn with_timeout(mut self, timeout: Duration) -> Self {
        let ms = timeout.as_millis();
        self.timeout_ms = if ms > u64::MAX as u128 {
            u64::MAX
        } else {
            ms as u64
        };
        self
    }

    pub fn validate(&self) -> Result<(), AiError> {
        let trimmed = self.command.trim();
        if trimmed.is_empty() {
            return Err(AiError::InvalidConfig(
                "ACP command must not be empty".to_owned(),
            ));
        }
        validate_acp_field("command", trimmed)?;
        for arg in &self.args {
            validate_acp_field("args", arg)?;
        }
        if let Some(dir) = &self.working_dir {
            validate_acp_field("workingDir", dir)?;
        }
        Ok(())
    }
}

/// ACP subprocess [`AgentBackend`] speaking NDJSON JSON-RPC 2.0 over `stdio`.
#[derive(Clone, Debug)]
pub struct AcpAgentBackend {
    config: AcpClientConfig,
    label: String,
}

impl AcpAgentBackend {
    pub fn new(config: AcpClientConfig) -> Result<Self, AiError> {
        config.validate()?;
        let label = format!("acp:{}", config.command.trim());
        Ok(Self { config, label })
    }

    pub const fn config(&self) -> &AcpClientConfig {
        &self.config
    }

    fn timeout_duration(&self) -> Duration {
        Duration::from_millis(self.config.timeout_ms.max(500))
    }

    fn resolved_cwd(&self) -> String {
        self.config
            .working_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or_else(
                || {
                    std::env::current_dir().map_or_else(
                        |_| ".".to_owned(),
                        |p| p.display().to_string(),
                    )
                },
                str::to_owned,
            )
    }

    fn build_tokio_command(
        &self,
    ) -> Result<(tokio::process::Command, String), AiError> {
        self.config.validate()?;
        let program = self.config.command.trim();
        let resolved = resolve_executable_and_path(program);
        let resolved_display = resolved.program.display().to_string();
        let mut cmd = tokio::process::Command::new(&resolved.program);
        cmd.args(&self.config.args)
            .env("PATH", &resolved.path_env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let Some(dir) = self
            .config
            .working_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            cmd.current_dir(dir);
        }
        #[cfg(windows)]
        {
            cmd.creation_flags(WINDOWS_CREATE_NO_WINDOW);
        }
        Ok((cmd, resolved_display))
    }

    /// Probe ACP connectivity by spawning the agent, running `initialize`,
    /// probing authentication via `session/new`, and returning agent metadata,
    /// `authMethods`, `resolvedCommand`, and latency.
    pub async fn probe_connection_async(
        &self,
        cancel: &CancelToken,
    ) -> ProbeAcpConnectionResponseDto {
        let started = Instant::now();
        match self.run_probe_inner(cancel).await {
            Ok(outcome) => {
                let message = if outcome.authenticated {
                    "ACP connected and authenticated".to_owned()
                } else {
                    "ACP connected; authentication required".to_owned()
                };
                ProbeAcpConnectionResponseDto {
                    ok: true,
                    agent_name: outcome.info.agent_name,
                    agent_version: outcome.info.agent_version,
                    protocol_version: outcome.info.protocol_version,
                    latency_ms: u64::try_from(started.elapsed().as_millis())
                        .unwrap_or(u64::MAX),
                    message,
                    authenticated: outcome.authenticated,
                    auth_methods: outcome.info.auth_methods,
                    resolved_command: Some(outcome.resolved_command),
                }
            }
            Err(err) => ProbeAcpConnectionResponseDto {
                ok: false,
                agent_name: None,
                agent_version: None,
                protocol_version: None,
                latency_ms: u64::try_from(started.elapsed().as_millis())
                    .unwrap_or(u64::MAX),
                message: err.to_string(),
                authenticated: false,
                auth_methods: Vec::new(),
                resolved_command: None,
            },
        }
    }

    /// Blocking wrapper around [`Self::probe_connection_async`].
    pub fn probe_connection(&self) -> ProbeAcpConnectionResponseDto {
        let backend = self.clone();
        match run_async_blocking(async move {
            Ok(backend.probe_connection_async(&CancelToken::new()).await)
        }) {
            Ok(resp) => resp,
            Err(err) => ProbeAcpConnectionResponseDto {
                ok: false,
                agent_name: None,
                agent_version: None,
                protocol_version: None,
                latency_ms: 0,
                message: err.to_string(),
                authenticated: false,
                auth_methods: Vec::new(),
                resolved_command: None,
            },
        }
    }

    /// Perform Orca-style interactive ACP `authenticate` (`initialize` ->
    /// `authenticate { methodId }` -> `session/new` verification) with a
    /// generous 120s OAuth browser login timeout.
    pub async fn authenticate_async(
        &self,
        method_id: &str,
        cancel: &CancelToken,
    ) -> AuthenticateAcpResponseDto {
        let clean_method = method_id.trim();
        if clean_method.is_empty() {
            return AuthenticateAcpResponseDto {
                ok: false,
                authenticated: false,
                method_id: String::new(),
                message: "ACP authentication methodId must not be empty"
                    .to_owned(),
            };
        }
        if let Err(err) = validate_acp_field("methodId", clean_method) {
            return AuthenticateAcpResponseDto {
                ok: false,
                authenticated: false,
                method_id: clean_method.to_owned(),
                message: err.to_string(),
            };
        }
        match self.run_authenticate_inner(clean_method, cancel).await {
            Ok(()) => AuthenticateAcpResponseDto {
                ok: true,
                authenticated: true,
                method_id: clean_method.to_owned(),
                message: "ACP authentication succeeded".to_owned(),
            },
            Err(err) => AuthenticateAcpResponseDto {
                ok: false,
                authenticated: false,
                method_id: clean_method.to_owned(),
                message: err.to_string(),
            },
        }
    }

    /// Blocking wrapper around [`Self::authenticate_async`].
    pub fn authenticate(&self, method_id: &str) -> AuthenticateAcpResponseDto {
        let backend = self.clone();
        let method = method_id.to_owned();
        match run_async_blocking(async move {
            Ok(backend
                .authenticate_async(&method, &CancelToken::new())
                .await)
        }) {
            Ok(resp) => resp,
            Err(err) => AuthenticateAcpResponseDto {
                ok: false,
                authenticated: false,
                method_id: method_id.trim().to_owned(),
                message: err.to_string(),
            },
        }
    }

    /// Execute a full ACP event turn (`initialize` -> `session/new` ->
    /// `session/prompt`) asynchronously.
    pub async fn execute_turn_async(
        &self,
        request: &AgentTurnRequest,
        cancel: &CancelToken,
    ) -> Result<AgentTurnResponse, AiError> {
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }
        let started = Instant::now();
        let timeout = self.timeout_duration();
        let timeout_ms = self.config.timeout_ms;
        let (mut cmd, _) = self.build_tokio_command()?;
        let mut child = cmd.spawn().map_err(|err| AiError::Unavailable {
            provider: self.label.clone(),
            reason: format!(
                "failed to spawn ACP agent `{}`: {err}",
                self.config.command
            ),
        })?;

        let session_fut = self.drive_turn_session(&mut child, request);
        let outcome = tokio::select! {
            biased;
            () = cancel.cancelled() => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                return Err(AiError::Cancelled);
            }
            res = tokio::time::timeout(timeout, session_fut) => res,
        };

        match outcome {
            Ok(Ok(output_text)) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                let latency_ms = u32::try_from(started.elapsed().as_millis())
                    .unwrap_or(u32::MAX);
                Ok(AgentTurnResponse {
                    session_id: request.session_id.clone(),
                    output_text,
                    latency_ms,
                })
            }
            Ok(Err(err)) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                Err(err)
            }
            Err(_) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                Err(AiError::Timeout { timeout_ms })
            }
        }
    }

    async fn run_probe_inner(
        &self,
        cancel: &CancelToken,
    ) -> Result<AcpProbeOutcome, AiError> {
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }
        let timeout = self.timeout_duration();
        let timeout_ms = self.config.timeout_ms;
        let (mut cmd, resolved_command) = self.build_tokio_command()?;
        let mut child = cmd.spawn().map_err(|err| AiError::Unavailable {
            provider: self.label.clone(),
            reason: format!(
                "failed to spawn ACP agent `{}`: {err}",
                self.config.command
            ),
        })?;

        let cwd = self.resolved_cwd();
        let probe_fut = async {
            let mut stdin =
                child.stdin.take().ok_or_else(|| AiError::Unavailable {
                    provider: self.label.clone(),
                    reason: "ACP child stdin unavailable".to_owned(),
                })?;
            let stdout =
                child.stdout.take().ok_or_else(|| AiError::Unavailable {
                    provider: self.label.clone(),
                    reason: "ACP child stdout unavailable".to_owned(),
                })?;
            let stderr = child.stderr.take();
            let mut reader = BufReader::new(stdout);
            send_initialize(&mut stdin).await?;
            let result = wait_for_rpc_response(
                &self.label,
                &mut stdin,
                &mut reader,
                stderr,
                1,
                None,
            )
            .await?;
            let info = parse_init_info(&result);

            write_ndjson_frame(
                &mut stdin,
                &json!({
                    "jsonrpc": "2.0",
                    "id": 2,
                    "method": "session/new",
                    "params": {
                        "cwd": cwd,
                        "mcpServers": []
                    }
                }),
            )
            .await?;
            let authenticated = match wait_for_rpc_frame_result(
                &self.label,
                &mut stdin,
                &mut reader,
                None,
                2,
                None,
            )
            .await?
            {
                Ok(_) => true,
                Err(rpc_err) if is_auth_required_rpc_error(&rpc_err) => false,
                Err(rpc_err) => {
                    return Err(AiError::Unavailable {
                        provider: self.label.clone(),
                        reason: rpc_err.message,
                    });
                }
            };
            let _ = stdin.shutdown().await;
            Ok::<_, AiError>(AcpProbeOutcome {
                info,
                authenticated,
                resolved_command,
            })
        };

        let outcome = tokio::select! {
            biased;
            () = cancel.cancelled() => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                return Err(AiError::Cancelled);
            }
            res = tokio::time::timeout(timeout, probe_fut) => res,
        };

        let _ = child.kill().await;
        let _ = child.wait().await;
        match outcome {
            Ok(inner) => inner,
            Err(_) => Err(AiError::Timeout { timeout_ms }),
        }
    }

    async fn run_authenticate_inner(
        &self,
        method_id: &str,
        cancel: &CancelToken,
    ) -> Result<(), AiError> {
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }
        let timeout = self.timeout_duration().max(Duration::from_mins(2));
        let timeout_ms = u64::try_from(timeout.as_millis()).unwrap_or(120_000);
        let (mut cmd, _) = self.build_tokio_command()?;
        let mut child = cmd.spawn().map_err(|err| AiError::Unavailable {
            provider: self.label.clone(),
            reason: format!(
                "failed to spawn ACP agent `{}`: {err}",
                self.config.command
            ),
        })?;

        let cwd = self.resolved_cwd();
        let auth_fut = async {
            let mut stdin =
                child.stdin.take().ok_or_else(|| AiError::Unavailable {
                    provider: self.label.clone(),
                    reason: "ACP child stdin unavailable".to_owned(),
                })?;
            let stdout =
                child.stdout.take().ok_or_else(|| AiError::Unavailable {
                    provider: self.label.clone(),
                    reason: "ACP child stdout unavailable".to_owned(),
                })?;
            let stderr = child.stderr.take();
            let mut reader = BufReader::new(stdout);
            send_initialize(&mut stdin).await?;
            let _ = wait_for_rpc_response(
                &self.label,
                &mut stdin,
                &mut reader,
                stderr,
                1,
                None,
            )
            .await?;

            write_ndjson_frame(
                &mut stdin,
                &json!({
                    "jsonrpc": "2.0",
                    "id": 2,
                    "method": "authenticate",
                    "params": { "methodId": method_id }
                }),
            )
            .await?;
            let _ = wait_for_rpc_response(
                &self.label,
                &mut stdin,
                &mut reader,
                None,
                2,
                None,
            )
            .await?;

            write_ndjson_frame(
                &mut stdin,
                &json!({
                    "jsonrpc": "2.0",
                    "id": 3,
                    "method": "session/new",
                    "params": {
                        "cwd": cwd,
                        "mcpServers": []
                    }
                }),
            )
            .await?;
            let _ = wait_for_rpc_response(
                &self.label,
                &mut stdin,
                &mut reader,
                None,
                3,
                None,
            )
            .await?;
            let _ = stdin.shutdown().await;
            Ok::<_, AiError>(())
        };

        let outcome = tokio::select! {
            biased;
            () = cancel.cancelled() => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                return Err(AiError::Cancelled);
            }
            res = tokio::time::timeout(timeout, auth_fut) => res,
        };

        let _ = child.kill().await;
        let _ = child.wait().await;
        match outcome {
            Ok(inner) => inner,
            Err(_) => Err(AiError::Timeout { timeout_ms }),
        }
    }

    async fn drive_turn_session(
        &self,
        child: &mut tokio::process::Child,
        request: &AgentTurnRequest,
    ) -> Result<String, AiError> {
        let mut stdin =
            child.stdin.take().ok_or_else(|| AiError::Unavailable {
                provider: self.label.clone(),
                reason: "ACP child stdin unavailable".to_owned(),
            })?;
        let stdout =
            child.stdout.take().ok_or_else(|| AiError::Unavailable {
                provider: self.label.clone(),
                reason: "ACP child stdout unavailable".to_owned(),
            })?;
        let stderr = child.stderr.take();
        let mut reader = BufReader::new(stdout);

        send_initialize(&mut stdin).await?;
        let _init_res = wait_for_rpc_response(
            &self.label,
            &mut stdin,
            &mut reader,
            stderr,
            1,
            None,
        )
        .await?;

        let cwd = self.resolved_cwd();
        write_ndjson_frame(
            &mut stdin,
            &json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "session/new",
                "params": {
                    "cwd": cwd,
                    "mcpServers": []
                }
            }),
        )
        .await?;
        let new_res = wait_for_rpc_response(
            &self.label,
            &mut stdin,
            &mut reader,
            None,
            2,
            None,
        )
        .await?;
        let session_id = new_res
            .get("sessionId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                AiError::InvalidResponse(
                    "ACP session/new response missing `sessionId`".to_owned(),
                )
            })?
            .to_owned();

        write_ndjson_frame(
            &mut stdin,
            &json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "session/prompt",
                "params": {
                    "sessionId": session_id,
                    "prompt": [
                        {
                            "type": "text",
                            "text": request.prompt
                        }
                    ]
                }
            }),
        )
        .await?;

        let mut collected_text = String::new();
        let _prompt_res = wait_for_rpc_response(
            &self.label,
            &mut stdin,
            &mut reader,
            None,
            3,
            Some(&mut collected_text),
        )
        .await?;
        let _ = stdin.shutdown().await;
        Ok(collected_text)
    }
}

impl AgentBackend for AcpAgentBackend {
    fn kind(&self) -> AgentBackendKind {
        AgentBackendKind::Acp
    }

    fn execute_turn(
        &self,
        request: &AgentTurnRequest,
    ) -> Result<AgentTurnResponse, AiError> {
        let backend = self.clone();
        let owned = request.clone();
        run_async_blocking(async move {
            backend
                .execute_turn_async(&owned, &CancelToken::new())
                .await
        })
    }
}

struct AcpInitInfo {
    agent_name: Option<String>,
    agent_version: Option<String>,
    protocol_version: Option<String>,
    auth_methods: Vec<AcpAuthMethodDto>,
}

struct AcpProbeOutcome {
    info: AcpInitInfo,
    authenticated: bool,
    resolved_command: String,
}

struct RpcErrorPayload {
    code: Option<i64>,
    message: String,
}

fn is_auth_required_rpc_error(err: &RpcErrorPayload) -> bool {
    if err.code == Some(-32000) {
        return true;
    }
    let lower = err.message.to_ascii_lowercase();
    lower.contains("auth")
        || lower.contains("login")
        || lower.contains("sign in")
        || lower.contains("unauthorized")
}

fn parse_init_info(result: &Value) -> AcpInitInfo {
    let agent_info = result.get("agentInfo");
    let agent_name = agent_info
        .and_then(|v| v.get("name"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let agent_version = agent_info
        .and_then(|v| v.get("version"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let protocol_version =
        result.get("protocolVersion").and_then(|v| match v {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        });
    let auth_methods = result
        .get("authMethods")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let id = item
                        .get("id")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())?
                        .to_owned();
                    let name = item
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(&id)
                        .to_owned();
                    let description = item
                        .get("description")
                        .and_then(Value::as_str)
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty());
                    Some(AcpAuthMethodDto {
                        id,
                        name,
                        description,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    AcpInitInfo {
        agent_name,
        agent_version,
        protocol_version,
        auth_methods,
    }
}

async fn send_initialize(
    stdin: &mut tokio::process::ChildStdin,
) -> Result<(), AiError> {
    write_ndjson_frame(
        stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": ACP_PROTOCOL_VERSION,
                "clientInfo": {
                    "name": ACP_CLIENT_NAME,
                    "version": env!("CARGO_PKG_VERSION")
                },
                "capabilities": {}
            }
        }),
    )
    .await
}

async fn write_ndjson_frame(
    stdin: &mut tokio::process::ChildStdin,
    payload: &Value,
) -> Result<(), AiError> {
    let mut line = serde_json::to_vec(payload)
        .map_err(|err| AiError::InvalidConfig(err.to_string()))?;
    line.push(b'\n');
    stdin
        .write_all(&line)
        .await
        .map_err(|err| AiError::Unavailable {
            provider: "acp".to_owned(),
            reason: format!("failed writing ACP stdin: {err}"),
        })?;
    stdin.flush().await.map_err(|err| AiError::Unavailable {
        provider: "acp".to_owned(),
        reason: format!("failed flushing ACP stdin: {err}"),
    })
}

async fn wait_for_rpc_response(
    provider_label: &str,
    stdin: &mut tokio::process::ChildStdin,
    reader: &mut BufReader<tokio::process::ChildStdout>,
    stderr: Option<tokio::process::ChildStderr>,
    expected_id: u64,
    update_text: Option<&mut String>,
) -> Result<Value, AiError> {
    match wait_for_rpc_frame_result(
        provider_label,
        stdin,
        reader,
        stderr,
        expected_id,
        update_text,
    )
    .await?
    {
        Ok(val) => Ok(val),
        Err(rpc_err) => Err(AiError::Unavailable {
            provider: provider_label.to_owned(),
            reason: rpc_err.message,
        }),
    }
}

async fn wait_for_rpc_frame_result(
    provider_label: &str,
    stdin: &mut tokio::process::ChildStdin,
    reader: &mut BufReader<tokio::process::ChildStdout>,
    mut stderr: Option<tokio::process::ChildStderr>,
    expected_id: u64,
    mut update_text: Option<&mut String>,
) -> Result<Result<Value, RpcErrorPayload>, AiError> {
    let mut buf = Vec::with_capacity(1024);
    let mut total_bytes = 0_usize;
    loop {
        buf.clear();
        let n = reader.read_until(b'\n', &mut buf).await.map_err(|err| {
            AiError::Unavailable {
                provider: provider_label.to_owned(),
                reason: format!("failed reading ACP stdout: {err}"),
            }
        })?;
        if n == 0 {
            let stderr_tail = if let Some(err_pipe) = stderr.take() {
                let mut err_buf = Vec::new();
                let _ = err_pipe.take(4096).read_to_end(&mut err_buf).await;
                String::from_utf8_lossy(&err_buf).trim().to_owned()
            } else {
                String::new()
            };
            let detail = if stderr_tail.is_empty() {
                "ACP agent closed stdout before responding".to_owned()
            } else {
                format!("ACP agent closed stdout: {stderr_tail}")
            };
            return Err(AiError::Unavailable {
                provider: provider_label.to_owned(),
                reason: detail,
            });
        }
        total_bytes = total_bytes.saturating_add(n);
        if total_bytes > MAX_HTTP_RESPONSE_BYTES {
            return Err(AiError::InvalidResponse(format!(
                "ACP output exceeded {MAX_HTTP_RESPONSE_BYTES} byte ceiling"
            )));
        }

        let line = String::from_utf8_lossy(&buf);
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(frame) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };

        // Collect streamed session/update agent text chunks when requested.
        if frame.get("method").and_then(Value::as_str) == Some("session/update")
        {
            if let Some(out) = update_text.as_deref_mut()
                && let Some(chunk) = extract_session_update_text(&frame)
                && out.len() + chunk.len() <= MAX_HTTP_RESPONSE_BYTES
            {
                out.push_str(chunk);
            }
            continue;
        }

        // Fail-closed: reject unexpected agent->client server requests.
        if let Some(req_id) = frame.get("id")
            && frame.get("method").is_some()
        {
            let _ = write_ndjson_frame(
                stdin,
                &json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "error": {
                        "code": -32601,
                        "message": "client tool execution disabled for event push"
                    }
                }),
            )
            .await;
            continue;
        }

        let matches_id =
            frame.get("id").and_then(Value::as_u64) == Some(expected_id);
        if !matches_id {
            continue;
        }
        if let Some(err_obj) = frame.get("error") {
            let code = err_obj.get("code").and_then(Value::as_i64);
            let message = err_obj
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("ACP JSON-RPC error")
                .to_owned();
            return Ok(Err(RpcErrorPayload { code, message }));
        }
        return Ok(Ok(frame.get("result").cloned().unwrap_or(Value::Null)));
    }
}

fn extract_session_update_text(frame: &Value) -> Option<&str> {
    let update = frame.get("params")?.get("update")?;
    let kind = update
        .get("sessionUpdate")
        .or_else(|| update.get("type"))
        .and_then(Value::as_str)?;
    if !kind.contains("agent_message") && !kind.contains("message_chunk") {
        return None;
    }
    update
        .get("content")
        .and_then(|c| c.get("text"))
        .and_then(Value::as_str)
        .or_else(|| update.get("text").and_then(Value::as_str))
}

fn validate_acp_field(field: &str, value: &str) -> Result<(), AiError> {
    if value.contains('\0')
        || value.contains('\n')
        || value.contains('\r')
        || value.chars().any(char::is_control)
    {
        return Err(AiError::InvalidConfig(format!(
            "ACP `{field}` contains forbidden control characters"
        )));
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    /// Write a mock ACP script without marking it executable; tests invoke
    /// `/bin/sh <script>` instead of direct shebang `execve` to avoid Linux
    /// `ETXTBSY` races across parallel test threads.
    fn write_mock_acp_script(dir: &TempDir, body: &str) -> String {
        let path = dir.path().join("mock-acp.sh");
        fs::write(&path, body).expect("write mock script");
        path.display().to_string()
    }

    #[test]
    fn acp_rejects_control_characters_and_empty_command() {
        assert!(
            AcpAgentBackend::new(AcpClientConfig {
                command: "   ".to_owned(),
                args: vec![],
                working_dir: None,
                timeout_ms: 5_000,
            })
            .is_err()
        );
        assert!(
            AcpAgentBackend::new(AcpClientConfig {
                command: "agy\nrm -rf".to_owned(),
                args: vec![],
                working_dir: None,
                timeout_ms: 5_000,
            })
            .is_err()
        );
        assert!(
            AcpAgentBackend::new(AcpClientConfig {
                command: "agy".to_owned(),
                args: vec!["--flag\0bad".to_owned()],
                working_dir: None,
                timeout_ms: 5_000,
            })
            .is_err()
        );
    }

    #[test]
    fn acp_probe_and_execute_turn_stdio_roundtrip() {
        let dir = TempDir::new().expect("tempdir");
        let script = write_mock_acp_script(
            &dir,
            r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    *'"method":"initialize"'*)
      printf '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"name":"MockAcp","version":"0.1.0"}}}\n'
      ;;
    *'"method":"session/new"'*)
      printf '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"sess-42"}}\n'
      ;;
    *'"method":"session/prompt"'*)
      printf '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"sess-42","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Ack "}}}}\n'
      printf '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"sess-42","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"ok"}}}}\n'
      printf '{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}\n'
      exit 0
      ;;
  esac
done
"#,
        );

        let backend = AcpAgentBackend::new(AcpClientConfig {
            command: "/bin/sh".to_owned(),
            args: vec![script],
            working_dir: Some(dir.path().display().to_string()),
            timeout_ms: 5_000,
        })
        .expect("backend");
        assert_eq!(backend.kind(), AgentBackendKind::Acp);

        let probe = backend.probe_connection();
        assert!(probe.ok, "expected probe ok, got: {}", probe.message);
        assert_eq!(probe.agent_name.as_deref(), Some("MockAcp"));
        assert_eq!(probe.agent_version.as_deref(), Some("0.1.0"));
        assert_eq!(probe.protocol_version.as_deref(), Some("1"));

        let turn = backend
            .execute_turn(&AgentTurnRequest {
                session_id: "evt-1".to_owned(),
                prompt: "New email arrived".to_owned(),
                allow_tools: false,
            })
            .expect("execute turn");
        assert_eq!(turn.output_text, "Ack ok");
    }

    #[test]
    fn acp_timeout_kills_hanging_child() {
        let dir = TempDir::new().expect("tempdir");
        let script = write_mock_acp_script(
            &dir,
            r"#!/bin/sh
exec sleep 10
",
        );

        let backend = AcpAgentBackend::new(
            AcpClientConfig {
                command: "/bin/sh".to_owned(),
                args: vec![script],
                working_dir: None,
                timeout_ms: 500,
            }
            .with_timeout(Duration::from_millis(500)),
        )
        .expect("backend");

        let probe = backend.probe_connection();
        assert!(!probe.ok);
    }

    #[test]
    fn acp_probe_surfaces_auth_methods_and_authenticate_roundtrip() {
        let dir = TempDir::new().expect("tempdir");
        let auth_flag = dir.path().join("authed");
        let script = write_mock_acp_script(
            &dir,
            &r#"#!/bin/sh
FLAG="__FLAG__"
while IFS= read -r line; do
  case "$line" in
    *'"method":"initialize"'*)
      printf '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"name":"Antigravity","version":"1.5.25"},"authMethods":[{"id":"oauth-personal","name":"Log in with Google","description":"Google Account"}]}}\n'
      ;;
    *'"method":"authenticate"'*)
      : > "$FLAG"
      printf '{"jsonrpc":"2.0","id":2,"result":{}}\n'
      ;;
    *'"method":"session/new"'*)
      if [ -f "$FLAG" ]; then
        printf '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"sess-auth"}}\n'
        printf '{"jsonrpc":"2.0","id":3,"result":{"sessionId":"sess-auth"}}\n'
      else
        printf '{"jsonrpc":"2.0","id":2,"error":{"code":-32000,"message":"Authentication required"}}\n'
      fi
      ;;
  esac
done
"#
            .replace("__FLAG__", &auth_flag.display().to_string()),
        );

        let backend = AcpAgentBackend::new(AcpClientConfig {
            command: "/bin/sh".to_owned(),
            args: vec![script],
            working_dir: Some(dir.path().display().to_string()),
            timeout_ms: 5_000,
        })
        .expect("backend");

        let probe_unauthed = backend.probe_connection();
        assert!(
            probe_unauthed.ok,
            "expected unauthed probe ok, got: {}",
            probe_unauthed.message
        );
        assert!(!probe_unauthed.authenticated);
        assert_eq!(probe_unauthed.auth_methods.len(), 1);
        assert_eq!(probe_unauthed.auth_methods[0].id, "oauth-personal");

        let auth_res = backend.authenticate("oauth-personal");
        assert!(auth_res.ok, "auth failed: {}", auth_res.message);
        assert!(auth_res.authenticated);

        let probe_authed = backend.probe_connection();
        assert!(
            probe_authed.ok,
            "expected authed probe ok, got: {}",
            probe_authed.message
        );
        assert!(probe_authed.authenticated);
    }
}
