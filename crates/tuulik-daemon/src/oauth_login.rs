//! Desktop `OAuth2` PKCE loopback authorization runner (`start_oauth_login`,
//! Polish Sprint Contract #7) with tri-platform `BrowserOpenPlan` parity.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use tuulik_core::{
    AuthMode, OAuthLoginStatus, StartOAuthLoginRequest,
    StartOAuthLoginResponseDto,
};
use tuulik_mail::{
    BrowserOpener, DEFAULT_OAUTH_CALLBACK_TIMEOUT, MailError, OAuthHttpClient,
    OAuthLoopbackFlowOutcome, OAuthProviderConfig, ProviderRegistry,
    RustlsOAuthHttpClient, StoredOAuthBundle, run_oauth_pkce_loopback_flow,
    sanitize_oauth_diagnostic_text,
};

use crate::platform::DesktopOs;
use crate::sync_runner::format_unix_rfc3339;

/// Boxed future yielding [`StartOAuthLoginResponseDto`].
pub type BoxOAuthLoginFuture<'a> =
    Pin<Box<dyn Future<Output = StartOAuthLoginResponseDto> + Send + 'a>>;

/// Pluggable lookup closure for environment-injected `OAuth2` client IDs/secrets.
pub type EnvVarReader = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// Pluggable `OAuth2` PKCE interactive login runner used by
/// [`crate::ipc::IpcDispatcher`].
pub trait OAuthLoginRunner: Send + Sync + fmt::Debug {
    fn start_oauth_login<'a>(
        &'a self,
        req: &'a StartOAuthLoginRequest,
    ) -> BoxOAuthLoginFuture<'a>;
}

/// Tri-platform deterministic system browser launch plan (compiles and is unit
/// tested on all host OSes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserOpenPlan {
    pub os: DesktopOs,
    pub program: String,
    pub args: Vec<String>,
}

impl BrowserOpenPlan {
    /// Construct a safe browser invocation command for `os` after validating
    /// `url` scheme (`https://` or loopback `http://127.0.0.1`) and control bytes.
    pub fn for_os(os: DesktopOs, url: &str) -> Result<Self, MailError> {
        let trimmed = url.trim();
        if trimmed.is_empty()
            || trimmed.chars().any(char::is_whitespace)
            || trimmed.chars().any(char::is_control)
        {
            return Err(MailError::OAuth(
                "refusing browser launch for malformed OAuth URL".to_owned(),
            ));
        }
        let parsed = url::Url::parse(trimmed).map_err(|err| {
            MailError::OAuth(format!(
                "refusing browser launch for malformed OAuth URL: {err}"
            ))
        })?;
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err(MailError::OAuth(
                "refusing browser launch for OAuth URL with userinfo"
                    .to_owned(),
            ));
        }
        let allowed = match parsed.scheme() {
            "https" => parsed.host().is_some(),
            "http" => {
                matches!(
                    parsed.host(),
                    Some(url::Host::Ipv4(ip)) if ip.is_loopback()
                ) || matches!(
                    parsed.host(),
                    Some(url::Host::Ipv6(ip)) if ip.is_loopback()
                )
            }
            _ => false,
        };
        if !allowed {
            return Err(MailError::OAuth(
                "OAuth2 authorization URL must use https or loopback IP http"
                    .to_owned(),
            ));
        }

        let (program, args) = match os {
            DesktopOs::MacOs => ("open".to_owned(), vec![trimmed.to_owned()]),
            DesktopOs::Linux => {
                ("xdg-open".to_owned(), vec![trimmed.to_owned()])
            }
            DesktopOs::Windows => (
                "rundll32".to_owned(),
                vec![
                    "url.dll,FileProtocolHandler".to_owned(),
                    trimmed.to_owned(),
                ],
            ),
        };
        Ok(Self { os, program, args })
    }
}

/// Production [`BrowserOpener`] launching the OS default web browser without
/// blocking the daemon thread.
#[derive(Clone, Copy, Debug)]
pub struct OsBrowserOpener {
    os: DesktopOs,
}

impl Default for OsBrowserOpener {
    fn default() -> Self {
        Self::new(DesktopOs::current())
    }
}

