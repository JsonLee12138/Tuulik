//! Cross-platform MCP & Skills quick-installer backed by `ai-dock`.
//!
//! Uses [`ai_dock::AiDock`] local tool detection (`detect_cli_tools` +
//! `detect_acp_agents`) to discover installed clients on the host, and
//! `ai-dock`'s idempotent `EnvProvisioner` (`check_provision` / `provision` /
//! `unprovision`) to synchronize namespaced MCP server entries and `SKILL.md`
//! skill bundles while preserving user-managed configuration.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use ai_dock::{
    AiDock, AiRegistry, DetectOptions, InstallStatus, McpServerSpec,
    ProvisionBundle, ProvisionStatus, ProvisionTarget, SkillSpec,
};
use serde::{Deserialize, Serialize};
use tuulik_core::{MCP_TOOL_CATALOG, McpToolTier};
use tuulik_daemon::platform::DesktopOs;

use crate::cli_install::{CliInstallOs, current_cli_status_dto};

const SKILL_MD_CONTENT: &str = include_str!("../assets/mcp-plugin/SKILL.md");
const AGENTS_MD_CONTENT: &str = include_str!("../assets/mcp-plugin/AGENTS.md");

const TUULIK_NAMESPACE: &str = "tuulik";
const TUULIK_SERVER_NAME: &str = "mail";
const TUULIK_SKILL_NAME: &str = "mail";
const TUULIK_SKILL_DIR: &str = "tuulik-mail";
const TUULIK_MCP_SUBCOMMAND: &str = "mcp";

static SHARED_MCP_DOCK: OnceLock<Result<AiDock, String>> = OnceLock::new();

fn shared_mcp_dock() -> Result<&'static AiDock, String> {
    SHARED_MCP_DOCK
        .get_or_init(|| {
            AiDock::new(AiRegistry::with_builtins().build())
                .map_err(|err| format!("failed to initialize ai-dock: {err}"))
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// Integration strategy supported by an external AI agent client.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum McpIntegrationMode {
    /// Client supports native plugin/extension or rule-bundled skill folders
    /// containing BOTH MCP registration and skills/rules.
    Plugin,
    /// Client supports MCP configuration plus a standalone `SKILL.md` or
    /// steering markdown file.
    McpAndSkill,
    /// Client consumes MCP server configuration only.
    McpConfig,
}

/// Installation and detection state for one supported AI agent client.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpIntegrationItemDto {
    pub id: String,
    pub name: String,
    pub mode: McpIntegrationMode,
    pub detected: bool,
    pub installed: bool,
    pub config_path: String,
    pub plugin_path: Option<String>,
    pub command_preview: String,
}

/// Metadata for one Tuulik MCP tool exposed in the settings UI.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolInfoDto {
    pub name: String,
    pub tier: McpToolTier,
    pub description: String,
}

/// Complete MCP/plugin integration catalog for the host platform.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpIntegrationsListDto {
    pub cli_installed: bool,
    pub cli_command_name: String,
    pub platform: String,
    pub items: Vec<McpIntegrationItemDto>,
    #[serde(default)]
    pub tools: Vec<McpToolInfoDto>,
}

/// Host directory inputs for path resolution (injectable in tests).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpInstallEnv {
    pub os: CliInstallOs,
    pub home_dir: PathBuf,
    pub cli_installed: bool,
    pub cli_command_name: String,
    pub cli_command_path: String,
}

impl McpInstallEnv {
    /// Resolve host directories and CLI status for the running OS.
    ///
    /// # Errors
    /// Returns an error if the user home directory cannot be determined.
    pub fn current() -> Result<Self, String> {
        let os = CliInstallOs::from(DesktopOs::current());
        let home_dir = std::env::home_dir()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or_else(|| {
                "cannot resolve user home directory for MCP installation"
                    .to_owned()
            })?;
        let cli_status = current_cli_status_dto().ok();
        let cli_installed =
            cli_status.as_ref().is_some_and(|status| status.installed);
        let cli_command_name = cli_status
            .as_ref()
            .map(|status| status.command_name.clone())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| "tuulik".to_owned());
        let cli_command_path = cli_status
            .and_then(|status| {
                if status.installed {
                    status.install_path
                } else {
                    None
                }
            })
            .filter(|path| !path.trim().is_empty())
            .unwrap_or_else(|| cli_command_name.clone());

