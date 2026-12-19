//! Lazy single-root-key AEAD credential store adapted from Ruum.
//!
//! Only a single 32-byte root secret is held in the platform [`KeyStore`]. All
//! mail and AI secrets are encrypted locally in `device-credentials.enc` using
//! `AES-256-GCM` with an `HMAC-SHA256` derived subkey and user-bound AAD.
//!
//! Invariant: constructing [`LazyCredentialStore`] performs zero `KeyStore`
//! calls, and both [`LazyCredentialStore::get`] and
//! [`LazyCredentialStore::delete`] short-circuit with zero `KeyStore` calls
//! whenever the ciphertext file does not exist yet.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use hmac::{Hmac, Mac};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use zeroize::{Zeroize, Zeroizing};

use crate::adapters::KeyStore;
use crate::error::CoreError;

/// Default filename for the encrypted credential bundle.
pub const CREDENTIALS_FILE_NAME: &str = "device-credentials.enc";

/// Service namespace for mail account secrets (`OAuth2` tokens, app passwords).
pub const MAIL_CREDENTIAL_SERVICE: &str = "tuulik.mail";

/// Service namespace for AI provider API keys.
pub const AI_CREDENTIAL_SERVICE: &str = "tuulik.ai";

/// Service namespace for user-defined custom credentials.
pub const CUSTOM_CREDENTIAL_SERVICE: &str = "tuulik.custom";

const MAGIC: &[u8; 4] = b"TLDC";
const FORMAT_VERSION: u8 = 1;
const NONCE_LEN: usize = 12;
const HEADER_LEN: usize = 4 + 1 + NONCE_LEN;
const KDF_INFO: &[u8] = b"tuulik:device-credentials:v1";

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Compute a safe, non-reversible masked preview for display in the UI.
///
/// - JSON-structured OAuth payloads return `"OAuth ••••"`.
/// - Length >= 12 reveals first 4 and last 4 characters (`sk-p••••9f2a`).
/// - Length 8..=11 reveals first 2 and last 2 characters.
/// - Shorter secrets return `"••••"`.
pub fn mask_secret_preview(secret: &str) -> String {
    let trimmed = secret.trim();
    if trimmed.starts_with('{') && trimmed.ends_with('}') {
        return "OAuth ••••".to_owned();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    let len = chars.len();
    if len >= 12 {
        let prefix: String = chars.iter().take(4).collect();
        let suffix: String = chars.iter().skip(len - 4).collect();
        format!("{prefix}••••{suffix}")
    } else if len >= 8 {
        let prefix: String = chars.iter().take(2).collect();
        let suffix: String = chars.iter().skip(len - 2).collect();
        format!("{prefix}••••{suffix}")
    } else {
        "••••".to_owned()
    }
}

/// Wrapper around sensitive credential material that redacts [`fmt::Debug`]
/// and zeroizes memory on drop.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretString(Zeroizing<String>);

impl SecretString {
    pub fn new(value: impl Into<String>) -> Self {
        Self(Zeroizing::new(value.into()))
    }

    pub fn expose(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretString(<redacted>)")
    }
}

#[derive(Default, Serialize, Deserialize)]
struct CredentialBundle {
    entries: BTreeMap<String, String>,
}

impl Drop for CredentialBundle {
    fn drop(&mut self) {
        for value in self.entries.values_mut() {
            value.zeroize();
        }
    }
}

/// Platform-agnostic encrypted credential store backed by an injected
/// [`KeyStore`] holding only a single 32-byte root secret.
pub struct LazyCredentialStore {
    file_path: PathBuf,
    aad_binding: String,
    key_store: Arc<dyn KeyStore>,
    io_lock: Mutex<()>,
}

impl fmt::Debug for LazyCredentialStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LazyCredentialStore")
            .field("file_path", &self.file_path)
            .finish_non_exhaustive()
    }
}

impl LazyCredentialStore {
    /// Create a lazy credential store without touching `key_store` or disk.
    pub fn new(
        file_path: PathBuf,
        aad_binding: impl Into<String>,
        key_store: Arc<dyn KeyStore>,
    ) -> Self {
        Self {
            file_path,
            aad_binding: aad_binding.into(),
            key_store,
            io_lock: Mutex::new(()),
        }
    }

    pub fn file_path(&self) -> &Path {
        &self.file_path
    }

