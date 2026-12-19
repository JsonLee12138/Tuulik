//! Integration tests for RFC 8058 One-Click unsubscribe, SSRF & DNS-rebinding
//! guards, redirect rejection, and HTTP response framing/deadlines.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tuulik_core::{UnsubscribeMethod, UnsubscribeStatus};
use tuulik_mail::{
    BoxUnsubscribeFuture, DnsResolver, MAX_UNSUBSCRIBE_RESPONSE_BYTES,
    MailError, RustlsUnsubscribeTransport, UnsubscribeHttpResponse,
    UnsubscribeHttpTransport, ValidatedUnsubscribeUrl,
    execute_rfc8058_unsubscribe, execute_rfc8058_unsubscribe_with_timeout,
    is_public_unicast_ip, parse_unsubscribe_headers,
    send_one_click_over_stream, validate_unsubscribe_url,
};

#[derive(Debug, Default)]
struct MockDnsResolver {
    records: BTreeMap<String, Vec<SocketAddr>>,
    lookups: AtomicUsize,
}

impl MockDnsResolver {
    fn with_entry(mut self, host: &str, addrs: Vec<SocketAddr>) -> Self {
        self.records.insert(host.to_owned(), addrs);
        self
    }

    fn lookup_count(&self) -> usize {
        self.lookups.load(Ordering::Acquire)
    }
}

impl DnsResolver for MockDnsResolver {
    fn resolve<'a>(
        &'a self,
        host: &'a str,
        _port: u16,
    ) -> BoxUnsubscribeFuture<'a, Vec<SocketAddr>> {
        self.lookups.fetch_add(1, Ordering::AcqRel);
        let found = self.records.get(host).cloned();
        Box::pin(async move {
            found.ok_or_else(|| {
                MailError::Transport(format!("no mock DNS record for `{host}`"))
            })
        })
    }
}

#[derive(Debug)]
struct MockUnsubscribeTransport {
    status_code: u16,
    calls: AtomicUsize,
    pinned_addrs: Mutex<Vec<SocketAddr>>,
}

impl MockUnsubscribeTransport {
    const fn returning(status_code: u16) -> Self {
        Self {
            status_code,
            calls: AtomicUsize::new(0),
            pinned_addrs: Mutex::new(Vec::new()),
        }
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::Acquire)
    }

    fn recorded_addrs(&self) -> Vec<SocketAddr> {
        self.pinned_addrs.lock().expect("addrs mutex").clone()
    }
}

impl UnsubscribeHttpTransport for MockUnsubscribeTransport {
    fn post_one_click<'a>(
        &'a self,
        _target: &'a ValidatedUnsubscribeUrl,
        pinned_addr: SocketAddr,
    ) -> BoxUnsubscribeFuture<'a, UnsubscribeHttpResponse> {
        self.calls.fetch_add(1, Ordering::AcqRel);
        self.pinned_addrs
            .lock()
            .expect("addrs mutex")
            .push(pinned_addr);
        let status = self.status_code;
        Box::pin(async move { Ok(UnsubscribeHttpResponse { status }) })
    }
}

