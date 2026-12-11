//! Integration tests for [`OutboxWorker`] crash recovery, per-account FIFO
//! concurrency isolation, and live IMAP `MOVE`/`EXPUNGE`/`COPYUID` fail-closed
//! execution.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::Utc;
use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::{Notify, watch};
use tuulik_core::{
    AuthMode, BatchedApprovalPolicy, CREDENTIALS_FILE_NAME,
    CreateAccountRequest, LazyCredentialStore, MutationAction,
    MutationQueueItem, MutationStatus, NewAccount, NewMessageRecord,
    PlatformAdapters, ServiceRuntimeInfo, Storage, SyncStatus, TriageSource,
    TuulikService, Urgency,
};
use tuulik_daemon::AsyncImapStream;
use tuulik_daemon::outbox_worker::{
    BoxMutationFuture, LiveImapMutationExecutor, OutboxWorker,
    RemoteMutationExecutor, spawn_outbox_worker_loop,
};
use tuulik_daemon::platform::keystore::{FileRootKeyStore, ROOT_KEY_FILE_NAME};
use tuulik_daemon::sync_runner::{
    BoxImapStreamFuture, ImapStreamConnector, LiveImapSyncExecutor,
};
use tuulik_mail::ProviderRegistry;

#[derive(Debug)]
struct AccountSelectiveMutationExecutor {
    executed_ids: Mutex<Vec<String>>,
    fail_account: &'static str,
}

impl AccountSelectiveMutationExecutor {
    const fn new(fail_account: &'static str) -> Self {
        Self {
            executed_ids: Mutex::new(Vec::new()),
            fail_account,
        }
    }

    fn executed(&self) -> Vec<String> {
        self.executed_ids.lock().expect("exec ids").clone()
    }
}

impl RemoteMutationExecutor for AccountSelectiveMutationExecutor {
    fn execute<'a>(
        &'a self,
        _service: &'a Arc<TuulikService>,
        item: &'a MutationQueueItem,
    ) -> BoxMutationFuture<'a> {
        let mut guard = self.executed_ids.lock().expect("exec ids");
        guard.push(item.id.clone());
        drop(guard);
        let should_fail = item.account_id == self.fail_account;
        let err =
            format!("simulated transient failure for {}", item.account_id);
        Box::pin(async move { if should_fail { Err(err) } else { Ok(()) } })
    }
}

fn seed_account(svc: &TuulikService, id: &str, email: &str, now: i64) {
    svc.add_account(&NewAccount {
        id: id.to_owned(),
        email: email.to_owned(),
        display_name: id.to_owned(),
        provider_id: "netease_163".to_owned(),
        auth_mode: AuthMode::AppPassword,
        credential_ref: format!("cred-{id}"),
        imap_host: "imap.163.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.163.com".to_owned(),
        smtp_port: 465,
        sync_status: SyncStatus::Idle,
        last_sync_at: None,
        created_at: now,
    })
    .expect("seed account");
}

#[tokio::test]
async fn outbox_worker_recovery_per_account_isolation_fifo_and_shutdown() {
    let svc = TuulikService::new_in_memory()
        .expect("service")
        .into_shared();
    let now = Utc::now().timestamp();
    seed_account(&svc, "acc-a", "a@163.com", now);
    seed_account(&svc, "acc-b", "b@qq.com", now);

    // Enqueue 2 sequential items for `acc-a` (which will fail/backoff) and 1
    // item for `acc-b` (which must still succeed independently!).
    let m_a1 = svc
        .enqueue_mutation_idempotent(
            "k-a1",
            "acc-a",
            "INBOX",
            MutationAction::Archive,
            &["m1".to_owned()],
            &[11],
            None,
        )
        .expect("enqueue a1")
        .expect("id a1");
    let m_a2 = svc
        .enqueue_mutation_idempotent(
            "k-a2",
            "acc-a",
            "INBOX",
            MutationAction::Trash,
            &["m2".to_owned()],
            &[12],
            None,
        )
        .expect("enqueue a2")
        .expect("id a2");
    let m_b1 = svc
        .enqueue_mutation_idempotent(
            "k-b1",
            "acc-b",
            "INBOX",
            MutationAction::Archive,
            &["m3".to_owned()],
            &[21],
            None,
        )
        .expect("enqueue b1")
        .expect("id b1");

    // Simulate crash on `m_a1`: claim -> `in_flight` -> `recover_on_start`.
    let claimed = svc
        .claim_next_due_mutation_for_account("acc-a")
        .expect("claim")
        .expect("row");
    assert_eq!(claimed.id, m_a1);

    let executor = Arc::new(AccountSelectiveMutationExecutor::new("acc-a"));
    let worker = Arc::new(OutboxWorker::new(svc.clone(), executor.clone()));
    assert_eq!(worker.recover_on_start().expect("recover"), 1);

    let processed = worker.process_due_once().await;
    assert_eq!(processed, 2); // 1 per account (strict FIFO kept m_a2 waiting behind m_a1!)
    let exec_ids = executor.executed();
    assert!(exec_ids.contains(&m_a1));
    assert!(exec_ids.contains(&m_b1));
    assert!(
        !exec_ids.contains(&m_a2),
        "FIFO must hold second acc-a mutation"
    );

    let muts_b = svc.list_mutations(Some("acc-b")).expect("muts b");
    assert_eq!(muts_b[0].status, MutationStatus::Completed);
    let muts_a = svc.list_mutations(Some("acc-a")).expect("muts a");
    let row_a1 = muts_a.iter().find(|r| r.id == m_a1).expect("row a1");
    assert_eq!(row_a1.status, MutationStatus::Pending);
    assert_eq!(row_a1.retry_count, 1);

    // Shutdown test for background loop.
    let (tx, rx) = watch::channel(false);
    let join = spawn_outbox_worker_loop(worker, Duration::from_mins(1), rx);
    let _ = tx.send(true);
    tokio::time::timeout(Duration::from_secs(2), join)
        .await
        .expect("outbox loop exits promptly")
        .expect("join ok");
}

