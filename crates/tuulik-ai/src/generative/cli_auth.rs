//! Local AI CLI & ACP authentication probing and login initiation helpers.
//!
//! Only desktop builds compiled with `feature = "ai-cli"` spawn subprocesses
//! or open a native OS terminal; default core builds return a portable stub.

use tuulik_core::{LaunchAiCliLoginRequest, LaunchAiCliLoginResponseDto};

use crate::http::CancelToken;

#[cfg(feature = "ai-cli")]
use std::time::Duration;

#[cfg(feature = "ai-cli")]
use ai_dock::{
    AcpLaunchKind, PermissionPolicy, ProbeOptions, ProviderProfile, SessionMode,
};
#[cfg(feature = "ai-cli")]
use tuulik_core::{AcpAuthMethodDto, AiAuthStatus};

#[cfg(feature = "ai-cli")]
use super::dock_bridge::{bridge_cancel_token, map_dock_error, shared_ai_dock};
#[cfg(feature = "ai-cli")]
use crate::error::AiError;
#[cfg(feature = "ai-cli")]
use crate::http::run_async_blocking;

#[cfg(feature = "ai-cli")]
const AUTH_STATUS_TIMEOUT: Duration = Duration::from_secs(5);
#[cfg(feature = "ai-cli")]
const ACP_AUTH_PROBE_TIMEOUT: Duration = Duration::from_secs(8);
#[cfg(feature = "ai-cli")]
const INTERACTIVE_AUTH_TIMEOUT: Duration = Duration::from_mins(2);

/// Resolved terminal login invocation for a local AI CLI or ACP agent.
#[cfg(feature = "ai-cli")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CliLoginPlan {
    pub(crate) binary: String,
    pub(crate) args: Vec<String>,
    pub(crate) display_command: String,
}

/// Auth readiness snapshot returned by [`probe_cli_auth_async`].
#[cfg(feature = "ai-cli")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CliAuthProbeReport {
    pub(crate) status: AiAuthStatus,
    pub(crate) auth_methods: Vec<AcpAuthMethodDto>,
    pub(crate) login_command: Option<String>,
    pub(crate) detail: Option<String>,
}

/// Reject empty executable paths, control characters, and shell metacharacters
/// before constructing a terminal login command or spawning a process.
#[cfg(feature = "ai-cli")]
pub(crate) fn validate_safe_executable(raw: &str) -> Result<&str, AiError> {
    const FORBIDDEN: &[char] = &[
        ';', '|', '&', '$', '`', '>', '<', '(', ')', '\n', '\r', '\0', '"',
    ];
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AiError::InvalidConfig(
            "CLI executable must not be empty".to_owned(),
        ));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(AiError::InvalidConfig(
            "CLI executable must not contain control characters".to_owned(),
        ));
    }
    if trimmed.chars().any(|c| FORBIDDEN.contains(&c)) {
        return Err(AiError::InvalidConfig(
            "CLI executable contains disallowed shell metacharacters"
                .to_owned(),
        ));
    }
    Ok(trimmed)
}

#[cfg(feature = "ai-cli")]
fn default_binary_for_spec(spec_id: &str) -> Option<&'static str> {
    match spec_id {
        "agy" => Some("agy"),
        "codex" => Some("codex"),
        "claude" => Some("claude"),
        "gemini" => Some("gemini"),
        "kimi" => Some("kimi"),
        "qwen" => Some("qwen"),
        "opencode" => Some("opencode"),
        "copilot" => Some("copilot"),
        "cursor" => Some("agent"),
        "kiro" => Some("kiro-cli"),
        "goose" => Some("goose"),
        "amp" => Some("amp"),
        "pi" => Some("pi"),
        "codebuddy" | "workbuddy" => Some("codebuddy"),
        "trae" => Some("traecli"),
        "qoder" => Some("qoder"),
        "iflow" => Some("iflow"),
        "auggie" => Some("auggie"),
        _ => None,
    }
}

