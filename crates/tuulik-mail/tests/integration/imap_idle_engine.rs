//! Deterministic RFC 2177 `IMAP IDLE` keepalive engine integration tests.
//!
//! Runs 100% locally against loopback Mock IMAP servers with zero external
//! network access and zero desktop dependencies.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::timeout;
use tuulik_core::{ProviderRegion, SecretString};
use tuulik_mail::{
    AccountConcurrencyLimiter, CN_MAX_HEARTBEAT_SECS, CN_MIN_HEARTBEAT_SECS,
    IdleEngineConfig, IdleInterrupt, IdleWaitOutcome, ImapCredentials,
    ImapSession, MailboxChangeKind, NewMailEvent, ProviderRegistry,
    RFC2177_SAFE_MAX_HEARTBEAT_SECS, SyncCheckpoint,
    recommended_idle_heartbeat_secs, sync_imap_stream_permitted,
};

#[test]
fn per_provider_idle_heartbeat_policy_differentiates_china_and_overseas() {
    for id in [
        "netease_163",
        "netease_126",
        "netease_yeah",
        "netease_qiye",
        "qq",
        "tencent_exmail",
        "aliyun_personal",
        "alimail_qiye",
        "feishu",
        "sina",
        "sohu",
        "mail_139",
    ] {
        let profile = ProviderRegistry::by_id(id).expect("cn profile");
        assert_eq!(profile.region, ProviderRegion::China);
        let secs = recommended_idle_heartbeat_secs(profile);
        assert!(
            (CN_MIN_HEARTBEAT_SECS..=CN_MAX_HEARTBEAT_SECS).contains(&secs),
            "CN provider {id} heartbeat {secs}s must be within 300..=480s"
        );
    }

    for id in ["gmail", "outlook", "icloud", "fastmail", "yahoo", "lark"] {
        let profile = ProviderRegistry::by_id(id).expect("overseas profile");
        assert_eq!(profile.region, ProviderRegion::Overseas);
        let secs = recommended_idle_heartbeat_secs(profile);
        assert!(
            (180..=300).contains(&secs)
                && secs <= RFC2177_SAFE_MAX_HEARTBEAT_SECS,
            "overseas provider {id} heartbeat {secs}s must be within 180..=300s"
        );
    }

    let gmail = ProviderRegistry::by_id("gmail").expect("gmail");
    let custom = IdleEngineConfig::from_profile(gmail)
        .with_heartbeat_interval(Duration::from_millis(50));
    assert_eq!(custom.heartbeat_interval, Duration::from_millis(50));
}

