//! Desktop-only Agent Client Protocol (ACP) backend (`AcpAgentBackend`)
//! backed by `ai-dock`'s `AcpRuntime`.
//!
//! Only compiled when the `ai-cli` Cargo feature is enabled. Core crates
//! (`tuulik-ai` default features) stay 100% portable with zero subprocess or
//! desktop dependencies.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use ai_dock::{
    IsolationPolicy, PermissionPolicy, ProbeOptions, ProviderProfile,
    SessionMode, TaskDispatch, TaskInput,
};
use serde::{Deserialize, Serialize};
use tuulik_core::{
    AcpAuthMethodDto, AcpConfigDto, AcpPermissionPolicy,
    AuthenticateAcpResponseDto, ProbeAcpConnectionResponseDto,
    validate_acp_config,
};

use super::cli_auth::{is_auth_error_text, resolve_cli_login_plan};
use super::dock_bridge::{
    apply_readonly_mcp_to_task, bridge_cancel_token, map_dock_error,
    shared_ai_dock,
};
use super::{
    AgentBackend, AgentBackendKind, AgentTurnRequest, AgentTurnResponse,
    DiscoveredModel,
};
use crate::error::AiError;
use crate::http::{CancelToken, DEFAULT_AI_HTTP_TIMEOUT, run_async_blocking};

/// Configuration for invoking an ACP-compliant agent subprocess over `stdio`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpClientConfig {
    #[serde(default)]
    pub spec_id: Option<String>,
    pub command: String,
    pub args: Vec<String>,
    pub working_dir: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub permission_policy: AcpPermissionPolicy,
    pub timeout_ms: u64,
}

impl AcpClientConfig {
    /// Construct and validate an [`AcpClientConfig`] from persisted
    /// [`AcpConfigDto`].
    pub fn from_acp_config(cfg: &AcpConfigDto) -> Result<Self, AiError> {
        let mut normalized = cfg.clone();
        // Force custom command check regardless of `enabled` during probe.
        normalized.enabled = true;
        let validated = validate_acp_config(&normalized)
            .map_err(|err| AiError::InvalidConfig(err.to_string()))?;
        Ok(Self {
            spec_id: Some(validated.agent_preset.as_str().to_owned()),
            command: validated.command,
            args: validated.args,
            working_dir: validated.working_dir,
            model: validated.model,
            permission_policy: validated.permission_policy,
            timeout_ms: u64::try_from(DEFAULT_AI_HTTP_TIMEOUT.as_millis())
                .unwrap_or(20_000),
        })
    }

    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout_ms =
            u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX);
        self
    }

    pub fn validate(&self) -> Result<(), AiError> {
        let spec_id = self
            .spec_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("custom");
        let trimmed = self.command.trim();
        if trimmed.is_empty() && spec_id == "custom" {
            return Err(AiError::InvalidConfig(
                "ACP command must not be empty".to_owned(),
            ));
        }
        if !trimmed.is_empty() {
            validate_acp_field("command", trimmed)?;
        }
        for arg in &self.args {
            validate_acp_field("args", arg)?;
        }
        if let Some(dir) = &self.working_dir {
            validate_acp_field("workingDir", dir)?;
        }
        if let Some(model) = &self.model {
            validate_acp_field("model", model)?;
        }
        Ok(())
    }
}

/// ACP subprocess [`AgentBackend`] backed by `ai-dock`'s `AcpRuntime`.
#[derive(Clone, Debug)]
pub struct AcpAgentBackend {
    config: AcpClientConfig,
    label: String,
}

impl AcpAgentBackend {
    pub fn new(config: AcpClientConfig) -> Result<Self, AiError> {
        config.validate()?;
        let target = if config.command.trim().is_empty() {
            config.spec_id.as_deref().unwrap_or("custom")
        } else {
            config.command.trim()
        };
        let label = format!("acp:{target}");
        Ok(Self { config, label })
    }

    #[must_use]
    pub const fn config(&self) -> &AcpClientConfig {
        &self.config
    }

    fn timeout(&self) -> Duration {
        Duration::from_millis(self.config.timeout_ms.max(100))
    }

