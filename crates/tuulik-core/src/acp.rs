//! Cross-platform Agent Client Protocol (ACP) configuration DTOs, preset
//! defaults, validation, and strict verification-code forwarding guard
//! (ADR-001 / ADR-003).

use serde::{Deserialize, Serialize};

use crate::error::CoreError;

/// Maximum character length for the ACP global instruction prompt.
pub const MAX_ACP_SYSTEM_PROMPT_CHARS: usize = 4_000;

/// Supported ACP agent CLI presets selectable in Settings.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum AcpAgentPreset {
    #[default]
    Agy,
    Codex,
    Claude,
    Grok,
    Custom,
}

impl AcpAgentPreset {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Agy => "agy",
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Grok => "grok",
            Self::Custom => "custom",
        }
    }

    pub fn from_db(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "agy" => Some(Self::Agy),
            "codex" => Some(Self::Codex),
            "claude" => Some(Self::Claude),
            "grok" => Some(Self::Grok),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }

    pub const fn default_command(self) -> &'static str {
        match self {
            Self::Agy => "agy",
            Self::Codex => "codex-acp",
            Self::Claude => "claude-code-acp",
            Self::Grok => "grok",
            Self::Custom => "",
        }
    }

    pub fn default_args(self) -> Vec<String> {
        match self {
            Self::Agy => vec!["acp".to_owned()],
            Self::Grok => vec!["--acp".to_owned()],
            Self::Codex | Self::Claude | Self::Custom => Vec::new(),
        }
    }
}

/// Persisted singleton ACP forwarding configuration (`acp_config` row 1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpConfigDto {
    pub enabled: bool,
    pub agent_preset: AcpAgentPreset,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub working_dir: Option<String>,
    #[serde(default)]
    pub system_prompt: String,
    pub forward_analyzed_notifications: bool,
    pub forward_every_message_update: bool,
    pub allow_verification_codes: bool,
}

impl Default for AcpConfigDto {
    fn default() -> Self {
        Self {
            enabled: false,
            agent_preset: AcpAgentPreset::Agy,
            command: AcpAgentPreset::Agy.default_command().to_owned(),
            args: AcpAgentPreset::Agy.default_args(),
            working_dir: None,
            system_prompt: String::new(),
            forward_analyzed_notifications: true,
            forward_every_message_update: false,
            allow_verification_codes: false,
        }
    }
}

/// Authentication method advertised by an ACP agent during `initialize`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpAuthMethodDto {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
}

/// Connectivity probe response for `probe_acp_connection`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeAcpConnectionResponseDto {
    pub ok: bool,
    pub agent_name: Option<String>,
    pub agent_version: Option<String>,
    pub protocol_version: Option<String>,
    pub latency_ms: u64,
    pub message: String,
    #[serde(default)]
    pub authenticated: bool,
    #[serde(default)]
    pub auth_methods: Vec<AcpAuthMethodDto>,
    #[serde(default)]
    pub resolved_command: Option<String>,
}

/// Interactive authentication request for `authenticate_acp_agent` (`methodId`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthenticateAcpRequest {
    pub method_id: String,
    #[serde(default)]
    pub config: Option<AcpConfigDto>,
}

/// Result returned by `authenticate_acp_agent`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthenticateAcpResponseDto {
    pub ok: bool,
    pub authenticated: bool,
    pub method_id: String,
    pub message: String,
}

/// Validate and normalize an [`AcpConfigDto`], rejecting control characters /
/// NUL bytes in commands, arguments, and working directory.
pub fn validate_acp_config(
    raw: &AcpConfigDto,
) -> Result<AcpConfigDto, CoreError> {
    let trimmed_cmd = raw.command.trim();
    let command = if trimmed_cmd.is_empty() {
        raw.agent_preset.default_command().to_owned()
    } else {
        trimmed_cmd.to_owned()
    };

    if raw.enabled && command.is_empty() {
        return Err(CoreError::InvalidInput(
            "ACP command must not be empty when ACP is enabled".to_owned(),
        ));
    }
    if !command.is_empty() {
        validate_no_control_chars("command", &command)?;
    }

    let mut clean_args = Vec::with_capacity(raw.args.len());
    for arg in &raw.args {
        let trimmed = arg.trim();
        if trimmed.is_empty() {
            continue;
        }
        validate_no_control_chars("args", trimmed)?;
        clean_args.push(trimmed.to_owned());
    }

    let working_dir = match raw
        .working_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(dir) => {
            validate_no_control_chars("workingDir", dir)?;
            Some(dir.to_owned())
        }
        None => None,
    };

    let prompt_chars = raw.system_prompt.chars().count();
    if prompt_chars > MAX_ACP_SYSTEM_PROMPT_CHARS {
        return Err(CoreError::InvalidInput(format!(
            "ACP systemPrompt exceeds {MAX_ACP_SYSTEM_PROMPT_CHARS} characters"
        )));
    }
    if raw.system_prompt.contains('\0') {
        return Err(CoreError::InvalidInput(
            "ACP systemPrompt must not contain NUL bytes".to_owned(),
        ));
    }

    Ok(AcpConfigDto {
        enabled: raw.enabled,
        agent_preset: raw.agent_preset,
        command,
        args: clean_args,
        working_dir,
        system_prompt: raw.system_prompt.clone(),
        forward_analyzed_notifications: raw.forward_analyzed_notifications,
        forward_every_message_update: raw.forward_every_message_update,
        allow_verification_codes: raw.allow_verification_codes,
    })
}

/// Fail-closed privacy & routing filter deciding whether an email event should
/// be forwarded to the configured ACP agent.
///
/// Verification codes (`has_otp == true` or `category_id == "verification"`)
/// are strictly blocked unless `config.allow_verification_codes` is `true`.
pub fn should_forward_to_acp(
    config: &AcpConfigDto,
    category_id: &str,
    has_otp: bool,
    is_analyzed_notification: bool,
    is_message_update: bool,
) -> bool {
    if !config.enabled {
        return false;
    }
    if !config.allow_verification_codes
        && (has_otp || category_id == "verification")
    {
        return false;
    }
    (is_analyzed_notification && config.forward_analyzed_notifications)
        || (is_message_update && config.forward_every_message_update)
}

fn validate_no_control_chars(
    field: &str,
    value: &str,
) -> Result<(), CoreError> {
    if value.contains('\0')
        || value.contains('\n')
        || value.contains('\r')
        || value.chars().any(char::is_control)
    {
        return Err(CoreError::InvalidInput(format!(
            "ACP `{field}` contains forbidden control characters"
        )));
    }
    Ok(())
}