#[cfg(feature = "ai-cli")]
fn login_args_for_spec(spec_id: &str) -> Option<&'static [&'static str]> {
    match spec_id {
        "agy" | "codex" | "kimi" | "copilot" | "cursor" | "kiro" | "amp"
        | "codebuddy" | "workbuddy" | "trae" | "qoder" | "iflow" | "auggie"
        | "custom" => Some(&["login"]),
        "claude" | "opencode" => Some(&["auth", "login"]),
        "goose" => Some(&["configure"]),
        "gemini" | "qwen" | "pi" => Some(&[]),
        _ => None,
    }
}

/// Build a safe, displayable terminal login plan for `spec_id` and optional
/// `command_override`.
#[cfg(feature = "ai-cli")]
pub(crate) fn resolve_cli_login_plan(
    spec_id: &str,
    command_override: Option<&str>,
) -> Option<CliLoginPlan> {
    let normalized = spec_id.trim().to_ascii_lowercase();
    let args_slice = login_args_for_spec(&normalized)?;
    let raw_bin = command_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| default_binary_for_spec(&normalized))?;
    let binary = validate_safe_executable(raw_bin).ok()?.to_owned();
    let args: Vec<String> =
        args_slice.iter().map(|s| (*s).to_owned()).collect();
    let display_command = if args.is_empty() {
        binary.clone()
    } else {
        format!("{binary} {}", args.join(" "))
    };
    Some(CliLoginPlan {
        binary,
        args,
        display_command,
    })
}

/// Return `true` when error output indicates missing, expired, or rejected
/// authentication credentials.
#[cfg(feature = "ai-cli")]
pub(crate) fn is_auth_error_text(text: &str) -> bool {
    const NEEDLES: &[&str] = &[
        "auth required",
        "authentication required",
        "not authenticated",
        "unauthenticated",
        "not logged in",
        "login required",
        "please login",
        "please sign in",
        "sign in",
        "unauthorized",
        "401",
        "invalid api key",
        "api key not set",
        "api_key",
        "token expired",
        "credentials",
        "未登录",
        "登录认证",
        "鉴权",
    ];
    let lower = text.to_ascii_lowercase();
    NEEDLES.iter().any(|needle| lower.contains(needle))
}

#[cfg(feature = "ai-cli")]
fn status_subcommand_for_spec(
    spec_id: &str,
) -> Option<&'static [&'static str]> {
    match spec_id {
        "codex" => Some(&["login", "status"]),
        "claude" => Some(&["auth", "status"]),
        "opencode" => Some(&["auth", "list"]),
        _ => None,
    }
}

#[cfg(feature = "ai-cli")]
fn classify_status_output(
    exit_ok: bool,
    stdout: &str,
    stderr: &str,
) -> AiAuthStatus {
    let combined = format!("{stdout}\n{stderr}");
    let lower = combined.to_ascii_lowercase();
    if is_auth_error_text(&combined)
        || lower.contains("logged out")
        || lower.contains("no credentials")
        || lower.contains("signed out")
        || lower.contains("not signed in")
    {
        return AiAuthStatus::Unauthenticated;
    }
    if exit_ok
        && (lower.contains("logged in")
            || lower.contains("authenticated")
            || lower.contains("signed in")
            || lower.contains("\"loggedin\":true")
            || lower.contains("\"authenticated\":true"))
    {
        return AiAuthStatus::Authenticated;
    }
    if !exit_ok {
        return AiAuthStatus::Unknown;
    }
    AiAuthStatus::Unknown
}