#[tokio::test]
async fn rfc8058_one_click_happy_path_mailto_and_unsupported() {
    let public_addr =
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)), 443);
    let dns = MockDnsResolver::default()
        .with_entry("unsub.public.example", vec![public_addr]);

    for code in [200_u16, 202, 204] {
        let transport = MockUnsubscribeTransport::returning(code);
        let res = execute_rfc8058_unsubscribe(
            Some(
                "<mailto:stop@example.com?subject=a,b>, <https://unsub.public.example/optout?id=7>",
            ),
            Some("List-Unsubscribe=One-Click"),
            &dns,
            &transport,
        )
        .await;
        assert_eq!(res.status, UnsubscribeStatus::Unsubscribed);
        assert_eq!(res.method, UnsubscribeMethod::Rfc8058OneClick);
        assert_eq!(
            res.target.as_deref(),
            Some("https://unsub.public.example/optout?id=7")
        );
        assert_eq!(transport.call_count(), 1);
        assert_eq!(transport.recorded_addrs(), vec![public_addr]);
    }

    // Commas inside `<mailto:...>` must not corrupt URI extraction.
    let parsed = parse_unsubscribe_headers(
        Some(
            "<mailto:stop@example.com?subject=one,two>, <https://unsub.public.example/u>",
        ),
        Some("list-unsubscribe = one-click"),
    );
    assert_eq!(parsed.mailto_urls.len(), 1);
    assert_eq!(parsed.https_urls, vec!["https://unsub.public.example/u"]);
    assert!(parsed.one_click_post);

    let zero_transport = MockUnsubscribeTransport::returning(200);
    let zero_dns = MockDnsResolver::default();

    // Missing `One-Click` header falls back to mailto when present.
    let fallback_mailto = execute_rfc8058_unsubscribe(
        Some("<https://unsub.public.example/u>, <mailto:stop@example.com>"),
        None,
        &zero_dns,
        &zero_transport,
    )
    .await;
    assert_eq!(fallback_mailto.status, UnsubscribeStatus::MailtoRequired);
    assert_eq!(fallback_mailto.method, UnsubscribeMethod::Mailto);
    assert_eq!(
        fallback_mailto.target.as_deref(),
        Some("mailto:stop@example.com")
    );
    assert_eq!(zero_transport.call_count(), 0);
    assert_eq!(zero_dns.lookup_count(), 0);

    // HTTPS URL alone without `One-Click` returns Unsupported (no blind POST).
    let no_one_click = execute_rfc8058_unsubscribe(
        Some("<https://unsub.public.example/u>"),
        None,
        &zero_dns,
        &zero_transport,
    )
    .await;
    assert_eq!(no_one_click.status, UnsubscribeStatus::Unsupported);
    assert_eq!(no_one_click.method, UnsubscribeMethod::None);
    assert_eq!(zero_transport.call_count(), 0);

    // Absent headers -> Unsupported + None.
    let empty =
        execute_rfc8058_unsubscribe(None, None, &zero_dns, &zero_transport)
            .await;
    assert_eq!(empty.status, UnsubscribeStatus::Unsupported);
    assert_eq!(empty.method, UnsubscribeMethod::None);
}

#[tokio::test]
async fn rfc8058_ssrf_matrix_dns_rebinding_and_redirect_rejection() {
    assert!(!is_public_unicast_ip(IpAddr::V4(Ipv4Addr::LOCALHOST)));
    assert!(!is_public_unicast_ip(IpAddr::V6(Ipv6Addr::LOCALHOST)));
    assert!(is_public_unicast_ip(IpAddr::V4(Ipv4Addr::new(
        93, 184, 216, 34
    ))));

    let blocked_urls = [
        "http://unsub.public.example/u",
        "https://user:pass@unsub.public.example/u",
        "https://localhost/u",
        "https://localhost./u",
        "https://sub.localhost/u",
        "https://printer.local/u",
        "https://meta.internal/u",
        "https://intranet/u",
        "https://127.0.0.1/u",
        "https://10.0.0.1/u",
        "https://172.16.0.1/u",
        "https://192.168.1.1/u",
        "https://169.254.169.254/latest/meta-data",
        "https://100.64.0.1/u",
        "https://0.0.0.0/u",
        "https://[::1]/u",
        "https://[fc00::1]/u",
        "https://[fd12::1]/u",
        "https://[fe80::1]/u",
        "https://[::ffff:127.0.0.1]/u",
        "https://[::ffff:10.0.0.1]/u",
    ];

    let dns = MockDnsResolver::default()
        .with_entry(
            "rebind.public.example",
            vec![SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)), 443)],
        )
        .with_entry(
            "dual.public.example",
            vec![
                SocketAddr::new(
                    IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)),
                    443,
                ),
                SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1)), 443),
            ],
        )
        .with_entry(
            "redir.public.example",
            vec![SocketAddr::new(
                IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)),
                443,
            )],
        );

    let transport = MockUnsubscribeTransport::returning(200);
    for url in blocked_urls {
        assert!(
            validate_unsubscribe_url(url).is_err(),
            "URL `{url}` must fail SSRF static validation"
        );
        let header = format!("<{url}>");
        let res = execute_rfc8058_unsubscribe(
            Some(&header),
            Some("List-Unsubscribe=One-Click"),
            &dns,
            &transport,
        )
        .await;
        assert_eq!(
            res.status,
            UnsubscribeStatus::Failed,
            "blocked URL `{url}` must fail without POST"
        );
    }
    assert_eq!(transport.call_count(), 0);
    assert_eq!(dns.lookup_count(), 0);

    // DNS rebinding and split private/public A-record sets must fail closed
    // before opening a socket.
    for host in ["rebind.public.example", "dual.public.example"] {
        let header = format!("<https://{host}/unsub>");
        let res = execute_rfc8058_unsubscribe(
            Some(&header),
            Some("List-Unsubscribe=One-Click"),
            &dns,
            &transport,
        )
        .await;
        assert_eq!(res.status, UnsubscribeStatus::Failed);
    }
    assert_eq!(transport.call_count(), 0);

    // 301/302/307/308 redirects must NEVER be followed.
    for redir_code in [301_u16, 302, 307, 308] {
        let redir_transport = MockUnsubscribeTransport::returning(redir_code);
        let res = execute_rfc8058_unsubscribe(
            Some("<https://redir.public.example/unsub>"),
            Some("List-Unsubscribe=One-Click"),
            &dns,
            &redir_transport,
        )
        .await;
        assert_eq!(res.status, UnsubscribeStatus::Failed);
        assert!(res.message.contains("redirect"));
        assert_eq!(redir_transport.call_count(), 1);
    }

    // 5xx server failure returns Failed.
    let err_transport = MockUnsubscribeTransport::returning(500);
    let err_res = execute_rfc8058_unsubscribe(
        Some("<https://redir.public.example/unsub>"),
        Some("List-Unsubscribe=One-Click"),
        &dns,
        &err_transport,
    )
    .await;
    assert_eq!(err_res.status, UnsubscribeStatus::Failed);

    // RFC 6666 IPv6 Discard-Only `100::/64` must be rejected by SSRF guard.
    assert!(!is_public_unicast_ip(IpAddr::V6(
        "100::".parse().expect("v6")
    )));
    assert!(!is_public_unicast_ip(IpAddr::V6(
        "100::1".parse().expect("v6")
    )));
    assert!(
        validate_unsubscribe_url("https://[100::1]/unsub").is_err(),
        "RFC 6666 discard-only IPv6 must fail static SSRF check"
    );
}

