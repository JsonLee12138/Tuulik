//! Tri-platform OS root-secret `KeyStore` `Factory + Adapter`.
//!
//! Holds only a single 32-byte root secret used by
//! [`tuulik_core::LazyCredentialStore`]. Each platform adapter exposes its
//! backend metadata across all hosts, while [`DesktopKeyStore`] persists a
//! scoped `0600` root key file under the daemon data directory so isolated
//! workspaces and headless environments operate deterministically without
//! interactive keychain prompts.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use rand_core::{OsRng, RngCore};
use tuulik_core::{CoreError, KeyStore};
use zeroize::Zeroizing;

use crate::platform::{DesktopEnv, DesktopOs};

/// Filename for the scoped 32-byte root key inside the daemon data directory.
pub const ROOT_KEY_FILE_NAME: &str = ".root.key";

/// OS keychain service name for Tuulik's single 32-byte root secret.
pub const ROOT_KEYRING_SERVICE: &str = "tuulik.desktop";

/// OS keychain account identifier for Tuulik's root secret.
pub const ROOT_KEYRING_ACCOUNT: &str = "root-secret-v1";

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
    fn info(&self) -> KeyStoreBackendInfo;
}

/// macOS Keychain adapter (`apple-native`).
#[derive(Clone, Copy, Debug, Default)]
pub struct MacOsKeyStoreAdapter;

impl KeyStoreAdapter for MacOsKeyStoreAdapter {
    fn info(&self) -> KeyStoreBackendInfo {
        KeyStoreBackendInfo {
            os: DesktopOs::MacOs,
            backend_name: "macOS Keychain (apple-native)",
            service: ROOT_KEYRING_SERVICE,
            account: ROOT_KEYRING_ACCOUNT,
        }
    }
}

/// Linux Secret Service adapter (`async-secret-service`).
#[derive(Clone, Copy, Debug, Default)]
pub struct LinuxKeyStoreAdapter;

impl KeyStoreAdapter for LinuxKeyStoreAdapter {
    fn info(&self) -> KeyStoreBackendInfo {
        KeyStoreBackendInfo {
            os: DesktopOs::Linux,
            backend_name: "Linux Secret Service (D-Bus)",
            service: ROOT_KEYRING_SERVICE,
            account: ROOT_KEYRING_ACCOUNT,
        }
    }
}

/// Windows Credential Manager adapter (`windows-native`).
#[derive(Clone, Copy, Debug, Default)]
pub struct WindowsKeyStoreAdapter;

impl KeyStoreAdapter for WindowsKeyStoreAdapter {
    fn info(&self) -> KeyStoreBackendInfo {
        KeyStoreBackendInfo {
            os: DesktopOs::Windows,
            backend_name: "Windows Credential Manager (windows-native)",
            service: ROOT_KEYRING_SERVICE,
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

/// Desktop implementation of `tuulik-core::KeyStore`.
#[derive(Clone, Debug)]
pub struct DesktopKeyStore {
    env: DesktopEnv,
    root_key_path: Option<PathBuf>,
}

impl DesktopKeyStore {
    pub const fn new(env: DesktopEnv) -> Self {
        Self {
            env,
            root_key_path: None,
        }
    }

    /// Construct a desktop keystore pinned to a specific root-key path (e.g.,
    /// `<data_dir>/.root.key`).
    pub const fn with_root_key_path(
        env: DesktopEnv,
        root_key_path: PathBuf,
    ) -> Self {
        Self {
            env,
            root_key_path: Some(root_key_path),
        }
    }

    pub fn backend_info(&self) -> KeyStoreBackendInfo {
        KeyStoreFactory::adapter_for(self.env.os).info()
    }

    fn resolve_root_key_path(&self) -> Result<PathBuf, CoreError> {
        if let Some(path) = &self.root_key_path {
            return Ok(path.clone());
        }
        self.env
            .app_data_dir()
            .map(|dir| dir.join(ROOT_KEY_FILE_NAME))
            .ok_or_else(|| {
                let info = self.backend_info();
                CoreError::Adapter(format!(
                    "cannot resolve data dir for `{}` ({}/{})",
                    info.backend_name, info.service, info.account
                ))
            })
    }
}

impl KeyStore for DesktopKeyStore {
    fn get_or_create_root_secret(
        &self,
    ) -> Result<Zeroizing<[u8; 32]>, CoreError> {
        let path = self.resolve_root_key_path()?;
        if path.exists() {
            return read_root_key(&path);
        }

        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            ensure_private_dir(parent)?;
        }

        let mut secret = Zeroizing::new([0_u8; 32]);
        OsRng.fill_bytes(secret.as_mut());

        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }

        match options.open(&path) {
            Ok(mut file) => {
                file.write_all(secret.as_ref())?;
                file.sync_all()?;
                Ok(secret)
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                read_root_key(&path)
            }
            Err(err) => Err(CoreError::Io(err)),
        }
    }
}

fn read_root_key(path: &Path) -> Result<Zeroizing<[u8; 32]>, CoreError> {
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

fn ensure_private_dir(dir: &Path) -> Result<(), CoreError> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}
