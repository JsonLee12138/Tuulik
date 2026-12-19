//! Pure-Rust async HTTP/1.1 transport for `tuulik-ai` (backed by `tokio` +
//! `tokio-rustls` + `webpki-roots`, zero OpenSSL, zero desktop deps).
//!
//! Security & reliability invariants:
//! - Strict loopback SSRF enforcement mode: rejects non-loopback hostnames,
//!   userinfo, and non-`http` schemes, resolves DNS explicitly and verifies
//!   EVERY returned IP is loopback before connecting directly to the verified
//!   `SocketAddr` (defeats DNS rebinding).
//! - HTTP redirects (`3xx`) are NEVER automatically followed.
//! - Cooperative cancellation via [`CancelToken`] and bounded response body
//!   size (`MAX_HTTP_RESPONSE_BYTES`).
//! - Sensitive credentials are redacted from all debug and error strings.

use std::fmt;
use std::future::Future;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpStream, lookup_host};
use tokio::sync::Notify;
use tokio_rustls::TlsConnector;
use url::Url;
use zeroize::Zeroizing;

use crate::error::AiError;

/// Hard response body ceiling (`2 MiB`) to prevent OOM on misbehaving servers.
pub const MAX_HTTP_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

/// Default request timeout for short AI control-plane RPCs (`20s`).
pub const DEFAULT_AI_HTTP_TIMEOUT: Duration = Duration::from_secs(20);

/// Default TCP/TLS connect timeout for AI inference requests (`60s`, aligned
/// with Ruum `DEFAULT_CLOUD_CONNECT_TIMEOUT`).
pub const DEFAULT_AI_CONNECT_TIMEOUT: Duration = Duration::from_mins(1);

/// Default per-read stream idle watchdog for AI inference requests (`300s`,
/// aligned with Codex `DEFAULT_STREAM_IDLE_TIMEOUT_MS` and Ruum CLI timeout).
///
/// Every received byte or SSE/NDJSON chunk resets this watchdog, with no total
/// wall-clock timeout so slow self-hosted reasoning models are never killed
/// mid-generation.
pub const DEFAULT_AI_STREAM_IDLE_TIMEOUT: Duration = Duration::from_mins(5);

/// Cooperative cancellation token shared across async AI HTTP and CLI calls.
#[derive(Clone, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

impl fmt::Debug for CancelToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CancelToken")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        if !self.cancelled.swap(true, Ordering::AcqRel) {
            self.notify.notify_waiters();
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub async fn cancelled(&self) {
        if self.is_cancelled() {
            return;
        }
        loop {
            let notified = self.notify.notified();
            if self.is_cancelled() {
                return;
            }
            notified.await;
            if self.is_cancelled() {
                return;
            }
        }
    }
}

/// Security and timeout policy for an AI HTTP request.
#[derive(Clone, Copy, Debug)]
pub struct HttpRequestPolicy {
    /// Total wall-clock timeout used when [`Self::idle_timeout`] is `None`
    /// (short control-plane RPCs, model listings, sidecar calls).
    pub timeout: Duration,
    /// Optional TCP/TLS/write connect-phase timeout when using phased streaming
    /// timeouts. Defaults to [`DEFAULT_AI_CONNECT_TIMEOUT`].
    pub connect_timeout: Option<Duration>,
    /// Optional per-read stream idle watchdog. When `Some`, no total
    /// wall-clock timeout is applied; instead each read/header wait is bounded
    /// by this duration and resets on every incoming chunk.
    pub idle_timeout: Option<Duration>,
    /// When `true`, only `http://` loopback targets (`localhost`, `127.0.0.1`,
    /// `[::1]`) are allowed AND every DNS-resolved IP must satisfy
    /// `IpAddr::is_loopback()`.
    pub loopback_only: bool,
    /// When `true` and `loopback_only` is `false`, remote non-loopback hosts
    /// must use `https://` (`http://` is permitted only for loopback hosts).
    pub require_https_for_remote: bool,
    pub max_response_bytes: usize,
}

