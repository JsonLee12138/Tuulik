//! RFC 8058 One-Click (`List-Unsubscribe` + `List-Unsubscribe-Post`) header
//! parser and strict SSRF-hardened HTTPS client.

use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::time::Duration;

use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::{Instant, timeout, timeout_at};
use tuulik_core::{
    UnsubscribeMethod, UnsubscribeSenderResponseDto, UnsubscribeStatus,
};
use url::Url;

use crate::error::MailError;
use crate::oauth::build_rustls_connector;

/// RFC 8058 required form-urlencoded POST body.
pub const RFC8058_ONE_CLICK_BODY: &str = "List-Unsubscribe=One-Click";

/// Network timeout for DNS resolution, TLS connect, POST write, and response
/// read during one-click unsubscribe.
pub const UNSUBSCRIBE_IO_TIMEOUT: Duration = Duration::from_secs(10);

/// Maximum HTTP response payload read from an unsubscribe endpoint (64 KiB).
pub const MAX_UNSUBSCRIBE_RESPONSE_BYTES: usize = 64 * 1024;

/// Boxed future alias for async unsubscribe network operations.
pub type BoxUnsubscribeFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, MailError>> + Send + 'a>>;

/// Structured representation parsed from RFC 2369 `List-Unsubscribe` and RFC
/// 8058 `List-Unsubscribe-Post` headers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedUnsubscribeHeaders {
    /// Any `http://` or `https://` candidate URLs found in order (valid
    /// `https://` targets are prioritized before `http://` during selection).
    pub web_urls: Vec<String>,
    /// Extracted `https://` URLs in header order.
    pub https_urls: Vec<String>,
    /// Extracted `mailto:` URIs in header order.
    pub mailto_urls: Vec<String>,
    /// True iff `List-Unsubscribe-Post` declares `List-Unsubscribe=One-Click`.
    pub one_click_post: bool,
}

/// Validated `https://` unsubscribe target passing static SSRF checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedUnsubscribeUrl {
    pub raw_url: String,
    pub host: String,
    pub port: u16,
    pub path_and_query: String,
    pub literal_ip: Option<IpAddr>,
}

/// Asynchronous DNS resolution abstraction enabling deterministic DNS-rebinding
/// tests.
pub trait DnsResolver: Send + Sync {
    fn resolve<'a>(
        &'a self,
        host: &'a str,
        port: u16,
    ) -> BoxUnsubscribeFuture<'a, Vec<SocketAddr>>;
}

/// Production Tokio async DNS resolver backed by [`tokio::net::lookup_host`].
#[derive(Clone, Copy, Debug, Default)]
pub struct TokioDnsResolver;

impl DnsResolver for TokioDnsResolver {
    fn resolve<'a>(
        &'a self,
        host: &'a str,
        port: u16,
    ) -> BoxUnsubscribeFuture<'a, Vec<SocketAddr>> {
        Box::pin(async move {
            let addrs = timeout(
                UNSUBSCRIBE_IO_TIMEOUT,
                tokio::net::lookup_host((host, port)),
            )
            .await
            .map_err(|_| {
                MailError::Transport(format!(
                    "DNS resolution timed out for `{host}`"
                ))
            })?
            .map_err(|err| {
                MailError::Transport(format!(
                    "DNS resolution failed for `{host}`: {err}"
                ))
            })?;
            Ok(addrs.collect())
        })
    }
}

/// Raw HTTP status returned by an [`UnsubscribeHttpTransport`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnsubscribeHttpResponse {
    pub status: u16,
}

/// HTTP POST transport executed against an already DNS-pinned [`SocketAddr`].
pub trait UnsubscribeHttpTransport: Send + Sync {
    fn post_one_click<'a>(
        &'a self,
        target: &'a ValidatedUnsubscribeUrl,
        pinned_addr: SocketAddr,
    ) -> BoxUnsubscribeFuture<'a, UnsubscribeHttpResponse>;
}

/// Pure-Rust HTTPS client backed by `tokio-rustls` + `webpki-roots` that dials
/// only the pre-validated pinned [`SocketAddr`] (zero re-resolution, zero
/// redirect following).
#[derive(Clone, Copy, Debug, Default)]
pub struct RustlsUnsubscribeTransport;

