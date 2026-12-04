//! Pre-save IMAP connection verification (`test_account_connection`,
//! Polish Sprint Contract #6).

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tuulik_core::{
    AuthMode, ProviderDetectionDto, SecretString, TestAccountConnectionRequest,
    TestAccountConnectionResponseDto,
};
use tuulik_mail::{
    AccountConcurrencyLimiter, ImapCredentials, OAuthTokenSet,
    ProviderRegistry, ServerOverrides, StoredOAuthBundle, imap_limiter_key,
    probe_connected_imap_stream,
};
use zeroize::Zeroizing;

use crate::sync_runner::{
    ImapStreamConnector, TlsImapStreamConnector, build_imap_credentials_for,
    resolve_provider_profile,
};

/// Bounded network timeout applied to `test_account_connection`.
pub const DEFAULT_CONNECTION_PROBE_TIMEOUT: Duration = Duration::from_secs(15);

/// Boxed future yielding [`TestAccountConnectionResponseDto`].
pub type BoxConnectionTestFuture<'a> =
    Pin<Box<dyn Future<Output = TestAccountConnectionResponseDto> + Send + 'a>>;

/// Pluggable pre-save IMAP connection tester used by [`crate::ipc::IpcDispatcher`].
pub trait AccountConnectionTester: Send + Sync + fmt::Debug {
    fn test_connection<'a>(
        &'a self,
        req: &'a TestAccountConnectionRequest,
    ) -> BoxConnectionTestFuture<'a>;
}

/// Live pre-save IMAP connection probe.
///
/// Establishes TLS (or an injected mock stream connector), authenticates via
/// `LOGIN` or `XOAUTH2`, optionally sends RFC 2971 `ID`, and collects server
/// `CAPABILITY` tokens.
#[derive(Clone, Debug)]
pub struct LiveAccountConnectionTester {
    connector: Arc<dyn ImapStreamConnector>,
    limiter: Arc<AccountConcurrencyLimiter>,
    io_timeout: Duration,
}

impl Default for LiveAccountConnectionTester {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveAccountConnectionTester {
    pub fn new() -> Self {
        Self {
            connector: Arc::new(TlsImapStreamConnector),
            limiter: Arc::new(AccountConcurrencyLimiter::new()),
            io_timeout: DEFAULT_CONNECTION_PROBE_TIMEOUT,
        }
    }

    #[must_use]
    pub fn with_connector(
        connector: Arc<dyn ImapStreamConnector>,
        io_timeout: Duration,
    ) -> Self {
        Self {
            connector,
            limiter: Arc::new(AccountConcurrencyLimiter::new()),
            io_timeout: io_timeout.max(Duration::from_millis(50)),
        }
    }

    /// Share the daemon-wide [`AccountConcurrencyLimiter`] so pre-save probe
    /// obeys the same `(imap_host, email)` quota as background `IDLE` / sync.
    #[must_use]
    pub fn with_limiter(
        mut self,
        limiter: Arc<AccountConcurrencyLimiter>,
    ) -> Self {
        self.limiter = limiter;
        self
    }

    /// Return the configured [`AccountConcurrencyLimiter`].
    pub const fn limiter(&self) -> &Arc<AccountConcurrencyLimiter> {
        &self.limiter
    }

