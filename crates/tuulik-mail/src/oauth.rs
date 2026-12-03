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
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{Mutex, watch};
use tokio::time::timeout;
use tokio_rustls::TlsConnector;
use tuulik_core::{
    LazyCredentialStore, MAIL_CREDENTIAL_SERVICE, SecretString, SyncStatus,
};
use url::Url;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::error::MailError;

/// Default refresh safety window: refresh access tokens 5 minutes before
/// expiry.
pub const DEFAULT_REFRESH_MARGIN_SECS: i64 = 300;

/// Maximum allowed `OAuth2` token response body size (`256 KiB`).
const MAX_OAUTH_RESPONSE_BYTES: usize = 256 * 1024;

/// Default network timeout for `OAuth2` token endpoint requests.
const OAUTH_HTTP_TIMEOUT: Duration = Duration::from_secs(15);

/// Built-in or BYO `OAuth2` endpoint configuration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OAuthProviderConfig {
    pub provider_id: String,
    pub client_id: String,
    pub auth_url: String,
    pub token_url: String,
    pub redirect_uri: String,
    pub scopes: Vec<String>,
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
            auth_url: "https://accounts.google.com/o/oauth2/v2/auth".to_owned(),
            token_url: "https://oauth2.googleapis.com/token".to_owned(),
            redirect_uri: redirect_uri.into(),
            scopes: vec!["https://mail.google.com/".to_owned()],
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
            ],
        }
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
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredOAuthBundle {
    #[serde(flatten)]
    pub tokens: OAuthTokenSet,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirect_uri: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_id: Option<String>,
}

impl fmt::Debug for StoredOAuthBundle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredOAuthBundle")
            .field("tokens", &self.tokens)
            .field("client_id", &self.client_id)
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

        if let Some(token_url) = self
            .token_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let mut base = match provider_id {
                "gmail" => OAuthProviderConfig::gmail(client_id, redirect_uri),
                "outlook" => {
                    OAuthProviderConfig::outlook(client_id, redirect_uri)
                }
                other => OAuthProviderConfig {
                    provider_id: other.to_owned(),
                    client_id: client_id.to_owned(),
                    auth_url: token_url.to_owned(),
                    token_url: token_url.to_owned(),
                    redirect_uri: redirect_uri.to_owned(),
                    scopes: Vec::new(),
                },
            };
            token_url.clone_into(&mut base.token_url);
            return Some(base);
        }

        match provider_id {
            "gmail" => {
                Some(OAuthProviderConfig::gmail(client_id, redirect_uri))
            }
            "outlook" => {
                Some(OAuthProviderConfig::outlook(client_id, redirect_uri))
            }
            _ => None,
        }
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
            let parsed = Url::parse(url).map_err(|err| {
                MailError::OAuth(format!("invalid token_url: {err}"))
            })?;
            if parsed.scheme() != "https" {
                return Err(MailError::OAuth(
                    "OAuth2 token_url must use https".to_owned(),
                ));
            }
            let host = parsed.host_str().ok_or_else(|| {
                MailError::OAuth("OAuth2 token_url missing host".to_owned())
            })?;
            let port = parsed.port_or_known_default().unwrap_or(443);
            let mut path_and_query = parsed.path().to_owned();
            if let Some(q) = parsed.query() {
                path_and_query.push('?');
                path_and_query.push_str(q);
            }

            let encoded_body: Zeroizing<String> = {
                let mut ser =
                    url::form_urlencoded::Serializer::new(String::new());
                for (k, v) in form_fields {
                    ser.append_pair(k, v);
                }
                Zeroizing::new(ser.finish())
            };

            let connector = build_rustls_connector()?;
            let server_name =
                ServerName::try_from(host.to_owned()).map_err(|err| {
                    MailError::Transport(format!(
                        "invalid TLS host `{host}`: {err}"
                    ))
                })?;

            let tcp =
                timeout(OAUTH_HTTP_TIMEOUT, TcpStream::connect((host, port)))
                    .await
                    .map_err(|_| {
                        MailError::Transport(
                            "OAuth2 TCP connect timed out".to_owned(),
                        )
                    })??;
            let mut tls = timeout(
                OAUTH_HTTP_TIMEOUT,
                connector.connect(server_name, tcp),
            )
            .await
            .map_err(|_| {
                MailError::Transport(
                    "OAuth2 TLS handshake timed out".to_owned(),
                )
            })??;

            let request = Zeroizing::new(format!(
                "POST {path_and_query} HTTP/1.1\r\n\
                 Host: {host}\r\n\
                 User-Agent: Tuulik/{}\r\n\
                 Content-Type: application/x-www-form-urlencoded\r\n\
                 Accept: application/json\r\n\
                 Connection: close\r\n\
                 Content-Length: {}\r\n\r\n{}",
                env!("CARGO_PKG_VERSION"),
                encoded_body.len(),
                encoded_body.as_str()
            ));
            timeout(OAUTH_HTTP_TIMEOUT, tls.write_all(request.as_bytes()))
                .await
                .map_err(|_| {
                    MailError::Transport(
                        "OAuth2 request write timed out".to_owned(),
                    )
                })??;
            timeout(OAUTH_HTTP_TIMEOUT, tls.flush()).await.map_err(
                |_| MailError::Transport("OAuth2 flush timed out".to_owned()),
            )??;

            let mut raw = Vec::new();
            let mut buf = [0_u8; 4096];
            loop {
                let n = timeout(OAUTH_HTTP_TIMEOUT, tls.read(&mut buf))
                    .await
                    .map_err(|_| {
                        MailError::Transport(
                            "OAuth2 response read timed out".to_owned(),
                        )
                    })??;
                if n == 0 {
                    break;
                }
                if raw.len().saturating_add(n) > MAX_OAUTH_RESPONSE_BYTES {
                    return Err(MailError::Protocol(
                        "OAuth2 token response exceeded 256 KiB ceiling"
                            .to_owned(),
                    ));
                }
                raw.extend_from_slice(&buf[..n]);
            }

            parse_http1_response(&raw)
        })
    }
}

