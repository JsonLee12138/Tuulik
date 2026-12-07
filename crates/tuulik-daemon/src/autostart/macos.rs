//! macOS `launchd` `LaunchAgent` + optional `SMAppService` fallback adapter.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tuulik_core::{AutostartStatusDto, CoreError};

use super::{
    AutostartAdapter, AutostartCommandRunner, AutostartFs,
    AutostartRegistrationState, AutostartSpec, validate_daemon_bin,
};
use crate::platform::{DesktopEnv, DesktopOs};

/// Optional macOS 13+ `SMAppService` bridge.
///
/// Implemented by signed `.app` bundles (or mocked in unit tests). When absent
/// or rejected (e.g. unsigned ad-hoc builds), [`MacOsAutostartAdapter`] falls
/// back cleanly to the user `LaunchAgents` plist.
pub trait MacOsSmAppServiceBridge: Send + Sync + fmt::Debug {
    fn is_supported(&self, env: &DesktopEnv, daemon_bin: &Path) -> bool;
    fn register(&self) -> Result<AutostartRegistrationState, CoreError>;
    fn unregister(&self) -> Result<(), CoreError>;
    fn status(&self) -> Result<AutostartRegistrationState, CoreError>;
}

/// macOS `launchd` `LaunchAgent` + optional `SMAppService` fallback adapter.
#[derive(Clone, Debug, Default)]
pub struct MacOsAutostartAdapter {
    sm_bridge: Option<Arc<dyn MacOsSmAppServiceBridge>>,
}

impl MacOsAutostartAdapter {
    pub const fn new() -> Self {
        Self { sm_bridge: None }
    }

    pub fn with_sm_app_service(
        bridge: Arc<dyn MacOsSmAppServiceBridge>,
    ) -> Self {
        Self {
            sm_bridge: Some(bridge),
        }
    }

    const fn label(env: &DesktopEnv) -> &'static str {
        env.channel.macos_launch_agent_label()
    }

    fn plist_path(env: &DesktopEnv) -> Result<PathBuf, CoreError> {
        let home = env.home.as_ref().ok_or_else(|| {
            CoreError::Adapter("macOS HOME directory unavailable".to_owned())
        })?;
        let label = Self::label(env);
        Ok(home
            .join("Library")
            .join("LaunchAgents")
            .join(format!("{label}.plist")))
    }

    fn install_launch_agent(
        fs_ops: &dyn AutostartFs,
        runner: &dyn AutostartCommandRunner,
        spec: &AutostartSpec,
    ) -> Result<(), CoreError> {
        let plist_path = Path::new(&spec.target);
        if let Some(parent) = plist_path.parent() {
            fs_ops.create_dir_all(parent)?;
        }
        fs_ops.write(plist_path, &spec.content)?;
        let _ = runner.run(
            Path::new("launchctl"),
            &["unload", "-w", &spec.target],
            None,
        );
        match runner.run(
            Path::new("launchctl"),
            &["load", "-w", &spec.target],
            None,
        ) {
            Ok(out) if out.success() => Ok(()),
            Ok(out) => {
                // Roll back written plist so `status()` never spuriously
                // reports enabled after a failed `launchctl load`.
                let _ = fs_ops.remove_file(plist_path);
                Err(CoreError::Adapter(format!(
                    "launchctl load failed (exit {}): {}",
                    out.exit_code,
                    out.stderr.trim()
                )))
            }
            Err(err) => {
                let _ = fs_ops.remove_file(plist_path);
                Err(err)
            }
        }
    }

    fn remove_launch_agent(
        fs_ops: &dyn AutostartFs,
        runner: &dyn AutostartCommandRunner,
        plist_path: &Path,
    ) -> Result<(), CoreError> {
        let target = plist_path.display().to_string();
        if fs_ops.exists(plist_path) {
            let _ = runner.run(
                Path::new("launchctl"),
                &["unload", "-w", &target],
                None,
            );
            fs_ops.remove_file(plist_path)?;
        }
        Ok(())
    }
}