        Ok(Self {
            os,
            home_dir,
            cli_installed,
            cli_command_name,
            cli_command_path,
        })
    }
}

struct McpTargetDescriptor {
    canonical_id: &'static str,
    fallback_name: &'static str,
    config_rel: &'static [&'static str],
    skills_rel: &'static [&'static str],
}

/// Canonical MCP-capable client targets supported by `ai-dock::EnvProvisioner`.
const MCP_TARGETS: &[McpTargetDescriptor] = &[
    McpTargetDescriptor {
        canonical_id: "agy",
        fallback_name: "Antigravity CLI",
        config_rel: &[".gemini", "config", "mcp_config.json"],
        skills_rel: &[".gemini", "config", "skills"],
    },
    McpTargetDescriptor {
        canonical_id: "claude",
        fallback_name: "Claude Code",
        config_rel: &[".claude.json"],
        skills_rel: &[".claude", "skills"],
    },
    McpTargetDescriptor {
        canonical_id: "codex",
        fallback_name: "Codex CLI",
        config_rel: &[".codex", "config.toml"],
        skills_rel: &[".codex", "skills"],
    },
    McpTargetDescriptor {
        canonical_id: "gemini",
        fallback_name: "Gemini CLI",
        config_rel: &[".gemini", "settings.json"],
        skills_rel: &[".gemini", "skills"],
    },
    McpTargetDescriptor {
        canonical_id: "opencode",
        fallback_name: "OpenCode",
        config_rel: &[".config", "opencode", "opencode.json"],
        skills_rel: &[".config", "opencode", "skills"],
    },
    McpTargetDescriptor {
        canonical_id: "cursor",
        fallback_name: "Cursor Agent CLI",
        config_rel: &[".cursor", "mcp.json"],
        skills_rel: &[".cursor", "skills"],
    },
    McpTargetDescriptor {
        canonical_id: "kiro",
        fallback_name: "Kiro CLI",
        config_rel: &[".kiro", "settings", "mcp.json"],
        skills_rel: &[".kiro", "skills"],
    },
    McpTargetDescriptor {
        canonical_id: "trae",
        fallback_name: "Trae CLI",
        config_rel: &[".trae", "traecli.toml"],
        skills_rel: &[".trae", "skills"],
    },
    McpTargetDescriptor {
        canonical_id: "codebuddy",
        fallback_name: "CodeBuddy",
        config_rel: &[".codebuddy", ".mcp.json"],
        skills_rel: &[".codebuddy", "skills"],
    },
    McpTargetDescriptor {
        canonical_id: "workbuddy",
        fallback_name: "WorkBuddy",
        config_rel: &[".workbuddy", "mcp.json"],
        skills_rel: &[".workbuddy", "skills"],
    },
    McpTargetDescriptor {
        canonical_id: "kimi",
        fallback_name: "Kimi Code CLI",
        config_rel: &[".kimi-code", "mcp.json"],
        skills_rel: &[".kimi-code", "skills"],
    },
    McpTargetDescriptor {
        canonical_id: "qwen",
        fallback_name: "Qwen Code",
        config_rel: &[".qwen", "settings.json"],
        skills_rel: &[".qwen", "skills"],
    },
    McpTargetDescriptor {
        canonical_id: "qoder",
        fallback_name: "Qoder CLI",
        config_rel: &[".qoder", "settings.json"],
        skills_rel: &[".qoder", "skills"],
    },
    McpTargetDescriptor {
        canonical_id: "iflow",
        fallback_name: "iFlow CLI",
        config_rel: &[".iflow", "settings.json"],
        skills_rel: &[".iflow", "skills"],
    },
    McpTargetDescriptor {
        canonical_id: "copilot",
        fallback_name: "GitHub Copilot CLI",
        config_rel: &[".copilot", "mcp-config.json"],
        skills_rel: &[".copilot", "skills"],
    },
    McpTargetDescriptor {
        canonical_id: "cline",
        fallback_name: "Cline CLI",
        config_rel: &[".cline", "data", "settings", "cline_mcp_settings.json"],
        skills_rel: &[".cline", "skills"],
    },
];

fn canonical_client_id(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "claude-code" | "claude" => "claude".to_owned(),
        "gemini-cli" | "gemini" => "gemini".to_owned(),
        "workbuddy" => "workbuddy".to_owned(),
        "codebuddy" => "codebuddy".to_owned(),
        "traecli" | "trae" => "trae".to_owned(),
        "qodercli" | "qoder" => "qoder".to_owned(),
        other => other.to_owned(),
    }
}