#[cfg(feature = "ai-cli")]
async fn run_cli_status_check(
    binary: &str,
    args: &[&str],
    timeout: Duration,
    cancel: &CancelToken,
) -> CliAuthProbeReport {
    let mut cmd = tokio::process::Command::new(binary);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);

    let fut = cmd.output();
    let outcome = tokio::select! {
        () = cancel.cancelled() => return CliAuthProbeReport {
            status: AiAuthStatus::Unknown,
            auth_methods: Vec::new(),
            login_command: None,
            detail: Some("cancelled".to_owned()),
        },
        res = tokio::time::timeout(timeout, fut) => res,
    };

    match outcome {
        Ok(Ok(output)) => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            let status = classify_status_output(
                output.status.success(),
                &stdout,
                &stderr,
            );
            let detail = if !stderr.trim().is_empty() {
                Some(stderr.trim().to_owned())
            } else if !stdout.trim().is_empty() {
                Some(stdout.trim().to_owned())
            } else {
                None
            };
            CliAuthProbeReport {
                status,
                auth_methods: Vec::new(),
                login_command: None,
                detail,
            }
        }
        _ => CliAuthProbeReport {
            status: AiAuthStatus::Unknown,
            auth_methods: Vec::new(),
            login_command: None,
            detail: None,
        },
    }
}

/// Probe login authentication readiness for a local AI CLI tool.
///
/// 1. Runs fast non-interactive status checks for specs that expose them
///    (`codex`, `claude`, `opencode`).
/// 2. When status remains `Unknown` and `ai-dock` registers a `Native` ACP
///    spec for the same `spec_id`, runs `dock.probe_acp_auth` to collect exact
///    `authenticated` state and interactive `auth_methods`.
#[cfg(feature = "ai-cli")]
pub(crate) async fn probe_cli_auth_async(
    spec_id: &str,
    binary_override: Option<&str>,
    timeout: Duration,
    cancel: &CancelToken,
) -> CliAuthProbeReport {
    let normalized = spec_id.trim().to_ascii_lowercase();
    let plan = resolve_cli_login_plan(&normalized, binary_override);
    let login_command = plan.as_ref().map(|p| p.display_command.clone());

    let mut report = CliAuthProbeReport {
        status: AiAuthStatus::Unknown,
        auth_methods: Vec::new(),
        login_command: login_command.clone(),
        detail: None,
    };

    if cancel.is_cancelled() {
        return report;
    }

    if let (Some(status_args), Some(p)) =
        (status_subcommand_for_spec(&normalized), plan.as_ref())
    {
        let checked = run_cli_status_check(
            &p.binary,
            status_args,
            timeout.min(AUTH_STATUS_TIMEOUT),
            cancel,
        )
        .await;
        if checked.status != AiAuthStatus::Unknown {
            report.status = checked.status;
            report.detail = checked.detail;
        }
    }

    if report.status == AiAuthStatus::Unknown
        && let Ok(dock) = shared_ai_dock()
        && let Some(spec) = dock.registry().acp_spec(&normalized)
        && matches!(spec.launch_kind, AcpLaunchKind::Native)
    {
        let command_override = binary_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let matches_executable =
            command_override.as_deref().is_none_or(|cmd| {
                let file_name = std::path::Path::new(cmd)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(cmd);
                spec.executables
                    .iter()
                    .any(|exe| exe.eq_ignore_ascii_case(file_name))
            });

        if matches_executable {
            let profile = ProviderProfile::Acp {
                spec_id: normalized.clone(),
                command_override,
                args_override: None,
                model: None,
                session_mode_override: Some(SessionMode::OneShot),
                permission_policy_override: Some(PermissionPolicy::DenyAll),
            };
            let (dock_cancel, _guard) = bridge_cancel_token(cancel);
            let opts = ProbeOptions::default()
                .with_timeout(timeout.min(ACP_AUTH_PROBE_TIMEOUT))
                .with_cancel(dock_cancel);
            if let Ok(auth_status) = dock.probe_acp_auth(&profile, opts).await {
                report.auth_methods = auth_status
                    .auth_methods
                    .into_iter()
                    .map(|m| AcpAuthMethodDto {
                        id: m.id,
                        name: m.name,
                        description: m.description,
                    })
                    .collect();
                if auth_status.authenticated {
                    report.status = AiAuthStatus::Authenticated;
                    report.login_command = None;
                } else if auth_status.handshake_ok {
                    report.status = AiAuthStatus::Unauthenticated;
                    report.detail = auth_status.detail;
                }
            }
        }
    }

    if report.status == AiAuthStatus::Authenticated {
        report.login_command = None;
    }

    report
}

