//! Desktop self-update facade built on [`r_updater`].
//!
//! Configures Tuulik's [`AppIdentity`], [`TuulikDaemonHook`] lifecycle
//! management, Windows installed CLI binary synchronization, and thread-safe
//! [`AppUpdateManager`] state shared across Tauri commands and tray/menu
//! triggers.

use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use r_updater::{
    AppIdentity, ApplyOutcome, CommandRunner, DefaultCommandRunner,
    ManifestAsset, UpdateCheckResult, UpdateEnv, UpdateLifecycleHook, UpdateOs,
    Updater, atomic_install_file, is_auto_check_disabled_for, is_check_due,
    windows_paths_equal,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use tuulik_core::{SaveUpdateSettingsRequest, UpdateSettingsDto};
use tuulik_daemon::platform::AppChannel;

/// Default Cloudflare Worker update base URL.
pub const DEFAULT_UPDATE_BASE_URL: &str =
    "https://tuulik-updates.jsonlee12138.com";

/// Default Ed25519 verifying public key (standard base64, 32 bytes).
pub const DEFAULT_UPDATE_PUBLIC_KEY: &str =
    "hAgVc7wm6D3qBl+h81aKLMx62YecqUkb/kuafqVE7cY=";

/// Default GitHub repository slug used for fallback release manifests.
pub const DEFAULT_GITHUB_REPO: &str = "JsonLee12138/Tuulik";

const TUULIK_INNO_UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{9D2A6C14-4F81-4A1E-9B10-3C72A5E4F001}_is1";
const TUULIK_MSI_REGISTRY_KEY: &str = r"HKLM\Software\JsonLee12138\tuulik";

/// Tauri event emitted when background startup check discovers a non-skipped
/// update.
pub const EVENT_UPDATE_AVAILABLE: &str = "tuulik://update-available";

/// Tauri event emitted during streaming update download and SHA-256
/// verification.
pub const EVENT_UPDATE_PROGRESS: &str = "tuulik://update-progress";

/// Tauri event emitted when the user clicks "检查更新" from the app menu or
/// system tray.
pub const EVENT_OPEN_UPDATE_DIALOG: &str = "tuulik://open-update-dialog";

/// Delay after app startup before performing an automatic background check.
pub const STARTUP_UPDATE_CHECK_DELAY_SECS: u64 = 2;

/// Minimum cooldown between automatic foreground update checks (5 minutes).
pub const FOREGROUND_UPDATE_CHECK_COOLDOWN_SECS: u64 = 300;

/// Build Tuulik's [`AppIdentity`] descriptor for [`r_updater`].
#[must_use]
pub fn tuulik_app_identity() -> AppIdentity {
    AppIdentity {
        app_name: "tuulik".to_owned(),
        cli_bin_name: Some("tuulik".to_owned()),
        gui_bin_name: "tuulik-app".to_owned(),
        extra_bin_names: vec!["tuulik-daemon".to_owned()],
        macos_app_bundle: "Tuulik.app".to_owned(),
        macos_bundle_exe: "tuulik-app".to_owned(),
        linux_desktop_file: "tuulik.desktop".to_owned(),
        windows_install_subdir: "tuulik".to_owned(),
        windows_inno_uninstall_key: Some(TUULIK_INNO_UNINSTALL_KEY.to_owned()),
        windows_msi_registry_key: Some(TUULIK_MSI_REGISTRY_KEY.to_owned()),
        env_prefix: "TUULIK".to_owned(),
        header_prefix: "X-Tuulik".to_owned(),
        default_base_url: DEFAULT_UPDATE_BASE_URL.to_owned(),
        default_public_key: DEFAULT_UPDATE_PUBLIC_KEY.to_owned(),
        default_github_repo: DEFAULT_GITHUB_REPO.to_owned(),
        arch_aur_package: Some("tuulik-bin".to_owned()),
        user_agent_prefix: "tuulik".to_owned(),
    }
}

/// Construct a pre-configured [`Updater`] for the running Tuulik build.
#[must_use]
pub fn tuulik_updater() -> Updater {
    Updater::new(tuulik_app_identity(), env!("CARGO_PKG_VERSION"))
        .with_compile_time_overrides(
            option_env!("TUULIK_UPDATE_BASE_URL"),
            option_env!("TUULIK_UPDATE_PUBLIC_KEY"),
        )
}

/// Return `true` when `TUULIK_NO_UPDATE_CHECK` is truthy or running under
/// `cfg!(test)`.
#[must_use]
pub fn is_auto_check_disabled() -> bool {
    is_auto_check_disabled_for(&tuulik_app_identity(), cfg!(test))
}

/// Return `true` when automatic background checking should run now.
#[must_use]
pub fn should_auto_check(settings: &UpdateSettingsDto, now_secs: u64) -> bool {
    is_check_due(
        settings.auto_check,
        is_auto_check_disabled(),
        settings.last_checked_at_secs.unwrap_or(0),
        now_secs,
    )
}

/// Return `true` when a foreground-focus automatic check is eligible under the
/// lightweight [`FOREGROUND_UPDATE_CHECK_COOLDOWN_SECS`] cooldown.
#[must_use]
pub fn should_auto_check_foreground(
    settings: &UpdateSettingsDto,
    disabled: bool,
    last_attempt_secs: Option<u64>,
    now_secs: u64,
) -> bool {
    if disabled || !settings.auto_check {
        return false;
    }
    let last_seen = settings
        .last_checked_at_secs
        .unwrap_or(0)
        .max(last_attempt_secs.unwrap_or(0));
    last_seen == 0
        || now_secs.saturating_sub(last_seen)
            >= FOREGROUND_UPDATE_CHECK_COOLDOWN_SECS
}

/// Current Unix timestamp in seconds.
#[must_use]
pub fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Lifecycle hook stopping and restarting an external `tuulik-daemon` service
/// around binary replacement.
#[derive(Clone, Copy, Debug, Default)]
pub struct TuulikDaemonHook;

impl TuulikDaemonHook {
    fn macos_plist_path(home: Option<&Path>) -> Option<PathBuf> {
        let label = AppChannel::compiled().macos_launch_agent_label();
        home.map(|h| {
            h.join("Library/LaunchAgents")
                .join(format!("{label}.plist"))
        })
    }
}

impl UpdateLifecycleHook for TuulikDaemonHook {
    fn before_apply(
        &self,
        os: UpdateOs,
        env: &UpdateEnv,
        runner: &dyn CommandRunner,
    ) -> bool {
        match os {
            UpdateOs::MacOs => {
                let Some(plist) = Self::macos_plist_path(env.home.as_deref())
                else {
                    return false;
                };
                if !plist.is_file() {
                    return false;
                }
                let plist_str = plist.to_string_lossy();
                runner
                    .run(
                        Path::new("launchctl"),
                        &["unload", plist_str.as_ref()],
                        &[],
                    )
                    .is_ok_and(|o| o.success())
            }
            UpdateOs::Linux => {
                let unit = AppChannel::compiled().linux_systemd_unit_name();
                let active = runner
                    .run(
                        Path::new("systemctl"),
                        &["--user", "is-active", "--quiet", unit],
                        &[],
                    )
                    .is_ok_and(|o| o.success());
                if !active {
                    return false;
                }
                runner
                    .run(Path::new("systemctl"), &["--user", "stop", unit], &[])
                    .is_ok_and(|o| o.success())
            }
            UpdateOs::Windows => {
                let alive = runner
                    .run(
                        Path::new("tasklist"),
                        &[
                            "/FI",
                            "IMAGENAME eq tuulik-daemon.exe",
                            "/FO",
                            "CSV",
                            "/NH",
                        ],
                        &[],
                    )
                    .is_ok_and(|o| {
                        o.success()
                            && o.stdout
                                .to_ascii_lowercase()
                                .contains("tuulik-daemon.exe")
                    });
                if !alive {
                    return false;
                }
                runner
                    .run(
                        Path::new("taskkill"),
                        &["/IM", "tuulik-daemon.exe", "/T", "/F"],
                        &[],
                    )
                    .is_ok_and(|o| o.success())
            }
        }
    }

    fn restart_after_apply(
        &self,
        os: UpdateOs,
        _target_exe: &Path,
        env: &UpdateEnv,
        runner: &dyn CommandRunner,
    ) {
        match os {
            UpdateOs::MacOs => {
                if let Some(plist) = Self::macos_plist_path(env.home.as_deref())
                    && plist.is_file()
                {
                    let plist_str = plist.to_string_lossy();
                    let _ = runner.run(
                        Path::new("launchctl"),
                        &["load", plist_str.as_ref()],
                        &[],
                    );
                }
            }
            UpdateOs::Linux => {
                let unit = AppChannel::compiled().linux_systemd_unit_name();
                let _ = runner.run(
                    Path::new("systemctl"),
                    &["--user", "start", unit],
                    &[],
                );
            }
            UpdateOs::Windows => {}
        }
    }
}

/// Synchronize `%LOCALAPPDATA%\Programs\<channel>\bin\` CLI copies on Windows
/// after an installer upgrade if the user previously installed the CLI.
pub fn sync_installed_windows_cli_if_needed() -> io::Result<bool> {
    if !cfg!(windows) {
        return Ok(false);
    }
    let identity = tuulik_app_identity();
    let env = UpdateEnv::current_for(&identity);
    let Some(local_appdata) = env.local_appdata.as_deref() else {
        return Ok(false);
    };
    let channel_dir = AppChannel::compiled().data_dir_name();
    let bin_dir = local_appdata.join("Programs").join(channel_dir).join("bin");
    let dst_cli = bin_dir.join("tuulik.exe");
    if !dst_cli.is_file() {
        return Ok(false);
    }
    let Some(exe_dir) = env.exe_path.parent() else {
        return Ok(false);
    };
    let src_cli = exe_dir.join("tuulik.exe");
    if !src_cli.is_file() || windows_paths_equal(&src_cli, &dst_cli) {
        return Ok(false);
    }
    if sha256_file(&src_cli)? == sha256_file(&dst_cli)? {
        return Ok(false);
    }

    let hook = TuulikDaemonHook;
    let runner = DefaultCommandRunner;
    let was_running = hook.before_apply(UpdateOs::Windows, &env, &runner);
    let sync_res = (|| -> io::Result<()> {
        atomic_install_file(&identity, &src_cli, &dst_cli, false)?;
        for sibling in ["tuulik-app.exe", "tuulik-daemon.exe"] {
            let src_sib = exe_dir.join(sibling);
            let dst_sib = bin_dir.join(sibling);
            if src_sib.is_file()
                && (!dst_sib.is_file()
                    || sha256_file(&src_sib).ok() != sha256_file(&dst_sib).ok())
            {
                atomic_install_file(&identity, &src_sib, &dst_sib, false)?;
            }
        }
        Ok(())
    })();
    if was_running {
        hook.restart_after_apply(UpdateOs::Windows, &dst_cli, &env, &runner);
    }
    sync_res.map(|()| true)
}

fn sha256_file(path: &Path) -> io::Result<[u8; 32]> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buf)?;
        if read == 0 {
            break;
        }
        let Some(chunk) = buf.get(..read) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "reader returned byte count exceeding buffer",
            ));
        };
        hasher.update(chunk);
    }
    Ok(hasher.finalize().into())
}

