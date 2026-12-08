//! Tri-platform MCP & plugin/skill quick-installer for external AI agents.
//!
//! Tier 1 (`Plugin`) clients receive self-contained or dual-registered plugin
//! bundles containing BOTH MCP server declarations (`mcp_config.json` /
//! `.mcp.json` / `gemini-extension.json` / `.claude-plugin/plugin.json` /
//! `.codex-plugin/plugin.json` / `.codebuddy-plugin/plugin.json`) AND
//! `SKILL.md` / rule prompts. Tier 2 (`McpAndSkill`) installs MCP config plus
//! standalone skill / steering documents. Tier 3 (`McpConfig`) merges only the
//! client's native MCP server configuration losslessly.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tuulik_core::{MCP_TOOL_CATALOG, McpToolTier, write_atomic_private};

use crate::cli_install::{CliInstallOs, current_cli_status_dto};
use tuulik_daemon::platform::DesktopOs;

const SKILL_MD_CONTENT: &str = include_str!("../assets/mcp-plugin/SKILL.md");
const AGENTS_MD_CONTENT: &str = include_str!("../assets/mcp-plugin/AGENTS.md");

const TUULIK_SERVER_KEY: &str = "tuulik";
const TUULIK_MCP_SUBCOMMAND: &str = "mcp";
const TUULIK_TOML_SECTION_HEADER: &str = "[mcp_servers.tuulik]";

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

/// Host directory inputs for tri-platform path resolution (injectable in tests).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpInstallEnv {
    pub os: CliInstallOs,
    pub home_dir: PathBuf,
    pub app_config_dir: PathBuf,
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
        let app_config_dir = resolve_app_config_dir(os, &home_dir);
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
            app_config_dir,
            cli_installed,
            cli_command_name,
            cli_command_path,
        })
    }
}

fn resolve_app_config_dir(os: CliInstallOs, home: &Path) -> PathBuf {
    match os {
        CliInstallOs::MacOs => home.join("Library/Application Support"),
        CliInstallOs::Linux => std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| home.join(".config")),
        CliInstallOs::Windows => std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| home.join("AppData/Roaming")),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConfigFormat {
    JsonStandard(&'static [&'static str]),
    JsonVsCodeServers,
    JsonOpenCodeLocal,
    JsonZedContextServers,
    TomlCodexSection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PluginLayout {
    None,
    AgyPluginBundle,
    ClaudeCodeSkillPlugin,
    CodexSkillBundle,
    CursorSkillAndRule,
    CodeBuddyPluginBundle,
    GeminiCliExtension,
    SimpleSkillOnly,
    KiroPowerAndSteering,
}

struct ClientSpec {
    id: &'static str,
    name: &'static str,
    mode: McpIntegrationMode,
    format: ConfigFormat,
    plugin_layout: PluginLayout,
    self_contained_plugin_config: bool,
}

const CLIENT_SPECS: &[ClientSpec] = &[
    ClientSpec {
        id: "agy",
        name: "Antigravity (AGY)",
        mode: McpIntegrationMode::Plugin,
        format: ConfigFormat::JsonStandard(&["mcpServers"]),
        plugin_layout: PluginLayout::AgyPluginBundle,
        self_contained_plugin_config: true,
    },
    ClientSpec {
        id: "claude-code",
        name: "Claude Code",
        mode: McpIntegrationMode::Plugin,
        format: ConfigFormat::JsonStandard(&["mcpServers"]),
        plugin_layout: PluginLayout::ClaudeCodeSkillPlugin,
        self_contained_plugin_config: false,
    },
    ClientSpec {
        id: "codex",
        name: "OpenAI Codex CLI",
        mode: McpIntegrationMode::Plugin,
        format: ConfigFormat::TomlCodexSection,
        plugin_layout: PluginLayout::CodexSkillBundle,
        self_contained_plugin_config: false,
    },
    ClientSpec {
        id: "cursor",
        name: "Cursor",
        mode: McpIntegrationMode::Plugin,
        format: ConfigFormat::JsonStandard(&["mcpServers"]),
        plugin_layout: PluginLayout::CursorSkillAndRule,
        self_contained_plugin_config: false,
    },
    ClientSpec {
        id: "codebuddy",
        name: "CodeBuddy",
        mode: McpIntegrationMode::Plugin,
        format: ConfigFormat::JsonStandard(&["mcpServers"]),
        plugin_layout: PluginLayout::CodeBuddyPluginBundle,
        self_contained_plugin_config: false,
    },
    ClientSpec {
        id: "gemini-cli",
        name: "Gemini CLI",
        mode: McpIntegrationMode::Plugin,
        format: ConfigFormat::JsonStandard(&["mcpServers"]),
        plugin_layout: PluginLayout::GeminiCliExtension,
        self_contained_plugin_config: true,
    },
    ClientSpec {
        id: "trae",
        name: "Trae",
        mode: McpIntegrationMode::McpAndSkill,
        format: ConfigFormat::JsonStandard(&["mcpServers"]),
        plugin_layout: PluginLayout::SimpleSkillOnly,
        self_contained_plugin_config: false,
    },
    ClientSpec {
        id: "kiro",
        name: "Kiro",
        mode: McpIntegrationMode::McpAndSkill,
        format: ConfigFormat::JsonStandard(&["mcpServers"]),
        plugin_layout: PluginLayout::KiroPowerAndSteering,
        self_contained_plugin_config: false,
    },
    ClientSpec {
        id: "claude-desktop",
        name: "Claude Desktop",
        mode: McpIntegrationMode::McpConfig,
        format: ConfigFormat::JsonStandard(&["mcpServers"]),
        plugin_layout: PluginLayout::None,
        self_contained_plugin_config: false,
    },
    ClientSpec {
        id: "windsurf",
        name: "Windsurf",
        mode: McpIntegrationMode::McpConfig,
        format: ConfigFormat::JsonStandard(&["mcpServers"]),
        plugin_layout: PluginLayout::None,
        self_contained_plugin_config: false,
    },
    ClientSpec {
        id: "opencode",
        name: "OpenCode",
        mode: McpIntegrationMode::McpConfig,
        format: ConfigFormat::JsonOpenCodeLocal,
        plugin_layout: PluginLayout::None,
        self_contained_plugin_config: false,
    },
    ClientSpec {
        id: "vscode",
        name: "VS Code",
        mode: McpIntegrationMode::McpConfig,
        format: ConfigFormat::JsonVsCodeServers,
        plugin_layout: PluginLayout::None,
        self_contained_plugin_config: false,
    },
    ClientSpec {
        id: "zed",
        name: "Zed",
        mode: McpIntegrationMode::McpConfig,
        format: ConfigFormat::JsonZedContextServers,
        plugin_layout: PluginLayout::None,
        self_contained_plugin_config: false,
    },
];

