//! Linux `systemd --user` service autostart adapter.

use std::path::{Path, PathBuf};

use tuulik_core::{AutostartStatusDto, CoreError};

use super::{
    AutostartAdapter, AutostartCommandRunner, AutostartFs, AutostartSpec,
    validate_daemon_bin,
};
use crate::platform::{DesktopEnv, DesktopOs};

/// Linux `systemd --user` service adapter.
#[derive(Clone, Copy, Debug, Default)]
pub struct LinuxAutostartAdapter;

impl LinuxAutostartAdapter {
    const fn unit_name(env: &DesktopEnv) -> &'static str {
        env.channel.linux_systemd_unit_name()
    }

    fn unit_path(env: &DesktopEnv) -> Result<PathBuf, CoreError> {
        let base = env
            .xdg_config_home
            .clone()
            .filter(|p| !p.as_os_str().is_empty())
            .or_else(|| env.home.as_ref().map(|h| h.join(".config")))
            .ok_or_else(|| {
                CoreError::Adapter(
                    "Linux config directory unavailable".to_owned(),
                )
            })?;
        Ok(base.join("systemd").join("user").join(Self::unit_name(env)))
    }

    fn rollback_unit(
        fs_ops: &dyn AutostartFs,
        runner: &dyn AutostartCommandRunner,
        unit_path: &Path,
        reload_after: bool,
    ) {
        let _ = fs_ops.remove_file(unit_path);
        if reload_after {
            let _ = runner.run(
                Path::new("systemctl"),
                &["--user", "daemon-reload"],
                None,
            );
        }
    }
}

impl AutostartAdapter for LinuxAutostartAdapter {
    fn os(&self) -> DesktopOs {
        DesktopOs::Linux
    }

    fn render_spec(
        &self,
        env: &DesktopEnv,
        daemon_bin: &Path,
    ) -> Result<AutostartSpec, CoreError> {
        let valid_bin = validate_daemon_bin(daemon_bin)?;
        let unit_path = Self::unit_path(env)?;
        let exec_start = escape_systemd_exec(&valid_bin);
        let content = format!(
            "[Unit]\n\
             Description=Tuulik Headless Mail Daemon\n\
             After=network-online.target\n\n\
             [Service]\n\
             Type=simple\n\
             ExecStart={exec_start}\n\
             Restart=on-failure\n\
             RestartSec=5\n\n\
             [Install]\n\
             WantedBy=default.target\n"
        );
        Ok(AutostartSpec {
            os: DesktopOs::Linux,
            target: unit_path.display().to_string(),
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
        let unit_name = Self::unit_name(env);
        let spec = self.render_spec(env, daemon_bin)?;
        let unit_path = Path::new(&spec.target);
        if let Some(parent) = unit_path.parent() {
            fs_ops.create_dir_all(parent)?;
        }
        fs_ops.write(unit_path, &spec.content)?;

        match runner.run(
            Path::new("systemctl"),
            &["--user", "daemon-reload"],
            None,
        ) {
            Ok(reload) if reload.success() => {}
            Ok(reload) => {
                Self::rollback_unit(fs_ops, runner, unit_path, false);
                return Err(CoreError::Adapter(format!(
                    "systemctl --user daemon-reload failed: {}",
                    reload.stderr.trim()
                )));
            }
            Err(err) => {
                Self::rollback_unit(fs_ops, runner, unit_path, false);
                return Err(err);
            }
        }

        match runner.run(
            Path::new("systemctl"),
            &["--user", "enable", "--now", unit_name],
            None,
        ) {
            Ok(enable) if enable.success() => {}
            Ok(enable) => {
                Self::rollback_unit(fs_ops, runner, unit_path, true);
                return Err(CoreError::Adapter(format!(
                    "systemctl --user enable failed: {}",
                    enable.stderr.trim()
                )));
            }
            Err(err) => {
                Self::rollback_unit(fs_ops, runner, unit_path, true);
                return Err(err);
            }
        }

        Ok(AutostartStatusDto {
            enabled: true,
            supported: true,
            platform: "linux".to_owned(),
            method: "systemd_user".to_owned(),
            target: spec.target,
            requires_approval: false,
        })
    }

    fn disable(
        &self,
        fs_ops: &dyn AutostartFs,
        runner: &dyn AutostartCommandRunner,
        env: &DesktopEnv,
        _daemon_bin: &Path,
    ) -> Result<(), CoreError> {
        let unit_name = Self::unit_name(env);
        let unit_path = Self::unit_path(env)?;
        let _ = runner.run(
            Path::new("systemctl"),
            &["--user", "disable", "--now", unit_name],
            None,
        );
        if fs_ops.exists(&unit_path) {
            fs_ops.remove_file(&unit_path)?;
        }
        let _ = runner.run(
            Path::new("systemctl"),
            &["--user", "daemon-reload"],
            None,
        );
        Ok(())
    }

    fn status(
        &self,
        fs_ops: &dyn AutostartFs,
        runner: &dyn AutostartCommandRunner,
        env: &DesktopEnv,
        daemon_bin: &Path,
    ) -> Result<AutostartStatusDto, CoreError> {
        let unit_name = Self::unit_name(env);
        let spec = self.render_spec(env, daemon_bin)?;
        let unit_exists = fs_ops.exists(Path::new(&spec.target));
        let enabled = if unit_exists {
            match runner.run(
                Path::new("systemctl"),
                &["--user", "is-enabled", unit_name],
                None,
            ) {
                Ok(out) => out.success(),
                Err(_) => true,
            }
        } else {
            false
        };
        Ok(AutostartStatusDto {
            enabled,
            supported: true,
            platform: "linux".to_owned(),
            method: "systemd_user".to_owned(),
            target: spec.target,
            requires_approval: false,
        })
    }
}

/// Escape an executable path for a `systemd` `ExecStart=` directive:
/// - `\` -> `\\`, `"` -> `\"` (quoted argument escaping),
/// - `%` -> `%%` (prevent systemd specifier expansion),
/// - `$` -> `$$` (prevent systemd environment variable expansion).
pub(super) fn escape_systemd_exec(path: &str) -> String {
    let mut escaped = String::with_capacity(path.len() + 2);
    escaped.push('"');
    for ch in path.chars() {
        match ch {
            '\\' => escaped.push_str("\\\\"),
            '"' => escaped.push_str("\\\""),
            '%' => escaped.push_str("%%"),
            '$' => escaped.push_str("$$"),
            other => escaped.push(other),
        }
    }
    escaped.push('"');
    escaped
}