    /// Execute the IMAP handshake + authentication probe and measure latency.
    pub async fn test_connection_async(
        &self,
        req: &TestAccountConnectionRequest,
    ) -> TestAccountConnectionResponseDto {
        let resolved = match resolve_probe_target(req) {
            Ok(target) => target,
            Err(message) => {
                return TestAccountConnectionResponseDto {
                    ok: false,
                    imap_latency_ms: None,
                    detected_capabilities: Vec::new(),
                    message,
                };
            }
        };

        let secret = SecretString::new(req.secret.trim());
        let creds = build_imap_credentials_for(
            req.email.trim(),
            req.auth_mode,
            &secret,
        );
        let redact_tokens =
            collect_sensitive_secrets(&req.secret, Some(&creds));
        if matches!(
            (&creds, req.auth_mode),
            (
                ImapCredentials::XOAuth2 { access_token, .. },
                AuthMode::Oauth2Pkce
            ) if access_token.expose().trim().is_empty()
        ) {
            return TestAccountConnectionResponseDto {
                ok: false,
                imap_latency_ms: None,
                detected_capabilities: Vec::new(),
                message: "OAuth2 access token must not be empty".to_owned(),
            };
        }

        let profile = resolve_provider_profile(&resolved.provider_id);
        let started = Instant::now();
        let timeout = self.io_timeout;
        let deadline = tokio::time::Instant::now() + timeout;
        let limiter_key =
            imap_limiter_key(&resolved.imap_host, req.email.trim());

        let probe_future = async {
            let _permit = self
                .limiter
                .acquire(&limiter_key, profile.max_concurrent_conns)
                .await?;
            let connected = self
                .connector
                .connect_with_deadline(
                    &resolved.imap_host,
                    resolved.imap_port,
                    deadline,
                )
                .await?;
            let remaining = deadline
                .saturating_duration_since(tokio::time::Instant::now())
                .max(Duration::from_millis(50));
            probe_connected_imap_stream(connected, profile, &creds, remaining)
                .await
        };

        match tokio::time::timeout_at(deadline, probe_future).await {
            Ok(Ok(capabilities)) => {
                let elapsed_ms = u64::try_from(started.elapsed().as_millis())
                    .unwrap_or(u64::MAX);
                TestAccountConnectionResponseDto {
                    ok: true,
                    imap_latency_ms: Some(elapsed_ms),
                    detected_capabilities: capabilities,
                    message: format!(
                        "Connected and authenticated to {}:{} via IMAP",
                        resolved.imap_host, resolved.imap_port
                    ),
                }
            }
            Ok(Err(err)) => TestAccountConnectionResponseDto {
                ok: false,
                imap_latency_ms: None,
                detected_capabilities: Vec::new(),
                message: sanitize_error_message(
                    &err.to_string(),
                    &redact_tokens,
                ),
            },
            Err(_) => TestAccountConnectionResponseDto {
                ok: false,
                imap_latency_ms: None,
                detected_capabilities: Vec::new(),
                message: format!(
                    "IMAP connection test to {}:{} timed out after {}s",
                    resolved.imap_host,
                    resolved.imap_port,
                    timeout.as_secs().max(1)
                ),
            },
        }
    }
}

impl AccountConnectionTester for LiveAccountConnectionTester {
    fn test_connection<'a>(
        &'a self,
        req: &'a TestAccountConnectionRequest,
    ) -> BoxConnectionTestFuture<'a> {
        Box::pin(self.test_connection_async(req))
    }
}

fn resolve_probe_target(
    req: &TestAccountConnectionRequest,
) -> Result<ProviderDetectionDto, String> {
    if req.secret.trim().is_empty() {
        return Err("credential secret must not be empty".to_owned());
    }
    if req.imap_port == Some(0) {
        return Err("IMAP port must be greater than 0".to_owned());
    }
    if req.smtp_port == Some(0) {
        return Err("SMTP port must be greater than 0".to_owned());
    }
    if let Some(host) = req.imap_host.as_deref() {
        let trimmed = host.trim();
        if trimmed.is_empty()
            || trimmed.chars().any(char::is_whitespace)
            || trimmed.chars().any(char::is_control)
        {
            return Err("invalid IMAP host".to_owned());
        }
    }

    let overrides = ServerOverrides {
        provider_id: req.provider_id.clone(),
        imap_host: req.imap_host.clone(),
        imap_port: req.imap_port,
        smtp_host: req.smtp_host.clone(),
        smtp_port: req.smtp_port,
        auth_mode: Some(req.auth_mode),
    };
    ProviderRegistry::detect_provider_dto_with_hooks(
        req.email.trim(),
        &[],
        &[],
        Some(&overrides),
    )
    .map_err(|err| {
        let secrets = collect_sensitive_secrets(&req.secret, None);
        sanitize_error_message(&err.to_string(), &secrets)
    })
}

fn collect_sensitive_secrets(
    raw_secret: &str,
    creds: Option<&ImapCredentials>,
) -> Vec<Zeroizing<String>> {
    let mut out: Vec<Zeroizing<String>> = Vec::new();
    let mut push = |candidate: &str| {
        let trimmed = candidate.trim();
        if !trimmed.is_empty() && !out.iter().any(|s| s.as_str() == trimmed) {
            out.push(Zeroizing::new(trimmed.to_owned()));
        }
    };

    push(raw_secret);
    if let Some(c) = creds {
        match c {
            ImapCredentials::Password { password, .. } => {
                push(password.expose());
            }
            ImapCredentials::XOAuth2 { access_token, .. } => {
                push(access_token.expose());
            }
        }
    }

    let trimmed = raw_secret.trim();
    if let Ok(bundle) = serde_json::from_str::<StoredOAuthBundle>(trimmed) {
        push(&bundle.tokens.access_token);
        if let Some(refresh) = &bundle.tokens.refresh_token {
            push(refresh);
        }
        if let Some(client_secret) = &bundle.client_secret {
            push(client_secret);
        }
    } else if let Ok(tokens) = serde_json::from_str::<OAuthTokenSet>(trimmed) {
        push(&tokens.access_token);
        if let Some(refresh) = &tokens.refresh_token {
            push(refresh);
        }
    }

    out.sort_by_key(|s| std::cmp::Reverse(s.len()));
    out
}

fn sanitize_error_message(raw: &str, secrets: &[Zeroizing<String>]) -> String {
    let mut sanitized = raw.to_owned();
    for secret in secrets {
        let needle = secret.as_str();
        if !needle.is_empty() && sanitized.contains(needle) {
            sanitized = sanitized.replace(needle, "[REDACTED]");
        }
    }
    sanitized
}