#[tokio::test]
async fn imap_idle_handles_exists_expunge_recent_push_and_produces_new_mail_event()
 {
    let (push_tx, mut push_rx) = mpsc::channel::<String>(8);
    let commands_seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let cmds_srv = commands_seen.clone();

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    tokio::spawn(async move {
        if let Ok((stream, _)) = listener.accept().await {
            let mut reader = BufReader::new(stream);
            let _ = reader
                .get_mut()
                .write_all(b"* OK Mock IDLE Ready\r\n")
                .await;
            let mut line = String::new();
            let mut msg_pushed = false;
            loop {
                line.clear();
                let Ok(n) = reader.read_line(&mut line).await else {
                    break;
                };
                if n == 0 {
                    break;
                }
                let trimmed = line.trim().to_owned();
                let mut parts = trimmed.splitn(2, ' ');
                let tag = parts.next().unwrap_or("T0").to_owned();
                let cmd = parts.next().unwrap_or("").to_owned();
                let upper = cmd.to_ascii_uppercase();
                cmds_srv.lock().expect("lock").push(upper.clone());

                if upper == "CAPABILITY" {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!(
                                "* CAPABILITY IMAP4rev1 IDLE\r\n\
                                 {tag} OK CAPABILITY completed\r\n"
                            )
                            .as_bytes(),
                        )
                        .await;
                } else if upper.starts_with("LOGIN ") {
                    let _ = reader
                        .get_mut()
                        .write_all(format!("{tag} OK LOGIN ok\r\n").as_bytes())
                        .await;
                } else if upper.starts_with("SELECT ") {
                    let exists = usize::from(msg_pushed);
                    let uid_next = if msg_pushed { 102 } else { 101 };
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!(
                                "* {exists} EXISTS\r\n\
                                 * OK [UIDVALIDITY 555] Valid\r\n\
                                 * OK [UIDNEXT {uid_next}] Next\r\n\
                                 {tag} OK SELECT completed\r\n"
                            )
                            .as_bytes(),
                        )
                        .await;
                } else if upper == "IDLE" {
                    let _ = reader.get_mut().write_all(b"+ idling\r\n").await;
                    // Wait for test driver to push an unsolicited update, then
                    // wait for client `DONE`.
                    if let Some(push_line) = push_rx.recv().await {
                        if push_line.contains("EXISTS") {
                            msg_pushed = true;
                        }
                        let _ = reader
                            .get_mut()
                            .write_all(format!("{push_line}\r\n").as_bytes())
                            .await;
                    }
                    let mut done_line = String::new();
                    if reader.read_line(&mut done_line).await.unwrap_or(0) > 0 {
                        cmds_srv
                            .lock()
                            .expect("lock")
                            .push(done_line.trim().to_ascii_uppercase());
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!("{tag} OK IDLE terminated\r\n")
                                    .as_bytes(),
                            )
                            .await;
                    }
                } else if upper.starts_with("FETCH ") && upper.contains("(UID)")
                {
                    let resp = if msg_pushed {
                        format!("* 1 FETCH (UID 101)\r\n{tag} OK FETCH ok\r\n")
                    } else {
                        format!("{tag} OK FETCH ok\r\n")
                    };
                    let _ = reader.get_mut().write_all(resp.as_bytes()).await;
                } else if upper.starts_with("UID SEARCH ") {
                    let search = if msg_pushed {
                        "* SEARCH 101\r\n"
                    } else {
                        "* SEARCH\r\n"
                    };
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!("{search}{tag} OK UID SEARCH ok\r\n")
                                .as_bytes(),
                        )
                        .await;
                } else if upper.starts_with("UID FETCH ") {
                    let raw = b"From: Alert Bot <bot@tuulik.dev>\r\n\
                                To: user@163.com\r\n\
                                Subject: New Push Arrival\r\n\
                                Message-ID: <push-101@tuulik.dev>\r\n\
                                Date: Thu, 03 Dec 2026 10:00:00 +0000\r\n\
                                Content-Type: text/plain; charset=utf-8\r\n\r\n\
                                Arrived over RFC 2177 IDLE!";
                    let head = format!(
                        "* 1 FETCH (UID 101 FLAGS () BODY[] {{{}}}\r\n",
                        raw.len()
                    );
                    let _ = reader.get_mut().write_all(head.as_bytes()).await;
                    let _ = reader.get_mut().write_all(raw).await;
                    let _ = reader.get_mut().write_all(b")\r\n").await;
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!("{tag} OK UID FETCH completed\r\n")
                                .as_bytes(),
                        )
                        .await;
                } else if upper == "LOGOUT" {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!("* BYE\r\n{tag} OK LOGOUT\r\n").as_bytes(),
                        )
                        .await;
                    break;
                }
            }
        }
    });

    let profile = ProviderRegistry::by_id("gmail").expect("gmail");
    let stream = TcpStream::connect(addr).await.expect("connect");
    let mut session =
        ImapSession::from_stream_with_timeout(stream, Duration::from_secs(2))
            .await
            .expect("greeting");
    session.capability().await.expect("cap");
    assert!(session.supports_idle());
    session
        .authenticate(&ImapCredentials::Password {
            username: "user@gmail.com".to_owned(),
            password: SecretString::new("pass"),
        })
        .await
        .expect("login");
    session.select_folder("INBOX", false).await.expect("select");

    let cfg = IdleEngineConfig::from_profile(profile)
        .with_heartbeat_interval(Duration::from_secs(10))
        .with_io_timeout(Duration::from_secs(2));
    let (_int_tx, mut int_rx) = mpsc::channel::<IdleInterrupt>(4);

    // 1. EXISTS push -> DONE -> incremental sync -> NewMailEvent.
    push_tx
        .send("* 1 EXISTS".to_owned())
        .await
        .expect("push exists");
    let outcome = session
        .idle_once(&cfg, &mut int_rx)
        .await
        .expect("idle exists");
    assert_eq!(
        outcome,
        IdleWaitOutcome::MailboxChanged(vec![MailboxChangeKind::Exists(1)])
    );

    let batch = session
        .sync_folder(
            profile,
            &SyncCheckpoint {
                folder: "INBOX".to_owned(),
                uid_validity: Some(555),
                highest_modseq: None,
                last_seen_uid: 100,
                initial_sync_completed: true,
                ..SyncCheckpoint::default()
            },
            None,
        )
        .await
        .expect("sync after push");
    assert_eq!(batch.messages.len(), 1);
    let event = NewMailEvent::from_sync_batch("acc-1", &batch, 1_700_000_000);
    assert_eq!(event.account_id, "acc-1");
    assert_eq!(event.folder, "INBOX");
    assert_eq!(event.new_count, 1);
    assert_eq!(event.messages[0].remote_uid, 101);
    assert_eq!(event.messages[0].subject, "New Push Arrival");

    // 2. EXPUNGE push.
    push_tx
        .send("* 1 EXPUNGE".to_owned())
        .await
        .expect("push expunge");
    let expunge = session
        .idle_once(&cfg, &mut int_rx)
        .await
        .expect("idle expunge");
    assert_eq!(
        expunge,
        IdleWaitOutcome::MailboxChanged(vec![MailboxChangeKind::Expunge(1)])
    );

    // 3. RECENT push.
    push_tx
        .send("* 2 RECENT".to_owned())
        .await
        .expect("push recent");
    let recent = session
        .idle_once(&cfg, &mut int_rx)
        .await
        .expect("idle recent");
    assert_eq!(
        recent,
        IdleWaitOutcome::MailboxChanged(vec![MailboxChangeKind::Recent(2)])
    );

    session.logout().await.expect("logout");
    let cmds = commands_seen.lock().expect("lock").clone();
    assert!(cmds.iter().any(|c| c == "IDLE"));
    assert!(cmds.iter().any(|c| c == "DONE"));
}

