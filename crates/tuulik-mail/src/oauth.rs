//! `OAuth2` PKCE (`S256`), `XOAUTH2` SASL formatting, and single-flight silent
//! token refresh for Gmail, Outlook/Microsoft 365, and custom `OAuth2`
//! providers.
//!
//! Security invariants:
//! - PKCE `code_verifier`, access tokens, refresh tokens, and `XOAUTH2` SASL
//!   payloads are redacted in [`fmt::Debug`] and zeroized on drop.
//! - Concurrent token refreshes for the same `account_id` coalesce into a
//!   single upstream HTTP request via a per-account single-flight channel.
//! - Terminal refresh failures (`invalid_grant`, `unauthorized_client`, HTTP
//!   401/403) mark the account `SyncStatus::AuthExpired` and fail fast without
//!   ever entering a retry loop.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{Mutex, mpsc, watch};
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep_until, timeout, timeout_at};
use tokio_rustls::TlsConnector;
use tuulik_core::{
    LazyCredentialStore, MAIL_CREDENTIAL_SERVICE, SecretString, SyncStatus,
};
use url::Url;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::error::MailError;
use crate::net::{NetworkStage, format_net_error, oauth_https_tls_connector};
#[cfg(test)]
use crate::net::{ProxyConfig, ProxyTargetKind, resolve_proxy};
#[cfg(test)]
pub(crate) use crate::net::{
    establish_http_connect_tunnel, format_host_port, format_https_host_header,
    should_bypass_proxy,
};

/// Default refresh safety window: refresh access tokens 5 minutes before
/// expiry.
pub const DEFAULT_REFRESH_MARGIN_SECS: i64 = 300;

/// Maximum allowed `OAuth2` token response body size (`256 KiB`).
const MAX_OAUTH_RESPONSE_BYTES: usize = 256 * 1024;

/// Maximum number of `1xx` informational HTTP responses skipped before final
/// response headers.
const MAX_INFORMATIONAL_RESPONSES: usize = 4;

/// Default network timeout for `OAuth2` token endpoint requests.
const OAUTH_HTTP_TIMEOUT: Duration = Duration::from_secs(15);

/// Built-in or BYO `OAuth2` endpoint configuration.
///
/// Optional `client_secret` is zeroized on drop and redacted in [`fmt::Debug`].
#[derive(
    Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop,
)]
#[serde(rename_all = "camelCase")]
pub struct OAuthProviderConfig {
    #[zeroize(skip)]
    pub provider_id: String,
    #[zeroize(skip)]
    pub client_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    #[zeroize(skip)]
    pub auth_url: String,
    #[zeroize(skip)]
    pub token_url: String,
    #[zeroize(skip)]
    pub redirect_uri: String,
    #[zeroize(skip)]
    pub scopes: Vec<String>,
}

impl fmt::Debug for OAuthProviderConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OAuthProviderConfig")
            .field("provider_id", &self.provider_id)
            .field("client_id", &self.client_id)
            .field(
                "client_secret",
                &self.client_secret.as_ref().map(|_| "[REDACTED]"),
            )
            .field("auth_url", &self.auth_url)
            .field("token_url", &self.token_url)
            .field("redirect_uri", &self.redirect_uri)
            .field("scopes", &self.scopes)
            .finish()
    }
}

impl OAuthProviderConfig {
    /// Gmail / Google Workspace `OAuth2` PKCE configuration (BYO Client ID).
    pub fn gmail(
        client_id: impl Into<String>,
        redirect_uri: impl Into<String>,
    ) -> Self {
        Self {
            provider_id: "gmail".to_owned(),
            client_id: client_id.into(),
            client_secret: None,
            auth_url: "https://accounts.google.com/o/oauth2/v2/auth".to_owned(),
            token_url: "https://oauth2.googleapis.com/token".to_owned(),
            redirect_uri: redirect_uri.into(),
            scopes: vec![
                "https://mail.google.com/".to_owned(),
                "openid".to_owned(),
                "email".to_owned(),
            ],
        }
    }

    /// Outlook / Microsoft 365 `OAuth2` PKCE configuration (BYO Client ID).
    pub fn outlook(
        client_id: impl Into<String>,
        redirect_uri: impl Into<String>,
    ) -> Self {
        Self {
            provider_id: "outlook".to_owned(),
            client_id: client_id.into(),
            client_secret: None,
            auth_url:
                "https://login.microsoftonline.com/common/oauth2/v2.0/authorize"
                    .to_owned(),
            token_url:
                "https://login.microsoftonline.com/common/oauth2/v2.0/token"
                    .to_owned(),
            redirect_uri: redirect_uri.into(),
            scopes: vec![
                "https://outlook.office.com/IMAP.AccessAsUser.All".to_owned(),
                "https://outlook.office.com/SMTP.Send".to_owned(),
                "offline_access".to_owned(),
                "openid".to_owned(),
                "email".to_owned(),
            ],
        }
    }

    /// Yahoo Mail `OAuth2` PKCE configuration (BYO Client ID).
    pub fn yahoo(
        client_id: impl Into<String>,
        redirect_uri: impl Into<String>,
    ) -> Self {
        Self {
            provider_id: "yahoo".to_owned(),
            client_id: client_id.into(),
            client_secret: None,
            auth_url: "https://api.login.yahoo.com/oauth2/request_auth"
                .to_owned(),
            token_url: "https://api.login.yahoo.com/oauth2/get_token"
                .to_owned(),
            redirect_uri: redirect_uri.into(),
            scopes: vec![
                "mail-w".to_owned(),
                "openid".to_owned(),
                "email".to_owned(),
            ],
        }
    }

    /// Feishu Mail `OAuth2` PKCE configuration (BYO Client ID).
    pub fn feishu(
        client_id: impl Into<String>,
        redirect_uri: impl Into<String>,
    ) -> Self {
        Self {
            provider_id: "feishu".to_owned(),
            client_id: client_id.into(),
            client_secret: None,
            auth_url:
                "https://accounts.feishu.cn/open-apis/authen/v1/authorize"
                    .to_owned(),
            token_url: "https://open.feishu.cn/open-apis/authen/v2/oauth/token"
                .to_owned(),
            redirect_uri: redirect_uri.into(),
            scopes: vec![
                "offline_access".to_owned(),
                "mail:user_mailbox.message:readonly".to_owned(),
            ],
        }
    }

    /// Lark Mail `OAuth2` PKCE configuration (BYO Client ID).
    pub fn lark(
        client_id: impl Into<String>,
        redirect_uri: impl Into<String>,
    ) -> Self {
        Self {
            provider_id: "lark".to_owned(),
            client_id: client_id.into(),
            client_secret: None,
            auth_url:
                "https://accounts.larksuite.com/open-apis/authen/v1/authorize"
                    .to_owned(),
            token_url:
                "https://open.larksuite.com/open-apis/authen/v2/oauth/token"
                    .to_owned(),
            redirect_uri: redirect_uri.into(),
            scopes: vec![
                "offline_access".to_owned(),
                "mail:user_mailbox.message:readonly".to_owned(),
            ],
        }
    }

    /// Attach an optional `client_secret` (trimmed; empty values clear it).
    #[must_use]
    pub fn with_client_secret(mut self, secret: Option<String>) -> Self {
        self.client_secret = secret
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        self
    }

    /// Build a provider `OAuth2` config for any built-in `OAuth2`-capable
    /// provider (`gmail`, `outlook`, `yahoo`, `feishu`, `lark`).
    pub fn for_provider(
        provider_id: &str,
        client_id: impl Into<String>,
        client_secret: Option<String>,
        redirect_uri: impl Into<String>,
    ) -> Option<Self> {
        let base = match provider_id.trim() {
            "gmail" => Self::gmail(client_id, redirect_uri),
            "outlook" => Self::outlook(client_id, redirect_uri),
            "yahoo" => Self::yahoo(client_id, redirect_uri),
            "feishu" => Self::feishu(client_id, redirect_uri),
            "lark" => Self::lark(client_id, redirect_uri),
            _ => return None,
        };
        Some(base.with_client_secret(client_secret))
    }
}

/// Generated RFC 7636 PKCE (`S256`) session with CSRF `state`.
///
/// `code_verifier` is zeroized on drop and strictly redacted in [`fmt::Debug`].
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct PkceSession {
    code_verifier: String,
    #[zeroize(skip)]
    code_challenge: String,
    #[zeroize(skip)]
    state: String,
}

impl fmt::Debug for PkceSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PkceSession")
            .field("code_verifier", &"[REDACTED]")
            .field("code_challenge", &self.code_challenge)
            .field("state", &self.state)
            .finish()
    }
}

impl PkceSession {
    /// Generate a fresh cryptographically random `S256` PKCE verifier,
    /// challenge, and CSRF state token.
    pub fn generate() -> Self {
        let mut verifier_bytes = Zeroizing::new([0_u8; 32]);
        OsRng.fill_bytes(verifier_bytes.as_mut());
        let code_verifier = URL_SAFE_NO_PAD.encode(verifier_bytes.as_ref());

        let mut state_bytes = [0_u8; 24];
        OsRng.fill_bytes(&mut state_bytes);
        let state = URL_SAFE_NO_PAD.encode(state_bytes);

        let code_challenge = compute_s256_challenge(&code_verifier);
        Self {
            code_verifier,
            code_challenge,
            state,
        }
    }

    /// Construct a deterministic [`PkceSession`] from explicit verifier and
    /// state strings (validates RFC 7636 verifier length `43..=128`).
    pub fn from_parts(
        code_verifier: impl Into<String>,
        state: impl Into<String>,
    ) -> Result<Self, MailError> {
        let code_verifier = code_verifier.into();
        let state = state.into();
        if !(43..=128).contains(&code_verifier.len())
            || !code_verifier.bytes().all(is_pkce_unreserved)
        {
            return Err(MailError::OAuth(
                "invalid PKCE code_verifier format".to_owned(),
            ));
        }
        if state.trim().is_empty() {
            return Err(MailError::OAuth(
                "OAuth2 state must not be empty".to_owned(),
            ));
        }
        let code_challenge = compute_s256_challenge(&code_verifier);
        Ok(Self {
            code_verifier,
            code_challenge,
            state,
        })
    }

    pub fn code_verifier(&self) -> &str {
        &self.code_verifier
    }

    pub fn code_challenge(&self) -> &str {
        &self.code_challenge
    }

    pub fn state(&self) -> &str {
        &self.state
    }
}

const fn is_pkce_unreserved(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~')
}