impl RustlsUnsubscribeTransport {
    /// Execute an RFC 8058 `POST` over TLS against `pinned_addr`, enforcing
    /// a single overall `deadline` across TCP connect, TLS handshake, request
    /// write, and bounded HTTP response-header read.
    pub async fn post_one_click_with_deadline(
        &self,
        target: &ValidatedUnsubscribeUrl,
        pinned_addr: SocketAddr,
        deadline: Instant,
    ) -> Result<UnsubscribeHttpResponse, MailError> {
        timeout_at(deadline, async {
            let connector = build_rustls_connector()?;
            let server_name = ServerName::try_from(target.host.clone())
                .map_err(|err| {
                    MailError::Transport(format!(
                        "invalid TLS server name `{}`: {err}",
                        target.host
                    ))
                })?;

            let tcp = TcpStream::connect(pinned_addr).await.map_err(|err| {
                MailError::Transport(format!(
                    "unsubscribe TCP connect failed: {err}"
                ))
            })?;

            let mut tls = connector.connect(server_name, tcp).await?;
            send_one_click_over_stream(&mut tls, target, deadline).await
        })
        .await
        .map_err(|_| {
            MailError::Transport(
                "unsubscribe HTTP/TLS request timed out".to_owned(),
            )
        })?
    }
}

/// Write an RFC 8058 One-Click `POST` over any already-connected `stream` and
/// read only up to the HTTP response-header terminator `\r\n\r\n` under a
/// single `deadline`.
///
/// Never waits for EOF and never rejects response bodies exceeding 64 KiB (only
/// header blocks before `\r\n\r\n` are bounded by
/// [`MAX_UNSUBSCRIBE_RESPONSE_BYTES`]).
pub async fn send_one_click_over_stream<S>(
    stream: &mut S,
    target: &ValidatedUnsubscribeUrl,
    deadline: Instant,
) -> Result<UnsubscribeHttpResponse, MailError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
{
    timeout_at(deadline, async {
        let host_header = format_host_header(target);
        let request = format!(
            "POST {} HTTP/1.1\r\n\
             Host: {host_header}\r\n\
             User-Agent: Tuulik/{}\r\n\
             Content-Type: application/x-www-form-urlencoded\r\n\
             Connection: close\r\n\
             Content-Length: {}\r\n\r\n{}",
            target.path_and_query,
            env!("CARGO_PKG_VERSION"),
            RFC8058_ONE_CLICK_BODY.len(),
            RFC8058_ONE_CLICK_BODY,
        );
        stream.write_all(request.as_bytes()).await?;
        stream.flush().await?;

        let mut raw = Vec::new();
        let mut buf = [0_u8; 4096];
        let header_end = loop {
            let n = stream.read(&mut buf).await?;
            if n == 0 {
                return Err(MailError::Protocol(
                    "malformed HTTP response from unsubscribe server"
                        .to_owned(),
                ));
            }
            let prev_len = raw.len();
            let max_append = MAX_UNSUBSCRIBE_RESPONSE_BYTES
                .saturating_add(4)
                .saturating_sub(prev_len);
            if let Some(chunk) = buf.get(..n.min(max_append)) {
                raw.extend_from_slice(chunk);
            }

            let scan_start = prev_len.saturating_sub(3);
            if let Some(scan_slice) = raw.get(scan_start..)
                && let Some(rel) =
                    scan_slice.windows(4).position(|w| w == b"\r\n\r\n")
            {
                let split = scan_start + rel;
                if split > MAX_UNSUBSCRIBE_RESPONSE_BYTES {
                    return Err(MailError::Protocol(
                        "unsubscribe response headers exceeded 64 KiB ceiling"
                            .to_owned(),
                    ));
                }
                break split;
            }
            if raw.len() > MAX_UNSUBSCRIBE_RESPONSE_BYTES {
                return Err(MailError::Protocol(
                    "unsubscribe response headers exceeded 64 KiB ceiling"
                        .to_owned(),
                ));
            }
        };

        let header_bytes = raw.get(..header_end).unwrap_or(&raw);
        let status = parse_status_from_header_bytes(header_bytes)?;
        Ok(UnsubscribeHttpResponse { status })
    })
    .await
    .map_err(|_| {
        MailError::Transport("unsubscribe HTTP request timed out".to_owned())
    })?
}

