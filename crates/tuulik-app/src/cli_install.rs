//! Tri-platform self-CLI `PATH` registration (`tuulik` / `tuulik-beta` /
//! `tuulik-dev`).
//!
//! Encapsulates OS-specific CLI installation, status probing, and removal
//! behind [`CliInstallAdapter`] and [`CliInstallFactory`], compiling all three
//! platforms unconditionally on every host (`unsafe_code = "deny"`):
//! - **macOS**: symlink `/usr/local/bin/<cmd>` (with `/usr/bin/osascript` JXA
//!   `administratorPrivileges` fallback on `PermissionDenied`, passing paths
//!   exclusively via `TUULIK_CLI_*` env vars), and strict symlink-target guard
//!   before uninstalling.
//! - **Linux**: atomic symlink `~/.local/bin/<cmd>`, `PATH` membership and
//!   system package (`/usr/bin/<cmd>`) shadowing detection, and self-binary
//!   overwrite/delete guard.
//! - **Windows**: copy `tuulik.exe`, `tuulik-app.exe`, and (if present)
//!   `tuulik-daemon.exe` into `%LOCALAPPDATA%\Programs\<channel>\bin\` and
//!   idempotently manage User `Path` via
//!   `%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe` with
//!   `CREATE_NO_WINDOW` (`0x0800_0000`).

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use tuulik_daemon::platform::{
    AppChannel, DesktopOs, WINDOWS_CREATE_NO_WINDOW,
    auth::resolve_windows_powershell_path,
};

/// Absolute path to macOS `osascript` binary.
pub const MACOS_OSASCRIPT_PATH: &str = "/usr/bin/osascript";

const MACOS_ADMIN_INSTALL_JXA: &str = "\
ObjC.import('Foundation');\
const env = $.NSProcessInfo.processInfo.environment;\
const src = ObjC.unwrap(env.objectForKey('TUULIK_CLI_SRC'));\
const dst = ObjC.unwrap(env.objectForKey('TUULIK_CLI_DST'));\
const dir = ObjC.unwrap(env.objectForKey('TUULIK_CLI_DIR'));\
if (!src || !dst || !dir) { throw new Error('missing TUULIK_CLI_* env'); }\
const q = (s) => \"'\" + String(s).replace(/'/g, \"'\\\\''\") + \"'\";\
const app = Application.currentApplication();\
app.includeStandardAdditions = true;\
app.doShellScript(\
'mkdir -p ' + q(dir) + ' && ln -sf ' + q(src) + ' ' + q(dst),\
{ administratorPrivileges: true }\
);";

const MACOS_ADMIN_UNINSTALL_JXA: &str = "\
ObjC.import('Foundation');\
const env = $.NSProcessInfo.processInfo.environment;\
const dst = ObjC.unwrap(env.objectForKey('TUULIK_CLI_DST'));\
if (!dst) { throw new Error('missing TUULIK_CLI_DST env'); }\
const q = (s) => \"'\" + String(s).replace(/'/g, \"'\\\\''\") + \"'\";\
const app = Application.currentApplication();\
app.includeStandardAdditions = true;\
app.doShellScript(\
'test -L ' + q(dst) + ' && rm -f ' + q(dst),\
{ administratorPrivileges: true }\
);";

const WIN_GET_USER_PATH_PS: &str =
    "[Environment]::GetEnvironmentVariable('Path', 'User')";

const WIN_ADD_USER_PATH_PS: &str = "\
$dir = $env:TUULIK_BIN_DIR;\
$norm = $dir.Replace('/', '\\').TrimEnd('\\');\
$cur = [Environment]::GetEnvironmentVariable('Path', 'User');\
$parts = @();\
if ($cur) { $parts = @($cur -split ';' | Where-Object { $_.Trim() -ne '' }); }\
$exists = $false;\
foreach ($p in $parts) {\
  if ($p.Trim().Trim('\"').Replace('/', '\\').TrimEnd('\\') -ieq $norm) {\
    $exists = $true; break;\
  }\
}\
if (-not $exists) {\
  $parts += $dir;\
  $next = $parts -join ';';\
  [Environment]::SetEnvironmentVariable('Path', $next, 'User');\
}";

const WIN_REMOVE_USER_PATH_PS: &str = "\
$norm = $env:TUULIK_BIN_DIR.Replace('/', '\\').TrimEnd('\\');\
$cur = [Environment]::GetEnvironmentVariable('Path', 'User');\
if ($cur) {\
  $kept = @($cur -split ';' | Where-Object {\
    $t = $_.Trim().Trim('\"');\
    $t -ne '' -and ($t.Replace('/', '\\').TrimEnd('\\') -ine $norm)\
  });\
  $next = $kept -join ';';\
  [Environment]::SetEnvironmentVariable('Path', $next, 'User');\
}";

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Operating system family for self-CLI `PATH` registration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CliInstallOs {
    MacOs,
    Linux,
    Windows,
}

impl CliInstallOs {
    /// Lowercase platform identifier matching frontend DTO contracts.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MacOs => "macos",
            Self::Linux => "linux",
            Self::Windows => "windows",
        }
    }
}

impl From<DesktopOs> for CliInstallOs {
    fn from(value: DesktopOs) -> Self {
        match value {
            DesktopOs::MacOs => Self::MacOs,
            DesktopOs::Linux => Self::Linux,
            DesktopOs::Windows => Self::Windows,
        }
    }
}

/// Output captured from a [`CliCommandRunner`] invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CliCommandOutput {
    pub status_code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl CliCommandOutput {
    /// Return `true` if the subprocess exited with status code `0`.
    pub const fn success(&self) -> bool {
        self.status_code == 0
    }
}

/// Injectable subprocess execution boundary for cross-OS CLI install tests.
pub trait CliCommandRunner: Send + Sync + fmt::Debug {
    fn run(
        &self,
        program: &Path,
        args: &[&str],
        envs: &[(&str, &str)],
        creation_flags: Option<u32>,
    ) -> io::Result<CliCommandOutput>;
}

/// Production [`CliCommandRunner`] executing real OS subprocesses and enforcing
/// `CREATE_NO_WINDOW` (`0x0800_0000`) on Windows.
#[derive(Clone, Copy, Debug, Default)]
pub struct OsCliCommandRunner;

impl CliCommandRunner for OsCliCommandRunner {
    fn run(
        &self,
        program: &Path,
        args: &[&str],
        envs: &[(&str, &str)],
        creation_flags: Option<u32>,
    ) -> io::Result<CliCommandOutput> {
        let mut cmd = Command::new(program);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (key, value) in envs {
            cmd.env(key, value);
        }

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let flags = creation_flags.unwrap_or(WINDOWS_CREATE_NO_WINDOW);
            cmd.creation_flags(flags);
        }
        #[cfg(not(windows))]
        {
            let _ = creation_flags;
            let _ = WINDOWS_CREATE_NO_WINDOW;
        }

        let output = cmd.output()?;
        Ok(CliCommandOutput {
            status_code: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }
}

/// Environment context needed to resolve CLI install locations and `PATH`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CliInstallEnv {
    pub channel: AppChannel,
    pub home: Option<PathBuf>,
    pub local_appdata: Option<PathBuf>,
    pub path_var: Option<String>,
    pub system_root: Option<String>,
    pub appimage: Option<PathBuf>,
    pub usr_local_bin: PathBuf,
    pub system_bin_dirs: Vec<PathBuf>,
}

impl Default for CliInstallEnv {
    fn default() -> Self {
        Self {
            channel: AppChannel::compiled(),
            home: None,
            local_appdata: None,
            path_var: None,
            system_root: None,
            appimage: None,
            usr_local_bin: PathBuf::from("/usr/local/bin"),
            system_bin_dirs: vec![
                PathBuf::from("/usr/bin"),
                PathBuf::from("/usr/local/bin"),
            ],
        }
    }
}