struct ResolvedClientPaths {
    detect_paths: Vec<PathBuf>,
    config_path: PathBuf,
    plugin_dir: Option<PathBuf>,
    companion_doc_path: Option<PathBuf>,
    legacy_mcp_cleanup_paths: Vec<PathBuf>,
    legacy_dirs_cleanup: Vec<PathBuf>,
    legacy_files_cleanup: Vec<PathBuf>,
}

fn xdg_or_dot_config(env: &McpInstallEnv) -> PathBuf {
    match env.os {
        CliInstallOs::MacOs => env.home_dir.join(".config"),
        CliInstallOs::Linux | CliInstallOs::Windows => {
            env.app_config_dir.clone()
        }
    }
}

fn resolve_client_paths(
    spec: &ClientSpec,
    env: &McpInstallEnv,
) -> ResolvedClientPaths {
    let home = &env.home_dir;
    let app_cfg = &env.app_config_dir;
    let xdg_cfg = xdg_or_dot_config(env);

    match spec.id {
        "agy" => {
            let gemini_dir = home.join(".gemini");
            let agy_dir = gemini_dir.join("antigravity");
            let plugin_dir = gemini_dir.join("config/plugins/tuulik");
            ResolvedClientPaths {
                detect_paths: vec![agy_dir.clone(), gemini_dir],
                config_path: plugin_dir.join("mcp_config.json"),
                legacy_mcp_cleanup_paths: vec![agy_dir.join("mcp_config.json")],
                legacy_files_cleanup: vec![plugin_dir.join("AGENTS.md")],
                plugin_dir: Some(plugin_dir),
                companion_doc_path: None,
                legacy_dirs_cleanup: Vec::new(),
            }
        }
        "claude-code" => {
            let claude_dir = home.join(".claude");
            let claude_json = home.join(".claude.json");
            ResolvedClientPaths {
                detect_paths: vec![claude_dir.clone(), claude_json.clone()],
                config_path: claude_json,
                plugin_dir: Some(claude_dir.join("skills/tuulik")),
                companion_doc_path: None,
                legacy_mcp_cleanup_paths: Vec::new(),
                legacy_dirs_cleanup: Vec::new(),
                legacy_files_cleanup: Vec::new(),
            }
        }
        "codex" => {
            let codex_dir = home.join(".codex");
            ResolvedClientPaths {
                detect_paths: vec![codex_dir.clone()],
                config_path: codex_dir.join("config.toml"),
                plugin_dir: Some(codex_dir.join("skills/tuulik")),
                companion_doc_path: None,
                legacy_mcp_cleanup_paths: Vec::new(),
                legacy_dirs_cleanup: Vec::new(),
                legacy_files_cleanup: Vec::new(),
            }
        }
        "cursor" => {
            let cursor_dir = home.join(".cursor");
            ResolvedClientPaths {
                detect_paths: vec![cursor_dir.clone(), app_cfg.join("Cursor")],
                config_path: cursor_dir.join("mcp.json"),
                plugin_dir: Some(cursor_dir.join("skills/tuulik")),
                companion_doc_path: Some(cursor_dir.join("rules/tuulik.mdc")),
                legacy_mcp_cleanup_paths: Vec::new(),
                legacy_dirs_cleanup: Vec::new(),
                legacy_files_cleanup: Vec::new(),
            }
        }
        "codebuddy" => {
            let cb_dir = home.join(".codebuddy");
            ResolvedClientPaths {
                detect_paths: vec![cb_dir.clone(), app_cfg.join("CodeBuddy")],
                config_path: cb_dir.join("mcp.json"),
                plugin_dir: Some(cb_dir.join("skills/tuulik")),
                companion_doc_path: None,
                legacy_mcp_cleanup_paths: Vec::new(),
                legacy_dirs_cleanup: Vec::new(),
                legacy_files_cleanup: Vec::new(),
            }
        }
        "gemini-cli" => {
            let gemini_dir = home.join(".gemini");
            let ext_dir = gemini_dir.join("extensions/tuulik");
            ResolvedClientPaths {
                detect_paths: vec![gemini_dir.clone()],
                config_path: ext_dir.join("gemini-extension.json"),
                plugin_dir: Some(ext_dir),
                companion_doc_path: None,
                legacy_mcp_cleanup_paths: vec![
                    gemini_dir.join("settings.json"),
                ],
                legacy_dirs_cleanup: vec![gemini_dir.join("skills/tuulik")],
                legacy_files_cleanup: Vec::new(),
            }
        }
        "trae" => {
            let trae_app = app_cfg.join("Trae");
            let trae_home = home.join(".trae");
            ResolvedClientPaths {
                detect_paths: vec![trae_app.clone(), trae_home.clone()],
                config_path: trae_home.join("mcp.json"),
                plugin_dir: Some(trae_home.join("skills/tuulik")),
                companion_doc_path: None,
                legacy_mcp_cleanup_paths: vec![trae_app.join("User/mcp.json")],
                legacy_dirs_cleanup: Vec::new(),
                legacy_files_cleanup: Vec::new(),
            }
        }
        "kiro" => {
            let kiro_home = home.join(".kiro");
            ResolvedClientPaths {
                detect_paths: vec![kiro_home.clone(), app_cfg.join("Kiro")],
                config_path: kiro_home.join("settings/mcp.json"),
                plugin_dir: Some(kiro_home.join("skills/tuulik")),
                companion_doc_path: Some(kiro_home.join("steering/tuulik.md")),
                legacy_mcp_cleanup_paths: Vec::new(),
                legacy_dirs_cleanup: vec![kiro_home.join("steering/tuulik")],
                legacy_files_cleanup: Vec::new(),
            }
        }
        "claude-desktop" => {
            let claude_app = app_cfg.join("Claude");
            ResolvedClientPaths {
                detect_paths: vec![claude_app.clone()],
                config_path: claude_app.join("claude_desktop_config.json"),
                plugin_dir: None,
                companion_doc_path: None,
                legacy_mcp_cleanup_paths: Vec::new(),
                legacy_dirs_cleanup: Vec::new(),
                legacy_files_cleanup: Vec::new(),
            }
        }
        "windsurf" => {
            let ws_dir = home.join(".codeium/windsurf");
            ResolvedClientPaths {
                detect_paths: vec![
                    ws_dir.clone(),
                    home.join(".codeium"),
                    app_cfg.join("Windsurf"),
                ],
                config_path: ws_dir.join("mcp_config.json"),
                plugin_dir: None,
                companion_doc_path: None,
                legacy_mcp_cleanup_paths: Vec::new(),
                legacy_dirs_cleanup: Vec::new(),
                legacy_files_cleanup: Vec::new(),
            }
        }
        "opencode" => {
            let oc_dir = xdg_cfg.join("opencode");
            ResolvedClientPaths {
                detect_paths: vec![oc_dir.clone()],
                config_path: oc_dir.join("opencode.json"),
                plugin_dir: None,
                companion_doc_path: None,
                legacy_mcp_cleanup_paths: Vec::new(),
                legacy_dirs_cleanup: Vec::new(),
                legacy_files_cleanup: Vec::new(),
            }
        }
        "vscode" => {
            let code_app = app_cfg.join("Code");
            ResolvedClientPaths {
                detect_paths: vec![code_app.clone()],
                config_path: code_app.join("User/mcp.json"),
                plugin_dir: None,
                companion_doc_path: None,
                legacy_mcp_cleanup_paths: Vec::new(),
                legacy_dirs_cleanup: Vec::new(),
                legacy_files_cleanup: Vec::new(),
            }
        }
        "zed" => {
            let zed_dir = match env.os {
                CliInstallOs::Windows => app_cfg.join("Zed"),
                CliInstallOs::MacOs | CliInstallOs::Linux => {
                    xdg_cfg.join("zed")
                }
            };
            ResolvedClientPaths {
                detect_paths: vec![zed_dir.clone()],
                config_path: zed_dir.join("settings.json"),
                plugin_dir: None,
                companion_doc_path: None,
                legacy_mcp_cleanup_paths: Vec::new(),
                legacy_dirs_cleanup: Vec::new(),
                legacy_files_cleanup: Vec::new(),
            }
        }
        _ => unreachable!("all client specs are exhaustively matched"),
    }
}