fn find_target_descriptor(
    client_id: &str,
) -> Result<&'static McpTargetDescriptor, String> {
    let canonical = canonical_client_id(client_id);
    MCP_TARGETS
        .iter()
        .find(|desc| desc.canonical_id == canonical)
        .ok_or_else(|| {
            format!("unsupported MCP integration client: {client_id}")
        })
}

fn join_segments(base: &Path, segments: &[&str]) -> PathBuf {
    let mut out = base.to_path_buf();
    for seg in segments {
        out.push(seg);
    }
    out
}

fn extract_skill_description_and_body(raw: &str) -> (String, String) {
    let normalized = raw.replace("\r\n", "\n");
    let fallback_desc = "Manage local encrypted emails, categories, and triage rules via Tuulik MCP.".to_owned();
    let Some(after_open) = normalized.strip_prefix("---\n") else {
        return (fallback_desc, normalized);
    };
    let Some(close_idx) = after_open.find("\n---\n") else {
        return (fallback_desc, normalized);
    };
    let frontmatter = &after_open[..close_idx];
    let body = after_open[close_idx + 5..].trim_start().to_owned();
    let description = frontmatter
        .lines()
        .find_map(|line| line.strip_prefix("description:"))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or(fallback_desc, str::to_owned);
    (description, body)
}

fn build_tuulik_bundle(env: &McpInstallEnv) -> ProvisionBundle {
    let (description, body) =
        extract_skill_description_and_body(SKILL_MD_CONTENT);
    let mut skill = SkillSpec::inline(TUULIK_SKILL_NAME, description, body);
    skill.resources.push((
        "references/AGENTS.md".to_owned(),
        AGENTS_MD_CONTENT.to_owned(),
    ));

    ProvisionBundle::new(TUULIK_NAMESPACE)
        .with_mcp_server(McpServerSpec::stdio(
            TUULIK_SERVER_NAME,
            &env.cli_command_path,
            [TUULIK_MCP_SUBCOMMAND],
        ))
        .with_skill(skill)
}

fn resolve_provision_target(
    dock: &AiDock,
    canonical_id: &str,
    home_dir: &Path,
) -> ProvisionTarget {
    if canonical_id == "workbuddy" {
        ProvisionTarget::app("workbuddy").with_home_override(home_dir)
    } else if dock.registry().cli_spec(canonical_id).is_some() {
        ProvisionTarget::cli(canonical_id).with_home_override(home_dir)
    } else {
        ProvisionTarget::acp(canonical_id).with_home_override(home_dir)
    }
}

fn resolve_display_name(dock: &AiDock, desc: &McpTargetDescriptor) -> String {
    dock.registry()
        .cli_spec(desc.canonical_id)
        .map(|spec| spec.display_name.clone())
        .or_else(|| {
            dock.registry()
                .acp_spec(desc.canonical_id)
                .map(|spec| spec.display_name.clone())
        })
        .unwrap_or_else(|| desc.fallback_name.to_owned())
}

fn build_item_dto(
    dock: &AiDock,
    desc: &McpTargetDescriptor,
    env: &McpInstallEnv,
    detected: bool,
    installed: bool,
    command_preview: &str,
) -> McpIntegrationItemDto {
    let config_path = if desc.canonical_id == "opencode" {
        let oc_dir = env.home_dir.join(".config").join("opencode");
        let jsonc_path = oc_dir.join("opencode.jsonc");
        let json_path = oc_dir.join("opencode.json");
        if jsonc_path.exists() && !json_path.exists() {
            jsonc_path
        } else {
            json_path
        }
    } else {
        join_segments(&env.home_dir, desc.config_rel)
    };
    let skill_dir =
        join_segments(&env.home_dir, desc.skills_rel).join(TUULIK_SKILL_DIR);

    McpIntegrationItemDto {
        id: desc.canonical_id.to_owned(),
        name: resolve_display_name(dock, desc),
        mode: McpIntegrationMode::McpAndSkill,
        detected,
        installed,
        config_path: config_path.display().to_string(),
        plugin_path: Some(skill_dir.display().to_string()),
        command_preview: command_preview.to_owned(),
    }
}