#[tokio::test]
async fn imap_idle_heartbeat_renews_via_done_noop_and_reenters_idle() {
    let trace = Arc::new(Mutex::new(Vec::<String>::new()));
    let trace_srv = trace.clone();

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    tokio::spawn(async move {
        if let Ok((stream, _)) = listener.accept().await {
            let mut reader = BufReader::new(stream);
            let _ = reader.get_mut().write_all(b"* OK Ready\r\n").await;
            let mut line = String::new();
            while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                let trimmed = line.trim().to_owned();
                line.clear();
                let mut parts = trimmed.splitn(2, ' ');
                let tag = parts.next().unwrap_or("T0").to_owned();
                let cmd = parts.next().unwrap_or("").to_owned();
                let upper = cmd.to_ascii_uppercase();
                trace_srv.lock().expect("lock").push(upper.clone());

                if upper == "CAPABILITY" {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!(
                                "* CAPABILITY IMAP4rev1 IDLE\r\n{tag} OK CAP\r\n"
                            )
                            .as_bytes(),
                        )
                        .await;
                } else if upper == "IDLE" {
                    let _ = reader.get_mut().write_all(b"+ idling\r\n").await;
                    let mut done = String::new();
                    if reader.read_line(&mut done).await.unwrap_or(0) > 0 {
                        trace_srv
                            .lock()
                            .expect("lock")
                            .push(done.trim().to_ascii_uppercase());
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!("{tag} OK IDLE done\r\n").as_bytes(),
                            )
                            .await;
                    }
                } else if upper == "NOOP" {
                    let _ = reader
                        .get_mut()
                        .write_all(format!("{tag} OK NOOP ok\r\n").as_bytes())
                        .await;
                } else if upper == "LOGOUT" {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!("* BYE\r\n{tag} OK LOGOUT\r\n").as_bytes(),
                        )
                        .await;
                    break;
                } else {
                    let _ = reader
                        .get_mut()
                        .write_all(format!("{tag} OK\r\n").as_bytes())
                        .await;
                }
            }
        }
    });

    let profile = ProviderRegistry::by_id("netease_163").expect("163");
    let stream = TcpStream::connect(addr).await.expect("connect");
    let mut session =
        ImapSession::from_stream_with_timeout(stream, Duration::from_secs(2))
            .await
            .expect("greeting");
    session.capability().await.expect("cap");
    session.select_folder("INBOX", false).await.expect("select");

    let cfg = IdleEngineConfig::from_profile(profile)
        .with_heartbeat_interval(Duration::from_millis(45))
        .with_io_timeout(Duration::from_secs(2));
    let (int_tx, mut int_rx) = mpsc::channel::<IdleInterrupt>(4);

    // Cycle 1: heartbeat fires -> DONE -> NOOP -> HeartbeatRenewed.
    let first = session.idle_once(&cfg, &mut int_rx).await.expect("cycle 1");
    assert_eq!(first, IdleWaitOutcome::HeartbeatRenewed);

    // Cycle 2: re-enters IDLE cleanly and responds promptly to ManualSync
    // interrupt.
    let int_tx_bg = int_tx.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(15)).await;
        let _ = int_tx_bg.send(IdleInterrupt::ManualSync).await;
    });
    let second = session.idle_once(&cfg, &mut int_rx).await.expect("cycle 2");
    assert_eq!(
        second,
        IdleWaitOutcome::Interrupted(IdleInterrupt::ManualSync)
    );

    session.logout().await.expect("logout");

    let ops = trace.lock().expect("lock").clone();
    let idle_seq: Vec<&str> = ops
        .iter()
        .map(String::as_str)
        .filter(|c| matches!(*c, "IDLE" | "DONE" | "NOOP"))
        .collect();
    assert_eq!(idle_seq, vec!["IDLE", "DONE", "NOOP", "IDLE", "DONE"]);
}