/// Probe detection & installation status for all 13 supported clients.
///
/// # Errors
/// Returns an error if the host environment cannot be resolved.
pub fn list_mcp_integrations() -> Result<McpIntegrationsListDto, String> {
    let env = McpInstallEnv::current()?;
    Ok(list_mcp_integrations_with_env(&env))
}

/// Probe detection & installation status using a supplied [`McpInstallEnv`].
pub fn list_mcp_integrations_with_env(
    env: &McpInstallEnv,
) -> McpIntegrationsListDto {
    let command_preview =
        format!("{} {TUULIK_MCP_SUBCOMMAND}", env.cli_command_path);
    let items = CLIENT_SPECS
        .iter()
        .map(|spec| build_item_dto(spec, env, &command_preview))
        .collect();
    let tools = MCP_TOOL_CATALOG
        .iter()
        .map(|spec| McpToolInfoDto {
            name: spec.name.to_owned(),
            tier: spec.tier,
            description: spec.description.to_owned(),
        })
        .collect();
    McpIntegrationsListDto {
        cli_installed: env.cli_installed,
        cli_command_name: env.cli_command_name.clone(),
        platform: env.os.as_str().to_owned(),
        items,
        tools,
    }
}

/// Install or update Tuulik's MCP config and plugin/skill bundle for `client_id`.
///
/// # Errors
/// Returns an error for unknown client IDs, invalid existing JSON config files,
/// or filesystem I/O failures.
pub fn install_mcp_integration(
    client_id: &str,
) -> Result<McpIntegrationItemDto, String> {
    let env = McpInstallEnv::current()?;
    install_mcp_integration_with_env(client_id, &env)
}

/// Install or update using a supplied [`McpInstallEnv`].
///
/// # Errors
/// Returns an error for unknown client IDs, malformed configs, or I/O failures.
pub fn install_mcp_integration_with_env(
    client_id: &str,
    env: &McpInstallEnv,
) -> Result<McpIntegrationItemDto, String> {
    let spec = find_client_spec(client_id)?;
    let paths = resolve_client_paths(spec, env);

    // Strip any legacy MCP entries / skill folders before writing updated layout.
    cleanup_legacy_paths(&paths, spec.format)?;

    if !spec.self_contained_plugin_config {
        write_client_mcp_entry(
            spec,
            &paths.config_path,
            &env.cli_command_path,
        )?;
    }
    if let Some(plugin_dir) = &paths.plugin_dir {
        install_plugin_bundle(
            spec,
            plugin_dir,
            paths.companion_doc_path.as_deref(),
            &env.cli_command_path,
        )?;
    }

    let preview = format!("{} {TUULIK_MCP_SUBCOMMAND}", env.cli_command_path);
    Ok(build_item_dto(spec, env, &preview))
}

/// Remove Tuulik's MCP entry and plugin/skill bundle for `client_id`.
///
/// Preserves all unrelated client configuration keys and other MCP servers.
///
/// # Errors
/// Returns an error for unknown client IDs, malformed existing JSON files, or
/// filesystem I/O failures.
pub fn uninstall_mcp_integration(
    client_id: &str,
) -> Result<McpIntegrationItemDto, String> {
    let env = McpInstallEnv::current()?;
    uninstall_mcp_integration_with_env(client_id, &env)
}

/// Remove using a supplied [`McpInstallEnv`].
///
/// # Errors
/// Returns an error for unknown client IDs, malformed configs, or I/O failures.
pub fn uninstall_mcp_integration_with_env(
    client_id: &str,
    env: &McpInstallEnv,
) -> Result<McpIntegrationItemDto, String> {
    let spec = find_client_spec(client_id)?;
    let paths = resolve_client_paths(spec, env);

    if !spec.self_contained_plugin_config {
        remove_client_mcp_entry(spec, &paths.config_path)?;
    }
    if let Some(plugin_dir) = &paths.plugin_dir {
        remove_dir_if_exists(plugin_dir)?;
    }
    if let Some(companion) = &paths.companion_doc_path {
        remove_file_if_exists(companion)?;
    }
    cleanup_legacy_paths(&paths, spec.format)?;

    let preview = format!("{} {TUULIK_MCP_SUBCOMMAND}", env.cli_command_path);
    Ok(build_item_dto(spec, env, &preview))
}

