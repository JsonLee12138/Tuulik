//! Shared pure-Rust networking layer for IMAP and `OAuth2` HTTPS.
//!
//! Covers proxy tunneling (`HTTP CONNECT` & RFC 1928 `SOCKS5`/`SOCKS5h`),
//! socket keepalive (`TCP_NODELAY` + `SO_KEEPALIVE`), dual-stack address
//! fallback, split `rustls` TLS configs (session resumption disabled),
//! explicit `STARTTLS` (port 143), and bounded handshake retries.

use std::collections::BTreeSet;
use std::fmt;
use std::future::Future;
use std::io::{self, ErrorKind};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use rand_core::{OsRng, RngCore};
use rustls::client::Resumption;
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use socket2::{SockRef, TcpKeepalive};
use tokio::io::{
    AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt,
    BufReader,
};
use tokio::net::{TcpStream, lookup_host};
use tokio::time::{Instant, sleep, timeout, timeout_at};
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use url::Url;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::error::MailError;
use crate::imap::wire::{
    MAX_IMAP_LINE_BYTES, extract_bracketed_section, parse_tagged_line,
    strip_prefix_ignore_ascii_case,
};

/// Default per-attempt cap across DNS / TCP / Proxy / STARTTLS / TLS
/// handshake (`5s`).
pub const DEFAULT_HANDSHAKE_ATTEMPT_TIMEOUT: Duration = Duration::from_secs(5);

/// Minimum time budget reserved after any handshake retry so subsequent IMAP
/// authentication or `OAuth2` HTTP exchange is never starved (`3s`).
pub const MIN_AUTH_RESERVE_BUDGET: Duration = Duration::from_secs(3);

/// Maximum number of handshake dial attempts (initial + 2 transient retries).
pub const MAX_HANDSHAKE_ATTEMPTS: usize = 3;

/// Default total handshake budget for background IMAP sync / `IDLE` / outbox
/// connections (`20s`).
pub const DEFAULT_IMAP_HANDSHAKE_BUDGET: Duration = Duration::from_secs(20);

/// TCP keepalive idle time (`60s`).
pub const TCP_KEEPALIVE_IDLE: Duration = Duration::from_mins(1);

/// TCP keepalive probe interval (`15s`).
pub const TCP_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(15);

/// Maximum HTTP CONNECT proxy response header bytes (`8 KiB`).
const MAX_PROXY_HEADER_BYTES: usize = 8 * 1024;

/// Maximum untagged lines read during plaintext `CAPABILITY` / `STARTTLS`
/// pre-TLS negotiation.
const MAX_STARTTLS_PREAUTH_LINES: usize = 256;

/// Handshake/transport stage attached to sanitized network errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkStage {
    DnsLookup,
    TcpConnect,
    ProxyHandshake,
    StartTlsGreeting,
    StartTlsCapability,
    StartTlsUpgrade,
    TlsHandshake,
    OAuthHttpRead,
}

impl NetworkStage {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DnsLookup => "dns_lookup",
            Self::TcpConnect => "tcp_connect",
            Self::ProxyHandshake => "proxy_handshake",
            Self::StartTlsGreeting => "starttls_greeting",
            Self::StartTlsCapability => "starttls_capability",
            Self::StartTlsUpgrade => "starttls_upgrade",
            Self::TlsHandshake => "tls_handshake",
            Self::OAuthHttpRead => "oauth_http_read",
        }
    }
}

impl fmt::Display for NetworkStage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Proxy mode attached to sanitized network diagnostics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyMode {
    Direct,
    HttpConnect,
    Socks5,
    Socks5h,
}

impl ProxyMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::HttpConnect => "http_connect",
            Self::Socks5 => "socks5",
            Self::Socks5h => "socks5h",
        }
    }
}

impl fmt::Display for ProxyMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Target protocol selecting proxy environment variable precedence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyTargetKind {
    Imap,
    Smtp,
    OAuthHttps,
}

/// Supported proxy tunnel protocols.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyProtocol {
    HttpConnect,
    Socks5 { remote_dns: bool },
}

/// Optional username/password proxy credentials (zeroized on drop, redacted in
/// `Debug`).
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct ProxyCredentials {
    pub username: String,
    pub password: String,
}

impl fmt::Debug for ProxyCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProxyCredentials")
            .field("username", &"[REDACTED]")
            .field("password", &"[REDACTED]")
            .finish()
    }
}

/// Resolved proxy endpoint and protocol configuration.
#[derive(Clone, PartialEq, Eq)]
pub struct ProxyConfig {
    pub protocol: ProxyProtocol,
    pub host: String,
    pub port: u16,
    pub credentials: Option<ProxyCredentials>,
    pub http_basic_auth: Option<Zeroizing<String>>,
}

impl fmt::Debug for ProxyConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProxyConfig")
            .field("protocol", &self.protocol)
            .field("host", &self.host)
            .field("port", &self.port)
            .field(
                "has_credentials",
                &(self.credentials.is_some() || self.http_basic_auth.is_some()),
            )
            .finish()
    }
}

impl ProxyConfig {
    pub const fn mode(&self) -> ProxyMode {
        match self.protocol {
            ProxyProtocol::HttpConnect => ProxyMode::HttpConnect,
            ProxyProtocol::Socks5 { remote_dns: false } => ProxyMode::Socks5,
            ProxyProtocol::Socks5 { remote_dns: true } => ProxyMode::Socks5h,
        }
    }
}

/// Connected IMAP stream paired with an optional plaintext greeting already
/// consumed during explicit `STARTTLS` negotiation (`port == 143`).
pub struct ConnectedImapStream<S> {
    pub stream: S,
    pub greeting_consumed: Option<String>,
}

impl<S> fmt::Debug for ConnectedImapStream<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectedImapStream")
            .field("greeting_consumed", &self.greeting_consumed.is_some())
            .finish_non_exhaustive()
    }
}

impl<S> ConnectedImapStream<S> {
    pub const fn new(stream: S, greeting_consumed: Option<String>) -> Self {
        Self {
            stream,
            greeting_consumed,
        }
    }

    pub const fn plain(stream: S) -> Self {
        Self {
            stream,
            greeting_consumed: None,
        }
    }

    pub fn map_stream<T>(
        self,
        f: impl FnOnce(S) -> T,
    ) -> ConnectedImapStream<T> {
        ConnectedImapStream {
            stream: f(self.stream),
            greeting_consumed: self.greeting_consumed,
        }
    }
}

#[derive(Debug)]
pub(crate) struct DialError {
    pub(crate) mail_error: MailError,
    transient: bool,
}

impl DialError {
    const fn permanent(mail_error: MailError) -> Self {
        Self {
            mail_error,
            transient: false,
        }
    }

    const fn transient(mail_error: MailError) -> Self {
        Self {
            mail_error,
            transient: true,
        }
    }
}

/// Format a sanitized transport error carrying `(stage, target, proxy, io_kind)`.
pub fn format_net_error(
    stage: NetworkStage,
    host: &str,
    port: u16,
    proxy_mode: ProxyMode,
    io_kind: Option<ErrorKind>,
    detail: &str,
) -> MailError {
    let target = format_host_port(host, port);
    let kind_label =
        io_kind.map_or_else(|| "none".to_owned(), |k| format!("{k:?}"));
    MailError::Transport(format!(
        "[stage={stage} target={target} proxy={proxy_mode} io_kind={kind_label}] {detail}"
    ))
}

const fn is_transient_io_kind(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::UnexpectedEof
            | ErrorKind::ConnectionReset
            | ErrorKind::ConnectionAborted
            | ErrorKind::BrokenPipe
            | ErrorKind::TimedOut
            | ErrorKind::NotConnected
    )
}

fn map_net_io_error(
    stage: NetworkStage,
    host: &str,
    port: u16,
    proxy_mode: ProxyMode,
    err: &io::Error,
) -> DialError {
    let kind = err.kind();
    let msg = format_net_error(
        stage,
        host,
        port,
        proxy_mode,
        Some(kind),
        &err.to_string(),
    );
    if is_transient_io_kind(kind) {
        DialError::transient(msg)
    } else {
        DialError::permanent(msg)
    }
}

/// Separate `rustls::ClientConfig` for IMAP (`Resumption::disabled()`, strict
/// SNI + `webpki-roots`).
static IMAP_RUSTLS_CLIENT_CONFIG: OnceLock<Result<Arc<ClientConfig>, String>> =
    OnceLock::new();

/// Separate `rustls::ClientConfig` for `OAuth2` HTTPS (`Resumption::disabled()`,
/// strict SNI + `webpki-roots`).
static OAUTH_HTTPS_RUSTLS_CLIENT_CONFIG: OnceLock<
    Result<Arc<ClientConfig>, String>,
> = OnceLock::new();

/// Separate `rustls::ClientConfig` for SMTP (`Resumption::disabled()`, strict
/// SNI + `webpki-roots`).
static SMTP_RUSTLS_CLIENT_CONFIG: OnceLock<Result<Arc<ClientConfig>, String>> =
    OnceLock::new();

fn build_client_config_with_roots(
    root_store: RootCertStore,
) -> Result<ClientConfig, String> {
    ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map(|builder| {
        let mut cfg = builder
            .with_root_certificates(root_store)
            .with_no_client_auth();
        // Disable cross-connection TLS session tickets/IDs so proxy multi-egress
        // switching never triggers `tls handshake eof` on stale tickets.
        cfg.resumption = Resumption::disabled();
        cfg
    })
    .map_err(|err| format!("rustls config error: {err}"))
}

fn build_no_resumption_client_config() -> Result<Arc<ClientConfig>, String> {
    let mut root_store = RootCertStore::empty();
    root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    build_client_config_with_roots(root_store).map(Arc::new)
}

pub(crate) fn imap_rustls_client_config() -> Result<Arc<ClientConfig>, MailError>
{
    let cached = IMAP_RUSTLS_CLIENT_CONFIG
        .get_or_init(build_no_resumption_client_config);
    match cached {
        Ok(config) => Ok(Arc::clone(config)),
        Err(reason) => Err(MailError::Transport(reason.clone())),
    }
}

pub(crate) fn oauth_https_rustls_client_config()
-> Result<Arc<ClientConfig>, MailError> {
    let cached = OAUTH_HTTPS_RUSTLS_CLIENT_CONFIG
        .get_or_init(build_no_resumption_client_config);
    match cached {
        Ok(config) => Ok(Arc::clone(config)),
        Err(reason) => Err(MailError::Transport(reason.clone())),
    }
}

pub(crate) fn smtp_rustls_client_config() -> Result<Arc<ClientConfig>, MailError>
{
    let cached = SMTP_RUSTLS_CLIENT_CONFIG
        .get_or_init(build_no_resumption_client_config);
    match cached {
        Ok(config) => Ok(Arc::clone(config)),
        Err(reason) => Err(MailError::Transport(reason.clone())),
    }
}

/// Build an IMAP `TlsConnector` backed by `IMAP_RUSTLS_CLIENT_CONFIG`.
pub(crate) fn imap_tls_connector() -> Result<TlsConnector, MailError> {
    Ok(TlsConnector::from(imap_rustls_client_config()?))
}

/// Build an `OAuth2` HTTPS `TlsConnector` backed by
/// `OAUTH_HTTPS_RUSTLS_CLIENT_CONFIG`.
pub(crate) fn oauth_https_tls_connector() -> Result<TlsConnector, MailError> {
    Ok(TlsConnector::from(oauth_https_rustls_client_config()?))
}

/// Build an SMTP `TlsConnector` backed by `SMTP_RUSTLS_CLIENT_CONFIG`.
pub(crate) fn smtp_tls_connector() -> Result<TlsConnector, MailError> {
    Ok(TlsConnector::from(smtp_rustls_client_config()?))
}

pub(crate) fn strip_ipv6_brackets(host: &str) -> &str {
    host.strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host)
}

fn format_authority_host(host: &str) -> String {
    let bare = strip_ipv6_brackets(host);
    if bare.contains(':') {
        format!("[{bare}]")
    } else {
        bare.to_owned()
    }
}

pub(crate) fn format_host_port(host: &str, port: u16) -> String {
    format!("{}:{port}", format_authority_host(host))
}