impl CliInstallEnv {
    /// Capture the current process environment once for CLI operations.
    pub fn current() -> Self {
        let home = std::env::home_dir();
        let local_appdata = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty());
        let path_var = std::env::var("PATH").ok().filter(|s| !s.is_empty());
        let system_root = std::env::var("SystemRoot")
            .or_else(|_| std::env::var("WINDIR"))
            .ok()
            .filter(|s| !s.trim().is_empty());
        let appimage = std::env::var_os("APPIMAGE")
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty());
        Self {
            channel: AppChannel::compiled(),
            home,
            local_appdata,
            path_var,
            system_root,
            appimage,
            usr_local_bin: PathBuf::from("/usr/local/bin"),
            system_bin_dirs: vec![
                PathBuf::from("/usr/bin"),
                PathBuf::from("/usr/local/bin"),
            ],
        }
    }
}

/// Installation status of the Tuulik CLI command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CliInstallStatus {
    Installed {
        path: PathBuf,
        in_path: bool,
        shadowed_by: Option<PathBuf>,
    },
    NotInstalled,
}

/// Serializable DTO returned to the Tauri frontend (`camelCase`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CliInstallStatusDto {
    pub installed: bool,
    pub in_path: bool,
    pub supported: bool,
    pub platform: String,
    pub channel: String,
    pub command_name: String,
    pub install_path: Option<String>,
    pub target_path: String,
    pub shadowed_by: Option<String>,
    pub unavailable_reason: Option<String>,
}

/// Adapter interface encapsulating OS-specific CLI registration lifecycle.
pub trait CliInstallAdapter: Send + Sync + fmt::Debug {
    fn os_kind(&self) -> CliInstallOs;
    fn expected_command_name(&self, channel: AppChannel) -> &'static str;
    fn expected_target_path(&self, env: &CliInstallEnv) -> Option<PathBuf>;
    fn status(
        &self,
        runner: &dyn CliCommandRunner,
        env: &CliInstallEnv,
        current_exe: &Path,
    ) -> io::Result<CliInstallStatus>;
    fn install(
        &self,
        runner: &dyn CliCommandRunner,
        env: &CliInstallEnv,
        current_exe: &Path,
    ) -> io::Result<PathBuf>;
    fn uninstall(
        &self,
        runner: &dyn CliCommandRunner,
        env: &CliInstallEnv,
        current_exe: &Path,
    ) -> io::Result<()>;
}

/// Channel-isolated Unix CLI command name (`tuulik`, `tuulik-beta`,
/// `tuulik-dev`).
pub const fn unix_cli_command_name(channel: AppChannel) -> &'static str {
    match channel {
        AppChannel::Dev => "tuulik-dev",
        AppChannel::Beta => "tuulik-beta",
        AppChannel::Stable => "tuulik",
    }
}

/// Channel-isolated Windows installation directory name under
/// `%LOCALAPPDATA%\Programs\`.
pub const fn windows_install_folder_name(channel: AppChannel) -> &'static str {
    match channel {
        AppChannel::Dev => "tuulik-dev",
        AppChannel::Beta => "tuulik-beta",
        AppChannel::Stable => "tuulik",
    }
}

/// macOS CLI installer (`<usr_local_bin>/<cmd>` + `~/.local/bin/<cmd>`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MacOsCliInstaller;

impl MacOsCliInstaller {
    fn local_bin_in(env: &CliInstallEnv) -> Option<PathBuf> {
        env.home.as_ref().map(|h| h.join(".local").join("bin"))
    }
}

impl CliInstallAdapter for MacOsCliInstaller {
    fn os_kind(&self) -> CliInstallOs {
        CliInstallOs::MacOs
    }

    fn expected_command_name(&self, channel: AppChannel) -> &'static str {
        unix_cli_command_name(channel)
    }

    fn expected_target_path(&self, env: &CliInstallEnv) -> Option<PathBuf> {
        Some(
            env.usr_local_bin
                .join(self.expected_command_name(env.channel)),
        )
    }

    fn status(
        &self,
        _runner: &dyn CliCommandRunner,
        env: &CliInstallEnv,
        current_exe: &Path,
    ) -> io::Result<CliInstallStatus> {
        let Ok(cli_exe) = resolve_cli_binary_for(self.os_kind(), current_exe)
        else {
            return Ok(CliInstallStatus::NotInstalled);
        };
        let cmd_name = self.expected_command_name(env.channel);
        let usr_local_target = env.usr_local_bin.join(cmd_name);
        if path_matches_exe(&usr_local_target, &cli_exe) {
            let shadowed_by = find_unix_path_shadow(
                env.path_var.as_deref(),
                &env.usr_local_bin,
                cmd_name,
                &cli_exe,
            );
            return Ok(CliInstallStatus::Installed {
                path: usr_local_target,
                in_path: true,
                shadowed_by,
            });
        }

        if let Some(local_bin) = Self::local_bin_in(env) {
            let local_target = local_bin.join(cmd_name);
            if path_matches_exe(&local_target, &cli_exe) {
                let in_path =
                    dir_in_path_unix(env.path_var.as_deref(), &local_bin);
                let shadowed_by = find_unix_path_shadow(
                    env.path_var.as_deref(),
                    &local_bin,
                    cmd_name,
                    &cli_exe,
                );
                return Ok(CliInstallStatus::Installed {
                    path: local_target,
                    in_path,
                    shadowed_by,
                });
            }
        }

        Ok(CliInstallStatus::NotInstalled)
    }

    fn install(
        &self,
        runner: &dyn CliCommandRunner,
        env: &CliInstallEnv,
        current_exe: &Path,
    ) -> io::Result<PathBuf> {
        let cli_exe = resolve_cli_binary_for(self.os_kind(), current_exe)?;
        let cmd_name = self.expected_command_name(env.channel);
        let dst = env.usr_local_bin.join(cmd_name);
        match atomic_symlink(&cli_exe, &dst) {
            Ok(()) => Ok(dst),
            Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
                let src_str = cli_exe.to_string_lossy();
                let dst_str = dst.to_string_lossy();
                let dir_str = env.usr_local_bin.to_string_lossy();
                let out = runner.run(
                    Path::new(MACOS_OSASCRIPT_PATH),
                    &["-l", "JavaScript", "-e", MACOS_ADMIN_INSTALL_JXA],
                    &[
                        ("TUULIK_CLI_SRC", src_str.as_ref()),
                        ("TUULIK_CLI_DST", dst_str.as_ref()),
                        ("TUULIK_CLI_DIR", dir_str.as_ref()),
                    ],
                    None,
                )?;
                if out.success() {
                    Ok(dst)
                } else {
                    Err(io::Error::other(format!(
                        "osascript CLI install failed: {}",
                        out.stderr.trim()
                    )))
                }
            }
            Err(err) => Err(err),
        }
    }

    fn uninstall(
        &self,
        runner: &dyn CliCommandRunner,
        env: &CliInstallEnv,
        current_exe: &Path,
    ) -> io::Result<()> {
        let cli_exe = resolve_cli_binary_for(self.os_kind(), current_exe)?;
        let cmd_name = self.expected_command_name(env.channel);
        let usr_dst = env.usr_local_bin.join(cmd_name);
        match fs::symlink_metadata(&usr_dst) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
            Ok(meta) => {
                // Guard: refuse to delete unless `dst` is a symlink pointing
                // directly to our Tuulik CLI binary so third-party programs
                // sharing the command name are never removed.
                if !meta.file_type().is_symlink()
                    || !path_matches_exe(&usr_dst, &cli_exe)
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!(
                            "refusing to remove `{}`: not a symlink pointing to `{}`",
                            usr_dst.display(),
                            cli_exe.display()
                        ),
                    ));
                }
                match fs::remove_file(&usr_dst) {
                    Ok(()) => {}
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                    Err(err)
                        if err.kind() == io::ErrorKind::PermissionDenied =>
                    {
                        let dst_str = usr_dst.to_string_lossy();
                        let out = runner.run(
                            Path::new(MACOS_OSASCRIPT_PATH),
                            &[
                                "-l",
                                "JavaScript",
                                "-e",
                                MACOS_ADMIN_UNINSTALL_JXA,
                            ],
                            &[("TUULIK_CLI_DST", dst_str.as_ref())],
                            None,
                        )?;
                        if !out.success() {
                            return Err(io::Error::other(format!(
                                "osascript CLI uninstall failed: {}",
                                out.stderr.trim()
                            )));
                        }
                    }
                    Err(err) => return Err(err),
                }
            }
        }

        if let Some(local_bin) = Self::local_bin_in(env) {
            let local_dst = local_bin.join(cmd_name);
            if let Ok(meta) = fs::symlink_metadata(&local_dst)
                && meta.file_type().is_symlink()
                && path_matches_exe(&local_dst, &cli_exe)
            {
                fs::remove_file(&local_dst)?;
            }
        }

        Ok(())
    }
}

