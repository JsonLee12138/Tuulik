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

/// Default request timeout for AI provider calls (`20s`).
pub const DEFAULT_AI_HTTP_TIMEOUT: Duration = Duration::from_secs(20);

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
    pub timeout: Duration,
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

/// Execute an HTTP/1.1 request with strict timeout, cooperative cancellation,
/// optional loopback DNS-rebinding defense, and zero automatic redirects.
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

#[allow(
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
) -> Result<HttpResponse, AiError> {
    // Resolve host explicitly so loopback-only endpoints verify EVERY resolved
    // IP address against `IpAddr::is_loopback()` before dialing (defeating DNS
    // rebinding / dual-record SSRF bypasses).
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

    let mut tcp = connect_first_addr(provider, &resolved).await?;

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
        )
        .await?
    } else {
        exchange_http1(
            provider,
            method,
            &mut tcp,
            &request_bytes,
            policy.max_response_bytes,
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
    let mut head = Zeroizing::new(format!(
        "{method} {path_and_query} HTTP/1.1\r\n\
         Host: {host_header}\r\n\
         User-Agent: Tuulik/{}\r\n\
         Accept: application/json\r\n\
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
        let size_line = std::str::from_utf8(&body[..crlf]).map_err(|_| {
            AiError::InvalidResponse("invalid chunk size line".to_owned())
        })?;
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16).map_err(|_| {
            AiError::InvalidResponse(format!(
                "invalid HTTP chunk hex size `{size_hex}`"
            ))
        })?;
        body = &body[crlf + 2..];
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
        if &body[size..needed] != b"\r\n" {
            return Err(AiError::InvalidResponse(
                "missing CRLF after HTTP chunk".to_owned(),
            ));
        }
        body = &body[needed..];
    }
}

fn framing_satisfied_on_eof(
    raw: &[u8],
    header_end: Option<(usize, BodyFraming)>,
) -> bool {
    let Some((body_start, framing)) = header_end else {
        return false;
    };
    let body = &raw[body_start..];
    match framing {
        BodyFraming::Empty | BodyFraming::UntilEof => true,
        BodyFraming::ContentLength(expected) => body.len() >= expected,
        BodyFraming::Chunked => is_chunked_body_complete(body).unwrap_or(false),
    }
}

async fn exchange_http1<S>(
    provider: &str,
    method: &str,
    stream: &mut S,
    request_bytes: &[u8],
    max_response_bytes: usize,
) -> Result<Vec<u8>, AiError>
where
    S: AsyncRead + AsyncWrite + Unpin,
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

    let mut raw = Vec::new();
    let mut buf = [0_u8; 4096];
    let mut header_end: Option<(usize, BodyFraming)> = None;
    loop {
        let n = match stream.read(&mut buf).await {
            Ok(0) => break,
            Ok(n) => n,
            Err(err)
                if err.kind() == std::io::ErrorKind::UnexpectedEof
                    && framing_satisfied_on_eof(&raw, header_end) =>
            {
                break;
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
        raw.extend_from_slice(&buf[..n]);

        if header_end.is_none()
            && let Some(split) = raw.windows(4).position(|w| w == b"\r\n\r\n")
        {
            let framing = inspect_response_framing(
                &raw[..split],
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
                    if is_chunked_body_complete(&raw[body_start..])? =>
                {
                    break;
                }
                BodyFraming::ContentLength(_)
                | BodyFraming::Chunked
                | BodyFraming::UntilEof => {}
            }
        }
    }

    if let Some((body_start, BodyFraming::ContentLength(expected))) = header_end
        && raw.len().saturating_sub(body_start) < expected
    {
        return Err(AiError::InvalidResponse(
            "truncated HTTP response body".to_owned(),
        ));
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
    let header_str = std::str::from_utf8(&raw[..split]).map_err(|_| {
        AiError::InvalidResponse("non-UTF-8 HTTP response headers".to_owned())
    })?;
    let body_bytes = &raw[split + 4..];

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
        AiError::InvalidResponse("non-UTF-8 HTTP response body".to_owned())
    })?;
    Ok(HttpResponse { status, body })
}

fn decode_chunked_body(mut input: &[u8]) -> Result<Vec<u8>, AiError> {
    let mut out = Vec::new();
    let mut saw_terminator = false;
    while let Some(crlf) = input.windows(2).position(|w| w == b"\r\n") {
        let size_line = std::str::from_utf8(&input[..crlf]).map_err(|_| {
            AiError::InvalidResponse("invalid chunk size line".to_owned())
        })?;
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16).map_err(|_| {
            AiError::InvalidResponse(format!(
                "invalid HTTP chunk hex size `{size_hex}`"
            ))
        })?;
        input = &input[crlf + 2..];
        if size == 0 {
            saw_terminator = true;
            break;
        }
        if input.len() < size {
            return Err(AiError::InvalidResponse(
                "truncated HTTP chunk body".to_owned(),
            ));
        }
        out.extend_from_slice(&input[..size]);
        input = &input[size..];
        if input.starts_with(b"\r\n") {
            input = &input[2..];
        } else {
            return Err(AiError::InvalidResponse(
                "missing CRLF after HTTP chunk".to_owned(),
            ));
        }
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
