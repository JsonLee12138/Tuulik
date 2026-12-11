//! Account lifecycle, connection verification, re-authorization, and `OAuth2`
//! PKCE loopback login DTO contracts.
//!
//! All secret-bearing fields enforce `zeroize` cleanup on drop and redact
//! secret material from [`fmt::Debug`].

use std::fmt;

use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::domain::AuthMode;

/// Request payload for `test_account_connection`.
///
/// Plaintext `secret` is zeroized on drop and strictly redacted in
/// [`fmt::Debug`].
#[derive(
    Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop,
)]
#[serde(rename_all = "camelCase")]
pub struct TestAccountConnectionRequest {
    #[zeroize(skip)]
    pub email: String,
    #[serde(default)]
    #[zeroize(skip)]
    pub provider_id: Option<String>,
    #[zeroize(skip)]
    pub auth_mode: AuthMode,
    #[serde(default)]
    #[zeroize(skip)]
    pub imap_host: Option<String>,
    #[serde(default)]
    #[zeroize(skip)]
    pub imap_port: Option<u16>,
    #[serde(default)]
    #[zeroize(skip)]
    pub smtp_host: Option<String>,
    #[serde(default)]
    #[zeroize(skip)]
    pub smtp_port: Option<u16>,
    pub secret: String,
}

impl fmt::Debug for TestAccountConnectionRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestAccountConnectionRequest")
            .field("email", &self.email)
            .field("provider_id", &self.provider_id)
            .field("auth_mode", &self.auth_mode)
            .field("imap_host", &self.imap_host)
            .field("imap_port", &self.imap_port)
            .field("smtp_host", &self.smtp_host)
            .field("smtp_port", &self.smtp_port)
            .field("secret", &"[REDACTED]")
            .finish()
    }
}

/// Response payload for `test_account_connection`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestAccountConnectionResponseDto {
    pub ok: bool,
    pub imap_latency_ms: Option<u64>,
    pub detected_capabilities: Vec<String>,
    pub message: String,
}

/// Outcome status returned by `start_oauth_login`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OAuthLoginStatus {
    Authorized,
    ClientIdRequired,
    Cancelled,
    Failed,
}

/// Request payload for `start_oauth_login`.
///
/// Optional `client_secret_override` is zeroized on drop and redacted in
/// [`fmt::Debug`].
#[derive(
    Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop,
)]
#[serde(rename_all = "camelCase")]
pub struct StartOAuthLoginRequest {
    #[serde(default)]
    #[zeroize(skip)]
    pub provider_id: String,
    #[serde(default)]
    #[zeroize(skip)]
    pub account_id: Option<String>,
    #[serde(default)]
    #[zeroize(skip)]
    pub email_hint: Option<String>,
    #[serde(default)]
    #[zeroize(skip)]
    pub client_id_override: Option<String>,
    #[serde(default)]
    pub client_secret_override: Option<String>,
    #[serde(default)]
    #[zeroize(skip)]
    pub session_id: Option<String>,
    #[serde(default)]
    #[zeroize(skip)]
    pub open_browser: Option<bool>,
}

impl fmt::Debug for StartOAuthLoginRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StartOAuthLoginRequest")
            .field("provider_id", &self.provider_id)
            .field("account_id", &self.account_id)
            .field("email_hint", &self.email_hint)
            .field("client_id_override", &self.client_id_override)
            .field(
                "client_secret_override",
                &self.client_secret_override.as_ref().map(|_| "[REDACTED]"),
            )
            .field("session_id", &self.session_id)
            .field("open_browser", &self.open_browser)
            .finish()
    }
}

/// Request payload for `cancel_oauth_login`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelOAuthLoginRequest {
    pub session_id: String,
}

/// Response payload for `cancel_oauth_login`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelOAuthLoginResponseDto {
    pub cancelled: bool,
}