pub(crate) fn format_https_host_header(host: &str, port: u16) -> String {
    let authority_host = format_authority_host(host);
    if port == 443 {
        authority_host
    } else {
        format!("{authority_host}:{port}")
    }
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if b == b'%'
            && let (Some(&b1), Some(&b2)) = (bytes.get(i + 1), bytes.get(i + 2))
            && let (Some(hi), Some(lo)) = (hex_nibble(b1), hex_nibble(b2))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(b);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

const fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn split_no_proxy_entry(entry: &str) -> (&str, Option<u16>) {
    let trimmed = entry.trim();
    if let Some(rest) = trimmed.strip_prefix('[')
        && let Some(end) = rest.find(']')
    {
        let host = &rest[..end];
        let after = &rest[end + 1..];
        if let Some(port_str) = after.strip_prefix(':')
            && let Ok(port) = port_str.parse::<u16>()
        {
            return (host, Some(port));
        }
        return (host, None);
    }

    if let Some((host, port_str)) = trimmed.rsplit_once(':')
        && !host.contains(':')
        && let Ok(port) = port_str.parse::<u16>()
    {
        return (host, Some(port));
    }

    (trimmed, None)
}

/// Evaluate `NO_PROXY` rules against `target_host:target_port`.
pub(crate) fn should_bypass_proxy(
    target_host: &str,
    target_port: u16,
    no_proxy: &str,
) -> bool {
    let target = strip_ipv6_brackets(target_host.trim()).to_ascii_lowercase();
    let target = target.trim_end_matches('.');
    if target.is_empty() {
        return false;
    }

    for raw_entry in no_proxy.split(',') {
        let entry = raw_entry.trim();
        if entry.is_empty() {
            continue;
        }
        if entry == "*" {
            return true;
        }
        let (rule_host_raw, rule_port) = split_no_proxy_entry(entry);
        if let Some(port) = rule_port
            && port != target_port
        {
            continue;
        }
        let rule_lower =
            strip_ipv6_brackets(rule_host_raw.trim()).to_ascii_lowercase();
        let suffix = rule_lower.trim_start_matches('.').trim_end_matches('.');
        if suffix.is_empty() {
            continue;
        }
        if suffix.parse::<IpAddr>().is_ok() {
            if target == suffix {
                return true;
            }
        } else if target == suffix
            || (target.len() > suffix.len()
                && target.ends_with(suffix)
                && target.as_bytes().get(target.len() - suffix.len() - 1)
                    == Some(&b'.'))
        {
            return true;
        }
    }
    false
}

fn lookup_non_empty_env(
    env_lookup: &(dyn Fn(&str) -> Option<String> + Sync),
    keys: &[&str],
) -> Option<(String, String)> {
    for &key in keys {
        if let Some(val) = env_lookup(key)
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
        {
            return Some((key.to_owned(), val));
        }
    }
    None
}

/// Resolve proxy settings from environment variables (`TUULIK_IMAP_PROXY`,
/// `ALL_PROXY`, `HTTPS_PROXY`) while respecting `NO_PROXY`.
pub(crate) fn resolve_proxy(
    kind: ProxyTargetKind,
    target_host: &str,
    target_port: u16,
    env_lookup: &(dyn Fn(&str) -> Option<String> + Sync),
) -> Result<Option<ProxyConfig>, MailError> {
    if let Some((_, no_proxy)) =
        lookup_non_empty_env(env_lookup, &["NO_PROXY", "no_proxy"])
        && should_bypass_proxy(target_host, target_port, &no_proxy)
    {
        return Ok(None);
    }

    let keys: &[&str] = match kind {
        ProxyTargetKind::Imap => &[
            "TUULIK_IMAP_PROXY",
            "tuulik_imap_proxy",
            "ALL_PROXY",
            "all_proxy",
            "HTTPS_PROXY",
            "https_proxy",
        ],
        ProxyTargetKind::Smtp => &[
            "TUULIK_SMTP_PROXY",
            "tuulik_smtp_proxy",
            "TUULIK_IMAP_PROXY",
            "tuulik_imap_proxy",
            "ALL_PROXY",
            "all_proxy",
            "HTTPS_PROXY",
            "https_proxy",
        ],
        ProxyTargetKind::OAuthHttps => {
            &["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"]
        }
    };

    let Some((env_name, proxy_raw)) = lookup_non_empty_env(env_lookup, keys)
    else {
        return Ok(None);
    };

    parse_proxy_url(&env_name, &proxy_raw)
}

fn parse_proxy_url(
    env_name: &str,
    proxy_raw: &str,
) -> Result<Option<ProxyConfig>, MailError> {
    let parsed = Url::parse(proxy_raw).map_err(|_| {
        MailError::Transport(format!("invalid {env_name} URL configuration"))
    })?;

    let protocol = match parsed.scheme().to_ascii_lowercase().as_str() {
        "http" => ProxyProtocol::HttpConnect,
        "socks5" => ProxyProtocol::Socks5 { remote_dns: false },
        "socks5h" => ProxyProtocol::Socks5 { remote_dns: true },
        other => {
            return Err(MailError::Transport(format!(
                "unsupported {env_name} scheme `{other}` (supported: http://, socks5://, socks5h://)"
            )));
        }
    };

    let host = parsed
        .host_str()
        .ok_or_else(|| {
            MailError::Transport(format!("{env_name} URL missing host"))
        })?
        .to_owned();
    if host.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(MailError::Transport(format!(
            "{env_name} host contains illegal control characters"
        )));
    }

    let port = match protocol {
        ProxyProtocol::HttpConnect => parsed.port_or_known_default(),
        ProxyProtocol::Socks5 { .. } => parsed.port().or(Some(1080)),
    }
    .filter(|&p| p != 0)
    .ok_or_else(|| {
        MailError::Transport(format!("{env_name} URL missing valid port"))
    })?;

    let (credentials, http_basic_auth) =
        if !parsed.username().is_empty() || parsed.password().is_some() {
            let user = percent_decode_utf8(parsed.username());
            let pass = parsed
                .password()
                .map(percent_decode_utf8)
                .unwrap_or_default();
            let raw_pair = Zeroizing::new(format!("{user}:{pass}"));
            let encoded = Zeroizing::new(format!(
                "Basic {}",
                STANDARD.encode(raw_pair.as_bytes())
            ));
            if encoded.contains(['\r', '\n']) {
                return Err(MailError::Transport(format!(
                    "{env_name} credentials contain illegal characters"
                )));
            }
            let creds = ProxyCredentials {
                username: user,
                password: pass,
            };
            (Some(creds), Some(encoded))
        } else {
            (None, None)
        };

    Ok(Some(ProxyConfig {
        protocol,
        host,
        port,
        credentials,
        http_basic_auth,
    }))
}

/// Apply `TCP_NODELAY = true` and cross-platform `SO_KEEPALIVE` (`60s` idle,
/// `15s` interval) on a connected socket.
pub(crate) fn configure_tcp_socket(stream: &TcpStream) -> io::Result<()> {
    stream.set_nodelay(true)?;
    let keepalive = TcpKeepalive::new()
        .with_time(TCP_KEEPALIVE_IDLE)
        .with_interval(TCP_KEEPALIVE_INTERVAL);
    SockRef::from(stream).set_tcp_keepalive(&keepalive)?;
    Ok(())
}

async fn connect_tcp_with_fallback(
    host: &str,
    port: u16,
    deadline: Instant,
    proxy_mode: ProxyMode,
) -> Result<TcpStream, DialError> {
    let bare_host = strip_ipv6_brackets(host);
    let addrs: Vec<SocketAddr> =
        timeout_at(deadline, lookup_host((bare_host, port)))
            .await
            .map_err(|_| {
                DialError::transient(format_net_error(
                    NetworkStage::DnsLookup,
                    host,
                    port,
                    proxy_mode,
                    Some(ErrorKind::TimedOut),
                    "DNS lookup timed out",
                ))
            })?
            .map_err(|err| {
                let kind = err.kind();
                let mail_err = format_net_error(
                    NetworkStage::DnsLookup,
                    host,
                    port,
                    proxy_mode,
                    Some(kind),
                    &format!("DNS resolution failed: {err}"),
                );
                if is_transient_io_kind(kind) {
                    DialError::transient(mail_err)
                } else {
                    DialError::permanent(mail_err)
                }
            })?
            .collect();

    connect_addrs_with_fallback(host, port, addrs, deadline, proxy_mode).await
}

async fn connect_addrs_with_fallback(
    host: &str,
    port: u16,
    addrs: Vec<SocketAddr>,
    deadline: Instant,
    proxy_mode: ProxyMode,
) -> Result<TcpStream, DialError> {
    if addrs.is_empty() {
        return Err(DialError::permanent(format_net_error(
            NetworkStage::DnsLookup,
            host,
            port,
            proxy_mode,
            None,
            "DNS returned zero addresses",
        )));
    }

    let mut last_err: Option<(Option<ErrorKind>, String)> = None;
    let total = addrs.len();
    for (idx, addr) in addrs.into_iter().enumerate() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        let left = u32::try_from(total - idx).unwrap_or(1).max(1);
        let budget = if left == 1 {
            remaining
        } else {
            (remaining / left)
                .max(Duration::from_millis(500))
                .min(remaining)
        };
        match timeout(budget, TcpStream::connect(addr)).await {
            Ok(Ok(stream)) => {
                if let Err(err) = configure_tcp_socket(&stream) {
                    return Err(map_net_io_error(
                        NetworkStage::TcpConnect,
                        host,
                        port,
                        proxy_mode,
                        &err,
                    ));
                }
                return Ok(stream);
            }
            Ok(Err(err)) => {
                last_err = Some((Some(err.kind()), err.to_string()));
            }
            Err(_) => {
                last_err = Some((
                    Some(ErrorKind::TimedOut),
                    "TCP connect timed out".to_owned(),
                ));
            }
        }
    }

    let (kind, detail) = last_err.unwrap_or_else(|| {
        (
            Some(ErrorKind::TimedOut),
            "TCP connect timed out".to_owned(),
        )
    });
    let err = format_net_error(
        NetworkStage::TcpConnect,
        host,
        port,
        proxy_mode,
        kind,
        &format!("TCP connect failed: {detail}"),
    );
    if kind.is_some_and(is_transient_io_kind) {
        Err(DialError::transient(err))
    } else {
        Err(DialError::permanent(err))
    }
}

/// Establish an HTTP `CONNECT` tunnel over `stream`.
#[cfg(test)]
pub(crate) async fn establish_http_connect_tunnel<S>(
    stream: &mut S,
    target_host: &str,
    target_port: u16,
    basic_auth: Option<&str>,
    deadline: Instant,
) -> Result<(), MailError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    establish_http_connect_tunnel_inner(
        stream,
        target_host,
        target_port,
        basic_auth,
        false,
        deadline,
    )
    .await
    .map_err(|d| d.mail_error)
}

async fn establish_http_connect_tunnel_inner<S>(
    stream: &mut S,
    target_host: &str,
    target_port: u16,
    basic_auth: Option<&str>,
    server_speaks_first: bool,
    deadline: Instant,
) -> Result<(), DialError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let authority = format_host_port(target_host, target_port);
    if authority
        .chars()
        .any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(DialError::permanent(MailError::Protocol(
            "invalid proxy CONNECT target".to_owned(),
        )));
    }

    let mut req = Zeroizing::new(format!(
        "CONNECT {authority} HTTP/1.1\r\n\
         Host: {authority}\r\n\
         Proxy-Connection: Keep-Alive\r\n"
    ));
    if let Some(auth) = basic_auth {
        if auth.contains(['\r', '\n']) {
            return Err(DialError::permanent(MailError::Transport(
                "invalid proxy authorization header".to_owned(),
            )));
        }
        req.push_str("Proxy-Authorization: ");
        req.push_str(auth);
        req.push_str("\r\n");
    }
    req.push_str("\r\n");

    timeout_at(deadline, stream.write_all(req.as_bytes()))
        .await
        .map_err(|_| {
            DialError::transient(format_net_error(
                NetworkStage::ProxyHandshake,
                target_host,
                target_port,
                ProxyMode::HttpConnect,
                Some(ErrorKind::TimedOut),
                "HTTP proxy CONNECT write timed out",
            ))
        })?
        .map_err(|err| {
            map_net_io_error(
                NetworkStage::ProxyHandshake,
                target_host,
                target_port,
                ProxyMode::HttpConnect,
                &err,
            )
        })?;
    timeout_at(deadline, stream.flush())
        .await
        .map_err(|_| {
            DialError::transient(format_net_error(
                NetworkStage::ProxyHandshake,
                target_host,
                target_port,
                ProxyMode::HttpConnect,
                Some(ErrorKind::TimedOut),
                "HTTP proxy CONNECT flush timed out",
            ))
        })?
        .map_err(|err| {
            map_net_io_error(
                NetworkStage::ProxyHandshake,
                target_host,
                target_port,
                ProxyMode::HttpConnect,
                &err,
            )
        })?;

    let mut buf = Vec::with_capacity(512);
    let mut chunk = [0_u8; 1024];
    loop {
        // For server-speaks-first plaintext protocols (IMAP 143 STARTTLS),
        // read byte-by-byte up to `\r\n\r\n` so the proxy's immediate forward
        // of `* OK ...` is never consumed or rejected as trailing bytes.
        let read_slice = if server_speaks_first {
            &mut chunk[..1]
        } else {
            &mut chunk[..]
        };
        let n = timeout_at(deadline, stream.read(read_slice))
            .await
            .map_err(|_| {
                DialError::transient(format_net_error(
                    NetworkStage::ProxyHandshake,
                    target_host,
                    target_port,
                    ProxyMode::HttpConnect,
                    Some(ErrorKind::TimedOut),
                    "HTTP proxy CONNECT response timed out",
                ))
            })?
            .map_err(|err| {
                map_net_io_error(
                    NetworkStage::ProxyHandshake,
                    target_host,
                    target_port,
                    ProxyMode::HttpConnect,
                    &err,
                )
            })?;
        if n == 0 {
            return Err(DialError::transient(format_net_error(
                NetworkStage::ProxyHandshake,
                target_host,
                target_port,
                ProxyMode::HttpConnect,
                Some(ErrorKind::UnexpectedEof),
                "HTTP proxy closed connection during CONNECT handshake",
            )));
        }
        if buf.len().saturating_add(n) > MAX_PROXY_HEADER_BYTES {
            return Err(DialError::permanent(MailError::Protocol(
                "HTTP proxy CONNECT response headers exceeded 8 KiB ceiling"
                    .to_owned(),
            )));
        }
        let Some(chunk) = read_slice.get(..n) else {
            return Err(DialError::permanent(MailError::Protocol(
                "HTTP proxy reader returned byte count exceeding buffer"
                    .to_owned(),
            )));
        };
        buf.extend_from_slice(chunk);
        if let Some(split) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let header_bytes = buf.get(..split).unwrap_or(&buf);
            let header_str =
                std::str::from_utf8(header_bytes).map_err(|_| {
                    DialError::permanent(MailError::Protocol(
                        "non-UTF-8 HTTP proxy CONNECT response headers"
                            .to_owned(),
                    ))
                })?;
            let status_line = header_str.lines().next().ok_or_else(|| {
                DialError::permanent(MailError::Protocol(
                    "empty HTTP proxy CONNECT status line".to_owned(),
                ))
            })?;
            let mut parts = status_line.split_whitespace();
            let http_ver = parts.next().unwrap_or("");
            let status = parts
                .next()
                .and_then(|s| s.parse::<u16>().ok())
                .ok_or_else(|| {
                    DialError::permanent(MailError::Protocol(
                        "invalid HTTP proxy CONNECT status line".to_owned(),
                    ))
                })?;
            if !http_ver.starts_with("HTTP/1.") {
                return Err(DialError::permanent(MailError::Protocol(
                    "unsupported HTTP proxy response version".to_owned(),
                )));
            }
            if !(200..300).contains(&status) {
                let err = format_net_error(
                    NetworkStage::ProxyHandshake,
                    target_host,
                    target_port,
                    ProxyMode::HttpConnect,
                    None,
                    &format!(
                        "HTTP proxy CONNECT tunnel rejected with HTTP {status}"
                    ),
                );
                // 502/503/504 from an upstream proxy can be transient.
                return if matches!(status, 502..=504) {
                    Err(DialError::transient(err))
                } else {
                    Err(DialError::permanent(err))
                };
            }
            if !server_speaks_first && split + 4 < buf.len() {
                return Err(DialError::permanent(MailError::Protocol(
                    "HTTP proxy sent unexpected trailing bytes after CONNECT 2xx response"
                        .to_owned(),
                )));
            }
            return Ok(());
        }
    }
}

