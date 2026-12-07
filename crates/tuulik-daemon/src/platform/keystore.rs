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
use tuulik_core::{CoreError, KeyStore, write_atomic_private};
use zeroize::Zeroizing;

use crate::lock::ensure_private_dir;
use crate::platform::{AppChannel, DesktopEnv, DesktopOs};

/// OS keychain service name for Tuulik's Stable 32-byte root secret.
pub const ROOT_KEYRING_SERVICE: &str = "tuulik.desktop";

/// OS keychain service name for Tuulik's Beta 32-byte root secret.
pub const BETA_KEYRING_SERVICE: &str = "tuulik.desktop.beta";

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
/// native OS Keychain (`keyring`).
#[derive(Clone, Debug)]
pub struct DesktopKeyStore {
    env: DesktopEnv,
}

impl DesktopKeyStore {
    pub const fn new(env: DesktopEnv) -> Self {
        Self { env }
    }

    /// Construct an explicit opt-in file-backed root keystore (intended for
    /// isolated headless tests or explicit non-keychain deployments).
    pub const fn file_backed(root_key_path: PathBuf) -> FileRootKeyStore {
        FileRootKeyStore::new(root_key_path)
    }

    pub fn backend_info(&self) -> KeyStoreBackendInfo {
        KeyStoreFactory::adapter_for(self.env.os)
            .info_for_channel(self.env.channel)
    }

    /// Resolve the file-backed root key path used by [`AppChannel::Dev`].
    pub fn dev_root_key_path(&self) -> Option<PathBuf> {
        self.env
            .app_data_dir()
            .map(|dir| dir.join(ROOT_KEY_FILE_NAME))
    }
}

impl KeyStore for DesktopKeyStore {
    fn get_or_create_root_secret(
        &self,
    ) -> Result<Zeroizing<[u8; 32]>, CoreError> {
        if self.env.channel == AppChannel::Dev {
            let key_path = self.dev_root_key_path().ok_or_else(|| {
                CoreError::Credential(
                    "dev channel root key requires resolved app_data_dir"
                        .to_owned(),
                )
            })?;
            return FileRootKeyStore::new(key_path).get_or_create_root_secret();
        }

        let info = self.backend_info();
        let entry =
            keyring::Entry::new(info.service, info.account).map_err(|err| {
                CoreError::Credential(format!(
                    "OS keychain `{}` ({}/{}) init failed: {err}",
                    info.backend_name, info.service, info.account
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
                Ok(secret)
            }
            Err(keyring::Error::NoEntry) => {
                let mut secret = Zeroizing::new([0_u8; 32]);
                OsRng.fill_bytes(secret.as_mut());
                entry.set_secret(secret.as_ref()).map_err(|err| {
                    CoreError::Credential(format!(
                        "OS keychain `{}` ({}/{}) store failed: {err}",
                        info.backend_name, info.service, info.account
                    ))
                })?;
                Ok(secret)
            }
            Err(err) => Err(CoreError::Credential(format!(
                "OS keychain `{}` ({}/{}) read failed: {err}",
                info.backend_name, info.service, info.account
            ))),
        }
    }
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
