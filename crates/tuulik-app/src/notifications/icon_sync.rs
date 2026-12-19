//! Idempotent startup synchronization for desktop notification icons across
//! macOS (`LaunchServices` `.app` bundle registration), Windows (HKCU AUMID
//! registry + content-hashed `.ico`), and Linux (hicolor SVG + icon cache).

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use sha2::{Digest as _, Sha256};
use tuulik_daemon::platform::{AppChannel, DesktopEnv, DesktopOs};

use super::{TUULIK_APP_ID, os_notifications_disabled};

const EMBEDDED_TUULIK_ICO: &[u8] = include_bytes!("../../icons/icon.ico");
const EMBEDDED_TUULIK_SVG: &[u8] =
    include_bytes!("../../../../apps/web/public/favicon.svg");

const MACOS_LSREGISTER_PATH: &str = "/System/Library/Frameworks/\
    CoreServices.framework/Frameworks/LaunchServices.framework/Support/\
    lsregister";
const WINDOWS_AUMID_SUBKEY_PREFIX: &str = r"Software\Classes\AppUserModelId\";
const WINDOWS_ICON_PREFIX: &str = "tuulik-icon-";
const WINDOWS_ICON_BACKGROUND_COLOR: &str = "FF171717";
const TUULIK_DISPLAY_NAME: &str = AppChannel::compiled().display_name();
const ICON_STAMP_PREFIX: &str = "notification-icon";

fn windows_aumid_subkey() -> String {
    format!("{WINDOWS_AUMID_SUBKEY_PREFIX}{TUULIK_APP_ID}")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NotificationIconEnv {
    pub os: DesktopOs,
    pub app_data_dir: Option<PathBuf>,
    pub current_exe: Option<PathBuf>,
    pub bundle_id: Option<String>,
    pub home: Option<PathBuf>,
    pub xdg_data_home: Option<PathBuf>,
    pub disable_os_notifications: bool,
}

impl NotificationIconEnv {
    pub(crate) fn current() -> Self {
        #[cfg(target_os = "macos")]
        let bundle_id = super::macos::current_bundle_identifier();
        #[cfg(not(target_os = "macos"))]
        let bundle_id = Some(TUULIK_APP_ID.to_owned());

        Self {
            os: DesktopOs::current(),
            app_data_dir: DesktopEnv::current().app_data_dir(),
            current_exe: std::env::current_exe().ok(),
            bundle_id,
            home: std::env::home_dir(),
            xdg_data_home: std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
            disable_os_notifications: os_notifications_disabled(),
        }
    }
}

impl Default for NotificationIconEnv {
    fn default() -> Self {
        Self {
            os: DesktopOs::current(),
            app_data_dir: None,
            current_exe: None,
            bundle_id: None,
            home: None,
            xdg_data_home: None,
            disable_os_notifications: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct IconCommandOutput {
    pub status_code: i32,
    pub stderr: String,
}

impl IconCommandOutput {
    pub(crate) const fn success(&self) -> bool {
        self.status_code == 0
    }
}

pub(crate) trait IconCommandRunner {
    fn run(
        &self,
        program: &Path,
        args: &[&str],
    ) -> io::Result<IconCommandOutput>;
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct OsIconCommandRunner;

impl IconCommandRunner for OsIconCommandRunner {
    fn run(
        &self,
        program: &Path,
        args: &[&str],
    ) -> io::Result<IconCommandOutput> {
        let mut cmd = Command::new(program);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(
                tuulik_daemon::platform::WINDOWS_CREATE_NO_WINDOW,
            );
        }
        let output = cmd.output()?;
        Ok(IconCommandOutput {
            status_code: output.status.code().unwrap_or(-1),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }
}

pub(crate) trait WindowsRegistryWriter {
    fn write_hkcu_sz_values(
        &self,
        subkey: &str,
        entries: &[(&str, &str)],
    ) -> io::Result<()>;
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct OsWindowsRegistryWriter;

#[cfg(target_os = "windows")]
#[expect(
    unsafe_code,
    reason = "Win32 HKCU AppUserModelId registry registration uses Win32_System_Registry FFI"
)]
mod win32_registry {
    use std::io;

    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, REG_SZ, RegCloseKey, RegCreateKeyW,
        RegSetValueExW,
    };
    use windows::core::HSTRING;

    struct RegKeyGuard(HKEY);

    impl Drop for RegKeyGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: `self.0` is an open HKEY acquired from `RegCreateKeyW`.
                unsafe {
                    let _ = RegCloseKey(self.0);
                }
            }
        }
    }

    fn win32_error_to_io(code: u32) -> io::Error {
        i32::try_from(code).map_or_else(
            |_| io::Error::other(format!("Win32 registry error {code}")),
            io::Error::from_raw_os_error,
        )
    }

    pub(super) fn write_hkcu_sz_values(
        subkey: &str,
        entries: &[(&str, &str)],
    ) -> io::Result<()> {
        let subkey_wide = HSTRING::from(subkey);
        let mut key = HKEY::default();
        // SAFETY: `HKEY_CURRENT_USER` is a predefined root handle, `subkey_wide`
        // is NUL-terminated UTF-16, and `key` receives the opened handle.
        let create_err = unsafe {
            RegCreateKeyW(HKEY_CURRENT_USER, &subkey_wide, &raw mut key)
        };
        if create_err.0 != 0 {
            return Err(win32_error_to_io(create_err.0));
        }
        let _guard = RegKeyGuard(key);

        for (name, value) in entries {
            let name_wide = HSTRING::from(*name);
            let utf16_bytes: Vec<u8> = value
                .encode_utf16()
                .chain(std::iter::once(0))
                .flat_map(u16::to_le_bytes)
                .collect();
            // SAFETY: `key` is valid until `_guard` drops, `name_wide` is
            // NUL-terminated UTF-16, and `utf16_bytes` is a NUL-terminated
            // little-endian UTF-16 `REG_SZ` payload.
            let set_err = unsafe {
                RegSetValueExW(
                    key,
                    &name_wide,
                    None,
                    REG_SZ,
                    Some(&utf16_bytes),
                )
            };
            if set_err.0 != 0 {
                return Err(win32_error_to_io(set_err.0));
            }
        }
        Ok(())
    }
}

impl WindowsRegistryWriter for OsWindowsRegistryWriter {
    fn write_hkcu_sz_values(
        &self,
        subkey: &str,
        entries: &[(&str, &str)],
    ) -> io::Result<()> {
        #[cfg(target_os = "windows")]
        {
            win32_registry::write_hkcu_sz_values(subkey, entries)
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (subkey, entries);
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Windows registry writer unavailable on non-Windows host",
            ))
        }
    }
}