async fn detect_installed_client_ids(
    dock: &AiDock,
    home_dir: &Path,
) -> BTreeSet<String> {
    let opts = DetectOptions {
        check_version: false,
        concurrency: 6,
        extra_paths: Vec::new(),
        cancel: None,
        timeout: Duration::from_secs(3),
    };
    let (cli_reports, acp_reports) = tokio::join!(
        dock.detect_cli_tools(opts.clone()),
        dock.detect_acp_agents(opts),
    );

    let mut detected = BTreeSet::new();
    for report in cli_reports.into_iter().chain(acp_reports) {
        if matches!(
            report.status,
            InstallStatus::Installed { .. }
                | InstallStatus::NeedsAdapter { .. }
        ) {
            detected.insert(canonical_client_id(&report.spec_id));
        }
    }
    if home_dir.join(".workbuddy").is_dir() {
        detected.insert("workbuddy".to_owned());
    }
    detected
}

/// Probe host detection & `ai-dock` provisioning status, returning only
/// clients that are either detected on the host or already provisioned.
pub async fn list_mcp_integrations() -> Result<McpIntegrationsListDto, String> {
    let env = McpInstallEnv::current()?;
    list_mcp_integrations_with_env(&env, None).await
}

/// Probe detection & provisioning status using a supplied [`McpInstallEnv`]
/// (and optional synthetic detected-ID set for deterministic tests).
pub async fn list_mcp_integrations_with_env(
    env: &McpInstallEnv,
    detected_override: Option<&BTreeSet<String>>,
) -> Result<McpIntegrationsListDto, String> {
    let dock = shared_mcp_dock()?;
    let owned_detected;
    let detected_set = if let Some(explicit) = detected_override {
        explicit
    } else {
        owned_detected = detect_installed_client_ids(dock, &env.home_dir).await;
        &owned_detected
    };

    let bundle = build_tuulik_bundle(env);
    let command_preview =
        format!("{} {TUULIK_MCP_SUBCOMMAND}", env.cli_command_path);
    let mut items = Vec::new();

    for desc in MCP_TARGETS {
        let detected = detected_set.contains(desc.canonical_id);
        let target =
            resolve_provision_target(dock, desc.canonical_id, &env.home_dir);
        let installed = matches!(
            dock.check_provision(&target, &bundle).await,
            Ok(ProvisionStatus::Ready | ProvisionStatus::Outdated)
        );
        if detected || installed {
            items.push(build_item_dto(
                dock,
                desc,
                env,
                detected,
                installed,
                &command_preview,
            ));
        }
    }

    let tools = MCP_TOOL_CATALOG
        .iter()
        .map(|spec| McpToolInfoDto {
            name: spec.name.to_owned(),
            tier: spec.tier,
            description: spec.description.to_owned(),
        })
        .collect();

    Ok(McpIntegrationsListDto {
        cli_installed: env.cli_installed,
        cli_command_name: env.cli_command_name.clone(),
        platform: env.os.as_str().to_owned(),
        items,
        tools,
    })
}

async fn finalize_mcp_item(
    dock: &AiDock,
    desc: &McpTargetDescriptor,
    env: &McpInstallEnv,
    target: &ProvisionTarget,
    bundle: &ProvisionBundle,
    detected_override: Option<bool>,
) -> McpIntegrationItemDto {
    let installed = matches!(
        dock.check_provision(target, bundle).await,
        Ok(ProvisionStatus::Ready | ProvisionStatus::Outdated)
    );
    let detected = if let Some(val) = detected_override {
        val
    } else {
        detect_installed_client_ids(dock, &env.home_dir)
            .await
            .contains(desc.canonical_id)
    };
    let preview = format!("{} {TUULIK_MCP_SUBCOMMAND}", env.cli_command_path);
    build_item_dto(dock, desc, env, detected, installed, &preview)
}

/// Provision Tuulik's MCP server entry and skill bundle into `client_id` via
/// `ai-dock`.
pub async fn install_mcp_integration(
    client_id: &str,
) -> Result<McpIntegrationItemDto, String> {
    let env = McpInstallEnv::current()?;
    install_mcp_integration_with_env(client_id, &env, None).await
}

