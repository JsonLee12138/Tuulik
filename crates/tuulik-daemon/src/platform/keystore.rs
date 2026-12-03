//! Tri-platform OS root-secret `KeyStore` `Factory + Adapter` skeleton.

use tuulik_core::{CoreError, KeyStore};
use zeroize::Zeroizing;

use crate::platform::{DesktopEnv, DesktopOs};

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
}

impl DesktopKeyStore {
    pub const fn new(env: DesktopEnv) -> Self {
        Self { env }
    }

    pub fn backend_info(&self) -> KeyStoreBackendInfo {
        KeyStoreFactory::adapter_for(self.env.os).info()
    }
}

impl KeyStore for DesktopKeyStore {
    fn get_or_create_root_secret(
        &self,
    ) -> Result<Zeroizing<[u8; 32]>, CoreError> {
        let info = self.backend_info();
        Err(CoreError::Adapter(format!(
            "OS keychain backend `{}` ({}/{}) wired in Phase 1B/2",
            info.backend_name, info.service, info.account
        )))
    }
}
