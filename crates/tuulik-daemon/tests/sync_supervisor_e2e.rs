//! Deterministic end-to-end integration tests for [`SyncSupervisor`] over
//! local loopback Mock IMAP servers.
//!
//! Verifies:
//! 1. `IDLE` `EXISTS` push -> immediate incremental sync -> `DaemonEventBus`
//!    broadcast + `SQLite` `mail_events` persistence.
//! 2. Heartbeat expiry -> `DONE` -> `NOOP` -> re-enters `IDLE`.
//! 3. Server `* BYE` disconnect -> jittered exponential backoff -> reconnect &
//!    resume `IDLE`.
//! 4. OS Sleep/Wake & Network recovery -> interrupts waiting and catches up
//!    missed messages well within `<= 10s` (sub-second in test).
//! 5. `AuthExpired` -> immediately trips circuit breaker (stops retrying),
//!    persists `SyncStatus::AuthExpired`, and broadcasts `DaemonEvent::AuthExpired`
//!    while sibling healthy accounts remain isolated and active.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use tokio::time::timeout;
use tuulik_core::{
    AuthMode, BatchedApprovalPolicy, CREDENTIALS_FILE_NAME,
    CreateAccountRequest, LazyCredentialStore, PlatformAdapters,
    ServiceRuntimeInfo, Storage, SyncStatus, TuulikService,
};
use tuulik_daemon::platform::keystore::{FileRootKeyStore, ROOT_KEY_FILE_NAME};
use tuulik_daemon::{
    AlwaysReachableProbe, AsyncImapStream, BackoffPolicy, BoxImapStreamFuture,
    DaemonEvent, IdleFsmState, ImapStreamConnector, LiveImapSyncExecutor,
    NetworkProbe, SupervisorConfig, SupervisorSignal, SyncSupervisor,
};
use tuulik_mail::ProviderRegistry;

#[derive(Debug)]
struct LoopbackConnector {
    addr: SocketAddr,
}

impl ImapStreamConnector for LoopbackConnector {
    fn connect<'a>(
        &'a self,
        _host: &'a str,
        _port: u16,
    ) -> BoxImapStreamFuture<'a> {
        let addr = self.addr;
        Box::pin(async move {
            let tcp = TcpStream::connect(addr).await?;
            let boxed: Box<dyn AsyncImapStream> = Box::new(tcp);
            Ok(boxed)
        })
    }
}

#[derive(Debug)]
struct ToggleNetworkProbe {
    reachable: AtomicBool,
}

impl ToggleNetworkProbe {
    const fn new(reachable: bool) -> Self {
        Self {
            reachable: AtomicBool::new(reachable),
        }
    }

    fn set(&self, reachable: bool) {
        self.reachable.store(reachable, Ordering::SeqCst);
    }
}

impl NetworkProbe for ToggleNetworkProbe {
    fn is_reachable(&self) -> bool {
        self.reachable.load(Ordering::SeqCst)
    }
}

#[derive(Clone)]
struct MockMail {
    uid: u32,
    subject: String,
    body: String,
}

struct MockServerState {
    messages: Vec<MockMail>,
    reject_login_user: Option<String>,
    noop_count: AtomicUsize,
    login_attempts_by_user: Mutex<std::collections::HashMap<String, usize>>,
}

#[derive(Clone, Debug)]
enum ServerPush {
    Exists,
    Bye,
}