/// POSIX single-quote escaping for shell commands launched inside a terminal.
#[cfg(feature = "ai-cli")]
pub(crate) fn posix_single_quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('\'');
    for ch in value.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

/// Escape a string literal for embedding inside `AppleScript` double quotes.
#[cfg(feature = "ai-cli")]
pub(crate) fn escape_applescript_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' | '\r' => out.push(' '),
            other => out.push(other),
        }
    }
    out
}

#[cfg(feature = "ai-cli")]
fn format_posix_login_command(plan: &CliLoginPlan) -> String {
    let mut parts = Vec::with_capacity(plan.args.len() + 1);
    parts.push(posix_single_quote(&plan.binary));
    for arg in &plan.args {
        parts.push(posix_single_quote(arg));
    }
    parts.join(" ")
}

#[cfg(feature = "ai-cli")]
#[derive(Clone, Copy, Debug)]
enum TerminalOs {
    Macos,
    Linux,
    Windows,
}

#[cfg(feature = "ai-cli")]
const fn current_terminal_os() -> TerminalOs {
    if cfg!(target_os = "macos") {
        TerminalOs::Macos
    } else if cfg!(target_os = "windows") {
        TerminalOs::Windows
    } else {
        TerminalOs::Linux
    }
}

#[cfg(feature = "ai-cli")]
fn spawn_terminal_for_os(
    os: TerminalOs,
    plan: &CliLoginPlan,
) -> Result<(), AiError> {
    match os {
        TerminalOs::Macos => {
            let quoted_cmd = format_posix_login_command(plan);
            let script = format!(
                "tell application \"Terminal\"\nactivate\ndo script \"{}\"\nend tell",
                escape_applescript_string(&quoted_cmd)
            );
            std::process::Command::new("osascript")
                .args(["-e", &script])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(|err| AiError::Unavailable {
                    provider: "terminal".to_owned(),
                    reason: format!("failed to launch Terminal.app: {err}"),
                })?;
            Ok(())
        }
        TerminalOs::Linux => {
            let cmd_line = format_posix_login_command(plan);
            let candidates: &[(&str, &[&str])] = &[
                ("x-terminal-emulator", &["-e", "sh", "-c"]),
                ("gnome-terminal", &["--", "sh", "-c"]),
                ("konsole", &["-e", "sh", "-c"]),
                ("xfce4-terminal", &["-e", "sh", "-c"]),
                ("xterm", &["-e", "sh", "-c"]),
            ];
            let mut last_err = None;
            for (term, prefix) in candidates {
                let spawned = std::process::Command::new(term)
                    .args(*prefix)
                    .arg(&cmd_line)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn();
                match spawned {
                    Ok(_) => return Ok(()),
                    Err(err) => last_err = Some(err),
                }
            }
            Err(AiError::Unavailable {
                provider: "terminal".to_owned(),
                reason: last_err.map_or_else(
                    || "no supported terminal emulator found".to_owned(),
                    |err| format!("failed to launch terminal emulator: {err}"),
                ),
            })
        }
        TerminalOs::Windows => {
            let mut args = vec![
                "/c".to_owned(),
                "start".to_owned(),
                String::new(),
                plan.binary.clone(),
            ];
            args.extend(plan.args.iter().cloned());
            std::process::Command::new("cmd.exe")
                .args(&args)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(|err| AiError::Unavailable {
                    provider: "terminal".to_owned(),
                    reason: format!("failed to launch cmd.exe: {err}"),
                })?;
            Ok(())
        }
    }
}

