//! Tri-platform OS root-secret `KeyStore` `Factory + Adapter`.
//!
//! Production desktop builds use the native OS Keychain via `keyring`
//! (`tuulik.desktop` / `root-secret-v1`) to hold only the single 32-byte root
//! secret for [`tuulik_core::LazyCredentialStore`]. An explicit opt-in
//! [`FileRootKeyStore`] is also provided for deterministic headless/integration
//! tests without interactive keychain prompts.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rand_core::{OsRng, RngCore};
use tuulik_core::{
    CREDENTIALS_FILE_NAME, CoreError, KeyStore, write_atomic_private,
};
use zeroize::Zeroizing;

use crate::lock::ensure_private_dir;
use crate::platform::{AppChannel, DesktopEnv, DesktopOs};

/// OS keychain service name for Tuulik's Stable 32-byte root secret.
pub const ROOT_KEYRING_SERVICE: &str = "tuulik.desktop";

/// Legacy OS keychain service name used by `v0.1.0-beta.1` (`tuulik-beta`).
pub const LEGACY_BETA_KEYRING_SERVICE: &str = "tuulik.desktop.beta";

/// OS keychain account identifier for Tuulik's root secret.
pub const ROOT_KEYRING_ACCOUNT: &str = "root-secret-v1";

/// Filename used by opt-in [`FileRootKeyStore`] for headless/test workspaces.
pub const ROOT_KEY_FILE_NAME: &str = ".root.key";

/// Static description of the platform keychain backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyStoreBackendInfo {
    pub os: DesktopOs,
    pub backend_name: &'static str,
    pub service: &'static str,
    pub account: &'static str,
}

/// Stateless OS keystore adapter contract.
pub trait KeyStoreAdapter: Send + Sync {
    fn info(&self) -> KeyStoreBackendInfo {
        self.info_for_channel(AppChannel::compiled())
    }

    fn info_for_channel(&self, channel: AppChannel) -> KeyStoreBackendInfo;
}

/// macOS Keychain adapter (`apple-native`).
#[derive(Clone, Copy, Debug, Default)]
pub struct MacOsKeyStoreAdapter;

impl KeyStoreAdapter for MacOsKeyStoreAdapter {
    fn info_for_channel(&self, channel: AppChannel) -> KeyStoreBackendInfo {
        KeyStoreBackendInfo {
            os: DesktopOs::MacOs,
            backend_name: if channel == AppChannel::Dev {
                "FileRootKeyStore (0600 .root.key)"
            } else {
                "macOS Keychain (apple-native)"
            },
            service: channel.keyring_service(),
            account: ROOT_KEYRING_ACCOUNT,
        }
    }
}

/// Linux Secret Service adapter (`sync-secret-service`).
#[derive(Clone, Copy, Debug, Default)]
pub struct LinuxKeyStoreAdapter;

impl KeyStoreAdapter for LinuxKeyStoreAdapter {
    fn info_for_channel(&self, channel: AppChannel) -> KeyStoreBackendInfo {
        KeyStoreBackendInfo {
            os: DesktopOs::Linux,
            backend_name: if channel == AppChannel::Dev {
                "FileRootKeyStore (0600 .root.key)"
            } else {
                "Linux Secret Service (D-Bus)"
            },
            service: channel.keyring_service(),
            account: ROOT_KEYRING_ACCOUNT,
        }
    }
}

/// Windows Credential Manager adapter (`windows-native`).
#[derive(Clone, Copy, Debug, Default)]
pub struct WindowsKeyStoreAdapter;

impl KeyStoreAdapter for WindowsKeyStoreAdapter {
    fn info_for_channel(&self, channel: AppChannel) -> KeyStoreBackendInfo {
        KeyStoreBackendInfo {
            os: DesktopOs::Windows,
            backend_name: if channel == AppChannel::Dev {
                "FileRootKeyStore (0600 .root.key)"
            } else {
                "Windows Credential Manager (windows-native)"
            },
            service: channel.keyring_service(),
            account: ROOT_KEYRING_ACCOUNT,
        }
    }
}

/// Factory selecting the OS keychain adapter for any [`DesktopOs`].
#[derive(Clone, Copy, Debug, Default)]
pub struct KeyStoreFactory;