/// Compute RFC 7636 `S256` `code_challenge = BASE64URL(SHA256(verifier))`.
pub fn compute_s256_challenge(code_verifier: &str) -> String {
    let digest = Sha256::digest(code_verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

/// Verify that the callback `state` matches the expected CSRF token in
/// constant time.
pub fn verify_oauth_state(
    expected: &str,
    received: &str,
) -> Result<(), MailError> {
    if expected.is_empty()
        || !constant_time_eq(expected.as_bytes(), received.as_bytes())
    {
        return Err(MailError::OAuth("OAuth2 CSRF state mismatch".to_owned()));
    }
    Ok(())
}

/// Build an RFC 6749 + RFC 7636 authorization URL with `S256` PKCE parameters.
pub fn build_authorization_url(
    config: &OAuthProviderConfig,
    pkce: &PkceSession,
    login_hint: Option<&str>,
) -> Result<String, MailError> {
    if config.client_id.trim().is_empty() {
        return Err(MailError::OAuth(
            "OAuth2 client_id must not be empty".to_owned(),
        ));
    }
    let mut url = Url::parse(&config.auth_url)
        .map_err(|err| MailError::OAuth(format!("invalid auth_url: {err}")))?;
    if url.scheme() != "https" {
        return Err(MailError::OAuth(
            "OAuth2 auth_url must use https".to_owned(),
        ));
    }
    let scope_joined = config.scopes.join(" ");
    {
        let mut pairs = url.query_pairs_mut();
        pairs
            .append_pair("client_id", config.client_id.trim())
            .append_pair("redirect_uri", config.redirect_uri.trim())
            .append_pair("response_type", "code")
            .append_pair("scope", &scope_joined)
            .append_pair("state", pkce.state())
            .append_pair("code_challenge", pkce.code_challenge())
            .append_pair("code_challenge_method", "S256");

        if config.provider_id == "gmail" {
            pairs
                .append_pair("access_type", "offline")
                .append_pair("prompt", "consent");
        }
        if let Some(hint) = login_hint
            && !hint.trim().is_empty()
        {
            pairs.append_pair("login_hint", hint.trim());
        }
    }
    Ok(url.into())
}

/// Format the Base64-encoded `XOAUTH2` SASL initial client response:
/// `BASE64("user=<email>\x01auth=Bearer <token>\x01\x01")`.
pub fn build_xoauth2_sasl_response(
    email: &str,
    access_token: &str,
) -> Result<Zeroizing<String>, MailError> {
    let email = email.trim();
    if email.is_empty()
        || !email.contains('@')
        || email
            .bytes()
            .any(|b| matches!(b, 0x00 | 0x01 | b'\r' | b'\n'))
    {
        return Err(MailError::InvalidEmail(email.to_owned()));
    }
    if access_token.is_empty()
        || access_token
            .bytes()
            .any(|b| matches!(b, 0x00 | 0x01 | b'\r' | b'\n'))
    {
        return Err(MailError::OAuth(
            "invalid characters in OAuth2 access token".to_owned(),
        ));
    }

    let raw = Zeroizing::new(format!(
        "user={email}\x01auth=Bearer {access_token}\x01\x01"
    ));
    Ok(Zeroizing::new(STANDARD.encode(raw.as_bytes())))
}

/// Persisted `OAuth2` token bundle stored encrypted inside
/// [`LazyCredentialStore`].
#[derive(
    Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop,
)]
#[serde(rename_all = "camelCase")]
pub struct OAuthTokenSet {
    pub access_token: String,
    pub refresh_token: Option<String>,
    #[zeroize(skip)]
    pub expires_at_epoch: i64,
    #[zeroize(skip)]
    pub token_type: String,
    #[zeroize(skip)]
    pub scope: Option<String>,
}

impl fmt::Debug for OAuthTokenSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OAuthTokenSet")
            .field("access_token", &"[REDACTED]")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("expires_at_epoch", &self.expires_at_epoch)
            .field("token_type", &self.token_type)
            .field("scope", &self.scope)
            .finish()
    }
}

impl OAuthTokenSet {
    /// Return `true` when the access token is expired or within `margin_secs`
    /// of expiring.
    pub const fn is_expiring_soon(
        &self,
        now_epoch: i64,
        margin_secs: i64,
    ) -> bool {
        now_epoch.saturating_add(margin_secs) >= self.expires_at_epoch
    }
}

/// Persisted `OAuth2` payload stored in [`LazyCredentialStore`].
///
/// Fully backwards-compatible with plain [`OAuthTokenSet`] JSON while allowing
/// optional client metadata (`clientId`, `tokenUrl`, `redirectUri`,
/// `providerId`) to ride alongside tokens for headless single-flight refresh.
#[derive(
    Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop,
)]
#[serde(rename_all = "camelCase")]
pub struct StoredOAuthBundle {
    #[serde(flatten)]
    pub tokens: OAuthTokenSet,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[zeroize(skip)]
    pub client_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[zeroize(skip)]
    pub token_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[zeroize(skip)]
    pub redirect_uri: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[zeroize(skip)]
    pub provider_id: Option<String>,
}

impl fmt::Debug for StoredOAuthBundle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredOAuthBundle")
            .field("tokens", &self.tokens)
            .field("client_id", &self.client_id)
            .field(
                "client_secret",
                &self.client_secret.as_ref().map(|_| "[REDACTED]"),
            )
            .field("token_url", &self.token_url)
            .field("redirect_uri", &self.redirect_uri)
            .field("provider_id", &self.provider_id)
            .finish()
    }
}

impl StoredOAuthBundle {
    /// Resolve an [`OAuthProviderConfig`] when client metadata (`client_id`
    /// plus either a known provider or explicit `token_url`) is present.
    pub fn resolve_provider_config(
        &self,
        fallback_provider_id: &str,
    ) -> Option<OAuthProviderConfig> {
        let client_id = self
            .client_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())?;
        let provider_id = self
            .provider_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback_provider_id);
        let redirect_uri = self
            .redirect_uri
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("http://127.0.0.1/callback");
        let client_secret = self
            .client_secret
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        if let Some(token_url) = self
            .token_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let mut base = OAuthProviderConfig::for_provider(
                provider_id,
                client_id,
                client_secret.clone(),
                redirect_uri,
            )
            .unwrap_or_else(|| OAuthProviderConfig {
                provider_id: provider_id.to_owned(),
                client_id: client_id.to_owned(),
                client_secret,
                auth_url: token_url.to_owned(),
                token_url: token_url.to_owned(),
                redirect_uri: redirect_uri.to_owned(),
                scopes: Vec::new(),
            });
            token_url.clone_into(&mut base.token_url);
            return Some(base);
        }

        OAuthProviderConfig::for_provider(
            provider_id,
            client_id,
            client_secret,
            redirect_uri,
        )
    }
}

/// Raw HTTP response returned by an [`OAuthHttpClient`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OAuthHttpResponse {
    pub status: u16,
    pub body: String,
}

/// Boxed future alias for async `OAuth2` HTTP transport.
pub type BoxOAuthFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, MailError>> + Send + 'a>>;

/// Minimal async HTTP form POST abstraction for `OAuth2` token exchange and
/// refresh (allows deterministic mocking in tests).
pub trait OAuthHttpClient: Send + Sync {
    fn post_form<'a>(
        &'a self,
        url: &'a str,
        form_fields: &'a [(String, String)],
    ) -> BoxOAuthFuture<'a, OAuthHttpResponse>;
}

/// Pure-Rust HTTPS client backed by `tokio-rustls` + `webpki-roots` (zero
/// OpenSSL).
#[derive(Clone, Debug, Default)]
pub struct RustlsOAuthHttpClient;

impl OAuthHttpClient for RustlsOAuthHttpClient {
    fn post_form<'a>(
        &'a self,
        url: &'a str,
        form_fields: &'a [(String, String)],
    ) -> BoxOAuthFuture<'a, OAuthHttpResponse> {
        Box::pin(async move {
            post_form_over_rustls_with_env(
                url,
                form_fields,
                OAUTH_HTTP_TIMEOUT,
                &|key| std::env::var(key).ok(),
            )
            .await
        })
    }
}

#[cfg(test)]
pub(crate) fn resolve_https_proxy(
    target_host: &str,
    target_port: u16,
    env_lookup: &(dyn Fn(&str) -> Option<String> + Sync),
) -> Result<Option<ProxyConfig>, MailError> {
    resolve_proxy(
        ProxyTargetKind::OAuthHttps,
        target_host,
        target_port,
        env_lookup,
    )
}

async fn post_form_over_rustls_with_env(
    url: &str,
    form_fields: &[(String, String)],
    total_timeout: Duration,
    env_lookup: &(dyn Fn(&str) -> Option<String> + Sync),
) -> Result<OAuthHttpResponse, MailError> {
    let connector = oauth_https_tls_connector()?;
    post_form_over_rustls_with_connector_and_env(
        url,
        form_fields,
        total_timeout,
        &connector,
        env_lookup,
    )
    .await
}

pub(crate) async fn post_form_over_rustls_with_connector_and_env(
    url: &str,
    form_fields: &[(String, String)],
    total_timeout: Duration,
    connector: &TlsConnector,
    env_lookup: &(dyn Fn(&str) -> Option<String> + Sync),
) -> Result<OAuthHttpResponse, MailError> {
    let parsed = Url::parse(url)
        .map_err(|err| MailError::OAuth(format!("invalid token_url: {err}")))?;
    if parsed.scheme() != "https" {
        return Err(MailError::OAuth(
            "OAuth2 token_url must use https".to_owned(),
        ));
    }
    let host = parsed.host_str().ok_or_else(|| {
        MailError::OAuth("OAuth2 token_url missing host".to_owned())
    })?;
    let port = parsed.port_or_known_default().unwrap_or(443);
    if port == 0 {
        return Err(MailError::OAuth(
            "OAuth2 token_url port must be non-zero".to_owned(),
        ));
    }
    let mut path_and_query = parsed.path().to_owned();
    if path_and_query.is_empty() {
        path_and_query.push('/');
    }
    if let Some(q) = parsed.query() {
        path_and_query.push('?');
        path_and_query.push_str(q);
    }
    if host.chars().any(|c| c.is_control() || c.is_whitespace())
        || path_and_query
            .chars()
            .any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(MailError::OAuth(
            "OAuth2 token_url contains illegal control characters".to_owned(),
        ));
    }

    let encoded_body: Zeroizing<String> = {
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        for (k, v) in form_fields {
            ser.append_pair(k, v);
        }
        Zeroizing::new(ser.finish())
    };

    let deadline = Instant::now() + total_timeout;
    let (mut tls, proxy_mode) =
        crate::net::connect_https_tls_with_connector_and_env_and_deadline(
            host, port, deadline, connector, env_lookup,
        )
        .await?;

    let host_header = crate::net::format_https_host_header(host, port);
    let request = Zeroizing::new(format!(
        "POST {path_and_query} HTTP/1.1\r\n\
         Host: {host_header}\r\n\
         User-Agent: Tuulik/{}\r\n\
         Content-Type: application/x-www-form-urlencoded\r\n\
         Accept: application/json\r\n\
         Accept-Encoding: identity\r\n\
         Connection: close\r\n\
         Content-Length: {}\r\n\r\n{}",
        env!("CARGO_PKG_VERSION"),
        encoded_body.len(),
        encoded_body.as_str()
    ));

    // [RISK-NOTE] Strictly single-shot HTTP POST after TLS handshake: once
    // request bytes are written to `/token`, any EOF/reset MUST NOT be replayed
    // to protect one-time authorization codes and refresh token rotation.
    exchange_oauth_http1(&mut tls, request.as_bytes(), deadline)
        .await
        .map_err(|err| match err {
            MailError::Io(io_err) => format_net_error(
                NetworkStage::OAuthHttpRead,
                host,
                port,
                proxy_mode,
                Some(io_err.kind()),
                &io_err.to_string(),
            ),
            other => other,
        })
}

