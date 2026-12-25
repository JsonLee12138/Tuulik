//! Tri-platform `Factory + Adapter` implementations of `tuulik-core`'s
//! [`PlatformAdapters`] (ADR-001).
//!
//! All macOS, Linux, and Windows adapters compile unconditionally on every host
//! so `clippy` and cross-OS unit tests verify all three platforms without
//! scattering `cfg!(target_os = ...)` throughout business logic.

pub mod approval;
pub mod auth;
pub mod autostart;
pub mod keystore;
pub mod notification;
pub mod scheduler;

use std::path::PathBuf;
#[cfg(target_os = "macos")]
use std::process::{Command, Stdio};
use std::sync::{Arc, OnceLock};

use tuulik_core::PlatformAdapters;

/// Windows subprocess flag preventing visible console windows.
pub const WINDOWS_CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Application data directory name under OS configuration roots for the
/// compiled release channel (`tuulik-dev` or `tuulik`).
pub const APP_DIR_NAME: &str = AppChannel::compiled().data_dir_name();

/// Whether the macOS bundle was compiled with a persistent signing identity.
///
/// Ad-hoc builds default to `false` so Stable installs avoid CDHash-bound
/// Keychain ACL lockouts.
pub const fn compiled_macos_signed() -> bool {
    match option_env!("TUULIK_MACOS_SIGNED") {
        Some(value) => matches!(value.as_bytes(), b"1" | b"true" | b"TRUE"),
        None => false,
    }
}

/// Release/build isolation channel preventing local development runs from
/// touching host Stable/Beta data directories, IPC sockets, autostart entries,
/// or OS Keychain secrets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppChannel {
    #[default]
    Dev,
    Stable,
}

impl AppChannel {
    /// Resolve the compile-time channel identity.
    ///
    /// Debug builds (`cfg!(debug_assertions)`) unconditionally force [`Self::Dev`].
    /// Release builds default to [`Self::Dev`] unless `TUULIK_RELEASE_CHANNEL`
    /// was explicitly set to `stable` (or `beta`/`release`) at compile time.
    pub const fn compiled() -> Self {
        if cfg!(debug_assertions) {
            Self::Dev
        } else {
            match option_env!("TUULIK_COMPILED_CHANNEL") {
                Some(raw) => match raw.as_bytes() {
                    b"stable" | b"beta" | b"release" => Self::Stable,
                    _ => Self::Dev,
                },
                None => Self::Dev,
            }
        }
    }

    /// Parse a channel selector (`dev`, `stable`, `beta`, or `release`,
    /// case-insensitive). Both `beta` and `release` use the production
    /// [`Self::Stable`] installation identity.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "dev" => Some(Self::Dev),
            "stable" | "beta" | "release" => Some(Self::Stable),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dev => "dev",
            Self::Stable => "stable",
        }
    }

    pub const fn data_dir_name(self) -> &'static str {
        match self {
            Self::Dev => "tuulik-dev",
            Self::Stable => "tuulik",
        }
    }

    pub const fn bundle_id(self) -> &'static str {
        match self {
            Self::Dev => "io.github.jsonlee12138.tuulik.dev",
            Self::Stable => "io.github.jsonlee12138.tuulik",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Dev => "Tuulik Dev",
            Self::Stable => "Tuulik",
        }
    }

    pub const fn keyring_service(self) -> &'static str {
        match self {
            Self::Dev => "tuulik.desktop.dev",
            Self::Stable => "tuulik.desktop",
        }
    }

    pub const fn macos_launch_agent_label(self) -> &'static str {
        match self {
            Self::Dev => "io.github.jsonlee12138.tuulik.dev.daemon",
            Self::Stable => "io.github.jsonlee12138.tuulik.daemon",
        }
    }

    pub const fn linux_systemd_unit_name(self) -> &'static str {
        match self {
            Self::Dev => "tuulik-dev-daemon.service",
            Self::Stable => "tuulik-daemon.service",
        }
    }

    pub const fn windows_run_value(self) -> &'static str {
        match self {
            Self::Dev => "TuulikDevDaemon",
            Self::Stable => "TuulikDaemon",
        }
    }
}