impl Default for HttpRequestPolicy {
    fn default() -> Self {
        Self {
            timeout: DEFAULT_AI_HTTP_TIMEOUT,
            connect_timeout: None,
            idle_timeout: None,
            loopback_only: false,
            require_https_for_remote: false,
            max_response_bytes: MAX_HTTP_RESPONSE_BYTES,
        }
    }
}

impl HttpRequestPolicy {
    /// Phased connect + per-read stream idle watchdog policy with NO total
    /// wall-clock timeout (suitable for LLM streaming inference).
    #[must_use]
    pub const fn streaming_inference(
        connect_timeout: Duration,
        idle_timeout: Duration,
    ) -> Self {
        Self {
            timeout: idle_timeout,
            connect_timeout: Some(connect_timeout),
            idle_timeout: Some(idle_timeout),
            loopback_only: false,
            require_https_for_remote: false,
            max_response_bytes: MAX_HTTP_RESPONSE_BYTES,
        }
    }
}

/// Decoded HTTP/1.1 response returned by [`send_http_request`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub content_type: Option<String>,
    pub retry_after_ms: Option<u64>,
    pub body: String,
}

/// Redact `secret` (if non-empty) from any error or diagnostic message.
pub fn redact_secret(text: &str, secret: Option<&str>) -> String {
    let Some(secret) = secret.map(str::trim).filter(|s| !s.is_empty()) else {
        return text.to_owned();
    };
    text.replace(secret, "[REDACTED]")
}

/// Join a base URL and sub-path without duplicating trailing/leading slashes.
pub fn join_endpoint_path(base_url: &str, sub_path: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    let suffix = sub_path.trim_start_matches('/');
    if base.ends_with(&format!("/{suffix}")) {
        base.to_owned()
    } else {
        format!("{base}/{suffix}")
    }
}

/// Parse and validate a target URL against [`HttpRequestPolicy`], returning
/// `(is_https, host, port, path_and_query)`.
fn parse_and_validate_url(
    raw_url: &str,
    policy: HttpRequestPolicy,
) -> Result<(bool, String, u16, String), AiError> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(AiError::InvalidConfig(
            "endpoint URL must be non-empty without whitespace or control chars"
                .to_owned(),
        ));
    }

    let parsed = Url::parse(trimmed)
        .map_err(|err| AiError::InvalidConfig(format!("invalid URL: {err}")))?;

    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(AiError::SecurityRejected(
            "URL userinfo (`user@host`) is prohibited".to_owned(),
        ));
    }

    let is_https = match parsed.scheme() {
        "http" => false,
        "https" => true,
        other => {
            return Err(AiError::SecurityRejected(format!(
                "unsupported URL scheme `{other}`"
            )));
        }
    };

    let host = parsed
        .host_str()
        .ok_or_else(|| AiError::InvalidConfig("URL missing host".to_owned()))?
        .to_owned();
    let port = parsed
        .port_or_known_default()
        .ok_or_else(|| AiError::InvalidConfig("URL missing port".to_owned()))?;
    if port == 0 {
        return Err(AiError::InvalidConfig(
            "URL port must be non-zero".to_owned(),
        ));
    }

    let host_is_literal_loopback = is_allowed_loopback_hostname(&host);
    if policy.loopback_only {
        if is_https {
            return Err(AiError::SecurityRejected(
                "loopback-only sidecar endpoint must use http://".to_owned(),
            ));
        }
        if !host_is_literal_loopback {
            return Err(AiError::SecurityRejected(format!(
                "loopback-only endpoint rejected non-loopback host `{host}`"
            )));
        }
    } else if policy.require_https_for_remote
        && !is_https
        && !host_is_literal_loopback
    {
        return Err(AiError::SecurityRejected(format!(
            "remote host `{host}` requires https:// (http:// permitted only on loopback)"
        )));
    }

    let mut path_and_query = parsed.path().to_owned();
    if path_and_query.is_empty() {
        path_and_query.push('/');
    }
    if let Some(q) = parsed.query() {
        path_and_query.push('?');
        path_and_query.push_str(q);
    }

    Ok((is_https, host, port, path_and_query))
}

/// Check if a URL hostname is strictly one of `localhost`, `127.0.0.1`,
/// `[::1]`, or `::1`.
pub fn is_allowed_loopback_hostname(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host == "127.0.0.1"
        || host == "::1"
        || host == "[::1]"
}