#[derive(Debug)]
struct LoopbackTcpConnector(SocketAddr);

impl ImapStreamConnector for LoopbackTcpConnector {
    fn connect<'a>(
        &'a self,
        _host: &'a str,
        _port: u16,
    ) -> BoxImapStreamFuture<'a> {
        let addr = self.0;
        Box::pin(async move {
            let stream = tokio::net::TcpStream::connect(addr).await?;
            let boxed: Box<dyn AsyncImapStream> = Box::new(stream);
            Ok(tuulik_mail::ConnectedImapStream::plain(boxed))
        })
    }
}

#[tokio::test]
async fn live_imap_outbox_selects_true_source_folder_tracks_copyuid_and_fails_closed()
 {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let recorded_cmds: Arc<Mutex<Vec<String>>> =
        Arc::new(Mutex::new(Vec::new()));
    let cmds_bg = Arc::clone(&recorded_cmds);

    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let cmds_conn = Arc::clone(&cmds_bg);
            tokio::spawn(async move {
                let mut reader = BufReader::new(stream);
                let _ = reader
                    .get_mut()
                    .write_all(
                        b"* OK [CAPABILITY IMAP4rev1 AUTH=PLAIN MOVE UIDPLUS] ready\r\n",
                    )
                    .await;
                let mut line = String::new();
                loop {
                    line.clear();
                    let Ok(n) = reader.read_line(&mut line).await else {
                        break;
                    };
                    if n == 0 {
                        break;
                    }
                    let trimmed = line.trim();
                    let Some((tag, rest)) = trimmed.split_once(' ') else {
                        continue;
                    };
                    cmds_conn.lock().expect("cmds mutex").push(rest.to_owned());
                    let upper = rest.to_ascii_uppercase();
                    if upper == "CAPABILITY" {
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!(
                                    "* CAPABILITY IMAP4rev1 AUTH=PLAIN MOVE UIDPLUS\r\n{tag} OK\r\n"
                                )
                                .as_bytes(),
                            )
                            .await;
                    } else if upper.starts_with("LIST ") {
                        let resp = format!(
                            "* LIST (\\Archive) \"/\" \"Archive\"\r\n\
                             * LIST (\\Trash) \"/\" \"Trash\"\r\n\
                             {tag} OK LIST done\r\n"
                        );
                        let _ =
                            reader.get_mut().write_all(resp.as_bytes()).await;
                    } else if upper.starts_with("UID MOVE ") {
                        let resp = format!(
                            "* OK [COPYUID 888 10 500] Moved\r\n{tag} OK Done\r\n"
                        );
                        let _ =
                            reader.get_mut().write_all(resp.as_bytes()).await;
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

    let dir = TempDir::new().expect("tempdir");
    let storage = Storage::open(&dir.path().join("live.db")).expect("db");
    let key_store =
        Arc::new(FileRootKeyStore::new(dir.path().join(ROOT_KEY_FILE_NAME)));
    let cred_store = Arc::new(LazyCredentialStore::new(
        dir.path().join(CREDENTIALS_FILE_NAME),
        "tuulik:test-live-outbox",
        key_store,
    ));
    let svc = TuulikService::new(
        storage,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .with_credential_store(cred_store)
    .into_shared();

    let now = Utc::now().timestamp();
    let detected = ProviderRegistry::detect_provider_dto("live@163.com")
        .expect("detect 163");
    let acc = svc
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "live@163.com".to_owned(),
                display_name: "Live".to_owned(),
                provider_id: Some("netease_163".to_owned()),
                auth_mode: AuthMode::AppPassword,
                imap_host: Some("127.0.0.1".to_owned()),
                imap_port: Some(addr.port()),
                smtp_host: None,
                smtp_port: None,
                secret: "app-pw".to_owned(),
            },
            &detected,
        )
        .expect("create account");

    svc.upsert_message_record(&NewMessageRecord {
        id: "msg-move-1".to_owned(),
        account_id: acc.id.clone(),
        remote_uid: 10,
        thread_id: "thr-10".to_owned(),
        rfc_message_id: None,
        reply_to_email: None,
        in_reply_to: None,
        references_header: None,
        from_name: None,
        from_email: "ads@spam.example".to_owned(),
        from_domain: "spam.example".to_owned(),
        to_emails: vec!["live@163.com".to_owned()],
        cc_emails: Vec::new(),
        subject: "Deal".to_owned(),
        snippet: "Deal".to_owned(),
        body_text: "Deal".to_owned(),
        body_html: None,
        attachments: Vec::new(),
        list_id: None,
        list_unsubscribe: None,
        list_unsub_post: None,
        folder_role: None,
        remote_msg_id: None,
        body_truncated: false,
        category_id: "promo".to_owned(),
        urgency: Urgency::Silent,
        triage_source: TriageSource::Fallback,
        is_read: true,
        is_starred: false,
        received_at: now - 120,
    })
    .expect("seed msg");
    svc.set_message_remote_location("msg-move-1", "Archive", Some(10), true)
        .expect("set Archive source");

    let sync_exec = Arc::new(
        LiveImapSyncExecutor::new()
            .with_connector(Arc::new(LoopbackTcpConnector(addr))),
    );
    let imap_exec: Arc<dyn RemoteMutationExecutor> =
        Arc::new(LiveImapMutationExecutor::new(sync_exec));
    let worker = OutboxWorker::new(Arc::clone(&svc), Arc::clone(&imap_exec));

    // 1. `Trash` mutation sourced from `Archive` MUST SELECT `Archive` (not
    // INBOX), issue `UID MOVE 10 "Trash"`, and persist COPYUID `10 -> 500`.
    let m_trash = svc
        .enqueue_mutation_idempotent(
            "k-live-trash",
            &acc.id,
            "Archive",
            MutationAction::Trash,
            &["msg-move-1".to_owned()],
            &[10],
            None,
        )
        .expect("enqueue")
        .expect("id");
    assert_eq!(worker.process_due_once().await, 1);
    let rows1 = svc.list_mutations(Some(&acc.id)).expect("muts");
    assert_eq!(rows1[0].id, m_trash);
    assert_eq!(rows1[0].status, MutationStatus::Completed);
    assert_eq!(
        svc.get_message_remote_location("msg-move-1")
            .expect("loc")
            .expect("some"),
        ("Trash".to_owned(), 500, true)
    );
    {
        let log = recorded_cmds.lock().expect("cmds").clone();
        assert!(log.iter().any(|c| c == "SELECT \"Archive\""));
        assert!(!log.iter().any(|c| c == "SELECT \"INBOX\""));
        assert!(log.iter().any(|c| c == "UID MOVE 10 \"Trash\""));
        recorded_cmds.lock().expect("cmds").clear();
    }

    // 2. Subsequent `Expunge` sourced from `Trash` MUST SELECT `Trash` and
    // expunge Trash UID 500 (never INBOX UID 10).
    let m_exp = svc
        .enqueue_mutation_idempotent(
            "k-live-exp",
            &acc.id,
            "Trash",
            MutationAction::Expunge,
            &["msg-move-1".to_owned()],
            &[500],
            None,
        )
        .expect("enqueue expunge")
        .expect("id");
    assert_eq!(worker.process_due_once().await, 1);
    let rows2 = svc.list_mutations(Some(&acc.id)).expect("muts");
    let exp_row = rows2.iter().find(|r| r.id == m_exp).expect("exp row");
    assert_eq!(exp_row.status, MutationStatus::Completed);
    {
        let log = recorded_cmds.lock().expect("cmds").clone();
        assert!(log.iter().any(|c| c == "SELECT \"Trash\""));
        assert!(
            log.iter()
                .any(|c| c == "UID STORE 500 +FLAGS.SILENT (\\Deleted)")
        );
        assert!(log.iter().any(|c| c == "UID EXPUNGE 500"));
        recorded_cmds.lock().expect("cmds").clear();
    }

    // 3. Fail-Closed directly against executor when `source_folder` is empty or
    // `remote_uids` lacks valid UIDs (zero or empty): ZERO IMAP commands sent!
    let bad_empty_folder = MutationQueueItem {
        id: "mut-bad-folder".to_owned(),
        idempotency_key: "k-bad-1".to_owned(),
        account_id: acc.id,
        source_folder: "   ".to_owned(),
        target_folder: None,
        action: MutationAction::Expunge,
        message_ids: vec!["msg-move-1".to_owned()],
        remote_uids: vec![500],
        status: MutationStatus::InFlight,
        retry_count: 0,
        max_retries: 5,
        next_attempt_at: now,
        last_error: None,
        audit_id: None,
        created_at: now,
        updated_at: now,
        completed_at: None,
    };
    let err1 = imap_exec
        .execute(&svc, &bad_empty_folder)
        .await
        .expect_err("empty source_folder must fail closed");
    assert!(err1.contains("fail-closed"));

    let bad_zero_uid = MutationQueueItem {
        source_folder: "Trash".to_owned(),
        remote_uids: vec![0],
        ..bad_empty_folder
    };
    let err2 = imap_exec
        .execute(&svc, &bad_zero_uid)
        .await
        .expect_err("zero remote_uid must fail closed");
    assert!(err2.contains("fail-closed"));

    assert!(
        recorded_cmds.lock().expect("cmds").is_empty(),
        "fail-closed mutations must send zero IMAP wire commands"
    );
}

#[tokio::test]
async fn outbox_worker_executes_accounts_concurrently_without_head_of_line_blocking()
 {
    #[derive(Debug)]
    struct BarrierExecutor {
        release_slow: Arc<Notify>,
        completion_order: Arc<Mutex<Vec<String>>>,
    }

    impl RemoteMutationExecutor for BarrierExecutor {
        fn execute<'a>(
            &'a self,
            _service: &'a Arc<TuulikService>,
            item: &'a MutationQueueItem,
        ) -> BoxMutationFuture<'a> {
            let acct = item.account_id.clone();
            let release = Arc::clone(&self.release_slow);
            let order = Arc::clone(&self.completion_order);
            Box::pin(async move {
                if acct == "acc-a-slow" {
                    release.notified().await;
                }
                order.lock().expect("order mutex").push(acct.clone());
                if acct == "acc-b-fast" {
                    release.notify_one();
                }
                Ok(())
            })
        }
    }

    let svc = TuulikService::new_in_memory()
        .expect("service")
        .into_shared();
    let now = Utc::now().timestamp();
    seed_account(&svc, "acc-a-slow", "slow@163.com", now);
    seed_account(&svc, "acc-b-fast", "fast@qq.com", now);

    svc.enqueue_mutation_idempotent(
        "k-slow",
        "acc-a-slow",
        "INBOX",
        MutationAction::Archive,
        &["m-slow".to_owned()],
        &[1],
        None,
    )
    .expect("enqueue slow");
    svc.enqueue_mutation_idempotent(
        "k-fast",
        "acc-b-fast",
        "INBOX",
        MutationAction::Archive,
        &["m-fast".to_owned()],
        &[2],
        None,
    )
    .expect("enqueue fast");

    let order = Arc::new(Mutex::new(Vec::new()));
    let exec = Arc::new(BarrierExecutor {
        release_slow: Arc::new(Notify::new()),
        completion_order: Arc::clone(&order),
    });
    let worker = OutboxWorker::new(svc, exec);

    // If accounts ran serially (`acc-a-slow` alphabetically before `acc-b-fast`),
    // `process_due_once` would deadlock forever waiting for `acc-b-fast` to run!
    let processed =
        tokio::time::timeout(Duration::from_secs(2), worker.process_due_once())
            .await
            .expect("concurrent execution must avoid head-of-line deadlock");
    assert_eq!(processed, 2);
    assert_eq!(
        *order.lock().expect("order mutex"),
        vec!["acc-b-fast".to_owned(), "acc-a-slow".to_owned()]
    );
}