pub(crate) fn build_rustls_connector() -> Result<TlsConnector, MailError> {
    oauth_https_tls_connector()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OAuthBodyFraming {
    Empty,
    ContentLength(usize),
    Chunked,
    UntilEof,
}

fn inspect_oauth_response_framing(
    header_bytes: &[u8],
) -> Result<(u16, OAuthBodyFraming), MailError> {
    let header_str = std::str::from_utf8(header_bytes).map_err(|_| {
        MailError::Protocol(
            "non-UTF-8 HTTP headers from OAuth2 server".to_owned(),
        )
    })?;
    let mut lines = header_str.lines();
    let status_line = lines.next().ok_or_else(|| {
        MailError::Protocol("empty HTTP status line".to_owned())
    })?;
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| {
            MailError::Protocol(format!(
                "invalid HTTP status line `{status_line}`"
            ))
        })?;

    if (100..=199).contains(&status) || status == 204 || status == 304 {
        return Ok((status, OAuthBodyFraming::Empty));
    }

    let mut is_chunked = false;
    let mut content_length: Option<usize> = None;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let key = name.trim();
        let val = value.trim();
        if key.eq_ignore_ascii_case("content-encoding") {
            let lower = val.to_ascii_lowercase();
            if !lower.is_empty() && lower != "identity" {
                return Err(MailError::Protocol(format!(
                    "unsupported OAuth2 Content-Encoding `{val}`"
                )));
            }
        } else if key.eq_ignore_ascii_case("transfer-encoding")
            && val.to_ascii_lowercase().contains("chunked")
        {
            is_chunked = true;
        } else if key.eq_ignore_ascii_case("content-length") {
            let parsed = val.parse::<usize>().map_err(|_| {
                MailError::Protocol(format!(
                    "invalid HTTP Content-Length `{val}`"
                ))
            })?;
            if parsed > MAX_OAUTH_RESPONSE_BYTES {
                return Err(MailError::Protocol(format!(
                    "OAuth2 HTTP Content-Length {parsed} exceeded {MAX_OAUTH_RESPONSE_BYTES} byte ceiling"
                )));
            }
            if let Some(prev) = content_length
                && prev != parsed
            {
                return Err(MailError::Protocol(
                    "conflicting HTTP Content-Length headers from OAuth2 server"
                        .to_owned(),
                ));
            }
            content_length = Some(parsed);
        }
    }

    let framing = if is_chunked {
        OAuthBodyFraming::Chunked
    } else if let Some(len) = content_length {
        OAuthBodyFraming::ContentLength(len)
    } else {
        OAuthBodyFraming::UntilEof
    };
    Ok((status, framing))
}

fn is_chunked_body_complete(mut body: &[u8]) -> Result<bool, MailError> {
    loop {
        let Some(crlf) = body.windows(2).position(|w| w == b"\r\n") else {
            return Ok(false);
        };
        let size_bytes = body.get(..crlf).ok_or_else(|| {
            MailError::Protocol("invalid chunk size line".to_owned())
        })?;
        let size_line = std::str::from_utf8(size_bytes).map_err(|_| {
            MailError::Protocol("invalid chunk size line".to_owned())
        })?;
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16).map_err(|_| {
            MailError::Protocol(format!("invalid chunk hex size `{size_hex}`"))
        })?;
        body = body.get(crlf + 2..).unwrap_or(b"");
        if size == 0 {
            return Ok(body.starts_with(b"\r\n")
                || body.windows(4).any(|w| w == b"\r\n\r\n"));
        }
        let needed = size.checked_add(2).ok_or_else(|| {
            MailError::Protocol("HTTP chunk size overflow".to_owned())
        })?;
        if body.len() < needed {
            return Ok(false);
        }
        if body.get(size..needed) != Some(b"\r\n") {
            return Err(MailError::Protocol(
                "missing CRLF after HTTP chunk payload".to_owned(),
            ));
        }
        body = body.get(needed..).unwrap_or(b"");
    }
}

fn framing_satisfied_on_eof(
    raw: &[u8],
    header_end: Option<(usize, OAuthBodyFraming)>,
) -> bool {
    let Some((body_start, framing)) = header_end else {
        return false;
    };
    let Some(body) = raw.get(body_start..) else {
        return false;
    };
    match framing {
        OAuthBodyFraming::Empty | OAuthBodyFraming::UntilEof => true,
        OAuthBodyFraming::ContentLength(expected) => body.len() >= expected,
        OAuthBodyFraming::Chunked => {
            is_chunked_body_complete(body).unwrap_or(false)
        }
    }
}

pub(crate) async fn exchange_oauth_http1<S>(
    stream: &mut S,
    request_bytes: &[u8],
    deadline: Instant,
) -> Result<OAuthHttpResponse, MailError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    timeout_at(deadline, stream.write_all(request_bytes))
        .await
        .map_err(|_| {
            MailError::Transport("OAuth2 request write timed out".to_owned())
        })??;
    timeout_at(deadline, stream.flush()).await.map_err(|_| {
        MailError::Transport("OAuth2 flush timed out".to_owned())
    })??;

    let mut raw = Vec::new();
    let mut buf = [0_u8; 4096];
    let mut header_end: Option<(usize, OAuthBodyFraming)> = None;
    let mut informational_count: usize = 0;

    loop {
        let read_res = timeout_at(deadline, stream.read(&mut buf))
            .await
            .map_err(|_| {
                MailError::Transport(
                    "OAuth2 response read timed out".to_owned(),
                )
            })?;
        let n = match read_res {
            Ok(0) => break,
            Ok(n) => n,
            Err(err)
                if err.kind() == std::io::ErrorKind::UnexpectedEof
                    && framing_satisfied_on_eof(&raw, header_end) =>
            {
                break;
            }
            Err(err) => return Err(MailError::Io(err)),
        };

        if raw.len().saturating_add(n) > MAX_OAUTH_RESPONSE_BYTES {
            return Err(MailError::Protocol(
                "OAuth2 token response exceeded 256 KiB ceiling".to_owned(),
            ));
        }
        let Some(chunk) = buf.get(..n) else {
            return Err(MailError::Protocol(
                "OAuth2 HTTP reader returned byte count exceeding buffer"
                    .to_owned(),
            ));
        };
        raw.extend_from_slice(chunk);

        while header_end.is_none()
            && let Some(split) = raw.windows(4).position(|w| w == b"\r\n\r\n")
        {
            let header_bytes = raw.get(..split).unwrap_or(&raw);
            let (status, framing) =
                inspect_oauth_response_framing(header_bytes)?;
            if (100..=199).contains(&status) {
                informational_count += 1;
                if informational_count > MAX_INFORMATIONAL_RESPONSES {
                    return Err(MailError::Protocol(
                        "OAuth2 server sent too many 1xx informational responses"
                            .to_owned(),
                    ));
                }
                raw.drain(..split + 4);
                continue;
            }
            header_end = Some((split + 4, framing));
        }

        if let Some((body_start, framing)) = header_end {
            match framing {
                OAuthBodyFraming::Empty => {
                    raw.truncate(body_start);
                    break;
                }
                OAuthBodyFraming::ContentLength(expected)
                    if raw.len().saturating_sub(body_start) >= expected =>
                {
                    raw.truncate(body_start + expected);
                    break;
                }
                OAuthBodyFraming::Chunked
                    if raw.get(body_start..).is_some_and(|b| {
                        is_chunked_body_complete(b).unwrap_or(false)
                    }) =>
                {
                    break;
                }
                OAuthBodyFraming::ContentLength(_)
                | OAuthBodyFraming::Chunked
                | OAuthBodyFraming::UntilEof => {}
            }
        }
    }

    if let Some((body_start, OAuthBodyFraming::ContentLength(expected))) =
        header_end
        && raw.len().saturating_sub(body_start) < expected
    {
        return Err(MailError::Protocol(
            "truncated OAuth2 HTTP response body".to_owned(),
        ));
    }

    parse_http1_response(&raw)
}

fn parse_http1_response(raw: &[u8]) -> Result<OAuthHttpResponse, MailError> {
    let split =
        raw.windows(4)
            .position(|w| w == b"\r\n\r\n")
            .ok_or_else(|| {
                MailError::Protocol(
                    "malformed HTTP response from OAuth2 server".to_owned(),
                )
            })?;
    let header_bytes = raw.get(..split).unwrap_or(raw);
    let (status, framing) = inspect_oauth_response_framing(header_bytes)?;
    let body_bytes = raw.get(split + 4..).unwrap_or(b"");

    let decoded = match framing {
        OAuthBodyFraming::Empty => Vec::new(),
        OAuthBodyFraming::Chunked => decode_chunked_body(body_bytes)?,
        OAuthBodyFraming::ContentLength(expected) => body_bytes
            .get(..expected)
            .ok_or_else(|| {
                MailError::Protocol(
                    "truncated OAuth2 HTTP response body".to_owned(),
                )
            })?
            .to_vec(),
        OAuthBodyFraming::UntilEof => body_bytes.to_vec(),
    };

    let body = String::from_utf8(decoded).map_err(|_| {
        MailError::Protocol("non-UTF-8 HTTP body from OAuth2 server".to_owned())
    })?;
    Ok(OAuthHttpResponse { status, body })
}

fn decode_chunked_body(mut input: &[u8]) -> Result<Vec<u8>, MailError> {
    let mut out = Vec::new();
    let mut saw_terminator = false;
    while let Some(crlf) = input.windows(2).position(|w| w == b"\r\n") {
        let size_bytes = input.get(..crlf).ok_or_else(|| {
            MailError::Protocol("invalid chunk size line".to_owned())
        })?;
        let size_line = std::str::from_utf8(size_bytes).map_err(|_| {
            MailError::Protocol("invalid chunk size line".to_owned())
        })?;
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16).map_err(|_| {
            MailError::Protocol(format!("invalid chunk hex size `{size_hex}`"))
        })?;
        input = input.get(crlf + 2..).unwrap_or(b"");
        if size == 0 {
            saw_terminator = true;
            break;
        }
        let Some((chunk, rest)) = input.split_at_checked(size) else {
            return Err(MailError::Protocol("truncated HTTP chunk".to_owned()));
        };
        out.extend_from_slice(chunk);
        let Some(after_crlf) = rest.strip_prefix(b"\r\n") else {
            return Err(MailError::Protocol(
                "missing CRLF after HTTP chunk payload".to_owned(),
            ));
        };
        input = after_crlf;
    }
    if !saw_terminator {
        return Err(MailError::Protocol(
            "truncated chunked HTTP response (missing 0 terminator)".to_owned(),
        ));
    }
    Ok(out)
}

#[derive(Deserialize)]
struct RawTokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<i64>,
    #[serde(default)]
    token_type: Option<String>,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    id_token: Option<String>,
}

#[derive(Deserialize)]
struct RawIdTokenClaims {
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    preferred_username: Option<String>,
    #[serde(default)]
    upn: Option<String>,
}

/// Extract an account email address from a JWT `id_token` payload when present
/// (`email`, `preferred_username`, or `upn` claims).
pub fn extract_email_from_id_token(id_token: &str) -> Option<String> {
    let mut parts = id_token.split('.');
    let _header = parts.next()?;
    let payload_b64 = parts.next()?;
    let _sig = parts.next()?;
    let payload_bytes = URL_SAFE_NO_PAD
        .decode(payload_b64.as_bytes())
        .or_else(|_| {
            base64::engine::general_purpose::URL_SAFE.decode(payload_b64)
        })
        .ok()?;
    let claims: RawIdTokenClaims =
        serde_json::from_slice(&payload_bytes).ok()?;
    for raw in [claims.email, claims.preferred_username, claims.upn]
        .into_iter()
        .flatten()
    {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && trimmed.contains('@') {
            return Some(trimmed.to_owned());
        }
    }
    None
}

#[derive(Deserialize)]
struct RawOAuthErrorResponse {
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    error_description: Option<String>,
}

