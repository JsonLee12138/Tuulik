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

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use hmac::{Hmac, Mac};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::adapters::KeyStore;
use crate::error::CoreError;

/// Default filename for the encrypted credential bundle.
pub const CREDENTIALS_FILE_NAME: &str = "device-credentials.enc";

/// Service namespace for mail account secrets (`OAuth2` tokens, app passwords).
pub const MAIL_CREDENTIAL_SERVICE: &str = "tuulik.mail";

/// Service namespace for AI provider API keys.
pub const AI_CREDENTIAL_SERVICE: &str = "tuulik.ai";

const MAGIC: &[u8; 4] = b"TLDC";
const FORMAT_VERSION: u8 = 1;
const NONCE_LEN: usize = 12;
const HEADER_LEN: usize = 4 + 1 + NONCE_LEN;
const KDF_INFO: &[u8] = b"tuulik:device-credentials:v1";

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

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

/// Platform-agnostic encrypted credential store backed by an injected
/// [`KeyStore`] holding only a single 32-byte root secret.
pub struct LazyCredentialStore {
    file_path: PathBuf,
    aad_binding: String,
    key_store: Arc<dyn KeyStore>,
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
        if !self.file_path.exists() {
            return Ok(None);
        }
        let bundle = self.load_bundle()?;
        let key = composite_key(service, account);
        Ok(bundle.entries.get(&key).cloned().map(SecretString::new))
    }

    /// Encrypt and persist a secret under `(service, account)`.
    pub fn set(
        &self,
        service: &str,
        account: &str,
        secret: &SecretString,
    ) -> Result<(), CoreError> {
        let mut bundle = if self.file_path.exists() {
            self.load_bundle()?
        } else {
            CredentialBundle::default()
        };
        bundle.entries.insert(
            composite_key(service, account),
            secret.expose().to_owned(),
        );
        self.save_bundle(&bundle)
    }

    /// Remove a secret. Short-circuits with zero `KeyStore` calls when the
    /// encrypted file does not exist yet.
    pub fn delete(
        &self,
        service: &str,
        account: &str,
    ) -> Result<bool, CoreError> {
        if !self.file_path.exists() {
            return Ok(false);
        }
        let mut bundle = self.load_bundle()?;
        let removed = bundle
            .entries
            .remove(&composite_key(service, account))
            .is_some();
        if removed {
            self.save_bundle(&bundle)?;
        }
        Ok(removed)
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

    fn load_bundle(&self) -> Result<CredentialBundle, CoreError> {
        let raw = fs::read(&self.file_path)?;
        if raw.len() <= HEADER_LEN || &raw[..4] != MAGIC {
            return Err(CoreError::Credential(
                "invalid credential bundle header".to_owned(),
            ));
        }
        if raw[4] != FORMAT_VERSION {
            return Err(CoreError::Credential(format!(
                "unsupported credential bundle version {}",
                raw[4]
            )));
        }

        let subkey = self.derive_subkey()?;
        let cipher =
            Aes256Gcm::new_from_slice(subkey.as_ref()).map_err(|e| {
                CoreError::Credential(format!("cipher init failed: {e}"))
            })?;
        let nonce = Nonce::from_slice(&raw[5..HEADER_LEN]);
        let plaintext = Zeroizing::new(
            cipher
                .decrypt(
                    nonce,
                    Payload {
                        msg: &raw[HEADER_LEN..],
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

    fn save_bundle(&self, bundle: &CredentialBundle) -> Result<(), CoreError> {
        if let Some(parent) = self.file_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }

        let subkey = self.derive_subkey()?;
        let cipher =
            Aes256Gcm::new_from_slice(subkey.as_ref()).map_err(|e| {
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

        write_atomic_private(&self.file_path, &output)
    }
}

fn composite_key(service: &str, account: &str) -> String {
    format!("{service}\0{account}")
}

fn write_atomic_private(path: &Path, bytes: &[u8]) -> Result<(), CoreError> {
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        ".{}.tmp.{}.{seq}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("credentials"),
        std::process::id(),
    );
    let tmp_path = path.with_file_name(tmp_name);

    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }

    let mut file = options.open(&tmp_path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);

    fs::rename(&tmp_path, path)?;
    Ok(())
}