fn cleanup_legacy_paths(
    paths: &ResolvedClientPaths,
    format: ConfigFormat,
) -> Result<(), String> {
    for legacy_mcp in &paths.legacy_mcp_cleanup_paths {
        if legacy_mcp.is_file() {
            remove_json_entry_if_valid(legacy_mcp, format);
        }
    }
    for dir in &paths.legacy_dirs_cleanup {
        remove_dir_if_exists(dir)?;
    }
    for file in &paths.legacy_files_cleanup {
        remove_file_if_exists(file)?;
    }
    Ok(())
}

fn remove_json_entry_if_valid(path: &Path, format: ConfigFormat) {
    let parent_path: &[&str] = match format {
        ConfigFormat::JsonStandard(p) => p,
        ConfigFormat::JsonVsCodeServers => &["servers"],
        ConfigFormat::JsonOpenCodeLocal => &["mcp"],
        ConfigFormat::JsonZedContextServers => &["context_servers"],
        ConfigFormat::TomlCodexSection => return,
    };
    let _ = remove_json_entry(path, parent_path);
}

fn find_client_spec(client_id: &str) -> Result<&'static ClientSpec, String> {
    CLIENT_SPECS
        .iter()
        .find(|spec| spec.id == client_id)
        .ok_or_else(|| format!("unknown MCP integration client `{client_id}`"))
}

fn build_item_dto(
    spec: &ClientSpec,
    env: &McpInstallEnv,
    command_preview: &str,
) -> McpIntegrationItemDto {
    let paths = resolve_client_paths(spec, env);
    let detected = paths.detect_paths.iter().any(|path| path.exists());
    let mcp_present = is_mcp_entry_present(spec.format, &paths.config_path);
    let plugin_present = match &paths.plugin_dir {
        None => true,
        Some(dir) => is_plugin_bundle_present(
            spec.plugin_layout,
            dir,
            paths.companion_doc_path.as_deref(),
        ),
    };

    McpIntegrationItemDto {
        id: spec.id.to_owned(),
        name: spec.name.to_owned(),
        mode: spec.mode,
        detected,
        installed: mcp_present && plugin_present,
        config_path: paths.config_path.display().to_string(),
        plugin_path: paths
            .plugin_dir
            .as_ref()
            .map(|dir| dir.display().to_string()),
        command_preview: command_preview.to_owned(),
    }
}

fn is_plugin_bundle_present(
    layout: PluginLayout,
    dir: &Path,
    companion_doc: Option<&Path>,
) -> bool {
    match layout {
        PluginLayout::None => true,
        PluginLayout::AgyPluginBundle => {
            dir.join("plugin.json").is_file()
                && dir.join("mcp_config.json").is_file()
                && dir.join("skills/tuulik/SKILL.md").is_file()
                && dir.join("rules/AGENTS.md").is_file()
        }
        PluginLayout::ClaudeCodeSkillPlugin => {
            dir.join("SKILL.md").is_file()
                && dir.join("skills/tuulik/SKILL.md").is_file()
                && dir.join(".claude-plugin/plugin.json").is_file()
                && dir.join(".mcp.json").is_file()
        }
        PluginLayout::CodexSkillBundle => {
            dir.join("SKILL.md").is_file()
                && dir.join("skills/tuulik/SKILL.md").is_file()
                && dir.join(".codex-plugin/plugin.json").is_file()
                && dir.join("plugin.json").is_file()
                && dir.join(".mcp.json").is_file()
                && dir.join("AGENTS.md").is_file()
        }
        PluginLayout::CursorSkillAndRule => {
            dir.join("SKILL.md").is_file()
                && dir.join("skills/tuulik/SKILL.md").is_file()
                && dir.join("plugin.json").is_file()
                && dir.join(".mcp.json").is_file()
                && companion_doc.is_none_or(Path::is_file)
        }
        PluginLayout::CodeBuddyPluginBundle => {
            dir.join("SKILL.md").is_file()
                && dir.join("skills/tuulik/SKILL.md").is_file()
                && dir.join(".codebuddy-plugin/plugin.json").is_file()
                && dir.join(".mcp.json").is_file()
        }
        PluginLayout::GeminiCliExtension => {
            dir.join("gemini-extension.json").is_file()
                && dir.join("GEMINI.md").is_file()
                && dir.join("skills/tuulik/SKILL.md").is_file()
        }
        PluginLayout::SimpleSkillOnly => dir.join("SKILL.md").is_file(),
        PluginLayout::KiroPowerAndSteering => {
            dir.join("plugin.json").is_file()
                && dir.join("mcp.json").is_file()
                && dir.join("SKILL.md").is_file()
                && companion_doc.is_none_or(Path::is_file)
        }
    }
}

fn standard_mcp_servers_doc(cli_command: &str) -> Value {
    serde_json::json!({
        "mcpServers": {
            "tuulik": {
                "command": cli_command,
                "args": [TUULIK_MCP_SUBCOMMAND]
            }
        }
    })
}