/// Exchange an authorization code + PKCE `code_verifier` for an
/// [`OAuthTokenSet`].
pub async fn exchange_authorization_code(
    client: &dyn OAuthHttpClient,
    config: &OAuthProviderConfig,
    pkce: &PkceSession,
    authorization_code: &str,
    now_epoch: i64,
) -> Result<OAuthTokenSet, MailError> {
    let (tokens, _) = exchange_authorization_code_with_id_token(
        client,
        config,
        pkce,
        authorization_code,
        now_epoch,
    )
    .await?;
    Ok(tokens)
}

fn resolve_outlook_token_scope(
    config: &OAuthProviderConfig,
    stored_scope: Option<&str>,
) -> Option<String> {
    if !config.provider_id.trim().eq_ignore_ascii_case("outlook") {
        return None;
    }
    if let Some(scope) = stored_scope.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(scope.to_owned());
    }
    let joined = config
        .scopes
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    (!joined.is_empty()).then_some(joined)
}

/// Exchange an authorization code + PKCE `code_verifier` for an
/// [`OAuthTokenSet`] and any optional email claim decoded from `id_token`.
pub async fn exchange_authorization_code_with_id_token(
    client: &dyn OAuthHttpClient,
    config: &OAuthProviderConfig,
    pkce: &PkceSession,
    authorization_code: &str,
    now_epoch: i64,
) -> Result<(OAuthTokenSet, Option<String>), MailError> {
    if authorization_code.trim().is_empty() {
        return Err(MailError::OAuth(
            "authorization code must not be empty".to_owned(),
        ));
    }
    let mut form = vec![
        ("grant_type".to_owned(), "authorization_code".to_owned()),
        ("client_id".to_owned(), config.client_id.clone()),
        ("code".to_owned(), authorization_code.trim().to_owned()),
        ("redirect_uri".to_owned(), config.redirect_uri.clone()),
        ("code_verifier".to_owned(), pkce.code_verifier().to_owned()),
    ];
    if let Some(scope) = resolve_outlook_token_scope(config, None) {
        form.push(("scope".to_owned(), scope));
    }
    if let Some(secret) = config
        .client_secret
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        form.push(("client_secret".to_owned(), secret.to_owned()));
    }
    let resp = client.post_form(&config.token_url, &form).await;
    zeroize_form_values(&mut form);
    let resp = resp?;
    let mut known_secrets =
        vec![authorization_code.trim(), pkce.code_verifier()];
    if let Some(secret) = config
        .client_secret
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        known_secrets.push(secret);
    }
    parse_token_response_with_id_token(
        &resp,
        None,
        None,
        now_epoch,
        TokenRequestMode::AuthorizationCodeExchange,
        &known_secrets,
    )
}

fn zeroize_form_values(form: &mut [(String, String)]) {
    for (_, value) in form.iter_mut() {
        value.zeroize();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TokenRequestMode<'a> {
    AuthorizationCodeExchange,
    RefreshToken { account_id: &'a str },
}

const OAUTH_SENSITIVE_KEYS: &[&str] = &[
    "client_secret",
    "access_token",
    "refresh_token",
    "id_token",
    "code_verifier",
    "code",
];

const fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

const fn is_bearer_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(b, b'.' | b'_' | b'~' | b'+' | b'/' | b'-' | b'=')
}

const fn is_kv_value_delimiter(b: u8) -> bool {
    b.is_ascii_whitespace()
        || matches!(b, b'&' | b';' | b',' | b'\'' | b'"' | b'}' | b']' | b')')
}

fn starts_with_ignore_ascii_case(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .get(..needle.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(needle))
}

fn redact_bearer_and_oauth_keys(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while let Some(&cur_b) = bytes.get(i) {
        let prev_is_boundary =
            i == 0 || bytes.get(i - 1).is_none_or(|&prev| !is_ident_byte(prev));

        // 1. `Bearer <token>` redaction.
        if prev_is_boundary
            && bytes.get(i..).is_some_and(|rest| {
                starts_with_ignore_ascii_case(rest, b"bearer")
            })
        {
            let mut j = i + 6;
            if bytes.get(j).is_some_and(u8::is_ascii_whitespace) {
                while bytes.get(j).is_some_and(u8::is_ascii_whitespace) {
                    j += 1;
                }
                let tok_start = j;
                while bytes.get(j).is_some_and(|&b| is_bearer_token_byte(b)) {
                    j += 1;
                }
                if j > tok_start {
                    if let Some(prefix) = input.get(i..i + 6) {
                        out.push_str(prefix);
                    }
                    out.push_str(" [REDACTED]");
                    i = j;
                    continue;
                }
            }
        }

        // 2. JSON `"<sensitive_key>": "<value>"` redaction.
        if cur_b == b'"' {
            let mut matched_json = false;
            for &key in OAUTH_SENSITIVE_KEYS {
                let klen = key.len();
                let key_end = i + 1 + klen;
                if bytes.get(key_end) == Some(&b'"')
                    && bytes.get(i + 1..).is_some_and(|rest| {
                        starts_with_ignore_ascii_case(rest, key.as_bytes())
                    })
                {
                    let mut j = key_end + 1;
                    while bytes.get(j).is_some_and(u8::is_ascii_whitespace) {
                        j += 1;
                    }
                    if bytes.get(j) == Some(&b':') {
                        j += 1;
                        while bytes.get(j).is_some_and(u8::is_ascii_whitespace)
                        {
                            j += 1;
                        }
                        if bytes.get(j) == Some(&b'"') {
                            let val_open = j;
                            j += 1;
                            while let Some(&vb) = bytes.get(j) {
                                if vb == b'\\' && j + 1 < bytes.len() {
                                    j += 2;
                                    continue;
                                }
                                if vb == b'"' {
                                    j += 1;
                                    break;
                                }
                                j += 1;
                            }
                            if let Some(prefix) = input.get(i..=val_open) {
                                out.push_str(prefix);
                            }
                            out.push_str("[REDACTED]\"");
                            i = j;
                            matched_json = true;
                            break;
                        }
                    }
                }
            }
            if matched_json {
                continue;
            }
        }

        // 3. `key=value` redaction with strict preceding delimiter boundary
        //    so `error_code=` / `status_code=` are never misclassified as `code=`.
        if prev_is_boundary {
            let mut matched_kv = false;
            for &key in OAUTH_SENSITIVE_KEYS {
                let klen = key.len();
                let eq_idx = i + klen;
                if bytes.get(eq_idx) == Some(&b'=')
                    && bytes.get(i..).is_some_and(|rest| {
                        starts_with_ignore_ascii_case(rest, key.as_bytes())
                    })
                {
                    let mut j = eq_idx + 1;
                    if let Some(&quote @ (b'"' | b'\'')) = bytes.get(j) {
                        j += 1;
                        while let Some(&vb) = bytes.get(j) {
                            if vb == b'\\' && j + 1 < bytes.len() {
                                j += 2;
                                continue;
                            }
                            if vb == quote {
                                j += 1;
                                break;
                            }
                            j += 1;
                        }
                    } else {
                        while bytes
                            .get(j)
                            .is_some_and(|&vb| !is_kv_value_delimiter(vb))
                        {
                            j += 1;
                        }
                    }
                    if let Some(prefix) = input.get(i..=eq_idx) {
                        out.push_str(prefix);
                    }
                    out.push_str("[REDACTED]");
                    i = j;
                    matched_kv = true;
                    break;
                }
            }
            if matched_kv {
                continue;
            }
        }

        // Advance one UTF-8 scalar value.
        if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    out
}

/// Sanitize untrusted `OAuth2` diagnostic text before display or logging.
///
/// Scrubs known secrets, fallback `Bearer`/key-value token patterns, and ASCII
/// control characters, then truncates cleanly on UTF-8 boundaries.
pub fn sanitize_oauth_diagnostic_text(
    raw: &str,
    known_secrets: &[&str],
    max_chars: usize,
) -> String {
    let mut sanitized = raw.to_owned();

    let mut secret_candidates: Vec<&str> = Vec::new();
    for &secret in known_secrets {
        if !secret.is_empty() && !secret_candidates.contains(&secret) {
            secret_candidates.push(secret);
        }
        let trimmed = secret.trim();
        if !trimmed.is_empty() && !secret_candidates.contains(&trimmed) {
            secret_candidates.push(trimmed);
        }
    }
    secret_candidates.sort_by_key(|s| std::cmp::Reverse(s.len()));
    for secret in secret_candidates {
        if sanitized.contains(secret) {
            sanitized = sanitized.replace(secret, "[REDACTED]");
        }
    }

    sanitized = redact_bearer_and_oauth_keys(&sanitized);

    // Strip ASCII/Unicode control characters and collapse whitespace runs.
    let mut normalized = String::with_capacity(sanitized.len());
    let mut prev_space = true;
    for ch in sanitized.chars() {
        if ch.is_control() || ch.is_whitespace() {
            if !prev_space {
                normalized.push(' ');
                prev_space = true;
            }
        } else {
            normalized.push(ch);
            prev_space = false;
        }
    }
    let trimmed = normalized.trim_end();

    if max_chars == 0 {
        return String::new();
    }
    let total_chars = trimmed.chars().count();
    if total_chars <= max_chars {
        return trimmed.to_owned();
    }
    if max_chars > 3 {
        let mut out: String = trimmed.chars().take(max_chars - 3).collect();
        out.push_str("...");
        out
    } else {
        trimmed.chars().take(max_chars).collect()
    }
}

fn parse_token_response(
    resp: &OAuthHttpResponse,
    previous_refresh_token: Option<&str>,
    previous_scope: Option<&str>,
    now_epoch: i64,
    mode: TokenRequestMode<'_>,
    known_secrets: &[&str],
) -> Result<OAuthTokenSet, MailError> {
    let (tokens, _) = parse_token_response_with_id_token(
        resp,
        previous_refresh_token,
        previous_scope,
        now_epoch,
        mode,
        known_secrets,
    )?;
    Ok(tokens)
}

fn parse_token_response_with_id_token(
    resp: &OAuthHttpResponse,
    previous_refresh_token: Option<&str>,
    previous_scope: Option<&str>,
    now_epoch: i64,
    mode: TokenRequestMode<'_>,
    known_secrets: &[&str],
) -> Result<(OAuthTokenSet, Option<String>), MailError> {
    if (200..300).contains(&resp.status) {
        let parsed: RawTokenResponse = serde_json::from_str(&resp.body)
            .map_err(|err| {
                MailError::OAuth(format!("invalid token JSON payload: {err}"))
            })?;
        if parsed.access_token.is_empty() {
            return Err(MailError::OAuth(
                "OAuth2 server returned empty access_token".to_owned(),
            ));
        }
        let expires_in = parsed.expires_in.unwrap_or(3600).max(60);
        let refresh_token = parsed
            .refresh_token
            .filter(|s| !s.is_empty())
            .or_else(|| previous_refresh_token.map(str::to_owned));
        let scope = parsed
            .scope
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                previous_scope
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            });
        let email = parsed
            .id_token
            .as_deref()
            .and_then(extract_email_from_id_token);
        return Ok((
            OAuthTokenSet {
                access_token: parsed.access_token,
                refresh_token,
                expires_at_epoch: now_epoch.saturating_add(expires_in),
                token_type: parsed
                    .token_type
                    .unwrap_or_else(|| "Bearer".to_owned()),
                scope,
            },
            email,
        ));
    }

    let err_payload =
        serde_json::from_str::<RawOAuthErrorResponse>(&resp.body).ok();
    let raw_code = err_payload
        .as_ref()
        .and_then(|e| e.error.as_deref())
        .unwrap_or("");
    let raw_desc = err_payload
        .as_ref()
        .and_then(|e| e.error_description.as_deref())
        .unwrap_or("");

    if let TokenRequestMode::RefreshToken { account_id } = mode
        && is_terminal_auth_error(resp.status, raw_code.trim())
    {
        return Err(MailError::AuthExpired(account_id.to_owned()));
    }

    if err_payload.is_none() {
        return Err(MailError::OAuth(format!(
            "token endpoint returned HTTP {} (non-JSON response)",
            resp.status
        )));
    }

    let code = sanitize_oauth_diagnostic_text(raw_code, known_secrets, 64);
    let desc = sanitize_oauth_diagnostic_text(raw_desc, known_secrets, 300);
    let detail = match (code.is_empty(), desc.is_empty()) {
        (false, false) => format!("{code}: {desc}"),
        (false, true) => code,
        (true, false) => desc,
        (true, true) => "unspecified error".to_owned(),
    };

    Err(MailError::OAuth(format!(
        "token endpoint HTTP {} ({detail})",
        resp.status
    )))
}

