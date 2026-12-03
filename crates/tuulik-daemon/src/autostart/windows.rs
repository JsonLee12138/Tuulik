//! Windows non-UAC `HKCU\...\Run` autostart adapter.

use std::path::Path;

use tuulik_core::{AutostartStatusDto, CoreError};

use super::{
    AutostartAdapter, AutostartCommandRunner, AutostartFs, AutostartSpec,
    WINDOWS_RUN_KEY, WINDOWS_RUN_VALUE, validate_daemon_bin,
};
use crate::platform::{DesktopEnv, DesktopOs, WINDOWS_CREATE_NO_WINDOW};

/// Windows non-UAC `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
/// adapter enforcing `CREATE_NO_WINDOW` (`0x0800_0000`) on all subprocesses.
#[derive(Clone, Copy, Debug, Default)]
pub struct WindowsAutostartAdapter;

impl AutostartAdapter for WindowsAutostartAdapter {
    fn os(&self) -> DesktopOs {
        DesktopOs::Windows
    }

    fn render_spec(
        &self,
        _env: &DesktopEnv,
        daemon_bin: &Path,
    ) -> Result<AutostartSpec, CoreError> {
        let valid_bin = validate_daemon_bin(daemon_bin)?;
        if valid_bin.contains('"') {
            return Err(CoreError::InvalidInput(
                "Windows autostart daemon path must not contain double quotes"
                    .to_owned(),
            ));
        }
        Ok(AutostartSpec {
            os: DesktopOs::Windows,
            target: format!("{WINDOWS_RUN_KEY}\\{WINDOWS_RUN_VALUE}"),
            content: format!("\"{valid_bin}\""),
            creation_flags: Some(WINDOWS_CREATE_NO_WINDOW),
        })
    }

    fn enable(
        &self,
        _fs_ops: &dyn AutostartFs,
        runner: &dyn AutostartCommandRunner,
        env: &DesktopEnv,
        daemon_bin: &Path,
    ) -> Result<AutostartStatusDto, CoreError> {
        let spec = self.render_spec(env, daemon_bin)?;
        let out = runner.run(
            Path::new("reg"),
            &[
                "add",
                WINDOWS_RUN_KEY,
                "/v",
                WINDOWS_RUN_VALUE,
                "/t",
                "REG_SZ",
                "/d",
                &spec.content,
                "/f",
            ],
            spec.creation_flags,
        )?;
        if !out.success() {
            return Err(CoreError::Adapter(format!(
                "reg add failed (exit {}): {}",
                out.exit_code,
                out.stderr.trim()
            )));
        }
        Ok(AutostartStatusDto {
            enabled: true,
            supported: true,
            platform: "windows".to_owned(),
            method: "hkcu_run".to_owned(),
            target: spec.target,
            requires_approval: false,
        })
    }

    fn disable(
        &self,
        _fs_ops: &dyn AutostartFs,
        runner: &dyn AutostartCommandRunner,
        env: &DesktopEnv,
        daemon_bin: &Path,
    ) -> Result<(), CoreError> {
        let spec = self.render_spec(env, daemon_bin)?;
        let out = runner.run(
            Path::new("reg"),
            &["delete", WINDOWS_RUN_KEY, "/v", WINDOWS_RUN_VALUE, "/f"],
            spec.creation_flags,
        )?;
        if out.success() {
            return Ok(());
        }

        // Distinguish idempotent deletion of a missing value from a real
        // registry error (e.g. ACL denial): re-query to verify absence.
        let probe = runner.run(
            Path::new("reg"),
            &["query", WINDOWS_RUN_KEY, "/v", WINDOWS_RUN_VALUE],
            spec.creation_flags,
        )?;
        if probe.success() {
            return Err(CoreError::Adapter(format!(
                "reg delete failed (exit {}): {}",
                out.exit_code,
                out.stderr.trim()
            )));
        }
        Ok(())
    }

    fn status(
        &self,
        _fs_ops: &dyn AutostartFs,
        runner: &dyn AutostartCommandRunner,
        env: &DesktopEnv,
        daemon_bin: &Path,
    ) -> Result<AutostartStatusDto, CoreError> {
        let spec = self.render_spec(env, daemon_bin)?;
        let out = runner.run(
            Path::new("reg"),
            &["query", WINDOWS_RUN_KEY, "/v", WINDOWS_RUN_VALUE],
            spec.creation_flags,
        )?;
        Ok(AutostartStatusDto {
            enabled: out.success(),
            supported: true,
            platform: "windows".to_owned(),
            method: "hkcu_run".to_owned(),
            target: spec.target,
            requires_approval: false,
        })
    }
}