/// Initiate login authentication for a local AI CLI or ACP agent.
///
/// - When `req.auth_method_id` is non-empty, triggers interactive ACP
///   `authenticate` via `ai-dock` with a 120s timeout.
/// - Otherwise resolves a validated [`CliLoginPlan`] and opens a native OS
///   terminal window running the login command.
#[cfg(feature = "ai-cli")]
pub async fn launch_ai_cli_login_async(
    req: &LaunchAiCliLoginRequest,
    cancel: &CancelToken,
) -> LaunchAiCliLoginResponseDto {
    let spec_id = req.spec_id.trim().to_ascii_lowercase();
    let method_opt = req
        .auth_method_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if let Some(method_id) = method_opt {
        if cancel.is_cancelled() {
            return LaunchAiCliLoginResponseDto {
                ok: false,
                authenticated: false,
                launched_terminal: false,
                login_command: None,
                message: AiError::Cancelled.to_string(),
            };
        }
        let dock = match shared_ai_dock() {
            Ok(d) => d,
            Err(err) => {
                return LaunchAiCliLoginResponseDto {
                    ok: false,
                    authenticated: false,
                    launched_terminal: false,
                    login_command: None,
                    message: err.to_string(),
                };
            }
        };
        let command_override = match req
            .command_override
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(cmd) => match validate_safe_executable(cmd) {
                Ok(valid) => Some(valid.to_owned()),
                Err(err) => {
                    return LaunchAiCliLoginResponseDto {
                        ok: false,
                        authenticated: false,
                        launched_terminal: false,
                        login_command: None,
                        message: err.to_string(),
                    };
                }
            },
            None => None,
        };
        let profile = ProviderProfile::Acp {
            spec_id: spec_id.clone(),
            command_override,
            args_override: None,
            model: None,
            session_mode_override: Some(SessionMode::OneShot),
            permission_policy_override: Some(PermissionPolicy::DenyAll),
        };
        let (dock_cancel, _guard) = bridge_cancel_token(cancel);
        let opts = ProbeOptions::default()
            .with_timeout(INTERACTIVE_AUTH_TIMEOUT)
            .with_cancel(dock_cancel);
        return match dock.authenticate_acp(&profile, method_id, opts).await {
            Ok(status) => LaunchAiCliLoginResponseDto {
                ok: status.authenticated,
                authenticated: status.authenticated,
                launched_terminal: false,
                login_command: None,
                message: status.detail.unwrap_or_else(|| {
                    if status.authenticated {
                        "登录鉴权成功".to_owned()
                    } else {
                        "登录鉴权未完成".to_owned()
                    }
                }),
            },
            Err(err) => LaunchAiCliLoginResponseDto {
                ok: false,
                authenticated: false,
                launched_terminal: false,
                login_command: resolve_cli_login_plan(
                    &spec_id,
                    req.command_override.as_deref(),
                )
                .map(|p| p.display_command),
                message: map_dock_error(err, &spec_id, None).to_string(),
            },
        };
    }

    if let Some(raw_cmd) = req
        .command_override
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        && let Err(err) = validate_safe_executable(raw_cmd)
    {
        return LaunchAiCliLoginResponseDto {
            ok: false,
            authenticated: false,
            launched_terminal: false,
            login_command: None,
            message: err.to_string(),
        };
    }

    let Some(plan) =
        resolve_cli_login_plan(&spec_id, req.command_override.as_deref())
    else {
        return LaunchAiCliLoginResponseDto {
            ok: false,
            authenticated: false,
            launched_terminal: false,
            login_command: None,
            message: format!(
                "未找到 `{spec_id}` 对应的登录命令，请手动在终端完成登录"
            ),
        };
    };

    match spawn_terminal_for_os(current_terminal_os(), &plan) {
        Ok(()) => LaunchAiCliLoginResponseDto {
            ok: true,
            authenticated: false,
            launched_terminal: true,
            login_command: Some(plan.display_command.clone()),
            message: format!(
                "已在终端发起 `{}`，完成登录后请点击重新检测",
                plan.display_command
            ),
        },
        Err(err) => LaunchAiCliLoginResponseDto {
            ok: false,
            authenticated: false,
            launched_terminal: false,
            login_command: Some(plan.display_command),
            message: err.to_string(),
        },
    }
}