/// Execute an HTTP/1.1 request with bounded or phased streaming timeouts.
///
/// Applies either total `timeout` (short RPCs) or `connect_timeout` +
/// per-read `idle_timeout` watchdog with cooperative cancellation, optional
/// loopback DNS-rebinding defense, and zero redirects.
pub async fn send_http_request(
    provider: &str,
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
    policy: HttpRequestPolicy,
    cancel: &CancelToken,
) -> Result<HttpResponse, AiError> {
    if cancel.is_cancelled() {
        return Err(AiError::Cancelled);
    }

    let (is_https, host, port, path_and_query) =
        parse_and_validate_url(url, policy)?;

    if let Some(idle_timeout) = policy.idle_timeout {
        return send_http_streaming_inner(
            provider,
            method,
            is_https,
            &host,
            port,
            &path_and_query,
            headers,
            body,
            policy,
            idle_timeout,
            cancel,
        )
        .await;
    }

    let timeout_ms =
        u64::try_from(policy.timeout.as_millis()).unwrap_or(u64::MAX);
    let io_fut = send_http_inner(
        provider,
        method,
        is_https,
        &host,
        port,
        &path_and_query,
        headers,
        body,
        policy,
        cancel,
    );

    tokio::select! {
        biased;
        () = cancel.cancelled() => Err(AiError::Cancelled),
        res = tokio::time::timeout(policy.timeout, io_fut) => {
            match res {
                Ok(inner) => inner,
                Err(_) => Err(AiError::Timeout { timeout_ms }),
            }
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "phased HTTP connect + idle-timeout transport helper passes parsed URL parts cleanly"
)]
async fn send_http_streaming_inner(
    provider: &str,
    method: &str,
    is_https: bool,
    host: &str,
    port: u16,
    path_and_query: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
    policy: HttpRequestPolicy,
    idle_timeout: Duration,
    cancel: &CancelToken,
) -> Result<HttpResponse, AiError> {
    let connect_limit = policy
        .connect_timeout
        .unwrap_or(DEFAULT_AI_CONNECT_TIMEOUT)
        .max(Duration::from_millis(50));
    let connect_ms = u64::try_from(connect_limit.as_millis()).unwrap_or(60_000);
    let request_bytes = {
        let host_header = format_host_header(host, port, is_https);
        build_http1_request(
            method,
            path_and_query,
            &host_header,
            headers,
            body,
        )?
    };

    let raw_response = if is_https {
        let mut tls = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(AiError::Cancelled),
            res = tokio::time::timeout(connect_limit, async {
                let tcp = resolve_and_connect(provider, is_https, host, port, policy).await?;
                let connect_host = host.trim_start_matches('[').trim_end_matches(']');
                let connector = build_rustls_connector(provider)?;
                let server_name = ServerName::try_from(connect_host.to_owned())
                    .map_err(|err| {
                        AiError::InvalidConfig(format!(
                            "invalid TLS server name `{host}`: {err}"
                        ))
                    })?;
                let mut stream = connector.connect(server_name, tcp).await.map_err(|err| {
                    AiError::Unavailable {
                        provider: provider.to_owned(),
                        reason: format!("TLS handshake failed: {err}"),
                    }
                })?;
                write_http_request(provider, &mut stream, &request_bytes).await?;
                Ok::<_, AiError>(stream)
            }) => match res {
                Ok(inner) => inner?,
                Err(_) => return Err(AiError::Timeout { timeout_ms: connect_ms }),
            }
        };
        read_http1_response_loop(
            provider,
            method,
            &mut tls,
            policy.max_response_bytes,
            Some(idle_timeout),
            cancel,
        )
        .await?
    } else {
        let mut tcp = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(AiError::Cancelled),
            res = tokio::time::timeout(connect_limit, async {
                let mut stream = resolve_and_connect(provider, is_https, host, port, policy).await?;
                write_http_request(provider, &mut stream, &request_bytes).await?;
                Ok::<_, AiError>(stream)
            }) => match res {
                Ok(inner) => inner?,
                Err(_) => return Err(AiError::Timeout { timeout_ms: connect_ms }),
            }
        };
        read_http1_response_loop(
            provider,
            method,
            &mut tcp,
            policy.max_response_bytes,
            Some(idle_timeout),
            cancel,
        )
        .await?
    };

    let response = parse_http1_response(&raw_response)?;
    if (300..=399).contains(&response.status) {
        return Err(AiError::SecurityRejected(format!(
            "HTTP redirect ({}) rejected by policy (redirects disabled)",
            response.status
        )));
    }
    Ok(response)
}