#[tokio::test]
async fn imap_idle_detects_missing_capability_and_server_bye() {
    // 1. Missing IDLE capability -> IdleUnsupported.
    let listener1 = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr1 = listener1.local_addr().expect("addr");
    tokio::spawn(async move {
        if let Ok((stream, _)) = listener1.accept().await {
            let mut reader = BufReader::new(stream);
            let _ = reader.get_mut().write_all(b"* OK No-IDLE IMAP\r\n").await;
            let mut line = String::new();
            while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                let tag =
                    line.split_whitespace().next().unwrap_or("T0").to_owned();
                let upper = line.to_ascii_uppercase();
                line.clear();
                if upper.contains("CAPABILITY") {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!("* CAPABILITY IMAP4rev1\r\n{tag} OK\r\n")
                                .as_bytes(),
                        )
                        .await;
                } else {
                    let _ = reader
                        .get_mut()
                        .write_all(format!("{tag} OK\r\n").as_bytes())
                        .await;
                }
            }
        }
    });

    let profile = ProviderRegistry::by_id("gmail").expect("gmail");
    let cfg = IdleEngineConfig::from_profile(profile)
        .with_heartbeat_interval(Duration::from_secs(5));
    let (_tx1, mut rx1) = mpsc::channel(2);
    let mut sess1 =
        ImapSession::from_stream(TcpStream::connect(addr1).await.expect("c1"))
            .await
            .expect("g1");
    sess1.capability().await.expect("cap1");
    assert!(!sess1.supports_idle());
    assert_eq!(
        sess1.idle_once(&cfg, &mut rx1).await.expect("unsupported"),
        IdleWaitOutcome::IdleUnsupported
    );

    // 2. Server主动 * BYE during IDLE -> ServerBye.
    let listener2 = TcpListener::bind("127.0.0.1:0").await.expect("bind2");
    let addr2 = listener2.local_addr().expect("addr2");
    tokio::spawn(async move {
        if let Ok((stream, _)) = listener2.accept().await {
            let mut reader = BufReader::new(stream);
            let _ = reader.get_mut().write_all(b"* OK Ready\r\n").await;
            let mut line = String::new();
            while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                let tag =
                    line.split_whitespace().next().unwrap_or("T0").to_owned();
                let upper = line.to_ascii_uppercase();
                line.clear();
                if upper.contains("CAPABILITY") {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!(
                                "* CAPABILITY IMAP4rev1 IDLE\r\n{tag} OK\r\n"
                            )
                            .as_bytes(),
                        )
                        .await;
                } else if upper.contains("IDLE") {
                    let _ = reader.get_mut().write_all(b"+ idling\r\n").await;
                    tokio::time::sleep(Duration::from_millis(15)).await;
                    let _ = reader
                        .get_mut()
                        .write_all(b"* BYE Server maintenance restart\r\n")
                        .await;
                    break;
                }
            }
        }
    });

    let (_tx2, mut rx2) = mpsc::channel(2);
    let mut sess2 =
        ImapSession::from_stream(TcpStream::connect(addr2).await.expect("c2"))
            .await
            .expect("g2");
    sess2.capability().await.expect("cap2");
    let bye = sess2.idle_once(&cfg, &mut rx2).await.expect("bye");
    assert_eq!(
        bye,
        IdleWaitOutcome::ServerBye("Server maintenance restart".to_owned())
    );
}