fn is_terminal_auth_error(status: u16, code: &str) -> bool {
    matches!(status, 401 | 403)
        || matches!(
            code,
            "invalid_grant" | "unauthorized_client" | "access_denied"
        )
}

/// Encrypted credential storage abstraction used by
/// [`SingleFlightTokenRefresher`] to read and write back refreshed tokens.
pub trait OAuthCredentialBackend: Send + Sync {
    fn load_token_set(
        &self,
        account_id: &str,
    ) -> Result<Option<OAuthTokenSet>, MailError>;

    fn save_token_set(
        &self,
        account_id: &str,
        tokens: &OAuthTokenSet,
    ) -> Result<(), MailError>;
}

/// Adapter persisting [`OAuthTokenSet`] inside [`LazyCredentialStore`] under
/// `tuulik.mail`.
#[derive(Debug)]
pub struct LazyStoreOAuthBackend {
    store: Arc<LazyCredentialStore>,
}

impl LazyStoreOAuthBackend {
    pub const fn new(store: Arc<LazyCredentialStore>) -> Self {
        Self { store }
    }
}

impl OAuthCredentialBackend for LazyStoreOAuthBackend {
    fn load_token_set(
        &self,
        account_id: &str,
    ) -> Result<Option<OAuthTokenSet>, MailError> {
        let Some(secret) =
            self.store.get(MAIL_CREDENTIAL_SERVICE, account_id)?
        else {
            return Ok(None);
        };
        let parsed: StoredOAuthBundle = serde_json::from_str(secret.expose())
            .map_err(|err| {
            MailError::OAuth(format!(
                "corrupted stored OAuth token bundle: {err}"
            ))
        })?;
        Ok(Some(parsed.tokens.clone()))
    }

    fn save_token_set(
        &self,
        account_id: &str,
        tokens: &OAuthTokenSet,
    ) -> Result<(), MailError> {
        let existing_meta = self
            .store
            .get(MAIL_CREDENTIAL_SERVICE, account_id)?
            .and_then(|s| {
                serde_json::from_str::<StoredOAuthBundle>(s.expose()).ok()
            });
        let bundle = StoredOAuthBundle {
            tokens: tokens.clone(),
            client_id: existing_meta.as_ref().and_then(|m| m.client_id.clone()),
            client_secret: existing_meta
                .as_ref()
                .and_then(|m| m.client_secret.clone()),
            token_url: existing_meta.as_ref().and_then(|m| m.token_url.clone()),
            redirect_uri: existing_meta
                .as_ref()
                .and_then(|m| m.redirect_uri.clone()),
            provider_id: existing_meta
                .as_ref()
                .and_then(|m| m.provider_id.clone()),
        };
        let serialized =
            Zeroizing::new(serde_json::to_string(&bundle).map_err(|err| {
                MailError::OAuth(format!(
                    "failed to serialize OAuth tokens: {err}"
                ))
            })?);
        let secret = SecretString::new(serialized.as_str());
        self.store
            .set(MAIL_CREDENTIAL_SERVICE, account_id, &secret)?;
        Ok(())
    }
}

/// Sink notified whenever an account's `OAuth2` refresh fails terminally so
/// storage marks `sync_status = auth_expired`.
pub trait AccountAuthStateSink: Send + Sync {
    fn mark_auth_status(
        &self,
        account_id: &str,
        status: SyncStatus,
        reason: Option<&str>,
    ) -> Result<(), MailError>;
}

/// No-op auth state sink for standalone callers.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopAuthStateSink;

impl AccountAuthStateSink for NoopAuthStateSink {
    fn mark_auth_status(
        &self,
        _account_id: &str,
        _status: SyncStatus,
        _reason: Option<&str>,
    ) -> Result<(), MailError> {
        Ok(())
    }
}

#[derive(Clone)]
enum RefreshOutcome {
    Refreshed(OAuthTokenSet),
    AuthExpired(String),
    TransientError(String),
}

type InFlightMap = HashMap<String, watch::Receiver<Option<RefreshOutcome>>>;

/// Synchronous cancellation-safe guard that removes an account's entry from
/// `in_flight` even if the leader future is dropped or aborted mid-`.await`.
struct InFlightLeaderGuard<'a> {
    in_flight: &'a StdMutex<InFlightMap>,
    account_id: String,
    tx: Option<watch::Sender<Option<RefreshOutcome>>>,
    completed: bool,
}

impl InFlightLeaderGuard<'_> {
    fn complete(mut self, outcome: &RefreshOutcome) {
        self.remove_entry();
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Some(outcome.clone()));
        }
        self.completed = true;
    }

    fn remove_entry(&self) {
        if let Ok(mut map) = self.in_flight.lock() {
            map.remove(&self.account_id);
        }
    }
}

impl Drop for InFlightLeaderGuard<'_> {
    fn drop(&mut self) {
        if !self.completed {
            self.remove_entry();
            // Dropping `self.tx` notifies any waiting followers via channel
            // closure so they never hang indefinitely.
            drop(self.tx.take());
        }
    }
}

/// Per-`account_id` single-flight `OAuth2` token refresher.
///
/// Guarantees that N concurrent callers requesting a fresh token for the same
/// `account_id` execute **at most one** external refresh request, persist the
/// refreshed token set atomically, recover cleanly if the leader future is
/// cancelled mid-flight, and transition to terminal `AuthExpired` without
/// looping when the refresh token is revoked.
pub struct SingleFlightTokenRefresher {
    http: Arc<dyn OAuthHttpClient>,
    credentials: Arc<dyn OAuthCredentialBackend>,
    auth_sink: Arc<dyn AccountAuthStateSink>,
    refresh_margin_secs: i64,
    in_flight: StdMutex<InFlightMap>,
    expired_accounts: Mutex<HashSet<String>>,
}

impl fmt::Debug for SingleFlightTokenRefresher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SingleFlightTokenRefresher")
            .field("refresh_margin_secs", &self.refresh_margin_secs)
            .finish_non_exhaustive()
    }
}

impl SingleFlightTokenRefresher {
    pub fn new(
        http: Arc<dyn OAuthHttpClient>,
        credentials: Arc<dyn OAuthCredentialBackend>,
        auth_sink: Arc<dyn AccountAuthStateSink>,
    ) -> Self {
        Self {
            http,
            credentials,
            auth_sink,
            refresh_margin_secs: DEFAULT_REFRESH_MARGIN_SECS,
            in_flight: StdMutex::new(HashMap::new()),
            expired_accounts: Mutex::new(HashSet::new()),
        }
    }

    /// Clear cached `auth_expired` state after the user completes interactive
    /// re-authorization.
    pub async fn clear_expired(&self, account_id: &str) {
        self.expired_accounts.lock().await.remove(account_id);
    }

    /// Return a valid access token set for `account_id`, silently refreshing
    /// under a per-account single-flight barrier if expiring soon.
    pub async fn get_valid_token(
        &self,
        account_id: &str,
        config: &OAuthProviderConfig,
        now_epoch: Option<i64>,
    ) -> Result<OAuthTokenSet, MailError> {
        self.refresh_inner(account_id, config, None, now_epoch)
            .await
    }

    /// Force a single-flight token refresh after the upstream IMAP/SMTP server
    /// rejects `failed_access_token` (e.g. server-side token invalidation
    /// before local `expires_at_epoch`).
    ///
    /// If a concurrent sibling already rotated the stored token away from
    /// `failed_access_token`, returns the fresh stored token without issuing a
    /// duplicate HTTP refresh request.
    pub async fn force_refresh(
        &self,
        account_id: &str,
        config: &OAuthProviderConfig,
        failed_access_token: Option<&str>,
        now_epoch: Option<i64>,
    ) -> Result<OAuthTokenSet, MailError> {
        self.refresh_inner(
            account_id,
            config,
            Some(failed_access_token.unwrap_or("")),
            now_epoch,
        )
        .await
    }

    async fn refresh_inner(
        &self,
        account_id: &str,
        config: &OAuthProviderConfig,
        force_failed_token: Option<&str>,
        now_epoch: Option<i64>,
    ) -> Result<OAuthTokenSet, MailError> {
        let now = now_epoch.unwrap_or_else(unix_now_secs);

        // Fail fast without hitting the network if already known AuthExpired.
        if self.expired_accounts.lock().await.contains(account_id) {
            return Err(MailError::AuthExpired(account_id.to_owned()));
        }

        // Fast path: stored token is still fresh (and not the rejected token).
        if let Some(existing) = self.load_token_set_async(account_id).await?
            && !existing.is_expiring_soon(now, self.refresh_margin_secs)
            && match force_failed_token {
                None => true,
                Some(failed) if !failed.is_empty() => {
                    existing.access_token != failed
                }
                Some(_) => false,
            }
        {
            return Ok(existing);
        }

        // Cancellation-safe single-flight barrier keyed by `account_id`.
        // The `std::sync::Mutex` is NEVER held across `.await`.
        let (leader_guard, mut follower_rx) = {
            let mut map = self.in_flight.lock().map_err(|_| {
                MailError::OAuth(
                    "single-flight refresh lock poisoned".to_owned(),
                )
            })?;
            let existing_alive = map.get(account_id).and_then(|rx| {
                if rx.has_changed().is_err() && rx.borrow().is_none() {
                    None
                } else {
                    Some(rx.clone())
                }
            });
            let pair = if let Some(rx) = existing_alive {
                (None, Some(rx))
            } else {
                let (tx, rx) = watch::channel(None);
                map.insert(account_id.to_owned(), rx);
                let guard = InFlightLeaderGuard {
                    in_flight: &self.in_flight,
                    account_id: account_id.to_owned(),
                    tx: Some(tx),
                    completed: false,
                };
                (Some(guard), None)
            };
            drop(map);
            pair
        };

        if let Some(ref mut rx) = follower_rx {
            loop {
                let current = rx.borrow().clone();
                if let Some(outcome) = current {
                    return outcome_to_result(outcome);
                }
                if rx.changed().await.is_err() {
                    return Err(MailError::OAuth(
                        "single-flight refresh leader was cancelled".to_owned(),
                    ));
                }
            }
        }

        let outcome = self
            .execute_single_refresh(account_id, config, force_failed_token, now)
            .await;

        if let Some(guard) = leader_guard {
            guard.complete(&outcome);
        }

        outcome_to_result(outcome)
    }