async fn resolve_and_connect(
    provider: &str,
    is_https: bool,
    host: &str,
    port: u16,
    policy: HttpRequestPolicy,
) -> Result<TcpStream, AiError> {
    let connect_host = host.trim_start_matches('[').trim_end_matches(']');
    let resolved: Vec<SocketAddr> = lookup_host((connect_host, port))
        .await
        .map_err(|err| AiError::Unavailable {
            provider: provider.to_owned(),
            reason: format!("DNS resolution failed for `{host}`: {err}"),
        })?
        .collect();
    if resolved.is_empty() {
        return Err(AiError::Unavailable {
            provider: provider.to_owned(),
            reason: format!("DNS returned zero addresses for `{host}`"),
        });
    }
    if policy.loopback_only
        && resolved.iter().any(|addr| !addr.ip().is_loopback())
    {
        return Err(AiError::SecurityRejected(format!(
            "resolved address for `{host}` is not strictly loopback"
        )));
    }
    if policy.require_https_for_remote
        && !is_https
        && resolved.iter().any(|addr| !addr.ip().is_loopback())
    {
        return Err(AiError::SecurityRejected(format!(
            "HTTP target `{host}` resolved to a non-loopback IP"
        )));
    }
    connect_first_addr(provider, &resolved).await
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal HTTP wire helper passes parsed URL parts and policy cleanly"
)]
async fn send_http_inner(
    provider: &str,
    method: &str,
    is_https: bool,
    host: &str,
    port: u16,
    path_and_query: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
    policy: HttpRequestPolicy,
    cancel: &CancelToken,
) -> Result<HttpResponse, AiError> {
    let mut tcp =
        resolve_and_connect(provider, is_https, host, port, policy).await?;
    let connect_host = host.trim_start_matches('[').trim_end_matches(']');

    let host_header = format_host_header(host, port, is_https);
    let request_bytes = build_http1_request(
        method,
        path_and_query,
        &host_header,
        headers,
        body,
    )?;

    let raw_response = if is_https {
        let connector = build_rustls_connector(provider)?;
        let server_name = ServerName::try_from(connect_host.to_owned())
            .map_err(|err| {
                AiError::InvalidConfig(format!(
                    "invalid TLS server name `{host}`: {err}"
                ))
            })?;
        let mut tls =
            connector.connect(server_name, tcp).await.map_err(|err| {
                AiError::Unavailable {
                    provider: provider.to_owned(),
                    reason: format!("TLS handshake failed: {err}"),
                }
            })?;
        exchange_http1(
            provider,
            method,
            &mut tls,
            &request_bytes,
            policy.max_response_bytes,
            None,
            cancel,
        )
        .await?
    } else {
        exchange_http1(
            provider,
            method,
            &mut tcp,
            &request_bytes,
            policy.max_response_bytes,
            None,
            cancel,
        )
        .await?
    };

    let response = parse_http1_response(&raw_response)?;
    if (300..=399).contains(&response.status) {
        return Err(AiError::SecurityRejected(format!(
            "HTTP redirect ({}) rejected by policy (redirects disabled)",
            response.status
        )));
    }
    Ok(response)
}

async fn connect_first_addr(
    provider: &str,
    addrs: &[SocketAddr],
) -> Result<TcpStream, AiError> {
    let mut last_err = None;
    for &addr in addrs {
        match TcpStream::connect(addr).await {
            Ok(stream) => return Ok(stream),
            Err(err) => last_err = Some(err),
        }
    }
    let reason = last_err.map_or_else(
        || "no reachable socket addresses".to_owned(),
        |err| format!("TCP connect failed: {err}"),
    );
    Err(AiError::Unavailable {
        provider: provider.to_owned(),
        reason,
    })
}