#[tokio::test]
async fn qq_concurrency_cap_coordinates_idle_and_concurrent_syncs_without_deadlock()
 {
    let active_conns = Arc::new(AtomicUsize::new(0));
    let peak_conns = Arc::new(AtomicUsize::new(0));
    let active_srv = active_conns.clone();
    let peak_srv = peak_conns.clone();

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind qq");
    let addr = listener.local_addr().expect("addr");

    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let active = active_srv.clone();
            let peak = peak_srv.clone();
            tokio::spawn(async move {
                let current = active.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(current, Ordering::SeqCst);

                let mut reader = BufReader::new(stream);
                let _ = reader.get_mut().write_all(b"* OK QQ IMAP\r\n").await;
                let mut line = String::new();
                while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                    let trimmed = line.trim().to_owned();
                    line.clear();
                    let mut parts = trimmed.splitn(2, ' ');
                    let tag = parts.next().unwrap_or("T0").to_owned();
                    let cmd = parts.next().unwrap_or("").to_owned();
                    let upper = cmd.to_ascii_uppercase();

                    if upper == "CAPABILITY" {
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!(
                                    "* CAPABILITY IMAP4rev1 IDLE\r\n{tag} OK\r\n"
                                )
                                .as_bytes(),
                            )
                            .await;
                    } else if upper.starts_with("SELECT ") {
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!(
                                    "* 0 EXISTS\r\n\
                                     * OK [UIDVALIDITY 99] Valid\r\n\
                                     * OK [UIDNEXT 1] Next\r\n\
                                     {tag} OK SELECT\r\n"
                                )
                                .as_bytes(),
                            )
                            .await;
                    } else if upper == "IDLE" {
                        let _ =
                            reader.get_mut().write_all(b"+ idling\r\n").await;
                        let mut done = String::new();
                        if reader.read_line(&mut done).await.unwrap_or(0) > 0 {
                            let _ = reader
                                .get_mut()
                                .write_all(
                                    format!("{tag} OK IDLE\r\n").as_bytes(),
                                )
                                .await;
                        }
                    } else if upper == "LOGOUT" {
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!("* BYE\r\n{tag} OK LOGOUT\r\n")
                                    .as_bytes(),
                            )
                            .await;
                        break;
                    } else {
                        let _ = reader
                            .get_mut()
                            .write_all(format!("{tag} OK\r\n").as_bytes())
                            .await;
                    }
                }
                active.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });

    let qq = ProviderRegistry::by_id("qq").expect("qq");
    assert_eq!(qq.max_concurrent_conns, 2);
    let limiter = Arc::new(AccountConcurrencyLimiter::new());
    let creds = ImapCredentials::Password {
        username: "123456@qq.com".to_owned(),
        password: SecretString::new("qq-auth-code"),
    };

    // Hold 1 permit for the long-lived INBOX IDLE connection.
    let idle_permit = limiter
        .acquire("acc-qq", qq.max_concurrent_conns)
        .await
        .expect("idle permit");
    let mut idle_session =
        ImapSession::from_stream(TcpStream::connect(addr).await.expect("c"))
            .await
            .expect("g");
    idle_session.capability().await.expect("cap");
    idle_session.authenticate(&creds).await.expect("auth");
    idle_session
        .select_folder("INBOX", false)
        .await
        .expect("sel");

    let (int_tx, mut int_rx) = mpsc::channel(2);
    let cfg = IdleEngineConfig::from_profile(qq)
        .with_heartbeat_interval(Duration::from_secs(5));
    let idle_task = tokio::spawn(async move {
        let res = idle_session.idle_once(&cfg, &mut int_rx).await;
        let _ = idle_session.logout().await;
        drop(idle_permit);
        res
    });

    // Launch 4 concurrent manual syncs against QQ while IDLE holds 1 permit.
    // Permit is acquired BEFORE opening the socket, so server peak active
    // connections must strictly stay <= 2 with zero deadlocks!
    let mut sync_tasks = Vec::new();
    for _ in 0..4 {
        let lim = limiter.clone();
        let c = creds.clone();
        sync_tasks.push(tokio::spawn(async move {
            let _permit = lim
                .acquire("acc-qq", qq.max_concurrent_conns)
                .await
                .expect("sync permit");
            let stream = TcpStream::connect(addr).await.expect("sync tcp");
            sync_imap_stream_permitted(
                stream,
                qq,
                &c,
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
        }));
    }

    for task in sync_tasks {
        timeout(Duration::from_secs(3), task)
            .await
            .expect("sync must not deadlock")
            .expect("join")
            .expect("sync ok");
    }

    int_tx.send(IdleInterrupt::Shutdown).await.expect("stop");
    let idle_res = timeout(Duration::from_secs(2), idle_task)
        .await
        .expect("idle stops")
        .expect("join")
        .expect("idle ok");
    assert_eq!(
        idle_res,
        IdleWaitOutcome::Interrupted(IdleInterrupt::Shutdown)
    );

    assert!(
        peak_conns.load(Ordering::SeqCst) <= 2,
        "QQ server peak active connections exceeded 2: {}",
        peak_conns.load(Ordering::SeqCst)
    );
    assert_eq!(limiter.max_permits("acc-qq").await, Some(2));
    assert_eq!(limiter.available_permits("acc-qq").await, Some(2));
    assert_eq!(limiter.active_permits("acc-qq").await, 0);
}