struct ResetFlag<'a>(&'a AtomicBool);

impl Drop for ResetFlag<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Asset summary serialized to the frontend (`camelCase`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateAssetDto {
    pub filename: String,
    pub size: u64,
    pub sha256: String,
}

impl From<&ManifestAsset> for AppUpdateAssetDto {
    fn from(asset: &ManifestAsset) -> Self {
        Self {
            filename: asset.filename.clone(),
            size: asset.size,
            sha256: asset.sha256.clone(),
        }
    }
}

/// Update check result DTO sent to the frontend (`camelCase`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateCheckDto {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub channel: String,
    pub resolved_channel: String,
    pub is_prerelease: bool,
    pub install_kind: String,
    pub can_self_update: bool,
    pub used_fallback: bool,
    pub upgrade_command: String,
    pub release_url: Option<String>,
    pub published_at: Option<String>,
    pub notes: String,
    pub asset: Option<AppUpdateAssetDto>,
    pub skipped_by_user: bool,
}

impl AppUpdateCheckDto {
    /// Convert a core [`UpdateCheckResult`] plus persisted `skipped_version`
    /// into a frontend DTO.
    #[must_use]
    pub fn from_check_result(
        result: &UpdateCheckResult,
        skipped_version: Option<&str>,
    ) -> Self {
        let effective_channel = result.effective_channel();
        let skipped_by_user = result.update_available
            && skipped_version
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .is_some_and(|v| v == result.latest_version.trim());
        let (release_url, published_at, notes) = match &result.manifest {
            Some(manifest) => (
                Some(manifest.release_url.clone()),
                Some(manifest.published_at.clone()),
                manifest.notes.clone(),
            ),
            None => (None, None, String::new()),
        };
        Self {
            current_version: result.current_version.clone(),
            latest_version: result.latest_version.clone(),
            update_available: result.update_available,
            channel: result.channel.as_str().to_owned(),
            resolved_channel: effective_channel.as_str().to_owned(),
            is_prerelease: result.is_prerelease(),
            install_kind: result.install_kind.as_str().to_owned(),
            can_self_update: result.can_self_update,
            used_fallback: result.used_fallback,
            upgrade_command: result.upgrade_command.clone(),
            release_url,
            published_at,
            notes,
            asset: result.selected_asset.as_ref().map(AppUpdateAssetDto::from),
            skipped_by_user,
        }
    }
}