async fn socks5_write_flush<S: AsyncWrite + Unpin>(
    stream: &mut S,
    bytes: &[u8],
    host: &str,
    port: u16,
    mode: ProxyMode,
    deadline: Instant,
) -> Result<(), DialError> {
    timeout_at(deadline, stream.write_all(bytes))
        .await
        .map_err(|_| {
            DialError::transient(format_net_error(
                NetworkStage::ProxyHandshake,
                host,
                port,
                mode,
                Some(ErrorKind::TimedOut),
                "SOCKS5 handshake write timed out",
            ))
        })?
        .map_err(|err| {
            map_net_io_error(
                NetworkStage::ProxyHandshake,
                host,
                port,
                mode,
                &err,
            )
        })?;
    timeout_at(deadline, stream.flush())
        .await
        .map_err(|_| {
            DialError::transient(format_net_error(
                NetworkStage::ProxyHandshake,
                host,
                port,
                mode,
                Some(ErrorKind::TimedOut),
                "SOCKS5 handshake flush timed out",
            ))
        })?
        .map_err(|err| {
            map_net_io_error(
                NetworkStage::ProxyHandshake,
                host,
                port,
                mode,
                &err,
            )
        })?;
    Ok(())
}

async fn socks5_read_exact<S: AsyncRead + Unpin>(
    stream: &mut S,
    buf: &mut [u8],
    host: &str,
    port: u16,
    mode: ProxyMode,
    deadline: Instant,
) -> Result<(), DialError> {
    timeout_at(deadline, stream.read_exact(buf))
        .await
        .map_err(|_| {
            DialError::transient(format_net_error(
                NetworkStage::ProxyHandshake,
                host,
                port,
                mode,
                Some(ErrorKind::TimedOut),
                "SOCKS5 handshake read timed out",
            ))
        })?
        .map_err(|err| {
            map_net_io_error(
                NetworkStage::ProxyHandshake,
                host,
                port,
                mode,
                &err,
            )
        })?;
    Ok(())
}

async fn establish_socks5_tunnel_inner<S>(
    stream: &mut S,
    target_host: &str,
    target_port: u16,
    remote_dns: bool,
    credentials: Option<&ProxyCredentials>,
    deadline: Instant,
) -> Result<(), DialError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mode = if remote_dns {
        ProxyMode::Socks5h
    } else {
        ProxyMode::Socks5
    };
    let bare_host = strip_ipv6_brackets(target_host.trim());
    if bare_host.is_empty()
        || bare_host
            .chars()
            .any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(DialError::permanent(MailError::Protocol(
            "invalid SOCKS5 target host".to_owned(),
        )));
    }

    // 1. Greeting: offer NO AUTH (0x00), plus USER/PASS (0x02) when configured.
    if credentials.is_some() {
        socks5_write_flush(
            stream,
            &[0x05, 0x02, 0x00, 0x02],
            target_host,
            target_port,
            mode,
            deadline,
        )
        .await?;
    } else {
        socks5_write_flush(
            stream,
            &[0x05, 0x01, 0x00],
            target_host,
            target_port,
            mode,
            deadline,
        )
        .await?;
    }

    let mut method_sel = [0_u8; 2];
    socks5_read_exact(
        stream,
        &mut method_sel,
        target_host,
        target_port,
        mode,
        deadline,
    )
    .await?;
    if method_sel[0] != 0x05 {
        return Err(DialError::permanent(MailError::Protocol(format!(
            "invalid SOCKS5 version byte 0x{:02x}",
            method_sel[0]
        ))));
    }

    match method_sel[1] {
        0x00 => {}
        0x02 => {
            let Some(creds) = credentials else {
                return Err(DialError::permanent(MailError::Transport(
                    "SOCKS5 proxy requested username/password auth without credentials"
                        .to_owned(),
                )));
            };
            let user_bytes = creds.username.as_bytes();
            let pass_bytes = creds.password.as_bytes();
            if user_bytes.len() > 255 || pass_bytes.len() > 255 {
                return Err(DialError::permanent(MailError::Transport(
                    "SOCKS5 credentials exceed 255-byte RFC 1929 limit"
                        .to_owned(),
                )));
            }
            let mut auth_pkt = Zeroizing::new(Vec::with_capacity(
                3 + user_bytes.len() + pass_bytes.len(),
            ));
            auth_pkt.push(0x01);
            auth_pkt.push(user_bytes.len() as u8);
            auth_pkt.extend_from_slice(user_bytes);
            auth_pkt.push(pass_bytes.len() as u8);
            auth_pkt.extend_from_slice(pass_bytes);
            socks5_write_flush(
                stream,
                &auth_pkt,
                target_host,
                target_port,
                mode,
                deadline,
            )
            .await?;

            let mut auth_reply = [0_u8; 2];
            socks5_read_exact(
                stream,
                &mut auth_reply,
                target_host,
                target_port,
                mode,
                deadline,
            )
            .await?;
            if auth_reply[0] != 0x01 || auth_reply[1] != 0x00 {
                return Err(DialError::permanent(format_net_error(
                    NetworkStage::ProxyHandshake,
                    target_host,
                    target_port,
                    mode,
                    None,
                    "SOCKS5 username/password authentication rejected",
                )));
            }
        }
        0xff => {
            return Err(DialError::permanent(format_net_error(
                NetworkStage::ProxyHandshake,
                target_host,
                target_port,
                mode,
                None,
                "SOCKS5 proxy rejected all offered authentication methods",
            )));
        }
        other => {
            return Err(DialError::permanent(MailError::Protocol(format!(
                "SOCKS5 proxy selected unsupported auth method 0x{other:02x}"
            ))));
        }
    }

    // 2. Build CONNECT request (`CMD = 0x01`).
    let mut req = Vec::with_capacity(64);
    req.extend_from_slice(&[0x05, 0x01, 0x00]);
    if let Ok(ip) = bare_host.parse::<IpAddr>() {
        match ip {
            IpAddr::V4(v4) => {
                req.push(0x01);
                req.extend_from_slice(&v4.octets());
            }
            IpAddr::V6(v6) => {
                req.push(0x04);
                req.extend_from_slice(&v6.octets());
            }
        }
    } else if remote_dns {
        let domain_bytes = bare_host.as_bytes();
        if domain_bytes.len() > 255 {
            return Err(DialError::permanent(MailError::Protocol(
                "SOCKS5h target domain exceeds 255 bytes".to_owned(),
            )));
        }
        req.push(0x03);
        req.push(domain_bytes.len() as u8);
        req.extend_from_slice(domain_bytes);
    } else {
        // `socks5://` resolves locally before transmitting IPv4/IPv6 ATYP.
        let mut addrs =
            timeout_at(deadline, lookup_host((bare_host, target_port)))
                .await
                .map_err(|_| {
                    DialError::transient(format_net_error(
                        NetworkStage::DnsLookup,
                        target_host,
                        target_port,
                        mode,
                        Some(ErrorKind::TimedOut),
                        "local DNS lookup for socks5:// timed out",
                    ))
                })?
                .map_err(|err| {
                    map_net_io_error(
                        NetworkStage::DnsLookup,
                        target_host,
                        target_port,
                        mode,
                        &err,
                    )
                })?;
        let first_addr = addrs.next().ok_or_else(|| {
            DialError::permanent(format_net_error(
                NetworkStage::DnsLookup,
                target_host,
                target_port,
                mode,
                None,
                "local DNS lookup for socks5:// returned zero addresses",
            ))
        })?;
        match first_addr.ip() {
            IpAddr::V4(v4) => {
                req.push(0x01);
                req.extend_from_slice(&v4.octets());
            }
            IpAddr::V6(v6) => {
                req.push(0x04);
                req.extend_from_slice(&v6.octets());
            }
        }
    }
    req.extend_from_slice(&target_port.to_be_bytes());
    socks5_write_flush(stream, &req, target_host, target_port, mode, deadline)
        .await?;

    // 3. Read CONNECT reply header `[VER, REP, RSV, ATYP]` and drain BND.ADDR + BND.PORT.
    let mut hdr = [0_u8; 4];
    socks5_read_exact(
        stream,
        &mut hdr,
        target_host,
        target_port,
        mode,
        deadline,
    )
    .await?;
    if hdr[0] != 0x05 {
        return Err(DialError::permanent(MailError::Protocol(format!(
            "invalid SOCKS5 reply version 0x{:02x}",
            hdr[0]
        ))));
    }
    if hdr[1] != 0x00 {
        let (reason, transient) = match hdr[1] {
            0x01 => ("general SOCKS server failure", true),
            0x02 => ("connection not allowed by ruleset", false),
            0x03 => ("network unreachable", true),
            0x04 => ("host unreachable", true),
            0x05 => ("connection refused", true),
            0x06 => ("TTL expired", true),
            0x07 => ("command not supported", false),
            0x08 => ("address type not supported", false),
            _ => ("unknown SOCKS5 failure", false),
        };
        let err = format_net_error(
            NetworkStage::ProxyHandshake,
            target_host,
            target_port,
            mode,
            None,
            &format!("SOCKS5 CONNECT failed (rep=0x{:02x}): {reason}", hdr[1]),
        );
        return if transient {
            Err(DialError::transient(err))
        } else {
            Err(DialError::permanent(err))
        };
    }

    match hdr[3] {
        0x01 => {
            let mut rest = [0_u8; 6];
            socks5_read_exact(
                stream,
                &mut rest,
                target_host,
                target_port,
                mode,
                deadline,
            )
            .await?;
        }
        0x04 => {
            let mut rest = [0_u8; 18];
            socks5_read_exact(
                stream,
                &mut rest,
                target_host,
                target_port,
                mode,
                deadline,
            )
            .await?;
        }
        0x03 => {
            let mut len_buf = [0_u8; 1];
            socks5_read_exact(
                stream,
                &mut len_buf,
                target_host,
                target_port,
                mode,
                deadline,
            )
            .await?;
            let mut rest = vec![0_u8; usize::from(len_buf[0]) + 2];
            socks5_read_exact(
                stream,
                &mut rest,
                target_host,
                target_port,
                mode,
                deadline,
            )
            .await?;
        }
        other => {
            return Err(DialError::permanent(MailError::Protocol(format!(
                "SOCKS5 reply contained invalid ATYP 0x{other:02x}"
            ))));
        }
    }

    Ok(())
}

async fn establish_tunnel_tcp(
    target_host: &str,
    target_port: u16,
    proxy: Option<&ProxyConfig>,
    server_speaks_first: bool,
    deadline: Instant,
) -> Result<TcpStream, DialError> {
    let Some(cfg) = proxy else {
        return connect_tcp_with_fallback(
            target_host,
            target_port,
            deadline,
            ProxyMode::Direct,
        )
        .await;
    };

    let mode = cfg.mode();
    let mut proxy_tcp =
        connect_tcp_with_fallback(&cfg.host, cfg.port, deadline, mode).await?;
    match cfg.protocol {
        ProxyProtocol::HttpConnect => {
            establish_http_connect_tunnel_inner(
                &mut proxy_tcp,
                target_host,
                target_port,
                cfg.http_basic_auth.as_deref().map(String::as_str),
                server_speaks_first,
                deadline,
            )
            .await?;
        }
        ProxyProtocol::Socks5 { remote_dns } => {
            establish_socks5_tunnel_inner(
                &mut proxy_tcp,
                target_host,
                target_port,
                remote_dns,
                cfg.credentials.as_ref(),
                deadline,
            )
            .await?;
        }
    }
    Ok(proxy_tcp)
}

async fn read_bounded_plaintext_line<S: AsyncRead + Unpin>(
    reader: &mut BufReader<S>,
    host: &str,
    port: u16,
    proxy_mode: ProxyMode,
    stage: NetworkStage,
    deadline: Instant,
) -> Result<String, DialError> {
    let mut raw = Vec::new();
    let limit = (MAX_IMAP_LINE_BYTES.saturating_add(1)) as u64;
    let n =
        timeout_at(deadline, reader.take(limit).read_until(b'\n', &mut raw))
            .await
            .map_err(|_| {
                DialError::transient(format_net_error(
                    stage,
                    host,
                    port,
                    proxy_mode,
                    Some(ErrorKind::TimedOut),
                    "plaintext IMAP STARTTLS line read timed out",
                ))
            })?
            .map_err(|err| {
                map_net_io_error(stage, host, port, proxy_mode, &err)
            })?;

    if n == 0 {
        return Err(DialError::transient(format_net_error(
            stage,
            host,
            port,
            proxy_mode,
            Some(ErrorKind::UnexpectedEof),
            "IMAP server closed connection during STARTTLS negotiation",
        )));
    }
    if raw.len() > MAX_IMAP_LINE_BYTES {
        return Err(DialError::permanent(MailError::Protocol(
            "IMAP STARTTLS line exceeds 1 MiB ceiling".to_owned(),
        )));
    }
    while raw.last().is_some_and(|b| matches!(b, b'\r' | b'\n')) {
        raw.pop();
    }
    Ok(String::from_utf8_lossy(&raw).into_owned())
}

fn absorb_starttls_capabilities(line: &str, caps: &mut BTreeSet<String>) {
    if let Some(rest) = strip_prefix_ignore_ascii_case(line, "* CAPABILITY ") {
        for tok in rest.split_whitespace() {
            caps.insert(tok.to_ascii_uppercase());
        }
    }
    if let Some(bracket) = extract_bracketed_section(line)
        && let Some(rest) =
            strip_prefix_ignore_ascii_case(bracket, "CAPABILITY ")
    {
        for tok in rest.split_whitespace() {
            caps.insert(tok.to_ascii_uppercase());
        }
    }
}

/// Negotiate plaintext `* OK` -> `CAPABILITY` (requiring `STARTTLS`,
/// fail-closed if absent) -> `STARTTLS` over `stream`, verifying
/// `buf_reader.buffer().is_empty()` before returning the unwrapped `stream`.
#[cfg(test)]
pub(crate) async fn negotiate_starttls_plaintext<S>(
    stream: S,
    host: &str,
    port: u16,
    proxy_mode: ProxyMode,
    deadline: Instant,
) -> Result<(S, String), MailError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    negotiate_starttls_plaintext_inner(stream, host, port, proxy_mode, deadline)
        .await
        .map_err(|d| d.mail_error)
}

