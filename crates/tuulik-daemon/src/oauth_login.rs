//! Desktop `OAuth2` PKCE loopback authorization runner (`start_oauth_login`,
//! Polish Sprint Contract #7) with tri-platform `BrowserOpenPlan` parity.

use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::oneshot;
use tuulik_core::{
    OAuthLoginStatus, StartOAuthLoginRequest, StartOAuthLoginResponseDto,
};
use tuulik_mail::{
    BrowserOpener, BuiltinOAuthClientCredentials,
    DEFAULT_OAUTH_CALLBACK_TIMEOUT, MailError, OAuthCredentialResolutionError,
    OAuthHttpClient, OAuthLoopbackFlowOutcome, OAuthProviderConfig,
    RustlsOAuthHttpClient, StoredOAuthBundle, builtin_oauth_credentials,
    resolve_oauth_client_credentials, run_oauth_pkce_loopback_flow_with_hooks,
    sanitize_oauth_diagnostic_text,
};

use crate::platform::DesktopOs;
use crate::sync_runner::format_unix_rfc3339;
use crate::sync_supervisor::{DaemonEvent, DaemonEventBus};

/// Boxed future yielding [`StartOAuthLoginResponseDto`].
pub type BoxOAuthLoginFuture<'a> =
    Pin<Box<dyn Future<Output = StartOAuthLoginResponseDto> + Send + 'a>>;

/// Pluggable lookup closure for environment-injected `OAuth2` client IDs/secrets.
pub type EnvVarReader = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// Pluggable lookup closure for compile-time built-in `OAuth2` credentials.
pub type BuiltinCredentialReader =
    Arc<dyn Fn(&str) -> Option<BuiltinOAuthClientCredentials> + Send + Sync>;

