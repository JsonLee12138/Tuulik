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
use std::sync::Arc;

use tuulik_core::PlatformAdapters;

/// Windows subprocess flag preventing visible console windows.
pub const WINDOWS_CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Application data directory name under OS configuration roots for the
/// compiled release channel (`tuulik-dev`, `tuulik-beta`, or `tuulik`).
pub const APP_DIR_NAME: &str = AppChannel::compiled().data_dir_name();

/// Release/build isolation channel preventing development and beta runs from
/// touching host Stable data directories, IPC sockets, autostart entries, or
/// OS Keychain secrets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppChannel {
    #[default]
    Dev,
    Beta,
    Stable,
}

impl AppChannel {
    /// Resolve the compile-time channel identity.
    ///
    /// Debug builds (`cfg!(debug_assertions)`) unconditionally force [`Self::Dev`].
    /// Release builds default to [`Self::Dev`] unless `TUULIK_RELEASE_CHANNEL`
    /// was explicitly set to `beta` or `stable` at compile time.
    pub const fn compiled() -> Self {
        if cfg!(debug_assertions) {
            Self::Dev
        } else {
            match option_env!("TUULIK_COMPILED_CHANNEL") {
                Some(raw) => match raw.as_bytes() {
                    b"stable" => Self::Stable,
                    b"beta" => Self::Beta,
                    _ => Self::Dev,
                },
                None => Self::Dev,
            }
        }
    }

    /// Parse a channel selector (`dev`, `beta`, or `stable`, case-insensitive).
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "dev" => Some(Self::Dev),
            "beta" => Some(Self::Beta),
            "stable" => Some(Self::Stable),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dev => "dev",
            Self::Beta => "beta",
            Self::Stable => "stable",
        }
    }

    pub const fn data_dir_name(self) -> &'static str {
        match self {
            Self::Dev => "tuulik-dev",
            Self::Beta => "tuulik-beta",
            Self::Stable => "tuulik",
        }
    }

    pub const fn bundle_id(self) -> &'static str {
        match self {
            Self::Dev => "io.github.jsonlee12138.tuulik.dev",
            Self::Beta => "io.github.jsonlee12138.tuulik.beta",
            Self::Stable => "io.github.jsonlee12138.tuulik",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Dev => "Tuulik Dev",
            Self::Beta => "Tuulik Beta",
            Self::Stable => "Tuulik",
        }
    }

    pub const fn keyring_service(self) -> &'static str {
        match self {
            Self::Dev => "tuulik.desktop.dev",
            Self::Beta => "tuulik.desktop.beta",
            Self::Stable => "tuulik.desktop",
        }
    }

    pub const fn macos_launch_agent_label(self) -> &'static str {
        match self {
            Self::Dev => "io.github.jsonlee12138.tuulik.dev.daemon",
            Self::Beta => "io.github.jsonlee12138.tuulik.beta.daemon",
            Self::Stable => "io.github.jsonlee12138.tuulik.daemon",
        }
    }

    pub const fn linux_systemd_unit_name(self) -> &'static str {
        match self {
            Self::Dev => "tuulik-dev-daemon.service",
            Self::Beta => "tuulik-beta-daemon.service",
            Self::Stable => "tuulik-daemon.service",
        }
    }

    pub const fn windows_run_value(self) -> &'static str {
        match self {
            Self::Dev => "TuulikDevDaemon",
            Self::Beta => "TuulikBetaDaemon",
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

/// Captured desktop OS environment for deterministic cross-OS adapter behavior.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopEnv {
    pub os: DesktopOs,
    pub channel: AppChannel,
    pub home: Option<PathBuf>,
    pub xdg_config_home: Option<PathBuf>,
    pub appdata: Option<PathBuf>,
    pub display: Option<String>,
    pub wayland_display: Option<String>,
    pub username: Option<String>,
}