/// Download progress event payload (`tuulik://update-progress`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateProgressEventDto {
    pub phase: String,
    pub version: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: u8,
    pub message: Option<String>,
}

/// Result returned when an update asset download & SHA-256 verification
/// succeeds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadAppUpdateResultDto {
    pub version: String,
    pub file_path: String,
    pub size: u64,
}

/// Outcome returned when applying a downloaded update.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateApplyDto {
    pub kind: String,
    pub message: Option<String>,
    pub spawned_relaunch: bool,
    pub command: Option<String>,
    pub url: Option<String>,
}

impl From<ApplyOutcome> for AppUpdateApplyDto {
    fn from(outcome: ApplyOutcome) -> Self {
        match outcome {
            ApplyOutcome::RestartRequired {
                message,
                spawned_relaunch,
            } => Self {
                kind: "restartRequired".to_owned(),
                message: Some(message),
                spawned_relaunch,
                command: None,
                url: None,
            },
            ApplyOutcome::InstallerLaunched { message } => Self {
                kind: "installerLaunched".to_owned(),
                message: Some(message),
                spawned_relaunch: false,
                command: None,
                url: None,
            },
            ApplyOutcome::ManualActionRequired { command, url } => Self {
                kind: "manualActionRequired".to_owned(),
                message: None,
                spawned_relaunch: false,
                command: Some(command),
                url,
            },
        }
    }
}