impl OsBrowserOpener {
    pub const fn new(os: DesktopOs) -> Self {
        Self { os }
    }
}

impl BrowserOpener for OsBrowserOpener {
    fn open_url(&self, url: &str) -> Result<(), MailError> {
        let plan = BrowserOpenPlan::for_os(self.os, url)?;
        let mut child = Command::new(&plan.program)
            .args(&plan.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| {
                MailError::OAuth(format!(
                    "failed spawning `{}` for OAuth2 browser login: {err}",
                    plan.program
                ))
            })?;

        // Reap exit status in a background thread so browser launchers (e.g.
        // `open` / `xdg-open`) never leave `<defunct>` zombies on Unix.
        let _ = std::thread::Builder::new()
            .name("tuulik-browser-reaper".to_owned())
            .spawn(move || {
                let _ = child.wait();
            });
        Ok(())
    }
}

/// Production [`OAuthLoginRunner`] binding a `127.0.0.1:0` PKCE callback
/// server, opening the system browser, and exchanging the authorization code.
#[derive(Clone)]
pub struct LiveOAuthLoginRunner {
    http: Arc<dyn OAuthHttpClient>,
    browser_opener: Arc<dyn BrowserOpener>,
    callback_timeout: Duration,
    env_reader: EnvVarReader,
}

impl fmt::Debug for LiveOAuthLoginRunner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LiveOAuthLoginRunner")
            .field("callback_timeout", &self.callback_timeout)
            .finish_non_exhaustive()
    }
}

impl Default for LiveOAuthLoginRunner {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveOAuthLoginRunner {
    pub fn new() -> Self {
        Self {
            http: Arc::new(RustlsOAuthHttpClient),
            browser_opener: Arc::new(OsBrowserOpener::default()),
            callback_timeout: DEFAULT_OAUTH_CALLBACK_TIMEOUT,
            env_reader: Arc::new(|key| std::env::var(key).ok()),
        }
    }

    #[must_use]
    pub fn with_components(
        http: Arc<dyn OAuthHttpClient>,
        browser_opener: Arc<dyn BrowserOpener>,
        callback_timeout: Duration,
        env_reader: EnvVarReader,
    ) -> Self {
        Self {
            http,
            browser_opener,
            callback_timeout: callback_timeout.max(Duration::from_millis(20)),
            env_reader,
        }
    }

