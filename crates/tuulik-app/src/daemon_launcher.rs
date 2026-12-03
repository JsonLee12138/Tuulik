//! Cold-start detection, detached launch, and bounded backoff handshake for
//! `tuulik-daemon`.
//!
//! If `tuulik-daemon` is not yet reachable over Local IPC, [`DaemonLauncher`]
//! spawns it detached without a visible console window (applying
//! `CREATE_NO_WINDOW = 0x0800_0000` on Windows and `process_group(0)` + zombie
//! reaping on Unix) and polls with exponential backoff within a 5-second
//! budget, returning a structured [`DaemonConnectError`] on timeout so the
//! frontend can offer "Retry".

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use tuulik_daemon::platform::{
    DesktopEnv, DesktopOs, WINDOWS_CREATE_NO_WINDOW,
};
use tuulik_daemon::{IpcClient, IpcEndpoint};

/// Default cold-start handshake timeout window (`5s`).
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Initial exponential backoff sleep between daemon handshake retries.
pub const DEFAULT_INITIAL_BACKOFF: Duration = Duration::from_millis(25);

/// Upper cap for a single exponential backoff sleep interval.
pub const DEFAULT_MAX_BACKOFF: Duration = Duration::from_millis(400);

/// Structured, user-diagnosable error returned when `tuulik-app` cannot reach
/// or start `tuulik-daemon` within the backoff window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Error)]
#[serde(rename_all = "camelCase")]
#[error(
    "[{code}] failed to connect to tuulik-daemon ({endpoint_label}) after \
     {attempts} attempts in {elapsed_ms}ms: {last_error}"
)]
pub struct DaemonConnectError {
    pub code: String,
    pub endpoint_label: String,
    pub attempts: u32,
    pub elapsed_ms: u64,
    pub retryable: bool,
    pub last_error: String,
}

/// Prepared detached launch specification (testable across all three OSes).
///
/// Uses `OsString` arguments so non-UTF-8 Unix paths are preserved losslessly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DaemonLaunchPlan {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub creation_flags: Option<u32>,
}

/// Configuration for locating, spawning, and connecting to `tuulik-daemon`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DaemonLaunchConfig {
    pub os: DesktopOs,
    pub data_dir: PathBuf,
    pub endpoint: IpcEndpoint,
    pub daemon_bin: PathBuf,
    pub connect_timeout: Duration,
    pub initial_backoff: Duration,
    pub max_backoff: Duration,
}

impl DaemonLaunchConfig {
    /// Build a launch configuration for the current desktop host environment.
    pub fn default_for_host() -> Result<Self, DaemonConnectError> {
        let env = DesktopEnv::current();
        let data_dir = std::env::var_os("TUULIK_DATA_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| env.app_data_dir())
            .ok_or_else(|| DaemonConnectError {
                code: "DAEMON_DATA_DIR_UNAVAILABLE".to_owned(),
                endpoint_label: "unresolved".to_owned(),
                attempts: 0,
                elapsed_ms: 0,
                retryable: false,
                last_error: "unable to resolve Tuulik app data directory"
                    .to_owned(),
            })?;
        let endpoint = IpcEndpoint::resolve_for_data_dir(
            env.os,
            &data_dir,
            env.username.as_deref(),
        );
        Ok(Self {
            os: env.os,
            data_dir,
            endpoint,
            daemon_bin: resolve_daemon_executable(),
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            initial_backoff: DEFAULT_INITIAL_BACKOFF,
            max_backoff: DEFAULT_MAX_BACKOFF,
        })
    }

    /// Construct the cross-platform detached launch plan for this config.
    pub fn build_launch_plan(&self) -> DaemonLaunchPlan {
        DaemonLaunchPlan {
            program: self.daemon_bin.clone(),
            args: vec![
                OsString::from("--data-dir"),
                self.data_dir.as_os_str().to_os_string(),
            ],
            creation_flags: match self.os {
                DesktopOs::Windows => Some(WINDOWS_CREATE_NO_WINDOW),
                DesktopOs::MacOs | DesktopOs::Linux => None,
            },
        }
    }
}

/// Abstraction for spawning `tuulik-daemon` detached so tests can verify
/// cold-start retry and failure handling without spawning real OS processes.
pub trait DaemonSpawner: Send + Sync + fmt::Debug {
    fn spawn_detached(&self, plan: &DaemonLaunchPlan) -> Result<(), String>;
}

/// Real OS subprocess spawner launching `tuulik-daemon` detached and
/// windowless.
///
/// Applies `CREATE_NO_WINDOW` on Windows, `process_group(0)` on Unix, and
/// reaps early-exiting child processes on a background thread.
#[derive(Clone, Copy, Debug, Default)]
pub struct OsDaemonSpawner;

impl DaemonSpawner for OsDaemonSpawner {
    fn spawn_detached(&self, plan: &DaemonLaunchPlan) -> Result<(), String> {
        let mut cmd = Command::new(&plan.program);
        cmd.args(&plan.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // Isolate into its own process group so parent terminal signals do
            // not terminate the background daemon (zero `unsafe`).
            cmd.process_group(0);
        }

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let flags = plan.creation_flags.unwrap_or(WINDOWS_CREATE_NO_WINDOW);
            cmd.creation_flags(flags);
        }