/// Snapshot returned when the frontend mounts and consumes pending update state.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingUpdateWakeDto {
    pub available_update: Option<AppUpdateCheckDto>,
    pub open_dialog: bool,
    pub downloaded_version: Option<String>,
}

#[derive(Clone, Debug)]
struct DownloadedUpdate {
    version: String,
    path: PathBuf,
    size: u64,
}

/// Guard resetting `check_in_flight` when an automatic foreground check exits.
#[derive(Debug)]
pub struct AutoCheckGuard<'a>(&'a AtomicBool);

impl Drop for AutoCheckGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[derive(Debug, Default)]
struct UpdateManagerInner {
    last_check: Option<UpdateCheckResult>,
    downloaded: Option<DownloadedUpdate>,
    pending_available: Option<AppUpdateCheckDto>,
    pending_open_dialog: bool,
    last_auto_check_attempt_secs: Option<u64>,
}

/// Shared stateful coordinator for desktop update checks, downloads, and apply.
#[derive(Debug)]
pub struct AppUpdateManager {
    inner: Mutex<UpdateManagerInner>,
    check_in_flight: Arc<AtomicBool>,
    download_in_flight: Arc<AtomicBool>,
    download_cancel: Arc<AtomicBool>,
}

impl Default for AppUpdateManager {
    fn default() -> Self {
        Self::new()
    }
}