async fn spawn_controllable_imap(
    state: Arc<Mutex<MockServerState>>,
    push_tx: broadcast::Sender<ServerPush>,
) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let st = state.clone();
            let mut push_rx = push_tx.subscribe();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stream);
                let _ =
                    reader.get_mut().write_all(b"* OK Mock Ready\r\n").await;
                let mut line = String::new();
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

                    if upper == "CAPABILITY" {
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!(
                                    "* CAPABILITY IMAP4rev1 IDLE\r\n\
                                     {tag} OK CAPABILITY\r\n"
                                )
                                .as_bytes(),
                            )
                            .await;
                    } else if upper.starts_with("LOGIN ") {
                        let user = cmd
                            .split_whitespace()
                            .nth(1)
                            .unwrap_or("")
                            .trim_matches('"')
                            .to_owned();
                        let reject = {
                            let guard = st.lock().expect("lock");
                            *guard
                                .login_attempts_by_user
                                .lock()
                                .expect("lock")
                                .entry(user.clone())
                                .or_insert(0) += 1;
                            guard.reject_login_user.as_deref()
                                == Some(user.as_str())
                        };
                        if reject {
                            let _ = reader
                                .get_mut()
                                .write_all(
                                    format!(
                                        "{tag} NO [AUTHENTICATIONFAILED] Bad credentials\r\n"
                                    )
                                    .as_bytes(),
                                )
                                .await;
                        } else {
                            let _ = reader
                                .get_mut()
                                .write_all(
                                    format!("{tag} OK LOGIN ok\r\n").as_bytes(),
                                )
                                .await;
                        }
                    } else if upper.starts_with("SELECT ") {
                        let (exists, uid_next) = {
                            let guard = st.lock().expect("lock");
                            let max_uid = guard
                                .messages
                                .iter()
                                .map(|m| m.uid)
                                .max()
                                .unwrap_or(0);
                            (guard.messages.len(), max_uid + 1)
                        };
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!(
                                    "* {exists} EXISTS\r\n\
                                     * OK [UIDVALIDITY 700] Valid\r\n\
                                     * OK [UIDNEXT {uid_next}] Next\r\n\
                                     {tag} OK SELECT ok\r\n"
                                )
                                .as_bytes(),
                            )
                            .await;
                    } else if upper.starts_with("UID SEARCH ") {
                        let start: u32 = upper
                            .split("UID ")
                            .last()
                            .and_then(|s| s.split(':').next())
                            .and_then(|n| n.parse().ok())
                            .unwrap_or(1);
                        let uids: String = {
                            let guard = st.lock().expect("lock");
                            guard
                                .messages
                                .iter()
                                .filter(|m| m.uid >= start)
                                .map(|m| m.uid.to_string())
                                .collect::<Vec<_>>()
                                .join(" ")
                        };
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!(
                                    "* SEARCH {uids}\r\n{tag} OK UID SEARCH\r\n"
                                )
                                .as_bytes(),
                            )
                            .await;
                    } else if upper.starts_with("UID FETCH ") {
                        let seq_set = cmd
                            .strip_prefix("UID FETCH ")
                            .and_then(|s| s.split_whitespace().next())
                            .unwrap_or("");
                        let mut wanted = Vec::new();
                        for part in seq_set.split(',') {
                            if let Some((a, b)) = part.split_once(':') {
                                let s = a.parse::<u32>().unwrap_or(0);
                                let e = b.parse::<u32>().unwrap_or(s);
                                wanted.extend(s..=e);
                            } else if let Ok(single) = part.parse::<u32>() {
                                wanted.push(single);
                            }
                        }
                        let msgs: Vec<MockMail> = {
                            let guard = st.lock().expect("lock");
                            guard
                                .messages
                                .iter()
                                .filter(|m| wanted.contains(&m.uid))
                                .cloned()
                                .collect()
                        };
                        for (idx, m) in msgs.iter().enumerate() {
                            let raw = format!(
                                "From: Sender <sender@example.com>\r\n\
                                 Subject: {}\r\n\
                                 Message-ID: <m-{}@example.com>\r\n\
                                 Content-Type: text/plain; charset=utf-8\r\n\r\n\
                                 {}",
                                m.subject, m.uid, m.body
                            );
                            let head = format!(
                                "* {} FETCH (UID {} FLAGS () BODY[] {{{}}}\r\n",
                                idx + 1,
                                m.uid,
                                raw.len()
                            );
                            let _ = reader
                                .get_mut()
                                .write_all(head.as_bytes())
                                .await;
                            let _ = reader
                                .get_mut()
                                .write_all(raw.as_bytes())
                                .await;
                            let _ = reader.get_mut().write_all(b")\r\n").await;
                        }
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!("{tag} OK UID FETCH\r\n").as_bytes(),
                            )
                            .await;
                    } else if upper == "NOOP" {
                        st.lock()
                            .expect("lock")
                            .noop_count
                            .fetch_add(1, Ordering::SeqCst);
                        let _ = reader
                            .get_mut()
                            .write_all(format!("{tag} OK NOOP\r\n").as_bytes())
                            .await;
                    } else if upper == "IDLE" {
                        let _ =
                            reader.get_mut().write_all(b"+ idling\r\n").await;
                        let mut done_buf = String::new();
                        let should_close = loop {
                            tokio::select! {
                                res = reader.read_line(&mut done_buf) => {
                                    if res.unwrap_or(0) == 0 {
                                        break true;
                                    }
                                    if done_buf.trim().eq_ignore_ascii_case("DONE") {
                                        let _ = reader
                                            .get_mut()
                                            .write_all(
                                                format!("{tag} OK IDLE done\r\n")
                                                    .as_bytes(),
                                            )
                                            .await;
                                        break false;
                                    }
                                    done_buf.clear();
                                }
                                push = push_rx.recv() => {
                                    match push {
                                        Ok(ServerPush::Exists) => {
                                            let count = st.lock().expect("lock").messages.len();
                                            let _ = reader
                                                .get_mut()
                                                .write_all(
                                                    format!("* {count} EXISTS\r\n").as_bytes(),
                                                )
                                                .await;
                                        }
                                        Ok(ServerPush::Bye) => {
                                            let _ = reader
                                                .get_mut()
                                                .write_all(b"* BYE Server disconnect\r\n")
                                                .await;
                                            break true;
                                        }
                                        Err(_) => {}
                                    }
                                }
                            }
                        };
                        if should_close {
                            break;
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
            });
        }
    });

    addr
}