impl DesktopEnv {
    /// Capture current host environment using `std::env::home_dir()`.
    pub fn current() -> Self {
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
        }
    }

    /// Return a copy of this environment scoped to `channel`.
    #[must_use]
    pub const fn with_channel(mut self, channel: AppChannel) -> Self {
        self.channel = channel;
        self
    }

    /// Resolve the per-user Tuulik configuration/data directory across all
    /// three desktop OSes, isolated by [`AppChannel`].
    pub fn app_data_dir(&self) -> Option<PathBuf> {
        let dir_name = self.channel.data_dir_name();
        match self.os {
            DesktopOs::MacOs => self.home.as_ref().map(|h| {
                h.join("Library").join("Application Support").join(dir_name)
            }),
            DesktopOs::Windows => self
                .appdata
                .as_ref()
                .filter(|p| !p.as_os_str().is_empty())
                .cloned()
                .or_else(|| {
                    self.home
                        .as_ref()
                        .map(|h| h.join("AppData").join("Roaming"))
                })
                .map(|base| base.join(dir_name)),
            DesktopOs::Linux => self
                .xdg_config_home
                .as_ref()
                .filter(|p| {
                    !p.as_os_str().is_empty()
                        && (p.is_absolute()
                            || p.to_string_lossy().starts_with('/'))
                })
                .cloned()
                .or_else(|| self.home.as_ref().map(|h| h.join(".config")))
                .map(|base| base.join(dir_name)),
        }
    }

    /// Determine whether an interactive desktop GUI session is available.
    pub fn has_gui_session(&self) -> bool {
        match self.os {
            DesktopOs::MacOs | DesktopOs::Windows => true,
            DesktopOs::Linux => {
                self.display
                    .as_deref()
                    .is_some_and(|v| !v.trim().is_empty())
                    || self
                        .wayland_display
                        .as_deref()
                        .is_some_and(|v| !v.trim().is_empty())
            }
        }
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
        BETA_KEYRING_SERVICE, DesktopKeyStore, KeyStoreFactory,
        ROOT_KEY_FILE_NAME, ROOT_KEYRING_SERVICE,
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
        }
    }

    #[test]
    fn app_channel_isolates_data_dirs_bundle_ids_and_keystores_across_all_three_channels()
     {
        assert_eq!(AppChannel::compiled(), AppChannel::Dev);
        assert_eq!(AppChannel::parse("DEV"), Some(AppChannel::Dev));
        assert_eq!(AppChannel::parse("beta"), Some(AppChannel::Beta));
        assert_eq!(AppChannel::parse("Stable"), Some(AppChannel::Stable));
        assert_eq!(AppChannel::parse("unknown"), None);

        let tmp = tempfile::tempdir().expect("tempdir");
        for os in [DesktopOs::MacOs, DesktopOs::Linux, DesktopOs::Windows] {
            let dev = env_with(os, AppChannel::Dev, tmp.path());
            let beta = env_with(os, AppChannel::Beta, tmp.path());
            let stable = env_with(os, AppChannel::Stable, tmp.path());

            let dev_dir = dev.app_data_dir().expect("dev dir");
            let beta_dir = beta.app_data_dir().expect("beta dir");
            let stable_dir = stable.app_data_dir().expect("stable dir");

            assert!(dev_dir.ends_with("tuulik-dev"));
            assert!(beta_dir.ends_with("tuulik-beta"));
            assert!(stable_dir.ends_with("tuulik"));
            assert_ne!(dev_dir, beta_dir);
            assert_ne!(beta_dir, stable_dir);
            assert_ne!(dev_dir, stable_dir);

            let adapter = KeyStoreFactory::adapter_for(os);
            assert_eq!(
                adapter.info_for_channel(AppChannel::Dev).service,
                "tuulik.desktop.dev"
            );
            assert_eq!(
                adapter.info_for_channel(AppChannel::Beta).service,
                BETA_KEYRING_SERVICE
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