/// Linux CLI installer (`~/.local/bin/<cmd>` + system package shadow check).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinuxCliInstaller;

impl LinuxCliInstaller {
    fn local_bin_in(env: &CliInstallEnv) -> Option<PathBuf> {
        env.home.as_ref().map(|h| h.join(".local").join("bin"))
    }
}

impl CliInstallAdapter for LinuxCliInstaller {
    fn os_kind(&self) -> CliInstallOs {
        CliInstallOs::Linux
    }

    fn expected_command_name(&self, channel: AppChannel) -> &'static str {
        unix_cli_command_name(channel)
    }

    fn expected_target_path(&self, env: &CliInstallEnv) -> Option<PathBuf> {
        Self::local_bin_in(env)
            .map(|dir| dir.join(self.expected_command_name(env.channel)))
    }

    fn status(
        &self,
        _runner: &dyn CliCommandRunner,
        env: &CliInstallEnv,
        current_exe: &Path,
    ) -> io::Result<CliInstallStatus> {
        let Ok(cli_exe) = resolve_linux_cli_target(env, current_exe) else {
            return Ok(CliInstallStatus::NotInstalled);
        };
        let cmd_name = self.expected_command_name(env.channel);
        for sys_dir in &env.system_bin_dirs {
            if cli_exe == sys_dir.join(cmd_name) {
                return Ok(CliInstallStatus::Installed {
                    path: cli_exe,
                    in_path: true,
                    shadowed_by: None,
                });
            }
        }

        if let Some(local_bin) = Self::local_bin_in(env) {
            let target = local_bin.join(cmd_name);
            if path_matches_exe(&target, &cli_exe) {
                let in_path =
                    dir_in_path_unix(env.path_var.as_deref(), &local_bin);
                let shadowed_by = find_unix_path_shadow(
                    env.path_var.as_deref(),
                    &local_bin,
                    cmd_name,
                    &cli_exe,
                )
                .or_else(|| {
                    (!in_path)
                        .then(|| {
                            find_system_bin_shadow(
                                &env.system_bin_dirs,
                                cmd_name,
                                &cli_exe,
                            )
                        })
                        .flatten()
                });
                return Ok(CliInstallStatus::Installed {
                    path: target,
                    in_path,
                    shadowed_by,
                });
            }
        }

        Ok(CliInstallStatus::NotInstalled)
    }

    fn install(
        &self,
        _runner: &dyn CliCommandRunner,
        env: &CliInstallEnv,
        current_exe: &Path,
    ) -> io::Result<PathBuf> {
        let cli_exe = resolve_linux_cli_target(env, current_exe)?;
        let local_bin = Self::local_bin_in(env).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "no home directory for ~/.local/bin",
            )
        })?;
        let target = local_bin.join(self.expected_command_name(env.channel));

        // Do not overwrite the running binary with a self-referential symlink.
        if is_same_non_symlink_binary(&target, &cli_exe) {
            return Ok(target);
        }

        atomic_symlink(&cli_exe, &target)?;
        Ok(target)
    }

    fn uninstall(
        &self,
        _runner: &dyn CliCommandRunner,
        env: &CliInstallEnv,
        current_exe: &Path,
    ) -> io::Result<()> {
        let cli_exe = resolve_linux_cli_target(env, current_exe)?;
        let local_bin = Self::local_bin_in(env).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "no home directory for ~/.local/bin",
            )
        })?;
        let target = local_bin.join(self.expected_command_name(env.channel));

        match fs::symlink_metadata(&target) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err),
            Ok(meta) => {
                if !meta.file_type().is_symlink()
                    && paths_match_file_or_lexical(&target, &cli_exe)
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!(
                            "refusing to delete the running executable at {}",
                            target.display()
                        ),
                    ));
                }
                if !meta.file_type().is_symlink()
                    || !path_matches_exe(&target, &cli_exe)
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!(
                            "refusing to remove `{}`: not a symlink pointing to `{}`",
                            target.display(),
                            cli_exe.display()
                        ),
                    ));
                }
                fs::remove_file(&target)
            }
        }
    }
}

/// Windows CLI installer (`%LOCALAPPDATA%\Programs\<channel>\bin\tuulik.exe` +
/// User `Path` via absolute PowerShell + `CREATE_NO_WINDOW`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowsCliInstaller;

impl WindowsCliInstaller {
    fn bin_dir_in(env: &CliInstallEnv) -> Option<PathBuf> {
        env.local_appdata
            .as_deref()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .or_else(|| {
                env.home.as_ref().map(|h| h.join("AppData").join("Local"))
            })
            .map(|base| {
                base.join("Programs")
                    .join(windows_install_folder_name(env.channel))
                    .join("bin")
            })
    }

    fn powershell_path(env: &CliInstallEnv) -> PathBuf {
        PathBuf::from(resolve_windows_powershell_path(
            env.system_root.as_deref(),
        ))
    }
}

impl CliInstallAdapter for WindowsCliInstaller {
    fn os_kind(&self) -> CliInstallOs {
        CliInstallOs::Windows
    }