fn install_plugin_bundle(
    spec: &ClientSpec,
    plugin_dir: &Path,
    companion_doc: Option<&Path>,
    cli_command: &str,
) -> Result<(), String> {
    let mcp_doc = standard_mcp_servers_doc(cli_command);
    match spec.plugin_layout {
        PluginLayout::None => Ok(()),
        PluginLayout::AgyPluginBundle => {
            let manifest = serde_json::json!({
                "$schema": "https://antigravity.google/schemas/v1/plugin.json",
                "name": "tuulik",
                "displayName": "Tuulik Mail",
                "version": env!("CARGO_PKG_VERSION"),
                "description": "Privacy-first email triage, OTP extraction, and safe MCP cleanup workflows.",
                "suggestedPrompts": [
                    "Summarize unread priority emails and verification codes",
                    "Search inbox messages from the last 7 days via Tuulik MCP",
                    "Review pending cleanup proposals without executing them silently"
                ]
            });
            write_json_pretty(&plugin_dir.join("plugin.json"), &manifest)?;
            write_json_pretty(&plugin_dir.join("mcp_config.json"), &mcp_doc)?;
            write_atomic_text(
                &plugin_dir.join("skills/tuulik/SKILL.md"),
                SKILL_MD_CONTENT,
            )?;
            write_atomic_text(
                &plugin_dir.join("rules/AGENTS.md"),
                AGENTS_MD_CONTENT,
            )
        }
        PluginLayout::ClaudeCodeSkillPlugin => {
            let manifest = serde_json::json!({
                "$schema": "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json",
                "name": "tuulik",
                "version": env!("CARGO_PKG_VERSION"),
                "description": "Tuulik privacy-first mail MCP + skill bundle",
                "mcpServers": {
                    "tuulik": {
                        "command": cli_command,
                        "args": [TUULIK_MCP_SUBCOMMAND]
                    }
                }
            });
            write_json_pretty(
                &plugin_dir.join(".claude-plugin/plugin.json"),
                &manifest,
            )?;
            write_json_pretty(&plugin_dir.join(".mcp.json"), &mcp_doc)?;
            write_atomic_text(&plugin_dir.join("SKILL.md"), SKILL_MD_CONTENT)?;
            write_atomic_text(
                &plugin_dir.join("skills/tuulik/SKILL.md"),
                SKILL_MD_CONTENT,
            )?;
            write_atomic_text(&plugin_dir.join("AGENTS.md"), AGENTS_MD_CONTENT)
        }
        PluginLayout::CodexSkillBundle => {
            let manifest = serde_json::json!({
                "name": "tuulik",
                "version": env!("CARGO_PKG_VERSION"),
                "description": "Tuulik privacy-first mail MCP + skill bundle",
                "skills": "./skills/",
                "mcpServers": "./.mcp.json"
            });
            write_json_pretty(
                &plugin_dir.join(".codex-plugin/plugin.json"),
                &manifest,
            )?;
            write_json_pretty(&plugin_dir.join("plugin.json"), &manifest)?;
            write_json_pretty(&plugin_dir.join(".mcp.json"), &mcp_doc)?;
            write_atomic_text(&plugin_dir.join("SKILL.md"), SKILL_MD_CONTENT)?;
            write_atomic_text(
                &plugin_dir.join("skills/tuulik/SKILL.md"),
                SKILL_MD_CONTENT,
            )?;
            write_atomic_text(&plugin_dir.join("AGENTS.md"), AGENTS_MD_CONTENT)
        }
        PluginLayout::CursorSkillAndRule => {
            let manifest = serde_json::json!({
                "$schema": "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json",
                "name": "tuulik",
                "version": env!("CARGO_PKG_VERSION"),
                "description": "Tuulik privacy-first mail MCP + skill bundle"
            });
            write_json_pretty(&plugin_dir.join("plugin.json"), &manifest)?;
            write_json_pretty(&plugin_dir.join(".mcp.json"), &mcp_doc)?;
            write_atomic_text(&plugin_dir.join("SKILL.md"), SKILL_MD_CONTENT)?;
            write_atomic_text(
                &plugin_dir.join("skills/tuulik/SKILL.md"),
                SKILL_MD_CONTENT,
            )?;
            if let Some(rule_path) = companion_doc {
                let mdc = format!(
                    "---\ndescription: Tuulik email assistant MCP guidelines\nalwaysApply: false\n---\n\n{AGENTS_MD_CONTENT}"
                );
                write_atomic_text(rule_path, &mdc)?;
            }
            Ok(())
        }
        PluginLayout::CodeBuddyPluginBundle => {
            let manifest = serde_json::json!({
                "name": "tuulik",
                "version": env!("CARGO_PKG_VERSION"),
                "description": "Tuulik privacy-first mail MCP + skill bundle",
                "mcpServers": "./.mcp.json",
                "skills": "./skills/"
            });
            write_json_pretty(
                &plugin_dir.join(".codebuddy-plugin/plugin.json"),
                &manifest,
            )?;
            write_json_pretty(&plugin_dir.join(".mcp.json"), &mcp_doc)?;
            write_atomic_text(&plugin_dir.join("SKILL.md"), SKILL_MD_CONTENT)?;
            write_atomic_text(
                &plugin_dir.join("skills/tuulik/SKILL.md"),
                SKILL_MD_CONTENT,
            )
        }
        PluginLayout::GeminiCliExtension => {
            let ext = serde_json::json!({
                "name": "tuulik",
                "version": env!("CARGO_PKG_VERSION"),
                "description": "Tuulik privacy-first mail MCP & skills extension",
                "contextFileName": "GEMINI.md",
                "mcpServers": {
                    "tuulik": {
                        "command": cli_command,
                        "args": [TUULIK_MCP_SUBCOMMAND]
                    }
                }
            });
            write_json_pretty(&plugin_dir.join("gemini-extension.json"), &ext)?;
            let gemini_ctx =
                format!("{AGENTS_MD_CONTENT}\n\n{SKILL_MD_CONTENT}");
            write_atomic_text(&plugin_dir.join("GEMINI.md"), &gemini_ctx)?;
            write_atomic_text(
                &plugin_dir.join("skills/tuulik/SKILL.md"),
                SKILL_MD_CONTENT,
            )
        }
        PluginLayout::SimpleSkillOnly => {
            write_atomic_text(&plugin_dir.join("SKILL.md"), SKILL_MD_CONTENT)
        }
        PluginLayout::KiroPowerAndSteering => {
            let manifest = serde_json::json!({
                "$schema": "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json",
                "name": "tuulik",
                "version": env!("CARGO_PKG_VERSION"),
                "description": "Tuulik privacy-first mail Power + MCP bundle"
            });
            write_json_pretty(&plugin_dir.join("plugin.json"), &manifest)?;
            write_json_pretty(&plugin_dir.join("mcp.json"), &mcp_doc)?;
            write_atomic_text(&plugin_dir.join("SKILL.md"), SKILL_MD_CONTENT)?;
            if let Some(steering_path) = companion_doc {
                let doc = format!(
                    "---\ninclusion: manual\n---\n\n# Tuulik Mail Steering\n\n{AGENTS_MD_CONTENT}\n\n{SKILL_MD_CONTENT}"
                );
                write_atomic_text(steering_path, &doc)?;
            }
            Ok(())
        }
    }
}

fn is_mcp_entry_present(format: ConfigFormat, config_path: &Path) -> bool {
    let Ok(raw) = fs::read_to_string(config_path) else {
        return false;
    };
    match format {
        ConfigFormat::TomlCodexSection => {
            find_toml_section_bounds(&raw, TUULIK_TOML_SECTION_HEADER).is_some()
        }
        ConfigFormat::JsonStandard(key_path) => {
            json_entry_exists(&raw, key_path)
        }
        ConfigFormat::JsonVsCodeServers => {
            json_entry_exists(&raw, &["servers"])
        }
        ConfigFormat::JsonOpenCodeLocal => json_entry_exists(&raw, &["mcp"]),
        ConfigFormat::JsonZedContextServers => {
            json_entry_exists(&raw, &["context_servers"])
        }
    }
}