impl UnsubscribeHttpTransport for RustlsUnsubscribeTransport {
    fn post_one_click<'a>(
        &'a self,
        target: &'a ValidatedUnsubscribeUrl,
        pinned_addr: SocketAddr,
    ) -> BoxUnsubscribeFuture<'a, UnsubscribeHttpResponse> {
        Box::pin(async move {
            let deadline = Instant::now() + UNSUBSCRIBE_IO_TIMEOUT;
            self.post_one_click_with_deadline(target, pinned_addr, deadline)
                .await
        })
    }
}

fn parse_status_from_header_bytes(
    header_bytes: &[u8],
) -> Result<u16, MailError> {
    let header_str = std::str::from_utf8(header_bytes).map_err(|_| {
        MailError::Protocol(
            "non-UTF-8 HTTP headers from unsubscribe server".to_owned(),
        )
    })?;
    let status_line = header_str.lines().next().ok_or_else(|| {
        MailError::Protocol(
            "empty HTTP status line from unsubscribe server".to_owned(),
        )
    })?;
    status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| {
            MailError::Protocol(format!(
                "invalid HTTP status line `{status_line}` from unsubscribe server"
            ))
        })
}

/// Parse RFC 2369 `List-Unsubscribe` bracketed URIs and RFC 8058
/// `List-Unsubscribe-Post` flag.
pub fn parse_unsubscribe_headers(
    list_unsubscribe: Option<&str>,
    list_unsub_post: Option<&str>,
) -> ParsedUnsubscribeHeaders {
    let mut parsed = ParsedUnsubscribeHeaders {
        one_click_post: has_one_click_post(list_unsub_post),
        ..ParsedUnsubscribeHeaders::default()
    };

    let Some(raw) = list_unsubscribe.map(str::trim).filter(|s| !s.is_empty())
    else {
        return parsed;
    };

    for uri in extract_angle_bracketed_uris(raw) {
        if let Ok(url) = Url::parse(&uri) {
            match url.scheme() {
                "https" => {
                    parsed.https_urls.push(uri.clone());
                    parsed.web_urls.push(uri);
                }
                "http" => {
                    parsed.web_urls.push(uri);
                }
                "mailto" => {
                    parsed.mailto_urls.push(uri);
                }
                _ => {}
            }
        } else {
            // Preserve malformed `http`/`https` strings for explicit failure
            // reporting rather than silently dropping them.
            let lower = uri.to_ascii_lowercase();
            if lower.starts_with("http://") || lower.starts_with("https://") {
                parsed.web_urls.push(uri);
            }
        }
    }

    parsed
}

/// Return `true` only if `ip` is a globally routable public unicast IP
/// address safe for outbound server-initiated HTTP requests.
pub const fn is_public_unicast_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_ipv4(v4),
        IpAddr::V6(v6) => is_public_ipv6(v6),
    }
}

/// Validate a raw `List-Unsubscribe` HTTP/HTTPS URL against strict SSRF rules
/// prior to DNS resolution.
pub fn validate_unsubscribe_url(
    raw: &str,
) -> Result<ValidatedUnsubscribeUrl, MailError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return Err(MailError::Protocol(
            "unsubscribe URL is empty or contains control characters"
                .to_owned(),
        ));
    }

    let parsed = Url::parse(trimmed).map_err(|err| {
        MailError::Protocol(format!(
            "invalid unsubscribe URL `{trimmed}`: {err}"
        ))
    })?;
    if parsed.scheme() != "https" {
        return Err(MailError::Protocol(format!(
            "unsubscribe URL must use HTTPS (got `{}`)",
            parsed.scheme()
        )));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(MailError::Protocol(
            "unsubscribe URL must not contain userinfo credentials".to_owned(),
        ));
    }

    let raw_host = parsed.host_str().ok_or_else(|| {
        MailError::Protocol("unsubscribe URL missing host".to_owned())
    })?;
    let host_no_brackets = raw_host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(raw_host);

    if let Ok(ip) = host_no_brackets.parse::<IpAddr>() {
        if !is_public_unicast_ip(ip) {
            return Err(MailError::Protocol(format!(
                "blocked non-public IP literal `{ip}` in unsubscribe URL"
            )));
        }
        return Ok(build_validated_target(
            trimmed,
            &parsed,
            host_no_brackets,
            Some(ip),
        ));
    }

    let host_norm = host_no_brackets.trim_end_matches('.').to_ascii_lowercase();
    if is_forbidden_hostname(&host_norm) {
        return Err(MailError::Protocol(format!(
            "blocked local/internal hostname `{host_no_brackets}` in unsubscribe URL"
        )));
    }

    Ok(build_validated_target(
        trimmed,
        &parsed,
        host_norm.as_str(),
        None,
    ))
}