/// Synchronize OS desktop notification icon registration and caches idempotently.
///
/// Skips OS side effects when `TUULIK_DISABLE_OS_NOTIFICATIONS=1` or under `cfg!(test)`.
pub fn sync_notification_icon() -> io::Result<bool> {
    if cfg!(test) {
        return Ok(false);
    }
    let env = NotificationIconEnv::current();
    sync_notification_icon_with_env(
        &env,
        &OsIconCommandRunner,
        &OsWindowsRegistryWriter,
    )
}

pub(crate) fn sync_notification_icon_with_env(
    env: &NotificationIconEnv,
    runner: &dyn IconCommandRunner,
    registry: &dyn WindowsRegistryWriter,
) -> io::Result<bool> {
    if env.disable_os_notifications {
        return Ok(false);
    }
    match env.os {
        DesktopOs::MacOs => sync_macos_notification_icon(env, runner),
        DesktopOs::Windows => sync_windows_notification_icon(env, registry),
        DesktopOs::Linux => sync_linux_notification_icon(env, runner),
    }
}

fn sync_macos_notification_icon(
    env: &NotificationIconEnv,
    runner: &dyn IconCommandRunner,
) -> io::Result<bool> {
    let Some(exe) = env.current_exe.as_deref() else {
        return Ok(false);
    };
    let Some(bundle) = resolve_macos_app_bundle(exe) else {
        return Ok(false);
    };
    let icns_path = bundle.join("Contents/Resources/AppIcon.icns");
    if !icns_path.is_file() {
        return Ok(false);
    }

    let bundle_id = env
        .bundle_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .unwrap_or(TUULIK_APP_ID);
    let icns_bytes = fs::read(&icns_path)?;
    let hash16 = sha256_prefix16(&icns_bytes);
    let stamp = format!("macos:{bundle_id}:{hash16}:{}", bundle.display());
    let stamp_name = stamp_filename(Some(bundle_id));

    if env
        .app_data_dir
        .as_deref()
        .is_some_and(|dir| stamp_matches(&dir.join(&stamp_name), &stamp))
    {
        return Ok(false);
    }

    let bundle_str = bundle.to_string_lossy();
    let out = runner.run(
        Path::new(MACOS_LSREGISTER_PATH),
        &["-f", bundle_str.as_ref()],
    )?;
    if !out.success() {
        return Err(io::Error::other(format!(
            "lsregister failed with exit code {}: {}",
            out.status_code,
            out.stderr.trim()
        )));
    }

    if let Some(dir) = env.app_data_dir.as_deref() {
        write_stamp(dir, &stamp_name, &stamp)?;
    }
    Ok(true)
}