fn format_host_header(host: &str, port: u16, is_https: bool) -> String {
    let default_port = if is_https { 443 } else { 80 };
    if port == default_port {
        host.to_owned()
    } else {
        format!("{host}:{port}")
    }
}

fn build_http1_request(
    method: &str,
    path_and_query: &str,
    host_header: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> Result<Zeroizing<Vec<u8>>, AiError> {
    let has_accept = headers
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("accept"));
    let default_accept = if has_accept {
        ""
    } else {
        "Accept: application/json\r\n"
    };
    let mut head = Zeroizing::new(format!(
        "{method} {path_and_query} HTTP/1.1\r\n\
         Host: {host_header}\r\n\
         User-Agent: Tuulik/{}\r\n\
         {default_accept}\
         Accept-Encoding: identity\r\n\
         Connection: close\r\n",
        env!("CARGO_PKG_VERSION")
    ));
    for &(name, value) in headers {
        if name.contains(['\r', '\n']) || value.contains(['\r', '\n']) {
            return Err(AiError::InvalidConfig(
                "HTTP header contains illegal CRLF characters".to_owned(),
            ));
        }
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    if let Some(payload) = body {
        use std::fmt::Write as _;
        let _ = write!(&mut *head, "Content-Length: {}\r\n", payload.len());
    }
    head.push_str("\r\n");

    let mut out = Zeroizing::new(Vec::with_capacity(
        head.len() + body.map_or(0, <[u8]>::len),
    ));
    out.extend_from_slice(head.as_bytes());
    if let Some(payload) = body {
        out.extend_from_slice(payload);
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BodyFraming {
    Empty,
    ContentLength(usize),
    Chunked,
    UntilEof,
}

fn inspect_response_framing(
    header_bytes: &[u8],
    method: &str,
    max_response_bytes: usize,
) -> Result<BodyFraming, AiError> {
    let header_str = std::str::from_utf8(header_bytes).map_err(|_| {
        AiError::InvalidResponse("non-UTF-8 HTTP response headers".to_owned())
    })?;
    let mut lines = header_str.lines();
    let status_line = lines.next().ok_or_else(|| {
        AiError::InvalidResponse("empty HTTP status line".to_owned())
    })?;
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| {
            AiError::InvalidResponse(format!(
                "invalid HTTP status line `{status_line}`"
            ))
        })?;

    if method.eq_ignore_ascii_case("HEAD")
        || (100..=199).contains(&status)
        || status == 204
        || status == 304
    {
        return Ok(BodyFraming::Empty);
    }

    let mut is_chunked = false;
    let mut content_length: Option<usize> = None;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let key = name.trim();
        let val = value.trim();
        if key.eq_ignore_ascii_case("transfer-encoding")
            && val.to_ascii_lowercase().contains("chunked")
        {
            is_chunked = true;
        } else if key.eq_ignore_ascii_case("content-length") {
            let parsed = val.parse::<usize>().map_err(|_| {
                AiError::InvalidResponse(format!(
                    "invalid HTTP Content-Length `{val}`"
                ))
            })?;
            if parsed > max_response_bytes {
                return Err(AiError::InvalidResponse(format!(
                    "HTTP Content-Length {parsed} exceeded {max_response_bytes} byte ceiling"
                )));
            }
            content_length = Some(parsed);
        }
    }

    if is_chunked {
        Ok(BodyFraming::Chunked)
    } else if let Some(len) = content_length {
        Ok(BodyFraming::ContentLength(len))
    } else {
        Ok(BodyFraming::UntilEof)
    }
}

fn is_chunked_body_complete(mut body: &[u8]) -> Result<bool, AiError> {
    loop {
        let Some(crlf) = body.windows(2).position(|w| w == b"\r\n") else {
            return Ok(false);
        };
        let size_bytes = body.get(..crlf).ok_or_else(|| {
            AiError::InvalidResponse("invalid chunk size line".to_owned())
        })?;
        let size_line = std::str::from_utf8(size_bytes).map_err(|_| {
            AiError::InvalidResponse("invalid chunk size line".to_owned())
        })?;
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16).map_err(|_| {
            AiError::InvalidResponse(format!(
                "invalid HTTP chunk hex size `{size_hex}`"
            ))
        })?;
        body = body.get(crlf + 2..).unwrap_or(b"");
        if size == 0 {
            return Ok(body.starts_with(b"\r\n")
                || body.windows(4).any(|w| w == b"\r\n\r\n"));
        }
        let needed = size.checked_add(2).ok_or_else(|| {
            AiError::InvalidResponse("HTTP chunk size overflow".to_owned())
        })?;
        if body.len() < needed {
            return Ok(false);
        }
        if body.get(size..needed) != Some(b"\r\n") {
            return Err(AiError::InvalidResponse(
                "missing CRLF after HTTP chunk".to_owned(),
            ));
        }
        body = body.get(needed..).unwrap_or(b"");
    }
}