    async fn execute_single_refresh(
        &self,
        account_id: &str,
        config: &OAuthProviderConfig,
        force_failed_token: Option<&str>,
        now: i64,
    ) -> RefreshOutcome {
        // Re-check terminal expired state and credential freshness after
        // winning leadership.
        if self.expired_accounts.lock().await.contains(account_id) {
            return RefreshOutcome::AuthExpired(account_id.to_owned());
        }

        let stored = match self.load_token_set_async(account_id).await {
            Ok(Some(tokens)) => tokens,
            Ok(None) => {
                self.mark_account_expired(
                    account_id,
                    "OAuth2 credentials missing",
                )
                .await;
                return RefreshOutcome::AuthExpired(account_id.to_owned());
            }
            Err(err) => {
                return RefreshOutcome::TransientError(err.to_string());
            }
        };

        let already_fresh = !stored
            .is_expiring_soon(now, self.refresh_margin_secs)
            && match force_failed_token {
                None => true,
                Some(failed) if !failed.is_empty() => {
                    stored.access_token != failed
                }
                Some(_) => false,
            };
        if already_fresh {
            return RefreshOutcome::Refreshed(stored);
        }

        let Some(refresh_token) =
            stored.refresh_token.as_deref().filter(|s| !s.is_empty())
        else {
            self.mark_account_expired(
                account_id,
                "OAuth2 refresh_token missing",
            )
            .await;
            return RefreshOutcome::AuthExpired(account_id.to_owned());
        };

        let mut form = vec![
            ("grant_type".to_owned(), "refresh_token".to_owned()),
            ("client_id".to_owned(), config.client_id.clone()),
            ("refresh_token".to_owned(), refresh_token.to_owned()),
        ];
        if let Some(scope) =
            resolve_outlook_token_scope(config, stored.scope.as_deref())
        {
            form.push(("scope".to_owned(), scope));
        }
        if let Some(secret) = config
            .client_secret
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            form.push(("client_secret".to_owned(), secret.to_owned()));
        }

        let resp = self.http.post_form(&config.token_url, &form).await;
        zeroize_form_values(&mut form);
        let resp = match resp {
            Ok(resp) => resp,
            Err(MailError::AuthExpired(_)) => {
                self.mark_account_expired(
                    account_id,
                    "OAuth2 refresh rejected",
                )
                .await;
                return RefreshOutcome::AuthExpired(account_id.to_owned());
            }
            Err(err) => {
                return RefreshOutcome::TransientError(err.to_string());
            }
        };

        let mut known_secrets = vec![refresh_token];
        if let Some(secret) = config
            .client_secret
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            known_secrets.push(secret);
        }

        match parse_token_response(
            &resp,
            Some(refresh_token),
            stored.scope.as_deref(),
            now,
            TokenRequestMode::RefreshToken { account_id },
            &known_secrets,
        ) {
            Ok(refreshed) => {
                if let Err(err) = self
                    .save_token_set_async(account_id, refreshed.clone())
                    .await
                {
                    return RefreshOutcome::TransientError(err.to_string());
                }
                tracing::info!(
                    account_id = %account_id,
                    provider_id = %config.provider_id,
                    "refreshed OAuth2 access token via single-flight"
                );
                RefreshOutcome::Refreshed(refreshed)
            }
            Err(MailError::AuthExpired(_)) => {
                self.mark_account_expired(
                    account_id,
                    "OAuth2 refresh token revoked or expired (invalid_grant)",
                )
                .await;
                RefreshOutcome::AuthExpired(account_id.to_owned())
            }
            Err(err) => RefreshOutcome::TransientError(err.to_string()),
        }
    }

    async fn load_token_set_async(
        &self,
        account_id: &str,
    ) -> Result<Option<OAuthTokenSet>, MailError> {
        let backend = self.credentials.clone();
        let id = account_id.to_owned();
        tokio::task::spawn_blocking(move || backend.load_token_set(&id))
            .await
            .map_err(|err| {
                MailError::OAuth(format!(
                    "OAuth credential load task failed: {err}"
                ))
            })?
    }

    async fn save_token_set_async(
        &self,
        account_id: &str,
        tokens: OAuthTokenSet,
    ) -> Result<(), MailError> {
        let backend = self.credentials.clone();
        let id = account_id.to_owned();
        tokio::task::spawn_blocking(move || {
            backend.save_token_set(&id, &tokens)
        })
        .await
        .map_err(|err| {
            MailError::OAuth(format!(
                "OAuth credential save task failed: {err}"
            ))
        })?
    }

    async fn mark_account_expired(&self, account_id: &str, reason: &str) {
        self.expired_accounts
            .lock()
            .await
            .insert(account_id.to_owned());
        let sink = self.auth_sink.clone();
        let id = account_id.to_owned();
        let reason_owned = reason.to_owned();
        let res = tokio::task::spawn_blocking(move || {
            sink.mark_auth_status(
                &id,
                SyncStatus::AuthExpired,
                Some(&reason_owned),
            )
        })
        .await;
        match res {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                tracing::warn!(
                    account_id = %account_id,
                    error = %err,
                    "failed to persist auth_expired status"
                );
            }
            Err(err) => {
                tracing::warn!(
                    account_id = %account_id,
                    error = %err,
                    "auth_expired sink task panicked"
                );
            }
        }
    }
}

fn outcome_to_result(
    outcome: RefreshOutcome,
) -> Result<OAuthTokenSet, MailError> {
    match outcome {
        RefreshOutcome::Refreshed(tokens) => Ok(tokens),
        RefreshOutcome::AuthExpired(acc) => Err(MailError::AuthExpired(acc)),
        RefreshOutcome::TransientError(msg) => Err(MailError::OAuth(msg)),
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0_u8;
    for (lhs, rhs) in a.iter().zip(b.iter()) {
        diff |= lhs ^ rhs;
    }
    diff == 0
}

/// Default callback path on the ephemeral `127.0.0.1:0` loopback listener.
pub const OAUTH_CALLBACK_PATH: &str = "/oauth/callback";

/// Default maximum time waiting for the user to finish browser authorization.
pub const DEFAULT_OAUTH_CALLBACK_TIMEOUT: Duration = Duration::from_mins(3);

/// Maximum HTTP request header buffer accepted on the loopback callback socket
/// (`16 KiB`).
const MAX_CALLBACK_REQUEST_BYTES: usize = 16 * 1024;

/// Maximum concurrent loopback callback sockets processed simultaneously.
const MAX_CONCURRENT_CALLBACK_CONNS: usize = 8;

/// Maximum total loopback callback connections accepted during a single flow.
const MAX_TOTAL_CALLBACK_CONNS: usize = 32;

/// Per-connection deadline while waiting for HTTP bytes from a browser socket
/// (handles speculative TCP preconnects cleanly).
const CALLBACK_SOCKET_READ_TIMEOUT: Duration = Duration::from_secs(2);

/// Abstraction for launching the system web browser (implemented by
/// desktop/platform layers outside `tuulik-mail` to keep core crates 100%
/// cross-platform).
pub trait BrowserOpener: Send + Sync {
    fn open_url(&self, url: &str) -> Result<(), MailError>;
}

/// Parsed query outcome from a loopback `OAuth2` redirect request line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OAuthCallbackOutcome {
    Code {
        code: String,
        state: String,
    },
    AccessDenied {
        state: Option<String>,
        description: Option<String>,
    },
    ProviderError {
        error: String,
        state: Option<String>,
        description: Option<String>,
    },
}

/// Outcome returned by [`run_oauth_pkce_loopback_flow`].
///
/// Embedded [`OAuthTokenSet`] redacts `access_token` and `refresh_token` in
/// [`fmt::Debug`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OAuthLoopbackFlowOutcome {
    Authorized {
        tokens: OAuthTokenSet,
        email: Option<String>,
        redirect_uri: String,
    },
    Cancelled {
        message: String,
    },
    Failed {
        message: String,
    },
}

/// Parse an HTTP/1.x request line arriving on the loopback listener.
///
/// Returns `Ok(None)` when the path is not [`OAUTH_CALLBACK_PATH`] (for
/// example `/favicon.ico`) so unrelated browser requests can return `404`
/// without aborting the flow.
pub fn parse_oauth_callback_request_line(
    request_line: &str,
) -> Result<Option<OAuthCallbackOutcome>, MailError> {
    let trimmed = request_line.trim();
    if trimmed.is_empty() {
        return Err(MailError::OAuth(
            "empty OAuth2 callback request".to_owned(),
        ));
    }
    let mut parts = trimmed.split_whitespace();
    let method = parts.next().ok_or_else(|| {
        MailError::OAuth("malformed OAuth2 callback request line".to_owned())
    })?;
    let target = parts.next().ok_or_else(|| {
        MailError::OAuth("OAuth2 callback request missing path".to_owned())
    })?;
    if !method.eq_ignore_ascii_case("GET") {
        return Ok(None);
    }
    if !target.starts_with('/') || target.starts_with("//") {
        return Err(MailError::OAuth(
            "OAuth2 callback request target must be origin-form".to_owned(),
        ));
    }
    let parsed =
        Url::parse(&format!("http://127.0.0.1{target}")).map_err(|err| {
            MailError::OAuth(format!("invalid callback URL: {err}"))
        })?;
    if parsed.path() != OAUTH_CALLBACK_PATH {
        return Ok(None);
    }

    let mut code: Option<String> = None;
    let mut state: Option<String> = None;
    let mut error: Option<String> = None;
    let mut description: Option<String> = None;

    for (k, v) in parsed.query_pairs() {
        let value = v.into_owned();
        match k.as_ref() {
            "code" if !value.is_empty() => code = Some(value),
            "state" if !value.is_empty() => state = Some(value),
            "error" if !value.is_empty() => error = Some(value),
            "error_description" if !value.is_empty() => {
                description = Some(value);
            }
            _ => {}
        }
    }

    if let Some(err_code) = error {
        if err_code.eq_ignore_ascii_case("access_denied") {
            return Ok(Some(OAuthCallbackOutcome::AccessDenied {
                state,
                description,
            }));
        }
        return Ok(Some(OAuthCallbackOutcome::ProviderError {
            error: err_code,
            state,
            description,
        }));
    }

    let Some(code) = code else {
        return Err(MailError::OAuth(
            "OAuth2 callback missing authorization code".to_owned(),
        ));
    };
    let Some(state) = state else {
        return Err(MailError::OAuth(
            "OAuth2 callback missing CSRF state parameter".to_owned(),
        ));
    };

    Ok(Some(OAuthCallbackOutcome::Code { code, state }))
}

/// Bind an ephemeral `127.0.0.1:0` HTTP callback server, open the system browser
/// to `provider_id`'s PKCE authorization URL, validate CSRF `state`, and
/// exchange the code for [`OAuthTokenSet`].
pub async fn run_oauth_pkce_loopback_flow(
    client: &dyn OAuthHttpClient,
    browser_opener: &dyn BrowserOpener,
    provider_id: &str,
    client_id: &str,
    client_secret: Option<String>,
    login_hint: Option<&str>,
    callback_timeout: Duration,
) -> OAuthLoopbackFlowOutcome {
    run_oauth_pkce_loopback_flow_with_hooks(
        client,
        browser_opener,
        provider_id,
        client_id,
        client_secret,
        login_hint,
        callback_timeout,
        None,
        None,
    )
    .await
}