    fn expected_command_name(&self, _channel: AppChannel) -> &'static str {
        "tuulik"
    }

    fn expected_target_path(&self, env: &CliInstallEnv) -> Option<PathBuf> {
        Self::bin_dir_in(env).map(|dir| dir.join("tuulik.exe"))
    }

    fn status(
        &self,
        runner: &dyn CliCommandRunner,
        env: &CliInstallEnv,
        _current_exe: &Path,
    ) -> io::Result<CliInstallStatus> {
        let Some(bin_dir) = Self::bin_dir_in(env) else {
            return Ok(CliInstallStatus::NotInstalled);
        };
        let target_exe = bin_dir.join("tuulik.exe");
        if !target_exe.is_file() {
            return Ok(CliInstallStatus::NotInstalled);
        }

        let ps_exe = Self::powershell_path(env);
        let queried_path = match runner.run(
            &ps_exe,
            &[
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                WIN_GET_USER_PATH_PS,
            ],
            &[],
            Some(WINDOWS_CREATE_NO_WINDOW),
        ) {
            Ok(out) if out.success() => Some(out.stdout),
            _ => env.path_var.clone(),
        };

        let in_path = dir_in_path_windows(queried_path.as_deref(), &bin_dir);
        let shadowed_by = find_windows_path_shadow(
            queried_path.as_deref().or(env.path_var.as_deref()),
            &bin_dir,
            "tuulik.exe",
        );
        Ok(CliInstallStatus::Installed {
            path: target_exe,
            in_path,
            shadowed_by,
        })
    }

    fn install(
        &self,
        runner: &dyn CliCommandRunner,
        env: &CliInstallEnv,
        current_exe: &Path,
    ) -> io::Result<PathBuf> {
        let cli_exe = resolve_cli_binary_for(self.os_kind(), current_exe)?;
        let bin_dir = Self::bin_dir_in(env).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "no local appdata dir for Windows CLI install",
            )
        })?;
        let target_exe = bin_dir.join("tuulik.exe");

        fs::create_dir_all(&bin_dir)?;
        if !paths_equal_windows(&cli_exe, &target_exe) {
            fs::copy(&cli_exe, &target_exe)?;
        }
        // Keep sibling `tuulik-app.exe` and `tuulik-daemon.exe` co-located so
        // `tuulik gui` and `tuulik-app` launched via PATH find their siblings.
        if let Some(src_dir) = cli_exe.parent() {
            for sibling_name in ["tuulik-app.exe", "tuulik-daemon.exe"] {
                let sibling_src = src_dir.join(sibling_name);
                let sibling_dst = bin_dir.join(sibling_name);
                if sibling_src.is_file()
                    && !paths_equal_windows(&sibling_src, &sibling_dst)
                {
                    fs::copy(&sibling_src, &sibling_dst)?;
                }
            }
        }

        let ps_exe = Self::powershell_path(env);
        let bin_dir_str = bin_dir.to_string_lossy();
        let out = runner.run(
            &ps_exe,
            &[
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                WIN_ADD_USER_PATH_PS,
            ],
            &[("TUULIK_BIN_DIR", bin_dir_str.as_ref())],
            Some(WINDOWS_CREATE_NO_WINDOW),
        )?;
        if !out.success() {
            return Err(io::Error::other(format!(
                "powershell SetEnvironmentVariable failed: {}",
                out.stderr.trim()
            )));
        }

        Ok(target_exe)
    }

    fn uninstall(
        &self,
        runner: &dyn CliCommandRunner,
        env: &CliInstallEnv,
        current_exe: &Path,
    ) -> io::Result<()> {
        let cli_exe = resolve_cli_binary_for(self.os_kind(), current_exe)?;
        let bin_dir = Self::bin_dir_in(env).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "no local appdata dir for Windows CLI uninstall",
            )
        })?;
        let ps_exe = Self::powershell_path(env);
        let bin_dir_str = bin_dir.to_string_lossy();
        let out = runner.run(
            &ps_exe,
            &[
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                WIN_REMOVE_USER_PATH_PS,
            ],
            &[("TUULIK_BIN_DIR", bin_dir_str.as_ref())],
            Some(WINDOWS_CREATE_NO_WINDOW),
        )?;
        if !out.success() {
            return Err(io::Error::other(format!(
                "powershell SetEnvironmentVariable failed: {}",
                out.stderr.trim()
            )));
        }

        let target_exe = bin_dir.join("tuulik.exe");
        if !paths_equal_windows(&cli_exe, &target_exe) && target_exe.is_file() {
            match fs::remove_file(&target_exe) {
                Ok(()) => {}
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(err),
            }
        }
        for sibling_name in ["tuulik-app.exe", "tuulik-daemon.exe"] {
            let sibling_dst = bin_dir.join(sibling_name);
            if !paths_equal_windows(current_exe, &sibling_dst)
                && sibling_dst.is_file()
            {
                match fs::remove_file(&sibling_dst) {
                    Ok(()) => {}
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                    Err(err) => return Err(err),
                }
            }
        }

        Ok(())
    }
}

/// Factory selecting the [`CliInstallAdapter`] for the host or a requested OS.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CliInstallFactory;

impl CliInstallFactory {
    /// Detect the current operating system family.
    pub const fn current_os() -> CliInstallOs {
        if cfg!(target_os = "macos") {
            CliInstallOs::MacOs
        } else if cfg!(windows) {
            CliInstallOs::Windows
        } else {
            CliInstallOs::Linux
        }
    }

    /// Instantiate the adapter for a specific target OS (supports cross-OS
    /// unit tests on any host).
    pub fn create_for(os: CliInstallOs) -> Box<dyn CliInstallAdapter> {
        match os {
            CliInstallOs::MacOs => Box::new(MacOsCliInstaller),
            CliInstallOs::Linux => Box::new(LinuxCliInstaller),
            CliInstallOs::Windows => Box::new(WindowsCliInstaller),
        }
    }

    /// Instantiate the adapter for the current host OS.
    pub fn create() -> Box<dyn CliInstallAdapter> {
        Self::create_for(Self::current_os())
    }
}

/// Resolve the `tuulik` CLI executable from `current_exe`.
///
/// When invoked from `tuulik-app` (or `tuulik-app.exe`), resolves the
/// co-located sibling `tuulik` (`tuulik.exe`) after canonicalizing symlinks so
/// `tuulik-app` is never symlinked or copied under the `tuulik` CLI name.
pub fn resolve_cli_binary_for(
    os: CliInstallOs,
    current_exe: &Path,
) -> io::Result<PathBuf> {
    let canonical = fs::canonicalize(current_exe)
        .unwrap_or_else(|_| current_exe.to_path_buf());
    let is_gui = [current_exe, &canonical].iter().any(|path| {
        path.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|name| {
                name.eq_ignore_ascii_case("tuulik-app")
                    || name.eq_ignore_ascii_case("tuulik-app.exe")
            })
    });
    if !is_gui {
        return Ok(current_exe.to_path_buf());
    }

    let sibling_name = match os {
        CliInstallOs::Windows => "tuulik.exe",
        CliInstallOs::MacOs | CliInstallOs::Linux => "tuulik",
    };
    if let Some(parent) = canonical.parent() {
        let sibling = parent.join(sibling_name);
        if sibling.is_file() {
            return Ok(sibling);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!(
            "sibling `{sibling_name}` CLI binary not found next to {}",
            canonical.display()
        ),
    ))
}

fn resolve_linux_cli_target(
    env: &CliInstallEnv,
    current_exe: &Path,
) -> io::Result<PathBuf> {
    if let Some(appimage) = env.appimage.as_deref() {
        if !appimage.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "APPIMAGE path `{}` does not exist or is not a file",
                    appimage.display()
                ),
            ));
        }
        return Ok(appimage.to_path_buf());
    }
    resolve_cli_binary_for(CliInstallOs::Linux, current_exe)
}

/// Resolve the `tuulik` CLI executable for the current host OS.
pub fn resolve_cli_binary(current_exe: &Path) -> io::Result<PathBuf> {
    resolve_cli_binary_for(CliInstallFactory::current_os(), current_exe)
}

/// Build a UI-facing [`CliInstallStatusDto`] using an explicit OS, runner,
/// environment, and executable path.
pub fn probe_cli_install_status_with(
    os: CliInstallOs,
    runner: &dyn CliCommandRunner,
    env: &CliInstallEnv,
    current_exe: &Path,
) -> io::Result<CliInstallStatusDto> {
    let adapter = CliInstallFactory::create_for(os);
    let command_name = adapter.expected_command_name(env.channel).to_owned();
    let target_path = adapter
        .expected_target_path(env)
        .map_or_else(String::new, |p| p.to_string_lossy().into_owned());
    let platform = os.as_str().to_owned();
    let channel = env.channel.as_str().to_owned();

    let resolved = match os {
        CliInstallOs::Linux => resolve_linux_cli_target(env, current_exe),
        CliInstallOs::MacOs | CliInstallOs::Windows => {
            resolve_cli_binary_for(os, current_exe)
        }
    };
    match resolved {
        Ok(_) => {
            let status = adapter.status(runner, env, current_exe)?;
            match status {
                CliInstallStatus::Installed {
                    path,
                    in_path,
                    shadowed_by,
                } => Ok(CliInstallStatusDto {
                    installed: true,
                    in_path,
                    supported: true,
                    platform,
                    channel,
                    command_name,
                    install_path: Some(path.to_string_lossy().into_owned()),
                    target_path,
                    shadowed_by: shadowed_by
                        .map(|p| p.to_string_lossy().into_owned()),
                    unavailable_reason: None,
                }),
                CliInstallStatus::NotInstalled => Ok(CliInstallStatusDto {
                    installed: false,
                    in_path: false,
                    supported: true,
                    platform,
                    channel,
                    command_name,
                    install_path: None,
                    target_path,
                    shadowed_by: None,
                    unavailable_reason: None,
                }),
            }
        }
        Err(err) => Ok(CliInstallStatusDto {
            installed: false,
            in_path: false,
            supported: false,
            platform,
            channel,
            command_name,
            install_path: None,
            target_path,
            shadowed_by: None,
            unavailable_reason: Some(err.to_string()),
        }),
    }
}