fn framing_satisfied_on_eof(
    raw: &[u8],
    header_end: Option<(usize, BodyFraming)>,
) -> bool {
    let Some((body_start, framing)) = header_end else {
        return false;
    };
    let Some(body) = raw.get(body_start..) else {
        return false;
    };
    match framing {
        BodyFraming::Empty | BodyFraming::UntilEof => true,
        BodyFraming::ContentLength(expected) => body.len() >= expected,
        BodyFraming::Chunked => is_chunked_body_complete(body).unwrap_or(false),
    }
}

async fn write_http_request<S>(
    provider: &str,
    stream: &mut S,
    request_bytes: &[u8],
) -> Result<(), AiError>
where
    S: AsyncWrite + Unpin,
{
    stream.write_all(request_bytes).await.map_err(|err| {
        AiError::Unavailable {
            provider: provider.to_owned(),
            reason: format!("HTTP request write failed: {err}"),
        }
    })?;
    stream.flush().await.map_err(|err| AiError::Unavailable {
        provider: provider.to_owned(),
        reason: format!("HTTP request flush failed: {err}"),
    })?;
    Ok(())
}

async fn exchange_http1<S>(
    provider: &str,
    method: &str,
    stream: &mut S,
    request_bytes: &[u8],
    max_response_bytes: usize,
    idle_timeout: Option<Duration>,
    cancel: &CancelToken,
) -> Result<Vec<u8>, AiError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    write_http_request(provider, stream, request_bytes).await?;
    read_http1_response_loop(
        provider,
        method,
        stream,
        max_response_bytes,
        idle_timeout,
        cancel,
    )
    .await
}