#[tokio::test]
async fn imap_idle_manual_sync_interrupt_rejects_partial_buffered_line() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let (partial_sent_tx, partial_sent_rx) = tokio::sync::oneshot::channel();
    let (test_done_tx, test_done_rx) = tokio::sync::oneshot::channel::<()>();

    tokio::spawn(async move {
        let mut partial_sent_tx = Some(partial_sent_tx);
        let mut test_done_rx = Some(test_done_rx);
        if let Ok((stream, _)) = listener.accept().await {
            let mut reader = BufReader::new(stream);
            let _ = reader.get_mut().write_all(b"* OK Ready\r\n").await;
            let mut line = String::new();
            while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                let tag =
                    line.split_whitespace().next().unwrap_or("T0").to_owned();
                let upper = line.to_ascii_uppercase();
                line.clear();
                if upper.contains("CAPABILITY") {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!(
                                "* CAPABILITY IMAP4rev1 IDLE\r\n{tag} OK\r\n"
                            )
                            .as_bytes(),
                        )
                        .await;
                } else if upper.contains("IDLE") {
                    // Send continuation, then a partial (no `\n`) line so
                    // client's buffer becomes non-empty before interrupt.
                    let _ = reader.get_mut().write_all(b"+ idling\r\n").await;
                    let _ = reader.get_mut().write_all(b"* 5 EXI").await;
                    let _ = reader.get_mut().flush().await;
                    if let Some(tx) = partial_sent_tx.take() {
                        let _ = tx.send(());
                    }
                    if let Some(rx) = test_done_rx.take() {
                        let _ = rx.await;
                    }
                    break;
                } else {
                    let _ = reader
                        .get_mut()
                        .write_all(format!("{tag} OK\r\n").as_bytes())
                        .await;
                }
            }
        }
    });

    let profile = ProviderRegistry::by_id("gmail").expect("gmail");
    let cfg = IdleEngineConfig::from_profile(profile)
        .with_heartbeat_interval(Duration::from_secs(5))
        .with_io_timeout(Duration::from_secs(2));
    let mut session = ImapSession::from_stream_with_timeout(
        TcpStream::connect(addr).await.expect("connect"),
        Duration::from_secs(2),
    )
    .await
    .expect("greeting");
    session.capability().await.expect("cap");

    let (tx, mut rx) = mpsc::channel(2);
    tokio::spawn(async move {
        let _ = partial_sent_rx.await;
        tokio::time::sleep(Duration::from_millis(40)).await;
        let _ = tx.send(IdleInterrupt::ManualSync).await;
    });

    let err = session
        .idle_once(&cfg, &mut rx)
        .await
        .expect_err("partial buffered line on ManualSync must fail closed");
    drop(test_done_tx);
    assert!(
        matches!(err, tuulik_mail::MailError::Transport(_)),
        "expected Transport error, got {err:?}"
    );
}