/// Probe CLI installation status for the current host process.
pub fn current_cli_status_dto() -> io::Result<CliInstallStatusDto> {
    let current_exe = std::env::current_exe()?;
    probe_cli_install_status_with(
        CliInstallFactory::current_os(),
        &OsCliCommandRunner,
        &CliInstallEnv::current(),
        &current_exe,
    )
}

/// Install the CLI command for the current host process and return updated DTO.
pub fn install_current_cli_dto() -> io::Result<CliInstallStatusDto> {
    let current_exe = std::env::current_exe()?;
    let env = CliInstallEnv::current();
    let runner = OsCliCommandRunner;
    let adapter = CliInstallFactory::create();
    let _ = adapter.install(&runner, &env, &current_exe)?;
    probe_cli_install_status_with(
        CliInstallFactory::current_os(),
        &runner,
        &env,
        &current_exe,
    )
}

/// Uninstall the CLI command for the current host process and return updated
/// DTO.
pub fn uninstall_current_cli_dto() -> io::Result<CliInstallStatusDto> {
    let current_exe = std::env::current_exe()?;
    let env = CliInstallEnv::current();
    let runner = OsCliCommandRunner;
    let adapter = CliInstallFactory::create();
    adapter.uninstall(&runner, &env, &current_exe)?;
    probe_cli_install_status_with(
        CliInstallFactory::current_os(),
        &runner,
        &env,
        &current_exe,
    )
}

fn create_symlink(src: &Path, dst: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(src, dst)
    }
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_file(src, dst)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (src, dst);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "symlinks are unsupported on this platform",
        ))
    }
}

fn atomic_symlink(src: &Path, dst: &Path) -> io::Result<()> {
    let parent = dst.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "symlink destination has no parent directory",
        )
    })?;
    fs::create_dir_all(parent)?;

    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp =
        parent.join(format!(".tuulik-cli-link.{}.{seq}", std::process::id()));
    if let Err(err) = create_symlink(src, &tmp) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp, dst) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

fn path_matches_exe(candidate: &Path, current_exe: &Path) -> bool {
    if fs::symlink_metadata(candidate).is_err() {
        return false;
    }
    if candidate == current_exe {
        return true;
    }
    if let Ok(link_target) = fs::read_link(candidate) {
        let resolved = if link_target.is_absolute() {
            link_target
        } else {
            candidate
                .parent()
                .map_or_else(|| link_target.clone(), |p| p.join(&link_target))
        };
        if resolved == current_exe {
            return true;
        }
        if let (Ok(c_res), Ok(c_exe)) =
            (fs::canonicalize(&resolved), fs::canonicalize(current_exe))
            && c_res == c_exe
        {
            return true;
        }
    }
    if let (Ok(c_cand), Ok(c_exe)) =
        (fs::canonicalize(candidate), fs::canonicalize(current_exe))
    {
        return c_cand == c_exe;
    }
    false
}

fn paths_match_file_or_lexical(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    if let (Ok(ca), Ok(cb)) = (fs::canonicalize(a), fs::canonicalize(b)) {
        return ca == cb;
    }
    false
}

fn is_same_non_symlink_binary(target: &Path, current_exe: &Path) -> bool {
    fs::symlink_metadata(target)
        .is_ok_and(|meta| !meta.file_type().is_symlink())
        && paths_match_file_or_lexical(target, current_exe)
}

fn split_unix_path_entries(path_var: &str) -> Vec<String> {
    let parts: Vec<&str> = path_var.split(':').collect();
    let mut entries = Vec::new();
    let mut idx = 0;
    while idx < parts.len() {
        let cur = parts[idx].trim();
        // Keep `C:\...` Windows drive prefixes intact in cross-OS tests.
        if cur.len() == 1
            && cur.as_bytes()[0].is_ascii_alphabetic()
            && idx + 1 < parts.len()
            && parts[idx + 1].starts_with('\\')
        {
            entries.push(format!("{cur}:{}", parts[idx + 1].trim_end()));
            idx += 2;
        } else {
            if !cur.is_empty() {
                entries.push(cur.to_string());
            }
            idx += 1;
        }
    }
    entries
}