/// Supported desktop operating system families.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DesktopOs {
    MacOs,
    Linux,
    Windows,
}

impl DesktopOs {
    /// Single compile-time host OS selector used by factories.
    pub const fn current() -> Self {
        #[cfg(target_os = "macos")]
        {
            Self::MacOs
        }
        #[cfg(target_os = "windows")]
        {
            Self::Windows
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            Self::Linux
        }
    }
}

/// Lazy probe determining whether an interactive desktop GUI session is
/// available for OS authentication and review prompts (`JSO-393`).
pub trait GuiSessionProbe: Send + Sync + std::fmt::Debug {
    fn is_gui_session_available(&self, env: &DesktopEnv) -> bool;
}

/// Default production [`GuiSessionProbe`].
///
/// Checks headless overrides, SSH sessions, Windows `SESSIONNAME=Services`,
/// Linux `DISPLAY`/`WAYLAND_DISPLAY`, and lazy macOS `/bin/launchctl
/// managername` (`Aqua`).
#[derive(Clone, Copy, Debug, Default)]
pub struct OsGuiSessionProbe;

impl GuiSessionProbe for OsGuiSessionProbe {
    fn is_gui_session_available(&self, env: &DesktopEnv) -> bool {
        if env.headless {
            return false;
        }
        match env.os {
            DesktopOs::Linux => {
                env.display.as_deref().is_some_and(|v| !v.trim().is_empty())
                    || env
                        .wayland_display
                        .as_deref()
                        .is_some_and(|v| !v.trim().is_empty())
            }
            DesktopOs::Windows => {
                if env
                    .session_name
                    .as_deref()
                    .is_some_and(|s| s.trim().eq_ignore_ascii_case("Services"))
                {
                    return false;
                }
                !env.ssh_session
            }
            DesktopOs::MacOs => {
                #[cfg(target_os = "macos")]
                {
                    if env.ssh_session {
                        return false;
                    }
                    let Ok(output) = Command::new("/bin/launchctl")
                        .arg("managername")
                        .stdin(Stdio::null())
                        .stderr(Stdio::null())
                        .output()
                    else {
                        return false;
                    };
                    if !output.status.success() {
                        return false;
                    }
                    String::from_utf8_lossy(&output.stdout).trim() == "Aqua"
                }
                #[cfg(not(target_os = "macos"))]
                {
                    !env.ssh_session
                }
            }
        }
    }
}

/// Captured desktop OS environment for deterministic cross-OS adapter behavior.
#[derive(Clone, Debug)]
pub struct DesktopEnv {
    pub os: DesktopOs,
    pub channel: AppChannel,
    pub home: Option<PathBuf>,
    pub xdg_config_home: Option<PathBuf>,
    pub appdata: Option<PathBuf>,
    pub display: Option<String>,
    pub wayland_display: Option<String>,
    pub username: Option<String>,
    pub headless: bool,
    pub ssh_session: bool,
    pub session_name: Option<String>,
    pub macos_signed: bool,
    gui_session_cache: Arc<OnceLock<bool>>,
    gui_session_probe: Option<Arc<dyn GuiSessionProbe>>,
}

impl PartialEq for DesktopEnv {
    fn eq(&self, other: &Self) -> bool {
        self.os == other.os
            && self.channel == other.channel
            && self.home == other.home
            && self.xdg_config_home == other.xdg_config_home
            && self.appdata == other.appdata
            && self.display == other.display
            && self.wayland_display == other.wayland_display
            && self.username == other.username
            && self.headless == other.headless
            && self.ssh_session == other.ssh_session
            && self.session_name == other.session_name
            && self.macos_signed == other.macos_signed
    }
}

impl Eq for DesktopEnv {}

impl Default for DesktopEnv {
    fn default() -> Self {
        Self {
            os: DesktopOs::current(),
            channel: AppChannel::compiled(),
            home: None,
            xdg_config_home: None,
            appdata: None,
            display: None,
            wayland_display: None,
            username: None,
            headless: false,
            ssh_session: false,
            session_name: None,
            macos_signed: compiled_macos_signed(),
            gui_session_cache: Arc::new(OnceLock::new()),
            gui_session_probe: None,
        }
    }
}