impl AppUpdateManager {
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(UpdateManagerInner::default()),
            check_in_flight: Arc::new(AtomicBool::new(false)),
            download_in_flight: Arc::new(AtomicBool::new(false)),
            download_cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Attempt to claim an automatic foreground update check slot using the
    /// process-wide [`is_auto_check_disabled`] flag.
    pub fn try_begin_foreground_auto_check(
        &self,
        settings: &UpdateSettingsDto,
        now_secs: u64,
    ) -> Option<AutoCheckGuard<'_>> {
        self.try_begin_foreground_auto_check_with_disabled(
            settings,
            is_auto_check_disabled(),
            now_secs,
        )
    }

    /// Attempt to claim an automatic foreground update check slot with an
    /// explicit `disabled` flag (testable without mutating environment vars).
    pub fn try_begin_foreground_auto_check_with_disabled(
        &self,
        settings: &UpdateSettingsDto,
        disabled: bool,
        now_secs: u64,
    ) -> Option<AutoCheckGuard<'_>> {
        if self.download_in_flight.load(Ordering::SeqCst) {
            return None;
        }
        let mut guard = self.inner.lock().ok()?;
        if guard.downloaded.is_some() {
            return None;
        }
        if !should_auto_check_foreground(
            settings,
            disabled,
            guard.last_auto_check_attempt_secs,
            now_secs,
        ) {
            return None;
        }
        if self.check_in_flight.swap(true, Ordering::SeqCst) {
            return None;
        }
        guard.last_auto_check_attempt_secs = Some(now_secs);
        drop(guard);
        Some(AutoCheckGuard(&self.check_in_flight))
    }

    /// Perform a live update check, store the cached result, and return the
    /// frontend DTO.
    pub fn check(
        &self,
        settings: &UpdateSettingsDto,
        include_beta_override: Option<bool>,
        lang: &str,
    ) -> Result<AppUpdateCheckDto, String> {
        let include_beta =
            include_beta_override.unwrap_or(settings.include_beta);
        let updater = tuulik_updater();
        let result = updater
            .check(include_beta, lang, "gui", Some(settings.client_id.as_str()))
            .map_err(|err| err.to_string())?;
        let dto = AppUpdateCheckDto::from_check_result(
            &result,
            settings.skipped_version.as_deref(),
        );
        if let Ok(mut guard) = self.inner.lock() {
            if guard
                .downloaded
                .as_ref()
                .is_some_and(|d| d.version != result.latest_version)
            {
                guard.downloaded = None;
            }
            guard.last_check = Some(result);
            if dto.update_available && !dto.skipped_by_user {
                guard.pending_available = Some(dto.clone());
            } else {
                guard.pending_available = None;
            }
        }
        Ok(dto)
    }

    /// Record that a menu/tray click wants the frontend to open the Update
    /// dialog upon mount/focus.
    pub fn mark_pending_open_dialog(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.pending_open_dialog = true;
        }
    }

    /// Consume pending dialog/update wake state on frontend mount.
    #[must_use]
    pub fn consume_pending_wake(&self) -> PendingUpdateWakeDto {
        let Ok(mut guard) = self.inner.lock() else {
            return PendingUpdateWakeDto::default();
        };
        let open_dialog = guard.pending_open_dialog;
        guard.pending_open_dialog = false;
        PendingUpdateWakeDto {
            available_update: guard.pending_available.clone(),
            open_dialog,
            downloaded_version: guard
                .downloaded
                .as_ref()
                .map(|d| d.version.clone()),
        }
    }

    /// Clear cached `pending_available` when the user skips a version.
    pub fn mark_version_skipped(&self, version: &str) {
        if let Ok(mut guard) = self.inner.lock()
            && guard
                .pending_available
                .as_ref()
                .is_some_and(|u| u.latest_version == version.trim())
        {
            guard.pending_available = None;
        }
    }

    /// Cancel any active asset download.
    pub fn cancel_download(&self) -> bool {
        let was_active = self.download_in_flight.load(Ordering::SeqCst);
        self.download_cancel.store(true, Ordering::SeqCst);
        was_active
    }

    /// Download and SHA-256 verify the asset from the latest cached check
    /// result, emitting throttled progress events through `emit_progress`.
    pub fn download_cached_update<F>(
        &self,
        mut emit_progress: F,
    ) -> Result<DownloadAppUpdateResultDto, String>
    where
        F: FnMut(AppUpdateProgressEventDto),
    {
        if self.download_in_flight.swap(true, Ordering::SeqCst) {
            return Err("an update download is already in progress".to_owned());
        }
        self.download_cancel.store(false, Ordering::SeqCst);
        let _guard = ResetFlag(&self.download_in_flight);

        let (version, asset, existing) = {
            let guard = self
                .inner
                .lock()
                .map_err(|_| "update manager lock poisoned".to_owned())?;
            let Some(ref check) = guard.last_check else {
                return Err(
                    "no cached update check available; run check_for_updates first"
                        .to_owned(),
                );
            };
            if !check.update_available {
                return Err("already up to date".to_owned());
            }
            if !check.can_self_update {
                return Err(
                    "self-update is not supported for this installation type"
                        .to_owned(),
                );
            }
            let Some(ref asset) = check.selected_asset else {
                return Err(
                    "no downloadable release asset matched this platform"
                        .to_owned(),
                );
            };
            let existing = guard.downloaded.clone().filter(|d| {
                d.version == check.latest_version && d.path.is_file()
            });
            let version = check.latest_version.clone();
            let asset = asset.clone();
            drop(guard);
            (version, asset, existing)
        };

        if let Some(cached) = existing {
            emit_progress(AppUpdateProgressEventDto {
                phase: "ready".to_owned(),
                version: cached.version.clone(),
                downloaded_bytes: cached.size,
                total_bytes: cached.size,
                percent: 100,
                message: None,
            });
            return Ok(DownloadAppUpdateResultDto {
                version: cached.version,
                file_path: cached.path.display().to_string(),
                size: cached.size,
            });
        }

        let dest_dir = std::env::temp_dir()
            .join("tuulik-updates")
            .join(format!("v{version}"));
        fs::create_dir_all(&dest_dir).map_err(|err| err.to_string())?;

        let updater = tuulik_updater();
        let base_url = updater.resolve_base_url();
        let mut last_emit = Instant::now();
        let mut last_percent: u8 = 0;

        emit_progress(AppUpdateProgressEventDto {
            phase: "downloading".to_owned(),
            version: version.clone(),
            downloaded_bytes: 0,
            total_bytes: asset.size,
            percent: 0,
            message: None,
        });

        let download_res = updater.download_and_verify(
            &base_url,
            &asset,
            &dest_dir,
            &self.download_cancel,
            |downloaded, total| {
                let effective_total =
                    if total > 0 { total } else { asset.size };
                let pct = if effective_total > 0 {
                    let ratio = (downloaded.saturating_mul(100))
                        .checked_div(effective_total)
                        .unwrap_or(0)
                        .min(100);
                    u8::try_from(ratio).unwrap_or(100)
                } else {
                    0
                };
                if pct >= last_percent.saturating_add(2)
                    || last_emit.elapsed().as_millis() >= 120
                {
                    last_percent = pct;
                    last_emit = Instant::now();
                    emit_progress(AppUpdateProgressEventDto {
                        phase: "downloading".to_owned(),
                        version: version.clone(),
                        downloaded_bytes: downloaded,
                        total_bytes: effective_total,
                        percent: pct,
                        message: None,
                    });
                }
            },
        );

        match download_res {
            Ok(file_path) => {
                let file_size =
                    fs::metadata(&file_path).map_or(asset.size, |m| m.len());
                if let Ok(mut guard) = self.inner.lock() {
                    guard.downloaded = Some(DownloadedUpdate {
                        version: version.clone(),
                        path: file_path.clone(),
                        size: file_size,
                    });
                }
                emit_progress(AppUpdateProgressEventDto {
                    phase: "ready".to_owned(),
                    version: version.clone(),
                    downloaded_bytes: file_size,
                    total_bytes: file_size,
                    percent: 100,
                    message: None,
                });
                Ok(DownloadAppUpdateResultDto {
                    version,
                    file_path: file_path.display().to_string(),
                    size: file_size,
                })
            }
            Err(err) => {
                let cancelled = self.download_cancel.load(Ordering::SeqCst);
                let msg = err.to_string();
                emit_progress(AppUpdateProgressEventDto {
                    phase: if cancelled {
                        "cancelled".to_owned()
                    } else {
                        "failed".to_owned()
                    },
                    version,
                    downloaded_bytes: 0,
                    total_bytes: asset.size,
                    percent: 0,
                    message: Some(msg.clone()),
                });
                Err(msg)
            }
        }
    }

    /// Apply the previously downloaded & verified update package.
    pub fn apply_downloaded_update(&self) -> Result<AppUpdateApplyDto, String> {
        let (manifest, install_kind, downloaded_path) = {
            let guard = self
                .inner
                .lock()
                .map_err(|_| "update manager lock poisoned".to_owned())?;
            let Some(ref check) = guard.last_check else {
                return Err("no cached update check available".to_owned());
            };
            let Some(ref manifest) = check.manifest else {
                return Err("update check has no manifest".to_owned());
            };
            let Some(ref downloaded) = guard.downloaded else {
                return Err("no downloaded update file ready; download first"
                    .to_owned());
            };
            if downloaded.version != manifest.version
                || !downloaded.path.is_file()
            {
                return Err(
                    "downloaded update artifact is stale or missing".to_owned()
                );
            }
            let manifest = manifest.clone();
            let install_kind = check.install_kind;
            let downloaded_path = downloaded.path.clone();
            drop(guard);
            (manifest, install_kind, downloaded_path)
        };

        let updater = tuulik_updater();
        let env = updater.current_env();
        let runner = DefaultCommandRunner;
        let hook = TuulikDaemonHook;
        let outcome = updater
            .apply(
                &env,
                install_kind,
                &downloaded_path,
                &manifest,
                &runner,
                &hook,
            )
            .map_err(|err| err.to_string())?;
        Ok(AppUpdateApplyDto::from(outcome))
    }

    #[cfg(test)]
    pub(crate) fn seed_check_for_test(
        &self,
        result: UpdateCheckResult,
        skipped_version: Option<&str>,
    ) {
        let dto =
            AppUpdateCheckDto::from_check_result(&result, skipped_version);
        if let Ok(mut guard) = self.inner.lock() {
            guard.last_check = Some(result);
            guard.pending_available =
                (dto.update_available && !dto.skipped_by_user).then_some(dto);
        }
    }
}