/// Response payload for `start_oauth_login`.
///
/// `token_payload_json` is zeroized on drop and strictly redacted in
/// [`fmt::Debug`].
#[derive(
    Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop,
)]
#[serde(rename_all = "camelCase")]
pub struct StartOAuthLoginResponseDto {
    #[zeroize(skip)]
    pub status: OAuthLoginStatus,
    #[zeroize(skip)]
    pub email: Option<String>,
    #[zeroize(skip)]
    pub access_token_expires_at: Option<String>,
    pub token_payload_json: Option<String>,
    #[zeroize(skip)]
    pub message: String,
}

impl fmt::Debug for StartOAuthLoginResponseDto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StartOAuthLoginResponseDto")
            .field("status", &self.status)
            .field("email", &self.email)
            .field("access_token_expires_at", &self.access_token_expires_at)
            .field(
                "token_payload_json",
                &self.token_payload_json.as_ref().map(|_| "[REDACTED]"),
            )
            .field("message", &self.message)
            .finish()
    }
}

/// Request payload for `delete_account`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteAccountRequest {
    pub account_id: String,
}

/// Response payload for `delete_account`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteAccountResponseDto {
    pub deleted: bool,
}

/// Request payload for `reauthorize_account`: replaces encrypted credential
/// secret (and optional server overrides) while resetting `AuthExpired` state.
#[derive(
    Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop,
)]
#[serde(rename_all = "camelCase")]
pub struct ReauthorizeAccountRequest {
    #[zeroize(skip)]
    pub account_id: String,
    #[serde(default)]
    #[zeroize(skip)]
    pub auth_mode: Option<AuthMode>,
    pub secret: String,
    #[serde(default)]
    #[zeroize(skip)]
    pub imap_host: Option<String>,
    #[serde(default)]
    #[zeroize(skip)]
    pub imap_port: Option<u16>,
    #[serde(default)]
    #[zeroize(skip)]
    pub smtp_host: Option<String>,
    #[serde(default)]
    #[zeroize(skip)]
    pub smtp_port: Option<u16>,
}

impl fmt::Debug for ReauthorizeAccountRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReauthorizeAccountRequest")
            .field("account_id", &self.account_id)
            .field("auth_mode", &self.auth_mode)
            .field("secret", &"[REDACTED]")
            .field("imap_host", &self.imap_host)
            .field("imap_port", &self.imap_port)
            .field("smtp_host", &self.smtp_host)
            .field("smtp_port", &self.smtp_port)
            .finish()
    }
}

/// Request payload for `update_account`: edits display name, auth mode,
/// server endpoints, and optionally rotates encrypted credential secret.
#[derive(
    Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop,
)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAccountRequest {
    #[zeroize(skip)]
    pub account_id: String,
    #[serde(default)]
    #[zeroize(skip)]
    pub display_name: Option<String>,
    #[serde(default)]
    #[zeroize(skip)]
    pub auth_mode: Option<AuthMode>,
    #[serde(default)]
    pub secret: Option<String>,
    #[serde(default)]
    #[zeroize(skip)]
    pub imap_host: Option<String>,
    #[serde(default)]
    #[zeroize(skip)]
    pub imap_port: Option<u16>,
    #[serde(default)]
    #[zeroize(skip)]
    pub smtp_host: Option<String>,
    #[serde(default)]
    #[zeroize(skip)]
    pub smtp_port: Option<u16>,
}

impl fmt::Debug for UpdateAccountRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UpdateAccountRequest")
            .field("account_id", &self.account_id)
            .field("display_name", &self.display_name)
            .field("auth_mode", &self.auth_mode)
            .field("secret", &self.secret.as_ref().map(|_| "[REDACTED]"))
            .field("imap_host", &self.imap_host)
            .field("imap_port", &self.imap_port)
            .field("smtp_host", &self.smtp_host)
            .field("smtp_port", &self.smtp_port)
            .finish()
    }
}