impl KeyStoreFactory {
    pub fn adapter_for(os: DesktopOs) -> Box<dyn KeyStoreAdapter> {
        match os {
            DesktopOs::MacOs => Box::new(MacOsKeyStoreAdapter),
            DesktopOs::Linux => Box::new(LinuxKeyStoreAdapter),
            DesktopOs::Windows => Box::new(WindowsKeyStoreAdapter),
        }
    }
}

/// Production desktop implementation of `tuulik-core::KeyStore` backed by the
/// native OS Keychain (`keyring`) or `0600` `.root.key` for dev and ad-hoc
/// macOS builds.
#[derive(Clone, Debug)]
pub struct DesktopKeyStore {
    env: DesktopEnv,
    data_dir_override: Option<PathBuf>,
}

impl DesktopKeyStore {
    pub const fn new(env: DesktopEnv) -> Self {
        Self {
            env,
            data_dir_override: None,
        }
    }

    /// Construct a keystore bound to an explicit `data_dir` override.
    pub const fn for_data_dir(env: DesktopEnv, data_dir: PathBuf) -> Self {
        Self {
            env,
            data_dir_override: Some(data_dir),
        }
    }

    /// Construct an explicit opt-in file-backed root keystore (intended for
    /// isolated headless tests or explicit non-keychain deployments).
    pub const fn file_backed(root_key_path: PathBuf) -> FileRootKeyStore {
        FileRootKeyStore::new(root_key_path)
    }

    /// Resolve the active data directory for file-backed root keys.
    pub fn effective_data_dir(&self) -> Option<PathBuf> {
        self.data_dir_override
            .clone()
            .or_else(|| self.env.app_data_dir())
    }

    /// Resolve the `.root.key` path under the effective data directory.
    pub fn root_key_file_path(&self) -> Option<PathBuf> {
        self.effective_data_dir()
            .map(|dir| dir.join(ROOT_KEY_FILE_NAME))
    }

    pub fn backend_info(&self) -> KeyStoreBackendInfo {
        let mut info = KeyStoreFactory::adapter_for(self.env.os)
            .info_for_channel(self.env.channel);
        if self.env.os == DesktopOs::MacOs
            && self.env.channel == AppChannel::Stable
            && !self.env.macos_signed
        {
            info.backend_name =
                "FileRootKeyStore (0600 .root.key, ad-hoc macOS)";
        }
        info
    }

    /// Resolve the file-backed root key path used by [`AppChannel::Dev`].
    pub fn dev_root_key_path(&self) -> Option<PathBuf> {
        self.root_key_file_path()
    }

    fn get_or_create_root_secret_with<R, G>(
        &self,
        read_keychain: R,
        get_or_create_keychain: G,
    ) -> Result<Zeroizing<[u8; 32]>, CoreError>
    where
        R: FnOnce(&str, &str) -> Result<Option<Zeroizing<[u8; 32]>>, CoreError>,
        G: FnOnce(&str, &str) -> Result<Zeroizing<[u8; 32]>, CoreError>,
    {
        if self.env.channel == AppChannel::Dev {
            let key_path = self.root_key_file_path().ok_or_else(|| {
                CoreError::Credential(
                    "dev channel root key requires resolved app_data_dir"
                        .to_owned(),
                )
            })?;
            return FileRootKeyStore::new(key_path).get_or_create_root_secret();
        }

        let info = self.backend_info();
        if self.env.os == DesktopOs::MacOs {
            let data_dir = self.effective_data_dir().ok_or_else(|| {
                CoreError::Credential(
                    "macOS stable root key requires resolved app_data_dir"
                        .to_owned(),
                )
            })?;
            let key_path = data_dir.join(ROOT_KEY_FILE_NAME);
            if key_path_exists(&key_path) {
                return read_verified_root_key(&key_path);
            }

            if !self.env.macos_signed {
                let cred_path = data_dir.join(CREDENTIALS_FILE_NAME);
                if key_path_exists(&cred_path) {
                    return match read_keychain(info.service, info.account)? {
                        Some(secret) => {
                            write_root_key_file(&key_path, &secret)?;
                            Ok(secret)
                        }
                        None => Err(CoreError::Credential(format!(
                            "OS keychain `{}` ({}/{}) has no root secret for existing encrypted credentials",
                            info.backend_name, info.service, info.account
                        ))),
                    };
                }
                return FileRootKeyStore::new(key_path)
                    .get_or_create_root_secret();
            }

            return get_or_create_keychain(info.service, info.account);
        }

        if let Some(key_path) = self.root_key_file_path()
            && key_path_exists(&key_path)
        {
            return read_verified_root_key(&key_path);
        }

        get_or_create_keychain(info.service, info.account)
    }
}