/// Variant of [`run_oauth_pkce_loopback_flow`] with URL & cancel hooks.
///
/// Emits the live authorization URL (`on_auth_url`) right before opening the
/// browser and honors cooperative cancellation via `cancel_rx`.
#[expect(
    clippy::too_many_arguments,
    reason = "public OAuth loopback PKCE entry point keeps hooks and cancel channel explicit"
)]
pub async fn run_oauth_pkce_loopback_flow_with_hooks(
    client: &dyn OAuthHttpClient,
    browser_opener: &dyn BrowserOpener,
    provider_id: &str,
    client_id: &str,
    client_secret: Option<String>,
    login_hint: Option<&str>,
    callback_timeout: Duration,
    on_auth_url: Option<&(dyn Fn(&str) + Send + Sync)>,
    cancel_rx: Option<tokio::sync::oneshot::Receiver<()>>,
) -> OAuthLoopbackFlowOutcome {
    let listener = match TcpListener::bind(("127.0.0.1", 0)).await {
        Ok(l) => l,
        Err(err) => {
            return OAuthLoopbackFlowOutcome::Failed {
                message: format!(
                    "failed to bind local OAuth2 callback listener: {err}"
                ),
            };
        }
    };
    let port = match listener.local_addr() {
        Ok(addr) => addr.port(),
        Err(err) => {
            return OAuthLoopbackFlowOutcome::Failed {
                message: format!(
                    "failed to inspect local OAuth2 callback port: {err}"
                ),
            };
        }
    };
    let redirect_uri = format!("http://127.0.0.1:{port}{OAUTH_CALLBACK_PATH}");
    let Some(config) = OAuthProviderConfig::for_provider(
        provider_id,
        client_id.trim(),
        client_secret,
        redirect_uri.clone(),
    ) else {
        return OAuthLoopbackFlowOutcome::Failed {
            message: format!(
                "OAuth2 PKCE is not supported for provider `{provider_id}`"
            ),
        };
    };

    run_oauth_pkce_loopback_with_listener_hooks(
        listener,
        &config,
        client,
        browser_opener,
        login_hint,
        callback_timeout,
        on_auth_url,
        cancel_rx,
    )
    .await
}

/// Inner loopback PKCE runner accepting a pre-built [`OAuthProviderConfig`]
/// and bound [`TcpListener`] (enables deterministic mock endpoint testing).
pub async fn run_oauth_pkce_loopback_with_listener(
    listener: TcpListener,
    config: &OAuthProviderConfig,
    client: &dyn OAuthHttpClient,
    browser_opener: &dyn BrowserOpener,
    login_hint: Option<&str>,
    callback_timeout: Duration,
) -> OAuthLoopbackFlowOutcome {
    run_oauth_pkce_loopback_with_listener_hooks(
        listener,
        config,
        client,
        browser_opener,
        login_hint,
        callback_timeout,
        None,
        None,
    )
    .await
}

async fn wait_for_oauth_cancel(
    cancel_rx: &mut Option<tokio::sync::oneshot::Receiver<()>>,
) {
    if let Some(rx) = cancel_rx.as_mut() {
        let _ = rx.await;
    } else {
        std::future::pending::<()>().await;
    }
}

/// Inner loopback PKCE runner with `on_auth_url` callback and cooperative
/// cancellation channel.
#[expect(
    clippy::too_many_arguments,
    reason = "public OAuth loopback PKCE entry point keeps hooks and cancel channel explicit"
)]
pub async fn run_oauth_pkce_loopback_with_listener_hooks(
    listener: TcpListener,
    config: &OAuthProviderConfig,
    client: &dyn OAuthHttpClient,
    browser_opener: &dyn BrowserOpener,
    login_hint: Option<&str>,
    callback_timeout: Duration,
    on_auth_url: Option<&(dyn Fn(&str) + Send + Sync)>,
    mut cancel_rx: Option<tokio::sync::oneshot::Receiver<()>>,
) -> OAuthLoopbackFlowOutcome {
    let pkce = PkceSession::generate();
    let auth_url = match build_authorization_url(config, &pkce, login_hint) {
        Ok(url) => url,
        Err(err) => {
            return OAuthLoopbackFlowOutcome::Failed {
                message: err.to_string(),
            };
        }
    };
    if let Some(cb) = on_auth_url {
        cb(&auth_url);
    }
    if let Err(err) = browser_opener.open_url(&auth_url) {
        return OAuthLoopbackFlowOutcome::Failed {
            message: format!(
                "failed to launch system browser for OAuth2: {err}"
            ),
        };
    }

    let deadline = Instant::now() + callback_timeout;
    let sleep = sleep_until(deadline);
    tokio::pin!(sleep);

    let (winner_tx, mut winner_rx) = mpsc::channel::<WinnerCallback>(1);
    let mut tasks: JoinSet<()> = JoinSet::new();
    let mut accepted_total: usize = 0;

    let winner = loop {
        if accepted_total >= MAX_TOTAL_CALLBACK_CONNS && tasks.is_empty() {
            if let Ok(w) = winner_rx.try_recv() {
                break w;
            }
            drop(listener);
            tracing::warn!(
                provider_id = %config.provider_id,
                stage = "callback_limit",
                accepted_total,
                "OAuth2 loopback callback connection limit reached without valid callback"
            );
            return OAuthLoopbackFlowOutcome::Failed {
                message: format!(
                    "OAuth2 loopback callback exceeded maximum connection limit ({MAX_TOTAL_CALLBACK_CONNS}) without receiving a valid callback"
                ),
            };
        }

        tokio::select! {
            biased;
            () = wait_for_oauth_cancel(&mut cancel_rx) => {
                cancel_rx.take();
                drop(listener);
                tasks.abort_all();
                return OAuthLoopbackFlowOutcome::Cancelled {
                    message: "OAuth2 authorization cancelled by user".to_owned(),
                };
            }
            Some(w) = winner_rx.recv() => {
                break w;
            }
            Some(_) = tasks.join_next(), if !tasks.is_empty() => {}
            accept_res = listener.accept(), if tasks.len() < MAX_CONCURRENT_CALLBACK_CONNS && accepted_total < MAX_TOTAL_CALLBACK_CONNS => {
                match accept_res {
                    Ok((stream, _peer)) => {
                        accepted_total += 1;
                        let tx = winner_tx.clone();
                        let read_budget = CALLBACK_SOCKET_READ_TIMEOUT
                            .min(deadline.saturating_duration_since(Instant::now()));
                        tasks.spawn(async move {
                            handle_callback_connection(stream, tx, read_budget).await;
                        });
                    }
                    Err(err) => {
                        drop(listener);
                        tasks.abort_all();
                        tracing::warn!(
                            provider_id = %config.provider_id,
                            stage = "callback_accept",
                            error = %err,
                            "OAuth2 loopback listener accept error"
                        );
                        return OAuthLoopbackFlowOutcome::Failed {
                            message: format!(
                                "OAuth2 loopback listener accept error: {err}"
                            ),
                        };
                    }
                }
            }
            () = &mut sleep => {
                drop(listener);
                tasks.abort_all();
                return OAuthLoopbackFlowOutcome::Cancelled {
                    message: "OAuth2 authorization timed out before receiving browser callback".to_owned(),
                };
            }
        }
    };

    // Stop accepting new sockets and reject any concurrent callback contenders
    // cleanly with 409 Conflict before aborting lingering speculative sockets.
    winner_rx.close();
    drop(winner_rx);
    drop(winner_tx);
    drop(listener);
    if !tasks.is_empty() {
        let _ = timeout(Duration::from_millis(50), async {
            while tasks.join_next().await.is_some() {}
        })
        .await;
    }
    tasks.abort_all();

    let mut base_secrets = vec![pkce.state(), pkce.code_verifier()];
    if let Some(secret) = config
        .client_secret
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        base_secrets.push(secret);
    }

    match winner {
        WinnerCallback::HeaderTooLarge => {
            tracing::warn!(
                provider_id = %config.provider_id,
                stage = "callback_header",
                "OAuth2 callback request headers exceeded 16 KiB limit"
            );
            OAuthLoopbackFlowOutcome::Failed {
                message:
                    "OAuth2 callback request headers exceeded 16 KiB limit"
                        .to_owned(),
            }
        }
        WinnerCallback::InvalidRequest {
            message,
            mut stream,
        } => {
            write_http_response(
                &mut stream,
                "400 Bad Request",
                CallbackErrorReason::InvalidRequest.html(),
            )
            .await;
            let sanitized =
                sanitize_oauth_diagnostic_text(&message, &base_secrets, 300);
            tracing::warn!(
                provider_id = %config.provider_id,
                stage = "callback_parse",
                error = %sanitized,
                "OAuth2 callback request rejected"
            );
            OAuthLoopbackFlowOutcome::Failed { message: sanitized }
        }
        WinnerCallback::Outcome {
            outcome,
            mut stream,
        } => match outcome {
            OAuthCallbackOutcome::AccessDenied { state, description } => {
                if let Some(cb_state) = state.as_deref()
                    && let Err(err) = verify_oauth_state(pkce.state(), cb_state)
                {
                    write_http_response(
                        &mut stream,
                        "400 Bad Request",
                        CallbackErrorReason::StateMismatch.html(),
                    )
                    .await;
                    let sanitized = sanitize_oauth_diagnostic_text(
                        &err.to_string(),
                        &base_secrets,
                        300,
                    );
                    tracing::warn!(
                        provider_id = %config.provider_id,
                        stage = "callback_state",
                        error = %sanitized,
                        "OAuth2 access_denied callback failed CSRF state check"
                    );
                    return OAuthLoopbackFlowOutcome::Failed {
                        message: sanitized,
                    };
                }
                write_http_response(
                    &mut stream,
                    "400 Bad Request",
                    CALLBACK_CANCELLED_HTML,
                )
                .await;
                let sanitized_desc = description
                    .as_deref()
                    .map(|d| {
                        sanitize_oauth_diagnostic_text(d, &base_secrets, 300)
                    })
                    .filter(|s| !s.is_empty());
                let msg = sanitized_desc.map_or_else(
                    || "OAuth2 authorization was cancelled by user".to_owned(),
                    |d| format!("OAuth2 authorization cancelled: {d}"),
                );
                OAuthLoopbackFlowOutcome::Cancelled { message: msg }
            }
            OAuthCallbackOutcome::ProviderError {
                error,
                state,
                description,
            } => {
                if let Some(cb_state) = state.as_deref()
                    && let Err(err) = verify_oauth_state(pkce.state(), cb_state)
                {
                    write_http_response(
                        &mut stream,
                        "400 Bad Request",
                        CallbackErrorReason::StateMismatch.html(),
                    )
                    .await;
                    let sanitized = sanitize_oauth_diagnostic_text(
                        &err.to_string(),
                        &base_secrets,
                        300,
                    );
                    tracing::warn!(
                        provider_id = %config.provider_id,
                        stage = "callback_state",
                        error = %sanitized,
                        "OAuth2 provider error callback failed CSRF state check"
                    );
                    return OAuthLoopbackFlowOutcome::Failed {
                        message: sanitized,
                    };
                }
                write_http_response(
                    &mut stream,
                    "400 Bad Request",
                    CallbackErrorReason::ProviderRejected.html(),
                )
                .await;
                let safe_error =
                    sanitize_oauth_diagnostic_text(&error, &base_secrets, 64);
                let safe_error = if safe_error.is_empty() {
                    "unknown_error".to_owned()
                } else {
                    safe_error
                };
                let sanitized_desc = description
                    .as_deref()
                    .map(|d| {
                        sanitize_oauth_diagnostic_text(d, &base_secrets, 300)
                    })
                    .filter(|s| !s.is_empty());
                let msg = sanitized_desc.map_or_else(
                    || {
                        format!(
                            "OAuth2 provider rejected authorization: {safe_error}"
                        )
                    },
                    |d| format!("OAuth2 provider error ({safe_error}): {d}"),
                );
                tracing::warn!(
                    provider_id = %config.provider_id,
                    stage = "callback_provider_error",
                    error = %msg,
                    "OAuth2 provider returned authorization error"
                );
                OAuthLoopbackFlowOutcome::Failed { message: msg }
            }
            OAuthCallbackOutcome::Code { code, state } => {
                if let Err(err) = verify_oauth_state(pkce.state(), &state) {
                    write_http_response(
                        &mut stream,
                        "400 Bad Request",
                        CallbackErrorReason::StateMismatch.html(),
                    )
                    .await;
                    let sanitized = sanitize_oauth_diagnostic_text(
                        &err.to_string(),
                        &base_secrets,
                        300,
                    );
                    tracing::warn!(
                        provider_id = %config.provider_id,
                        stage = "callback_state",
                        error = %sanitized,
                        "OAuth2 code callback failed CSRF state check"
                    );
                    return OAuthLoopbackFlowOutcome::Failed {
                        message: sanitized,
                    };
                }

                match exchange_authorization_code_with_id_token(
                    client,
                    config,
                    &pkce,
                    &code,
                    unix_now_secs(),
                )
                .await
                {
                    Ok((tokens, id_email)) => {
                        write_http_response(
                            &mut stream,
                            "200 OK",
                            CALLBACK_SUCCESS_HTML,
                        )
                        .await;
                        OAuthLoopbackFlowOutcome::Authorized {
                            tokens,
                            email: id_email.or_else(|| {
                                login_hint
                                    .map(str::trim)
                                    .filter(|s| {
                                        !s.is_empty() && s.contains('@')
                                    })
                                    .map(str::to_owned)
                            }),
                            redirect_uri: config.redirect_uri.clone(),
                        }
                    }
                    Err(err) => {
                        write_http_response(
                            &mut stream,
                            "400 Bad Request",
                            CallbackErrorReason::TokenExchangeFailed.html(),
                        )
                        .await;
                        base_secrets.push(code.trim());
                        let sanitized = sanitize_oauth_diagnostic_text(
                            &err.to_string(),
                            &base_secrets,
                            400,
                        );
                        tracing::warn!(
                            provider_id = %config.provider_id,
                            stage = "token_exchange",
                            error = %sanitized,
                            "OAuth2 authorization code exchange failed"
                        );
                        OAuthLoopbackFlowOutcome::Failed { message: sanitized }
                    }
                }
            }
        },
    }
}