#[tokio::test]
async fn rfc8058_http_keep_alive_large_body_oversized_headers_and_single_deadline()
 {
    struct SlowDns(SocketAddr);
    impl DnsResolver for SlowDns {
        fn resolve<'a>(
            &'a self,
            _host: &'a str,
            _port: u16,
        ) -> BoxUnsubscribeFuture<'a, Vec<SocketAddr>> {
            let addr = self.0;
            Box::pin(async move {
                tokio::time::sleep(Duration::from_millis(75)).await;
                Ok(vec![addr])
            })
        }
    }
    struct SlowTransport;
    impl UnsubscribeHttpTransport for SlowTransport {
        fn post_one_click<'a>(
            &'a self,
            _target: &'a ValidatedUnsubscribeUrl,
            _pinned_addr: SocketAddr,
        ) -> BoxUnsubscribeFuture<'a, UnsubscribeHttpResponse> {
            Box::pin(async move {
                tokio::time::sleep(Duration::from_millis(90)).await;
                Ok(UnsubscribeHttpResponse { status: 200 })
            })
        }
    }

    let target =
        validate_unsubscribe_url("https://unsub.public.example/optout")
            .expect("valid target");

    // 1. Keep-alive server returns `200 OK\r\n\r\n` and keeps socket open
    // without closing: client must return immediately without waiting for EOF.
    let keepalive_listener =
        TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let keepalive_addr = keepalive_listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let Ok((mut sock, _)) = keepalive_listener.accept().await else {
            return;
        };
        let mut req_buf = [0_u8; 512];
        let _ = tokio::io::AsyncReadExt::read(&mut sock, &mut req_buf).await;
        let _ = sock
            .write_all(
                b"HTTP/1.1 200 OK\r\nConnection: keep-alive\r\nContent-Length: 0\r\n\r\n",
            )
            .await;
        let _ = sock.flush().await;
        // Intentionally hold connection open past deadline to prove no EOF wait!
        tokio::time::sleep(Duration::from_secs(5)).await;
    });
    let mut keepalive_stream =
        TcpStream::connect(keepalive_addr).await.expect("connect");
    let res = send_one_click_over_stream(
        &mut keepalive_stream,
        &target,
        tokio::time::Instant::now() + Duration::from_secs(2),
    )
    .await
    .expect("keep-alive 200 must succeed without EOF");
    assert_eq!(res.status, 200);

    // 2. Response body > 64 KiB (128 KiB) must succeed once headers finish.
    let big_body_listener =
        TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let big_body_addr = big_body_listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let Ok((mut sock, _)) = big_body_listener.accept().await else {
            return;
        };
        let mut req_buf = [0_u8; 512];
        let _ = tokio::io::AsyncReadExt::read(&mut sock, &mut req_buf).await;
        let body = vec![b'x'; 128 * 1024];
        let hdr = format!(
            "HTTP/1.1 204 No Content\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let _ = sock.write_all(hdr.as_bytes()).await;
        let _ = sock.write_all(&body).await;
        let _ = sock.flush().await;
    });
    let mut big_body_stream =
        TcpStream::connect(big_body_addr).await.expect("connect");
    let big_res = send_one_click_over_stream(
        &mut big_body_stream,
        &target,
        tokio::time::Instant::now() + Duration::from_secs(2),
    )
    .await
    .expect("> 64 KiB response body must still succeed");
    assert_eq!(big_res.status, 204);

    // 3. Response HEADERS > 64 KiB without `\r\n\r\n` must fail closed.
    let big_hdr_listener =
        TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let big_hdr_addr = big_hdr_listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let Ok((mut sock, _)) = big_hdr_listener.accept().await else {
            return;
        };
        let mut req_buf = [0_u8; 512];
        let _ = tokio::io::AsyncReadExt::read(&mut sock, &mut req_buf).await;
        let _ = sock.write_all(b"HTTP/1.1 200 OK\r\nX-Pad: ").await;
        let pad = vec![b'a'; MAX_UNSUBSCRIBE_RESPONSE_BYTES + 256];
        let _ = sock.write_all(&pad).await;
        let _ = sock.flush().await;
    });
    let mut big_hdr_stream =
        TcpStream::connect(big_hdr_addr).await.expect("connect");
    let hdr_err = send_one_click_over_stream(
        &mut big_hdr_stream,
        &target,
        tokio::time::Instant::now() + Duration::from_secs(2),
    )
    .await
    .expect_err("oversized headers must fail");
    assert!(matches!(hdr_err, MailError::Protocol(_)));

    // 4. Slowloris trickling 1 header byte every 25ms must hit the SINGLE
    // deadline (`120ms`) instead of refreshing per-read timers indefinitely.
    let slowloris_listener =
        TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let slowloris_addr = slowloris_listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let Ok((mut sock, _)) = slowloris_listener.accept().await else {
            return;
        };
        let mut req_buf = [0_u8; 512];
        let _ = tokio::io::AsyncReadExt::read(&mut sock, &mut req_buf).await;
        let _ = sock.write_all(b"HTTP/1.1 200 OK\r\n").await;
        for _ in 0..30 {
            tokio::time::sleep(Duration::from_millis(25)).await;
            if sock.write_all(b"X").await.is_err() {
                break;
            }
        }
    });
    let mut slowloris_stream =
        TcpStream::connect(slowloris_addr).await.expect("connect");
    let start = tokio::time::Instant::now();
    let slow_err = send_one_click_over_stream(
        &mut slowloris_stream,
        &target,
        start + Duration::from_millis(120),
    )
    .await
    .expect_err("slowloris must hit single deadline");
    assert!(matches!(slow_err, MailError::Transport(_)));
    assert!(start.elapsed() < Duration::from_millis(600));

    // 5. RustlsUnsubscribeTransport enforces single total deadline including TLS
    // handshake stall.
    let stalled_tls_listener =
        TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let stalled_tls_addr = stalled_tls_listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let Ok((_sock, _)) = stalled_tls_listener.accept().await else {
            return;
        };
        tokio::time::sleep(Duration::from_secs(2)).await;
    });
    let tls_err = RustlsUnsubscribeTransport
        .post_one_click_with_deadline(
            &target,
            stalled_tls_addr,
            tokio::time::Instant::now() + Duration::from_millis(100),
        )
        .await
        .expect_err("stalled TLS handshake must hit total deadline");
    assert!(matches!(tls_err, MailError::Transport(_)));

    // 6. Full `execute_rfc8058_unsubscribe_with_timeout` spans DNS + transport
    // under ONE total budget.
    let public_addr =
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)), 443);
    let combined_res = execute_rfc8058_unsubscribe_with_timeout(
        Some("<https://unsub.public.example/optout>"),
        Some("List-Unsubscribe=One-Click"),
        &SlowDns(public_addr),
        &SlowTransport,
        Duration::from_millis(120),
    )
    .await;
    assert_eq!(combined_res.status, UnsubscribeStatus::Failed);
}