impl KeyStore for DesktopKeyStore {
    fn get_or_create_root_secret(
        &self,
    ) -> Result<Zeroizing<[u8; 32]>, CoreError> {
        let backend_name = self.backend_info().backend_name;
        self.get_or_create_root_secret_with(
            |service, account| {
                read_keyring_root_secret_with_label(
                    backend_name,
                    service,
                    account,
                )
            },
            |service, account| {
                get_or_create_keyring_root_secret(
                    backend_name,
                    service,
                    account,
                )
            },
        )
    }
}

fn key_path_exists(path: &Path) -> bool {
    path.exists() || fs::symlink_metadata(path).is_ok()
}

pub(crate) fn write_root_key_file(
    path: &Path,
    secret: &[u8; 32],
) -> Result<(), CoreError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        ensure_private_dir(parent, None)
            .map_err(|err| CoreError::Credential(err.to_string()))?;
    }
    write_atomic_private(path, secret.as_ref())
        .map_err(|err| CoreError::Credential(err.to_string()))
}

pub(crate) fn read_keyring_root_secret(
    service: &str,
    account: &str,
) -> Result<Option<Zeroizing<[u8; 32]>>, CoreError> {
    read_keyring_root_secret_with_label("OS keychain", service, account)
}

pub(crate) fn write_keyring_root_secret(
    service: &str,
    account: &str,
    secret: &[u8; 32],
) -> Result<(), CoreError> {
    let entry = keyring::Entry::new(service, account).map_err(|err| {
        CoreError::Credential(format!(
            "OS keychain ({service}/{account}) init failed: {err}"
        ))
    })?;
    entry.set_secret(secret.as_ref()).map_err(|err| {
        CoreError::Credential(format!(
            "OS keychain ({service}/{account}) store failed: {err}"
        ))
    })
}

fn read_keyring_root_secret_with_label(
    backend_name: &str,
    service: &str,
    account: &str,
) -> Result<Option<Zeroizing<[u8; 32]>>, CoreError> {
    let entry = keyring::Entry::new(service, account).map_err(|err| {
        CoreError::Credential(format!(
            "OS keychain `{backend_name}` ({service}/{account}) init failed: {err}"
        ))
    })?;

    match entry.get_secret() {
        Ok(raw) => {
            let raw = Zeroizing::new(raw);
            if raw.len() != 32 {
                return Err(CoreError::Credential(format!(
                    "corrupted OS keychain root secret length: expected 32 bytes, got {}",
                    raw.len()
                )));
            }
            let mut secret = Zeroizing::new([0_u8; 32]);
            secret.copy_from_slice(&raw);
            Ok(Some(secret))
        }
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(err) => Err(CoreError::Credential(format!(
            "OS keychain `{backend_name}` ({service}/{account}) read failed: {err}"
        ))),
    }
}

fn get_or_create_keyring_root_secret(
    backend_name: &str,
    service: &str,
    account: &str,
) -> Result<Zeroizing<[u8; 32]>, CoreError> {
    if let Some(secret) =
        read_keyring_root_secret_with_label(backend_name, service, account)?
    {
        return Ok(secret);
    }

    let mut secret = Zeroizing::new([0_u8; 32]);
    OsRng.fill_bytes(secret.as_mut());
    write_keyring_root_secret(service, account, &secret).map_err(|err| {
        CoreError::Credential(format!(
            "OS keychain `{backend_name}` ({service}/{account}) store failed: {err}"
        ))
    })?;
    Ok(secret)
}

/// Explicit opt-in file-backed 32-byte root [`KeyStore`] for headless
/// integration tests and isolated data directories.
///
/// Uses atomic `0600` temp-file + `sync_all` + rename writes via
/// [`write_atomic_private`] and validates non-symlink + strict `0600` mode on
/// every read.
#[derive(Debug)]
pub struct FileRootKeyStore {
    root_key_path: PathBuf,
    io_lock: Mutex<()>,
}

impl FileRootKeyStore {
    pub const fn new(root_key_path: PathBuf) -> Self {
        Self {
            root_key_path,
            io_lock: Mutex::new(()),
        }
    }

    pub fn path(&self) -> &Path {
        &self.root_key_path
    }
}