fn sync_windows_notification_icon(
    env: &NotificationIconEnv,
    registry: &dyn WindowsRegistryWriter,
) -> io::Result<bool> {
    let Some(app_data_dir) = env.app_data_dir.as_deref() else {
        return Ok(false);
    };

    let hash16 = sha256_prefix16(EMBEDDED_TUULIK_ICO);
    let icon_filename = format!("{WINDOWS_ICON_PREFIX}{hash16}.ico");
    let icon_path = app_data_dir.join(&icon_filename);
    let stamp = format!("windows:{hash16}:{}", icon_path.display());
    let stamp_name = stamp_filename(None);

    if stamp_matches(&app_data_dir.join(&stamp_name), &stamp)
        && icon_path.is_file()
    {
        return Ok(false);
    }

    fs::create_dir_all(app_data_dir)?;
    fs::write(&icon_path, EMBEDDED_TUULIK_ICO)?;

    let icon_uri = icon_path.to_string_lossy();
    let entries = [
        ("DisplayName", TUULIK_DISPLAY_NAME),
        ("IconUri", icon_uri.as_ref()),
        ("IconBackgroundColor", WINDOWS_ICON_BACKGROUND_COLOR),
    ];
    let aumid_subkey = windows_aumid_subkey();
    registry.write_hkcu_sz_values(&aumid_subkey, &entries)?;
    cleanup_stale_windows_icons(app_data_dir, &icon_filename)?;

    write_stamp(app_data_dir, &stamp_name, &stamp)?;
    Ok(true)
}

fn sync_linux_notification_icon(
    env: &NotificationIconEnv,
    runner: &dyn IconCommandRunner,
) -> io::Result<bool> {
    let Some(hicolor_dir) = resolve_linux_hicolor_dir(env) else {
        return Ok(false);
    };
    let icon_path = hicolor_dir.join("scalable/apps/tuulik.svg");
    let hash16 = sha256_prefix16(EMBEDDED_TUULIK_SVG);
    let stamp = format!("linux:{hash16}:{}", icon_path.display());
    let stamp_name = stamp_filename(None);

    let bytes_match = fs::read(&icon_path)
        .is_ok_and(|existing| existing == EMBEDDED_TUULIK_SVG);
    let stamp_ok = env
        .app_data_dir
        .as_deref()
        .is_none_or(|dir| stamp_matches(&dir.join(&stamp_name), &stamp));
    if bytes_match && stamp_ok {
        return Ok(false);
    }

    if !bytes_match {
        if let Some(parent) = icon_path.parent()
            && let Err(err) = fs::create_dir_all(parent)
        {
            if err.kind() == io::ErrorKind::PermissionDenied {
                return Ok(false);
            }
            return Err(err);
        }
        if let Err(err) = fs::write(&icon_path, EMBEDDED_TUULIK_SVG) {
            if err.kind() == io::ErrorKind::PermissionDenied {
                return Ok(false);
            }
            return Err(err);
        }
    }

    let hicolor_str = hicolor_dir.to_string_lossy();
    match runner.run(
        Path::new("gtk-update-icon-cache"),
        &["-f", "-t", hicolor_str.as_ref()],
    ) {
        Ok(_out) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }

    if let Some(dir) = env.app_data_dir.as_deref() {
        write_stamp(dir, &stamp_name, &stamp)?;
    }
    Ok(true)
}