/// Format an [`SaveUpdateSettingsRequest`] setting `last_checked_at_secs`.
#[must_use]
pub fn touch_last_checked_request(now_secs: u64) -> SaveUpdateSettingsRequest {
    SaveUpdateSettingsRequest {
        last_checked_at_secs: Some(now_secs),
        ..SaveUpdateSettingsRequest::default()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use r_updater::{InstallKind, Manifest, UpdateChannel};

    use super::*;

    fn sample_manifest(version: &str, channel: &str) -> Manifest {
        let mut assets = BTreeMap::new();
        assets.insert(
            "macos-aarch64-app_zip".to_owned(),
            ManifestAsset {
                filename: format!("tuulik-{version}-aarch64-macos.app.zip"),
                path: format!(
                    "releases/v{version}/tuulik-{version}-aarch64-macos.app.zip"
                ),
                fallback_url: format!(
                    "https://github.com/JsonLee12138/Tuulik/releases/download/v{version}/tuulik-{version}-aarch64-macos.app.zip"
                ),
                sha256: "0".repeat(64),
                size: 42_000_000,
            },
        );
        Manifest {
            schema_version: 1,
            version: version.to_owned(),
            tag: format!("v{version}"),
            channel: channel.to_owned(),
            published_at: "2026-12-17T08:00:00Z".to_owned(),
            release_url: format!(
                "https://github.com/JsonLee12138/Tuulik/releases/tag/v{version}"
            ),
            notes: "### Features\n- Self-updater".to_owned(),
            assets,
        }
    }

    #[test]
    fn tuulik_identity_matches_packaging_contracts() {
        let id = tuulik_app_identity();
        assert_eq!(id.app_name, "tuulik");
        assert_eq!(id.cli_bin_name.as_deref(), Some("tuulik"));
        assert_eq!(id.gui_bin_name, "tuulik-app");
        assert_eq!(id.extra_bin_names, vec!["tuulik-daemon".to_owned()]);
        assert_eq!(id.macos_app_bundle, "Tuulik.app");
        assert_eq!(id.macos_bundle_exe, "tuulik-app");
        assert_eq!(id.env_prefix, "TUULIK");
        assert_eq!(id.header_prefix, "X-Tuulik");
        assert_eq!(id.default_base_url, DEFAULT_UPDATE_BASE_URL);
        assert_eq!(id.default_public_key, DEFAULT_UPDATE_PUBLIC_KEY);
        assert_eq!(id.default_github_repo, DEFAULT_GITHUB_REPO);
    }

    #[test]
    fn dto_marks_skipped_version_and_effective_channel() {
        let manifest = sample_manifest("1.3.0-beta.1", "beta");
        let asset = manifest.assets.get("macos-aarch64-app_zip").cloned();
        let res = UpdateCheckResult {
            current_version: "1.2.1".to_owned(),
            latest_version: "1.3.0-beta.1".to_owned(),
            update_available: true,
            channel: UpdateChannel::Beta,
            resolved_channel: Some(UpdateChannel::Beta),
            install_kind: InstallKind::MacAppBundle,
            manifest: Some(manifest),
            selected_asset_key: Some("macos-aarch64-app_zip".to_owned()),
            selected_asset: asset,
            upgrade_command: "curl -fsSL https://tuulik-updates.jsonlee12138.com/install.sh | sh".to_owned(),
            can_self_update: true,
            used_fallback: false,
        };

        let unskipped = AppUpdateCheckDto::from_check_result(&res, None);
        assert!(!unskipped.skipped_by_user);
        assert!(unskipped.is_prerelease);
        assert_eq!(unskipped.resolved_channel, "beta");
        assert_eq!(unskipped.install_kind, "mac_app_bundle");
        assert!(unskipped.can_self_update);

        let skipped =
            AppUpdateCheckDto::from_check_result(&res, Some("1.3.0-beta.1"));
        assert!(skipped.skipped_by_user);
    }

    #[test]
    fn manager_consumes_pending_wake_once() {
        let mgr = AppUpdateManager::new();
        let manifest = sample_manifest("1.3.0", "stable");
        let res = UpdateCheckResult {
            current_version: "1.2.1".to_owned(),
            latest_version: "1.3.0".to_owned(),
            update_available: true,
            channel: UpdateChannel::Stable,
            resolved_channel: Some(UpdateChannel::Stable),
            install_kind: InstallKind::MacAppBundle,
            manifest: Some(manifest),
            selected_asset_key: None,
            selected_asset: None,
            upgrade_command: String::new(),
            can_self_update: false,
            used_fallback: false,
        };
        mgr.seed_check_for_test(res, None);
        mgr.mark_pending_open_dialog();

        let wake = mgr.consume_pending_wake();
        assert!(wake.open_dialog);
        assert!(wake.available_update.is_some());

        let second = mgr.consume_pending_wake();
        assert!(!second.open_dialog);
        assert!(second.available_update.is_some());

        mgr.mark_version_skipped("1.3.0");
        let after_skip = mgr.consume_pending_wake();
        assert!(after_skip.available_update.is_none());
    }

    #[test]
    fn tc_014_foreground_auto_check_throttles_and_prevents_overlap() {
        let mgr = AppUpdateManager::new();
        let enabled = UpdateSettingsDto {
            auto_check: true,
            include_beta: false,
            skipped_version: None,
            last_checked_at_secs: None,
            client_id: "c1".to_owned(),
        };

        // Disabled or auto_check=false always skipped.
        assert!(
            mgr.try_begin_foreground_auto_check_with_disabled(
                &enabled, true, 1_000
            )
            .is_none()
        );
        let off = UpdateSettingsDto {
            auto_check: false,
            ..enabled.clone()
        };
        assert!(
            mgr.try_begin_foreground_auto_check_with_disabled(
                &off, false, 1_000
            )
            .is_none()
        );

        // First foreground check runs immediately and blocks concurrent checks.
        let g1 = mgr
            .try_begin_foreground_auto_check_with_disabled(
                &enabled, false, 1_000,
            )
            .expect("first foreground check allowed");
        assert!(
            mgr.try_begin_foreground_auto_check_with_disabled(
                &enabled, false, 2_000
            )
            .is_none(),
            "concurrent check must be blocked"
        );
        drop(g1);

        // Within 300s cooldown: skipped.
        assert!(
            mgr.try_begin_foreground_auto_check_with_disabled(
                &enabled,
                false,
                1_000 + FOREGROUND_UPDATE_CHECK_COOLDOWN_SECS - 1,
            )
            .is_none()
        );

        // At 300s cooldown boundary: allowed again.
        let g2 = mgr
            .try_begin_foreground_auto_check_with_disabled(
                &enabled,
                false,
                1_000 + FOREGROUND_UPDATE_CHECK_COOLDOWN_SECS,
            )
            .expect("check allowed after cooldown");
        drop(g2);

        // When download is in-flight: skipped.
        mgr.download_in_flight.store(true, Ordering::SeqCst);
        assert!(
            mgr.try_begin_foreground_auto_check_with_disabled(
                &enabled, false, 5_000
            )
            .is_none()
        );
        mgr.download_in_flight.store(false, Ordering::SeqCst);

        // When an update is already downloaded (readyToInstall): skipped.
        if let Ok(mut guard) = mgr.inner.lock() {
            guard.downloaded = Some(DownloadedUpdate {
                version: "1.5.0".to_owned(),
                path: PathBuf::from("/tmp/tuulik.zip"),
                size: 10,
            });
        }
        assert!(
            mgr.try_begin_foreground_auto_check_with_disabled(
                &enabled, false, 5_000
            )
            .is_none()
        );
    }

    /// [TC-017] Failed foreground checks (no `last_checked_at_secs` update)
    /// still respect the 300s cooldown before retrying.
    #[test]
    fn tc_017_failed_foreground_check_still_throttles_until_cooldown() {
        let mgr = AppUpdateManager::new();
        let enabled = UpdateSettingsDto {
            auto_check: true,
            include_beta: false,
            skipped_version: None,
            last_checked_at_secs: None,
            client_id: "c1".to_owned(),
        };

        let guard = mgr
            .try_begin_foreground_auto_check_with_disabled(
                &enabled, false, 1_000,
            )
            .expect("initial foreground check allowed");
        // Drop without updating `last_checked_at_secs` to simulate failure.
        drop(guard);

        assert!(
            mgr.try_begin_foreground_auto_check_with_disabled(
                &enabled, false, 1_060
            )
            .is_none(),
            "failed foreground check must remain throttled at +60s"
        );
        assert!(
            mgr.try_begin_foreground_auto_check_with_disabled(
                &enabled, false, 1_300
            )
            .is_some(),
            "foreground check should be allowed again at +300s"
        );
    }
}