/// Resolve `target` through `resolver` and enforce that EVERY resolved IP
/// address is public before pinning one [`SocketAddr`] for direct dialing.
pub async fn resolve_and_pin_public_addr<R: DnsResolver + ?Sized>(
    target: &ValidatedUnsubscribeUrl,
    resolver: &R,
) -> Result<SocketAddr, MailError> {
    if let Some(ip) = target.literal_ip {
        if !is_public_unicast_ip(ip) {
            return Err(MailError::Protocol(format!(
                "blocked non-public IP literal `{ip}`"
            )));
        }
        return Ok(SocketAddr::new(ip, target.port));
    }

    let addrs = resolver.resolve(&target.host, target.port).await?;
    if addrs.is_empty() {
        return Err(MailError::Transport(format!(
            "DNS resolution returned no addresses for `{}`",
            target.host
        )));
    }

    for addr in &addrs {
        if !is_public_unicast_ip(addr.ip()) {
            return Err(MailError::Protocol(format!(
                "blocked DNS resolution to non-public IP `{}` for `{}`",
                addr.ip(),
                target.host
            )));
        }
    }

    let first = addrs.first().ok_or_else(|| {
        MailError::Transport("DNS resolution returned no addresses".to_owned())
    })?;
    Ok(SocketAddr::new(first.ip(), target.port))
}

/// Execute RFC 8058 One-Click unsubscribe (or resolve `mailto:` / `unsupported`
/// fallback) with SSRF protection, DNS pinning, and strict no-redirect handling.
pub async fn execute_rfc8058_unsubscribe<
    R: DnsResolver + ?Sized,
    T: UnsubscribeHttpTransport + ?Sized,
>(
    list_unsubscribe: Option<&str>,
    list_unsub_post: Option<&str>,
    resolver: &R,
    transport: &T,
) -> UnsubscribeSenderResponseDto {
    execute_rfc8058_unsubscribe_with_timeout(
        list_unsubscribe,
        list_unsub_post,
        resolver,
        transport,
        UNSUBSCRIBE_IO_TIMEOUT,
    )
    .await
}

/// Variant of [`execute_rfc8058_unsubscribe`] applying an explicit single
/// total `total_timeout` across DNS resolution and HTTP/TLS `POST`.
pub async fn execute_rfc8058_unsubscribe_with_timeout<
    R: DnsResolver + ?Sized,
    T: UnsubscribeHttpTransport + ?Sized,
>(
    list_unsubscribe: Option<&str>,
    list_unsub_post: Option<&str>,
    resolver: &R,
    transport: &T,
    total_timeout: Duration,
) -> UnsubscribeSenderResponseDto {
    let parsed = parse_unsubscribe_headers(list_unsubscribe, list_unsub_post);

    if parsed.one_click_post
        && let Some(candidate_url) = parsed
            .https_urls
            .first()
            .or_else(|| parsed.web_urls.first())
    {
        return execute_https_one_click(
            candidate_url,
            resolver,
            transport,
            total_timeout,
        )
        .await;
    }

    if let Some(mailto) = parsed
        .mailto_urls
        .iter()
        .find(|u| !u.chars().any(char::is_control))
    {
        return UnsubscribeSenderResponseDto {
            status: UnsubscribeStatus::MailtoRequired,
            method: UnsubscribeMethod::Mailto,
            target: Some(mailto.clone()),
            message: "sender requires manual mailto unsubscribe".to_owned(),
        };
    }

    if let Some(web_url) = parsed
        .https_urls
        .first()
        .or_else(|| parsed.web_urls.first())
    {
        let reason = if parsed.one_click_post {
            "no valid HTTPS target for RFC 8058 One-Click unsubscribe"
        } else {
            "missing `List-Unsubscribe-Post: List-Unsubscribe=One-Click` header for automated HTTPS unsubscribe"
        };
        return UnsubscribeSenderResponseDto {
            status: UnsubscribeStatus::Unsupported,
            method: UnsubscribeMethod::None,
            target: Some(web_url.clone()),
            message: reason.to_owned(),
        };
    }

    UnsubscribeSenderResponseDto {
        status: UnsubscribeStatus::Unsupported,
        method: UnsubscribeMethod::None,
        target: None,
        message: "message has no usable List-Unsubscribe header".to_owned(),
    }
}