fn json_entry_exists(raw: &str, parent_path: &[&str]) -> bool {
    let Ok(mut root) = serde_json::from_str::<Value>(raw) else {
        return false;
    };
    let mut cursor = &mut root;
    for key in parent_path {
        let Some(obj) = cursor.as_object_mut() else {
            return false;
        };
        let Some(next) = obj.get_mut(*key) else {
            return false;
        };
        cursor = next;
    }
    cursor
        .as_object()
        .is_some_and(|map| map.contains_key(TUULIK_SERVER_KEY))
}

fn write_client_mcp_entry(
    spec: &ClientSpec,
    config_path: &Path,
    cli_command: &str,
) -> Result<(), String> {
    match spec.format {
        ConfigFormat::TomlCodexSection => {
            let existing = read_optional_file(config_path)?;
            let updated = upsert_codex_toml_section(&existing, cli_command);
            write_atomic_text(config_path, &updated)
        }
        ConfigFormat::JsonStandard(parent_path) => {
            let payload = serde_json::json!({
                "command": cli_command,
                "args": [TUULIK_MCP_SUBCOMMAND]
            });
            upsert_json_entry(config_path, parent_path, payload)
        }
        ConfigFormat::JsonVsCodeServers => {
            let payload = serde_json::json!({
                "type": "stdio",
                "command": cli_command,
                "args": [TUULIK_MCP_SUBCOMMAND]
            });
            upsert_json_entry(config_path, &["servers"], payload)
        }
        ConfigFormat::JsonOpenCodeLocal => {
            let payload = serde_json::json!({
                "type": "local",
                "command": [cli_command, TUULIK_MCP_SUBCOMMAND],
                "enabled": true
            });
            upsert_json_entry(config_path, &["mcp"], payload)
        }
        ConfigFormat::JsonZedContextServers => {
            let payload = serde_json::json!({
                "source": "custom",
                "command": cli_command,
                "args": [TUULIK_MCP_SUBCOMMAND]
            });
            upsert_json_entry(config_path, &["context_servers"], payload)
        }
    }
}

fn remove_client_mcp_entry(
    spec: &ClientSpec,
    config_path: &Path,
) -> Result<(), String> {
    if !config_path.exists() {
        return Ok(());
    }
    match spec.format {
        ConfigFormat::TomlCodexSection => {
            let existing = read_optional_file(config_path)?;
            let updated = remove_codex_toml_section(&existing);
            write_atomic_text(config_path, &updated)
        }
        ConfigFormat::JsonStandard(parent_path) => {
            remove_json_entry(config_path, parent_path)
        }
        ConfigFormat::JsonVsCodeServers => {
            remove_json_entry(config_path, &["servers"])
        }
        ConfigFormat::JsonOpenCodeLocal => {
            remove_json_entry(config_path, &["mcp"])
        }
        ConfigFormat::JsonZedContextServers => {
            remove_json_entry(config_path, &["context_servers"])
        }
    }
}

fn upsert_json_entry(
    config_path: &Path,
    parent_path: &[&str],
    entry_value: Value,
) -> Result<(), String> {
    let mut root = read_json_object_or_empty(config_path)?;
    let mut cursor = &mut root;
    for key in parent_path {
        let obj = cursor.as_object_mut().ok_or_else(|| {
            format!(
                "expected JSON object at `{key}` in `{}`",
                config_path.display()
            )
        })?;
        cursor = obj
            .entry((*key).to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        if !cursor.is_object() {
            return Err(format!(
                "existing key `{key}` in `{}` is not a JSON object",
                config_path.display()
            ));
        }
    }
    let servers = cursor.as_object_mut().ok_or_else(|| {
        format!(
            "target MCP map in `{}` is not a JSON object",
            config_path.display()
        )
    })?;
    servers.insert(TUULIK_SERVER_KEY.to_owned(), entry_value);
    write_json_pretty(config_path, &root)
}

fn remove_json_entry(
    config_path: &Path,
    parent_path: &[&str],
) -> Result<(), String> {
    let raw = read_optional_file(config_path)?;
    if raw.trim().is_empty() {
        return Ok(());
    }
    let mut root = parse_json_object(config_path, &raw)?;
    let mut cursor = &mut root;
    for key in parent_path {
        let Some(obj) = cursor.as_object_mut() else {
            return Ok(());
        };
        let Some(next) = obj.get_mut(*key) else {
            return Ok(());
        };
        cursor = next;
    }
    if let Some(servers) = cursor.as_object_mut()
        && servers.remove(TUULIK_SERVER_KEY).is_some()
    {
        write_json_pretty(config_path, &root)?;
    }
    Ok(())
}

fn read_json_object_or_empty(config_path: &Path) -> Result<Value, String> {
    let raw = read_optional_file(config_path)?;
    if raw.trim().is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    parse_json_object(config_path, &raw)
}

fn parse_json_object(config_path: &Path, raw: &str) -> Result<Value, String> {
    let val: Value = serde_json::from_str(raw).map_err(|err| {
        format!(
            "existing config at `{}` is not valid JSON ({err}); \
             clean comments or syntax errors first",
            config_path.display()
        )
    })?;
    if !val.is_object() {
        return Err(format!(
            "existing config at `{}` must have a JSON object at top level",
            config_path.display()
        ));
    }
    Ok(val)
}

fn find_toml_section_bounds(
    content: &str,
    target_header: &str,
) -> Option<(usize, usize)> {
    let lines: Vec<&str> = content.split_inclusive('\n').collect();
    let mut offset = 0usize;
    let mut start: Option<usize> = None;

    for line in &lines {
        let trimmed = line.trim();
        let is_table_header = trimmed.starts_with('[')
            && trimmed.ends_with(']')
            && !trimmed.starts_with("[[");
        if is_table_header {
            let header_name =
                trimmed.trim_start_matches('[').trim_end_matches(']').trim();
            let target_name = target_header
                .trim_start_matches('[')
                .trim_end_matches(']')
                .trim();
            if start.is_some() {
                if !header_name.starts_with(&format!("{target_name}.")) {
                    return start.map(|s| (s, offset));
                }
            } else if header_name == target_name {
                start = Some(offset);
            }
        }
        offset += line.len();
    }

    start.map(|s| (s, content.len()))
}

fn upsert_codex_toml_section(content: &str, cli_command: &str) -> String {
    let escaped_cmd = cli_command.replace('\\', "\\\\").replace('"', "\\\"");
    let section = format!(
        "{TUULIK_TOML_SECTION_HEADER}\n\
         command = \"{escaped_cmd}\"\n\
         args = [\"{TUULIK_MCP_SUBCOMMAND}\"]\n"
    );
    let cleaned = remove_codex_toml_section(content);
    let trimmed = cleaned.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        section
    } else {
        format!("{trimmed}\n\n{section}")
    }
}