    fn resolved_spec_id(&self) -> &str {
        self.config
            .spec_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("custom")
    }

    const fn resolved_permission_policy(&self) -> PermissionPolicy {
        match self.config.permission_policy {
            AcpPermissionPolicy::DenyAll => PermissionPolicy::DenyAll,
            AcpPermissionPolicy::AllowReadOnly
            | AcpPermissionPolicy::AllowAll => PermissionPolicy::AllowReadOnly,
        }
    }

    const fn effective_turn_permission_policy(
        &self,
        allow_tools: bool,
    ) -> PermissionPolicy {
        if allow_tools
            && matches!(
                self.config.permission_policy,
                AcpPermissionPolicy::DenyAll
            )
        {
            PermissionPolicy::AllowReadOnly
        } else {
            self.resolved_permission_policy()
        }
    }

    fn build_profile(&self) -> ProviderProfile {
        let trimmed_cmd = self.config.command.trim();
        let command_override =
            (!trimmed_cmd.is_empty()).then(|| trimmed_cmd.to_owned());
        let args_override =
            (!self.config.args.is_empty()).then(|| self.config.args.clone());
        let model = self
            .config
            .model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        ProviderProfile::Acp {
            spec_id: self.resolved_spec_id().to_owned(),
            command_override,
            args_override,
            model,
            session_mode_override: Some(SessionMode::OneShot),
            permission_policy_override: Some(self.resolved_permission_policy()),
        }
    }

    /// Verify connectivity by spawning the configured ACP agent, performing
    /// `initialize`, and checking whether `session/new` succeeds without auth.
    pub async fn probe_connection_async(
        &self,
        cancel: &CancelToken,
    ) -> ProbeAcpConnectionResponseDto {
        let started = Instant::now();
        let latency_ms =
            || u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);

        if cancel.is_cancelled() {
            return ProbeAcpConnectionResponseDto {
                ok: false,
                agent_name: None,
                agent_version: None,
                protocol_version: None,
                latency_ms: latency_ms(),
                message: AiError::Cancelled.to_string(),
                authenticated: false,
                auth_methods: Vec::new(),
                resolved_command: None,
                login_command: None,
            };
        }

        let dock = match shared_ai_dock() {
            Ok(d) => d,
            Err(err) => {
                return ProbeAcpConnectionResponseDto {
                    ok: false,
                    agent_name: None,
                    agent_version: None,
                    protocol_version: None,
                    latency_ms: latency_ms(),
                    message: err.to_string(),
                    authenticated: false,
                    auth_methods: Vec::new(),
                    resolved_command: None,
                    login_command: None,
                };
            }
        };

        let profile = self.build_profile();
        let (dock_cancel, _guard) = bridge_cancel_token(cancel);
        let opts = ProbeOptions::default()
            .with_timeout(self.timeout())
            .with_cancel(dock_cancel);
        let cmd_override = (!self.config.command.trim().is_empty())
            .then_some(self.config.command.as_str());
        let fallback_login_cmd =
            resolve_cli_login_plan(self.resolved_spec_id(), cmd_override)
                .map(|plan| plan.display_command);