impl DesktopEnv {
    /// Capture current host environment using `std::env::home_dir()` without
    /// spawning any subprocesses (preserving `< 50 ms` CLI cold start).
    pub fn current() -> Self {
        let headless = std::env::var("TUULIK_HEADLESS").is_ok_and(|v| {
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes"
            )
        });
        let ssh_session = std::env::var_os("SSH_CONNECTION")
            .is_some_and(|v| !v.is_empty())
            || std::env::var_os("SSH_TTY").is_some_and(|v| !v.is_empty());
        Self {
            os: DesktopOs::current(),
            channel: AppChannel::compiled(),
            home: std::env::home_dir(),
            xdg_config_home: std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from),
            appdata: std::env::var_os("APPDATA").map(PathBuf::from),
            display: std::env::var("DISPLAY").ok(),
            wayland_display: std::env::var("WAYLAND_DISPLAY").ok(),
            username: std::env::var("USER")
                .or_else(|_| std::env::var("USERNAME"))
                .ok(),
            headless,
            ssh_session,
            session_name: std::env::var("SESSIONNAME").ok(),
            macos_signed: compiled_macos_signed(),
            gui_session_cache: Arc::new(OnceLock::new()),
            gui_session_probe: None,
        }
    }

    /// Construct a deterministic [`DesktopEnv`] for unit/integration tests.
    pub fn for_test(os: DesktopOs, channel: AppChannel) -> Self {
        Self {
            os,
            channel,
            ..Self::default()
        }
    }

    /// Return a copy of this environment scoped to `channel`.
    #[must_use]
    pub const fn with_channel(mut self, channel: AppChannel) -> Self {
        self.channel = channel;
        self
    }

    /// Return a copy of this environment with explicit macOS signing status.
    #[must_use]
    pub const fn with_macos_signed(mut self, signed: bool) -> Self {
        self.macos_signed = signed;
        self
    }

    /// Inject a custom [`GuiSessionProbe`] and reset the lazy `OnceLock` cache.
    #[must_use]
    pub fn with_gui_session_probe(
        mut self,
        probe: Arc<dyn GuiSessionProbe>,
    ) -> Self {
        self.gui_session_probe = Some(probe);
        self.gui_session_cache = Arc::new(OnceLock::new());
        self
    }

    /// Lazily determine (and cache via `OnceLock`) whether an interactive
    /// desktop GUI session is available.
    pub fn has_gui_session(&self) -> bool {
        *self.gui_session_cache.get_or_init(|| {
            if let Some(probe) = &self.gui_session_probe {
                probe.is_gui_session_available(self)
            } else {
                OsGuiSessionProbe.is_gui_session_available(self)
            }
        })
    }

    fn config_root_dir(&self) -> Option<PathBuf> {
        match self.os {
            DesktopOs::MacOs => self
                .home
                .as_ref()
                .map(|h| h.join("Library").join("Application Support")),
            DesktopOs::Windows => self
                .appdata
                .as_ref()
                .filter(|p| !p.as_os_str().is_empty())
                .cloned()
                .or_else(|| {
                    self.home
                        .as_ref()
                        .map(|h| h.join("AppData").join("Roaming"))
                }),
            DesktopOs::Linux => self
                .xdg_config_home
                .as_ref()
                .filter(|p| {
                    !p.as_os_str().is_empty()
                        && (p.is_absolute()
                            || p.to_string_lossy().starts_with('/'))
                })
                .cloned()
                .or_else(|| self.home.as_ref().map(|h| h.join(".config"))),
        }
    }

    /// Resolve the per-user Tuulik configuration/data directory across all
    /// three desktop OSes, isolated by [`AppChannel`].
    pub fn app_data_dir(&self) -> Option<PathBuf> {
        self.config_root_dir()
            .map(|base| base.join(self.channel.data_dir_name()))
    }

    /// Resolve the legacy `v0.1.0-beta.1` (`tuulik-beta`) directory under the
    /// same OS configuration root for one-time non-destructive migration.
    pub fn legacy_beta_data_dir(&self) -> Option<PathBuf> {
        self.config_root_dir().map(|base| base.join("tuulik-beta"))
    }
}