async fn execute_https_one_click<
    R: DnsResolver + ?Sized,
    T: UnsubscribeHttpTransport + ?Sized,
>(
    candidate_url: &str,
    resolver: &R,
    transport: &T,
    total_timeout: Duration,
) -> UnsubscribeSenderResponseDto {
    let target = match validate_unsubscribe_url(candidate_url) {
        Ok(v) => v,
        Err(err) => {
            return UnsubscribeSenderResponseDto {
                status: UnsubscribeStatus::Failed,
                method: UnsubscribeMethod::Rfc8058OneClick,
                target: Some(candidate_url.to_owned()),
                message: err.to_string(),
            };
        }
    };

    let deadline = Instant::now() + total_timeout;
    let Ok(post_res) = timeout_at(deadline, async {
        let pinned_addr =
            resolve_and_pin_public_addr(&target, resolver).await?;
        transport.post_one_click(&target, pinned_addr).await
    })
    .await
    else {
        return UnsubscribeSenderResponseDto {
            status: UnsubscribeStatus::Failed,
            method: UnsubscribeMethod::Rfc8058OneClick,
            target: Some(candidate_url.to_owned()),
            message: "RFC 8058 One-Click unsubscribe timed out".to_owned(),
        };
    };

    match post_res {
        Ok(resp) if (200..300).contains(&resp.status) => {
            UnsubscribeSenderResponseDto {
                status: UnsubscribeStatus::Unsubscribed,
                method: UnsubscribeMethod::Rfc8058OneClick,
                target: Some(candidate_url.to_owned()),
                message: format!(
                    "RFC 8058 One-Click unsubscribe succeeded (HTTP {})",
                    resp.status
                ),
            }
        }
        Ok(resp) if (300..400).contains(&resp.status) => {
            UnsubscribeSenderResponseDto {
                status: UnsubscribeStatus::Failed,
                method: UnsubscribeMethod::Rfc8058OneClick,
                target: Some(candidate_url.to_owned()),
                message: format!(
                    "RFC 8058 One-Click refused HTTP {} redirect",
                    resp.status
                ),
            }
        }
        Ok(resp) => UnsubscribeSenderResponseDto {
            status: UnsubscribeStatus::Failed,
            method: UnsubscribeMethod::Rfc8058OneClick,
            target: Some(candidate_url.to_owned()),
            message: format!(
                "RFC 8058 One-Click POST returned HTTP {}",
                resp.status
            ),
        },
        Err(err) => UnsubscribeSenderResponseDto {
            status: UnsubscribeStatus::Failed,
            method: UnsubscribeMethod::Rfc8058OneClick,
            target: Some(candidate_url.to_owned()),
            message: err.to_string(),
        },
    }
}

fn has_one_click_post(raw: Option<&str>) -> bool {
    let Some(value) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    value.split(';').any(|part| {
        part.split_once('=').is_some_and(|(k, v)| {
            k.trim().eq_ignore_ascii_case("list-unsubscribe")
                && v.trim().eq_ignore_ascii_case("one-click")
        })
    })
}

fn extract_angle_bracketed_uris(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = raw;
    while let Some(open_idx) = rest.find('<') {
        let after_open = &rest[open_idx + 1..];
        let Some(close_idx) = after_open.find('>') else {
            break;
        };
        let uri = after_open[..close_idx].trim();
        if !uri.is_empty() {
            out.push(uri.to_owned());
        }
        rest = &after_open[close_idx + 1..];
    }
    out
}