#[tokio::test]
async fn imap_idle_manual_sync_interrupt_preserves_server_bye() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let (idling_tx, idling_rx) = tokio::sync::oneshot::channel();

    tokio::spawn(async move {
        let mut idling_tx = Some(idling_tx);
        if let Ok((stream, _)) = listener.accept().await {
            let mut reader = BufReader::new(stream);
            let _ = reader.get_mut().write_all(b"* OK Ready\r\n").await;
            let mut line = String::new();
            while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                let tag =
                    line.split_whitespace().next().unwrap_or("T0").to_owned();
                let upper = line.to_ascii_uppercase();
                line.clear();
                if upper.contains("CAPABILITY") {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!(
                                "* CAPABILITY IMAP4rev1 IDLE\r\n{tag} OK\r\n"
                            )
                            .as_bytes(),
                        )
                        .await;
                } else if upper.contains("IDLE") {
                    let _ = reader.get_mut().write_all(b"+ idling\r\n").await;
                    let _ = reader.get_mut().flush().await;
                    if let Some(tx) = idling_tx.take() {
                        let _ = tx.send(());
                    }
                    let mut done = String::new();
                    let _ = reader.read_line(&mut done).await;
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!(
                                "* BYE server closing before DONE\r\n{tag} OK IDLE\r\n"
                            )
                            .as_bytes(),
                        )
                        .await;
                    break;
                } else {
                    let _ = reader
                        .get_mut()
                        .write_all(format!("{tag} OK\r\n").as_bytes())
                        .await;
                }
            }
        }
    });

    let profile = ProviderRegistry::by_id("gmail").expect("gmail");
    let cfg = IdleEngineConfig::from_profile(profile)
        .with_heartbeat_interval(Duration::from_secs(5))
        .with_io_timeout(Duration::from_secs(2));
    let mut session = ImapSession::from_stream_with_timeout(
        TcpStream::connect(addr).await.expect("connect"),
        Duration::from_secs(2),
    )
    .await
    .expect("greeting");
    session.capability().await.expect("cap");

    let (tx, mut rx) = mpsc::channel(2);
    tokio::spawn(async move {
        let _ = idling_rx.await;
        tokio::time::sleep(Duration::from_millis(25)).await;
        let _ = tx.send(IdleInterrupt::ManualSync).await;
    });

    let outcome = session
        .idle_once(&cfg, &mut rx)
        .await
        .expect("idle_once should surface ServerBye");
    assert!(
        matches!(
            outcome,
            IdleWaitOutcome::ServerBye(ref reason)
                if reason.contains("server closing before DONE")
        ),
        "expected ServerBye, got {outcome:?}"
    );
}

#[tokio::test]
async fn imap_idle_phase1_continuation_interruptible_by_shutdown() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    tokio::spawn(async move {
        if let Ok((stream, _)) = listener.accept().await {
            let mut reader = BufReader::new(stream);
            let _ = reader.get_mut().write_all(b"* OK Ready\r\n").await;
            let mut line = String::new();
            while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                let tag =
                    line.split_whitespace().next().unwrap_or("T0").to_owned();
                let upper = line.to_ascii_uppercase();
                line.clear();
                if upper.contains("CAPABILITY") {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!(
                                "* CAPABILITY IMAP4rev1 IDLE\r\n{tag} OK\r\n"
                            )
                            .as_bytes(),
                        )
                        .await;
                } else if upper.contains("IDLE") {
                    // Deliberately stall and never send `+ idling`.
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    break;
                } else {
                    let _ = reader
                        .get_mut()
                        .write_all(format!("{tag} OK\r\n").as_bytes())
                        .await;
                }
            }
        }
    });

    let profile = ProviderRegistry::by_id("gmail").expect("gmail");
    let cfg = IdleEngineConfig::from_profile(profile)
        .with_heartbeat_interval(Duration::from_secs(10))
        .with_io_timeout(Duration::from_secs(5));
    let mut session = ImapSession::from_stream_with_timeout(
        TcpStream::connect(addr).await.expect("connect"),
        Duration::from_secs(5),
    )
    .await
    .expect("greeting");
    session.capability().await.expect("cap");

    let (tx, mut rx) = mpsc::channel(2);
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(30)).await;
        let _ = tx.send(IdleInterrupt::Shutdown).await;
    });

    let outcome =
        timeout(Duration::from_millis(500), session.idle_once(&cfg, &mut rx))
            .await
            .expect("Shutdown must interrupt Phase 1 continuation immediately")
            .expect("interrupted ok");
    assert_eq!(
        outcome,
        IdleWaitOutcome::Interrupted(IdleInterrupt::Shutdown)
    );
}

