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

/// Application data directory name under OS configuration roots.
pub const APP_DIR_NAME: &str = "tuulik";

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

    /// Resolve the per-user Tuulik configuration/data directory across all
    /// three desktop OSes.
    pub fn app_data_dir(&self) -> Option<PathBuf> {
        match self.os {
            DesktopOs::MacOs => self.home.as_ref().map(|h| {
                h.join("Library")
                    .join("Application Support")
                    .join(APP_DIR_NAME)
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
                .map(|base| base.join(APP_DIR_NAME)),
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
                .map(|base| base.join(APP_DIR_NAME)),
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