        match dock.probe_acp_auth(&profile, opts).await {
            Ok(status) => {
                let auth_methods = status
                    .auth_methods
                    .into_iter()
                    .map(|m| AcpAuthMethodDto {
                        id: m.id,
                        name: m.name,
                        description: m.description,
                    })
                    .collect();
                let resolved_command = (!status.endpoint.trim().is_empty())
                    .then_some(status.endpoint);
                let agent_name = (!status.agent_name.trim().is_empty())
                    .then_some(status.agent_name);
                let protocol_version =
                    (!status.protocol_version.trim().is_empty())
                        .then_some(status.protocol_version);
                let message = status.detail.unwrap_or_else(|| {
                    if status.authenticated {
                        "ACP agent authenticated".to_owned()
                    } else if status.handshake_ok {
                        "ACP handshake succeeded".to_owned()
                    } else {
                        "ACP connection failed".to_owned()
                    }
                });
                let login_command = if status.authenticated {
                    None
                } else {
                    fallback_login_cmd
                };
                ProbeAcpConnectionResponseDto {
                    ok: status.handshake_ok,
                    agent_name,
                    agent_version: status.agent_version,
                    protocol_version,
                    latency_ms: latency_ms(),
                    message,
                    authenticated: status.authenticated,
                    auth_methods,
                    resolved_command,
                    login_command,
                }
            }
            Err(err) => {
                let message =
                    map_dock_error(err, &self.label, None).to_string();
                let login_command = is_auth_error_text(&message)
                    .then_some(fallback_login_cmd)
                    .flatten();
                ProbeAcpConnectionResponseDto {
                    ok: false,
                    agent_name: None,
                    agent_version: None,
                    protocol_version: None,
                    latency_ms: latency_ms(),
                    message,
                    authenticated: false,
                    auth_methods: Vec::new(),
                    resolved_command: None,
                    login_command,
                }
            }
        }
    }

    /// Blocking wrapper around [`Self::probe_connection_async`].
    pub fn probe_connection(&self) -> ProbeAcpConnectionResponseDto {
        let backend = self.clone();
        run_async_blocking(async move {
            Ok(backend.probe_connection_async(&CancelToken::new()).await)
        })
        .unwrap_or_else(|err| ProbeAcpConnectionResponseDto {
            ok: false,
            agent_name: None,
            agent_version: None,
            protocol_version: None,
            latency_ms: 0,
            message: err.to_string(),
            authenticated: false,
            auth_methods: Vec::new(),
            resolved_command: None,
            login_command: None,
        })
    }

    /// Trigger the ACP `authenticate` handshake for `method_id` and re-check
    /// readiness.
    pub async fn authenticate_async(
        &self,
        method_id: &str,
        cancel: &CancelToken,
    ) -> AuthenticateAcpResponseDto {
        let method = method_id.trim();
        if method.is_empty() {
            return AuthenticateAcpResponseDto {
                ok: false,
                authenticated: false,
                method_id: String::new(),
                message: "authentication methodId must not be empty".to_owned(),
            };
        }
        if cancel.is_cancelled() {
            return AuthenticateAcpResponseDto {
                ok: false,
                authenticated: false,
                method_id: method.to_owned(),
                message: AiError::Cancelled.to_string(),
            };
        }

        let dock = match shared_ai_dock() {
            Ok(d) => d,
            Err(err) => {
                return AuthenticateAcpResponseDto {
                    ok: false,
                    authenticated: false,
                    method_id: method.to_owned(),
                    message: err.to_string(),
                };
            }
        };

        let profile = self.build_profile();
        let (dock_cancel, _guard) = bridge_cancel_token(cancel);
        let opts = ProbeOptions::default()
            .with_timeout(self.timeout().max(Duration::from_mins(2)))
            .with_cancel(dock_cancel);

        match dock.authenticate_acp(&profile, method, opts).await {
            Ok(status) => AuthenticateAcpResponseDto {
                ok: status.authenticated,
                authenticated: status.authenticated,
                method_id: method.to_owned(),
                message: status.detail.unwrap_or_else(|| {
                    if status.authenticated {
                        "ACP authentication succeeded".to_owned()
                    } else {
                        "ACP authentication failed".to_owned()
                    }
                }),
            },
            Err(err) => AuthenticateAcpResponseDto {
                ok: false,
                authenticated: false,
                method_id: method.to_owned(),
                message: map_dock_error(err, &self.label, None).to_string(),
            },
        }
    }

    /// Blocking wrapper around [`Self::authenticate_async`].
    pub fn authenticate(&self, method_id: &str) -> AuthenticateAcpResponseDto {
        let backend = self.clone();
        let owned = method_id.to_owned();
        run_async_blocking(async move {
            Ok(backend
                .authenticate_async(&owned, &CancelToken::new())
                .await)
        })
        .unwrap_or_else(|err| AuthenticateAcpResponseDto {
            ok: false,
            authenticated: false,
            method_id: method_id.trim().to_owned(),
            message: err.to_string(),
        })
    }

    /// Discover selectable models advertised by the ACP agent via
    /// `session/new` config options.
    pub async fn discover_models_async(
        &self,
        cancel: &CancelToken,
    ) -> Result<(Vec<DiscoveredModel>, Option<String>), AiError> {
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }
        let dock = shared_ai_dock()?;
        let profile = self.build_profile();
        let (dock_cancel, _guard) = bridge_cancel_token(cancel);
        let opts = ProbeOptions::default()
            .with_timeout(self.timeout())
            .with_cancel(dock_cancel);

        let discovery = dock
            .discover_models_with_options(&profile, opts)
            .await
            .map_err(|err| map_dock_error(err, &self.label, None))?;

        let mut models: Vec<DiscoveredModel> = discovery
            .models
            .into_iter()
            .map(|entry| DiscoveredModel {
                id: entry.id,
                display_name: entry.label,
            })
            .collect();

        if let Some(configured) = self
            .config
            .model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            && !models.iter().any(|m| m.id == configured)
        {
            models.insert(
                0,
                DiscoveredModel {
                    id: configured.to_owned(),
                    display_name: configured.to_owned(),
                },
            );
        }

        Ok((models, discovery.note))
    }

    /// Blocking wrapper around [`Self::discover_models_async`].
    pub fn discover_models(
        &self,
    ) -> Result<(Vec<DiscoveredModel>, Option<String>), AiError> {
        let backend = self.clone();
        run_async_blocking(async move {
            backend.discover_models_async(&CancelToken::new()).await
        })
    }

    /// Execute a single non-interactive ACP turn with one-shot isolation and
    /// bounded timeout/cancellation.
    pub async fn execute_turn_async(
        &self,
        request: &AgentTurnRequest,
        cancel: &CancelToken,
    ) -> Result<AgentTurnResponse, AiError> {
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }
        if request.prompt.trim().is_empty() {
            return Err(AiError::InvalidConfig(
                "ACP turn prompt must not be empty".to_owned(),
            ));
        }

        let dock = shared_ai_dock()?;
        let profile = self.build_profile();
        let (dock_cancel, _guard) = bridge_cancel_token(cancel);
        let permissions =
            self.effective_turn_permission_policy(request.allow_tools);

        let mut task = TaskDispatch::new("tuulik_acp_turn", "")
            .with_input(TaskInput::text(request.prompt.clone()))
            .with_isolation(IsolationPolicy::Isolated)
            .with_permissions(permissions)
            .with_session_mode(SessionMode::OneShot)
            .with_timeout(self.timeout())
            .with_cancel(dock_cancel);
        let (next_task, _) = apply_readonly_mcp_to_task(task, None);
        task = next_task;

        if let Some(dir) = self
            .config
            .working_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            task = task.with_working_dir(PathBuf::from(dir));
        }

        let res = dock
            .dispatch(&profile, task)
            .await
            .map_err(|err| map_dock_error(err, &self.label, None))?;

        Ok(AgentTurnResponse {
            session_id: request.session_id.clone(),
            output_text: res.text,
            latency_ms: u32::try_from(res.latency_ms).unwrap_or(u32::MAX),
        })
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

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::fs;

    #[cfg(unix)]
    use tempfile::TempDir;

    use super::*;

    /// Write a mock ACP script without marking it executable; tests invoke
    /// `/bin/sh <script>` instead of direct shebang `execve` to avoid Linux
    /// `ETXTBSY` races across parallel test threads.
    #[cfg(unix)]
    fn write_mock_acp_script(dir: &TempDir, body: &str) -> String {
        let path = dir.path().join("mock-acp.sh");
        fs::write(&path, body).expect("write mock script");
        path.display().to_string()
    }

    #[test]
    fn acp_rejects_control_characters_and_empty_command() {
        assert!(
            AcpAgentBackend::new(AcpClientConfig {
                spec_id: None,
                command: "   ".to_owned(),
                args: vec![],
                working_dir: None,
                model: None,
                permission_policy: AcpPermissionPolicy::DenyAll,
                timeout_ms: 5_000,
            })
            .is_err()
        );
        assert!(
            AcpAgentBackend::new(AcpClientConfig {
                spec_id: None,
                command: "agy\nrm -rf".to_owned(),
                args: vec![],
                working_dir: None,
                model: None,
                permission_policy: AcpPermissionPolicy::DenyAll,
                timeout_ms: 5_000,
            })
            .is_err()
        );
        assert!(
            AcpAgentBackend::new(AcpClientConfig {
                spec_id: None,
                command: "agy".to_owned(),
                args: vec!["--flag\0bad".to_owned()],
                working_dir: None,
                model: None,
                permission_policy: AcpPermissionPolicy::DenyAll,
                timeout_ms: 5_000,
            })
            .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn acp_probe_and_execute_turn_stdio_roundtrip() {
        let dir = TempDir::new().expect("tempdir");
        let script = write_mock_acp_script(
            &dir,
            r#"#!/bin/sh
extract_id() {
  printf '%s\n' "$1" | sed -En 's/.*"id"[[:space:]]*:[[:space:]]*("[^"]*"|[0-9]+).*/\1/p'
}
while IFS= read -r line; do
  req_id=$(extract_id "$line")
  case "$line" in
    *'"initialize"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":1,"agentInfo":{"name":"MockAcp","version":"0.1.0"}}}\n' "$req_id"
      ;;
    *'"session/new"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"sessionId":"sess-42","configOptions":[{"id":"model","name":"Model","category":"model","type":"select","currentValue":"claude-sonnet","options":[{"value":"claude-sonnet","name":"Claude Sonnet"},{"value":"claude-opus","name":"Claude Opus"}]}]}}\n' "$req_id"
      ;;
    *'"session/prompt"'*)
      printf '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"sess-42","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Ack "}}}}\n'
      printf '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"sess-42","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"ok"}}}}\n'
      printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "$req_id"
      exit 0
      ;;
  esac
done
"#,
        );

        let backend = AcpAgentBackend::new(AcpClientConfig {
            spec_id: Some("custom".to_owned()),
            command: "/bin/sh".to_owned(),
            args: vec![script],
            working_dir: Some(dir.path().display().to_string()),
            model: None,
            permission_policy: AcpPermissionPolicy::AllowReadOnly,
            timeout_ms: 5_000,
        })
        .expect("backend");
        assert_eq!(backend.kind(), AgentBackendKind::Acp);

        let probe = backend.probe_connection();
        assert!(probe.ok, "expected probe ok, got: {}", probe.message);
        assert_eq!(probe.agent_name.as_deref(), Some("MockAcp"));
        assert_eq!(probe.agent_version.as_deref(), Some("0.1.0"));
        assert_eq!(probe.protocol_version.as_deref(), Some("1"));

        let (models, note) =
            backend.discover_models().expect("discover acp models");
        assert!(note.is_none(), "unexpected note: {note:?}");
        assert_eq!(
            models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            vec!["claude-sonnet", "claude-opus"]
        );

        let turn = backend
            .execute_turn(&AgentTurnRequest {
                session_id: "evt-1".to_owned(),
                prompt: "New email arrived".to_owned(),
                allow_tools: false,
            })
            .expect("execute turn");
        assert_eq!(turn.output_text, "Ack ok");
    }

    #[cfg(unix)]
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
                spec_id: Some("custom".to_owned()),
                command: "/bin/sh".to_owned(),
                args: vec![script],
                working_dir: None,
                model: None,
                permission_policy: AcpPermissionPolicy::DenyAll,
                timeout_ms: 500,
            }
            .with_timeout(Duration::from_millis(500)),
        )
        .expect("backend");

        let probe = backend.probe_connection();
        assert!(!probe.ok);
    }

    #[cfg(unix)]
    #[test]
    fn acp_probe_surfaces_auth_methods_and_authenticate_roundtrip() {
        let dir = TempDir::new().expect("tempdir");
        let auth_flag = dir.path().join("authed");
        let script = write_mock_acp_script(
            &dir,
            &r#"#!/bin/sh
FLAG="__FLAG__"
extract_id() {
  printf '%s\n' "$1" | sed -En 's/.*"id"[[:space:]]*:[[:space:]]*("[^"]*"|[0-9]+).*/\1/p'
}
while IFS= read -r line; do
  req_id=$(extract_id "$line")
  case "$line" in
    *'"initialize"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":1,"agentInfo":{"name":"Antigravity","version":"1.5.25"},"authMethods":[{"id":"oauth-personal","name":"Log in with Google","description":"Google Account"}]}}\n' "$req_id"
      ;;
    *'"authenticate"'*)
      : > "$FLAG"
      printf '{"jsonrpc":"2.0","id":%s,"result":{}}\n' "$req_id"
      ;;
    *'"session/new"'*)
      if [ -f "$FLAG" ]; then
        printf '{"jsonrpc":"2.0","id":%s,"result":{"sessionId":"sess-auth"}}\n' "$req_id"
      else
        printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32000,"message":"Authentication required"}}\n' "$req_id"
      fi
      ;;
  esac