/// Provision using a supplied [`McpInstallEnv`].
pub async fn install_mcp_integration_with_env(
    client_id: &str,
    env: &McpInstallEnv,
    detected_override: Option<bool>,
) -> Result<McpIntegrationItemDto, String> {
    let dock = shared_mcp_dock()?;
    let desc = find_target_descriptor(client_id)?;
    let target =
        resolve_provision_target(dock, desc.canonical_id, &env.home_dir);
    let bundle = build_tuulik_bundle(env);

    dock.provision(&target, &bundle).await.map_err(|err| {
        format!("failed to install MCP for {client_id}: {err}")
    })?;

    Ok(
        finalize_mcp_item(dock, desc, env, &target, &bundle, detected_override)
            .await,
    )
}

/// Remove Tuulik's provisioned MCP server entry and skill bundle for
/// `client_id` via `ai-dock`.
pub async fn uninstall_mcp_integration(
    client_id: &str,
) -> Result<McpIntegrationItemDto, String> {
    let env = McpInstallEnv::current()?;
    uninstall_mcp_integration_with_env(client_id, &env, None).await
}

/// Remove using a supplied [`McpInstallEnv`].
pub async fn uninstall_mcp_integration_with_env(
    client_id: &str,
    env: &McpInstallEnv,
    detected_override: Option<bool>,
) -> Result<McpIntegrationItemDto, String> {
    let dock = shared_mcp_dock()?;
    let desc = find_target_descriptor(client_id)?;
    let target =
        resolve_provision_target(dock, desc.canonical_id, &env.home_dir);
    let bundle = build_tuulik_bundle(env);

    dock.unprovision(&target, TUULIK_NAMESPACE)
        .await
        .map_err(|err| {
            format!("failed to uninstall MCP for {client_id}: {err}")
        })?;

    Ok(
        finalize_mcp_item(dock, desc, env, &target, &bundle, detected_override)
            .await,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::fs;
    use tempfile::tempdir;

    fn test_env(os: CliInstallOs, root: &Path) -> McpInstallEnv {
        McpInstallEnv {
            os,
            home_dir: root.to_path_buf(),
            cli_installed: true,
            cli_command_name: "tuulik".to_owned(),
            cli_command_path: "/usr/local/bin/tuulik".to_owned(),
        }
    }

    #[tokio::test]
    async fn lists_only_detected_or_already_provisioned_clients() {
        let tmp = tempdir().expect("tempdir");
        let env = test_env(CliInstallOs::MacOs, tmp.path());

        let mut detected = BTreeSet::new();
        detected.insert("agy".to_owned());
        detected.insert("claude".to_owned());

        // Provision `gemini` even though it's not in `detected`: already-provisioned
        // integrations remain visible while undetected uninstalled clients stay hidden.
        install_mcp_integration_with_env("gemini", &env, Some(false))
            .await
            .expect("install gemini");

        let list = list_mcp_integrations_with_env(&env, Some(&detected))
            .await
            .expect("list integrations");
        let ids: Vec<&str> =
            list.items.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, vec!["agy", "claude", "gemini"]);
        assert!(
            list.items
                .iter()
                .find(|i| i.id == "agy")
                .is_some_and(|i| i.detected && !i.installed)
        );
        assert!(
            list.items
                .iter()
                .find(|i| i.id == "gemini")
                .is_some_and(|i| !i.detected && i.installed)
        );
        assert_eq!(list.tools.len(), MCP_TOOL_CATALOG.len());
    }

    #[tokio::test]
    async fn provisions_and_unprovisions_json_targets_idempotently() {
        let tmp = tempdir().expect("tempdir");
        let env = test_env(CliInstallOs::MacOs, tmp.path());

        // Seed existing user config for claude and opencode to verify preservation.
        let claude_path = tmp.path().join(".claude.json");
        fs::write(
            &claude_path,
            serde_json::to_string_pretty(&serde_json::json!({
                "theme": "dark",
                "mcpServers": {
                    "otherTool": { "command": "other", "args": ["serve"] }
                }
            }))
            .unwrap(),
        )
        .expect("seed claude json");

        let opencode_path = tmp.path().join(".config/opencode/opencode.json");
        fs::create_dir_all(opencode_path.parent().unwrap())
            .expect("mkdir opencode");
        fs::write(
            &opencode_path,
            serde_json::to_string_pretty(&serde_json::json!({
                "model": "sonnet",
                "mcp": {
                    "servers": {
                        "otherTool": { "type": "local", "command": ["other"] }
                    }
                }
            }))
            .unwrap(),
        )
        .expect("seed opencode json");

        for client_id in [
            "agy",
            "claude-code",
            "gemini-cli",
            "opencode",
            "cline",
            "codebuddy",
            "workbuddy",
        ] {
            let installed =
                install_mcp_integration_with_env(client_id, &env, Some(true))
                    .await
                    .expect("install");
            assert!(installed.installed, "{client_id} should be installed");
            if client_id == "codebuddy" {
                assert_eq!(
                    PathBuf::from(&installed.config_path),
                    tmp.path().join(".codebuddy/.mcp.json")
                );
            } else if client_id == "workbuddy" {
                assert_eq!(
                    PathBuf::from(&installed.config_path),
                    tmp.path().join(".workbuddy/mcp.json")
                );
            }
            assert!(PathBuf::from(&installed.config_path).is_file());
            let skill_dir = PathBuf::from(
                installed.plugin_path.as_deref().expect("skill path"),
            );
            assert!(skill_dir.join("SKILL.md").is_file());
            assert!(skill_dir.join("references/AGENTS.md").is_file());

            // Idempotent re-provision.
            let again =
                install_mcp_integration_with_env(client_id, &env, Some(true))
                    .await
                    .expect("reinstall");
            assert!(again.installed);

            let uninstalled =
                uninstall_mcp_integration_with_env(client_id, &env, Some(true))
                    .await
                    .expect("uninstall");
            assert!(!uninstalled.installed);
            assert!(!skill_dir.exists());
        }

        let claude_after: Value = serde_json::from_str(
            &fs::read_to_string(&claude_path).expect("read claude"),
        )
        .expect("parse claude");
        assert_eq!(claude_after["theme"], "dark");
        assert!(claude_after["mcpServers"]["otherTool"].is_object());
        assert!(claude_after["mcpServers"].get("tuulik__mail").is_none());

        let opencode_after: Value = serde_json::from_str(
            &fs::read_to_string(&opencode_path).expect("read opencode"),
        )
        .expect("parse opencode");
        assert_eq!(opencode_after["model"], "sonnet");
        assert!(opencode_after["mcp"]["servers"]["otherTool"].is_object());
        assert!(
            opencode_after["mcp"]["servers"]
                .get("tuulik__mail")
                .is_none()
        );
    }

    #[tokio::test]
    async fn codex_toml_provision_preserves_comments_and_other_servers() {
        let tmp = tempdir().expect("tempdir");
        let env = test_env(CliInstallOs::MacOs, tmp.path());

        let codex_dir = tmp.path().join(".codex");
        fs::create_dir_all(&codex_dir).expect("mkdir .codex");
        let config_path = codex_dir.join("config.toml");
        let seed_toml = "\
# Keep comment
model = \"gpt-5\"

[mcp_servers.context7]
command = \"npx\"
args = [\"-y\", \"@upstash/context7-mcp\"]
";
        fs::write(&config_path, seed_toml).expect("seed toml");

        let installed =
            install_mcp_integration_with_env("codex", &env, Some(true))
                .await
                .expect("install codex");
        assert!(installed.installed);

        let mid = fs::read_to_string(&config_path).expect("read mid");
        assert!(mid.contains("[mcp_servers.tuulik__mail]"));
        assert!(mid.contains("/usr/local/bin/tuulik"));
        assert!(mid.contains("[mcp_servers.context7]"));

        let uninstalled =
            uninstall_mcp_integration_with_env("codex", &env, Some(true))
                .await
                .expect("uninstall codex");
        assert!(!uninstalled.installed);

        let after = fs::read_to_string(&config_path).expect("read after");
        assert!(!after.contains("tuulik__mail"));
        assert!(after.contains("# Keep comment"));
        assert!(after.contains("[mcp_servers.context7]"));
    }

    #[tokio::test]
    async fn rejects_invalid_json_without_overwriting_user_file() {
        let tmp = tempdir().expect("tempdir");
        let env = test_env(CliInstallOs::MacOs, tmp.path());

        let cursor_dir = tmp.path().join(".cursor");
        fs::create_dir_all(&cursor_dir).expect("mkdir .cursor");
        let mcp_json = cursor_dir.join("mcp.json");
        let broken = "{ \"mcpServers\": [ unclosed\n";
        fs::write(&mcp_json, broken).expect("seed broken json");

        let err = install_mcp_integration_with_env("cursor", &env, Some(true))
            .await
            .expect_err("broken JSON must fail");
        assert!(err.contains("invalid JSON"));
        assert_eq!(
            fs::read_to_string(&mcp_json).expect("read broken back"),
            broken
        );
    }
}