impl KeyStore for FileRootKeyStore {
    fn get_or_create_root_secret(
        &self,
    ) -> Result<Zeroizing<[u8; 32]>, CoreError> {
        let _guard =
            self.io_lock.lock().map_err(|_| CoreError::LockPoisoned)?;

        if self.root_key_path.exists()
            || fs::symlink_metadata(&self.root_key_path).is_ok()
        {
            return read_verified_root_key(&self.root_key_path);
        }

        if let Some(parent) = self.root_key_path.parent()
            && !parent.as_os_str().is_empty()
        {
            ensure_private_dir(parent, None)
                .map_err(|err| CoreError::Credential(err.to_string()))?;
        }

        let mut secret = Zeroizing::new([0_u8; 32]);
        OsRng.fill_bytes(secret.as_mut());
        write_atomic_private(&self.root_key_path, secret.as_ref())?;
        Ok(secret)
    }
}

fn read_verified_root_key(
    path: &Path,
) -> Result<Zeroizing<[u8; 32]>, CoreError> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(CoreError::Credential(format!(
            "refusing non-regular or symlink root key file `{}`",
            path.display()
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode() & 0o777;
        if mode != 0o600 {
            return Err(CoreError::Credential(format!(
                "root key file `{}` must have 0600 permissions (found {mode:o})",
                path.display()
            )));
        }
    }

    let raw = Zeroizing::new(fs::read(path)?);
    if raw.len() != 32 {
        return Err(CoreError::Credential(format!(
            "corrupted root key length: expected 32 bytes, got {}",
            raw.len()
        )));
    }
    let mut secret = Zeroizing::new([0_u8; 32]);
    secret.copy_from_slice(&raw);
    Ok(secret)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tempfile::tempdir;

    use super::*;

    fn macos_stable_env(home: &Path, signed: bool) -> DesktopEnv {
        DesktopEnv::for_test(DesktopOs::MacOs, AppChannel::Stable)
            .with_macos_signed(signed)
            .with_channel(AppChannel::Stable)
            .with_home_for_test(home)
    }

    trait TestHomeExt {
        fn with_home_for_test(self, home: &Path) -> Self;
    }

    impl TestHomeExt for DesktopEnv {
        fn with_home_for_test(mut self, home: &Path) -> Self {
            self.home = Some(home.to_path_buf());
            self.appdata = Some(home.join("AppData").join("Roaming"));
            self.xdg_config_home = Some(home.join(".config"));
            self
        }
    }

    #[test]
    fn adhoc_macos_stable_persists_root_key_without_touching_keychain() {
        let tmp = tempdir().expect("tempdir");
        let env = macos_stable_env(tmp.path(), false);
        let ks = DesktopKeyStore::new(env);
        assert_eq!(
            ks.backend_info().backend_name,
            "FileRootKeyStore (0600 .root.key, ad-hoc macOS)"
        );

        let kc_calls = AtomicUsize::new(0);
        let first = ks
            .get_or_create_root_secret_with(
                |_, _| {
                    kc_calls.fetch_add(1, Ordering::Relaxed);
                    panic!("fresh ad-hoc macOS must not read keychain")
                },
                |_, _| {
                    kc_calls.fetch_add(1, Ordering::Relaxed);
                    panic!("fresh ad-hoc macOS must not create keychain entry")
                },
            )
            .expect("first adhoc secret");
        assert_eq!(kc_calls.load(Ordering::Relaxed), 0);
        let key_path = ks.root_key_file_path().expect("root key path");
        assert!(key_path.is_file());

        let second = ks
            .get_or_create_root_secret_with(
                |_, _| panic!("cached .root.key must avoid keychain"),
                |_, _| panic!("cached .root.key must avoid keychain"),
            )
            .expect("reload adhoc secret");
        assert_eq!(*first, *second);
    }

    #[test]
    fn adhoc_macos_stable_recovers_existing_keychain_entry_once_and_caches_file()
     {
        let tmp = tempdir().expect("tempdir");
        let env = macos_stable_env(tmp.path(), false);
        let data_dir = env.app_data_dir().expect("data dir");
        fs::create_dir_all(&data_dir).expect("mkdir");
        fs::write(data_dir.join(CREDENTIALS_FILE_NAME), b"TLDCdummy")
            .expect("seed encrypted file");

        let ks = DesktopKeyStore::new(env);
        let legacy_secret = Zeroizing::new([0x42_u8; 32]);
        let reads = AtomicUsize::new(0);
        let recovered = ks
            .get_or_create_root_secret_with(
                |service, account| {
                    reads.fetch_add(1, Ordering::Relaxed);
                    assert_eq!(service, ROOT_KEYRING_SERVICE);
                    assert_eq!(account, ROOT_KEYRING_ACCOUNT);
                    Ok(Some(legacy_secret.clone()))
                },
                |_, _| panic!("must not create new keychain entry"),
            )
            .expect("recover secret");
        assert_eq!(*recovered, *legacy_secret);
        assert_eq!(reads.load(Ordering::Relaxed), 1);
        assert!(data_dir.join(ROOT_KEY_FILE_NAME).is_file());

        let cached = ks
            .get_or_create_root_secret_with(
                |_, _| panic!("subsequent reads must use cached .root.key"),
                |_, _| panic!("subsequent reads must use cached .root.key"),
            )
            .expect("cached read");
        assert_eq!(*cached, *legacy_secret);
    }

    #[test]
    fn adhoc_macos_stable_fails_closed_when_cred_exists_and_keychain_missing() {
        let tmp = tempdir().expect("tempdir");
        let env = macos_stable_env(tmp.path(), false);
        let data_dir = env.app_data_dir().expect("data dir");
        fs::create_dir_all(&data_dir).expect("mkdir");
        fs::write(data_dir.join(CREDENTIALS_FILE_NAME), b"TLDCdummy")
            .expect("seed encrypted file");

        let ks = DesktopKeyStore::new(env);
        let err = ks
            .get_or_create_root_secret_with(
                |_, _| Ok(None),
                |_, _| panic!("must fail closed rather than generating key"),
            )
            .expect_err("must fail closed");
        assert!(err.to_string().contains("no root secret"));
        assert!(!data_dir.join(ROOT_KEY_FILE_NAME).exists());

        let denied = ks
            .get_or_create_root_secret_with(
                |_, _| Err(CoreError::Credential("denied".to_owned())),
                |_, _| panic!("must propagate denial"),
            )
            .expect_err("must propagate keychain error");
        assert!(denied.to_string().contains("denied"));
        assert!(!data_dir.join(ROOT_KEY_FILE_NAME).exists());
    }

    #[test]
    fn signed_macos_and_other_oses_honor_existing_root_key_else_keychain() {
        let tmp = tempdir().expect("tempdir");
        let signed_env = macos_stable_env(tmp.path(), true);
        let signed_ks = DesktopKeyStore::new(signed_env.clone());
        let kc_secret = Zeroizing::new([0x77_u8; 32]);
        let got = signed_ks
            .get_or_create_root_secret_with(
                |_, _| panic!("signed fresh uses get_or_create"),
                |service, account| {
                    assert_eq!(service, ROOT_KEYRING_SERVICE);
                    assert_eq!(account, ROOT_KEYRING_ACCOUNT);
                    Ok(kc_secret.clone())
                },
            )
            .expect("signed keychain");
        assert_eq!(*got, *kc_secret);

        // If an ad-hoc `.root.key` already exists, upgrading to signed keeps using it.
        let file_secret = [0x99_u8; 32];
        let data_dir = signed_env.app_data_dir().expect("data dir");
        write_root_key_file(&data_dir.join(ROOT_KEY_FILE_NAME), &file_secret)
            .expect("write file key");
        let upgraded = signed_ks
            .get_or_create_root_secret_with(
                |_, _| panic!("must prefer existing .root.key"),
                |_, _| panic!("must prefer existing .root.key"),
            )
            .expect("read file key after upgrade");
        assert_eq!(*upgraded, file_secret);

        // Windows & Linux stable use OS keychain unless `.root.key` exists.
        for os in [DesktopOs::Windows, DesktopOs::Linux] {
            let os_dir = tmp.path().join(format!("{os:?}"));
            let env = DesktopEnv::for_test(os, AppChannel::Stable)
                .with_home_for_test(&os_dir);
            let ks = DesktopKeyStore::new(env);
            let kc_only = Zeroizing::new([0x33_u8; 32]);
            let res = ks
                .get_or_create_root_secret_with(
                    |_, _| panic!("uses get_or_create"),
                    |service, account| {
                        assert_eq!(service, ROOT_KEYRING_SERVICE);
                        assert_eq!(account, ROOT_KEYRING_ACCOUNT);
                        Ok(kc_only.clone())
                    },
                )
                .expect("os keychain");
            assert_eq!(*res, *kc_only);
        }
    }
}