impl AutostartAdapter for MacOsAutostartAdapter {
    fn os(&self) -> DesktopOs {
        DesktopOs::MacOs
    }

    fn render_spec(
        &self,
        env: &DesktopEnv,
        daemon_bin: &Path,
    ) -> Result<AutostartSpec, CoreError> {
        let valid_bin = validate_daemon_bin(daemon_bin)?;
        let label = Self::label(env);
        let plist_path = Self::plist_path(env)?;
        let bin = escape_xml(&valid_bin);
        let content = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
             \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\"><dict>\n\
               <key>Label</key><string>{label}</string>\n\
               <key>ProgramArguments</key><array><string>{bin}</string></array>\n\
               <key>RunAtLoad</key><true/>\n\
               <key>KeepAlive</key><true/>\n\
             </dict></plist>\n"
        );
        Ok(AutostartSpec {
            os: DesktopOs::MacOs,
            target: plist_path.display().to_string(),
            content,
            creation_flags: None,
        })
    }

    fn enable(
        &self,
        fs_ops: &dyn AutostartFs,
        runner: &dyn AutostartCommandRunner,
        env: &DesktopEnv,
        daemon_bin: &Path,
    ) -> Result<AutostartStatusDto, CoreError> {
        let spec = self.render_spec(env, daemon_bin)?;
        if let Some(bridge) = &self.sm_bridge
            && bridge.is_supported(env, daemon_bin)
            && let Ok(state) = bridge.register()
        {
            Self::remove_launch_agent(fs_ops, runner, Path::new(&spec.target))?;
            return Ok(AutostartStatusDto {
                enabled: state == AutostartRegistrationState::Enabled,
                supported: true,
                platform: "macos".to_owned(),
                method: "sm_app_service".to_owned(),
                target: Self::label(env).to_owned(),
                requires_approval: state
                    == AutostartRegistrationState::RequiresApproval,
            });
        }

        Self::install_launch_agent(fs_ops, runner, &spec)?;
        Ok(AutostartStatusDto {
            enabled: true,
            supported: true,
            platform: "macos".to_owned(),
            method: "launchd".to_owned(),
            target: spec.target,
            requires_approval: false,
        })
    }

    fn disable(
        &self,
        fs_ops: &dyn AutostartFs,
        runner: &dyn AutostartCommandRunner,
        env: &DesktopEnv,
        daemon_bin: &Path,
    ) -> Result<(), CoreError> {
        let bridge_res = if let Some(bridge) = &self.sm_bridge
            && bridge.is_supported(env, daemon_bin)
        {
            bridge.unregister()
        } else {
            Ok(())
        };
        let plist_path = Self::plist_path(env)?;
        Self::remove_launch_agent(fs_ops, runner, &plist_path)?;
        bridge_res
    }

    fn status(
        &self,
        fs_ops: &dyn AutostartFs,
        _runner: &dyn AutostartCommandRunner,
        env: &DesktopEnv,
        daemon_bin: &Path,
    ) -> Result<AutostartStatusDto, CoreError> {
        let spec = self.render_spec(env, daemon_bin)?;
        if let Some(bridge) = &self.sm_bridge
            && bridge.is_supported(env, daemon_bin)
            && let Ok(state) = bridge.status()
            && state != AutostartRegistrationState::Disabled
        {
            return Ok(AutostartStatusDto {
                enabled: state == AutostartRegistrationState::Enabled,
                supported: true,
                platform: "macos".to_owned(),
                method: "sm_app_service".to_owned(),
                target: Self::label(env).to_owned(),
                requires_approval: state
                    == AutostartRegistrationState::RequiresApproval,
            });
        }
        let enabled = fs_ops.exists(Path::new(&spec.target));
        Ok(AutostartStatusDto {
            enabled,
            supported: true,
            platform: "macos".to_owned(),
            method: "launchd".to_owned(),
            target: spec.target,
            requires_approval: false,
        })
    }
}

fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}