fn cleanup_stale_windows_icons(
    app_data_dir: &Path,
    current_filename: &str,
) -> io::Result<()> {
    for entry in fs::read_dir(app_data_dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        if name.starts_with(WINDOWS_ICON_PREFIX)
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("ico"))
            && name != current_filename
        {
            let _ = fs::remove_file(&path);
        }
    }
    Ok(())
}

fn resolve_linux_hicolor_dir(env: &NotificationIconEnv) -> Option<PathBuf> {
    let data_home = env
        .xdg_data_home
        .clone()
        .filter(|dir| {
            !dir.as_os_str().is_empty()
                && (dir.is_absolute() || dir.to_string_lossy().starts_with('/'))
        })
        .or_else(|| env.home.as_ref().map(|h| h.join(".local/share")))?;
    Some(data_home.join("icons/hicolor"))
}

fn resolve_macos_app_bundle(exe: &Path) -> Option<PathBuf> {
    let macos_dir = exe.parent()?;
    if macos_dir.file_name().and_then(|n| n.to_str()) != Some("MacOS") {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name().and_then(|n| n.to_str()) != Some("Contents") {
        return None;
    }
    let bundle = contents_dir.parent()?;
    (bundle.extension().and_then(|e| e.to_str()) == Some("app"))
        .then(|| bundle.to_path_buf())
}

fn sha256_prefix16(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(16);
    for byte in digest.iter().take(8) {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

fn stamp_filename(bundle_id: Option<&str>) -> String {
    match bundle_id {
        Some(id) if !id.trim().is_empty() => {
            let safe: String = id
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric()
                        || c == '.'
                        || c == '-'
                        || c == '_'
                    {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            format!("{ICON_STAMP_PREFIX}-{safe}.stamp")
        }
        _ => format!("{ICON_STAMP_PREFIX}.stamp"),
    }
}

fn stamp_matches(stamp_path: &Path, expected: &str) -> bool {
    fs::read_to_string(stamp_path)
        .ok()
        .is_some_and(|existing| existing == expected)
}

fn write_stamp(
    app_data_dir: &Path,
    stamp_name: &str,
    stamp: &str,
) -> io::Result<()> {
    fs::create_dir_all(app_data_dir)?;
    fs::write(app_data_dir.join(stamp_name), stamp)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[derive(Default)]
    struct RecordingRunner {
        calls: Mutex<Vec<(PathBuf, Vec<String>)>>,
        status_code: i32,
        fail_not_found: bool,
    }

    impl IconCommandRunner for RecordingRunner {
        fn run(
            &self,
            program: &Path,
            args: &[&str],
        ) -> io::Result<IconCommandOutput> {
            self.calls.lock().expect("lock").push((
                program.to_path_buf(),
                args.iter().map(|s| (*s).to_string()).collect(),
            ));
            if self.fail_not_found {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "tool not found",
                ));
            }
            Ok(IconCommandOutput {
                status_code: self.status_code,
                stderr: if self.status_code == 0 {
                    String::new()
                } else {
                    "mock error".to_owned()
                },
            })
        }
    }

    type RegistryWriteRecord = (String, Vec<(String, String)>);

    #[derive(Default)]
    struct RecordingRegistry {
        writes: Mutex<Vec<RegistryWriteRecord>>,
        fail: bool,
    }

    impl WindowsRegistryWriter for RecordingRegistry {
        fn write_hkcu_sz_values(
            &self,
            subkey: &str,
            entries: &[(&str, &str)],
        ) -> io::Result<()> {
            if self.fail {
                return Err(io::Error::other("registry write denied"));
            }
            self.writes.lock().expect("lock").push((
                subkey.to_owned(),
                entries
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
            ));
            Ok(())
        }
    }

    #[test]
    fn disable_env_skips_icon_sync_for_all_platforms() {
        let tmp = tempfile::tempdir().expect("tempdir");
        for os in [DesktopOs::MacOs, DesktopOs::Windows, DesktopOs::Linux] {
            let env = NotificationIconEnv {
                os,
                app_data_dir: Some(tmp.path().to_path_buf()),
                current_exe: Some(
                    tmp.path().join("Tuulik.app/Contents/MacOS/tuulik-app"),
                ),
                bundle_id: Some("io.github.jsonlee12138.tuulik".to_owned()),
                home: Some(tmp.path().to_path_buf()),
                xdg_data_home: None,
                disable_os_notifications: true,
            };
            let runner = RecordingRunner::default();
            let registry = RecordingRegistry::default();
            let updated =
                sync_notification_icon_with_env(&env, &runner, &registry)
                    .expect("skip ok");
            assert!(!updated);
            assert!(runner.calls.lock().expect("lock").is_empty());
            assert!(registry.writes.lock().expect("lock").is_empty());
        }
    }

    #[test]
    fn macos_icon_sync_is_idempotent_by_bundle_id_hash_and_path() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let app_data = tmp.path().join("app-data");

        let make_bundle = |name: &str, icns_bytes: &[u8]| {
            let bundle = tmp.path().join(name);
            let macos = bundle.join("Contents/MacOS");
            let resources = bundle.join("Contents/Resources");
            fs::create_dir_all(&macos).expect("macos dir");
            fs::create_dir_all(&resources).expect("resources dir");
            let exe = macos.join("tuulik-app");
            fs::write(&exe, b"bin").expect("exe");
            fs::write(resources.join("AppIcon.icns"), icns_bytes)
                .expect("icns");
            (bundle, exe)
        };

        let (formal_bundle, formal_exe) = make_bundle("Tuulik.app", b"icns-v1");
        let (dev_bundle, dev_exe) = make_bundle("Tuulik Dev.app", b"icns-v1");

        let formal_env = NotificationIconEnv {
            os: DesktopOs::MacOs,
            app_data_dir: Some(app_data.clone()),
            current_exe: Some(formal_exe),
            bundle_id: Some("io.github.jsonlee12138.tuulik".to_owned()),
            ..NotificationIconEnv::default()
        };
        let dev_env = NotificationIconEnv {
            os: DesktopOs::MacOs,
            app_data_dir: Some(app_data),
            current_exe: Some(dev_exe),
            bundle_id: Some("io.github.jsonlee12138.tuulik.dev".to_owned()),
            ..NotificationIconEnv::default()
        };

        let runner = RecordingRunner::default();
        let registry = RecordingRegistry::default();

        assert!(
            sync_notification_icon_with_env(&formal_env, &runner, &registry)
                .expect("first formal sync")
        );
        // Second call with identical bundle_id, hash, and path is skipped.
        assert!(
            !sync_notification_icon_with_env(&formal_env, &runner, &registry)
                .expect("idempotent formal skip")
        );
        // Dev bundle with distinct bundle_id still registers without colliding.
        assert!(
            sync_notification_icon_with_env(&dev_env, &runner, &registry)
                .expect("first dev sync")
        );
        assert!(
            !sync_notification_icon_with_env(&dev_env, &runner, &registry)
                .expect("idempotent dev skip")
        );

        let calls = runner.calls.lock().expect("lock");
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].0, PathBuf::from(MACOS_LSREGISTER_PATH));
        assert_eq!(
            calls[0].1,
            vec![
                "-f".to_owned(),
                formal_bundle.to_string_lossy().into_owned()
            ]
        );
        assert_eq!(
            calls[1].1,
            vec!["-f".to_owned(), dev_bundle.to_string_lossy().into_owned()]
        );
        drop(calls);

        // Changing AppIcon.icns content invalidates stamp and re-runs lsregister.
        fs::write(
            formal_bundle.join("Contents/Resources/AppIcon.icns"),
            b"icns-v2",
        )
        .expect("update icns");
        assert!(
            sync_notification_icon_with_env(&formal_env, &runner, &registry)
                .expect("resync after icon update")
        );
        assert_eq!(runner.calls.lock().expect("lock").len(), 3);
    }

    #[test]
    fn windows_icon_sync_writes_hashed_ico_cleans_stale_and_registers_hkcu_aumid()
     {
        let tmp = tempfile::tempdir().expect("tempdir");
        let app_data = tmp.path().join("appdata");
        fs::create_dir_all(&app_data).expect("appdata");
        let stale = app_data.join("tuulik-icon-0000000000000000.ico");
        fs::write(&stale, b"stale").expect("stale ico");

        let env = NotificationIconEnv {
            os: DesktopOs::Windows,
            app_data_dir: Some(app_data.clone()),
            ..NotificationIconEnv::default()
        };
        let runner = RecordingRunner::default();
        let registry = RecordingRegistry::default();

        assert!(
            sync_notification_icon_with_env(&env, &runner, &registry)
                .expect("first windows sync")
        );
        assert!(!stale.exists(), "stale icon must be removed");

        let expected_hash = sha256_prefix16(EMBEDDED_TUULIK_ICO);
        let expected_ico =
            app_data.join(format!("tuulik-icon-{expected_hash}.ico"));
        assert!(expected_ico.is_file());
        assert_eq!(
            fs::read(&expected_ico).expect("read ico"),
            EMBEDDED_TUULIK_ICO
        );

        let writes = registry.writes.lock().expect("lock");
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].0, windows_aumid_subkey());
        assert_eq!(
            writes[0].1,
            vec![
                ("DisplayName".to_owned(), TUULIK_DISPLAY_NAME.to_owned()),
                (
                    "IconUri".to_owned(),
                    expected_ico.to_string_lossy().into_owned()
                ),
                ("IconBackgroundColor".to_owned(), "FF171717".to_owned()),
            ]
        );
        drop(writes);

        // Second call is idempotent.
        assert!(
            !sync_notification_icon_with_env(&env, &runner, &registry)
                .expect("idempotent windows skip")
        );
        assert_eq!(registry.writes.lock().expect("lock").len(), 1);
    }

    #[test]
    fn linux_icon_sync_creates_refreshes_hicolor_svg_and_is_idempotent() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let app_data = tmp.path().join("config/tuulik");
        let xdg_data = tmp.path().join("xdg-data");

        let env = NotificationIconEnv {
            os: DesktopOs::Linux,
            app_data_dir: Some(app_data),
            home: Some(tmp.path().to_path_buf()),
            xdg_data_home: Some(xdg_data.clone()),
            ..NotificationIconEnv::default()
        };
        let runner = RecordingRunner::default();
        let registry = RecordingRegistry::default();

        // Missing SVG -> created + gtk-update-icon-cache invoked.
        assert!(
            sync_notification_icon_with_env(&env, &runner, &registry)
                .expect("create missing linux svg")
        );
        let icon_path = xdg_data.join("icons/hicolor/scalable/apps/tuulik.svg");
        assert_eq!(
            fs::read(&icon_path).expect("read svg"),
            EMBEDDED_TUULIK_SVG
        );
        assert_eq!(runner.calls.lock().expect("lock").len(), 1);
        assert_eq!(
            runner.calls.lock().expect("lock")[0].0,
            PathBuf::from("gtk-update-icon-cache")
        );

        // Second call -> idempotent skip.
        assert!(
            !sync_notification_icon_with_env(&env, &runner, &registry)
                .expect("idempotent linux skip")
        );
        assert_eq!(runner.calls.lock().expect("lock").len(), 1);

        // Changed SVG -> overwritten and cache refreshed even if gtk-update-icon-cache missing.
        fs::write(&icon_path, b"<svg>old</svg>").expect("corrupt svg");
        let missing_tool_runner = RecordingRunner {
            fail_not_found: true,
            ..RecordingRunner::default()
        };
        assert!(
            sync_notification_icon_with_env(
                &env,
                &missing_tool_runner,
                &registry
            )
            .expect("refresh changed linux svg")
        );
        assert_eq!(
            fs::read(&icon_path).expect("read refreshed svg"),
            EMBEDDED_TUULIK_SVG
        );
    }
}