enum WinnerCallback {
    Outcome {
        outcome: OAuthCallbackOutcome,
        stream: TcpStream,
    },
    InvalidRequest {
        message: String,
        stream: TcpStream,
    },
    HeaderTooLarge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CallbackErrorReason {
    InvalidRequest,
    StateMismatch,
    ProviderRejected,
    TokenExchangeFailed,
    HeaderTooLarge,
    Conflict,
}

impl CallbackErrorReason {
    const fn html(self) -> &'static str {
        match self {
            Self::InvalidRequest => CALLBACK_INVALID_REQUEST_HTML,
            Self::StateMismatch => CALLBACK_STATE_MISMATCH_HTML,
            Self::ProviderRejected => CALLBACK_PROVIDER_REJECTED_HTML,
            Self::TokenExchangeFailed => CALLBACK_ERROR_HTML,
            Self::HeaderTooLarge => CALLBACK_HEADER_TOO_LARGE_HTML,
            Self::Conflict => CALLBACK_CONFLICT_HTML,
        }
    }
}

enum CallbackHeaderRead {
    EmptyOrClosed,
    HeaderTooLarge,
    RequestLine(String),
}

async fn handle_callback_connection(
    mut stream: TcpStream,
    winner_tx: mpsc::Sender<WinnerCallback>,
    read_budget: Duration,
) {
    let request_line =
        match read_http_callback_headers(&mut stream, read_budget).await {
            CallbackHeaderRead::EmptyOrClosed => return,
            CallbackHeaderRead::HeaderTooLarge => {
                write_http_response_and_drain(
                    &mut stream,
                    "431 Request Header Fields Too Large",
                    CallbackErrorReason::HeaderTooLarge.html(),
                )
                .await;
                let _ = winner_tx.try_send(WinnerCallback::HeaderTooLarge);
                return;
            }
            CallbackHeaderRead::RequestLine(line) => line,
        };

    match parse_oauth_callback_request_line(&request_line) {
        Ok(Some(outcome)) => {
            if let Err(
                TrySendError::Full(WinnerCallback::Outcome {
                    mut stream, ..
                })
                | TrySendError::Closed(WinnerCallback::Outcome {
                    mut stream,
                    ..
                }),
            ) =
                winner_tx.try_send(WinnerCallback::Outcome { outcome, stream })
            {
                write_http_response(
                    &mut stream,
                    "409 Conflict",
                    CallbackErrorReason::Conflict.html(),
                )
                .await;
            }
        }
        Ok(None) => {
            write_http_response(&mut stream, "404 Not Found", "Not Found")
                .await;
        }
        Err(err) => {
            if let Err(
                TrySendError::Full(WinnerCallback::InvalidRequest {
                    mut stream,
                    ..
                })
                | TrySendError::Closed(WinnerCallback::InvalidRequest {
                    mut stream,
                    ..
                }),
            ) = winner_tx.try_send(WinnerCallback::InvalidRequest {
                message: err.to_string(),
                stream,
            }) {
                write_http_response(
                    &mut stream,
                    "409 Conflict",
                    CallbackErrorReason::Conflict.html(),
                )
                .await;
            }
        }
    }
}

const CALLBACK_SUCCESS_HTML: &str = "<!doctype html><html><body style=\"font-family:system-ui,sans-serif;padding:2rem\"><h2>Tuulik authorization complete</h2><p>You may now close this browser window and return to Tuulik.</p></body></html>";
const CALLBACK_CANCELLED_HTML: &str = "<!doctype html><html><body style=\"font-family:system-ui,sans-serif;padding:2rem\"><h2>Authorization cancelled</h2><p>You cancelled sign-in. You may close this browser window.</p></body></html>";
const CALLBACK_ERROR_HTML: &str = "<!doctype html><html><body style=\"font-family:system-ui,sans-serif;padding:2rem\"><h2>Authorization failed</h2><p>Tuulik could not complete OAuth2 token exchange. Return to the app for details.</p></body></html>";
const CALLBACK_INVALID_REQUEST_HTML: &str = "<!doctype html><html><body style=\"font-family:system-ui,sans-serif;padding:2rem\"><h2>Invalid callback request</h2><p>Tuulik received an invalid OAuth2 callback. Return to the app and try again.</p></body></html>";
const CALLBACK_STATE_MISMATCH_HTML: &str = "<!doctype html><html><body style=\"font-family:system-ui,sans-serif;padding:2rem\"><h2>Authorization verification failed</h2><p>The OAuth2 session state did not match. Return to Tuulik to start a fresh sign-in.</p></body></html>";
const CALLBACK_PROVIDER_REJECTED_HTML: &str = "<!doctype html><html><body style=\"font-family:system-ui,sans-serif;padding:2rem\"><h2>Authorization rejected</h2><p>The mail provider rejected this OAuth2 request. Return to Tuulik for details.</p></body></html>";
const CALLBACK_HEADER_TOO_LARGE_HTML: &str = "<!doctype html><html><body style=\"font-family:system-ui,sans-serif;padding:2rem\"><h2>Request headers too large</h2><p>The browser callback exceeded the local header size limit. Return to Tuulik for details.</p></body></html>";
const CALLBACK_CONFLICT_HTML: &str = "<!doctype html><html><body style=\"font-family:system-ui,sans-serif;padding:2rem\"><h2>Duplicate callback ignored</h2><p>Another OAuth2 callback is already being processed. You may close this window and return to Tuulik.</p></body></html>";

async fn read_http_callback_headers(
    stream: &mut TcpStream,
    budget: Duration,
) -> CallbackHeaderRead {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0_u8; 2048];
    let deadline = Instant::now() + budget;
    loop {
        let now = Instant::now();
        if now >= deadline {
            return CallbackHeaderRead::EmptyOrClosed;
        }
        let read_res = timeout(
            deadline.saturating_duration_since(now),
            stream.read(&mut chunk),
        )
        .await;
        match read_res {
            Ok(Ok(0)) => break,
            Ok(Ok(n)) => {
                if buf.len().saturating_add(n) > MAX_CALLBACK_REQUEST_BYTES {
                    return CallbackHeaderRead::HeaderTooLarge;
                }
                if let Some(slice) = chunk.get(..n) {
                    buf.extend_from_slice(slice);
                }
                if buf.windows(4).any(|w| w == b"\r\n\r\n")
                    || buf.windows(2).any(|w| w == b"\n\n")
                {
                    break;
                }
            }
            Ok(Err(_)) | Err(_) => return CallbackHeaderRead::EmptyOrClosed,
        }
    }
    if buf.is_empty() {
        return CallbackHeaderRead::EmptyOrClosed;
    }
    let text = String::from_utf8_lossy(&buf);
    let Some(line) = text.lines().next().map(str::trim) else {
        return CallbackHeaderRead::EmptyOrClosed;
    };
    if line.is_empty() {
        CallbackHeaderRead::EmptyOrClosed
    } else {
        CallbackHeaderRead::RequestLine(line.to_owned())
    }
}

async fn write_http_response(stream: &mut TcpStream, status: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: text/html; charset=utf-8\r\n\
         Cache-Control: no-store\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes()).await;
    let _ = stream.flush().await;
    let _ = stream.shutdown().await;
}

/// Send an HTTP error response and perform a short bounded drain of unread
/// peer bytes after half-closing the write side so the OS TCP stack does not
/// emit a `RST` that discards the response before the browser reads it.
async fn write_http_response_and_drain(
    stream: &mut TcpStream,
    status: &str,
    body: &str,
) {
    write_http_response(stream, status, body).await;
    let mut discard = [0_u8; 4096];
    let mut drained: usize = 0;
    let drain_deadline = Instant::now() + Duration::from_millis(100);
    while drained < 64 * 1024 {
        let remaining =
            drain_deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match timeout(remaining, stream.read(&mut discard)).await {
            Ok(Ok(0) | Err(_)) | Err(_) => break,
            Ok(Ok(n)) => drained = drained.saturating_add(n),
        }
    }
}

fn unix_now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs().cast_signed())
}

#[cfg(test)]
mod chunked_tests {
    use super::decode_chunked_body;

    #[test]
    fn chunked_decoder_requires_zero_terminator_and_accepts_valid_stream() {
        let valid = b"5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
        let decoded = decode_chunked_body(valid).expect("valid chunked");
        assert_eq!(decoded, b"hello world");

        let truncated = b"5\r\nhello\r\n";
        assert!(
            decode_chunked_body(truncated).is_err(),
            "truncated chunked response without 0 terminator must fail"
        );
    }
}