async fn negotiate_starttls_plaintext_inner<S>(
    stream: S,
    host: &str,
    port: u16,
    proxy_mode: ProxyMode,
    deadline: Instant,
) -> Result<(S, String), DialError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut reader = BufReader::new(stream);
    let greeting = read_bounded_plaintext_line(
        &mut reader,
        host,
        port,
        proxy_mode,
        NetworkStage::StartTlsGreeting,
        deadline,
    )
    .await?;
    if !greeting.starts_with("* OK") {
        return Err(DialError::permanent(format_net_error(
            NetworkStage::StartTlsGreeting,
            host,
            port,
            proxy_mode,
            None,
            &format!("unexpected IMAP STARTTLS greeting: {greeting}"),
        )));
    }

    let mut caps = BTreeSet::new();
    absorb_starttls_capabilities(&greeting, &mut caps);

    // Query explicit CAPABILITY in plaintext before issuing STARTTLS.
    timeout_at(deadline, reader.get_mut().write_all(b"T1 CAPABILITY\r\n"))
        .await
        .map_err(|_| {
            DialError::transient(format_net_error(
                NetworkStage::StartTlsCapability,
                host,
                port,
                proxy_mode,
                Some(ErrorKind::TimedOut),
                "STARTTLS CAPABILITY write timed out",
            ))
        })?
        .map_err(|err| {
            map_net_io_error(
                NetworkStage::StartTlsCapability,
                host,
                port,
                proxy_mode,
                &err,
            )
        })?;
    timeout_at(deadline, reader.get_mut().flush())
        .await
        .map_err(|_| {
            DialError::transient(format_net_error(
                NetworkStage::StartTlsCapability,
                host,
                port,
                proxy_mode,
                Some(ErrorKind::TimedOut),
                "STARTTLS CAPABILITY flush timed out",
            ))
        })?
        .map_err(|err| {
            map_net_io_error(
                NetworkStage::StartTlsCapability,
                host,
                port,
                proxy_mode,
                &err,
            )
        })?;

    let mut lines_read = 0_usize;
    loop {
        lines_read += 1;
        if lines_read > MAX_STARTTLS_PREAUTH_LINES {
            return Err(DialError::permanent(MailError::Protocol(
                "IMAP server exceeded pre-STARTTLS CAPABILITY line limit"
                    .to_owned(),
            )));
        }
        let line = read_bounded_plaintext_line(
            &mut reader,
            host,
            port,
            proxy_mode,
            NetworkStage::StartTlsCapability,
            deadline,
        )
        .await?;
        if let Some(rest) = line.strip_prefix("T1 ") {
            let outcome = parse_tagged_line(rest.trim_start(), Vec::new());
            if !outcome.status.eq_ignore_ascii_case("OK") {
                return Err(DialError::permanent(format_net_error(
                    NetworkStage::StartTlsCapability,
                    host,
                    port,
                    proxy_mode,
                    None,
                    &format!(
                        "pre-TLS CAPABILITY failed: {} {}",
                        outcome.status, outcome.text
                    ),
                )));
            }
            absorb_starttls_capabilities(&line, &mut caps);
            break;
        }
        if strip_prefix_ignore_ascii_case(&line, "* BYE").is_some() {
            return Err(DialError::transient(format_net_error(
                NetworkStage::StartTlsCapability,
                host,
                port,
                proxy_mode,
                Some(ErrorKind::ConnectionAborted),
                &format!("server sent BYE before STARTTLS: {line}"),
            )));
        }
        absorb_starttls_capabilities(&line, &mut caps);
    }

    if !caps.contains("STARTTLS") {
        return Err(DialError::permanent(format_net_error(
            NetworkStage::StartTlsCapability,
            host,
            port,
            proxy_mode,
            None,
            "IMAP server does not advertise STARTTLS capability; refusing plaintext authentication",
        )));
    }

    // Issue STARTTLS command and wait for tagged OK.
    timeout_at(deadline, reader.get_mut().write_all(b"T2 STARTTLS\r\n"))
        .await
        .map_err(|_| {
            DialError::transient(format_net_error(
                NetworkStage::StartTlsUpgrade,
                host,
                port,
                proxy_mode,
                Some(ErrorKind::TimedOut),
                "STARTTLS command write timed out",
            ))
        })?
        .map_err(|err| {
            map_net_io_error(
                NetworkStage::StartTlsUpgrade,
                host,
                port,
                proxy_mode,
                &err,
            )
        })?;
    timeout_at(deadline, reader.get_mut().flush())
        .await
        .map_err(|_| {
            DialError::transient(format_net_error(
                NetworkStage::StartTlsUpgrade,
                host,
                port,
                proxy_mode,
                Some(ErrorKind::TimedOut),
                "STARTTLS command flush timed out",
            ))
        })?
        .map_err(|err| {
            map_net_io_error(
                NetworkStage::StartTlsUpgrade,
                host,
                port,
                proxy_mode,
                &err,
            )
        })?;

    lines_read = 0;
    loop {
        lines_read += 1;
        if lines_read > MAX_STARTTLS_PREAUTH_LINES {
            return Err(DialError::permanent(MailError::Protocol(
                "IMAP server exceeded STARTTLS response line limit".to_owned(),
            )));
        }
        let line = read_bounded_plaintext_line(
            &mut reader,
            host,
            port,
            proxy_mode,
            NetworkStage::StartTlsUpgrade,
            deadline,
        )
        .await?;
        if let Some(rest) = line.strip_prefix("T2 ") {
            let outcome = parse_tagged_line(rest.trim_start(), Vec::new());
            if !outcome.status.eq_ignore_ascii_case("OK") {
                return Err(DialError::permanent(format_net_error(
                    NetworkStage::StartTlsUpgrade,
                    host,
                    port,
                    proxy_mode,
                    None,
                    &format!(
                        "STARTTLS rejected by server: {} {}",
                        outcome.status, outcome.text
                    ),
                )));
            }
            break;
        }
        if strip_prefix_ignore_ascii_case(&line, "* BYE").is_some() {
            return Err(DialError::transient(format_net_error(
                NetworkStage::StartTlsUpgrade,
                host,
                port,
                proxy_mode,
                Some(ErrorKind::ConnectionAborted),
                &format!("server sent BYE during STARTTLS: {line}"),
            )));
        }
    }

    // [RISK-NOTE] Guard: plaintext BufReader must be completely empty before
    // unwrapping into `TlsConnector::connect`, preventing pipelined trailing
    // bytes from corrupting or smuggling into the TLS handshake.
    if !reader.buffer().is_empty() {
        return Err(DialError::permanent(MailError::Protocol(format!(
            "STARTTLS aborted before TLS upgrade: {} buffered plaintext bytes remain after STARTTLS OK (target={})",
            reader.buffer().len(),
            format_host_port(host, port)
        ))));
    }

    Ok((reader.into_inner(), greeting))
}

fn next_retry_backoff(attempt_idx: usize) -> Duration {
    let (base_ms, jitter_span_ms): (u64, u64) = match attempt_idx {
        1 => (350, 100),
        _ => (900, 150),
    };
    let jitter_ms = u64::from(OsRng.next_u32()) % (jitter_span_ms + 1);
    Duration::from_millis(base_ms + jitter_ms)
}

async fn retry_handshake_with_deadline<T, F, Fut>(
    host: &str,
    port: u16,
    proxy_mode: ProxyMode,
    deadline: Instant,
    mut op: F,
) -> Result<T, MailError>
where
    F: FnMut(Instant) -> Fut,
    Fut: Future<Output = Result<T, DialError>>,
{
    for attempt in 0..MAX_HANDSHAKE_ATTEMPTS {
        let now = Instant::now();
        let remaining = deadline.saturating_duration_since(now);
        if remaining.is_zero() {
            return Err(format_net_error(
                NetworkStage::TcpConnect,
                host,
                port,
                proxy_mode,
                Some(ErrorKind::TimedOut),
                "handshake deadline exhausted before dial attempt",
            ));
        }

        let attempt_timeout = remaining.min(DEFAULT_HANDSHAKE_ATTEMPT_TIMEOUT);
        let attempt_deadline = now + attempt_timeout;

        match op(attempt_deadline).await {
            Ok(val) => return Ok(val),
            Err(err) => {
                let is_last = attempt + 1 >= MAX_HANDSHAKE_ATTEMPTS;
                if !err.transient || is_last {
                    return Err(err.mail_error);
                }
                let backoff = next_retry_backoff(attempt + 1);
                let after_err_remaining =
                    deadline.saturating_duration_since(Instant::now());
                // Preserve >= 3s after backoff so authentication / HTTP exchange
                // is never starved by dial retries.
                if after_err_remaining
                    <= backoff.saturating_add(MIN_AUTH_RESERVE_BUDGET)
                {
                    return Err(err.mail_error);
                }
                sleep(backoff).await;
            }
        }
    }

    Err(format_net_error(
        NetworkStage::TlsHandshake,
        host,
        port,
        proxy_mode,
        Some(ErrorKind::TimedOut),
        "handshake retries exhausted",
    ))
}

async fn connect_tls_over_tcp(
    connector: &TlsConnector,
    host: &str,
    port: u16,
    proxy_mode: ProxyMode,
    tcp: TcpStream,
    deadline: Instant,
) -> Result<TlsStream<TcpStream>, DialError> {
    let tls_host = strip_ipv6_brackets(host);
    let server_name =
        ServerName::try_from(tls_host.to_owned()).map_err(|err| {
            DialError::permanent(format_net_error(
                NetworkStage::TlsHandshake,
                host,
                port,
                proxy_mode,
                None,
                &format!("invalid TLS server name `{host}`: {err}"),
            ))
        })?;

    timeout_at(deadline, connector.connect(server_name, tcp))
        .await
        .map_err(|_| {
            DialError::transient(format_net_error(
                NetworkStage::TlsHandshake,
                host,
                port,
                proxy_mode,
                Some(ErrorKind::TimedOut),
                "TLS handshake timed out",
            ))
        })?
        .map_err(|err| {
            map_net_io_error(
                NetworkStage::TlsHandshake,
                host,
                port,
                proxy_mode,
                &err,
            )
        })
}

/// Dial an `OAuth2` HTTPS TLS connection using `OAUTH_HTTPS_RUSTLS_CLIENT_CONFIG`
/// (with proxy resolution, keepalive, dual-stack fallback, and bounded
/// pre-write handshake retries).
pub(crate) async fn connect_https_tls_with_connector_and_env_and_deadline(
    host: &str,
    port: u16,
    deadline: Instant,
    connector: &TlsConnector,
    env_lookup: &(dyn Fn(&str) -> Option<String> + Sync),
) -> Result<(TlsStream<TcpStream>, ProxyMode), MailError> {
    let proxy =
        resolve_proxy(ProxyTargetKind::OAuthHttps, host, port, env_lookup)?;
    let proxy_mode =
        proxy.as_ref().map_or(ProxyMode::Direct, ProxyConfig::mode);

    let tls = retry_handshake_with_deadline(
        host,
        port,
        proxy_mode,
        deadline,
        |attempt_deadline| {
            let proxy_ref = proxy.as_ref();
            let conn = connector.clone();
            async move {
                let tcp = establish_tunnel_tcp(
                    host,
                    port,
                    proxy_ref,
                    false,
                    attempt_deadline,
                )
                .await?;
                connect_tls_over_tcp(
                    &conn,
                    host,
                    port,
                    proxy_mode,
                    tcp,
                    attempt_deadline,
                )
                .await
            }
        },
    )
    .await?;

    Ok((tls, proxy_mode))
}

pub(crate) async fn connect_imap_implicit_tls_with_deadline(
    host: &str,
    port: u16,
    deadline: Instant,
) -> Result<TlsStream<TcpStream>, MailError> {
    let connector = imap_tls_connector()?;
    let connected = connect_imap_stream_with_connector_and_env_and_deadline(
        host,
        port,
        false,
        deadline,
        &connector,
        &|k| std::env::var(k).ok(),
    )
    .await?;
    Ok(connected.stream)
}

/// Connect to an IMAP server (`port == 143` explicit `STARTTLS`, otherwise
/// implicit TLS).
///
/// Uses proxy support, `TCP_NODELAY` + `SO_KEEPALIVE`, split ticket-free
/// `rustls::ClientConfig`, and bounded transient handshake retries.
pub async fn connect_imap_stream_with_deadline(
    host: &str,
    port: u16,
    deadline: Instant,
) -> Result<ConnectedImapStream<TlsStream<TcpStream>>, MailError> {
    let connector = imap_tls_connector()?;
    connect_imap_stream_with_connector_and_env_and_deadline(
        host,
        port,
        port == 143,
        deadline,
        &connector,
        &|k| std::env::var(k).ok(),
    )
    .await
}

pub(crate) async fn connect_imap_stream_with_connector_and_env_and_deadline(
    host: &str,
    port: u16,
    use_starttls: bool,
    deadline: Instant,
    connector: &TlsConnector,
    env_lookup: &(dyn Fn(&str) -> Option<String> + Sync),
) -> Result<ConnectedImapStream<TlsStream<TcpStream>>, MailError> {
    let proxy = resolve_proxy(ProxyTargetKind::Imap, host, port, env_lookup)?;
    let proxy_mode =
        proxy.as_ref().map_or(ProxyMode::Direct, ProxyConfig::mode);

    retry_handshake_with_deadline(
        host,
        port,
        proxy_mode,
        deadline,
        |attempt_deadline| {
            let proxy_ref = proxy.as_ref();
            let conn = connector.clone();
            async move {
                let tcp = establish_tunnel_tcp(
                    host,
                    port,
                    proxy_ref,
                    use_starttls,
                    attempt_deadline,
                )
                .await?;

                let (plain_tcp, greeting_consumed) = if use_starttls {
                    let (upgraded_tcp, greeting) =
                        negotiate_starttls_plaintext_inner(
                            tcp,
                            host,
                            port,
                            proxy_mode,
                            attempt_deadline,
                        )
                        .await?;
                    (upgraded_tcp, Some(greeting))
                } else {
                    (tcp, None)
                };

                let tls = connect_tls_over_tcp(
                    &conn,
                    host,
                    port,
                    proxy_mode,
                    plain_tcp,
                    attempt_deadline,
                )
                .await?;
                Ok(ConnectedImapStream::new(tls, greeting_consumed))
            }
        },
    )
    .await
}

