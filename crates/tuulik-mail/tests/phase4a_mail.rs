use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tuulik_core::{UnsubscribeMethod, UnsubscribeStatus};
use tuulik_mail::{
    BoxUnsubscribeFuture, DnsResolver, ImapSession, MailError, RemoteMutation,
    UnsubscribeHttpResponse, UnsubscribeHttpTransport, ValidatedUnsubscribeUrl,
    execute_rfc8058_unsubscribe, is_public_unicast_ip,
    parse_unsubscribe_headers, validate_unsubscribe_url,
};

async fn spawn_mock_imap_server(
    capabilities: &'static str,
) -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback imap");
    let addr = listener.local_addr().expect("local addr");
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let recorded_bg = Arc::clone(&recorded);

    tokio::spawn(async move {
        let Ok((stream, _)) = listener.accept().await else {
            return;
        };
        let mut reader = BufReader::new(stream);
        let greeting =
            format!("* OK [CAPABILITY {capabilities}] Mock ready\r\n");
        let _ = reader.get_mut().write_all(greeting.as_bytes()).await;

        let mut line = String::new();
        loop {
            line.clear();
            let Ok(n) = reader.read_line(&mut line).await else {
                break;
            };
            if n == 0 {
                break;
            }
            let trimmed = line.trim_end_matches(['\r', '\n']).trim();
            let Some((tag, rest)) = trimmed.split_once(' ') else {
                continue;
            };
            recorded_bg
                .lock()
                .expect("commands mutex")
                .push(rest.to_owned());

            let upper = rest.to_ascii_uppercase();
            if upper == "CAPABILITY" {
                let resp =
                    format!("* CAPABILITY {capabilities}\r\n{tag} OK\r\n");
                let _ = reader.get_mut().write_all(resp.as_bytes()).await;
            } else if upper == "LOGOUT" {
                let _ = reader
                    .get_mut()
                    .write_all(
                        format!("* BYE logging out\r\n{tag} OK\r\n").as_bytes(),
                    )
                    .await;
                break;
            } else {
                let _ = reader
                    .get_mut()
                    .write_all(format!("{tag} OK done\r\n").as_bytes())
                    .await;
            }
        }
    });

    (addr, recorded)
}

#[tokio::test]
async fn imap_move_and_uidplus_mutation_wire_commands() {
    let (addr, commands) =
        spawn_mock_imap_server("IMAP4rev1 MOVE UIDPLUS").await;
    let stream = TcpStream::connect(addr).await.expect("connect");
    let mut session =
        ImapSession::from_stream_with_timeout(stream, Duration::from_secs(5))
            .await
            .expect("greeting");
    session.capability().await.expect("cap");

    session
        .uid_move(&[3, 1, 2], "Archive")
        .await
        .expect("uid_move");
    session
        .apply_remote_mutation(
            &RemoteMutation::SetRead {
                remote_uid: 5,
                read: true,
            },
            "Archive",
            "Trash",
        )
        .await
        .expect("set read");
    session
        .apply_remote_mutation(
            &RemoteMutation::SetStarred {
                remote_uid: 6,
                starred: false,
            },
            "Archive",
            "Trash",
        )
        .await
        .expect("set starred");
    session
        .apply_remote_mutation(
            &RemoteMutation::MoveToTrash { remote_uid: 7 },
            "Archive",
            "Trash",
        )
        .await
        .expect("move to trash");
    session
        .apply_remote_mutation(
            &RemoteMutation::Expunge {
                remote_uids: vec![9, 8],
            },
            "Archive",
            "Trash",
        )
        .await
        .expect("expunge");
    session.logout().await.expect("logout");

    let log = commands.lock().expect("commands").clone();
    assert!(log.iter().any(|c| c == "UID MOVE 1:3 \"Archive\""));
    assert!(
        log.iter()
            .any(|c| c == "UID STORE 5 +FLAGS.SILENT (\\Seen)")
    );
    assert!(
        log.iter()
            .any(|c| c == "UID STORE 6 -FLAGS.SILENT (\\Flagged)")
    );
    assert!(log.iter().any(|c| c == "UID MOVE 7 \"Trash\""));
    assert!(
        log.iter()
            .any(|c| c == "UID STORE 8:9 +FLAGS.SILENT (\\Deleted)")
    );
    assert!(log.iter().any(|c| c == "UID EXPUNGE 8:9"));
}

#[tokio::test]
async fn imap_legacy_copy_and_plain_expunge_fallbacks_without_move_or_uidplus()
{
    let (addr, commands) = spawn_mock_imap_server("IMAP4rev1").await;
    let stream = TcpStream::connect(addr).await.expect("connect");
    let mut session =
        ImapSession::from_stream_with_timeout(stream, Duration::from_secs(5))
            .await
            .expect("greeting");
    session.capability().await.expect("cap");

    session
        .uid_move(&[8, 7], "Trash")
        .await
        .expect("fallback copy+delete+expunge");
    session.logout().await.expect("logout");

    let log = commands.lock().expect("commands").clone();
    let copy_idx = log
        .iter()
        .position(|c| c == "UID COPY 7:8 \"Trash\"")
        .expect("UID COPY issued");
    let store_idx = log
        .iter()
        .position(|c| c == "UID STORE 7:8 +FLAGS.SILENT (\\Deleted)")
        .expect("UID STORE \\Deleted issued");
    let expunge_idx = log
        .iter()
        .position(|c| c == "EXPUNGE")
        .expect("plain EXPUNGE fallback issued");
    assert!(copy_idx < store_idx && store_idx < expunge_idx);
    assert!(!log.iter().any(|c| c.starts_with("UID MOVE")));
    assert!(!log.iter().any(|c| c.starts_with("UID EXPUNGE")));
}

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
}