fn remove_codex_toml_section(content: &str) -> String {
    let mut current = content.to_owned();
    while let Some((start, end)) =
        find_toml_section_bounds(&current, TUULIK_TOML_SECTION_HEADER)
    {
        let before = current[..start].trim_end_matches(['\r', '\n']);
        let after = current[end..].trim_start_matches(['\r', '\n']);
        current = match (before.is_empty(), after.is_empty()) {
            (true, true) => String::new(),
            (true, false) => format!("{after}\n"),
            (false, true) => format!("{before}\n"),
            (false, false) => format!("{before}\n\n{after}\n"),
        };
    }
    current
}

fn read_optional_file(path: &Path) -> Result<String, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(err) => Err(format!("failed to read `{}`: {err}", path.display())),
    }
}

fn write_json_pretty(path: &Path, value: &Value) -> Result<(), String> {
    let mut rendered = serde_json::to_string_pretty(value).map_err(|err| {
        format!("failed to serialize JSON for `{}`: {err}", path.display())
    })?;
    rendered.push('\n');
    write_atomic_text(path, &rendered)
}

fn write_atomic_text(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|err| {
            format!("failed to create directory `{}`: {err}", parent.display())
        })?;
    }
    write_atomic_private(path, content.as_bytes()).map_err(|err| {
        format!("failed to write `{}` atomically: {err}", path.display())
    })
}

fn remove_dir_if_exists(dir: &Path) -> Result<(), String> {
    match fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!(
            "failed to remove directory `{}`: {err}",
            dir.display()
        )),
    }
}