/// [TC-029] Gmail on-demand historical Sent backfill sends `UID SEARCH X-GM-THRID <id>`.
#[tokio::test]
async fn tc_029_gmail_thread_sent_search_command() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let cmds = Arc::new(Mutex::new(Vec::<String>::new()));
    let cmds_srv = Arc::clone(&cmds);
    tokio::spawn(async move {
        if let Ok((stream, _)) = listener.accept().await {
            let mut reader = BufReader::new(stream);
            let _ = reader.get_mut().write_all(b"* OK Gmail mock\r\n").await;
            let mut line = String::new();
            while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                let trimmed = line.trim().to_owned();
                let tag = trimmed
                    .split_whitespace()
                    .next()
                    .unwrap_or("T0")
                    .to_owned();
                cmds_srv.lock().expect("lock").push(trimmed.clone());
                line.clear();
                if trimmed
                    .to_ascii_uppercase()
                    .contains("UID SEARCH X-GM-THRID 999")
                {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!("* SEARCH 42 55\r\n{tag} OK\r\n")
                                .as_bytes(),
                        )
                        .await;
                } else {
                    let _ = reader
                        .get_mut()
                        .write_all(format!("{tag} OK\r\n").as_bytes())
                        .await;
                }
            }
        }
    });

    let mut session = ImapSession::from_stream_with_timeout(
        TcpStream::connect(addr).await.expect("connect"),
        Duration::from_secs(2),
    )
    .await
    .expect("session");
    let uids = session
        .search_uids_by_gmail_thread(999)
        .await
        .expect("search result")
        .expect("some uids");
    assert_eq!(uids, vec![42, 55]);
    assert!(
        cmds.lock().expect("lock").iter().any(|c| c
            .to_ascii_uppercase()
            .contains("UID SEARCH X-GM-THRID 999"))
    );
}

/// [TC-030] Non-Gmail on-demand historical Sent backfill searches `References` / `In-Reply-To`.
#[tokio::test]
async fn tc_030_non_gmail_header_refs_sent_search_command() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let cmds = Arc::new(Mutex::new(Vec::<String>::new()));
    let cmds_srv = Arc::clone(&cmds);
    tokio::spawn(async move {
        if let Ok((stream, _)) = listener.accept().await {
            let mut reader = BufReader::new(stream);
            let _ = reader.get_mut().write_all(b"* OK Generic mock\r\n").await;
            let mut line = String::new();
            while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                let trimmed = line.trim().to_owned();
                let tag = trimmed
                    .split_whitespace()
                    .next()
                    .unwrap_or("T0")
                    .to_owned();
                let upper = trimmed.to_ascii_uppercase();
                cmds_srv.lock().expect("lock").push(trimmed.clone());
                line.clear();
                if upper.contains("HEADER REFERENCES") {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!("* SEARCH 12\r\n{tag} OK\r\n").as_bytes(),
                        )
                        .await;
                } else if upper.contains("HEADER IN-REPLY-TO") {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!("* SEARCH 12 19\r\n{tag} OK\r\n")
                                .as_bytes(),
                        )
                        .await;
                } else {
                    let _ = reader
                        .get_mut()
                        .write_all(format!("{tag} OK\r\n").as_bytes())
                        .await;
                }
            }
        }
    });

    let mut session = ImapSession::from_stream_with_timeout(
        TcpStream::connect(addr).await.expect("connect"),
        Duration::from_secs(2),
    )
    .await
    .expect("session");
    let uids = session
        .search_uids_by_header_refs(&["<old-root@example.com>".to_owned()])
        .await
        .expect("search result")
        .expect("some uids");
    assert_eq!(uids, vec![12, 19]);
}
