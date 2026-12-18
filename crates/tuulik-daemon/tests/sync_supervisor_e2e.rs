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

use std::fmt::Write as _;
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
            Ok(tuulik_mail::ConnectedImapStream::plain(boxed))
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
                    } else if upper.starts_with("FETCH ")
                        && upper.contains("(UID)")
                    {
                        let uids: Vec<u32> = st
                            .lock()
                            .expect("lock")
                            .messages
                            .iter()
                            .map(|m| m.uid)
                            .collect();
                        let mut out = String::new();
                        for (idx, uid) in uids.iter().enumerate() {
                            let _ = write!(
                                out,
                                "* {} FETCH (UID {uid})\r\n",
                                idx + 1
                            );
                        }
                        let _ = write!(out, "{tag} OK FETCH\r\n");
                        let _ =
                            reader.get_mut().write_all(out.as_bytes()).await;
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

    supervisor.shutdown_and_wait(Duration::from_secs(2)).await;
}

#[tokio::test]
async fn supervised_manual_sync_and_tray_sync_all_do_not_deadlock_at_max_concurrency_1_and_emit_events()
 {
    use tuulik_core::TriggerSyncResponseDto;
    use tuulik_daemon::{
        IpcDispatcher, IpcRequest, TrayAction, TrayActionDispatcher,
        TrayActionResult,
    };

    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("tuulik.db");
    let storage = Storage::open(&db_path).expect("open db");
    let ks =
        Arc::new(FileRootKeyStore::new(dir.path().join(ROOT_KEY_FILE_NAME)));
    let cred_store = Arc::new(LazyCredentialStore::new(
        dir.path().join(CREDENTIALS_FILE_NAME),
        "tuulik:test:max-conc-1".to_owned(),
        ks,
    ));
    let service = TuulikService::new(
        storage,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .with_credential_store(cred_store)
    .into_shared();

    let active_conns = Arc::new(AtomicUsize::new(0));
    let peak_conns = Arc::new(AtomicUsize::new(0));
    let messages = Arc::new(Mutex::new(vec![MockMail {
        uid: 1,
        subject: "Initial".to_owned(),
        body: "First".to_owned(),
    }]));

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let srv_active = active_conns.clone();
    let srv_peak = peak_conns.clone();
    let srv_msgs = messages.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let cur = srv_active.fetch_add(1, Ordering::SeqCst) + 1;
            srv_peak.fetch_max(cur, Ordering::SeqCst);
            let active = srv_active.clone();
            let msgs = srv_msgs.clone();
            tokio::spawn(async move {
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
                        let snapshot = msgs.lock().expect("lock").clone();
                        let max_uid =
                            snapshot.iter().map(|m| m.uid).max().unwrap_or(0);
                        let resp = format!(
                            "* {} EXISTS\r\n* OK [UIDVALIDITY 1]\r\n* OK [UIDNEXT {}]\r\n{tag} OK\r\n",
                            snapshot.len(),
                            max_uid + 1
                        );
                        let _ =
                            reader.get_mut().write_all(resp.as_bytes()).await;
                    } else if upper.starts_with("FETCH ")
                        && upper.contains("(UID)")
                    {
                        let snapshot = msgs.lock().expect("lock").clone();
                        let mut out = String::new();
                        for (idx, m) in snapshot.iter().enumerate() {
                            let _ = write!(
                                out,
                                "* {} FETCH (UID {})\r\n",
                                idx + 1,
                                m.uid
                            );
                        }
                        let _ = write!(out, "{tag} OK FETCH\r\n");
                        let _ =
                            reader.get_mut().write_all(out.as_bytes()).await;
                    } else if upper.starts_with("UID SEARCH ") {
                        let uids: Vec<String> = msgs
                            .lock()
                            .expect("lock")
                            .iter()
                            .map(|m| m.uid.to_string())
                            .collect();
                        let resp = format!(
                            "* SEARCH {}\r\n{tag} OK\r\n",
                            uids.join(" ")
                        );
                        let _ =
                            reader.get_mut().write_all(resp.as_bytes()).await;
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
                        let snapshot = msgs.lock().expect("lock").clone();
                        for (idx, m) in snapshot.iter().enumerate() {
                            if !wanted.is_empty() && !wanted.contains(&m.uid) {
                                continue;
                            }
                            let raw = format!(
                                "From: sender@example.com\r\nSubject: {}\r\n\r\n{}",
                                m.subject, m.body
                            );
                            let resp = if upper.contains("RFC822.SIZE") {
                                format!(
                                    "* {} FETCH (UID {} FLAGS () RFC822.SIZE {})\r\n",
                                    idx + 1,
                                    m.uid,
                                    raw.len()
                                )
                            } else {
                                format!(
                                    "* {} FETCH (UID {} FLAGS () BODY[] {{{}}}\r\n{raw})\r\n",
                                    idx + 1,
                                    m.uid,
                                    raw.len()
                                )
                            };
                            let _ = reader
                                .get_mut()
                                .write_all(resp.as_bytes())
                                .await;
                        }
                        let _ = reader
                            .get_mut()
                            .write_all(format!("{tag} OK\r\n").as_bytes())
                            .await;
                    } else if upper == "IDLE" {
                        let _ =
                            reader.get_mut().write_all(b"+ idling\r\n").await;
                        let mut done = String::new();
                        if reader.read_line(&mut done).await.unwrap_or(0) == 0 {
                            break;
                        }
                        let _ = reader
                            .get_mut()
                            .write_all(format!("{tag} OK IDLE\r\n").as_bytes())
                            .await;
                    } else if upper == "LOGOUT" {
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!("* BYE\r\n{tag} OK\r\n").as_bytes(),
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

    // Provision an account with strict `max_concurrency == 1`.
    let mut detected =
        ProviderRegistry::detect_provider_dto("strict1@gmail.com")
            .expect("detect");
    detected.max_concurrent_connections = 1;
    let acc = service
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "strict1@gmail.com".to_owned(),
                display_name: "Strict 1".to_owned(),
                provider_id: Some("gmail".to_owned()),
                auth_mode: AuthMode::AppPassword,
                imap_host: Some("127.0.0.1".to_owned()),
                imap_port: Some(addr.port()),
                smtp_host: None,
                smtp_port: None,
                secret: "pass".to_owned(),
            },
            &detected,
        )
        .expect("create account");

    let executor = Arc::new(
        LiveImapSyncExecutor::new()
            .with_connector(Arc::new(LoopbackConnector { addr })),
    );
    let supervisor = SyncSupervisor::start(
        service.clone(),
        executor.clone(),
        SupervisorConfig {
            heartbeat_override: Some(Duration::from_secs(30)),
            io_timeout: Duration::from_secs(2),
            ..SupervisorConfig::default()
        },
        Arc::new(AlwaysReachableProbe),
    );
    let handle = supervisor.handle().clone();
    let mut events = handle.subscribe_events();

    // Wait until worker finishes initial sync and enters `Idling` (holding the
    // sole concurrency permit!).
    timeout(Duration::from_secs(2), async {
        loop {
            let snap = handle.snapshot();
            if snap.accounts.iter().any(|a| {
                a.account_id == acc.id && a.state == IdleFsmState::Idling
            }) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("worker must enter Idling");

    // 1. Add UID 2 on server without sending EXISTS, then call IPC
    //    `trigger_account_sync` while supervisor holds the only permit!
    messages.lock().expect("lock").push(MockMail {
        uid: 2,
        subject: "Manual IPC Sync".to_owned(),
        body: "No deadlock at max_concurrency=1".to_owned(),
    });

    let dispatcher = IpcDispatcher::new(service.clone(), "tok".to_owned())
        .with_supervisor(handle.clone())
        .with_sync_executor(executor.clone());
    let acc_id_ipc = acc.id.clone();
    let ipc_resp = timeout(
        Duration::from_secs(3),
        tokio::task::spawn_blocking(move || {
            dispatcher.dispatch(IpcRequest {
                req_id: 1,
                method: "trigger_account_sync".to_owned(),
                params: serde_json::json!({ "accountId": acc_id_ipc }),
            })
        }),
    )
    .await
    .expect("IPC trigger_account_sync must not deadlock at max_concurrency=1")
    .expect("join")
    .expect("ipc ok");
    let sync_dto: TriggerSyncResponseDto =
        serde_json::from_value(ipc_resp.result.expect("result")).expect("dto");
    assert!(
        sync_dto.accepted_accounts.contains(&acc.id)
            || sync_dto.in_progress_accounts.contains(&acc.id),
        "non-blocking IPC manual sync must accept/report account immediately: {sync_dto:?}"
    );
    assert!(sync_dto.errors.is_empty());

    let arrived_ipc = timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(DaemonEvent::MailArrived(evt)) = events.recv().await
                && evt.messages.iter().any(|m| m.remote_uid == 2)
            {
                return evt;
            }
        }
    })
    .await
    .expect("IPC manual sync must emit DaemonEvent::MailArrived");
    assert_eq!(arrived_ipc.new_count, 1);

    // 2. Add UID 3 on server and trigger `TrayAction::SyncAllNow` via
    //    `TrayActionDispatcher` while supervisor holds the only permit!
    messages.lock().expect("lock").push(MockMail {
        uid: 3,
        subject: "Tray Sync All".to_owned(),
        body: "Single path through supervisor".to_owned(),
    });

    let tray_dispatcher = TrayActionDispatcher::new(
        service.clone(),
        Some(handle.clone()),
        Some(executor),
    );
    let tray_res = timeout(
        Duration::from_secs(3),
        tokio::task::spawn_blocking(move || {
            tray_dispatcher.handle(TrayAction::SyncAllNow)
        }),
    )
    .await
    .expect("TrayAction::SyncAllNow must not deadlock at max_concurrency=1")
    .expect("join")
    .expect("tray ok");
    match tray_res {
        TrayActionResult::SyncTriggered {
            supervisor_notified,
            sync_response: Some(resp),
        } => {
            assert!(supervisor_notified);
            assert!(
                resp.accepted_accounts.contains(&acc.id)
                    || resp.in_progress_accounts.contains(&acc.id),
                "non-blocking Tray SyncAllNow must return accepted/in_progress: {resp:?}"
            );
            assert!(resp.errors.is_empty());
        }
        other => panic!("unexpected tray result: {other:?}"),
    }

    let arrived_tray = timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(DaemonEvent::MailArrived(evt)) = events.recv().await
                && evt.messages.iter().any(|m| m.remote_uid == 3)
            {
                return evt;
            }
        }
    })
    .await
    .expect("Tray SyncAllNow must emit DaemonEvent::MailArrived");
    assert_eq!(arrived_tray.new_count, 1);

    // Verify strictly single connection (never concurrent dual sync!) and
    // mail_events persisted for UID 2 and UID 3.
    assert_eq!(
        peak_conns.load(Ordering::SeqCst),
        1,
        "peak concurrent IMAP connections must stay strictly 1"
    );
    let persisted = service
        .list_unconsumed_mail_events(20)
        .expect("mail_events");
    assert!(
        persisted.len() >= 3,
        "expected persisted mail_events for UID 1, 2, 3; got {}",
        persisted.len()
    );

    supervisor.shutdown_and_wait(Duration::from_secs(2)).await;
}