/// Top-level factory assembling all six desktop [`PlatformAdapters`].
#[derive(Clone, Copy, Debug, Default)]
pub struct DesktopPlatformFactory;

impl DesktopPlatformFactory {
    pub fn build(
        env: &DesktopEnv,
        daemon_executable: PathBuf,
    ) -> PlatformAdapters {
        PlatformAdapters {
            key_store: Arc::new(keystore::DesktopKeyStore::new(env.clone())),
            notification_sink: Arc::new(
                notification::DesktopNotificationSink::new(env.clone()),
            ),
            approval_prompter: Arc::new(
                approval::DesktopApprovalPrompter::new(env.clone()),
            ),
            autostart_manager: Arc::new(
                autostart::DesktopAutostartManager::new(
                    env.clone(),
                    daemon_executable,
                ),
            ),
            background_scheduler: Arc::new(
                scheduler::DesktopBackgroundScheduler::default(),
            ),
            os_auth_verifier: Arc::new(auth::DesktopOsAuthVerifier::new(
                env.clone(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use tuulik_core::KeyStore;

    use super::{AppChannel, DesktopEnv, DesktopOs};
    use crate::platform::keystore::{
        DesktopKeyStore, KeyStoreFactory, ROOT_KEY_FILE_NAME,
        ROOT_KEYRING_SERVICE,
    };

    fn env_with(os: DesktopOs, channel: AppChannel, home: &Path) -> DesktopEnv {
        DesktopEnv {
            os,
            channel,
            home: Some(home.to_path_buf()),
            xdg_config_home: Some(home.join(".config")),
            appdata: Some(home.join("AppData").join("Roaming")),
            display: Some(":0".to_owned()),
            wayland_display: None,
            username: Some("alex".to_owned()),
            ..DesktopEnv::default()
        }
    }

    #[test]
    fn app_channel_isolates_data_dirs_bundle_ids_and_keystores() {
        assert_eq!(AppChannel::compiled(), AppChannel::Dev);
        assert_eq!(AppChannel::parse("DEV"), Some(AppChannel::Dev));
        assert_eq!(AppChannel::parse("beta"), Some(AppChannel::Stable));
        assert_eq!(AppChannel::parse("release"), Some(AppChannel::Stable));
        assert_eq!(AppChannel::parse("Stable"), Some(AppChannel::Stable));
        assert_eq!(AppChannel::parse("unknown"), None);

        let tmp = tempfile::tempdir().expect("tempdir");
        for os in [DesktopOs::MacOs, DesktopOs::Linux, DesktopOs::Windows] {
            let dev = env_with(os, AppChannel::Dev, tmp.path());
            let stable = env_with(os, AppChannel::Stable, tmp.path());

            let dev_dir = dev.app_data_dir().expect("dev dir");
            let stable_dir = stable.app_data_dir().expect("stable dir");

            assert!(dev_dir.ends_with("tuulik-dev"));
            assert!(stable_dir.ends_with("tuulik"));
            assert_ne!(dev_dir, stable_dir);

            let adapter = KeyStoreFactory::adapter_for(os);
            assert_eq!(
                adapter.info_for_channel(AppChannel::Dev).service,
                "tuulik.desktop.dev"
            );
            assert_eq!(
                adapter.info_for_channel(AppChannel::Stable).service,
                ROOT_KEYRING_SERVICE
            );
        }

        // Dev channel DesktopKeyStore uses `<data_dir>/.root.key` without OS keychain.
        let dev_env =
            env_with(DesktopOs::current(), AppChannel::Dev, tmp.path());
        let dev_ks = DesktopKeyStore::new(dev_env.clone());
        let expected_key_path = dev_env
            .app_data_dir()
            .expect("dev data dir")
            .join(ROOT_KEY_FILE_NAME);
        let secret1 =
            dev_ks.get_or_create_root_secret().expect("create dev key");
        assert!(expected_key_path.is_file());
        let secret2 =
            dev_ks.get_or_create_root_secret().expect("reload dev key");
        assert_eq!(*secret1, *secret2);
    }
}