async fn read_http1_response_loop<S>(
    provider: &str,
    method: &str,
    stream: &mut S,
    max_response_bytes: usize,
    idle_timeout: Option<Duration>,
    cancel: &CancelToken,
) -> Result<Vec<u8>, AiError>
where
    S: AsyncRead + Unpin,
{
    let mut raw = Vec::new();
    let mut buf = [0_u8; 4096];
    let mut header_end: Option<(usize, BodyFraming)> = None;
    loop {
        let read_res = if let Some(idle) = idle_timeout {
            let idle_ms = u64::try_from(idle.as_millis()).unwrap_or(300_000);
            tokio::select! {
                biased;
                () = cancel.cancelled() => return Err(AiError::Cancelled),
                res = tokio::time::timeout(idle, stream.read(&mut buf)) => {
                    match res {
                        Ok(r) => r,
                        Err(_) => return Err(AiError::Timeout { timeout_ms: idle_ms }),
                    }
                }
            }
        } else {
            tokio::select! {
                biased;
                () = cancel.cancelled() => return Err(AiError::Cancelled),
                res = stream.read(&mut buf) => res,
            }
        };

        let n = match read_res {
            Ok(0) => break,
            Ok(n) => n,
            Err(err)
                if err.kind() == std::io::ErrorKind::UnexpectedEof
                    && framing_satisfied_on_eof(&raw, header_end) =>
            {
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => {
                return Err(AiError::StreamDisconnected {
                    provider: provider.to_owned(),
                    reason: format!("HTTP stream hit unexpected EOF: {err}"),
                });
            }
            Err(err) => {
                return Err(AiError::Unavailable {
                    provider: provider.to_owned(),
                    reason: format!("HTTP response read failed: {err}"),
                });
            }
        };
        if raw.len().saturating_add(n) > max_response_bytes {
            return Err(AiError::InvalidResponse(format!(
                "HTTP response exceeded {max_response_bytes} byte ceiling"
            )));
        }
        let Some(chunk) = buf.get(..n) else {
            return Err(AiError::InvalidResponse(
                "HTTP reader returned byte count exceeding buffer".to_owned(),
            ));
        };
        raw.extend_from_slice(chunk);

        if header_end.is_none()
            && let Some(split) = raw.windows(4).position(|w| w == b"\r\n\r\n")
        {
            let header_bytes = raw.get(..split).unwrap_or(&raw);
            let framing = inspect_response_framing(
                header_bytes,
                method,
                max_response_bytes,
            )?;
            header_end = Some((split + 4, framing));
        }

        if let Some((body_start, framing)) = header_end {
            match framing {
                BodyFraming::Empty => {
                    raw.truncate(body_start);
                    break;
                }
                BodyFraming::ContentLength(expected)
                    if raw.len().saturating_sub(body_start) >= expected =>
                {
                    raw.truncate(body_start + expected);
                    break;
                }
                BodyFraming::Chunked
                    if is_chunked_body_complete(
                        raw.get(body_start..).unwrap_or(b""),
                    )? =>
                {
                    break;
                }
                BodyFraming::ContentLength(_)
                | BodyFraming::Chunked
                | BodyFraming::UntilEof => {}
            }
        }
    }

    if let Some((body_start, framing)) = header_end {
        match framing {
            BodyFraming::ContentLength(expected)
                if raw.len().saturating_sub(body_start) < expected =>
            {
                return Err(AiError::StreamDisconnected {
                    provider: provider.to_owned(),
                    reason:
                        "truncated HTTP response body before Content-Length"
                            .to_owned(),
                });
            }
            BodyFraming::Chunked
                if !is_chunked_body_complete(
                    raw.get(body_start..).unwrap_or(b""),
                )? =>
            {
                return Err(AiError::StreamDisconnected {
                    provider: provider.to_owned(),
                    reason: "chunked HTTP stream closed before terminator"
                        .to_owned(),
                });
            }
            BodyFraming::Empty
            | BodyFraming::UntilEof
            | BodyFraming::ContentLength(_)
            | BodyFraming::Chunked => {}
        }
    } else if raw.is_empty() {
        return Err(AiError::StreamDisconnected {
            provider: provider.to_owned(),
            reason: "connection closed before HTTP headers were received"
                .to_owned(),
        });
    }

    Ok(raw)
}

static RUSTLS_CLIENT_CONFIG: OnceLock<Result<Arc<ClientConfig>, String>> =
    OnceLock::new();

fn build_rustls_connector(provider: &str) -> Result<TlsConnector, AiError> {
    let cached = RUSTLS_CLIENT_CONFIG.get_or_init(|| {
        let mut root_store = RootCertStore::empty();
        root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map(|builder| {
            Arc::new(
                builder
                    .with_root_certificates(root_store)
                    .with_no_client_auth(),
            )
        })
        .map_err(|err| format!("rustls configuration error: {err}"))
    });
    match cached {
        Ok(config) => Ok(TlsConnector::from(Arc::clone(config))),
        Err(reason) => Err(AiError::Unavailable {
            provider: provider.to_owned(),
            reason: reason.clone(),
        }),
    }
}

fn parse_http1_response(raw: &[u8]) -> Result<HttpResponse, AiError> {
    let split =
        raw.windows(4)
            .position(|w| w == b"\r\n\r\n")
            .ok_or_else(|| {
                AiError::InvalidResponse(
                    "malformed HTTP/1.1 response (missing header terminator)"
                        .to_owned(),
                )
            })?;
    let header_bytes = raw.get(..split).unwrap_or(raw);
    let header_str = std::str::from_utf8(header_bytes).map_err(|_| {
        AiError::InvalidResponse("non-UTF-8 HTTP response headers".to_owned())
    })?;
    let body_bytes = raw.get(split + 4..).unwrap_or(b"");

    let mut lines = header_str.lines();
    let status_line = lines.next().ok_or_else(|| {
        AiError::InvalidResponse("empty HTTP status line".to_owned())
    })?;
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| {
            AiError::InvalidResponse(format!(
                "invalid HTTP status line `{status_line}`"
            ))
        })?;

    let mut is_chunked = false;
    let mut content_type: Option<String> = None;
    let mut retry_after_ms: Option<u64> = None;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let k = name.trim();
        let v = value.trim();
        if k.eq_ignore_ascii_case("transfer-encoding")
            && v.to_ascii_lowercase().contains("chunked")
        {
            is_chunked = true;
        } else if k.eq_ignore_ascii_case("content-type") && !v.is_empty() {
            content_type = Some(v.to_owned());
        } else if k.eq_ignore_ascii_case("retry-after")
            && let Ok(secs) = v.parse::<u64>()
        {
            retry_after_ms = Some(secs.saturating_mul(1_000));
        }
    }

    let decoded = if is_chunked {
        decode_chunked_body(body_bytes)?
    } else {
        body_bytes.to_vec()
    };

    let body = String::from_utf8(decoded).map_err(|_| {
        AiError::InvalidResponse("non-UTF-8 HTTP response body".to_owned())
    })?;
    Ok(HttpResponse {
        status,
        content_type,
        retry_after_ms,
        body,
    })
}