    /// Read a secret by `(service, account)`. Short-circuits with zero
    /// `KeyStore` calls when the encrypted file does not exist yet.
    pub fn get(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<SecretString>, CoreError> {
        let key = composite_key(service, account)?;
        let _guard =
            self.io_lock.lock().map_err(|_| CoreError::LockPoisoned)?;
        if !self.file_path.exists() {
            return Ok(None);
        }
        let subkey = self.derive_subkey()?;
        let bundle = self.load_bundle_with_key(&subkey)?;
        Ok(bundle.entries.get(&key).cloned().map(SecretString::new))
    }

    /// Encrypt and persist a secret under `(service, account)`.
    ///
    /// Serialized by an internal mutex and derives the subkey once per
    /// read-modify-write cycle.
    pub fn set(
        &self,
        service: &str,
        account: &str,
        secret: &SecretString,
    ) -> Result<(), CoreError> {
        let key = composite_key(service, account)?;
        let _guard =
            self.io_lock.lock().map_err(|_| CoreError::LockPoisoned)?;
        let subkey = self.derive_subkey()?;
        let mut bundle = if self.file_path.exists() {
            self.load_bundle_with_key(&subkey)?
        } else {
            CredentialBundle::default()
        };
        if let Some(mut previous) =
            bundle.entries.insert(key, secret.expose().to_owned())
        {
            previous.zeroize();
        }
        self.save_bundle_with_key(&bundle, &subkey)
    }

    /// Remove a secret. Short-circuits with zero `KeyStore` calls when the
    /// encrypted file does not exist yet.
    pub fn delete(
        &self,
        service: &str,
        account: &str,
    ) -> Result<bool, CoreError> {
        let key = composite_key(service, account)?;
        let _guard =
            self.io_lock.lock().map_err(|_| CoreError::LockPoisoned)?;
        if !self.file_path.exists() {
            return Ok(false);
        }
        let subkey = self.derive_subkey()?;
        let mut bundle = self.load_bundle_with_key(&subkey)?;
        let removed = if let Some(mut previous) = bundle.entries.remove(&key) {
            previous.zeroize();
            true
        } else {
            false
        };
        if removed {
            self.save_bundle_with_key(&bundle, &subkey)?;
        }
        Ok(removed)
    }

    /// Return whether `(service, account)` exists without returning plaintext.
    ///
    /// Short-circuits with zero `KeyStore` calls when the encrypted file does
    /// not exist yet.
    pub fn contains(
        &self,
        service: &str,
        account: &str,
    ) -> Result<bool, CoreError> {
        let key = composite_key(service, account)?;
        let _guard =
            self.io_lock.lock().map_err(|_| CoreError::LockPoisoned)?;
        if !self.file_path.exists() {
            return Ok(false);
        }
        let subkey = self.derive_subkey()?;
        let bundle = self.load_bundle_with_key(&subkey)?;
        Ok(bundle.entries.contains_key(&key))
    }

    /// Return the set of configured `(service, account)` pairs without exposing
    /// any plaintext secret values.
    ///
    /// Short-circuits with zero `KeyStore` calls when the encrypted file does
    /// not exist yet.
    pub fn list_configured_keys(
        &self,
    ) -> Result<BTreeSet<(String, String)>, CoreError> {
        let _guard =
            self.io_lock.lock().map_err(|_| CoreError::LockPoisoned)?;
        if !self.file_path.exists() {
            return Ok(BTreeSet::new());
        }
        let subkey = self.derive_subkey()?;
        let bundle = self.load_bundle_with_key(&subkey)?;
        let mut keys = BTreeSet::new();
        for composite in bundle.entries.keys() {
            if let Some((service, account)) = composite.split_once('\0') {
                keys.insert((service.to_owned(), account.to_owned()));
            }
        }
        Ok(keys)
    }

    /// Return masked previews for configured `(service, account)` pairs
    /// without exposing plaintext secret values.
    ///
    /// Short-circuits with zero `KeyStore` calls when the encrypted file does
    /// not exist yet.
    pub fn list_configured_previews(
        &self,
    ) -> Result<BTreeMap<(String, String), String>, CoreError> {
        let _guard =
            self.io_lock.lock().map_err(|_| CoreError::LockPoisoned)?;
        if !self.file_path.exists() {
            return Ok(BTreeMap::new());
        }
        let subkey = self.derive_subkey()?;
        let bundle = self.load_bundle_with_key(&subkey)?;
        let mut previews = BTreeMap::new();
        for (composite, secret) in &bundle.entries {
            if let Some((service, account)) = composite.split_once('\0') {
                previews.insert(
                    (service.to_owned(), account.to_owned()),
                    mask_secret_preview(secret),
                );
            }
        }
        Ok(previews)
    }

    fn derive_subkey(&self) -> Result<Zeroizing<[u8; 32]>, CoreError> {
        let root = self.key_store.get_or_create_root_secret()?;
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(root.as_ref())
            .map_err(|err| CoreError::Credential(format!("kdf init: {err}")))?;
        mac.update(KDF_INFO);
        let bytes = mac.finalize().into_bytes();
        let mut subkey = Zeroizing::new([0_u8; 32]);
        subkey.copy_from_slice(&bytes);
        Ok(subkey)
    }

    fn load_bundle_with_key(
        &self,
        subkey: &[u8; 32],
    ) -> Result<CredentialBundle, CoreError> {
        let raw = fs::read(&self.file_path)?;
        let Some((header, msg)) = raw.split_at_checked(HEADER_LEN) else {
            return Err(CoreError::Credential(
                "invalid credential bundle header".to_owned(),
            ));
        };
        let Some((magic, rest)) = header.split_at_checked(4) else {
            return Err(CoreError::Credential(
                "invalid credential bundle header".to_owned(),
            ));
        };
        let Some((&version, nonce_bytes)) = rest.split_first() else {
            return Err(CoreError::Credential(
                "invalid credential bundle header".to_owned(),
            ));
        };
        if msg.is_empty() || magic != MAGIC {
            return Err(CoreError::Credential(
                "invalid credential bundle header".to_owned(),
            ));
        }
        if version != FORMAT_VERSION {
            return Err(CoreError::Credential(format!(
                "unsupported credential bundle version {version}"
            )));
        }

        let cipher = Aes256Gcm::new_from_slice(subkey).map_err(|e| {
            CoreError::Credential(format!("cipher init failed: {e}"))
        })?;
        let nonce = Nonce::from_slice(nonce_bytes);
        let plaintext = Zeroizing::new(
            cipher
                .decrypt(
                    nonce,
                    Payload {
                        msg,
                        aad: self.aad_binding.as_bytes(),
                    },
                )
                .map_err(|_| {
                    CoreError::Credential(
                        "credential decryption failed (wrong key, user AAD, or tampered file)"
                            .to_owned(),
                    )
                })?,
        );

        serde_json::from_slice(&plaintext).map_err(CoreError::from)
    }

    fn save_bundle_with_key(
        &self,
        bundle: &CredentialBundle,
        subkey: &[u8; 32],
    ) -> Result<(), CoreError> {
        if let Some(parent) = self.file_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }

        let cipher = Aes256Gcm::new_from_slice(subkey).map_err(|e| {
            CoreError::Credential(format!("cipher init failed: {e}"))
        })?;
        let mut nonce_bytes = [0_u8; NONCE_LEN];
        OsRng.fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::from_slice(&nonce_bytes);

        let plaintext = Zeroizing::new(serde_json::to_vec(bundle)?);
        let ciphertext = cipher
            .encrypt(
                nonce,
                Payload {
                    msg: plaintext.as_ref(),
                    aad: self.aad_binding.as_bytes(),
                },
            )
            .map_err(|_| {
                CoreError::Credential("credential encryption failed".to_owned())
            })?;

        let mut output = Vec::with_capacity(HEADER_LEN + ciphertext.len());
        output.extend_from_slice(MAGIC);
        output.push(FORMAT_VERSION);
        output.extend_from_slice(&nonce_bytes);
        output.extend_from_slice(&ciphertext);

        write_atomic_private(&self.file_path, &output)?;
        Ok(())
    }
}