    pub async fn start_oauth_login_async(
        &self,
        req: &StartOAuthLoginRequest,
    ) -> StartOAuthLoginResponseDto {
        let provider_id = req.provider_id.trim();
        if provider_id.is_empty() {
            return failed_response("providerId must not be empty".to_owned());
        }

        let Some(env_prefix) = oauth_provider_env_prefix(provider_id) else {
            return failed_response(format!(
                "OAuth2 PKCE login is not supported for provider `{provider_id}`"
            ));
        };

        let custom_client_id =
            resolve_non_empty(req.client_id_override.as_deref(), None);

        let (client_id, client_secret) = if let Some(override_id) =
            custom_client_id
        {
            // When a BYO Client ID override is provided, never fall back to
            // `TUULIK_OAUTH_<ENV>_CLIENT_SECRET` to avoid mixing a user's
            // custom Client ID with an unrelated environment secret.
            let override_secret =
                resolve_non_empty(req.client_secret_override.as_deref(), None);
            (override_id, override_secret)
        } else {
            let Some(env_client_id) = resolve_non_empty(
                (self.env_reader)(&format!(
                    "TUULIK_OAUTH_{env_prefix}_CLIENT_ID"
                ))
                .as_deref(),
                None,
            ) else {
                return StartOAuthLoginResponseDto {
                    status: OAuthLoginStatus::ClientIdRequired,
                    email: None,
                    access_token_expires_at: None,
                    token_payload_json: None,
                    message: format!(
                        "No OAuth2 Client ID is configured for `{provider_id}`. Enter a custom Client ID to sign in via browser."
                    ),
                };
            };
            let env_secret = resolve_non_empty(
                req.client_secret_override.as_deref(),
                (self.env_reader)(&format!(
                    "TUULIK_OAUTH_{env_prefix}_CLIENT_SECRET"
                ))
                .as_deref(),
            );
            (env_client_id, env_secret)
        };

        let outcome = run_oauth_pkce_loopback_flow(
            self.http.as_ref(),
            self.browser_opener.as_ref(),
            provider_id,
            &client_id,
            client_secret.clone(),
            req.email_hint.as_deref(),
            self.callback_timeout,
        )
        .await;

        match outcome {
            OAuthLoopbackFlowOutcome::Authorized {
                tokens,
                email,
                redirect_uri,
            } => {
                let expires_at = format_unix_rfc3339(tokens.expires_at_epoch);
                let token_url = OAuthProviderConfig::for_provider(
                    provider_id,
                    &client_id,
                    client_secret.clone(),
                    &redirect_uri,
                )
                .map(|cfg| cfg.token_url.clone());
                let bundle = StoredOAuthBundle {
                    tokens,
                    client_id: Some(client_id),
                    client_secret,
                    token_url,
                    redirect_uri: Some(redirect_uri),
                    provider_id: Some(provider_id.to_owned()),
                };
                match serde_json::to_string(&bundle) {
                    Ok(payload_json) => StartOAuthLoginResponseDto {
                        status: OAuthLoginStatus::Authorized,
                        email,
                        access_token_expires_at: Some(expires_at),
                        token_payload_json: Some(payload_json),
                        message: format!(
                            "OAuth2 authorization completed for `{provider_id}`"
                        ),
                    },
                    Err(err) => {
                        let known_secrets: Vec<&str> = bundle
                            .client_secret
                            .as_deref()
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect();
                        let safe = sanitize_oauth_diagnostic_text(
                            &format!(
                                "failed serializing OAuth2 token payload: {err}"
                            ),
                            &known_secrets,
                            400,
                        );
                        tracing::warn!(
                            provider_id = %provider_id,
                            stage = "serialize_token_bundle",
                            error = %safe,
                            "OAuth2 login failed serializing token bundle"
                        );
                        failed_response(safe)
                    }
                }
            }
            OAuthLoopbackFlowOutcome::Cancelled { message } => {
                let known_secrets: Vec<&str> = client_secret
                    .as_deref()
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect();
                let safe = sanitize_oauth_diagnostic_text(
                    &message,
                    &known_secrets,
                    400,
                );
                StartOAuthLoginResponseDto {
                    status: OAuthLoginStatus::Cancelled,
                    email: None,
                    access_token_expires_at: None,
                    token_payload_json: None,
                    message: safe,
                }
            }
            OAuthLoopbackFlowOutcome::Failed { message } => {
                let known_secrets: Vec<&str> = client_secret
                    .as_deref()
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect();
                let safe = sanitize_oauth_diagnostic_text(
                    &message,
                    &known_secrets,
                    400,
                );
                tracing::warn!(
                    provider_id = %provider_id,
                    stage = "oauth_login",
                    error = %safe,
                    "OAuth2 browser login failed"
                );
                failed_response(safe)
            }
        }
    }
}

impl OAuthLoginRunner for LiveOAuthLoginRunner {
    fn start_oauth_login<'a>(
        &'a self,
        req: &'a StartOAuthLoginRequest,
    ) -> BoxOAuthLoginFuture<'a> {
        Box::pin(self.start_oauth_login_async(req))
    }
}

fn oauth_provider_env_prefix(provider_id: &str) -> Option<&'static str> {
    let profile = ProviderRegistry::by_id(provider_id)?;
    if !profile.auth_modes.contains(&AuthMode::Oauth2Pkce) {
        return None;
    }
    match profile.id {
        "gmail" => Some("GMAIL"),
        "outlook" => Some("OUTLOOK"),
        "yahoo" => Some("YAHOO"),
        "feishu" => Some("FEISHU"),
        "lark" => Some("LARK"),
        _ => None,
    }
}

fn resolve_non_empty(
    primary: Option<&str>,
    fallback: Option<&str>,
) -> Option<String> {
    primary
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            fallback
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        })
}

const fn failed_response(message: String) -> StartOAuthLoginResponseDto {
    StartOAuthLoginResponseDto {
        status: OAuthLoginStatus::Failed,
        email: None,
        access_token_expires_at: None,
        token_payload_json: None,
        message,
    }
}