pub(crate) fn build_rustls_connector() -> Result<TlsConnector, MailError> {
    let mut root_store = RootCertStore::empty();
    root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|err| MailError::Transport(format!("rustls config error: {err}")))?
    .with_root_certificates(root_store)
    .with_no_client_auth();
    Ok(TlsConnector::from(Arc::new(config)))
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
    let header_str = std::str::from_utf8(&raw[..split]).map_err(|_| {
        MailError::Protocol(
            "non-UTF-8 HTTP headers from OAuth2 server".to_owned(),
        )
    })?;
    let body_bytes = &raw[split + 4..];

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

    let is_chunked = lines.any(|line| {
        line.split_once(':').is_some_and(|(k, v)| {
            k.trim().eq_ignore_ascii_case("transfer-encoding")
                && v.to_ascii_lowercase().contains("chunked")
        })
    });

    let decoded = if is_chunked {
        decode_chunked_body(body_bytes)?
    } else {
        body_bytes.to_vec()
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
        let size_line = std::str::from_utf8(&input[..crlf]).map_err(|_| {
            MailError::Protocol("invalid chunk size line".to_owned())
        })?;
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16).map_err(|_| {
            MailError::Protocol(format!("invalid chunk hex size `{size_hex}`"))
        })?;
        input = &input[crlf + 2..];
        if size == 0 {
            saw_terminator = true;
            break;
        }
        if input.len() < size {
            return Err(MailError::Protocol("truncated HTTP chunk".to_owned()));
        }
        out.extend_from_slice(&input[..size]);
        input = &input[size..];
        if input.starts_with(b"\r\n") {
            input = &input[2..];
        } else {
            return Err(MailError::Protocol(
                "missing CRLF after HTTP chunk payload".to_owned(),
            ));
        }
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
    if authorization_code.trim().is_empty() {
        return Err(MailError::OAuth(
            "authorization code must not be empty".to_owned(),
        ));
    }
    let form = vec![
        ("grant_type".to_owned(), "authorization_code".to_owned()),
        ("client_id".to_owned(), config.client_id.clone()),
        ("code".to_owned(), authorization_code.trim().to_owned()),
        ("redirect_uri".to_owned(), config.redirect_uri.clone()),
        ("code_verifier".to_owned(), pkce.code_verifier().to_owned()),
    ];
    let resp = client.post_form(&config.token_url, &form).await?;
    parse_token_response(&resp, None, now_epoch, &config.provider_id)
}

fn parse_token_response(
    resp: &OAuthHttpResponse,
    previous_refresh_token: Option<&str>,
    now_epoch: i64,
    account_id: &str,
) -> Result<OAuthTokenSet, MailError> {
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
        return Ok(OAuthTokenSet {
            access_token: parsed.access_token,
            refresh_token,
            expires_at_epoch: now_epoch.saturating_add(expires_in),
            token_type: parsed
                .token_type
                .unwrap_or_else(|| "Bearer".to_owned()),
            scope: parsed.scope,
        });
    }

    let err_payload =
        serde_json::from_str::<RawOAuthErrorResponse>(&resp.body).ok();
    let code = err_payload
        .as_ref()
        .and_then(|e| e.error.as_deref())
        .unwrap_or("");
    let desc = err_payload
        .as_ref()
        .and_then(|e| e.error_description.as_deref())
        .unwrap_or("");

    if is_terminal_auth_error(resp.status, code) {
        return Err(MailError::AuthExpired(account_id.to_owned()));
    }

    Err(MailError::OAuth(format!(
        "token endpoint HTTP {} ({code}: {desc})",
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
        Ok(Some(parsed.tokens))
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

        let form = vec![
            ("grant_type".to_owned(), "refresh_token".to_owned()),
            ("client_id".to_owned(), config.client_id.clone()),
            ("refresh_token".to_owned(), refresh_token.to_owned()),
        ];

        let resp = match self.http.post_form(&config.token_url, &form).await {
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

        match parse_token_response(&resp, Some(refresh_token), now, account_id)
        {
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