fn composite_key(service: &str, account: &str) -> Result<String, CoreError> {
    if service.contains('\0') || account.contains('\0') {
        return Err(CoreError::InvalidInput(
            "credential service and account must not contain NUL bytes"
                .to_owned(),
        ));
    }
    Ok(format!("{service}\0{account}"))
}

/// Atomically write `bytes` to `path` via a sibling `0600` (on Unix) temporary
/// file, `fsync`, and atomic rename/swap.
pub fn write_atomic_private(
    path: &Path,
    bytes: &[u8],
) -> Result<(), std::io::Error> {
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let base_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("private");
    let pid = std::process::id();
    let tmp_path = path.with_file_name(format!(".{base_name}.tmp.{pid}.{seq}"));

    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }

    let write_res = (|| -> Result<(), std::io::Error> {
        let mut file = options.open(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = replace_file(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

#[cfg(unix)]
fn replace_file(src: &Path, dst: &Path) -> Result<(), std::io::Error> {
    fs::rename(src, dst)
}

#[cfg(not(unix))]
fn replace_file(src: &Path, dst: &Path) -> Result<(), std::io::Error> {
    // On Windows `fs::rename` fails when `dst` already exists. Swap through a
    // sibling backup path so a failed rename restores the previous file.
    if !dst.exists() {
        return fs::rename(src, dst);
    }
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let base_name = dst
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("private");
    let backup = dst.with_file_name(format!(
        ".{base_name}.bak.{}.{seq}",
        std::process::id()
    ));
    fs::rename(dst, &backup)?;
    match fs::rename(src, dst) {
        Ok(()) => {
            let _ = fs::remove_file(&backup);
            Ok(())
        }
        Err(err) => {
            let _ = fs::rename(&backup, dst);
            Err(err)
        }
    }
}