fn remove_file_if_exists(file: &Path) -> Result<(), String> {
    match fs::remove_file(file) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => {
            Err(format!("failed to remove file `{}`: {err}", file.display()))
        }
    }
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    fn test_env(os: CliInstallOs, root: &Path) -> McpInstallEnv {
        let home_dir = root.join("home");
        let app_config_dir = match os {
            CliInstallOs::MacOs => home_dir.join("Library/Application Support"),
            CliInstallOs::Linux => root.join("xdg_config"),
            CliInstallOs::Windows => root.join("appdata_roaming"),
        };
        McpInstallEnv {
            os,
            home_dir,
            app_config_dir,
            cli_installed: true,
            cli_command_name: "tuulik".to_owned(),
            cli_command_path: "/usr/local/bin/tuulik".to_owned(),
        }
    }

    #[test]
    fn lists_all_thirteen_clients_across_three_platforms() {
        let tmp = tempdir().expect("tempdir");
        for os in [
            CliInstallOs::MacOs,
            CliInstallOs::Linux,
            CliInstallOs::Windows,
        ] {
            let env = test_env(os, tmp.path());
            let list = list_mcp_integrations_with_env(&env);
            assert_eq!(list.items.len(), 13);
            assert_eq!(list.platform, os.as_str());
            assert!(list.items.iter().all(|item| !item.installed));
            assert_eq!(list.tools.len(), MCP_TOOL_CATALOG.len());
            assert!(
                list.tools.iter().any(|t| t.tier == McpToolTier::L1ReadOnly)
            );
            assert!(
                list.tools
                    .iter()
                    .any(|t| t.tier == McpToolTier::L2ReversibleWrite)
            );
            assert!(
                list.tools
                    .iter()
                    .any(|t| t.tier == McpToolTier::L3HighRiskApproval)
            );
        }

        let linux_env = test_env(CliInstallOs::Linux, tmp.path());
        let linux_list = list_mcp_integrations_with_env(&linux_env);
        let opencode_linux = linux_list
            .items
            .iter()
            .find(|i| i.id == "opencode")
            .expect("opencode item");
        assert_eq!(
            Path::new(&opencode_linux.config_path),
            linux_env
                .app_config_dir
                .join("opencode")
                .join("opencode.json")
        );

        let win_env = test_env(CliInstallOs::Windows, tmp.path());
        let win_list = list_mcp_integrations_with_env(&win_env);
        let zed_win = win_list
            .items
            .iter()
            .find(|i| i.id == "zed")
            .expect("zed item");
        assert_eq!(
            Path::new(&zed_win.config_path),
            win_env.app_config_dir.join("Zed").join("settings.json")
        );
    }

    #[test]
    fn agy_and_gemini_install_self_contained_plugins_with_mcp_and_strip_legacy()
    {
        let tmp = tempdir().expect("tempdir");
        let env = test_env(CliInstallOs::MacOs, tmp.path());

        // AGY: seed legacy antigravity/mcp_config.json with both unrelated tool and old tuulik.
        let agy_spec = find_client_spec("agy").expect("agy");
        let agy_paths = resolve_client_paths(agy_spec, &env);
        let legacy_agy_seed = serde_json::json!({
            "mcpServers": {
                "otherTool": { "command": "other", "args": [] },
                "tuulik": { "command": "old", "args": [] }
            }
        });
        write_json_pretty(
            &agy_paths.legacy_mcp_cleanup_paths[0],
            &legacy_agy_seed,
        )
        .expect("seed legacy agy");

        let agy_item =
            install_mcp_integration_with_env("agy", &env).expect("install agy");
        assert!(agy_item.installed);
        let agy_dir = agy_paths.plugin_dir.as_ref().expect("plugin dir");
        assert!(agy_dir.join("plugin.json").is_file());
        assert!(agy_dir.join("mcp_config.json").is_file());
        assert!(agy_dir.join("skills/tuulik/SKILL.md").is_file());
        assert!(agy_dir.join("rules/AGENTS.md").is_file());

        let agy_mcp: Value = serde_json::from_str(
            &fs::read_to_string(&agy_paths.config_path).expect("read agy mcp"),
        )
        .expect("json");
        assert_eq!(
            agy_mcp["mcpServers"]["tuulik"]["command"].as_str(),
            Some("/usr/local/bin/tuulik")
        );
        assert_eq!(
            agy_mcp["mcpServers"]["tuulik"]["args"],
            serde_json::json!(["mcp"])
        );

        let legacy_after: Value = serde_json::from_str(
            &fs::read_to_string(&agy_paths.legacy_mcp_cleanup_paths[0])
                .expect("read legacy"),
        )
        .expect("json");
        assert!(legacy_after["mcpServers"].get("tuulik").is_none());
        assert!(legacy_after["mcpServers"].get("otherTool").is_some());

        let agy_removed = uninstall_mcp_integration_with_env("agy", &env)
            .expect("uninstall agy");
        assert!(!agy_removed.installed);
        assert!(!agy_dir.exists());

        // Gemini CLI: self-contained ~/.gemini/extensions/tuulik/gemini-extension.json
        let gem_spec = find_client_spec("gemini-cli").expect("gemini");
        let gem_paths = resolve_client_paths(gem_spec, &env);
        let gem_item = install_mcp_integration_with_env("gemini-cli", &env)
            .expect("install gemini");
        assert!(gem_item.installed);
        let gem_dir = gem_paths.plugin_dir.as_ref().expect("gem dir");
        assert!(gem_dir.join("gemini-extension.json").is_file());
        assert!(gem_dir.join("GEMINI.md").is_file());
        assert!(gem_dir.join("skills/tuulik/SKILL.md").is_file());

        let gem_json: Value = serde_json::from_str(
            &fs::read_to_string(&gem_paths.config_path).expect("read gem"),
        )
        .expect("json");
        assert_eq!(
            gem_json["mcpServers"]["tuulik"]["command"].as_str(),
            Some("/usr/local/bin/tuulik")
        );

        let gem_removed =
            uninstall_mcp_integration_with_env("gemini-cli", &env)
                .expect("uninstall gem");
        assert!(!gem_removed.installed);
        assert!(!gem_dir.exists());
    }

    #[test]
    fn install_and_uninstall_preserve_existing_json_across_shared_json_clients()
    {
        let tmp = tempdir().expect("tempdir");
        let env = test_env(CliInstallOs::MacOs, tmp.path());

        let shared_json_clients = CLIENT_SPECS
            .iter()
            .filter(|spec| {
                spec.id != "codex" && !spec.self_contained_plugin_config
            })
            .map(|spec| spec.id)
            .collect::<Vec<_>>();

        for client_id in shared_json_clients {
            let spec = find_client_spec(client_id).expect("spec");
            let paths = resolve_client_paths(spec, &env);

            let seed = match spec.format {
                ConfigFormat::JsonStandard(_) => serde_json::json!({
                    "theme": "dark",
                    "mcpServers": {
                        "otherTool": { "command": "other", "args": ["serve"] }
                    }
                }),
                ConfigFormat::JsonVsCodeServers => serde_json::json!({
                    "servers": {
                        "otherTool": { "type": "stdio", "command": "other" }
                    }
                }),
                ConfigFormat::JsonOpenCodeLocal => serde_json::json!({
                    "model": "sonnet",
                    "mcp": {
                        "otherTool": { "type": "local", "command": ["other"] }
                    }
                }),
                ConfigFormat::JsonZedContextServers => serde_json::json!({
                    "buffer_font_size": 14,
                    "context_servers": {
                        "otherTool": { "source": "custom", "command": "other" }
                    }
                }),
                ConfigFormat::TomlCodexSection => unreachable!(),
            };
            write_json_pretty(&paths.config_path, &seed).expect("seed write");

            let installed = install_mcp_integration_with_env(client_id, &env)
                .expect("install");
            assert!(installed.installed, "{client_id} should be installed");
            // Idempotent second install.
            let reinstalled = install_mcp_integration_with_env(client_id, &env)
                .expect("reinstall");
            assert!(reinstalled.installed);

            let uninstalled =
                uninstall_mcp_integration_with_env(client_id, &env)
                    .expect("uninstall");
            assert!(
                !uninstalled.installed,
                "{client_id} should be uninstalled"
            );

            let after_raw =
                fs::read_to_string(&paths.config_path).expect("read config");
            let after: Value =
                serde_json::from_str(&after_raw).expect("valid json");
            assert_eq!(after, seed, "{client_id} unrelated entries preserved");
            if let Some(plugin_dir) = &paths.plugin_dir {
                assert!(!plugin_dir.exists(), "{client_id} plugin dir cleaned");
            }
            if let Some(companion) = &paths.companion_doc_path {
                assert!(
                    !companion.exists(),
                    "{client_id} companion doc cleaned"
                );
            }
        }
    }

    #[test]
    fn codex_toml_install_is_idempotent_and_preserves_other_sections() {
        let tmp = tempdir().expect("tempdir");
        let env = test_env(CliInstallOs::MacOs, tmp.path());
        let spec = find_client_spec("codex").expect("codex");
        let paths = resolve_client_paths(spec, &env);

        let initial_toml = "\
model = \"gpt-5\"\n\
\n\
[mcp_servers.context7]\n\
command = \"npx\"\n\
args = [\"-y\", \"@upstash/context7-mcp\"]\n";
        write_atomic_text(&paths.config_path, initial_toml).expect("seed toml");

        let installed =
            install_mcp_integration_with_env("codex", &env).expect("install");
        assert!(installed.installed);
        let codex_dir = paths.plugin_dir.as_ref().unwrap();
        assert!(codex_dir.join("SKILL.md").is_file());
        assert!(codex_dir.join(".codex-plugin/plugin.json").is_file());
        assert!(codex_dir.join(".mcp.json").is_file());

        let installed_again =
            install_mcp_integration_with_env("codex", &env).expect("reinstall");
        assert!(installed_again.installed);

        let mid = fs::read_to_string(&paths.config_path).expect("read mid");
        assert_eq!(mid.matches("[mcp_servers.tuulik]").count(), 1);
        assert!(mid.contains("/usr/local/bin/tuulik"));
        assert!(mid.contains("[mcp_servers.context7]"));

        let uninstalled = uninstall_mcp_integration_with_env("codex", &env)
            .expect("uninstall");
        assert!(!uninstalled.installed);
        assert!(!codex_dir.exists());

        let after = fs::read_to_string(&paths.config_path).expect("read after");
        assert!(!after.contains("[mcp_servers.tuulik]"));
        assert!(after.contains("model = \"gpt-5\""));
        assert!(after.contains("[mcp_servers.context7]"));
    }

    #[test]
    fn rejects_invalid_json_without_overwriting_user_file() {
        let tmp = tempdir().expect("tempdir");
        let env = test_env(CliInstallOs::MacOs, tmp.path());
        let spec = find_client_spec("cursor").expect("cursor");
        let paths = resolve_client_paths(spec, &env);

        let broken = "{ // jsonc comment\n  \"mcpServers\": {}\n}\n";
        write_atomic_text(&paths.config_path, broken).expect("seed broken");

        let err = install_mcp_integration_with_env("cursor", &env)
            .expect_err("should fail on invalid JSON");
        assert!(err.contains("not valid JSON"));
        assert_eq!(
            fs::read_to_string(&paths.config_path).expect("read back"),
            broken
        );
    }
}