#[tokio::test]
async fn auth_expired_recovers_via_ipc_save_credential_reauthorization() {
    use tuulik_daemon::{IpcDispatcher, IpcRequest};

    let dir = TempDir::new().expect("tempdir");
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("db");
    let ks =
        Arc::new(FileRootKeyStore::new(dir.path().join(ROOT_KEY_FILE_NAME)));
    let cred_store = Arc::new(LazyCredentialStore::new(
        dir.path().join(CREDENTIALS_FILE_NAME),
        "tuulik:test:reauth".to_owned(),
        ks,
    ));
    let service = TuulikService::new(
        storage,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .with_credential_store(cred_store)
    .into_shared();

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(async move {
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
                    } else if upper.starts_with("LOGIN ") {
                        if cmd.contains("good-pass") {
                            let _ = reader
                                .get_mut()
                                .write_all(format!("{tag} OK\r\n").as_bytes())
                                .await;
                        } else {
                            let _ = reader
                                .get_mut()
                                .write_all(
                                    format!(
                                        "{tag} NO [AUTHENTICATIONFAILED] bad password\r\n"
                                    )
                                    .as_bytes(),
                                )
                                .await;
                        }
                    } else if upper.starts_with("SELECT ") {
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!(
                                    "* 1 EXISTS\r\n* OK [UIDVALIDITY 1]\r\n* OK [UIDNEXT 2]\r\n{tag} OK\r\n"
                                )
                                .as_bytes(),
                            )
                            .await;
                    } else if upper.starts_with("FETCH ")
                        && upper.contains("(UID)")
                    {
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!("* 1 FETCH (UID 1)\r\n{tag} OK\r\n")
                                    .as_bytes(),
                            )
                            .await;
                    } else if upper.starts_with("UID SEARCH ") {
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!("* SEARCH 1\r\n{tag} OK\r\n")
                                    .as_bytes(),
                            )
                            .await;
                    } else if upper.starts_with("UID FETCH ") {
                        let raw = "From: ok@example.com\r\nSubject: Recovered\r\n\r\nBack online";
                        let resp = format!(
                            "* 1 FETCH (UID 1 FLAGS () BODY[] {{{}}}\r\n{raw})\r\n{tag} OK\r\n",
                            raw.len()
                        );
                        let _ =
                            reader.get_mut().write_all(resp.as_bytes()).await;
                    } else if upper == "IDLE" {
                        let _ =
                            reader.get_mut().write_all(b"+ idling\r\n").await;
                        let mut done = String::new();
                        let _ = reader.read_line(&mut done).await;
                        let _ = reader
                            .get_mut()
                            .write_all(format!("{tag} OK\r\n").as_bytes())
                            .await;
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

    let detected = ProviderRegistry::detect_provider_dto("reauth@gmail.com")
        .expect("detect");
    let acc = service
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "reauth@gmail.com".to_owned(),
                display_name: "Reauth".to_owned(),
                provider_id: Some("gmail".to_owned()),
                auth_mode: AuthMode::AppPassword,
                imap_host: Some("127.0.0.1".to_owned()),
                imap_port: Some(addr.port()),
                smtp_host: None,
                smtp_port: None,
                secret: "expired-pass".to_owned(),
            },
            &detected,
        )
        .expect("create");

    let executor = Arc::new(
        LiveImapSyncExecutor::new()
            .with_connector(Arc::new(LoopbackConnector { addr })),
    );
    let supervisor = SyncSupervisor::start(
        service.clone(),
        executor,
        SupervisorConfig {
            heartbeat_override: Some(Duration::from_secs(30)),
            io_timeout: Duration::from_secs(2),
            ..SupervisorConfig::default()
        },
        Arc::new(AlwaysReachableProbe),
    );
    let handle = supervisor.handle().clone();
    let mut events = handle.subscribe_events();

    // Wait for AuthExpired circuit breaker to trip.
    timeout(Duration::from_secs(2), async {
        loop {
            let snap = handle.snapshot();
            if snap.accounts.iter().any(|a| {
                a.account_id == acc.id && a.state == IdleFsmState::AuthExpired
            }) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("must trip AuthExpired");

    // Re-authorize via IPC `save_credential` -> dispatcher notifies supervisor.
    let dispatcher = IpcDispatcher::new(service.clone(), "tok".to_owned())
        .with_supervisor(handle.clone());
    let acc_id = acc.id.clone();
    tokio::task::spawn_blocking(move || {
        dispatcher.dispatch(IpcRequest {
            req_id: 2,
            method: "save_credential".to_owned(),
            params: serde_json::json!({
                "id": acc_id,
                "label": "Reauth",
                "kind": "mailPassword",
                "accountOrProvider": "reauth@gmail.com",
                "secret": "good-pass",
            }),
        })
    })
    .await
    .expect("join")
    .expect("save_credential ok");

    // Worker must automatically recover, sync UID 1, and emit MailArrived!
    let arrived = timeout(Duration::from_secs(2), async {
        loop {
            if let Ok(DaemonEvent::MailArrived(evt)) = events.recv().await
                && evt.account_id == acc.id
                && evt.messages.iter().any(|m| m.remote_uid == 1)
            {
                return evt;
            }
        }
    })
    .await
    .expect("save_credential must recover AuthExpired account and sync mail");
    assert_eq!(arrived.messages[0].subject, "Recovered");

    supervisor.shutdown_and_wait(Duration::from_secs(2)).await;
}

#[tokio::test]
async fn idle_unsupported_polls_and_condstore_flag_update_emits_only_new_uids()
{
    // Part A: Server without IDLE capability triggers polling fallback and
    // catches up newly arrived mail automatically.
    let dir = TempDir::new().expect("tempdir");
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("db");
    let ks =
        Arc::new(FileRootKeyStore::new(dir.path().join(ROOT_KEY_FILE_NAME)));
    let cred_store = Arc::new(LazyCredentialStore::new(
        dir.path().join(CREDENTIALS_FILE_NAME),
        "tuulik:test:poll-condstore".to_owned(),
        ks,
    ));
    let service = TuulikService::new(
        storage,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .with_credential_store(cred_store)
    .into_shared();

    let poll_msgs = Arc::new(Mutex::new(Vec::<MockMail>::new()));
    let poll_msgs_srv = poll_msgs.clone();
    let listener1 = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr1 = listener1.local_addr().expect("addr");
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener1.accept().await {
            let msgs = poll_msgs_srv.clone();
            tokio::spawn(async move {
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
                    if upper == "CAPABILITY" {
                        // Deliberately omit `IDLE`!
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!(
                                    "* CAPABILITY IMAP4rev1\r\n{tag} OK\r\n"
                                )
                                .as_bytes(),
                            )
                            .await;
                    } else if upper.starts_with("SELECT ") {
                        let snap = msgs.lock().expect("lock").clone();
                        let max_uid =
                            snap.iter().map(|m| m.uid).max().unwrap_or(0);
                        let resp = format!(
                            "* {} EXISTS\r\n* OK [UIDVALIDITY 1]\r\n* OK [UIDNEXT {}]\r\n{tag} OK\r\n",
                            snap.len(),
                            max_uid + 1
                        );
                        let _ =
                            reader.get_mut().write_all(resp.as_bytes()).await;
                    } else if upper.starts_with("FETCH ")
                        && upper.contains("(UID)")
                    {
                        let snap = msgs.lock().expect("lock").clone();
                        let mut out = String::new();
                        for (idx, m) in snap.iter().enumerate() {
                            let _ = write!(
                                out,
                                "* {} FETCH (UID {})\r\n",
                                idx + 1,
                                m.uid
                            );
                        }
                        let _ = write!(out, "{tag} OK\r\n");
                        let _ =
                            reader.get_mut().write_all(out.as_bytes()).await;
                    } else if upper.starts_with("UID SEARCH ") {
                        let uids: Vec<String> = msgs
                            .lock()
                            .expect("lock")
                            .iter()
                            .map(|m| m.uid.to_string())
                            .collect();
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!(
                                    "* SEARCH {}\r\n{tag} OK\r\n",
                                    uids.join(" ")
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
                        let snap = msgs.lock().expect("lock").clone();
                        for (idx, m) in snap.iter().enumerate() {
                            if !wanted.is_empty() && !wanted.contains(&m.uid) {
                                continue;
                            }
                            let raw = format!(
                                "From: poll@example.com\r\nSubject: {}\r\n\r\n{}",
                                m.subject, m.body
                            );
                            let resp = if upper.contains("RFC822.SIZE") {
                                format!(
                                    "* {} FETCH (UID {} FLAGS () RFC822.SIZE {})\r\n",
                                    idx + 1,
                                    m.uid,
                                    raw.len()
                                )
                            } else {
                                format!(
                                    "* {} FETCH (UID {} FLAGS () BODY[] {{{}}}\r\n{raw})\r\n",
                                    idx + 1,
                                    m.uid,
                                    raw.len()
                                )
                            };
                            let _ = reader
                                .get_mut()
                                .write_all(resp.as_bytes())
                                .await;
                        }
                        let _ = reader
                            .get_mut()
                            .write_all(format!("{tag} OK\r\n").as_bytes())
                            .await;
                    } else if upper == "LOGOUT" {
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!("* BYE\r\n{tag} OK\r\n").as_bytes(),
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

    let detected1 =
        ProviderRegistry::detect_provider_dto("poll@gmail.com").expect("det");
    let acc1 = service
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "poll@gmail.com".to_owned(),
                display_name: "Poll Fallback".to_owned(),
                provider_id: Some("gmail".to_owned()),
                auth_mode: AuthMode::AppPassword,
                imap_host: Some("127.0.0.1".to_owned()),
                imap_port: Some(addr1.port()),
                smtp_host: None,
                smtp_port: None,
                secret: "pass".to_owned(),
            },
            &detected1,
        )
        .expect("create");

    let exec1 = Arc::new(
        LiveImapSyncExecutor::new()
            .with_connector(Arc::new(LoopbackConnector { addr: addr1 })),
    );
    let sup1 = SyncSupervisor::start(
        service.clone(),
        exec1,
        SupervisorConfig {
            poll_fallback_interval: Duration::from_millis(40),
            io_timeout: Duration::from_secs(2),
            ..SupervisorConfig::default()
        },
        Arc::new(AlwaysReachableProbe),
    );
    let mut events1 = sup1.handle().subscribe_events();

    tokio::time::sleep(Duration::from_millis(30)).await;
    poll_msgs.lock().expect("lock").push(MockMail {
        uid: 7,
        subject: "Polled Arrival".to_owned(),
        body: "Caught via poll fallback".to_owned(),
    });
    let polled_evt = timeout(Duration::from_secs(2), async {
        loop {
            if let Ok(DaemonEvent::MailArrived(evt)) = events1.recv().await
                && evt.account_id == acc1.id
                && evt.messages.iter().any(|m| m.remote_uid == 7)
            {
                return evt;
            }
        }
    })
    .await
    .expect("IdleUnsupported polling fallback must catch up UID 7");
    assert_eq!(polled_evt.new_count, 1);
    sup1.shutdown_and_wait(Duration::from_secs(2)).await;

    // Part B: CONDSTORE sync returning both an existing-UID flag update (UID 10)
    // and one genuinely new UID (UID 11) must emit `NewMailEvent` with
    // `new_count == 1` containing ONLY UID 11.
    let phase = Arc::new(AtomicUsize::new(0));
    let phase_srv = phase.clone();
    let listener2 = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr2 = listener2.local_addr().expect("addr");
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener2.accept().await {
            let ph = phase_srv.clone();
            tokio::spawn(async move {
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
                    let cur_phase = ph.load(Ordering::SeqCst);
                    if upper == "CAPABILITY" {
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!(
                                    "* CAPABILITY IMAP4rev1 IDLE CONDSTORE\r\n{tag} OK\r\n"
                                )
                                .as_bytes(),
                            )
                            .await;
                    } else if upper.starts_with("SELECT ") {
                        let resp = if cur_phase == 0 {
                            format!(
                                "* 1 EXISTS\r\n* OK [UIDVALIDITY 1]\r\n* OK [UIDNEXT 11]\r\n* OK [HIGHESTMODSEQ 100]\r\n{tag} OK\r\n"
                            )
                        } else {
                            format!(
                                "* 2 EXISTS\r\n* OK [UIDVALIDITY 1]\r\n* OK [UIDNEXT 12]\r\n* OK [HIGHESTMODSEQ 106]\r\n{tag} OK\r\n"
                            )
                        };
                        let _ =
                            reader.get_mut().write_all(resp.as_bytes()).await;
                    } else if upper.starts_with("FETCH ")
                        && upper.contains("(UID)")
                    {
                        let resp = if cur_phase == 0 {
                            format!("* 1 FETCH (UID 10)\r\n{tag} OK\r\n")
                        } else {
                            format!(
                                "* 1 FETCH (UID 10)\r\n* 2 FETCH (UID 11)\r\n{tag} OK\r\n"
                            )
                        };
                        let _ =
                            reader.get_mut().write_all(resp.as_bytes()).await;
                    } else if upper.starts_with("UID SEARCH ") {
                        let uids = if cur_phase == 0 { "10" } else { "10 11" };
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!("* SEARCH {uids}\r\n{tag} OK\r\n")
                                    .as_bytes(),
                            )
                            .await;
                    } else if upper.starts_with("UID FETCH ") {
                        if cur_phase == 0 {
                            let raw = "From: old@example.com\r\nSubject: Existing\r\n\r\nOld";
                            let resp = format!(
                                "* 1 FETCH (UID 10 MODSEQ (100) FLAGS () BODY[] {{{}}}\r\n{raw})\r\n{tag} OK\r\n",
                                raw.len()
                            );
                            let _ = reader
                                .get_mut()
                                .write_all(resp.as_bytes())
                                .await;
                        } else {
                            let raw10 = "From: old@example.com\r\nSubject: Existing\r\n\r\nOld";
                            let raw11 = "From: new@example.com\r\nSubject: Brand New\r\n\r\nNew";
                            let resp = format!(
                                "* 1 FETCH (UID 10 MODSEQ (105) FLAGS (\\Seen) BODY[] {{{}}}\r\n{raw10})\r\n\
                                 * 2 FETCH (UID 11 MODSEQ (106) FLAGS () BODY[] {{{}}}\r\n{raw11})\r\n\
                                 {tag} OK\r\n",
                                raw10.len(),
                                raw11.len()
                            );
                            let _ = reader
                                .get_mut()
                                .write_all(resp.as_bytes())
                                .await;
                        }
                    } else if upper == "IDLE" {
                        let _ =
                            reader.get_mut().write_all(b"+ idling\r\n").await;
                        let mut done = String::new();
                        if reader.read_line(&mut done).await.unwrap_or(0) == 0 {
                            break;
                        }
                        let _ = reader
                            .get_mut()
                            .write_all(format!("{tag} OK\r\n").as_bytes())
                            .await;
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

    let dir2 = TempDir::new().expect("tempdir");
    let storage2 = Storage::open(&dir2.path().join("tuulik.db")).expect("db");
    let ks2 =
        Arc::new(FileRootKeyStore::new(dir2.path().join(ROOT_KEY_FILE_NAME)));
    let cred_store2 = Arc::new(LazyCredentialStore::new(
        dir2.path().join(CREDENTIALS_FILE_NAME),
        "tuulik:test:condstore".to_owned(),
        ks2,
    ));
    let service2 = TuulikService::new(
        storage2,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .with_credential_store(cred_store2)
    .into_shared();
    let detected2 =
        ProviderRegistry::detect_provider_dto("condstore@gmail.com")
            .expect("det");
    let acc2 = service2
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "condstore@gmail.com".to_owned(),
                display_name: "Condstore".to_owned(),
                provider_id: Some("gmail".to_owned()),
                auth_mode: AuthMode::AppPassword,
                imap_host: Some("127.0.0.1".to_owned()),
                imap_port: Some(addr2.port()),
                smtp_host: None,
                smtp_port: None,
                secret: "pass".to_owned(),
            },
            &detected2,
        )
        .expect("create");

    let exec2 = Arc::new(
        LiveImapSyncExecutor::new()
            .with_connector(Arc::new(LoopbackConnector { addr: addr2 })),
    );
    let sup2 = SyncSupervisor::start(
        service2,
        exec2,
        SupervisorConfig {
            heartbeat_override: Some(Duration::from_secs(30)),
            io_timeout: Duration::from_secs(2),
            ..SupervisorConfig::default()
        },
        Arc::new(AlwaysReachableProbe),
    );
    let h2 = sup2.handle().clone();
    let mut events2 = h2.subscribe_events();

    timeout(Duration::from_secs(2), async {
        loop {
            let snap = h2.snapshot();
            if snap.accounts.iter().any(|a| {
                a.account_id == acc2.id && a.state == IdleFsmState::Idling
            }) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("enter idling");

    // Advance to phase 1 (UID 10 flag change + UID 11 new mail) and request sync.
    phase.store(1, Ordering::SeqCst);
    let sync_res = h2
        .request_sync(Some(&acc2.id), Duration::from_secs(2))
        .await
        .expect("condstore manual sync");
    assert_eq!(sync_res.synced_accounts, 1);

    let arrived2 = timeout(Duration::from_secs(2), async {
        loop {
            if let Ok(DaemonEvent::MailArrived(evt)) = events2.recv().await
                && evt.messages.iter().any(|m| m.remote_uid == 11)
            {
                return evt;
            }
        }
    })
    .await
    .expect("must emit MailArrived for UID 11");
    assert_eq!(
        arrived2.new_count, 1,
        "CONDSTORE flag-only update on existing UID 10 must not inflate new_count"
    );
    assert_eq!(arrived2.messages.len(), 1);
    assert_eq!(arrived2.messages[0].remote_uid, 11);

    sup2.shutdown_and_wait(Duration::from_secs(2)).await;
}

#[tokio::test]
async fn shutdown_and_wait_timeout_with_fast_and_stalled_accounts_does_not_panic()
 {
    #[derive(Debug)]
    struct SelectiveStallConnector {
        fast_addr: SocketAddr,
        stalled_port: u16,
    }

    impl ImapStreamConnector for SelectiveStallConnector {
        fn connect<'a>(
            &'a self,
            _host: &'a str,
            port: u16,
        ) -> BoxImapStreamFuture<'a> {
            let fast_addr = self.fast_addr;
            let should_stall = port == self.stalled_port;
            Box::pin(async move {
                if should_stall {
                    // Block well beyond `shutdown_and_wait`'s timeout so the
                    // supervisor must abort this task after the sibling fast
                    // worker has already completed cleanly.
                    tokio::time::sleep(Duration::from_secs(30)).await;
                }
                let tcp = TcpStream::connect(fast_addr).await?;
                let boxed: Box<dyn AsyncImapStream> = Box::new(tcp);
                Ok(tuulik_mail::ConnectedImapStream::plain(boxed))
            })
        }
    }

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let fast_addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(async move {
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
                                    "* 0 EXISTS\r\n* OK [UIDVALIDITY 1]\r\n* OK [UIDNEXT 1]\r\n{tag} OK\r\n"
                                )
                                .as_bytes(),
                            )
                            .await;
                    } else if upper == "IDLE" {
                        let _ =
                            reader.get_mut().write_all(b"+ idling\r\n").await;
                        let mut done = String::new();
                        if reader.read_line(&mut done).await.unwrap_or(0) == 0 {
                            break;
                        }
                        let _ = reader
                            .get_mut()
                            .write_all(format!("{tag} OK\r\n").as_bytes())
                            .await;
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

    let dir = TempDir::new().expect("tempdir");
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("db");
    let ks =
        Arc::new(FileRootKeyStore::new(dir.path().join(ROOT_KEY_FILE_NAME)));
    let cred_store = Arc::new(LazyCredentialStore::new(
        dir.path().join(CREDENTIALS_FILE_NAME),
        "tuulik:test:shutdown-timeout".to_owned(),
        ks,
    ));
    let service = TuulikService::new(
        storage,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .with_credential_store(cred_store)
    .into_shared();

    let det_a =
        ProviderRegistry::detect_provider_dto("a@gmail.com").expect("det a");
    let acc_a = service
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "a@gmail.com".to_owned(),
                display_name: "Account A".to_owned(),
                provider_id: Some("gmail".to_owned()),
                auth_mode: AuthMode::AppPassword,
                imap_host: Some("127.0.0.1".to_owned()),
                imap_port: Some(11_111),
                smtp_host: None,
                smtp_port: None,
                secret: "pass".to_owned(),
            },
            &det_a,
        )
        .expect("create a");

    let det_b =
        ProviderRegistry::detect_provider_dto("b@gmail.com").expect("det b");
    let acc_b = service
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "b@gmail.com".to_owned(),
                display_name: "Account B".to_owned(),
                provider_id: Some("gmail".to_owned()),
                auth_mode: AuthMode::AppPassword,
                imap_host: Some("127.0.0.1".to_owned()),
                imap_port: Some(22_222),
                smtp_host: None,
                smtp_port: None,
                secret: "pass".to_owned(),
            },
            &det_b,
        )
        .expect("create b");

    // Assign the stalled port to whichever account sorts second so `h0`
    // (fast) deterministically completes BEFORE `h1` (stalled) triggers the
    // shutdown timeout — directly exercising the Round 2 double-poll fix.
    let (fast_id, stalled_port) = if acc_a.id < acc_b.id {
        (acc_a.id.clone(), 22_222)
    } else {
        (acc_b.id.clone(), 11_111)
    };

    let executor = Arc::new(LiveImapSyncExecutor::new().with_connector(
        Arc::new(SelectiveStallConnector {
            fast_addr,
            stalled_port,
        }),
    ));
    let supervisor = SyncSupervisor::start(
        service,
        executor,
        SupervisorConfig {
            heartbeat_override: Some(Duration::from_secs(30)),
            io_timeout: Duration::from_secs(5),
            ..SupervisorConfig::default()
        },
        Arc::new(AlwaysReachableProbe),
    );
    let handle = supervisor.handle().clone();

    // Wait until the fast account reaches `Idling` while the stalled account
    // stays blocked inside `connect()`.
    timeout(Duration::from_secs(2), async {
        loop {
            let snap = handle.snapshot();
            if snap.accounts.iter().any(|a| {
                a.account_id == fast_id && a.state == IdleFsmState::Idling
            }) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("fast account must reach Idling");

    // Shut down with a short timeout: fast account exits cleanly (`h0` popped),
    // stalled account times out and gets aborted without double-polling `h0`.
    let started = Instant::now();
    timeout(
        Duration::from_secs(2),
        supervisor.shutdown_and_wait(Duration::from_millis(80)),
    )
    .await
    .expect(
        "shutdown_and_wait must return promptly after aborting stalled task",
    );
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "shutdown_and_wait took unexpectedly long: {:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn sync_supervisor_persists_sanitized_last_error_during_backoff_and_clears_on_recovery()
 {
    #[derive(Debug)]
    struct FailFirstConnector {
        addr: SocketAddr,
        attempts: AtomicUsize,
    }

    impl ImapStreamConnector for FailFirstConnector {
        fn connect<'a>(
            &'a self,
            _host: &'a str,
            _port: u16,
        ) -> BoxImapStreamFuture<'a> {
            let n = self.attempts.fetch_add(1, Ordering::SeqCst);
            let addr = self.addr;
            Box::pin(async move {
                if n == 0 {
                    return Err(tuulik_mail::MailError::Transport(
                        "[stage=tls_handshake target=imap.gmail.com:993 proxy=socks5://u:topsecret-pw@127.0.0.1:1080 io_kind=UnexpectedEof] tls handshake eof"
                            .to_owned(),
                    ));
                }
                let tcp = TcpStream::connect(addr).await?;
                let boxed: Box<dyn AsyncImapStream> = Box::new(tcp);
                Ok(tuulik_mail::ConnectedImapStream::plain(boxed))
            })
        }
    }

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut reader = BufReader::new(stream);
                let _ = reader.get_mut().write_all(b"* OK Ready\r\n").await;
                let mut line = String::new();
                loop {
                    line.clear();
                    if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
                        break;
                    }
                    let mut parts = line.trim_end().splitn(2, ' ');
                    let tag = parts.next().unwrap_or("");
                    let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                    if cmd == "CAPABILITY" {
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!(
                                    "* CAPABILITY IMAP4rev1 IDLE\r\n{tag} OK\r\n"
                                )
                                .as_bytes(),
                            )
                            .await;
                    } else if cmd.starts_with("SELECT ") {
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!("* 0 EXISTS\r\n* OK [UIDVALIDITY 1]\r\n{tag} OK\r\n")
                                    .as_bytes(),
                            )
                            .await;
                    } else if cmd == "IDLE" {
                        let _ =
                            reader.get_mut().write_all(b"+ idling\r\n").await;
                    } else if cmd == "DONE" {
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!("{tag} OK IDLE terminated\r\n")
                                    .as_bytes(),
                            )
                            .await;
                    } else if cmd == "LOGOUT" {
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!("* BYE\r\n{tag} OK\r\n").as_bytes(),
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

    let dir = TempDir::new().expect("tempdir");
    let storage =
        Storage::open(&dir.path().join("tuulik.db")).expect("storage");
    let key_store =
        Arc::new(FileRootKeyStore::new(dir.path().join(ROOT_KEY_FILE_NAME)));
    let cred_store = Arc::new(LazyCredentialStore::new(
        dir.path().join(CREDENTIALS_FILE_NAME),
        "tuulik:test:backoff-last-error".to_owned(),
        key_store,
    ));
    let service = TuulikService::new(
        storage,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .with_credential_store(cred_store)
    .into_shared();

    let mut det =
        ProviderRegistry::detect_provider_dto("err@gmail.com").expect("detect");
    det.imap_host = "127.0.0.1".to_owned();
    det.imap_port = addr.port();
    let acc = service
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "err@gmail.com".to_owned(),
                display_name: "Err Gmail".to_owned(),
                provider_id: Some("gmail".to_owned()),
                auth_mode: AuthMode::AppPassword,
                imap_host: Some("127.0.0.1".to_owned()),
                imap_port: Some(addr.port()),
                smtp_host: None,
                smtp_port: None,
                secret: "app-pw".to_owned(),
            },
            &det,
        )
        .expect("create account");

    let executor = Arc::new(LiveImapSyncExecutor::new().with_connector(
        Arc::new(FailFirstConnector {
            addr,
            attempts: AtomicUsize::new(0),
        }),
    ));
    let supervisor = SyncSupervisor::start(
        service.clone(),
        executor,
        SupervisorConfig {
            backoff: BackoffPolicy {
                base: Duration::from_millis(250),
                max: Duration::from_millis(250),
                jitter_pct: 0,
            },
            heartbeat_override: Some(Duration::from_secs(30)),
            io_timeout: Duration::from_secs(5),
            ..SupervisorConfig::default()
        },
        Arc::new(AlwaysReachableProbe),
    );
    let handle = supervisor.handle().clone();

    // 1. Wait until worker enters BackoffWait and verify SQLite `list_accounts`
    //    surfaces `SyncStatus::Error` + sanitized `last_error`.
    timeout(Duration::from_secs(2), async {
        loop {
            let summaries = service.list_accounts().expect("list");
            if let Some(s) = summaries.iter().find(|a| a.id == acc.id)
                && s.sync_status == SyncStatus::Error
                && s.last_error.is_some()
            {
                let err_msg = s.last_error.as_deref().unwrap_or("");
                assert!(
                    err_msg.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c)),
                    "expected concise Chinese error message, got: {err_msg}"
                );
                assert!(
                    !err_msg.contains("topsecret-pw"),
                    "proxy password leaked in persisted last_error: {err_msg}"
                );
                for forbidden in ["stage=", "io_kind", "IMAP", "SQLite", "TimedOut", "Daemon", "IPC", "[REDACTED]"] {
                    assert!(
                        !err_msg.contains(forbidden),
                        "forbidden protocol token `{forbidden}` leaked into persisted last_error: {err_msg}"
                    );
                }
                break;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .expect(
        "WaitBackoff must persist SyncStatus::Error and sanitized last_error",
    );

    // 2. After backoff elapses, worker recovers -> `SyncStatus::Idle` and
    //    `last_error == None`.
    timeout(Duration::from_secs(3), async {
        loop {
            let snap = handle.snapshot();
            let summaries = service.list_accounts().expect("list");
            if snap.accounts.iter().any(|a| {
                a.account_id == acc.id && a.state == IdleFsmState::Idling
            }) && summaries.iter().find(|a| a.id == acc.id).is_some_and(
                |a| a.sync_status == SyncStatus::Idle && a.last_error.is_none(),
            ) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("recovery sync must clear persisted last_error to None");

    supervisor.shutdown_and_wait(Duration::from_secs(1)).await;
}

#[tokio::test]
async fn jso452_lazy_secondary_folder_pagination_gmail_filter_and_switchback_watermark()
 {
    use tuulik_core::{
        FolderRole, ListFolderSyncStatesRequest, ListMessagesRequest,
        TriggerAccountSyncRequest,
    };
    use tuulik_daemon::IpcDispatcher;

    let selected_folders =
        Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let body_fetched_all_mail_uids =
        Arc::new(std::sync::Mutex::new(Vec::<u32>::new()));
    let inbox_msgs = Arc::new(std::sync::Mutex::new(vec![MockMail {
        uid: 10,
        subject: "Initial Inbox".to_owned(),
        body: "Inbox 10".to_owned(),
    }]));

    let selected_srv = selected_folders.clone();
    let all_mail_bodies_srv = body_fetched_all_mail_uids.clone();
    let inbox_srv = inbox_msgs.clone();

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let selected_srv = selected_srv.clone();
            let all_mail_bodies_srv = all_mail_bodies_srv.clone();
            let inbox_srv = inbox_srv.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stream);
                let _ = reader.get_mut().write_all(b"* OK Ready\r\n").await;
                let mut current_folder = "INBOX".to_owned();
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
                                    "* CAPABILITY IMAP4rev1 IDLE X-GM-EXT-1 SPECIAL-USE\r\n{tag} OK CAPABILITY\r\n"
                                )
                                .as_bytes(),
                            )
                            .await;
                    } else if upper.starts_with("LIST ") {
                        let resp = format!(
                            "* LIST (\\Inbox) \"/\" \"INBOX\"\r\n\
                             * LIST (\\All) \"/\" \"[Gmail]/All Mail\"\r\n\
                             * LIST (\\Junk) \"/\" \"[Gmail]/Spam\"\r\n\
                             * LIST (\\Trash) \"/\" \"[Gmail]/Trash\"\r\n\
                             {tag} OK LIST\r\n"
                        );
                        let _ =
                            reader.get_mut().write_all(resp.as_bytes()).await;
                    } else if upper.starts_with("SELECT ") {
                        let raw_fld = cmd
                            .split_once(' ')
                            .map_or("INBOX", |(_, rest)| rest)
                            .trim()
                            .trim_matches('"')
                            .to_owned();
                        current_folder = raw_fld.clone();
                        selected_srv
                            .lock()
                            .expect("lock")
                            .push(raw_fld.clone());
                        if raw_fld.eq_ignore_ascii_case("INBOX") {
                            // Deliberately omit UIDNEXT & HIGHESTMODSEQ to test
                            // legacy server switch-back catch-up!
                            let snap = inbox_srv.lock().expect("lock").clone();
                            let resp = format!(
                                "* {} EXISTS\r\n* OK [UIDVALIDITY 7]\r\n{tag} OK SELECT\r\n",
                                snap.len()
                            );
                            let _ = reader
                                .get_mut()
                                .write_all(resp.as_bytes())
                                .await;
                        } else {
                            // [Gmail]/All Mail has 60 messages (UIDs 1..=60).
                            let resp = format!(
                                "* 60 EXISTS\r\n* OK [UIDVALIDITY 9]\r\n* OK [UIDNEXT 61]\r\n{tag} OK SELECT\r\n"
                            );
                            let _ = reader
                                .get_mut()
                                .write_all(resp.as_bytes())
                                .await;
                        }
                    } else if upper.starts_with("FETCH ")
                        && upper.contains("(UID)")
                    {
                        if current_folder.eq_ignore_ascii_case("INBOX") {
                            let snap = inbox_srv.lock().expect("lock").clone();
                            let mut out = String::new();
                            for (idx, m) in snap.iter().enumerate() {
                                let _ = write!(
                                    out,
                                    "* {} FETCH (UID {})\r\n",
                                    idx + 1,
                                    m.uid
                                );
                            }
                            let _ = write!(out, "{tag} OK\r\n");
                            let _ = reader
                                .get_mut()
                                .write_all(out.as_bytes())
                                .await;
                        } else {
                            let mut out = String::new();
                            for uid in 1_u32..=60 {
                                let _ = write!(
                                    out,
                                    "* {uid} FETCH (UID {uid})\r\n"
                                );
                            }
                            let _ = write!(out, "{tag} OK\r\n");
                            let _ = reader
                                .get_mut()
                                .write_all(out.as_bytes())
                                .await;
                        }
                    } else if upper.starts_with("UID SEARCH ") {
                        let range_part =
                            upper.split("UID ").last().unwrap_or("1:60");
                        let (lo, hi) =
                            if let Some((a, b)) = range_part.split_once(':') {
                                (
                                    a.parse::<u32>().unwrap_or(1),
                                    if b == "*" {
                                        999_999
                                    } else {
                                        b.parse::<u32>().unwrap_or(60)
                                    },
                                )
                            } else {
                                (1, 60)
                            };
                        let uids: Vec<String> = if current_folder
                            .eq_ignore_ascii_case("INBOX")
                        {
                            inbox_srv
                                .lock()
                                .expect("lock")
                                .iter()
                                .map(|m| m.uid)
                                .filter(|&u| u >= lo && u <= hi)
                                .map(|u| u.to_string())
                                .collect()
                        } else {
                            (lo..=hi.min(60)).map(|u| u.to_string()).collect()
                        };
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!(
                                    "* SEARCH {}\r\n{tag} OK\r\n",
                                    uids.join(" ")
                                )
                                .as_bytes(),
                            )
                            .await;
                    } else if upper.starts_with("UID FETCH ")
                        && upper.contains("RFC822.SIZE")
                    {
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
                        let mut out = String::new();
                        if current_folder.eq_ignore_ascii_case("INBOX") {
                            for (idx, m) in inbox_srv
                                .lock()
                                .expect("lock")
                                .iter()
                                .enumerate()
                            {
                                if wanted.is_empty() || wanted.contains(&m.uid)
                                {
                                    let _ = write!(
                                        out,
                                        "* {} FETCH (UID {} FLAGS () INTERNALDATE \"05-Dec-2026 09:00:00 +0000\" RFC822.SIZE 128 X-GM-MSGID {} X-GM-LABELS (\\Inbox))\r\n",
                                        idx + 1,
                                        m.uid,
                                        1000 + u64::from(m.uid)
                                    );
                                }
                            }
                        } else {
                            // Even UIDs in All Mail carry \Inbox label -> MUST be filtered out before body fetch!
                            for uid in wanted {
                                let lbl = if uid % 2 == 0 {
                                    "\\Inbox"
                                } else {
                                    "\\All"
                                };
                                let _ = write!(
                                    out,
                                    "* {uid} FETCH (UID {uid} FLAGS () INTERNALDATE \"05-Dec-2026 08:00:00 +0000\" RFC822.SIZE 128 X-GM-MSGID {} X-GM-LABELS ({lbl}))\r\n",
                                    2000 + u64::from(uid)
                                );
                            }
                        }
                        let _ = write!(out, "{tag} OK\r\n");
                        let _ =
                            reader.get_mut().write_all(out.as_bytes()).await;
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
                        if current_folder.eq_ignore_ascii_case("INBOX") {
                            let snap = inbox_srv.lock().expect("lock").clone();
                            for (idx, m) in snap.iter().enumerate() {
                                if !wanted.is_empty()
                                    && !wanted.contains(&m.uid)
                                {
                                    continue;
                                }
                                let raw = format!(
                                    "From: sender@gmail.com\r\nSubject: {}\r\n\r\n{}",
                                    m.subject, m.body
                                );
                                let resp = format!(
                                    "* {} FETCH (UID {} FLAGS () X-GM-MSGID {} BODY[] {{{}}}\r\n{raw})\r\n",
                                    idx + 1,
                                    m.uid,
                                    1000 + u64::from(m.uid),
                                    raw.len()
                                );
                                let _ = reader
                                    .get_mut()
                                    .write_all(resp.as_bytes())
                                    .await;
                            }
                        } else {
                            {
                                all_mail_bodies_srv
                                    .lock()
                                    .expect("lock")
                                    .extend(&wanted);
                            }
                            for uid in wanted {
                                let raw = format!(
                                    "From: arch{uid}@gmail.com\r\nSubject: Pure Archive {uid}\r\n\r\nArchive body {uid}"
                                );
                                let resp = format!(
                                    "* {uid} FETCH (UID {uid} FLAGS () X-GM-MSGID {} BODY[] {{{}}}\r\n{raw})\r\n",
                                    2000 + u64::from(uid),
                                    raw.len()
                                );
                                let _ = reader
                                    .get_mut()
                                    .write_all(resp.as_bytes())
                                    .await;
                            }
                        }
                        let _ = reader
                            .get_mut()
                            .write_all(format!("{tag} OK\r\n").as_bytes())
                            .await;
                    } else if upper == "IDLE" {
                        let _ =
                            reader.get_mut().write_all(b"+ idling\r\n").await;
                        let mut done = String::new();
                        if reader.read_line(&mut done).await.unwrap_or(0) == 0 {
                            break;
                        }
                        let _ = reader
                            .get_mut()
                            .write_all(format!("{tag} OK IDLE\r\n").as_bytes())
                            .await;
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

    let dir = TempDir::new().expect("tempdir");
    let service = build_test_service(&dir);
    let mut detected = ProviderRegistry::detect_provider_dto("lazy@gmail.com")
        .expect("detect");
    detected.max_concurrent_connections = 1;
    let acc = service
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "lazy@gmail.com".to_owned(),
                display_name: "Lazy".to_owned(),
                provider_id: Some("gmail".to_owned()),
                auth_mode: AuthMode::AppPassword,
                imap_host: Some("127.0.0.1".to_owned()),
                imap_port: Some(addr.port()),
                smtp_host: None,
                smtp_port: None,
                secret: "pass".to_owned(),
            },
            &detected,
        )
        .expect("create");

    let executor = Arc::new(
        LiveImapSyncExecutor::new()
            .with_connector(Arc::new(LoopbackConnector { addr })),
    );
    let supervisor = SyncSupervisor::start(
        service.clone(),
        executor.clone(),
        SupervisorConfig {
            heartbeat_override: Some(Duration::from_secs(30)),
            io_timeout: Duration::from_secs(2),
            ..SupervisorConfig::default()
        },
        Arc::new(AlwaysReachableProbe),
    );
    let handle = supervisor.handle().clone();

    // 1. Wait until INBOX finishes initial sync & enters IDLE. Verify NO secondary folder was touched.
    timeout(Duration::from_secs(3), async {
        loop {
            if handle.snapshot().accounts.iter().any(|a| {
                a.account_id == acc.id && a.state == IdleFsmState::Idling
            }) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("initial inbox idle");
    assert!(
        selected_folders
            .lock()
            .expect("lock")
            .iter()
            .all(|f| f == "INBOX"),
        "initial sync must NOT eagerly pull secondary folders: {:?}",
        *selected_folders.lock().expect("lock")
    );

    // 2. While switching away to Archive, inject UID 11 in INBOX (legacy server has no UIDNEXT!).
    inbox_msgs.lock().expect("lock").push(MockMail {
        uid: 11,
        subject: "Arrived During Archive View".to_owned(),
        body: "Catchup via watermark".to_owned(),
    });

    let dispatcher = Arc::new(
        IpcDispatcher::new(service.clone(), "tok".to_owned())
            .with_supervisor(handle.clone()),
    );
    let resp1 = dispatcher
        .trigger_account_sync_request(&TriggerAccountSyncRequest {
            account_id: Some(acc.id.clone()),
            folder_role: Some(FolderRole::Archive),
            fetch_older: false,
        })
        .expect("lazy archive page 1");
    assert!(resp1.accepted_accounts.contains(&acc.id));

    timeout(Duration::from_secs(3), async {
        loop {
            let states = dispatcher
                .list_folder_sync_states(&ListFolderSyncStatesRequest {
                    account_id: Some(acc.id.clone()),
                })
                .expect("states");
            let inbox_list = service
                .list_messages(&ListMessagesRequest {
                    account_id: Some(acc.id.clone()),
                    folder_role: Some("inbox".to_owned()),
                    ..ListMessagesRequest::default()
                })
                .expect("inbox");
            if states.states.iter().any(|s| {
                s.folder_role == FolderRole::Archive && s.initial_sync_completed
            }) && inbox_list
                .items
                .iter()
                .any(|m| m.subject == "Arrived During Archive View")
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .expect("Archive lazy pull + INBOX switchback catchup completed");

    // Verify All Mail pre-filtered out even UIDs (\Inbox), only odd pure-archive UIDs (11..=59) fetched!
    let fetched_bodies =
        body_fetched_all_mail_uids.lock().expect("lock").clone();
    assert!(!fetched_bodies.is_empty());
    assert!(
        fetched_bodies.iter().all(|u| u % 2 == 1),
        "must filter \\Inbox rows before body fetch: {fetched_bodies:?}"
    );

    // Verify list_folder_sync_states shows Archive has_more_remote = true (backfill_oldest_uid = 11 > 1).
    let states_p1 = dispatcher
        .list_folder_sync_states(&ListFolderSyncStatesRequest {
            account_id: Some(acc.id.clone()),
        })
        .expect("states");
    let arch_state = states_p1
        .states
        .iter()
        .find(|s| s.folder_role == FolderRole::Archive)
        .expect("archive state");
    assert!(arch_state.has_more_remote);
    assert_eq!(arch_state.backfill_oldest_uid, Some(11));

    // 3. Request older page (fetch_older: true) -> fetches UIDs 1..=10 (only odd pure archive UIDs).
    let _ = dispatcher
        .trigger_account_sync_request(&TriggerAccountSyncRequest {
            account_id: Some(acc.id.clone()),
            folder_role: Some(FolderRole::Archive),
            fetch_older: true,
        })
        .expect("fetch_older page 2");

    timeout(Duration::from_secs(3), async {
        loop {
            let states = dispatcher
                .list_folder_sync_states(&ListFolderSyncStatesRequest {
                    account_id: Some(acc.id.clone()),
                })
                .expect("states");
            if let Some(a) = states
                .states
                .iter()
                .find(|s| s.folder_role == FolderRole::Archive)
                && a.backfill_oldest_uid == Some(1)
            {
                assert!(!a.has_more_remote);
                break;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .expect("fetch_older page 2 reached UID 1");

    supervisor.shutdown_and_wait(Duration::from_secs(1)).await;
}

#[tokio::test]
async fn jso452_delete_account_cancels_worker_safely_no_zombie_and_notifier_cooldowns()
 {
    use tuulik_core::SyncErrorKind;
    use tuulik_daemon::{
        BACKGROUND_ERROR_COOLDOWN, DaemonEventBus, IpcDispatcher,
        MANUAL_OS_DEBOUNCE, SyncErrorNotifier,
    };

    #[derive(Debug)]
    struct CountingNotifSink(Arc<AtomicUsize>);
    impl tuulik_core::NotificationSink for CountingNotifSink {
        fn send(
            &self,
            _payload: &tuulik_core::NotificationPayload,
        ) -> Result<(), tuulik_core::CoreError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    // 1. Test SyncErrorNotifier 15m/60s cooldowns & AuthExpired single-shot behavior.
    let dir = TempDir::new().expect("tempdir");
    let sent_count = Arc::new(AtomicUsize::new(0));
    let sent_srv = sent_count.clone();
    let adapters = PlatformAdapters {
        notification_sink: Arc::new(CountingNotifSink(sent_srv)),
        ..PlatformAdapters::headless_default()
    };
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("db");
    let ks =
        Arc::new(FileRootKeyStore::new(dir.path().join(ROOT_KEY_FILE_NAME)));
    let cred_store = Arc::new(LazyCredentialStore::new(
        dir.path().join(CREDENTIALS_FILE_NAME),
        "e2e-test-aad".to_owned(),
        ks,
    ));
    let service = TuulikService::new(
        storage,
        adapters,
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .with_credential_store(cred_store)
    .into_shared();
    service.set_global_silent_mode(false);

    let notifier = SyncErrorNotifier::new();
    let bus = DaemonEventBus::new(32);
    let mut rx = bus.subscribe();
    let t0 = std::time::Instant::now();

    // Background TlsOrNetwork: fires once, cooled down at +5m, fires again at +16m.
    assert!(notifier.notify_failure_at(
        &service,
        &bus,
        "a1",
        "u@ex.com",
        SyncErrorKind::TlsOrNetwork,
        "连接中断",
        false,
        t0
    ));
    assert!(!notifier.notify_failure_at(
        &service,
        &bus,
        "a1",
        "u@ex.com",
        SyncErrorKind::TlsOrNetwork,
        "连接中断",
        false,
        t0 + Duration::from_mins(5)
    ));
    assert!(notifier.notify_failure_at(
        &service,
        &bus,
        "a1",
        "u@ex.com",
        SyncErrorKind::TlsOrNetwork,
        "连接中断",
        false,
        t0 + BACKGROUND_ERROR_COOLDOWN + Duration::from_secs(1)
    ));
    // SyncCompleted resets cooldown immediately.
    notifier.on_sync_completed("a1");
    assert!(notifier.notify_failure_at(
        &service,
        &bus,
        "a1",
        "u@ex.com",
        SyncErrorKind::TlsOrNetwork,
        "连接中断",
        false,
        t0 + BACKGROUND_ERROR_COOLDOWN + Duration::from_secs(2)
    ));

    // Background AuthExpired: fires only once even past 20m until reauthorized!
    assert!(notifier.notify_failure_at(
        &service,
        &bus,
        "a1",
        "u@ex.com",
        SyncErrorKind::AuthExpired,
        "登录过期",
        false,
        t0
    ));
    assert!(!notifier.notify_failure_at(
        &service,
        &bus,
        "a1",
        "u@ex.com",
        SyncErrorKind::AuthExpired,
        "登录过期",
        false,
        t0 + Duration::from_mins(30)
    ));
    notifier.on_reauthorized("a1");
    assert!(notifier.notify_failure_at(
        &service,
        &bus,
        "a1",
        "u@ex.com",
        SyncErrorKind::AuthExpired,
        "登录过期",
        false,
        t0 + Duration::from_mins(31)
    ));

    // Manual failure under global_silent_mode: Toast STILL fires unconditionally, OS suppressed by silent mode & 60s debounce.
    service.set_global_silent_mode(true);
    let os_sent_while_silent = notifier.notify_failure_at(
        &service,
        &bus,
        "a1",
        "u@ex.com",
        SyncErrorKind::Timeout,
        "连接超时",
        true,
        t0,
    );
    assert!(!os_sent_while_silent);
    let toast = tokio::time::timeout(Duration::from_millis(200), rx.recv())
        .await
        .expect("toast must fire even in silent mode")
        .expect("evt");
    assert!(
        matches!(toast, DaemonEvent::NotificationToast { kind, .. } if kind == "error")
    );

    let t_manual = t0 + MANUAL_OS_DEBOUNCE + Duration::from_secs(1);
    service.set_global_silent_mode(false);
    assert!(notifier.notify_failure_at(
        &service,
        &bus,
        "a1",
        "u@ex.com",
        SyncErrorKind::Timeout,
        "连接超时",
        true,
        t_manual
    ));
    assert!(!notifier.notify_failure_at(
        &service,
        &bus,
        "a1",
        "u@ex.com",
        SyncErrorKind::Timeout,
        "连接超时",
        true,
        t_manual + Duration::from_secs(10)
    ));
    assert!(notifier.notify_failure_at(
        &service,
        &bus,
        "a1",
        "u@ex.com",
        SyncErrorKind::Timeout,
        "连接超时",
        true,
        t_manual + MANUAL_OS_DEBOUNCE + Duration::from_secs(1)
    ));

    // 2. Test delete_account removes worker safely & leaves zero zombies.
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut reader = BufReader::new(stream);
                let _ = reader.get_mut().write_all(b"* OK Ready\r\n").await;
                let mut line = String::new();
                while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                    let tag = line
                        .split_whitespace()
                        .next()
                        .unwrap_or("T0")
                        .to_owned();
                    let upper = line.to_ascii_uppercase();
                    line.clear();
                    if upper.contains("IDLE") {
                        let _ =
                            reader.get_mut().write_all(b"+ idling\r\n").await;
                        let mut done = String::new();
                        let _ = reader.read_line(&mut done).await;
                    } else if upper.contains("SELECT") {
                        let _ = reader.get_mut().write_all(format!("* 0 EXISTS\r\n* OK [UIDVALIDITY 1]\r\n{tag} OK\r\n").as_bytes()).await;
                        continue;
                    }
                    let _ = reader
                        .get_mut()
                        .write_all(format!("{tag} OK\r\n").as_bytes())
                        .await;
                }
            });
        }
    });

    let detected =
        ProviderRegistry::detect_provider_dto("del@gmail.com").expect("detect");
    let acc = service
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "del@gmail.com".to_owned(),
                display_name: "Del".to_owned(),
                provider_id: Some("gmail".to_owned()),
                auth_mode: AuthMode::AppPassword,
                imap_host: Some("127.0.0.1".to_owned()),
                imap_port: Some(addr.port()),
                smtp_host: None,
                smtp_port: None,
                secret: "pass".to_owned(),
            },
            &detected,
        )
        .expect("create");
    let executor = Arc::new(
        LiveImapSyncExecutor::new()
            .with_connector(Arc::new(LoopbackConnector { addr })),
    );
    let supervisor = SyncSupervisor::start(
        service.clone(),
        executor,
        SupervisorConfig::default(),
        Arc::new(AlwaysReachableProbe),
    );
    let handle = supervisor.handle().clone();
    let dispatcher = Arc::new(
        IpcDispatcher::new(service.clone(), "tok".to_owned())
            .with_supervisor(handle.clone()),
    );

    timeout(Duration::from_secs(2), async {
        loop {
            if handle.snapshot().accounts.iter().any(|a| {
                a.account_id == acc.id && a.state == IdleFsmState::Idling
            }) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("idling before delete");

    let del_id = acc.id.clone();
    let disp_clone = Arc::clone(&dispatcher);
    tokio::task::spawn_blocking(move || disp_clone.delete_account(&del_id))
        .await
        .expect("join")
        .expect("delete ok");
    tokio::time::sleep(Duration::from_millis(50)).await;

    assert!(dispatcher.list_accounts().expect("list").is_empty());
    assert!(
        handle.snapshot().accounts.is_empty(),
        "deleted worker must never resurrect zombie status"
    );

    supervisor.shutdown_and_wait(Duration::from_secs(1)).await;
}

#[tokio::test]
async fn jso452_localized_gmail_all_mail_mutf7_and_mid_page_error_checkpoint() {
    use tuulik_core::{
        FolderRole, ListFolderSyncStatesRequest, ListMessagesRequest,
        PlatformAdapters, Storage,
    };

    fn expand_seq_set(seq_set: &str) -> Vec<u32> {
        let mut out = Vec::new();
        for part in seq_set.split(',') {
            if let Some((a, b)) = part.split_once(':') {
                if let (Ok(s), Ok(e)) = (a.parse::<u32>(), b.parse::<u32>()) {
                    let (lo, hi) = if s <= e { (s, e) } else { (e, s) };
                    out.extend(lo..=hi);
                }
            } else if let Ok(u) = part.parse::<u32>() {
                out.push(u);
            }
        }
        out
    }

    // Mock IMAP with:
    // - Chinese Gmail All Mail in MUTF-7 (`[Gmail]/&YkBnCZCuTvY-`, \All)
    // - MUTF-7 Trash (`&XfJSIJZk-`, \Trash) with 75 messages (`UIDs 1..=75`)
    //   where Slice 2 of Page 2 (`fetch_older: true`) drops TCP once before succeeding.
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let trash_slice2_dropped = Arc::new(AtomicBool::new(false));
    let drop_flag = trash_slice2_dropped.clone();
    let fetched_all_mail_bodies = Arc::new(Mutex::new(Vec::<u32>::new()));
    let all_mail_bodies_srv = fetched_all_mail_bodies.clone();

    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let drop_srv = drop_flag.clone();
            let am_bodies = all_mail_bodies_srv.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stream);
                let _ = reader.get_mut().write_all(b"* OK Ready\r\n").await;
                let mut line = String::new();
                let mut cur = String::from("INBOX");
                while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                    let trimmed = line.trim().to_owned();
                    line.clear();
                    let mut parts = trimmed.splitn(2, ' ');
                    let tag = parts.next().unwrap_or("T0").to_owned();
                    let cmd = parts.next().unwrap_or("");
                    let upper = cmd.to_ascii_uppercase();
                    if upper.starts_with("CAPABILITY") {
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!("* CAPABILITY IMAP4rev1 IDLE X-GM-EXT-1\r\n{tag} OK\r\n")
                                    .as_bytes(),
                            )
                            .await;
                    } else if upper.starts_with("LIST ") {
                        let out = format!(
                            "* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n\
                             * LIST (\\HasNoChildren \\All) \"/\" \"[Gmail]/&YkBnCZCuTvY-\"\r\n\
                             * LIST (\\HasNoChildren \\Trash) \"/\" \"&XfJSIJZk-\"\r\n\
                             {tag} OK LIST\r\n"
                        );
                        let _ =
                            reader.get_mut().write_all(out.as_bytes()).await;
                    } else if upper.starts_with("SELECT ") {
                        cur = cmd
                            .split_once(' ')
                            .map_or("INBOX", |(_, r)| r)
                            .trim()
                            .trim_matches('"')
                            .to_owned();
                        let (exists, uidnext) =
                            if cur.eq_ignore_ascii_case("INBOX") {
                                (1, 2)
                            } else if cur.contains("&YkBnCZCuTvY-") {
                                (2, 3)
                            } else {
                                (75, 76)
                            };
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!(
                                    "* {exists} EXISTS\r\n* OK [UIDVALIDITY 7]\r\n* OK [UIDNEXT {uidnext}]\r\n{tag} OK\r\n"
                                )
                                .as_bytes(),
                            )
                            .await;
                    } else if !upper.starts_with("UID FETCH")
                        && upper.starts_with("FETCH ")
                        && upper.contains("(UID)")
                    {
                        let mut out = String::new();
                        if cur.eq_ignore_ascii_case("INBOX") {
                            let _ = write!(out, "* 1 FETCH (UID 1)\r\n");
                        } else if cur.contains("&YkBnCZCuTvY-") {
                            let _ = write!(
                                out,
                                "* 1 FETCH (UID 1)\r\n* 2 FETCH (UID 2)\r\n"
                            );
                        } else {
                            for uid in 1_u32..=75 {
                                let _ = write!(
                                    out,
                                    "* {uid} FETCH (UID {uid})\r\n"
                                );
                            }
                        }
                        let _ = write!(out, "{tag} OK\r\n");
                        let _ =
                            reader.get_mut().write_all(out.as_bytes()).await;
                    } else if upper.starts_with("UID SEARCH") {
                        let mut out = String::from("* SEARCH");
                        if cur.contains("&XfJSIJZk-")
                            && let Some(range_tok) =
                                upper.split_whitespace().last()
                        {
                            for u in expand_seq_set(range_tok) {
                                if (1..=75).contains(&u) {
                                    let _ = write!(out, " {u}");
                                }
                            }
                        }
                        let _ = write!(out, "\r\n{tag} OK\r\n");
                        let _ =
                            reader.get_mut().write_all(out.as_bytes()).await;
                    } else if upper.starts_with("UID FETCH ")
                        && upper.contains("RFC822.SIZE")
                    {
                        let seq_set = cmd
                            .strip_prefix("UID FETCH ")
                            .and_then(|s| s.split_whitespace().next())
                            .unwrap_or("");
                        let wanted = expand_seq_set(seq_set);
                        let mut out = String::new();
                        if cur.eq_ignore_ascii_case("INBOX") {
                            let _ = write!(
                                out,
                                "* 1 FETCH (UID 1 FLAGS () INTERNALDATE \"05-Dec-2026 09:00:00 +0000\" RFC822.SIZE 128 X-GM-MSGID 9001 X-GM-LABELS (\\Inbox))\r\n"
                            );
                        } else if cur.contains("&YkBnCZCuTvY-") {
                            for u in wanted {
                                // UID 2 has \Inbox label -> MUST be filtered before body fetch!
                                let lbl =
                                    if u == 2 { "\\Inbox" } else { "\\All" };
                                let _ = write!(
                                    out,
                                    "* {u} FETCH (UID {u} FLAGS () INTERNALDATE \"05-Dec-2026 08:00:00 +0000\" RFC822.SIZE 128 X-GM-MSGID {} X-GM-LABELS ({lbl}))\r\n",
                                    if u == 1 { 9001_u64 } else { 9002_u64 }
                                );
                            }
                        } else {
                            for u in wanted {
                                let _ = write!(
                                    out,
                                    "* {u} FETCH (UID {u} FLAGS () INTERNALDATE \"05-Dec-2026 08:00:00 +0000\" RFC822.SIZE 128)\r\n"
                                );
                            }
                        }
                        let _ = write!(out, "{tag} OK\r\n");
                        let _ =
                            reader.get_mut().write_all(out.as_bytes()).await;
                    } else if upper.starts_with("UID FETCH ") {
                        let seq_set = cmd
                            .strip_prefix("UID FETCH ")
                            .and_then(|s| s.split_whitespace().next())
                            .unwrap_or("");
                        let uids = expand_seq_set(seq_set);
                        // Simulate mid-page network drop on Slice 2 of Trash Page 2 (UIDs <= 5) once.
                        if cur.contains("&XfJSIJZk-")
                            && uids.contains(&5)
                            && !drop_srv.swap(true, Ordering::SeqCst)
                        {
                            break;
                        }
                        if cur.contains("&YkBnCZCuTvY-") {
                            am_bodies.lock().expect("lock").extend(&uids);
                        }
                        let mut out = String::new();
                        for uid in uids {
                            let raw = if cur.eq_ignore_ascii_case("INBOX") {
                                "Message-ID: <in-1@ex.com>\r\nSubject: In1\r\nFrom: a@ex.com\r\n\r\nIn1\r\n"
                                    .to_owned()
                            } else if cur.contains("&YkBnCZCuTvY-") {
                                "Message-ID: <in-1@ex.com>\r\nSubject: In1\r\nFrom: a@ex.com\r\n\r\nAllMailCopy\r\n"
                                    .to_owned()
                            } else {
                                format!(
                                    "Message-ID: <tr-{uid}@ex.com>\r\nSubject: Tr {uid}\r\nFrom: b@ex.com\r\n\r\nBody {uid}\r\n"
                                )
                            };
                            let xg = if cur.contains("&YkBnCZCuTvY-")
                                || cur.eq_ignore_ascii_case("INBOX")
                            {
                                " X-GM-MSGID 9001 X-GM-THRID 1"
                            } else {
                                ""
                            };
                            let _ = write!(
                                out,
                                "* {uid} FETCH (UID {uid} FLAGS (){xg} BODY[] {{{}}}\r\n{raw})\r\n",
                                raw.len()
                            );
                        }
                        let _ = write!(out, "{tag} OK\r\n");
                        let _ =
                            reader.get_mut().write_all(out.as_bytes()).await;
                    } else if upper.starts_with("IDLE") {
                        let _ =
                            reader.get_mut().write_all(b"+ idling\r\n").await;
                        let mut done = String::new();
                        let _ = reader.read_line(&mut done).await;
                        let _ = reader
                            .get_mut()
                            .write_all(format!("{tag} OK IDLE\r\n").as_bytes())
                            .await;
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

    let dir = TempDir::new().expect("tempdir");
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("db");
    let ks =
        Arc::new(FileRootKeyStore::new(dir.path().join(ROOT_KEY_FILE_NAME)));
    let cs = Arc::new(LazyCredentialStore::new(
        dir.path().join(CREDENTIALS_FILE_NAME),
        "e2e-jso452-fix".to_owned(),
        ks,
    ));
    let service = TuulikService::new(
        storage,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .with_credential_store(cs)
    .into_shared();
    let detected = ProviderRegistry::detect_provider_dto("gm-fix@gmail.com")
        .expect("detect");
    let acc = service
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "gm-fix@gmail.com".to_owned(),
                display_name: "GMFix".to_owned(),
                provider_id: Some("gmail".to_owned()),
                auth_mode: AuthMode::AppPassword,
                imap_host: Some("127.0.0.1".to_owned()),
                imap_port: Some(addr.port()),
                smtp_host: None,
                smtp_port: None,
                secret: "pw".to_owned(),
            },
            &detected,
        )
        .expect("create");
    let executor = Arc::new(
        LiveImapSyncExecutor::new()
            .with_connector(Arc::new(LoopbackConnector { addr })),
    );
    let supervisor = SyncSupervisor::start(
        service.clone(),
        executor,
        SupervisorConfig {
            backoff: BackoffPolicy {
                base: Duration::from_millis(20),
                max: Duration::from_millis(40),
                jitter_pct: 5,
            },
            ..SupervisorConfig::default()
        },
        Arc::new(AlwaysReachableProbe),
    );
    let handle = supervisor.handle().clone();

    // 1. Wait for INBOX initial sync.
    timeout(Duration::from_secs(3), async {
        loop {
            if let Ok(Some(cp)) = service.get_sync_checkpoint(&acc.id, "INBOX")
                && cp.initial_sync_completed
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .expect("inbox initial");

    // 2. Pull localized MUTF-7 Gmail All Mail (`[Gmail]/&YkBnCZCuTvY-`):
    // UID 2 must be filtered before body fetch, and UID 1 must NOT overwrite INBOX role.
    let _ = handle.request_sync_async(
        Some(&acc.id),
        Some(FolderRole::Archive),
        false,
    );
    timeout(Duration::from_secs(3), async {
        loop {
            if service
                .list_folder_sync_states(&ListFolderSyncStatesRequest {
                    account_id: Some(acc.id.clone()),
                })
                .expect("states")
                .states
                .iter()
                .any(|s| {
                    s.folder_role == FolderRole::Archive
                        && s.initial_sync_completed
                })
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .expect("all mail state");
    assert_eq!(
        *fetched_all_mail_bodies.lock().expect("lock"),
        vec![1],
        "localized All Mail MUST filter \\Inbox-labeled UID 2 before body fetch"
    );
    let inbox_msgs = service
        .list_messages(&ListMessagesRequest {
            account_id: Some(acc.id.clone()),
            folder_role: Some("inbox".to_owned()),
            ..ListMessagesRequest::default()
        })
        .expect("list inbox")
        .items;
    assert_eq!(
        inbox_msgs.len(),
        1,
        "localized All Mail must never overwrite INBOX message to archive"
    );

    // 3. Lazy-load Trash Page 1 (`UIDs 26..=75`, oldest=26, has_more_remote=true).
    let _ = handle.request_sync_async(
        Some(&acc.id),
        Some(FolderRole::Trash),
        false,
    );
    timeout(Duration::from_secs(3), async {
        loop {
            if let Ok(Some(cp)) =
                service.get_sync_checkpoint(&acc.id, "&XfJSIJZk-")
                && cp.initial_sync_completed
                && cp.backfill_oldest_uid == Some(26)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .expect("trash page 1");

    // 4. Request Page 2 (`fetch_older: true`): Slice 1 (`25..=6`) succeeds, Slice 2 (`5..=1`) drops TCP once!
    // Checkpoint MUST preserve `oldest_uid == Some(6)` + `initial_sync_completed == true` + `has_more_remote == true`
    // while Slice 2 failed, and retry recovers remaining 5 UIDs cleanly.
    let _ =
        handle.request_sync_async(Some(&acc.id), Some(FolderRole::Trash), true);
    timeout(Duration::from_secs(3), async {
        loop {
            if let Ok(Some(cp)) = service.get_sync_checkpoint(&acc.id, "&XfJSIJZk-")
                && cp.backfill_oldest_uid == Some(6)
            {
                assert!(
                    cp.initial_sync_completed,
                    "fetch_older partial failure must keep initial_sync_completed = true"
                );
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("slice 1 checkpoint at 6");

    let _ =
        handle.request_sync_async(Some(&acc.id), Some(FolderRole::Trash), true);
    timeout(Duration::from_secs(3), async {
        loop {
            if let Ok(Some(cp)) =
                service.get_sync_checkpoint(&acc.id, "&XfJSIJZk-")
                && cp.backfill_oldest_uid == Some(1)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .expect("trash page 2 retry finishes at 1");

    let trash_total = service
        .list_messages(&ListMessagesRequest {
            account_id: Some(acc.id.clone()),
            folder_role: Some("trash".to_owned()),
            limit: Some(100),
            ..ListMessagesRequest::default()
        })
        .expect("list trash")
        .items
        .len();
    assert_eq!(
        trash_total, 75,
        "mid-page slice failure retry must lose zero Trash messages"
    );
    let trash_state = service
        .list_folder_sync_states(&ListFolderSyncStatesRequest {
            account_id: Some(acc.id.clone()),
        })
        .expect("states")
        .states
        .into_iter()
        .find(|s| s.folder_role == FolderRole::Trash)
        .expect("trash state");
    assert!(
        !trash_state.has_more_remote,
        "after reaching UID 1 with no older UIDs, has_more_remote must be false"
    );

    // 5. Missing remote folder (Spam) must persist `__absent__:spam` sentinel
    //    and emit FolderSyncStateChanged Started -> Completed so lazy sync converges.
    let mut folder_events = handle.event_bus().subscribe();
    let _ =
        handle.request_sync_async(Some(&acc.id), Some(FolderRole::Spam), false);
    let mut saw_started = false;
    let mut saw_completed = false;
    timeout(Duration::from_secs(3), async {
        while !(saw_started && saw_completed) {
            if let Ok(DaemonEvent::FolderSyncStateChanged {
                account_id,
                folder_role,
                phase,
                error,
            }) = folder_events.recv().await
                && account_id == acc.id
                && folder_role == "spam"
            {
                match phase {
                    tuulik_daemon::FolderSyncPhase::Started => saw_started = true,
                    tuulik_daemon::FolderSyncPhase::Completed => {
                        assert!(error.is_none());
                        saw_completed = true;
                    }
                    tuulik_daemon::FolderSyncPhase::Failed => {
                        panic!("unexpected Failed for absent spam folder: {error:?}");
                    }
                }
            }
        }
    })
    .await
    .expect("absent spam folder events");

    let spam_cp = service
        .get_sync_checkpoint(&acc.id, "__absent__:spam")
        .expect("query spam sentinel")
        .expect("absent spam sentinel must be persisted");
    assert!(spam_cp.initial_sync_completed);
    let spam_state = service
        .list_folder_sync_states(&ListFolderSyncStatesRequest {
            account_id: Some(acc.id.clone()),
        })
        .expect("states")
        .states
        .into_iter()
        .find(|s| s.folder_role == FolderRole::Spam)
        .expect("spam state");
    assert!(spam_state.initial_sync_completed);
    assert!(!spam_state.has_more_remote);

    supervisor.shutdown_and_wait(Duration::from_secs(1)).await;
}

#[tokio::test]
async fn folder_sync_state_changed_emits_sanitized_failed_on_secondary_folder_error()
 {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;
    use tuulik_daemon::FolderSyncPhase;

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let inbox_done = Arc::new(AtomicBool::new(false));
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let inbox_done = Arc::clone(&inbox_done);
            tokio::spawn(async move {
                let mut reader = BufReader::new(stream);
                let _ = reader
                    .get_mut()
                    .write_all(b"* OK [CAPABILITY IMAP4rev1 IDLE] ready\r\n")
                    .await;
                let mut line = String::new();
                while let Ok(n) = reader.read_line(&mut line).await {
                    if n == 0 {
                        break;
                    }
                    let trimmed = line.trim().to_owned();
                    line.clear();
                    let mut parts = trimmed.splitn(2, ' ');
                    let tag = parts.next().unwrap_or("T0").to_owned();
                    let cmd = parts.next().unwrap_or("");
                    let upper = cmd.to_ascii_uppercase();
                    if upper.starts_with("CAPABILITY") {
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!("* CAPABILITY IMAP4rev1 IDLE\r\n{tag} OK\r\n")
                                    .as_bytes(),
                            )
                            .await;
                    } else if upper.starts_with("LIST ") {
                        // Drop/fail LIST when searching secondary folders after initial INBOX sync.
                        if inbox_done.load(Ordering::SeqCst) {
                            let _ = reader
                                .get_mut()
                                .write_all(
                                    format!(
                                        "{tag} NO [SERVERBUG] secret_password=hunter2 internal tokio stack\r\n"
                                    )
                                    .as_bytes(),
                                )
                                .await;
                        } else {
                            let _ = reader
                                .get_mut()
                                .write_all(
                                    format!(
                                        "* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n{tag} OK\r\n"
                                    )
                                    .as_bytes(),
                                )
                                .await;
                        }
                    } else if upper.starts_with("SELECT ") {
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!(
                                    "* 0 EXISTS\r\n* OK [UIDVALIDITY 1]\r\n* OK [UIDNEXT 1]\r\n{tag} OK\r\n"
                                )
                                .as_bytes(),
                            )
                            .await;
                        inbox_done.store(true, Ordering::SeqCst);
                    } else if upper.starts_with("IDLE") {
                        let _ =
                            reader.get_mut().write_all(b"+ idling\r\n").await;
                        let mut done = String::new();
                        let _ = reader.read_line(&mut done).await;
                        let _ = reader
                            .get_mut()
                            .write_all(format!("{tag} OK IDLE\r\n").as_bytes())
                            .await;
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

    let dir = TempDir::new().expect("tempdir");
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("db");
    let ks =
        Arc::new(FileRootKeyStore::new(dir.path().join(ROOT_KEY_FILE_NAME)));
    let cs = Arc::new(LazyCredentialStore::new(
        dir.path().join(CREDENTIALS_FILE_NAME),
        "e2e-jso467-fail".to_owned(),
        ks,
    ));
    let service = TuulikService::new(
        storage,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .with_credential_store(cs)
    .into_shared();
    let detected = ProviderRegistry::detect_provider_dto("fail@example.com")
        .expect("detect");
    let acc = service
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "fail@example.com".to_owned(),
                display_name: "Fail".to_owned(),
                provider_id: Some("custom".to_owned()),
                auth_mode: AuthMode::AppPassword,
                imap_host: Some("127.0.0.1".to_owned()),
                imap_port: Some(addr.port()),
                smtp_host: None,
                smtp_port: None,
                secret: "hunter2".to_owned(),
            },
            &detected,
        )
        .expect("create");
    let executor = Arc::new(
        LiveImapSyncExecutor::new()
            .with_connector(Arc::new(LoopbackConnector { addr })),
    );
    let supervisor = SyncSupervisor::start(
        service.clone(),
        executor,
        SupervisorConfig::default(),
        Arc::new(AlwaysReachableProbe),
    );
    let handle = supervisor.handle().clone();

    timeout(Duration::from_secs(3), async {
        loop {
            if let Ok(Some(cp)) = service.get_sync_checkpoint(&acc.id, "INBOX")
                && cp.initial_sync_completed
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .expect("inbox synced");

    let mut events = handle.event_bus().subscribe();
    let _ = handle.request_sync_async(
        Some(&acc.id),
        Some(tuulik_core::FolderRole::Archive),
        false,
    );

    let mut saw_started = false;
    let mut failed_error: Option<String> = None;
    timeout(Duration::from_secs(3), async {
        while !(saw_started && failed_error.is_some()) {
            if let Ok(DaemonEvent::FolderSyncStateChanged {
                account_id,
                folder_role,
                phase,
                error,
            }) = events.recv().await
                && account_id == acc.id
                && folder_role == "archive"
            {
                match phase {
                    FolderSyncPhase::Started => saw_started = true,
                    FolderSyncPhase::Failed => failed_error = error,
                    FolderSyncPhase::Completed => {
                        panic!("expected Failed when LIST errors");
                    }
                }
            }
        }
    })
    .await
    .expect("failed event");

    let msg = failed_error.expect("sanitized error message");
    assert!(
        !msg.contains("hunter2"),
        "must never leak credentials: {msg}"
    );
    assert!(
        !msg.contains("tokio"),
        "must never leak internal stack: {msg}"
    );
    assert!(
        msg.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c)),
        "must emit concise Chinese user error: {msg}"
    );

    supervisor.shutdown_and_wait(Duration::from_secs(1)).await;
}