fn decode_chunked_body(mut input: &[u8]) -> Result<Vec<u8>, AiError> {
    let mut out = Vec::new();
    let mut saw_terminator = false;
    while let Some(crlf) = input.windows(2).position(|w| w == b"\r\n") {
        let size_bytes = input.get(..crlf).ok_or_else(|| {
            AiError::InvalidResponse("invalid chunk size line".to_owned())
        })?;
        let size_line = std::str::from_utf8(size_bytes).map_err(|_| {
            AiError::InvalidResponse("invalid chunk size line".to_owned())
        })?;
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16).map_err(|_| {
            AiError::InvalidResponse(format!(
                "invalid HTTP chunk hex size `{size_hex}`"
            ))
        })?;
        input = input.get(crlf + 2..).unwrap_or(b"");
        if size == 0 {
            saw_terminator = true;
            break;
        }
        let Some((chunk, rest)) = input.split_at_checked(size) else {
            return Err(AiError::InvalidResponse(
                "truncated HTTP chunk body".to_owned(),
            ));
        };
        out.extend_from_slice(chunk);
        let Some(after_crlf) = rest.strip_prefix(b"\r\n") else {
            return Err(AiError::InvalidResponse(
                "missing CRLF after HTTP chunk".to_owned(),
            ));
        };
        input = after_crlf;
    }
    if !saw_terminator {
        return Err(AiError::InvalidResponse(
            "unterminated HTTP chunked body".to_owned(),
        ));
    }
    Ok(out)
}

/// Safely execute an async future from synchronous trait bridges without
/// panicking if called from inside an active Tokio runtime.
pub fn run_async_blocking<F, T>(fut: F) -> Result<T, AiError>
where
    F: Future<Output = Result<T, AiError>> + Send + 'static,
    T: Send + 'static,
{
    if tokio::runtime::Handle::try_current().is_ok() {
        let handle = std::thread::Builder::new()
            .name("tuulik-ai-sync-bridge".to_owned())
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|err| AiError::Unavailable {
                        provider: "runtime".to_owned(),
                        reason: format!("failed to build tokio runtime: {err}"),
                    })?;
                rt.block_on(fut)
            })
            .map_err(|err| AiError::Unavailable {
                provider: "runtime".to_owned(),
                reason: format!("failed to spawn sync bridge thread: {err}"),
            })?;
        handle.join().map_err(|_| AiError::Unavailable {
            provider: "runtime".to_owned(),
            reason: "sync bridge thread panicked".to_owned(),
        })?
    } else {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|err| AiError::Unavailable {
                provider: "runtime".to_owned(),
                reason: format!("failed to build tokio runtime: {err}"),
            })?;
        rt.block_on(fut)
    }
}