/// TLS security mode for SMTP connections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmtpSecurityMode {
    /// Implicit TLS on connection (port 465).
    ImplicitTls,
    /// Explicit `STARTTLS` upgrade after plaintext `220` + `EHLO` (ports 587/2525).
    StartTls,
}

/// Connected TLS-protected SMTP stream paired with post-TLS `EHLO` capabilities.
pub struct ConnectedSmtpStream<S> {
    pub stream: S,
    pub greeting: String,
    pub ehlo_capabilities: BTreeSet<String>,
    pub auth_mechanisms: BTreeSet<String>,
}

impl<S> fmt::Debug for ConnectedSmtpStream<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectedSmtpStream")
            .field("ehlo_capabilities", &self.ehlo_capabilities)
            .field("auth_mechanisms", &self.auth_mechanisms)
            .finish_non_exhaustive()
    }
}

/// Parsed single or multi-line SMTP response (`code`, joined lines).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SmtpReply {
    pub code: u16,
    pub lines: Vec<String>,
}

impl SmtpReply {
    pub(crate) fn joined_text(&self) -> String {
        self.lines.join(" ")
    }
}

const MAX_SMTP_REPLY_LINES: usize = 128;
const MAX_SMTP_LINE_BYTES: usize = 64 * 1024;

pub(crate) async fn read_smtp_reply<S: AsyncRead + Unpin>(
    reader: &mut BufReader<S>,
    host: &str,
    port: u16,
    proxy_mode: ProxyMode,
    stage: NetworkStage,
    deadline: Instant,
) -> Result<SmtpReply, DialError> {
    let mut lines = Vec::new();
    let mut expected_code: Option<u16> = None;

    for _ in 0..MAX_SMTP_REPLY_LINES {
        let mut raw = Vec::new();
        let limit = (MAX_SMTP_LINE_BYTES.saturating_add(1)) as u64;
        let n = timeout_at(
            deadline,
            reader.take(limit).read_until(b'\n', &mut raw),
        )
        .await
        .map_err(|_| {
            DialError::transient(format_net_error(
                stage,
                host,
                port,
                proxy_mode,
                Some(ErrorKind::TimedOut),
                "SMTP reply read timed out",
            ))
        })?
        .map_err(|err| map_net_io_error(stage, host, port, proxy_mode, &err))?;

        if n == 0 {
            return Err(DialError::transient(format_net_error(
                stage,
                host,
                port,
                proxy_mode,
                Some(ErrorKind::UnexpectedEof),
                "SMTP server closed connection unexpectedly",
            )));
        }
        if raw.len() > MAX_SMTP_LINE_BYTES {
            return Err(DialError::permanent(MailError::Protocol(
                "SMTP reply line exceeds safety limit".to_owned(),
            )));
        }
        while raw.last().is_some_and(|b| matches!(b, b'\r' | b'\n')) {
            raw.pop();
        }
        let line = String::from_utf8_lossy(&raw).into_owned();
        if !line
            .as_bytes()
            .get(..3)
            .is_some_and(|prefix| prefix.iter().all(u8::is_ascii_digit))
        {
            return Err(DialError::permanent(MailError::Protocol(format!(
                "malformed SMTP reply line `{line}`"
            ))));
        }
        let code: u16 = line[..3].parse().map_err(|_| {
            DialError::permanent(MailError::Protocol(format!(
                "invalid SMTP reply code in `{line}`"
            )))
        })?;
        if let Some(prev) = expected_code {
            if code != prev {
                return Err(DialError::permanent(MailError::Protocol(
                    format!(
                        "mismatched multiline SMTP reply code {code} (expected {prev})"
                    ),
                )));
            }
        } else {
            expected_code = Some(code);
        }

        let sep = line.as_bytes().get(3).copied();
        let text = if line.len() > 4 {
            line[4..].to_owned()
        } else {
            String::new()
        };
        lines.push(text);

        match sep {
            Some(b'-') => {}
            Some(b' ') | None => {
                return Ok(SmtpReply { code, lines });
            }
            Some(other) => {
                return Err(DialError::permanent(MailError::Protocol(
                    format!(
                        "unexpected SMTP reply separator byte 0x{other:02x}"
                    ),
                )));
            }
        }
    }

    Err(DialError::permanent(MailError::Protocol(
        "SMTP multiline reply exceeded maximum line count".to_owned(),
    )))
}

async fn write_smtp_command_line<S: AsyncWrite + Unpin>(
    writer: &mut S,
    command: &str,
    host: &str,
    port: u16,
    proxy_mode: ProxyMode,
    stage: NetworkStage,
    deadline: Instant,
) -> Result<(), DialError> {
    let wire = format!("{command}\r\n");
    timeout_at(deadline, writer.write_all(wire.as_bytes()))
        .await
        .map_err(|_| {
            DialError::transient(format_net_error(
                stage,
                host,
                port,
                proxy_mode,
                Some(ErrorKind::TimedOut),
                "SMTP command write timed out",
            ))
        })?
        .map_err(|err| map_net_io_error(stage, host, port, proxy_mode, &err))?;
    timeout_at(deadline, writer.flush())
        .await
        .map_err(|_| {
            DialError::transient(format_net_error(
                stage,
                host,
                port,
                proxy_mode,
                Some(ErrorKind::TimedOut),
                "SMTP command flush timed out",
            ))
        })?
        .map_err(|err| map_net_io_error(stage, host, port, proxy_mode, &err))?;
    Ok(())
}

fn parse_smtp_ehlo_capabilities(
    lines: &[String],
) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut caps = BTreeSet::new();
    let mut auth_mechs = BTreeSet::new();
    for line in lines.iter().skip(1) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(keyword) = parts.next() else {
            continue;
        };
        let key_upper = keyword.to_ascii_uppercase();
        if key_upper == "AUTH" {
            caps.insert("AUTH".to_owned());
            for mech in parts {
                auth_mechs.insert(mech.to_ascii_uppercase());
            }
        } else if let Some(rest) = key_upper.strip_prefix("AUTH=") {
            caps.insert("AUTH".to_owned());
            if !rest.is_empty() {
                auth_mechs.insert(rest.to_owned());
            }
            for mech in parts {
                auth_mechs.insert(mech.to_ascii_uppercase());
            }
        } else {
            caps.insert(key_upper);
        }
    }
    (caps, auth_mechs)
}

async fn send_ehlo_and_parse<S: AsyncRead + AsyncWrite + Unpin>(
    reader: &mut BufReader<S>,
    ehlo_domain: &str,
    host: &str,
    port: u16,
    proxy_mode: ProxyMode,
    deadline: Instant,
) -> Result<(BTreeSet<String>, BTreeSet<String>), DialError> {
    let safe_domain = sanitize_ehlo_domain(ehlo_domain);
    write_smtp_command_line(
        reader.get_mut(),
        &format!("EHLO {safe_domain}"),
        host,
        port,
        proxy_mode,
        NetworkStage::StartTlsCapability,
        deadline,
    )
    .await?;

    let reply = read_smtp_reply(
        reader,
        host,
        port,
        proxy_mode,
        NetworkStage::StartTlsCapability,
        deadline,
    )
    .await?;
    if reply.code != 250 {
        return Err(DialError::permanent(format_net_error(
            NetworkStage::StartTlsCapability,
            host,
            port,
            proxy_mode,
            None,
            &format!(
                "SMTP EHLO rejected ({}): {}",
                reply.code,
                reply.joined_text()
            ),
        )));
    }
    Ok(parse_smtp_ehlo_capabilities(&reply.lines))
}

fn sanitize_ehlo_domain(raw: &str) -> String {
    let trimmed = raw.trim();
    if !trimmed.is_empty()
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
    {
        trimmed.to_owned()
    } else {
        "tuulik.local".to_owned()
    }
}

async fn negotiate_smtp_starttls_plaintext_inner<S>(
    stream: S,
    ehlo_domain: &str,
    host: &str,
    port: u16,
    proxy_mode: ProxyMode,
    deadline: Instant,
) -> Result<(S, String), DialError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut reader = BufReader::new(stream);
    let greeting_reply = read_smtp_reply(
        &mut reader,
        host,
        port,
        proxy_mode,
        NetworkStage::StartTlsGreeting,
        deadline,
    )
    .await?;
    if greeting_reply.code != 220 {
        return Err(DialError::permanent(format_net_error(
            NetworkStage::StartTlsGreeting,
            host,
            port,
            proxy_mode,
            None,
            &format!(
                "unexpected SMTP STARTTLS greeting ({}): {}",
                greeting_reply.code,
                greeting_reply.joined_text()
            ),
        )));
    }
    let greeting = greeting_reply.joined_text();

    let (caps, _) = send_ehlo_and_parse(
        &mut reader,
        ehlo_domain,
        host,
        port,
        proxy_mode,
        deadline,
    )
    .await?;

    if !caps.contains("STARTTLS") {
        return Err(DialError::permanent(format_net_error(
            NetworkStage::StartTlsCapability,
            host,
            port,
            proxy_mode,
            None,
            "SMTP server does not advertise STARTTLS capability; refusing plaintext transmission",
        )));
    }

    write_smtp_command_line(
        reader.get_mut(),
        "STARTTLS",
        host,
        port,
        proxy_mode,
        NetworkStage::StartTlsUpgrade,
        deadline,
    )
    .await?;
    let starttls_reply = read_smtp_reply(
        &mut reader,
        host,
        port,
        proxy_mode,
        NetworkStage::StartTlsUpgrade,
        deadline,
    )
    .await?;
    if starttls_reply.code != 220 {
        return Err(DialError::permanent(format_net_error(
            NetworkStage::StartTlsUpgrade,
            host,
            port,
            proxy_mode,
            None,
            &format!(
                "SMTP STARTTLS rejected ({}): {}",
                starttls_reply.code,
                starttls_reply.joined_text()
            ),
        )));
    }

    // [RISK-NOTE] Guard against plaintext response smuggling before TLS upgrade.
    if !reader.buffer().is_empty() {
        return Err(DialError::permanent(MailError::Protocol(format!(
            "SMTP STARTTLS aborted before TLS upgrade: {} buffered plaintext bytes remain after 220 (target={})",
            reader.buffer().len(),
            format_host_port(host, port)
        ))));
    }

    Ok((reader.into_inner(), greeting))
}

/// Resolve the mandatory [`SmtpSecurityMode`] for `port` (465 -> Implicit TLS;
/// 587/2525 or other non-465 -> Explicit `STARTTLS` fail-closed if unsupported).
pub fn resolve_smtp_security_mode(
    port: u16,
) -> Result<SmtpSecurityMode, MailError> {
    match port {
        0 => Err(MailError::Protocol("SMTP port must be non-zero".to_owned())),
        465 => Ok(SmtpSecurityMode::ImplicitTls),
        _ => Ok(SmtpSecurityMode::StartTls),
    }
}

/// Connect to an SMTP server using `SMTP_RUSTLS_CLIENT_CONFIG` and proxy env.
///
/// Precedence: `TUULIK_SMTP_PROXY` > `TUULIK_IMAP_PROXY` > `ALL_PROXY` >
/// `HTTPS_PROXY`, obeying `NO_PROXY`, with bounded pre-transaction handshake retries.
///
/// - `port == 465`: Implicit TLS (`server_speaks_first = false`, TLS -> `220` -> `EHLO`).
/// - `port == 587 || port == 2525` (or other non-465 ports): Explicit `STARTTLS`
///   (`server_speaks_first = true` -> `220` -> `EHLO` -> require `STARTTLS`
///   fail-closed -> `STARTTLS` -> `220` -> `BufReader.buffer().is_empty()` ->
///   TLS upgrade -> re-`EHLO`).
pub async fn connect_smtp_stream_with_deadline(
    host: &str,
    port: u16,
    deadline: Instant,
) -> Result<ConnectedSmtpStream<TlsStream<TcpStream>>, MailError> {
    let mode = resolve_smtp_security_mode(port)?;
    let connector = smtp_tls_connector()?;
    connect_smtp_stream_with_mode_and_connector_and_env_and_deadline(
        host,
        port,
        mode,
        "tuulik.local",
        deadline,
        &connector,
        &|k| std::env::var(k).ok(),
    )
    .await
}