done
"#
            .replace("__FLAG__", &auth_flag.display().to_string()),
        );

        let backend = AcpAgentBackend::new(AcpClientConfig {
            spec_id: Some("custom".to_owned()),
            command: "/bin/sh".to_owned(),
            args: vec![script],
            working_dir: Some(dir.path().display().to_string()),
            model: None,
            permission_policy: AcpPermissionPolicy::DenyAll,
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

    #[cfg(unix)]
    #[test]
    fn tc_001_tc_002_acp_injects_readonly_mcp_and_caps_allow_all() {
        let dir = TempDir::new().expect("tempdir");
        let captured = dir.path().join("session-new.jsonl");
        let script = write_mock_acp_script(
            &dir,
            &r#"#!/bin/sh
OUT="__OUT__"
extract_id() {
  printf '%s\n' "$1" | sed -En 's/.*"id"[[:space:]]*:[[:space:]]*("[^"]*"|[0-9]+).*/\1/p'
}
while IFS= read -r line; do
  req_id=$(extract_id "$line")
  case "$line" in
    *'"initialize"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":1,"agentInfo":{"name":"MockAcp","version":"0.1.0"}}}\n' "$req_id"
      ;;
    *'"session/new"'*)
      printf '%s\n' "$line" > "$OUT"
      printf '{"jsonrpc":"2.0","id":%s,"result":{"sessionId":"sess-ro"}}\n' "$req_id"
      ;;
    *'"session/prompt"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "$req_id"
      exit 0
      ;;
  esac
done
"#
            .replace("__OUT__", &captured.display().to_string()),
        );

        let _mcp_guard =
            crate::generative::dock_bridge::tests::READONLY_MCP_TEST_LOCK
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        crate::generative::dock_bridge::register_readonly_mcp_server(
            &crate::assistant::AssistantMcpServer {
                name: "tuulik".to_owned(),
                command: "/usr/local/bin/tuulik".to_owned(),
                args: vec!["mcp".to_owned()],
                env: vec![],
            },
        );

        let backend = AcpAgentBackend::new(AcpClientConfig {
            spec_id: Some("custom".to_owned()),
            command: "/bin/sh".to_owned(),
            args: vec![script],
            working_dir: Some(dir.path().display().to_string()),
            model: None,
            permission_policy: AcpPermissionPolicy::AllowAll,
            timeout_ms: 5_000,
        })
        .expect("backend");

        assert!(matches!(
            backend.resolved_permission_policy(),
            PermissionPolicy::AllowReadOnly
        ));
        assert!(matches!(
            backend.effective_turn_permission_policy(true),
            PermissionPolicy::AllowReadOnly
        ));

        let _ = backend
            .execute_turn(&AgentTurnRequest {
                session_id: "evt-ro".to_owned(),
                prompt: "Check inbox".to_owned(),
                allow_tools: true,
            })
            .expect("acp turn succeeds");

        let payload =
            fs::read_to_string(&captured).expect("captured session/new line");
        assert!(
            payload.contains("--read-only"),
            "expected --read-only in session/new mcpServers: {payload}"
        );
        crate::generative::dock_bridge::clear_readonly_mcp_server();
    }
}