/// Blocking wrapper around [`launch_ai_cli_login_async`].
#[cfg(feature = "ai-cli")]
pub fn launch_ai_cli_login(
    req: &LaunchAiCliLoginRequest,
) -> LaunchAiCliLoginResponseDto {
    let owned = req.clone();
    run_async_blocking(async move {
        Ok(launch_ai_cli_login_async(&owned, &CancelToken::new()).await)
    })
    .unwrap_or_else(|err| LaunchAiCliLoginResponseDto {
        ok: false,
        authenticated: false,
        launched_terminal: false,
        login_command: None,
        message: err.to_string(),
    })
}

/// Core-only stub when `ai-cli` is disabled (mobile / core-only targets).
#[cfg(not(feature = "ai-cli"))]
pub async fn launch_ai_cli_login_async(
    _req: &LaunchAiCliLoginRequest,
    cancel: &CancelToken,
) -> LaunchAiCliLoginResponseDto {
    LaunchAiCliLoginResponseDto {
        ok: false,
        authenticated: false,
        launched_terminal: false,
        login_command: None,
        message: if cancel.is_cancelled() {
            "cancelled".to_owned()
        } else {
            "local AI CLI login is only available on desktop".to_owned()
        },
    }
}

/// Blocking wrapper around [`launch_ai_cli_login_async`].
#[cfg(not(feature = "ai-cli"))]
pub fn launch_ai_cli_login(
    req: &LaunchAiCliLoginRequest,
) -> LaunchAiCliLoginResponseDto {
    let _ = req;
    LaunchAiCliLoginResponseDto {
        ok: false,
        authenticated: false,
        launched_terminal: false,
        login_command: None,
        message: "local AI CLI login is only available on desktop".to_owned(),
    }
}

#[cfg(all(test, feature = "ai-cli"))]
mod tests {
    use super::*;

    #[test]
    fn resolve_cli_login_plan_maps_known_specs_and_overrides() {
        let agy = resolve_cli_login_plan("agy", None).expect("agy plan");
        assert_eq!(agy.binary, "agy");
        assert_eq!(agy.args, vec!["login"]);
        assert_eq!(agy.display_command, "agy login");

        let claude =
            resolve_cli_login_plan("claude", None).expect("claude plan");
        assert_eq!(claude.display_command, "claude auth login");

        let custom =
            resolve_cli_login_plan("custom", Some("/usr/local/bin/myai"))
                .expect("custom plan");
        assert_eq!(custom.display_command, "/usr/local/bin/myai login");

        assert!(resolve_cli_login_plan("custom", None).is_none());
    }

    #[test]
    fn validate_safe_executable_rejects_shell_injection() {
        assert!(validate_safe_executable("agy; rm -rf /").is_err());
        assert!(validate_safe_executable("agy && id").is_err());
        assert!(validate_safe_executable("$(whoami)").is_err());
        assert!(validate_safe_executable("`id`").is_err());
        assert!(validate_safe_executable("agy\nlogin").is_err());
        assert!(validate_safe_executable("/opt/bin/agy").is_ok());
    }

    #[test]
    fn is_auth_error_text_matches_auth_failures() {
        assert!(is_auth_error_text("Error: Not logged in. Please sign in."));
        assert!(is_auth_error_text("HTTP 401 Unauthorized"));
        assert!(is_auth_error_text("Authentication required"));
        assert!(is_auth_error_text("当前未登录"));
        assert!(!is_auth_error_text("connection timed out after 10s"));
    }

    #[test]
    fn quoting_helpers_escape_single_and_double_quotes() {
        assert_eq!(posix_single_quote("/tmp/it's/agy"), "'/tmp/it'\\''s/agy'");
        assert_eq!(
            escape_applescript_string("echo \"hi\"\\world\n"),
            "echo \\\"hi\\\"\\\\world "
        );
    }
}