fn strip_trailing_slashes_unix(path: &Path) -> &str {
    let raw = path.to_str().unwrap_or_default();
    if raw == "/" {
        return "/";
    }
    let trimmed = raw.trim_end_matches('/');
    if trimmed.is_empty() {
        return "/";
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() > 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes[2] == b'\\'
    {
        let mut end = trimmed.len();
        while end > 3 && bytes[end - 1] == b'\\' {
            end -= 1;
        }
        return &trimmed[..end];
    }
    trimmed
}

fn dir_in_path_unix(path_var: Option<&str>, dir: &Path) -> bool {
    let Some(path_var) = path_var else {
        return false;
    };
    let target_norm = strip_trailing_slashes_unix(dir);
    let target_canon = fs::canonicalize(dir).ok();
    for entry in split_unix_path_entries(path_var) {
        if strip_trailing_slashes_unix(Path::new(&entry)) == target_norm {
            return true;
        }
        if let Some(ref tc) = target_canon
            && fs::canonicalize(&entry).ok().as_ref() == Some(tc)
        {
            return true;
        }
    }
    false
}

fn find_unix_path_shadow(
    path_var: Option<&str>,
    install_dir: &Path,
    cmd_name: &str,
    cli_exe: &Path,
) -> Option<PathBuf> {
    let path_var = path_var?;
    let install_norm = strip_trailing_slashes_unix(install_dir);
    let install_canon = fs::canonicalize(install_dir).ok();
    for entry in split_unix_path_entries(path_var) {
        let entry_path = Path::new(&entry);
        let same_dir = strip_trailing_slashes_unix(entry_path) == install_norm
            || install_canon.as_ref().is_some_and(|ic| {
                fs::canonicalize(entry_path).ok().as_ref() == Some(ic)
            });
        if same_dir {
            return None;
        }
        let candidate = entry_path.join(cmd_name);
        if fs::symlink_metadata(&candidate).is_ok()
            && !path_matches_exe(&candidate, cli_exe)
        {
            return Some(candidate);
        }
    }
    None
}

fn find_system_bin_shadow(
    system_bin_dirs: &[PathBuf],
    cmd_name: &str,
    cli_exe: &Path,
) -> Option<PathBuf> {
    for dir in system_bin_dirs {
        let candidate = dir.join(cmd_name);
        if fs::symlink_metadata(&candidate).is_ok()
            && !path_matches_exe(&candidate, cli_exe)
        {
            return Some(candidate);
        }
    }
    None
}

fn normalize_windows_path(raw: &str) -> String {
    let mut s = raw.trim().trim_matches('"').replace('\\', "/");
    if let Some(stripped) = s.strip_prefix("//?/") {
        s = stripped.to_string();
    }
    while s.len() > 1 && s.ends_with('/') {
        let bytes = s.as_bytes();
        // Preserve drive root like `C:/`.
        if bytes.len() == 3 && bytes[1] == b':' {
            break;
        }
        s.pop();
    }
    s
}

fn dir_in_path_windows(path_var: Option<&str>, dir: &Path) -> bool {
    let Some(path_var) = path_var else {
        return false;
    };
    let target_norm = normalize_windows_path(&dir.to_string_lossy());
    for entry in path_var.split(';') {
        let trimmed = entry.trim();
        if trimmed.is_empty() {
            continue;
        }
        if normalize_windows_path(trimmed).eq_ignore_ascii_case(&target_norm) {
            return true;
        }
    }
    false
}

fn find_windows_path_shadow(
    path_var: Option<&str>,
    install_dir: &Path,
    exe_name: &str,
) -> Option<PathBuf> {
    let path_var = path_var?;
    let target_norm = normalize_windows_path(&install_dir.to_string_lossy());
    for entry in path_var.split(';') {
        let trimmed = entry.trim().trim_matches('"');
        if trimmed.is_empty() {
            continue;
        }
        if normalize_windows_path(trimmed).eq_ignore_ascii_case(&target_norm) {
            return None;
        }
        let candidate = Path::new(trimmed).join(exe_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn paths_equal_windows(a: &Path, b: &Path) -> bool {
    if normalize_windows_path(&a.to_string_lossy())
        .eq_ignore_ascii_case(&normalize_windows_path(&b.to_string_lossy()))
    {
        return true;
    }
    if let (Ok(ca), Ok(cb)) = (fs::canonicalize(a), fs::canonicalize(b)) {
        return ca == cb;
    }
    false
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use super::*;

    type RecordedCall =
        (PathBuf, Vec<String>, Vec<(String, String)>, Option<u32>);

    #[derive(Debug, Default)]
    struct ScriptedRunner {
        calls: Mutex<Vec<RecordedCall>>,
        responses: Mutex<VecDeque<io::Result<CliCommandOutput>>>,
        default_output: Mutex<Option<CliCommandOutput>>,
    }

    impl ScriptedRunner {
        fn with_default(out: CliCommandOutput) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                responses: Mutex::new(VecDeque::new()),
                default_output: Mutex::new(Some(out)),
            }
        }

        fn with_results(seq: Vec<io::Result<CliCommandOutput>>) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                responses: Mutex::new(VecDeque::from(seq)),
                default_output: Mutex::new(None),
            }
        }

        fn calls(&self) -> Vec<RecordedCall> {
            self.calls.lock().expect("lock calls").clone()
        }
    }

    impl CliCommandRunner for ScriptedRunner {
        fn run(
            &self,
            program: &Path,
            args: &[&str],
            envs: &[(&str, &str)],
            creation_flags: Option<u32>,
        ) -> io::Result<CliCommandOutput> {
            self.calls.lock().expect("lock calls").push((
                program.to_path_buf(),
                args.iter().map(|s| (*s).to_owned()).collect(),
                envs.iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
                creation_flags,
            ));
            let next = self.responses.lock().expect("lock resp").pop_front();
            if let Some(res) = next {
                return res;
            }
            let def = self.default_output.lock().expect("lock def").clone();
            if let Some(out) = def {
                return Ok(out);
            }
            Ok(CliCommandOutput {
                status_code: 0,
                stdout: String::new(),
                stderr: String::new(),
            })
        }
    }

    fn ok_out(stdout: &str) -> CliCommandOutput {
        CliCommandOutput {
            status_code: 0,
            stdout: stdout.to_owned(),
            stderr: String::new(),
        }
    }

    fn err_out(code: i32, stderr: &str) -> CliCommandOutput {
        CliCommandOutput {
            status_code: code,
            stdout: String::new(),
            stderr: stderr.to_owned(),
        }
    }

    #[test]
    fn env_default_sets_usr_local_bin_and_compiled_channel() {
        let env = CliInstallEnv::default();
        assert_eq!(env.usr_local_bin, PathBuf::from("/usr/local/bin"));
        assert_eq!(env.channel, AppChannel::compiled());
    }

    #[test]
    fn factory_creates_all_three_os_adapters_and_channel_targets() {
        let mac = CliInstallFactory::create_for(CliInstallOs::MacOs);
        let linux = CliInstallFactory::create_for(CliInstallOs::Linux);
        let win = CliInstallFactory::create_for(CliInstallOs::Windows);

        assert_eq!(mac.os_kind(), CliInstallOs::MacOs);
        assert_eq!(linux.os_kind(), CliInstallOs::Linux);
        assert_eq!(win.os_kind(), CliInstallOs::Windows);
        assert_eq!(
            CliInstallFactory::create().os_kind(),
            CliInstallFactory::current_os()
        );

        assert_eq!(mac.expected_command_name(AppChannel::Stable), "tuulik");
        assert_eq!(mac.expected_command_name(AppChannel::Beta), "tuulik-beta");
        assert_eq!(mac.expected_command_name(AppChannel::Dev), "tuulik-dev");
        assert_eq!(linux.expected_command_name(AppChannel::Stable), "tuulik");
        assert_eq!(
            linux.expected_command_name(AppChannel::Beta),
            "tuulik-beta"
        );
        assert_eq!(linux.expected_command_name(AppChannel::Dev), "tuulik-dev");
        assert_eq!(win.expected_command_name(AppChannel::Dev), "tuulik");
    }

    #[test]
    fn macos_cli_installer_isolates_channels_and_guards_foreign_targets() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = temp.path().join("home");
        let usr_local_bin = temp.path().join("usr_local_bin");
        fs::create_dir_all(&home).expect("home");
        fs::create_dir_all(&usr_local_bin).expect("usr_local_bin");

        let exe_dir = temp.path().join("Tuulik Dev.app/Contents/MacOS");
        fs::create_dir_all(&exe_dir).expect("exe_dir");
        let current_exe = exe_dir.join("tuulik");
        fs::write(&current_exe, b"bin").expect("write bin");

        let adapter = CliInstallFactory::create_for(CliInstallOs::MacOs);
        let runner = ScriptedRunner::with_default(ok_out(""));

        for (channel, expected_cmd) in [
            (AppChannel::Dev, "tuulik-dev"),
            (AppChannel::Beta, "tuulik-beta"),
            (AppChannel::Stable, "tuulik"),
        ] {
            let env = CliInstallEnv {
                channel,
                home: Some(home.clone()),
                local_appdata: None,
                path_var: Some("/usr/local/bin:/usr/bin:/bin".to_owned()),
                system_root: None,
                appimage: None,
                usr_local_bin: usr_local_bin.clone(),
                system_bin_dirs: Vec::new(),
            };
            assert_eq!(
                adapter.status(&runner, &env, &current_exe).expect("status"),
                CliInstallStatus::NotInstalled
            );

            let dst = adapter
                .install(&runner, &env, &current_exe)
                .expect("install");
            assert_eq!(dst, usr_local_bin.join(expected_cmd));
            assert!(runner.calls().is_empty());

            assert_eq!(
                adapter.status(&runner, &env, &current_exe).expect("status"),
                CliInstallStatus::Installed {
                    path: dst.clone(),
                    in_path: true,
                    shadowed_by: None,
                }
            );

            adapter
                .uninstall(&runner, &env, &current_exe)
                .expect("uninstall");
            assert!(fs::symlink_metadata(&dst).is_err());
        }

        // Guard 1: refusing to delete a third-party regular file at dst.
        let dev_env = CliInstallEnv {
            channel: AppChannel::Dev,
            home: Some(home),
            local_appdata: None,
            path_var: None,
            system_root: None,
            appimage: None,
            usr_local_bin: usr_local_bin.clone(),
            system_bin_dirs: Vec::new(),
        };
        let third_party_bin = usr_local_bin.join("tuulik-dev");
        fs::write(&third_party_bin, b"third-party").expect("write foreign");
        let err = adapter
            .uninstall(&runner, &dev_env, &current_exe)
            .expect_err("must refuse deleting regular file");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(third_party_bin.is_file());
        fs::remove_file(&third_party_bin).expect("cleanup");

        // Guard 2: refusing to delete a symlink pointing to a different binary.
        let other_exe = temp.path().join("other-cli");
        fs::write(&other_exe, b"other").expect("write other");
        create_symlink(&other_exe, &third_party_bin).expect("symlink other");
        let err = adapter
            .uninstall(&runner, &dev_env, &current_exe)
            .expect_err("must refuse deleting symlink to foreign target");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(fs::symlink_metadata(&third_party_bin).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn macos_cli_installer_permission_denied_uses_abs_osascript_and_env_jxa() {
        use std::os::unix::fs::PermissionsExt as _;

        let temp = tempfile::tempdir().expect("tempdir");
        let readonly_dir = temp.path().join("readonly_bin");
        fs::create_dir_all(&readonly_dir).expect("mkdir");
        let malicious_exe = temp.path().join("Tuulik 'quoted' $(pwn)");
        fs::write(&malicious_exe, b"bin").expect("write");

        let mut perms =
            fs::metadata(&readonly_dir).expect("meta").permissions();
        perms.set_mode(0o555);
        fs::set_permissions(&readonly_dir, perms).expect("chmod 555");

        let env = CliInstallEnv {
            channel: AppChannel::Stable,
            home: Some(temp.path().join("home")),
            local_appdata: None,
            path_var: None,
            system_root: None,
            appimage: None,
            usr_local_bin: readonly_dir.clone(),
            system_bin_dirs: Vec::new(),
        };
        let adapter = CliInstallFactory::create_for(CliInstallOs::MacOs);
        let runner = ScriptedRunner::with_default(ok_out(""));

        let res = adapter.install(&runner, &env, &malicious_exe);

        let mut restore =
            fs::metadata(&readonly_dir).expect("meta").permissions();
        restore.set_mode(0o755);
        let _ = fs::set_permissions(&readonly_dir, restore);

        let dst = res.expect("osascript install");
        assert_eq!(dst, readonly_dir.join("tuulik"));

        let calls = runner.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, PathBuf::from(MACOS_OSASCRIPT_PATH));
        assert_eq!(calls[0].1[0], "-l");
        assert_eq!(calls[0].1[1], "JavaScript");
        assert_eq!(calls[0].1[2], "-e");
        let script = &calls[0].1[3];
        assert!(script.contains("NSProcessInfo"));
        assert!(script.contains("administratorPrivileges"));
        assert!(!script.contains("pwn"));
        assert!(calls[0].2.iter().any(|(k, v)| {
            k == "TUULIK_CLI_SRC" && v == &malicious_exe.to_string_lossy()
        }));
        assert!(calls[0].2.iter().any(|(k, v)| {
            k == "TUULIK_CLI_DST" && v == &dst.to_string_lossy()
        }));
        assert!(calls[0].2.iter().any(|(k, v)| {
            k == "TUULIK_CLI_DIR" && v == &readonly_dir.to_string_lossy()
        }));

        // Uninstall fallback via /usr/bin/osascript when symlink points to
        // our CLI in a read-only directory.
        create_symlink(&malicious_exe, &dst).expect("symlink");
        let mut perms2 =
            fs::metadata(&readonly_dir).expect("meta").permissions();
        perms2.set_mode(0o555);
        fs::set_permissions(&readonly_dir, perms2).expect("chmod 555");

        let un_runner = ScriptedRunner::with_default(ok_out(""));
        let un_res = adapter.uninstall(&un_runner, &env, &malicious_exe);

        let mut restore2 =
            fs::metadata(&readonly_dir).expect("meta").permissions();
        restore2.set_mode(0o755);
        let _ = fs::set_permissions(&readonly_dir, restore2);

        un_res.expect("osascript uninstall");
        let un_calls = un_runner.calls();
        assert_eq!(un_calls.len(), 1);
        assert_eq!(un_calls[0].0, PathBuf::from(MACOS_OSASCRIPT_PATH));
        assert!(un_calls[0].2.iter().any(|(k, v)| {
            k == "TUULIK_CLI_DST" && v == &dst.to_string_lossy()
        }));
    }

    #[test]
    fn linux_cli_installer_lifecycle_shadow_detection_and_self_guard() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = temp.path().join("home");
        fs::create_dir_all(&home).expect("home");
        let local_bin = home.join(".local").join("bin");
        let sys_usr_bin = temp.path().join("sys_usr_bin");
        fs::create_dir_all(&sys_usr_bin).expect("sys_usr_bin");
        let current_exe = temp.path().join("opt/tuulik/tuulik");
        fs::create_dir_all(current_exe.parent().expect("parent")).expect("dir");
        fs::write(&current_exe, b"bin").expect("write");

        let adapter = CliInstallFactory::create_for(CliInstallOs::Linux);
        let runner = ScriptedRunner::with_default(ok_out(""));

        let env = CliInstallEnv {
            channel: AppChannel::Stable,
            home: Some(home),
            local_appdata: None,
            path_var: Some(sys_usr_bin.display().to_string()),
            system_root: None,
            appimage: None,
            usr_local_bin: PathBuf::from("/usr/local/bin"),
            system_bin_dirs: vec![sys_usr_bin.clone()],
        };

        // System package binary reports Installed + in_path: true.
        let sys_pkg_bin = sys_usr_bin.join("tuulik");
        fs::write(&sys_pkg_bin, b"sys-pkg").expect("write sys pkg");
        assert_eq!(
            adapter
                .status(&runner, &env, &sys_pkg_bin)
                .expect("sys status"),
            CliInstallStatus::Installed {
                path: sys_pkg_bin.clone(),
                in_path: true,
                shadowed_by: None,
            }
        );

        // Install portable binary into ~/.local/bin/tuulik.
        let target = adapter
            .install(&runner, &env, &current_exe)
            .expect("install");
        assert_eq!(target, local_bin.join("tuulik"));

        // Detects missing ~/.local/bin in PATH and system package shadow.
        assert_eq!(
            adapter.status(&runner, &env, &current_exe).expect("status"),
            CliInstallStatus::Installed {
                path: target.clone(),
                in_path: false,
                shadowed_by: Some(sys_pkg_bin.clone()),
            }
        );

        // When sys_usr_bin appears earlier in PATH than local_bin, shadow
        // points to sys_pkg_bin even though local_bin is in PATH.
        let env_shadowed = CliInstallEnv {
            path_var: Some(format!(
                "{}:{}",
                sys_usr_bin.display(),
                local_bin.display()
            )),
            ..env.clone()
        };
        assert_eq!(
            adapter
                .status(&runner, &env_shadowed, &current_exe)
                .expect("shadowed status"),
            CliInstallStatus::Installed {
                path: target.clone(),
                in_path: true,
                shadowed_by: Some(sys_pkg_bin),
            }
        );

        // When local_bin comes first in PATH, system_bin_dirs behind it does
        // not shadow the active CLI command.
        let env_clean = CliInstallEnv {
            path_var: Some(format!(
                "{}:/bin:{}",
                local_bin.display(),
                sys_usr_bin.display()
            )),
            ..env
        };
        assert_eq!(
            adapter
                .status(&runner, &env_clean, &current_exe)
                .expect("clean status"),
            CliInstallStatus::Installed {
                path: target.clone(),
                in_path: true,
                shadowed_by: None,
            }
        );

        adapter
            .uninstall(&runner, &env_clean, &current_exe)
            .expect("uninstall");
        assert!(fs::symlink_metadata(&target).is_err());

        // AppImage mode: targets the persistent `APPIMAGE` file instead of the
        // transient `/tmp/.mount_...` executable, and fails closed if missing.
        let appimage_file = temp.path().join("Tuulik.AppImage");
        fs::write(&appimage_file, b"appimage").expect("write appimage");
        let mount_exe = temp.path().join("mount/usr/bin/tuulik-app");
        fs::create_dir_all(mount_exe.parent().expect("mount parent"))
            .expect("mkdir mount");
        fs::write(&mount_exe, b"mount-gui").expect("write mount gui");
        fs::write(
            mount_exe.parent().expect("mount parent").join("tuulik"),
            b"mount-cli",
        )
        .expect("write mount cli");
        let appimage_env = CliInstallEnv {
            appimage: Some(appimage_file.clone()),
            ..env_clean.clone()
        };
        let appimage_dst = adapter
            .install(&runner, &appimage_env, &mount_exe)
            .expect("appimage install");
        assert_eq!(
            fs::read_link(&appimage_dst).expect("read_link"),
            appimage_file
        );
        assert_eq!(
            adapter
                .status(&runner, &appimage_env, &mount_exe)
                .expect("appimage status"),
            CliInstallStatus::Installed {
                path: appimage_dst,
                in_path: true,
                shadowed_by: None,
            }
        );
        adapter
            .uninstall(&runner, &appimage_env, &mount_exe)
            .expect("appimage uninstall");
        let missing_appimage_env = CliInstallEnv {
            appimage: Some(temp.path().join("Missing.AppImage")),
            ..env_clean.clone()
        };
        assert_eq!(
            adapter
                .install(&runner, &missing_appimage_env, &mount_exe)
                .expect_err("missing APPIMAGE must fail closed")
                .kind(),
            io::ErrorKind::NotFound
        );
        let missing_dto = probe_cli_install_status_with(
            CliInstallOs::Linux,
            &runner,
            &missing_appimage_env,
            &mount_exe,
        )
        .expect("probe missing appimage");
        assert!(!missing_dto.supported);
        assert!(missing_dto.unavailable_reason.is_some());

        // Self-binary guard: never overwrite or delete running executable.
        fs::create_dir_all(&local_bin).expect("local_bin");
        fs::write(&target, b"self-bin").expect("self");
        assert_eq!(
            adapter.install(&runner, &env_clean, &target).expect("noop"),
            target
        );
        let err = adapter
            .uninstall(&runner, &env_clean, &target)
            .expect_err("must refuse deleting self");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(target.is_file());
    }

    #[test]
    fn windows_cli_installer_channels_siblings_and_create_no_window() {
        let temp = tempfile::tempdir().expect("tempdir");
        let local_appdata = temp.path().join("LocalAppData");
        let src_dir = temp.path().join("Portable");
        fs::create_dir_all(&src_dir).expect("src_dir");
        let cli_win = src_dir.join("tuulik.exe");
        let app_win = src_dir.join("tuulik-app.exe");
        let daemon_win = src_dir.join("tuulik-daemon.exe");
        fs::write(&cli_win, b"MZ-cli").expect("cli");
        fs::write(&app_win, b"MZ-app").expect("app");
        fs::write(&daemon_win, b"MZ-daemon").expect("daemon");

        let adapter = CliInstallFactory::create_for(CliInstallOs::Windows);
        let expected_ps = PathBuf::from(
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
        );

        for (channel, folder) in [
            (AppChannel::Dev, "tuulik-dev"),
            (AppChannel::Beta, "tuulik-beta"),
            (AppChannel::Stable, "tuulik"),
        ] {
            let env = CliInstallEnv {
                channel,
                home: Some(temp.path().join("home")),
                local_appdata: Some(local_appdata.clone()),
                path_var: None,
                system_root: Some(r"C:\Windows".to_owned()),
                appimage: None,
                usr_local_bin: PathBuf::from("/usr/local/bin"),
                system_bin_dirs: Vec::new(),
            };
            let expected_dir =
                local_appdata.join("Programs").join(folder).join("bin");
            let expected_exe = expected_dir.join("tuulik.exe");

            let r_install = ScriptedRunner::with_default(ok_out(""));
            let dst = adapter
                .install(&r_install, &env, &app_win)
                .expect("win install");
            assert_eq!(dst, expected_exe);
            assert_eq!(fs::read(&expected_exe).expect("read cli"), b"MZ-cli");
            assert_eq!(
                fs::read(expected_dir.join("tuulik-app.exe")).expect("app"),
                b"MZ-app"
            );
            assert_eq!(
                fs::read(expected_dir.join("tuulik-daemon.exe"))
                    .expect("daemon"),
                b"MZ-daemon"
            );

            let inst_calls = r_install.calls();
            assert_eq!(inst_calls.len(), 1);
            assert_eq!(inst_calls[0].0, expected_ps);
            assert_eq!(inst_calls[0].3, Some(WINDOWS_CREATE_NO_WINDOW));
            assert!(inst_calls[0].2.iter().any(|(k, v)| {
                k == "TUULIK_BIN_DIR" && v == &expected_dir.to_string_lossy()
            }));

            let r_in_path = ScriptedRunner::with_default(ok_out(&format!(
                "C:\\Windows\\System32;{}\\\r\n",
                expected_dir.to_string_lossy().replace('/', "\\")
            )));
            assert_eq!(
                adapter
                    .status(&r_in_path, &env, &app_win)
                    .expect("win status"),
                CliInstallStatus::Installed {
                    path: expected_exe.clone(),
                    in_path: true,
                    shadowed_by: None,
                }
            );
            assert_eq!(r_in_path.calls()[0].3, Some(WINDOWS_CREATE_NO_WINDOW));

            let r_ps_fail =
                ScriptedRunner::with_results(vec![Ok(err_out(1, "ps err"))]);
            let env_fallback = CliInstallEnv {
                path_var: Some(format!("C:\\Tools;{}", expected_dir.display())),
                ..env.clone()
            };
            assert_eq!(
                adapter
                    .status(&r_ps_fail, &env_fallback, &app_win)
                    .expect("win fallback status"),
                CliInstallStatus::Installed {
                    path: expected_exe.clone(),
                    in_path: true,
                    shadowed_by: None,
                }
            );

            let r_un = ScriptedRunner::with_default(ok_out(""));
            adapter
                .uninstall(&r_un, &env, &app_win)
                .expect("win uninstall");
            assert!(!expected_exe.exists());
            assert!(!expected_dir.join("tuulik-app.exe").exists());
            assert!(!expected_dir.join("tuulik-daemon.exe").exists());
            assert_eq!(r_un.calls()[0].0, expected_ps);
            assert_eq!(r_un.calls()[0].3, Some(WINDOWS_CREATE_NO_WINDOW));
        }

        // PowerShell failure propagates on install/uninstall.
        let r_err = ScriptedRunner::with_default(err_out(1, "access denied"));
        let env_err = CliInstallEnv {
            channel: AppChannel::Stable,
            home: None,
            local_appdata: Some(local_appdata),
            path_var: None,
            system_root: None,
            appimage: None,
            usr_local_bin: PathBuf::from("/usr/local/bin"),
            system_bin_dirs: Vec::new(),
        };
        assert!(adapter.install(&r_err, &env_err, &cli_win).is_err());
        assert!(adapter.uninstall(&r_err, &env_err, &cli_win).is_err());
    }

    #[test]
    fn gui_executable_never_masquerades_as_cli_binary() {
        let temp = tempfile::tempdir().expect("tempdir");
        let app_dir = temp.path().join("bin_dir");
        fs::create_dir_all(&app_dir).expect("mkdir");

        let gui_unix = app_dir.join("tuulik-app");
        fs::write(&gui_unix, b"gui").expect("write gui");

        // Missing sibling `tuulik` must fail closed instead of returning GUI.
        for os in [CliInstallOs::MacOs, CliInstallOs::Linux] {
            let err = resolve_cli_binary_for(os, &gui_unix)
                .expect_err("must fail closed");
            assert_eq!(err.kind(), io::ErrorKind::NotFound);
        }

        let cli_unix = app_dir.join("tuulik");
        fs::write(&cli_unix, b"cli").expect("write cli");

        for os in [CliInstallOs::MacOs, CliInstallOs::Linux] {
            let resolved =
                resolve_cli_binary_for(os, &gui_unix).expect("resolve sibling");
            assert_eq!(
                fs::canonicalize(&resolved).expect("canon"),
                fs::canonicalize(&cli_unix).expect("canon")
            );
        }

        // `probe_cli_install_status_with` surfaces unavailable_reason gracefully
        // when sibling CLI binary is missing next to `tuulik-app`.
        let missing_dir = temp.path().join("missing_cli");
        fs::create_dir_all(&missing_dir).expect("mkdir");
        let lone_gui = missing_dir.join("tuulik-app");
        fs::write(&lone_gui, b"gui").expect("write");
        let env = CliInstallEnv {
            channel: AppChannel::Dev,
            home: Some(temp.path().join("home")),
            local_appdata: None,
            path_var: None,
            system_root: None,
            appimage: None,
            usr_local_bin: temp.path().join("usr_local"),
            system_bin_dirs: Vec::new(),
        };
        let runner = ScriptedRunner::with_default(ok_out(""));
        let dto = probe_cli_install_status_with(
            CliInstallOs::MacOs,
            &runner,
            &env,
            &lone_gui,
        )
        .expect("probe");
        assert!(!dto.installed);
        assert!(!dto.supported);
        assert_eq!(dto.command_name, "tuulik-dev");
        assert!(dto.unavailable_reason.is_some());
    }
}