fn build_test_service(dir: &TempDir) -> Arc<TuulikService> {
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("db");
    let key_store =
        Arc::new(FileRootKeyStore::new(dir.path().join(ROOT_KEY_FILE_NAME)));
    let cred_store = Arc::new(LazyCredentialStore::new(
        dir.path().join(CREDENTIALS_FILE_NAME),
        "tuulik:test-user",
        key_store,
    ));
    TuulikService::new(
        storage,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .with_credential_store(cred_store)
    .into_shared()
}

#[tokio::test]
async fn supervisor_handles_idle_push_heartbeat_bye_backoff_sleep_wake_and_auth_expired()
 {
    let dir = TempDir::new().expect("tempdir");
    let service = build_test_service(&dir);

    let (push_tx, _) = broadcast::channel::<ServerPush>(16);
    let srv_state = Arc::new(Mutex::new(MockServerState {
        messages: Vec::new(),
        reject_login_user: Some("expired@example.com".to_owned()),
        noop_count: AtomicUsize::new(0),
        login_attempts_by_user: Mutex::new(std::collections::HashMap::new()),
    }));
    let addr =
        spawn_controllable_imap(srv_state.clone(), push_tx.clone()).await;

    let gmail_dto = ProviderRegistry::detect_provider_dto("healthy@gmail.com")
        .expect("dto");
    let healthy = service
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "healthy@gmail.com".to_owned(),
                display_name: "Healthy".to_owned(),
                provider_id: Some("gmail".to_owned()),
                auth_mode: AuthMode::AppPassword,
                imap_host: Some("127.0.0.1".to_owned()),
                imap_port: Some(addr.port()),
                smtp_host: None,
                smtp_port: None,
                secret: "valid-app-pass".to_owned(),
            },
            &gmail_dto,
        )
        .expect("create healthy");

    let expired_dto =
        ProviderRegistry::detect_provider_dto("expired@example.com")
            .expect("dto");
    let expired = service
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "expired@example.com".to_owned(),
                display_name: "Expired".to_owned(),
                provider_id: Some("custom".to_owned()),
                auth_mode: AuthMode::BasicTls,
                imap_host: Some("127.0.0.1".to_owned()),
                imap_port: Some(addr.port()),
                smtp_host: None,
                smtp_port: None,
                secret: "revoked-pass".to_owned(),
            },
            &expired_dto,
        )
        .expect("create expired");

    let executor = Arc::new(
        LiveImapSyncExecutor::new()
            .with_connector(Arc::new(LoopbackConnector { addr })),
    );
    let probe = Arc::new(ToggleNetworkProbe::new(true));
    let config = SupervisorConfig {
        backoff: BackoffPolicy {
            base: Duration::from_millis(30),
            max: Duration::from_millis(120),
            jitter_pct: 20,
        },
        heartbeat_override: Some(Duration::from_millis(60)),
        wake_check_interval: Duration::from_mins(1),
        io_timeout: Duration::from_secs(2),
        ..SupervisorConfig::default()
    };

    let supervisor =
        SyncSupervisor::start(service.clone(), executor, config, probe.clone());
    let handle = supervisor.handle().clone();
    let mut events = handle.subscribe_events();

    // Wait for `healthy` to reach Idling and `expired` to hit AuthExpired.
    let wait_ready = timeout(Duration::from_secs(3), async {
        loop {
            let snap = handle.snapshot();
            let healthy_idle = snap.accounts.iter().any(|a| {
                a.account_id == healthy.id && a.state == IdleFsmState::Idling
            });
            let expired_broken = snap.accounts.iter().any(|a| {
                a.account_id == expired.id
                    && a.state == IdleFsmState::AuthExpired
            });
            if healthy_idle && expired_broken {
                break;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await;
    assert!(
        wait_ready.is_ok(),
        "accounts did not reach expected initial states"
    );

    // Verify `expired` account persisted `AuthExpired` in SQLite and stopped
    // retrying (only 1 login attempt).
    let persisted_expired = service
        .list_accounts()
        .expect("list")
        .into_iter()
        .find(|a| a.id == expired.id)
        .expect("expired row");
    assert_eq!(persisted_expired.sync_status, SyncStatus::AuthExpired);
    let attempts_before = *srv_state
        .lock()
        .expect("lock")
        .login_attempts_by_user
        .lock()
        .expect("lock")
        .get("expired@example.com")
        .unwrap_or(&0);
    assert_eq!(attempts_before, 1);

    // 1. Heartbeat renewal (`DONE -> NOOP -> IDLE`) fires automatically.
    timeout(Duration::from_secs(2), async {
        while srv_state
            .lock()
            .expect("lock")
            .noop_count
            .load(Ordering::SeqCst)
            == 0
        {
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .expect("heartbeat NOOP must fire");

    // 2. Push `EXISTS` -> triggers incremental sync -> broadcasts MailArrived
    //    AND persists into `mail_events`.
    srv_state.lock().expect("lock").messages.push(MockMail {
        uid: 10,
        subject: "IDLE Push Mail".to_owned(),
        body: "Delivered via IDLE push".to_owned(),
    });
    let _ = push_tx.send(ServerPush::Exists);

    let arrived_1 = timeout(Duration::from_secs(2), async {
        loop {
            if let Ok(DaemonEvent::MailArrived(evt)) = events.recv().await
                && evt.account_id == healthy.id
                && evt.messages.iter().any(|m| m.remote_uid == 10)
            {
                return evt;
            }
        }
    })
    .await
    .expect("must receive MailArrived event for UID 10");
    assert_eq!(arrived_1.new_count, 1);
    assert_eq!(arrived_1.messages[0].subject, "IDLE Push Mail");

    let persisted_events = service
        .list_unconsumed_mail_events(20)
        .expect("mail_events");
    assert!(
        persisted_events
            .iter()
            .any(|e| e.account_id == healthy.id && e.new_count == 1),
        "new mail arrival must be persisted to mail_events"
    );

    // 3. Server `* BYE` -> triggers exponential backoff reconnect and resumes
    //    `Idling`, catching up UID 11 that arrived during disconnect.
    srv_state.lock().expect("lock").messages.push(MockMail {
        uid: 11,
        subject: "After BYE Reconnect".to_owned(),
        body: "Caught up after backoff".to_owned(),
    });
    let _ = push_tx.send(ServerPush::Bye);

    let arrived_2 = timeout(Duration::from_secs(3), async {
        loop {
            if let Ok(DaemonEvent::MailArrived(evt)) = events.recv().await
                && evt.account_id == healthy.id
                && evt.messages.iter().any(|m| m.remote_uid == 11)
            {
                return evt;
            }
        }
    })
    .await
    .expect("must reconnect after BYE and catch up UID 11");
    assert_eq!(arrived_2.messages[0].subject, "After BYE Reconnect");

    // 4. OS Sleep + NetworkDown -> Suspended -> new mail arrives while asleep
    //    -> NetworkUp + SystemWake -> reconnects & catches up in << 10s!
    probe.set(false);
    handle.send_signal(SupervisorSignal::SystemSleep);
    timeout(Duration::from_secs(2), async {
        loop {
            let snap = handle.snapshot();
            if snap.accounts.iter().any(|a| {
                a.account_id == healthy.id && a.state == IdleFsmState::Suspended
            }) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("must enter Suspended on sleep");

    srv_state.lock().expect("lock").messages.push(MockMail {
        uid: 12,
        subject: "Missed During Sleep".to_owned(),
        body: "Caught up immediately on wake".to_owned(),
    });

    let wake_started = Instant::now();
    probe.set(true);
    handle.send_signal(SupervisorSignal::NetworkUp);
    handle.send_signal(SupervisorSignal::SystemWake);

    let arrived_3 = timeout(Duration::from_secs(2), async {
        loop {
            if let Ok(DaemonEvent::MailArrived(evt)) = events.recv().await
                && evt.account_id == healthy.id
                && evt.messages.iter().any(|m| m.remote_uid == 12)
            {
                return evt;
            }
        }
    })
    .await
    .expect("must catch up UID 12 promptly after wake");
    assert!(
        wake_started.elapsed() < Duration::from_secs(10),
        "wake catch-up exceeded 10s SLA"
    );
    assert_eq!(arrived_3.messages[0].subject, "Missed During Sleep");

    // Confirm `expired` STILL made ZERO additional login attempts even across
    // wake and network-up signals (circuit breaker holds!).
    let attempts_after = *srv_state
        .lock()
        .expect("lock")
        .login_attempts_by_user
        .lock()
        .expect("lock")
        .get("expired@example.com")
        .unwrap_or(&0);
    assert_eq!(
        attempts_after, 1,
        "AuthExpired account must never retry automatically"
    );

    // Unused helper reference sanity check.
    let _ = AlwaysReachableProbe;

    supervisor.shutdown_and_wait(Duration::from_secs(2)).await;
}