        let mut child = cmd.spawn().map_err(|err| {
            format!("failed to spawn `{}`: {err}", plan.program.display())
        })?;

        // Reap exit status in a lightweight background thread so an
        // early-exiting daemon (e.g., AlreadyRunning conflict) never becomes a
        // `<defunct>` zombie process.
        let _ = thread::Builder::new()
            .name("tuulik-daemon-reaper".to_owned())
            .spawn(move || {
                let _ = child.wait();
            });

        Ok(())
    }
}

/// Detects, launches (if absent), and authenticates a Local IPC connection to
/// `tuulik-daemon` within [`DaemonLaunchConfig::connect_timeout`].
#[derive(Clone, Debug)]
pub struct DaemonLauncher {
    config: DaemonLaunchConfig,
    spawner: Arc<dyn DaemonSpawner>,
}

impl DaemonLauncher {
    pub fn new(config: DaemonLaunchConfig) -> Self {
        Self::with_spawner(config, Arc::new(OsDaemonSpawner))
    }

    pub fn with_spawner(
        config: DaemonLaunchConfig,
        spawner: Arc<dyn DaemonSpawner>,
    ) -> Self {
        Self { config, spawner }
    }

    pub const fn config(&self) -> &DaemonLaunchConfig {
        &self.config
    }

    /// Connect to an already-running `tuulik-daemon`, or spawn it detached and
    /// retry with exponential backoff until the handshake succeeds or
    /// `connect_timeout` elapses.
    pub fn connect_or_launch(&self) -> Result<IpcClient, DaemonConnectError> {
        let started = Instant::now();
        let endpoint_label = endpoint_display(&self.config.endpoint);

        // Fast path: daemon is already running and accepts our AuthHello.
        if let Ok(client) = self.try_connect_and_ping() {
            return Ok(client);
        }

        // Cold-start path: launch detached daemon once, then backoff-retry.
        let plan = self.config.build_launch_plan();
        if let Err(spawn_err) = self.spawner.spawn_detached(&plan) {
            // Another launcher may have raced and started the daemon right now.
            if let Ok(client) = self.try_connect_and_ping() {
                return Ok(client);
            }
            return Err(DaemonConnectError {
                code: "DAEMON_SPAWN_FAILED".to_owned(),
                endpoint_label,
                attempts: 1,
                elapsed_ms: started.elapsed().as_millis() as u64,
                retryable: true,
                last_error: spawn_err,
            });
        }

        let mut attempts: u32 = 0;
        let mut backoff = self.config.initial_backoff;

        loop {
            attempts = attempts.saturating_add(1);
            let last_error = match self.try_connect_and_ping() {
                Ok(client) => return Ok(client),
                Err(err) => err,
            };

            let elapsed = started.elapsed();
            if elapsed >= self.config.connect_timeout {
                return Err(DaemonConnectError {
                    code: "DAEMON_CONNECT_TIMEOUT".to_owned(),
                    endpoint_label,
                    attempts,
                    elapsed_ms: elapsed.as_millis() as u64,
                    retryable: true,
                    last_error,
                });
            }

            let remaining = self.config.connect_timeout.saturating_sub(elapsed);
            let sleep_for = backoff.min(remaining);
            if !sleep_for.is_zero() {
                thread::sleep(sleep_for);
            }
            backoff = backoff
                .saturating_mul(2)
                .min(self.config.max_backoff)
                .max(Duration::from_millis(1));
        }
    }

    fn try_connect_and_ping(&self) -> Result<IpcClient, String> {
        let mut client = IpcClient::connect_from_data_dir(
            &self.config.endpoint,
            &self.config.data_dir,
            "tauri-app",
        )
        .map_err(|err| err.to_string())?;
        client.ping().map_err(|err| err.to_string())?;
        Ok(client)
    }
}

/// Resolve the `tuulik-daemon` executable path:
/// 1. Explicit `TUULIK_DAEMON_BIN` environment variable,
/// 2. Sibling binary alongside the current `tuulik-app` executable,
/// 3. Fallback `tuulik-daemon` binary name resolved via `PATH`.
pub fn resolve_daemon_executable() -> PathBuf {
    if let Some(override_bin) = std::env::var_os("TUULIK_DAEMON_BIN")
        && !override_bin.is_empty()
    {
        return PathBuf::from(override_bin);
    }

    let bin_name = daemon_binary_name(DesktopOs::current());
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join(bin_name);
        if sibling.is_file() {
            return sibling;
        }
    }
    PathBuf::from(bin_name)
}

pub const fn daemon_binary_name(os: DesktopOs) -> &'static str {
    match os {
        DesktopOs::Windows => "tuulik-daemon.exe",
        DesktopOs::MacOs | DesktopOs::Linux => "tuulik-daemon",
    }
}

fn endpoint_display(endpoint: &IpcEndpoint) -> String {
    match endpoint {
        IpcEndpoint::UnixSocket(path) => path_label(path),
        IpcEndpoint::WindowsNamedPipe(pipe) => pipe.clone(),
    }
}

fn path_label(path: &Path) -> String {
    path.display().to_string()
}