/// Pluggable `OAuth2` PKCE interactive login runner used by
/// [`crate::ipc::IpcDispatcher`].
pub trait OAuthLoginRunner: Send + Sync + fmt::Debug {
    fn start_oauth_login<'a>(
        &'a self,
        req: &'a StartOAuthLoginRequest,
    ) -> BoxOAuthLoginFuture<'a>;

    fn start_oauth_login_with_events<'a>(
        &'a self,
        req: &'a StartOAuthLoginRequest,
        _event_bus: Option<&'a DaemonEventBus>,
    ) -> BoxOAuthLoginFuture<'a> {
        self.start_oauth_login(req)
    }

    fn cancel_oauth_login(&self, _session_id: &str) -> bool {
        false
    }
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

    /// Construct a safe browser/OS handler invocation command for a user-triggered
    /// external link (`http://`, `https://`, or `mailto:` with no control chars).
    pub fn for_external_url(os: DesktopOs, url: &str) -> Result<Self, String> {
        let trimmed = url.trim();
        if trimmed.is_empty()
            || trimmed.chars().any(char::is_whitespace)
            || trimmed.chars().any(char::is_control)
        {
            return Err("invalid external URL".to_owned());
        }
        let parsed = url::Url::parse(trimmed)
            .map_err(|err| format!("invalid external URL: {err}"))?;
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err("external URL must not contain userinfo".to_owned());
        }
        let allowed = match parsed.scheme() {
            "http" | "https" => parsed.host().is_some(),
            "mailto" => !parsed.path().is_empty() || parsed.query().is_some(),
            _ => false,
        };
        if !allowed {
            return Err(
                "external URL must use http, https, or mailto".to_owned()
            );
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

    /// Open a validated `http://`, `https://`, or `mailto:` external URL in
    /// the OS default browser or mail handler without blocking.
    pub fn open_external_url(&self, url: &str) -> Result<(), String> {
        let plan = BrowserOpenPlan::for_external_url(self.os, url)?;
        let mut child = Command::new(&plan.program)
            .args(&plan.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| {
                format!(
                    "failed spawning `{}` to open external URL: {err}",
                    plan.program
                )
            })?;

        let _ = std::thread::Builder::new()
            .name("tuulik-external-url-reaper".to_owned())
            .spawn(move || {
                let _ = child.wait();
            });
        Ok(())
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
struct NoopBrowserOpener;

impl BrowserOpener for NoopBrowserOpener {
    fn open_url(&self, _url: &str) -> Result<(), MailError> {
        Ok(())
    }
}

/// Interactive desktop `OAuth2` PKCE login runner binding a loopback callback
/// server, opening the system browser, and exchanging the authorization code.
#[derive(Clone)]
pub struct LiveOAuthLoginRunner {
    http: Arc<dyn OAuthHttpClient>,
    browser_opener: Arc<dyn BrowserOpener>,
    callback_timeout: Duration,
    env_reader: EnvVarReader,
    builtin_reader: BuiltinCredentialReader,
    active_sessions: Arc<Mutex<HashMap<String, oneshot::Sender<()>>>>,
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
            builtin_reader: Arc::new(builtin_oauth_credentials),
            active_sessions: Arc::new(Mutex::new(HashMap::new())),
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
            builtin_reader: Arc::new(builtin_oauth_credentials),
            active_sessions: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    #[must_use]
    pub fn with_builtin_reader(
        mut self,
        builtin_reader: BuiltinCredentialReader,
    ) -> Self {
        self.builtin_reader = builtin_reader;
        self
    }

    pub async fn start_oauth_login_async(
        &self,
        req: &StartOAuthLoginRequest,
    ) -> StartOAuthLoginResponseDto {
        self.start_oauth_login_with_events_async(req, None).await
    }

    pub async fn start_oauth_login_with_events_async(
        &self,
        req: &StartOAuthLoginRequest,
        event_bus: Option<&DaemonEventBus>,
    ) -> StartOAuthLoginResponseDto {
        let provider_id = req.provider_id.trim();
        if provider_id.is_empty() {
            return failed_response("providerId must not be empty".to_owned());
        }

        let resolved = match resolve_oauth_client_credentials(
            provider_id,
            req.client_id_override.as_deref(),
            req.client_secret_override.as_deref(),
            &*self.env_reader,
            &*self.builtin_reader,
        ) {
            Ok(creds) => creds,
            Err(OAuthCredentialResolutionError::UnsupportedProvider {
                provider_id,
            }) => {
                return failed_response(format!(
                    "OAuth2 PKCE login is not supported for provider `{provider_id}`"
                ));
            }
            Err(
                OAuthCredentialResolutionError::MissingClientIdOverrideForSecret,
            ) => {
                return failed_response(
                    "clientSecretOverride requires a matching clientIdOverride"
                        .to_owned(),
                );
            }
            Err(OAuthCredentialResolutionError::ClientIdRequired {
                provider_id,
            }) => {
                return StartOAuthLoginResponseDto {
                    status: OAuthLoginStatus::ClientIdRequired,
                    email: None,
                    access_token_expires_at: None,
                    token_payload_json: None,
                    message: format!(
                        "No OAuth2 Client ID is configured for `{provider_id}`. Enter a custom Client ID to sign in via browser."
                    ),
                };
            }
        };
        let client_id = resolved.client_id.clone();
        let client_secret = resolved.client_secret.clone();

        let session_id = req
            .session_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let cancel_rx = session_id.as_ref().and_then(|sid| {
            let (tx, rx) = oneshot::channel();
            if let Ok(mut guard) = self.active_sessions.lock() {
                if let Some(prev) = guard.insert(sid.clone(), tx) {
                    let _ = prev.send(());
                }
                Some(rx)
            } else {
                None
            }
        });

        let bus_clone = event_bus.cloned();
        let provider_for_evt = provider_id.to_owned();
        let sid_for_evt = session_id.clone();
        let on_auth_url_fn = move |url: &str| {
            if let (Some(bus), Some(sid)) = (&bus_clone, &sid_for_evt) {
                bus.publish(DaemonEvent::OAuthUrlReady {
                    session_id: sid.clone(),
                    provider_id: provider_for_evt.clone(),
                    auth_url: url.to_owned(),
                });
            }
        };

        let noop_opener = NoopBrowserOpener;
        let browser_opener: &dyn BrowserOpener =
            if req.open_browser == Some(false) {
                &noop_opener
            } else {
                self.browser_opener.as_ref()
            };

        let outcome = run_oauth_pkce_loopback_flow_with_hooks(
            self.http.as_ref(),
            browser_opener,
            provider_id,
            &client_id,
            client_secret.clone(),
            req.email_hint.as_deref(),
            self.callback_timeout,
            Some(&on_auth_url_fn),
            cancel_rx,
        )
        .await;

        if let Some(sid) = session_id
            && let Ok(mut guard) = self.active_sessions.lock()
        {
            guard.remove(&sid);
        }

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

    fn start_oauth_login_with_events<'a>(
        &'a self,
        req: &'a StartOAuthLoginRequest,
        event_bus: Option<&'a DaemonEventBus>,
    ) -> BoxOAuthLoginFuture<'a> {
        Box::pin(self.start_oauth_login_with_events_async(req, event_bus))
    }

    fn cancel_oauth_login(&self, session_id: &str) -> bool {
        let trimmed = session_id.trim();
        if trimmed.is_empty() {
            return false;
        }
        let sender = self
            .active_sessions
            .lock()
            .ok()
            .and_then(|mut guard| guard.remove(trimmed));
        sender.is_some_and(|tx| tx.send(()).is_ok())
    }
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