fn build_validated_target(
    raw_url: &str,
    parsed: &Url,
    host: &str,
    literal_ip: Option<IpAddr>,
) -> ValidatedUnsubscribeUrl {
    let port = parsed.port_or_known_default().unwrap_or(443);
    let mut path_and_query = if parsed.path().is_empty() {
        "/".to_owned()
    } else {
        parsed.path().to_owned()
    };
    if let Some(q) = parsed.query() {
        path_and_query.push('?');
        path_and_query.push_str(q);
    }
    ValidatedUnsubscribeUrl {
        raw_url: raw_url.to_owned(),
        host: host.to_owned(),
        port,
        path_and_query,
        literal_ip,
    }
}

fn format_host_header(target: &ValidatedUnsubscribeUrl) -> String {
    let base = match target.literal_ip {
        Some(IpAddr::V6(v6)) => format!("[{v6}]"),
        _ => target.host.clone(),
    };
    if target.port == 443 {
        base
    } else {
        format!("{base}:{}", target.port)
    }
}

fn is_forbidden_hostname(host_norm: &str) -> bool {
    let Some((_, tld)) = host_norm.rsplit_once('.') else {
        return true;
    };
    host_norm.is_empty()
        || host_norm == "localhost"
        || matches!(
            tld,
            "localhost"
                | "local"
                | "internal"
                | "localdomain"
                | "lan"
                | "arpa"
                | "intranet"
                | "corp"
                | "home"
        )
}

const fn is_public_ipv4(v4: Ipv4Addr) -> bool {
    let oct = v4.octets();
    let is_cgnat = oct[0] == 100 && (oct[1] & 0b1100_0000) == 64;
    let is_ietf_protocol = oct[0] == 192 && oct[1] == 0 && oct[2] == 0;
    let is_benchmarking = oct[0] == 198 && (oct[1] & 0xfe) == 18;
    let is_reserved_high = oct[0] >= 240;
    !(v4.is_unspecified()
        || oct[0] == 0
        || v4.is_private()
        || v4.is_loopback()
        || v4.is_link_local()
        || v4.is_documentation()
        || v4.is_multicast()
        || v4.is_broadcast()
        || is_cgnat
        || is_ietf_protocol
        || is_benchmarking
        || is_reserved_high)
}

const fn is_public_ipv6(v6: Ipv6Addr) -> bool {
    if let Some(mapped) = v6.to_ipv4_mapped() {
        return is_public_ipv4(mapped);
    }
    let seg = v6.segments();
    // Deprecated IPv4-compatible `::/96` (`::` and `::1` also handled below)
    if seg[0] == 0
        && seg[1] == 0
        && seg[2] == 0
        && seg[3] == 0
        && seg[4] == 0
        && seg[5] == 0
    {
        if v6.is_unspecified() || v6.is_loopback() {
            return false;
        }
        let oct = v6.octets();
        let compat_v4 = Ipv4Addr::new(oct[12], oct[13], oct[14], oct[15]);
        return is_public_ipv4(compat_v4);
    }
    let is_ula = (seg[0] & 0xfe00) == 0xfc00;
    let is_link_local = (seg[0] & 0xffc0) == 0xfe80;
    let is_site_local = (seg[0] & 0xffc0) == 0xfec0;
    let is_doc = seg[0] == 0x2001 && seg[1] == 0x0db8;
    let is_teredo = seg[0] == 0x2001 && seg[1] == 0x0000;
    let is_6to4 = seg[0] == 0x2002;
    let is_nat64 = seg[0] == 0x0064 && seg[1] == 0xff9b;
    let is_benchmarking = seg[0] == 0x2001 && seg[1] == 0x0002 && seg[2] == 0;
    // RFC 6666 IPv6 Discard-Only prefix `100::/64`.
    let is_discard_only =
        seg[0] == 0x0100 && seg[1] == 0 && seg[2] == 0 && seg[3] == 0;
    !(v6.is_unspecified()
        || v6.is_loopback()
        || v6.is_multicast()
        || is_ula
        || is_link_local
        || is_site_local
        || is_doc
        || is_teredo
        || is_6to4
        || is_nat64
        || is_benchmarking
        || is_discard_only)
}