pub(crate) async fn connect_smtp_stream_with_mode_and_connector_and_env_and_deadline(
    host: &str,
    port: u16,
    mode: SmtpSecurityMode,
    ehlo_domain: &str,
    deadline: Instant,
    connector: &TlsConnector,
    env_lookup: &(dyn Fn(&str) -> Option<String> + Sync),
) -> Result<ConnectedSmtpStream<TlsStream<TcpStream>>, MailError> {
    if port == 0 {
        return Err(MailError::Protocol(
            "SMTP port must be non-zero".to_owned(),
        ));
    }
    let proxy = resolve_proxy(ProxyTargetKind::Smtp, host, port, env_lookup)?;
    let proxy_mode =
        proxy.as_ref().map_or(ProxyMode::Direct, ProxyConfig::mode);
    let server_speaks_first = mode == SmtpSecurityMode::StartTls;

    retry_handshake_with_deadline(
        host,
        port,
        proxy_mode,
        deadline,
        |attempt_deadline| {
            let proxy_ref = proxy.as_ref();
            let conn = connector.clone();
            async move {
                let tcp = establish_tunnel_tcp(
                    host,
                    port,
                    proxy_ref,
                    server_speaks_first,
                    attempt_deadline,
                )
                .await?;

                let (plain_tcp, pre_tls_greeting) = match mode {
                    SmtpSecurityMode::ImplicitTls => (tcp, None),
                    SmtpSecurityMode::StartTls => {
                        let (upgraded_tcp, greeting) =
                            negotiate_smtp_starttls_plaintext_inner(
                                tcp,
                                ehlo_domain,
                                host,
                                port,
                                proxy_mode,
                                attempt_deadline,
                            )
                            .await?;
                        (upgraded_tcp, Some(greeting))
                    }
                };

                let tls = connect_tls_over_tcp(
                    &conn,
                    host,
                    port,
                    proxy_mode,
                    plain_tcp,
                    attempt_deadline,
                )
                .await?;

                let mut tls_reader = BufReader::new(tls);
                let greeting = if let Some(g) = pre_tls_greeting {
                    g
                } else {
                    let greet = read_smtp_reply(
                        &mut tls_reader,
                        host,
                        port,
                        proxy_mode,
                        NetworkStage::StartTlsGreeting,
                        attempt_deadline,
                    )
                    .await?;
                    if greet.code != 220 {
                        return Err(DialError::permanent(format_net_error(
                            NetworkStage::StartTlsGreeting,
                            host,
                            port,
                            proxy_mode,
                            None,
                            &format!(
                                "unexpected SMTP greeting ({}): {}",
                                greet.code,
                                greet.joined_text()
                            ),
                        )));
                    }
                    greet.joined_text()
                };

                let (ehlo_capabilities, auth_mechanisms) = send_ehlo_and_parse(
                    &mut tls_reader,
                    ehlo_domain,
                    host,
                    port,
                    proxy_mode,
                    attempt_deadline,
                )
                .await?;

                // Ensure no unconsumed pipelined bytes remain in BufReader before
                // returning the raw TlsStream.
                if !tls_reader.buffer().is_empty() {
                    return Err(DialError::permanent(MailError::Protocol(
                        "unexpected trailing buffered bytes after SMTP EHLO"
                            .to_owned(),
                    )));
                }

                Ok(ConnectedSmtpStream {
                    stream: tls_reader.into_inner(),
                    greeting,
                    ehlo_capabilities,
                    auth_mechanisms,
                })
            }
        },
    )
    .await
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use rustls::ServerConfig;
    use rustls::pki_types::{
        CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer,
    };
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;
    use tokio_rustls::TlsAcceptor;
    use tuulik_core::SecretString;

    use super::*;
    use crate::imap::{
        ImapCredentials, probe_connected_imap_stream,
        sync_connected_imap_stream_permitted,
    };
    use crate::oauth::post_form_over_rustls_with_connector_and_env;
    use crate::provider::ProviderRegistry;
    use crate::transport::SyncCheckpoint;

    const TEST_CA_DER: &[u8] = &[
        0x30, 0x82, 0x01, 0x59, 0x30, 0x81, 0xff, 0xa0, 0x03, 0x02, 0x01, 0x02,
        0x02, 0x14, 0x4c, 0xb8, 0x4a, 0x28, 0xf9, 0x0a, 0xdd, 0xaa, 0x58, 0xca,
        0x35, 0x42, 0x27, 0x94, 0x7a, 0x85, 0x89, 0x60, 0xe4, 0x91, 0x30, 0x0a,
        0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02, 0x30, 0x19,
        0x31, 0x17, 0x30, 0x15, 0x06, 0x03, 0x55, 0x04, 0x03, 0x0c, 0x0e, 0x54,
        0x75, 0x75, 0x6c, 0x69, 0x6b, 0x20, 0x54, 0x65, 0x73, 0x74, 0x20, 0x43,
        0x41, 0x30, 0x20, 0x17, 0x0d, 0x32, 0x36, 0x31, 0x32, 0x30, 0x34, 0x30,
        0x37, 0x34, 0x39, 0x30, 0x38, 0x5a, 0x18, 0x0f, 0x32, 0x31, 0x32, 0x36,
        0x31, 0x31, 0x31, 0x30, 0x30, 0x37, 0x34, 0x39, 0x30, 0x38, 0x5a, 0x30,
        0x19, 0x31, 0x17, 0x30, 0x15, 0x06, 0x03, 0x55, 0x04, 0x03, 0x0c, 0x0e,
        0x54, 0x75, 0x75, 0x6c, 0x69, 0x6b, 0x20, 0x54, 0x65, 0x73, 0x74, 0x20,
        0x43, 0x41, 0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce,
        0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01,
        0x07, 0x03, 0x42, 0x00, 0x04, 0x54, 0x4f, 0x94, 0x9b, 0x67, 0x4d, 0x4c,
        0x5e, 0x02, 0xb4, 0x8a, 0xf7, 0xb5, 0x76, 0xc7, 0xe5, 0x67, 0x6b, 0x30,
        0x95, 0x93, 0x6b, 0x9e, 0xe4, 0xc3, 0x00, 0x5d, 0x21, 0x07, 0x14, 0xb0,
        0x6c, 0xd7, 0xa2, 0xe5, 0x26, 0x84, 0x70, 0xff, 0x20, 0x15, 0x7f, 0x15,
        0x57, 0x02, 0x58, 0xf3, 0x62, 0x05, 0xc0, 0x6d, 0xbd, 0x15, 0x7b, 0x72,
        0x1f, 0x1f, 0x03, 0xce, 0xca, 0x78, 0x20, 0xa4, 0xfb, 0xa3, 0x23, 0x30,
        0x21, 0x30, 0x0f, 0x06, 0x03, 0x55, 0x1d, 0x13, 0x01, 0x01, 0xff, 0x04,
        0x05, 0x30, 0x03, 0x01, 0x01, 0xff, 0x30, 0x0e, 0x06, 0x03, 0x55, 0x1d,
        0x0f, 0x01, 0x01, 0xff, 0x04, 0x04, 0x03, 0x02, 0x01, 0x06, 0x30, 0x0a,
        0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02, 0x03, 0x49,
        0x00, 0x30, 0x46, 0x02, 0x21, 0x00, 0xa9, 0xf4, 0x3c, 0x9b, 0x2b, 0x05,
        0xd5, 0x80, 0x4e, 0xe5, 0x22, 0xea, 0x9e, 0xa0, 0x99, 0xa0, 0x0c, 0xd7,
        0x3a, 0xd0, 0x28, 0x2f, 0xa7, 0xe4, 0x80, 0x00, 0x62, 0xba, 0xd5, 0x53,
        0x0c, 0xbe, 0x02, 0x21, 0x00, 0xaf, 0x22, 0x63, 0x41, 0x0d, 0x2d, 0x38,
        0x54, 0x71, 0x9a, 0x07, 0xf5, 0xe9, 0x23, 0x6a, 0xa6, 0x0e, 0xef, 0xd4,
        0x6b, 0xf3, 0x40, 0x29, 0xbc, 0xc9, 0xe6, 0xdc, 0xb9, 0x26, 0xfe, 0xd2,
        0x9d,
    ];
    const TEST_CERT_DER: &[u8] = &[
        0x30, 0x82, 0x01, 0x82, 0x30, 0x82, 0x01, 0x28, 0xa0, 0x03, 0x02, 0x01,
        0x02, 0x02, 0x14, 0x4b, 0xbf, 0x9b, 0x46, 0xc5, 0xa7, 0x1c, 0xa9, 0xdd,
        0xaf, 0x6a, 0xdd, 0x89, 0x89, 0x5b, 0x13, 0x8d, 0x3b, 0x0b, 0x33, 0x30,
        0x0a, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02, 0x30,
        0x19, 0x31, 0x17, 0x30, 0x15, 0x06, 0x03, 0x55, 0x04, 0x03, 0x0c, 0x0e,
        0x54, 0x75, 0x75, 0x6c, 0x69, 0x6b, 0x20, 0x54, 0x65, 0x73, 0x74, 0x20,
        0x43, 0x41, 0x30, 0x20, 0x17, 0x0d, 0x32, 0x36, 0x31, 0x32, 0x30, 0x34,
        0x30, 0x37, 0x34, 0x39, 0x30, 0x39, 0x5a, 0x18, 0x0f, 0x32, 0x31, 0x32,
        0x36, 0x31, 0x31, 0x31, 0x30, 0x30, 0x37, 0x34, 0x39, 0x30, 0x39, 0x5a,
        0x30, 0x14, 0x31, 0x12, 0x30, 0x10, 0x06, 0x03, 0x55, 0x04, 0x03, 0x0c,
        0x09, 0x6c, 0x6f, 0x63, 0x61, 0x6c, 0x68, 0x6f, 0x73, 0x74, 0x30, 0x59,
        0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06,
        0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
        0x04, 0x83, 0xea, 0xad, 0xa8, 0x1e, 0xe9, 0x85, 0xaf, 0xa4, 0x1a, 0x9c,
        0x1c, 0x18, 0xb8, 0xd1, 0x8d, 0xfc, 0x9c, 0x20, 0xde, 0xd8, 0x3f, 0x2b,
        0x5f, 0x21, 0x39, 0x8e, 0xc0, 0xc1, 0x8b, 0xc3, 0xce, 0xcc, 0xec, 0x4c,
        0x0b, 0x86, 0xeb, 0xeb, 0xbd, 0x8c, 0x89, 0x99, 0xa2, 0x0c, 0x56, 0x09,
        0x7c, 0x33, 0x55, 0x89, 0x8d, 0x88, 0x38, 0x9b, 0x54, 0x9d, 0x3d, 0x36,
        0x33, 0x6e, 0x86, 0xcb, 0xcb, 0xa3, 0x51, 0x30, 0x4f, 0x30, 0x1a, 0x06,
        0x03, 0x55, 0x1d, 0x11, 0x04, 0x13, 0x30, 0x11, 0x82, 0x09, 0x6c, 0x6f,
        0x63, 0x61, 0x6c, 0x68, 0x6f, 0x73, 0x74, 0x87, 0x04, 0x7f, 0x00, 0x00,
        0x01, 0x30, 0x0c, 0x06, 0x03, 0x55, 0x1d, 0x13, 0x01, 0x01, 0xff, 0x04,
        0x02, 0x30, 0x00, 0x30, 0x0e, 0x06, 0x03, 0x55, 0x1d, 0x0f, 0x01, 0x01,
        0xff, 0x04, 0x04, 0x03, 0x02, 0x07, 0x80, 0x30, 0x13, 0x06, 0x03, 0x55,
        0x1d, 0x25, 0x04, 0x0c, 0x30, 0x0a, 0x06, 0x08, 0x2b, 0x06, 0x01, 0x05,
        0x05, 0x07, 0x03, 0x01, 0x30, 0x0a, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce,
        0x3d, 0x04, 0x03, 0x02, 0x03, 0x48, 0x00, 0x30, 0x45, 0x02, 0x21, 0x00,
        0xed, 0x52, 0x91, 0x09, 0x50, 0x1f, 0x4d, 0x5e, 0x95, 0x9a, 0x12, 0x1b,
        0x35, 0x18, 0x2b, 0xe7, 0xd6, 0x8c, 0xdc, 0x8c, 0xf1, 0x21, 0xc2, 0x0a,
        0x1c, 0x0e, 0x10, 0x4e, 0x5f, 0x1e, 0x2a, 0x17, 0x02, 0x20, 0x77, 0xb7,
        0xce, 0x85, 0xc7, 0x85, 0xc5, 0xc4, 0xd4, 0x63, 0xc4, 0x68, 0x3b, 0x63,
        0x18, 0x59, 0xe7, 0xac, 0xb4, 0xf4, 0xcf, 0xf5, 0xae, 0x98, 0x55, 0x0e,
        0x57, 0x4f, 0xbb, 0x04, 0x0b, 0x5b,
    ];
    const TEST_KEY_DER: &[u8] = &[
        0x30, 0x81, 0x87, 0x02, 0x01, 0x00, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86,
        0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d,
        0x03, 0x01, 0x07, 0x04, 0x6d, 0x30, 0x6b, 0x02, 0x01, 0x01, 0x04, 0x20,
        0xf6, 0xbd, 0xe0, 0xdf, 0xb2, 0xc9, 0x34, 0xb0, 0xf3, 0x4d, 0xcb, 0x8c,
        0x29, 0x06, 0xe8, 0x81, 0x71, 0x8e, 0x06, 0xa2, 0xe8, 0x96, 0xbb, 0x4f,
        0x8a, 0x96, 0x93, 0x55, 0xd5, 0xb8, 0xae, 0xd6, 0xa1, 0x44, 0x03, 0x42,
        0x00, 0x04, 0x83, 0xea, 0xad, 0xa8, 0x1e, 0xe9, 0x85, 0xaf, 0xa4, 0x1a,
        0x9c, 0x1c, 0x18, 0xb8, 0xd1, 0x8d, 0xfc, 0x9c, 0x20, 0xde, 0xd8, 0x3f,
        0x2b, 0x5f, 0x21, 0x39, 0x8e, 0xc0, 0xc1, 0x8b, 0xc3, 0xce, 0xcc, 0xec,
        0x4c, 0x0b, 0x86, 0xeb, 0xeb, 0xbd, 0x8c, 0x89, 0x99, 0xa2, 0x0c, 0x56,
        0x09, 0x7c, 0x33, 0x55, 0x89, 0x8d, 0x88, 0x38, 0x9b, 0x54, 0x9d, 0x3d,
        0x36, 0x33, 0x6e, 0x86, 0xcb, 0xcb,
    ];

    pub(crate) fn test_tls_acceptor_and_connector()
    -> (TlsAcceptor, TlsConnector) {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let ca_cert = CertificateDer::from(TEST_CA_DER.to_vec());
        let leaf_cert = CertificateDer::from(TEST_CERT_DER.to_vec());
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
            TEST_KEY_DER.to_vec(),
        ));
        let server_cfg = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("versions")
            .with_no_client_auth()
            .with_single_cert(vec![leaf_cert, ca_cert.clone()], key)
            .expect("server cert");

        let mut root_store = RootCertStore::empty();
        root_store.add(ca_cert).expect("add test CA");
        let client_cfg =
            build_client_config_with_roots(root_store).expect("client cfg");

        (
            TlsAcceptor::from(Arc::new(server_cfg)),
            TlsConnector::from(Arc::new(client_cfg)),
        )
    }

    #[tokio::test]
    async fn tls_configs_are_independent_and_disable_session_resumption() {
        let imap_cfg = imap_rustls_client_config().expect("imap config");
        let oauth_cfg =
            oauth_https_rustls_client_config().expect("oauth config");
        assert!(
            !Arc::ptr_eq(&imap_cfg, &oauth_cfg),
            "IMAP and OAuth2 HTTPS must not share a global ClientConfig"
        );

        // Verify `build_client_config_with_roots` (used by both production TLS
        // configs) genuinely disables TLS session resumption across repeated
        // handshakes against a ticket/session-resumption-capable server.
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let ca_cert = CertificateDer::from(TEST_CA_DER.to_vec());
        let leaf_cert = CertificateDer::from(TEST_CERT_DER.to_vec());
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
            TEST_KEY_DER.to_vec(),
        ));
        let mut server_cfg =
            ServerConfig::builder_with_provider(provider.clone())
                .with_safe_default_protocol_versions()
                .expect("versions")
                .with_no_client_auth()
                .with_single_cert(vec![leaf_cert], key)
                .expect("server cert");
        server_cfg.session_storage =
            rustls::server::ServerSessionMemoryCache::new(32);
        let acceptor = TlsAcceptor::from(Arc::new(server_cfg));

        let mut root_store = RootCertStore::empty();
        root_store.add(ca_cert).expect("add CA");
        let no_resume_connector = TlsConnector::from(Arc::new(
            build_client_config_with_roots(root_store.clone())
                .expect("no-resume cfg"),
        ));

        let mut control_cfg = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("versions")
            .with_root_certificates(root_store)
            .with_no_client_auth();
        control_cfg.resumption = Resumption::in_memory_sessions(32);
        let control_connector = TlsConnector::from(Arc::new(control_cfg));

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            for _ in 0..4 {
                let Ok((sock, _)) = listener.accept().await else {
                    break;
                };
                let acc = acceptor.clone();
                tokio::spawn(async move {
                    if let Ok(mut tls) = acc.accept(sock).await {
                        let mut buf = [0_u8; 4];
                        let _ = tls.read(&mut buf).await;
                        let _ = tls.write_all(b"OK").await;
                        let _ = tls.shutdown().await;
                    }
                });
            }
        });

        let server_name =
            ServerName::try_from("localhost".to_owned()).expect("name");
        // Control client resumes on 2nd connection, proving server issues
        // tickets/sessions.
        for attempt in 0..2 {
            let tcp = TcpStream::connect(addr).await.expect("connect");
            let mut tls = control_connector
                .connect(server_name.clone(), tcp)
                .await
                .expect("control tls");
            tls.write_all(b"HI").await.expect("w");
            let mut r = [0_u8; 2];
            tls.read_exact(&mut r).await.expect("r");
            let kind = tls.get_ref().1.handshake_kind();
            if attempt == 1 {
                assert_eq!(
                    kind,
                    Some(rustls::HandshakeKind::Resumed),
                    "control client should resume on 2nd connection"
                );
            }
        }

        // Production `build_client_config_with_roots` MUST perform a Full
        // handshake every time (never Resumed).
        for attempt in 0..2 {
            let tcp = TcpStream::connect(addr).await.expect("connect");
            let mut tls = no_resume_connector
                .connect(server_name.clone(), tcp)
                .await
                .expect("no-resume tls");
            tls.write_all(b"HI").await.expect("w");
            let mut r = [0_u8; 2];
            tls.read_exact(&mut r).await.expect("r");
            assert_eq!(
                tls.get_ref().1.handshake_kind(),
                Some(rustls::HandshakeKind::Full),
                "attempt {attempt}: Resumption::disabled() must never resume"
            );
        }
    }

    #[tokio::test]
    async fn starttls_avoids_double_greeting_deadlock_resets_caps_and_guards_buffered_bytes()
     {
        let (acceptor, connector) = test_tls_acceptor_and_connector();

        // 1. Real STARTTLS server sends `* OK` ONCE in plaintext, upgrades to
        //    TLS, sends NO second `* OK`, and refreshes capabilities.
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let (sock, _) = listener.accept().await.expect("accept");
            let mut reader = BufReader::new(sock);
            reader
                .get_mut()
                .write_all(b"* OK [CAPABILITY IMAP4rev1 STARTTLS PREAUTH_ONLY] Mock STARTTLS\r\n")
                .await
                .expect("greeting");

            let mut line = String::new();
            loop {
                line.clear();
                let n = reader.read_line(&mut line).await.expect("read");
                assert!(n > 0);
                let mut parts = line.trim_end().splitn(2, ' ');
                let tag = parts.next().unwrap_or("");
                let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                if cmd == "CAPABILITY" {
                    reader
                        .get_mut()
                        .write_all(
                            format!("* CAPABILITY IMAP4rev1 STARTTLS PREAUTH_ONLY\r\n{tag} OK\r\n")
                                .as_bytes(),
                        )
                        .await
                        .expect("cap");
                } else if cmd == "STARTTLS" {
                    assert!(
                        reader.buffer().is_empty(),
                        "mock server buffer must be empty before TLS accept"
                    );
                    reader
                        .get_mut()
                        .write_all(format!("{tag} OK Begin TLS\r\n").as_bytes())
                        .await
                        .expect("starttls ok");
                    reader.get_mut().flush().await.expect("flush");
                    break;
                }
            }

            let plain = reader.into_inner();
            let tls = acceptor.accept(plain).await.expect("tls accept");
            let mut tls_reader = BufReader::new(tls);
            // Explicitly DO NOT send a second `* OK` greeting after TLS!
            loop {
                line.clear();
                let n =
                    tls_reader.read_line(&mut line).await.expect("tls read");
                if n == 0 {
                    break;
                }
                let mut parts = line.trim_end().splitn(2, ' ');
                let tag = parts.next().unwrap_or("");
                let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                if cmd == "CAPABILITY" {
                    tls_reader
                        .get_mut()
                        .write_all(
                            format!("* CAPABILITY IMAP4rev1 IDLE AUTH=PLAIN\r\n{tag} OK\r\n")
                                .as_bytes(),
                        )
                        .await
                        .expect("tls cap");
                } else if cmd.starts_with("LOGIN ") {
                    tls_reader
                        .get_mut()
                        .write_all(format!("{tag} OK Logged in\r\n").as_bytes())
                        .await
                        .expect("login ok");
                } else if cmd.starts_with("SELECT ") {
                    tls_reader
                        .get_mut()
                        .write_all(
                            format!("* 0 EXISTS\r\n* OK [UIDVALIDITY 7]\r\n{tag} OK Selected\r\n")
                                .as_bytes(),
                        )
                        .await
                        .expect("select ok");
                } else if cmd == "LOGOUT" {
                    tls_reader
                        .get_mut()
                        .write_all(format!("* BYE\r\n{tag} OK\r\n").as_bytes())
                        .await
                        .expect("logout ok");
                    break;
                } else {
                    tls_reader
                        .get_mut()
                        .write_all(format!("{tag} OK\r\n").as_bytes())
                        .await
                        .expect("ok");
                }
            }
        });

        let connected =
            connect_imap_stream_with_connector_and_env_and_deadline(
                "127.0.0.1",
                addr.port(),
                true,
                Instant::now() + Duration::from_secs(5),
                &connector,
                &|_| None,
            )
            .await
            .expect("STARTTLS handshake succeeds");
        assert!(connected.greeting_consumed.is_some());

        let profile = ProviderRegistry::by_id("gmail").expect("gmail");
        let creds = ImapCredentials::Password {
            username: "u@example.com".to_owned(),
            password: SecretString::new("pw"),
        };
        let caps = probe_connected_imap_stream(
            connected,
            profile,
            &creds,
            Duration::from_secs(3),
        )
        .await
        .expect("probe succeeds without second greeting");
        assert!(caps.iter().any(|c| c == "IDLE"));
        assert!(
            !caps.iter().any(|c| c == "PREAUTH_ONLY"),
            "plaintext pre-TLS capabilities must be cleared after upgrade: {caps:?}"
        );

        // 2. Missing STARTTLS capability must fail-closed before credentials.
        let no_cap_listener =
            TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let no_cap_addr = no_cap_listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let (sock, _) = no_cap_listener.accept().await.expect("accept");
            let mut reader = BufReader::new(sock);
            let _ = reader.get_mut().write_all(b"* OK Ready\r\n").await;
            let mut line = String::new();
            let _ = reader.read_line(&mut line).await;
            let tag = line.split_whitespace().next().unwrap_or("T1");
            let _ = reader
                .get_mut()
                .write_all(
                    format!(
                        "* CAPABILITY IMAP4rev1 AUTH=PLAIN\r\n{tag} OK\r\n"
                    )
                    .as_bytes(),
                )
                .await;
        });
        let no_cap_err =
            connect_imap_stream_with_connector_and_env_and_deadline(
                "127.0.0.1",
                no_cap_addr.port(),
                true,
                Instant::now() + Duration::from_secs(3),
                &connector,
                &|_| None,
            )
            .await
            .expect_err("missing STARTTLS must fail closed");
        assert!(no_cap_err.to_string().contains("STARTTLS"));

        // 3. [RISK-NOTE] Non-empty `buf_reader.buffer()` after `STARTTLS OK`
        //    must be rejected BEFORE `into_inner()` / TLS handshake.
        let (client_dup, mut server_dup) = tokio::io::duplex(1024);
        tokio::spawn(async move {
            server_dup.write_all(b"* OK Ready\r\n").await.expect("g");
            let mut buf = [0_u8; 128];
            let _ = server_dup.read(&mut buf).await;
            server_dup
                .write_all(b"* CAPABILITY IMAP4rev1 STARTTLS\r\nT1 OK\r\n")
                .await
                .expect("cap");
            let _ = server_dup.read(&mut buf).await;
            // Send `T2 OK` AND trailing pipelined bytes in the same write!
            server_dup
                .write_all(b"T2 OK Begin TLS\r\nPIPELINED_GARBAGE")
                .await
                .expect("pipelined");
        });
        let buf_err = negotiate_starttls_plaintext(
            client_dup,
            "127.0.0.1",
            143,
            ProxyMode::Direct,
            Instant::now() + Duration::from_secs(2),
        )
        .await
        .expect_err("non-empty BufReader buffer must be rejected");
        assert!(
            buf_err
                .to_string()
                .contains("buffered plaintext bytes remain"),
            "unexpected error: {buf_err}"
        );
    }

    #[tokio::test]
    async fn tls_eof_fault_injection_recovers_within_three_attempts_for_imap_and_oauth()
     {
        let (acceptor, connector) = test_tls_acceptor_and_connector();

        // 1. IMAP: attempts 1 & 2 drop TCP mid-TLS handshake -> attempt 3
        //    completes TLS and syncs cleanly.
        let imap_attempts = Arc::new(AtomicUsize::new(0));
        let imap_attempts_srv = imap_attempts.clone();
        let imap_listener =
            TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let imap_addr = imap_listener.local_addr().expect("addr");
        let imap_acc = acceptor.clone();
        tokio::spawn(async move {
            loop {
                let Ok((sock, _)) = imap_listener.accept().await else {
                    break;
                };
                let n = imap_attempts_srv.fetch_add(1, Ordering::SeqCst);
                if n < 2 {
                    drop(sock);
                    continue;
                }
                let tls = imap_acc.accept(sock).await.expect("tls accept");
                let mut reader = BufReader::new(tls);
                reader
                    .get_mut()
                    .write_all(b"* OK Mock IMAPS\r\n")
                    .await
                    .expect("greet");
                let mut line = String::new();
                loop {
                    line.clear();
                    let read = reader.read_line(&mut line).await.expect("read");
                    if read == 0 {
                        break;
                    }
                    let mut parts = line.trim_end().splitn(2, ' ');
                    let tag = parts.next().unwrap_or("");
                    let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                    if cmd == "CAPABILITY" {
                        reader
                            .get_mut()
                            .write_all(
                                format!(
                                    "* CAPABILITY IMAP4rev1\r\n{tag} OK\r\n"
                                )
                                .as_bytes(),
                            )
                            .await
                            .expect("cap");
                    } else if cmd.starts_with("SELECT ") {
                        reader
                            .get_mut()
                            .write_all(
                                format!("* 0 EXISTS\r\n* OK [UIDVALIDITY 11]\r\n{tag} OK\r\n")
                                    .as_bytes(),
                            )
                            .await
                            .expect("sel");
                    } else if cmd == "LOGOUT" {
                        reader
                            .get_mut()
                            .write_all(
                                format!("* BYE\r\n{tag} OK\r\n").as_bytes(),
                            )
                            .await
                            .expect("bye");
                        break;
                    } else {
                        reader
                            .get_mut()
                            .write_all(format!("{tag} OK\r\n").as_bytes())
                            .await
                            .expect("ok");
                    }
                }
            }
        });

        let connected =
            connect_imap_stream_with_connector_and_env_and_deadline(
                "127.0.0.1",
                imap_addr.port(),
                false,
                Instant::now() + Duration::from_secs(10),
                &connector,
                &|_| None,
            )
            .await
            .expect("IMAP must recover on 3rd attempt after 2 TLS EOFs");
        assert_eq!(imap_attempts.load(Ordering::SeqCst), 3);
        let batch = sync_connected_imap_stream_permitted(
            connected,
            ProviderRegistry::by_id("gmail").expect("gmail"),
            &ImapCredentials::Password {
                username: "u@gmail.com".to_owned(),
                password: SecretString::new("pw"),
            },
            &SyncCheckpoint {
                folder: "INBOX".to_owned(),
                uid_validity: None,
                highest_modseq: None,
                last_seen_uid: 0,
                ..SyncCheckpoint::default()
            },
            None,
        )
        .await
        .expect("sync succeeds after recovery");
        assert_eq!(batch.next_checkpoint.uid_validity, Some(11));

        // 2. OAuth2 HTTPS pre-write TLS-EOF: drops attempts 1 & 2, succeeds on
        //    attempt 3 before writing POST bytes.
        let oauth_attempts = Arc::new(AtomicUsize::new(0));
        let oauth_attempts_srv = oauth_attempts.clone();
        let oauth_listener =
            TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let oauth_addr = oauth_listener.local_addr().expect("addr");
        tokio::spawn(async move {
            loop {
                let Ok((sock, _)) = oauth_listener.accept().await else {
                    break;
                };
                let n = oauth_attempts_srv.fetch_add(1, Ordering::SeqCst);
                if n < 2 {
                    drop(sock);
                    continue;
                }
                let mut tls = acceptor.accept(sock).await.expect("tls accept");
                let mut buf = [0_u8; 2048];
                let _ = tls.read(&mut buf).await;
                let body = r#"{"access_token":"ok","expires_in":3600}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                tls.write_all(resp.as_bytes()).await.expect("write");
                let _ = tls.shutdown().await;
            }
        });

        let token_url =
            format!("https://127.0.0.1:{}/token", oauth_addr.port());
        let resp = post_form_over_rustls_with_connector_and_env(
            &token_url,
            &[("grant_type".to_owned(), "refresh_token".to_owned())],
            Duration::from_secs(10),
            &connector,
            &|_| None,
        )
        .await
        .expect("OAuth pre-write TLS-EOF must recover on 3rd attempt");
        assert_eq!(resp.status, 200);
        assert_eq!(oauth_attempts.load(Ordering::SeqCst), 3);

        // 3. Exhausted retries preserve diagnostic `(stage, target, proxy,
        //    io_kind)` context and respect `MIN_AUTH_RESERVE_BUDGET` (3s).
        let always_drop_listener =
            TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let always_drop_addr = always_drop_listener.local_addr().expect("addr");
        let short_budget_hits = Arc::new(AtomicUsize::new(0));
        let short_hits_srv = short_budget_hits.clone();
        tokio::spawn(async move {
            while let Ok((sock, _)) = always_drop_listener.accept().await {
                short_hits_srv.fetch_add(1, Ordering::SeqCst);
                drop(sock);
            }
        });

        // With 3s total deadline, remaining < 3s + backoff so only 1 attempt
        // runs (never starving auth budget).
        let err = connect_imap_stream_with_connector_and_env_and_deadline(
            "127.0.0.1",
            always_drop_addr.port(),
            false,
            Instant::now() + Duration::from_secs(3),
            &connector,
            &|_| None,
        )
        .await
        .expect_err("must fail without retrying past reserve budget");
        assert_eq!(short_budget_hits.load(Ordering::SeqCst), 1);
        let msg = err.to_string();
        assert!(msg.contains("stage=tls_handshake"), "got: {msg}");
        assert!(msg.contains("proxy=direct"), "got: {msg}");
        assert!(msg.contains("io_kind="), "got: {msg}");
    }

    #[tokio::test]
    async fn oauth_eof_after_request_bytes_written_never_replays() {
        let (acceptor, connector) = test_tls_acceptor_and_connector();
        let post_requests_seen = Arc::new(AtomicUsize::new(0));
        let seen_srv = post_requests_seen.clone();

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            while let Ok((sock, _)) = listener.accept().await {
                let acc = acceptor.clone();
                let hits = seen_srv.clone();
                tokio::spawn(async move {
                    let mut tls = acc.accept(sock).await.expect("tls");
                    let mut buf = [0_u8; 4096];
                    let n = tls.read(&mut buf).await.unwrap_or(0);
                    if n > 0 {
                        hits.fetch_add(1, Ordering::SeqCst);
                    }
                    // Immediately drop TLS stream without close_notify or HTTP
                    // response after receiving `/token` POST bytes.
                    drop(tls);
                });
            }
        });

        let token_url = format!("https://127.0.0.1:{}/token", addr.port());
        let err = post_form_over_rustls_with_connector_and_env(
            &token_url,
            &[
                ("grant_type".to_owned(), "authorization_code".to_owned()),
                ("code".to_owned(), "one-time-auth-code".to_owned()),
            ],
            Duration::from_secs(10),
            &connector,
            &|_| None,
        )
        .await
        .expect_err("EOF after writing POST bytes must fail immediately");

        assert_eq!(
            post_requests_seen.load(Ordering::SeqCst),
            1,
            "[RISK-NOTE] OAuth /token POST must NEVER replay after writing bytes (got: {err})"
        );
    }

    #[tokio::test]
    async fn proxy_connect_socks5_socks5h_no_proxy_and_dual_stack_fallback() {
        // 1. Proxy env precedence + NO_PROXY bypass.
        let imap_env = |k: &str| match k {
            "TUULIK_IMAP_PROXY" => {
                Some("socks5h://u:p@127.0.0.1:1080".to_owned())
            }
            "ALL_PROXY" => Some("http://127.0.0.1:8080".to_owned()),
            _ => None,
        };
        let imap_proxy = resolve_proxy(
            ProxyTargetKind::Imap,
            "imap.gmail.com",
            993,
            &imap_env,
        )
        .expect("resolve")
        .expect("imap proxy");
        assert_eq!(imap_proxy.mode(), ProxyMode::Socks5h);

        let bypassed_env = |k: &str| match k {
            "TUULIK_IMAP_PROXY" => Some("http://127.0.0.1:8080".to_owned()),
            "NO_PROXY" => Some("imap.gmail.com".to_owned()),
            _ => None,
        };
        assert!(
            resolve_proxy(
                ProxyTargetKind::Imap,
                "imap.gmail.com",
                993,
                &bypassed_env
            )
            .expect("resolve")
            .is_none()
        );

        // 2. Live HTTP CONNECT tunnel forwarding payload.
        let http_proxy_listener =
            TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let http_proxy_addr = http_proxy_listener.local_addr().expect("addr");
        let http_seen = Arc::new(Mutex::new(String::new()));
        let http_seen_srv = http_seen.clone();
        tokio::spawn(async move {
            let (mut sock, _) =
                http_proxy_listener.accept().await.expect("accept");
            let mut buf = [0_u8; 512];
            let n = sock.read(&mut buf).await.expect("read");
            *http_seen_srv.lock().expect("lock") =
                String::from_utf8_lossy(&buf[..n]).into_owned();
            sock.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await
                .expect("200");
            let mut ping = [0_u8; 4];
            sock.read_exact(&mut ping).await.expect("ping");
            assert_eq!(&ping, b"PING");
            sock.write_all(b"TUNNELED_OK").await.expect("payload");
        });
        let http_cfg = resolve_proxy(
            ProxyTargetKind::Imap,
            "imap.example.com",
            993,
            &|k| {
                (k == "HTTPS_PROXY").then(|| {
                    format!(
                        "http://alice:pw@127.0.0.1:{}",
                        http_proxy_addr.port()
                    )
                })
            },
        )
        .expect("resolve")
        .expect("cfg");
        let mut tunneled_http = establish_tunnel_tcp(
            "imap.example.com",
            993,
            Some(&http_cfg),
            false,
            Instant::now() + Duration::from_secs(2),
        )
        .await
        .expect("http connect tunnel");
        assert!(tunneled_http.nodelay().expect("nodelay"));
        tunneled_http.write_all(b"PING").await.expect("ping");
        let mut payload = [0_u8; 11];
        tunneled_http.read_exact(&mut payload).await.expect("read");
        assert_eq!(&payload, b"TUNNELED_OK");
        assert!(
            http_seen
                .lock()
                .expect("lock")
                .contains("CONNECT imap.example.com:993 HTTP/1.1")
        );

        // 3. Live RFC 1928 + RFC 1929 SOCKS5 (IPv4) & SOCKS5h (domain ATYP 0x03).
        for (scheme, remote_dns, expected_atyp) in
            [("socks5", false, 0x01_u8), ("socks5h", true, 0x03_u8)]
        {
            let socks_listener =
                TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let socks_addr = socks_listener.local_addr().expect("addr");
            tokio::spawn(async move {
                let (mut sock, _) =
                    socks_listener.accept().await.expect("accept");
                let mut greet = [0_u8; 4];
                sock.read_exact(&mut greet).await.expect("greet");
                assert_eq!(greet, [0x05, 0x02, 0x00, 0x02]);
                sock.write_all(&[0x05, 0x02])
                    .await
                    .expect("select userpass");

                let mut auth_hdr = [0_u8; 2];
                sock.read_exact(&mut auth_hdr).await.expect("auth hdr");
                assert_eq!(auth_hdr[0], 0x01);
                let mut ubuf = vec![0_u8; usize::from(auth_hdr[1])];
                sock.read_exact(&mut ubuf).await.expect("user");
                let mut plen = [0_u8; 1];
                sock.read_exact(&mut plen).await.expect("plen");
                let mut pbuf = vec![0_u8; usize::from(plen[0])];
                sock.read_exact(&mut pbuf).await.expect("pass");
                assert_eq!(&ubuf, b"bob");
                assert_eq!(&pbuf, b"s3cr3t");
                sock.write_all(&[0x01, 0x00]).await.expect("auth ok");

                let mut req_hdr = [0_u8; 4];
                sock.read_exact(&mut req_hdr).await.expect("req hdr");
                assert_eq!(req_hdr[0..3], [0x05, 0x01, 0x00]);
                assert_eq!(req_hdr[3], expected_atyp);
                match expected_atyp {
                    0x01 => {
                        let mut rest = [0_u8; 6];
                        sock.read_exact(&mut rest).await.expect("ipv4+port");
                    }
                    0x03 => {
                        let mut dlen = [0_u8; 1];
                        sock.read_exact(&mut dlen).await.expect("dlen");
                        let mut rest = vec![0_u8; usize::from(dlen[0]) + 2];
                        sock.read_exact(&mut rest).await.expect("domain+port");
                    }
                    _ => unreachable!(),
                }
                sock.write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0, 1])
                    .await
                    .expect("reply ok");
                sock.write_all(b"SOCKS_OK").await.expect("data");
            });

            let proxy_cfg = resolve_proxy(
                ProxyTargetKind::OAuthHttps,
                "127.0.0.1",
                443,
                &|k| {
                    (k == "ALL_PROXY").then(|| {
                        format!(
                            "{scheme}://bob:s3cr3t@127.0.0.1:{}",
                            socks_addr.port()
                        )
                    })
                },
            )
            .expect("resolve")
            .expect("socks cfg");
            assert_eq!(
                proxy_cfg.mode(),
                if remote_dns {
                    ProxyMode::Socks5h
                } else {
                    ProxyMode::Socks5
                }
            );
            let target_host = if remote_dns {
                "oauth2.googleapis.com"
            } else {
                "127.0.0.1"
            };
            let mut tunneled_socks = establish_tunnel_tcp(
                target_host,
                443,
                Some(&proxy_cfg),
                false,
                Instant::now() + Duration::from_secs(2),
            )
            .await
            .expect("socks tunnel");
            let mut out = [0_u8; 8];
            tunneled_socks.read_exact(&mut out).await.expect("read");
            assert_eq!(&out, b"SOCKS_OK");
        }

        // 4. Dual-stack / multi-address fallback: first dead address fails,
        //    second listening address succeeds with `TCP_NODELAY = true`.
        let dead_listener = TcpListener::bind("127.0.0.1:0").await.expect("b");
        let dead_addr = dead_listener.local_addr().expect("addr");
        drop(dead_listener);
        let live_listener = TcpListener::bind("127.0.0.1:0").await.expect("b");
        let live_addr = live_listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let _ = live_listener.accept().await;
        });

        let fallback_stream = connect_addrs_with_fallback(
            "localhost",
            live_addr.port(),
            vec![dead_addr, live_addr],
            Instant::now() + Duration::from_secs(3),
            ProxyMode::Direct,
        )
        .await
        .expect("fallback to second address succeeds");
        assert!(fallback_stream.nodelay().expect("nodelay"));
    }

    #[tokio::test]
    async fn http_connect_with_starttls_preserves_coalesced_server_greeting() {
        let (acceptor, connector) = test_tls_acceptor_and_connector();
        let proxy_listener =
            TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let proxy_addr = proxy_listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let (sock, _) = proxy_listener.accept().await.expect("accept");
            let mut reader = BufReader::new(sock);
            let mut line = String::new();
            loop {
                line.clear();
                let n = reader.read_line(&mut line).await.expect("read");
                if n == 0 || line == "\r\n" {
                    break;
                }
            }
            // Write HTTP 200 AND the server-speaks-first IMAP `* OK` greeting in
            // one coalesced TCP write, simulating a live HTTP proxy forwarding
            // port 143 banner immediately.
            reader
                .get_mut()
                .write_all(
                    b"HTTP/1.1 200 Connection Established\r\n\r\n* OK [CAPABILITY IMAP4rev1 STARTTLS] Coalesced Ready\r\n",
                )
                .await
                .expect("coalesced 200 + greeting");

            loop {
                line.clear();
                let n = reader.read_line(&mut line).await.expect("read cmd");
                assert!(n > 0);
                let mut parts = line.trim_end().splitn(2, ' ');
                let tag = parts.next().unwrap_or("");
                let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                if cmd == "CAPABILITY" {
                    reader
                        .get_mut()
                        .write_all(
                            format!("* CAPABILITY IMAP4rev1 STARTTLS\r\n{tag} OK\r\n")
                                .as_bytes(),
                        )
                        .await
                        .expect("cap");
                } else if cmd == "STARTTLS" {
                    reader
                        .get_mut()
                        .write_all(format!("{tag} OK Begin TLS\r\n").as_bytes())
                        .await
                        .expect("starttls ok");
                    reader.get_mut().flush().await.expect("flush");
                    break;
                }
            }

            let plain = reader.into_inner();
            let tls = acceptor.accept(plain).await.expect("tls accept");
            let mut tls_reader = BufReader::new(tls);
            loop {
                line.clear();
                let n =
                    tls_reader.read_line(&mut line).await.expect("tls read");
                if n == 0 {
                    break;
                }
                let mut parts = line.trim_end().splitn(2, ' ');
                let tag = parts.next().unwrap_or("");
                let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                if cmd == "CAPABILITY" {
                    tls_reader
                        .get_mut()
                        .write_all(
                            format!("* CAPABILITY IMAP4rev1 IDLE AUTH=PLAIN\r\n{tag} OK\r\n")
                                .as_bytes(),
                        )
                        .await
                        .expect("tls cap");
                } else if cmd == "LOGOUT" {
                    tls_reader
                        .get_mut()
                        .write_all(format!("* BYE\r\n{tag} OK\r\n").as_bytes())
                        .await
                        .expect("bye");
                    break;
                } else {
                    tls_reader
                        .get_mut()
                        .write_all(format!("{tag} OK\r\n").as_bytes())
                        .await
                        .expect("ok");
                }
            }
        });

        let connected =
            connect_imap_stream_with_connector_and_env_and_deadline(
                "127.0.0.1",
                143,
                true,
                Instant::now() + Duration::from_secs(5),
                &connector,
                &|k| {
                    (k == "TUULIK_IMAP_PROXY").then(|| {
                        format!("http://127.0.0.1:{}", proxy_addr.port())
                    })
                },
            )
            .await
            .expect("HTTP CONNECT + 143 STARTTLS must preserve coalesced * OK");

        let caps = probe_connected_imap_stream(
            connected,
            ProviderRegistry::by_id("gmail").expect("gmail"),
            &ImapCredentials::Password {
                username: "u@example.com".to_owned(),
                password: SecretString::new("pw"),
            },
            Duration::from_secs(3),
        )
        .await
        .expect("probe succeeds after coalesced HTTP CONNECT + STARTTLS");
        assert!(caps.iter().any(|c| c == "IDLE"));
    }
}
