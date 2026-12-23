//! Integration tests for `HybridMcpBackend`, IPC-First & Fail-Closed locks,
//! protocol/token mismatch guards, and the compiled `tuulik` CLI binary
//! (`JSO-392`).

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use interprocess::local_socket::ListenerOptions;
use interprocess::local_socket::traits::Listener as _;
use serde_json::{Value, json};
use tempfile::TempDir;
use tuulik_core::{
    AuthMode, FolderRole, McpAccessMode, McpBackend, NewAccount,
    NewMessageRecord, PROTOCOL_VERSION, Storage, SyncStatus, TriageSource,
    Urgency,
};
use tuulik_daemon::platform::AppChannel;
use tuulik_daemon::{
    DaemonConfig, DaemonServer, HybridMcpBackend, HybridMcpConfig,
    IPC_PROTOCOL_VERSION, IPC_TOKEN_FILE_NAME, InstanceLock, IpcAuthAck,
    generate_and_write_ipc_token, write_bounded_line,
};

fn seed_db_at(data_dir: &std::path::Path) {
    let db_path = data_dir.join("tuulik.db");
    let storage = Storage::open(&db_path).expect("open");
    let now = 1_760_000_000_i64;
    storage
        .insert_account(&NewAccount {
            id: "acc-1".to_owned(),
            email: "user@tuulik.test".to_owned(),
            display_name: "User".to_owned(),
            provider_id: "gmail".to_owned(),
            auth_mode: AuthMode::AppPassword,
            credential_ref: "ref".to_owned(),
            imap_host: "imap.example.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.example.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: now,
        })
        .expect("acct");
    storage
        .upsert_message_record(&NewMessageRecord {
            id: "msg-1".to_owned(),
            account_id: "acc-1".to_owned(),
            remote_uid: 42,
            thread_id: "thr-1".to_owned(),
            rfc_message_id: None,
            reply_to_email: None,
            in_reply_to: None,
            references_header: None,
            from_name: None,
            from_email: "news@shop.test".to_owned(),
            from_domain: "shop.test".to_owned(),
            to_emails: vec![],
            cc_emails: vec![],
            subject: "Quarterly report".to_owned(),
            snippet: "Report body".to_owned(),
            body_text: "Quarterly report body".to_owned(),
            body_html: None,
            attachments: vec![],
            list_id: None,
            list_unsubscribe: None,
            list_unsub_post: None,
            folder_role: Some(FolderRole::Inbox),
            remote_msg_id: None,
            body_truncated: false,
            category_id: "promo".to_owned(),
            urgency: Urgency::Digest,
            triage_source: TriageSource::L1Decision,
            is_read: false,
            is_starred: false,
            received_at: now,
        })
        .expect("msg");
    storage
        .update_account_sync_status(
            "acc-1",
            SyncStatus::Idle,
            Some("now"),
            None,
            now,
        )
        .expect("sync status");
}

#[test]
fn mcp_read_only_missing_db_never_creates_dir_db_or_lock_and_fails_closed() {
    let parent = TempDir::new().expect("tempdir");
    let absent_dir = parent.path().join("never-created-data-dir");
    assert!(!absent_dir.exists());

    let cfg = HybridMcpConfig::new(
        absent_dir.clone(),
        AppChannel::Dev,
        McpAccessMode::ReadOnly,
    );
    let backend = HybridMcpBackend::new(cfg);

    let err = backend
        .call_tool("list_accounts", json!({}))
        .expect_err("missing db must fail closed");
    assert_eq!(err.code, "STORAGE_NOT_INITIALIZED");
    assert!(!absent_dir.exists());

    let ro_err = backend
        .call_tool("archive_messages", json!({ "messageIds": ["msg-1"] }))
        .expect_err("write must fail");
    assert_eq!(ro_err.code, "READ_ONLY_MODE");
    assert!(!absent_dir.exists());
}

#[test]
fn mcp_offline_read_write_archives_into_outbox_with_daemon_connected_false() {
    let dir = TempDir::new().expect("tempdir");
    seed_db_at(dir.path());

    let cfg = HybridMcpConfig::new(
        dir.path().to_path_buf(),
        AppChannel::Dev,
        McpAccessMode::ReadWrite,
    );
    let backend = HybridMcpBackend::new(cfg);

    let res = backend
        .call_tool("list_accounts", json!({}))
        .expect("offline l1");
    assert_eq!(res["accounts"].as_array().expect("accs").len(), 1);
    assert!(!dir.path().join("daemon.lock").exists());

    let arch = backend
        .call_tool("archive_messages", json!({ "messageIds": ["msg-1"] }))
        .expect("offline archive");
    assert_eq!(arch["daemonConnected"], false);
    assert_eq!(arch["syncState"], "queuedForOutbox");
    assert_eq!(arch["affectedCount"], 1);
    assert!(arch["undoToken"].is_string());
}

#[test]
fn mcp_ipc_first_routes_to_live_daemon_and_fails_closed_on_lock_or_bad_token() {
    let dir = TempDir::new().expect("tempdir");
    seed_db_at(dir.path());

    let daemon_cfg = DaemonConfig::for_data_dir(dir.path().to_path_buf());
    let server = DaemonServer::start(daemon_cfg).expect("start daemon");

    let mcp_cfg = HybridMcpConfig::new(
        dir.path().to_path_buf(),
        AppChannel::Dev,
        McpAccessMode::ReadWrite,
    );
    let backend = HybridMcpBackend::new(mcp_cfg);
    let arch = backend
        .call_tool("archive_messages", json!({ "messageIds": ["msg-1"] }))
        .expect("online archive");
    assert_eq!(arch["daemonConnected"], true);
    assert_eq!(arch["syncState"], "syncing");

    let token_path = dir.path().join(IPC_TOKEN_FILE_NAME);
    std::fs::write(&token_path, "wrong-token\n").expect("corrupt token");
    let unauth = backend
        .call_tool("list_accounts", json!({}))
        .expect_err("bad token must fail closed");
    assert_eq!(unauth.code, "DAEMON_UNAUTHORIZED");

    server.shutdown();

    let dir_busy = TempDir::new().expect("busy dir");
    seed_db_at(dir_busy.path());
    let _lock = InstanceLock::acquire(dir_busy.path()).expect("hold lock");
    let mut busy_cfg = HybridMcpConfig::new(
        dir_busy.path().to_path_buf(),
        AppChannel::Dev,
        McpAccessMode::ReadOnly,
    );
    busy_cfg.lock_retry_budget = Duration::from_millis(180);
    busy_cfg.lock_retry_step = Duration::from_millis(45);
    let busy_backend = HybridMcpBackend::new(busy_cfg);
    let busy_err = busy_backend
        .call_tool("list_accounts", json!({}))
        .expect_err("held lock without IPC must fail closed");
    assert_eq!(busy_err.code, "DAEMON_BUSY_OR_UNREACHABLE");
}

#[test]
fn mcp_fails_closed_on_ipc_protocol_version_mismatch() {
    let dir = TempDir::new().expect("tempdir");
    seed_db_at(dir.path());
    let _ = generate_and_write_ipc_token(dir.path()).expect("token");

    let cfg = HybridMcpConfig::new(
        dir.path().to_path_buf(),
        AppChannel::Dev,
        McpAccessMode::ReadWrite,
    );
    let endpoint = cfg.ipc_endpoint();
    let name = endpoint.to_socket_name().expect("socket name");
    let listener = ListenerOptions::new()
        .name(name)
        .create_sync()
        .expect("bind");

    let handle = std::thread::spawn(move || {
        if let Ok(stream) = listener.accept() {
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            let _ = reader.read_line(&mut line);
            let ack = IpcAuthAck {
                ok: false,
                error: Some("IPC protocol version mismatch".to_owned()),
                protocol_version: 99,
                app_version: "9.9.9".to_owned(),
            };
            let _ = write_bounded_line(reader.get_mut(), &ack);
        }
    });

    let backend = HybridMcpBackend::new(cfg);
    let err = backend
        .call_tool("list_accounts", json!({}))
        .expect_err("protocol mismatch must fail closed");
    assert_eq!(err.code, "DAEMON_PROTOCOL_MISMATCH");
    let _ = handle.join();
}

#[test]
fn mcp_post_dispatch_ipc_drop_or_timeout_fails_closed_without_retry_or_offline_fallback()
 {
    for stall_instead_of_drop in [false, true] {
        let dir = TempDir::new().expect("tempdir");
        seed_db_at(dir.path());
        let _ = generate_and_write_ipc_token(dir.path()).expect("token");
        let held_lock = if stall_instead_of_drop {
            Some(InstanceLock::acquire(dir.path()).expect("hold daemon lock"))
        } else {
            None
        };

        let mut cfg = HybridMcpConfig::new(
            dir.path().to_path_buf(),
            AppChannel::Dev,
            McpAccessMode::ReadWrite,
        );
        cfg.ipc_timeout = Duration::from_millis(80);
        cfg.lock_retry_budget = Duration::from_millis(400);
        cfg.lock_retry_step = Duration::from_millis(25);
        let endpoint = cfg.ipc_endpoint();
        let name = endpoint.to_socket_name().expect("socket name");
        let listener = ListenerOptions::new()
            .name(name)
            .create_sync()
            .expect("bind");

        let attempts = Arc::new(AtomicUsize::new(0));
        let attempts_bg = Arc::clone(&attempts);
        let handle = std::thread::spawn(move || {
            for _ in 0..4 {
                if let Ok(stream) = listener.accept() {
                    let mut reader = BufReader::new(stream);
                    let mut auth_line = String::new();
                    if reader.read_line(&mut auth_line).unwrap_or(0) == 0 {
                        continue;
                    }
                    let ack = IpcAuthAck {
                        ok: true,
                        error: None,
                        protocol_version: IPC_PROTOCOL_VERSION,
                        app_version: "0.1.0".to_owned(),
                    };
                    if write_bounded_line(reader.get_mut(), &ack).is_err() {
                        continue;
                    }
                    let mut rpc_line = String::new();
                    if reader.read_line(&mut rpc_line).unwrap_or(0) > 0 {
                        attempts_bg.fetch_add(1, Ordering::SeqCst);
                    }
                    if stall_instead_of_drop {
                        std::thread::sleep(Duration::from_millis(220));
                    }
                    // Drop stream without sending RPC response.
                    break;
                }
            }
        });

        let backend = HybridMcpBackend::new(cfg);
        let err = backend
            .call_tool("archive_messages", json!({ "messageIds": ["msg-1"] }))
            .expect_err("post-dispatch IPC error must fail closed");

        assert_eq!(
            attempts.load(Ordering::SeqCst),
            1,
            "post-dispatch failure must execute exactly once without retry"
        );
        if stall_instead_of_drop {
            #[cfg(unix)]
            assert_eq!(err.code, "DAEMON_BUSY_OR_UNREACHABLE");
            // Windows Named Pipes return `ErrorKind::Unsupported` from
            // `set_recv_timeout`, so a stalled peer that closes without
            // replying fails closed as `DAEMON_IPC_ERROR` instead of timing out.
            #[cfg(not(unix))]
            assert!(
                matches!(
                    err.code.as_str(),
                    "DAEMON_BUSY_OR_UNREACHABLE" | "DAEMON_IPC_ERROR"
                ),
                "unexpected post-dispatch stall error code: {}",
                err.code
            );
        } else {
            assert_eq!(err.code, "DAEMON_IPC_ERROR");
        }

        // Verify zero offline fallback write happened.
        let ro_storage =
            Storage::open_read_only(&dir.path().join("tuulik.db")).expect("ro");
        assert_eq!(
            ro_storage
                .get_message_detail("msg-1")
                .expect("detail")
                .expect("msg")
                .folder_role,
            "inbox"
        );
        let audits = ro_storage
            .list_audit_logs(&tuulik_core::ListAuditLogsRequest::default())
            .expect("audits");
        assert!(
            audits.items.is_empty(),
            "post-dispatch failure must never fall back offline"
        );

        drop(held_lock);
        let _ = handle.join();
    }
}

#[test]
fn tuulik_cli_binary_version_help_and_mcp_stdio_roundtrip() {
    let bin = env!("CARGO_BIN_EXE_tuulik");

    let ver_out = Command::new(bin)
        .arg("--version")
        .output()
        .expect("--version");
    assert!(ver_out.status.success());
    let ver_str = String::from_utf8(ver_out.stdout).expect("utf8");
    assert!(ver_str.starts_with("tuulik "));

    let help_out = Command::new(bin).arg("--help").output().expect("--help");
    assert!(help_out.status.success());
    let help_str = String::from_utf8(help_out.stdout).expect("utf8");
    assert!(help_str.contains("tuulik <COMMAND>"));

    let dir = TempDir::new().expect("tempdir");
    seed_db_at(dir.path());

    let started = Instant::now();
    let mut child = Command::new(bin)
        .args([
            "mcp",
            "--read-only",
            "--data-dir",
            dir.path().to_str().expect("utf8 path"),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn tuulik mcp");

    {
        let mut stdin = child.stdin.take().expect("stdin");
        let frames = [
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" }),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": { "name": "search_messages", "arguments": { "query": "Quarterly" } }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": { "name": "archive_messages", "arguments": { "messageIds": ["msg-1"] } }
            }),
        ];
        for f in frames {
            writeln!(stdin, "{f}").expect("write stdin");
        }
    }

    let out = child.wait_with_output().expect("wait child");
    assert!(out.status.success());
    assert!(started.elapsed() < Duration::from_secs(5));

    let stdout = String::from_utf8(out.stdout).expect("stdout utf8");
    let resps: Vec<Value> = stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            serde_json::from_str::<Value>(l).expect("pure JSON-RPC stdout")
        })
        .collect();
    assert_eq!(resps.len(), 4);
    assert_eq!(resps[0]["result"]["protocolVersion"], PROTOCOL_VERSION);
    assert_eq!(
        resps[1]["result"]["tools"].as_array().expect("tools").len(),
        9
    );
    assert_eq!(resps[2]["result"]["structuredContent"]["totalReturned"], 1);
    assert_eq!(resps[3]["result"]["isError"], true);
    assert_eq!(resps[3]["result"]["code"], "READ_ONLY_MODE");
}

#[derive(Debug, Default)]
struct StubSendMailExecutor {
    calls: Arc<std::sync::Mutex<Vec<tuulik_core::SendMailRequest>>>,
    fail_with: Arc<std::sync::Mutex<Option<String>>>,
}

impl tuulik_daemon::SendMailExecutor for StubSendMailExecutor {
    fn send_mail(
        &self,
        _service: &tuulik_core::TuulikService,
        _sync_executor: &tuulik_daemon::sync_runner::LiveImapSyncExecutor,
        req: &tuulik_core::SendMailRequest,
    ) -> Result<tuulik_core::SendMailResponseDto, tuulik_core::CoreError> {
        self.calls.lock().expect("lock").push(req.clone());
        let failure = self.fail_with.lock().expect("lock").clone();
        if let Some(msg) = failure {
            return Err(tuulik_core::CoreError::Adapter(msg));
        }
        Ok(tuulik_core::SendMailResponseDto {
            sent: true,
            rfc_message_id: "<stub-sent-1@tuulik.test>".to_owned(),
            smtp_response: "250 OK".to_owned(),
            deleted_draft_id: None,
        })
    }
}

/// [TC-002] Approving an MCP `send_email` proposal executes SMTP delivery
/// outside `SQLite` locks, marks proposal `executed`, and records audit log.
#[test]
fn tc_002_approve_send_email_proposal_delivers_via_executor_and_audits() {
    let dir = TempDir::new().expect("tempdir");
    seed_db_at(dir.path());
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("open");
    let service = Arc::new(tuulik_core::TuulikService::new(
        storage,
        tuulik_core::PlatformAdapters::headless_default(),
        tuulik_core::BatchedApprovalPolicy::default(),
        tuulik_core::ServiceRuntimeInfo::default(),
    ));
    let stub = Arc::new(StubSendMailExecutor::default());
    let dispatcher = tuulik_daemon::IpcDispatcher::new(service.clone(), "tok")
        .with_send_mail_executor(stub.clone());

    let queued = dispatcher.call_mcp_tool(tuulik_daemon::IpcMcpCallRequest {
        name: "send_email".to_owned(),
        arguments: json!({
            "to": ["alice@example.com"],
            "cc": ["cc@example.com"],
            "subject": "Status Update",
            "bodyText": "All systems green.",
            "urgentInteractive": false
        }),
        read_only: false,
    });
    assert!(queued.ok, "queue failed: {:?}", queued.error);
    let proposal_id = queued
        .result
        .as_ref()
        .and_then(|v| v["proposalId"].as_str())
        .expect("proposalId")
        .to_owned();

    let resolved = dispatcher
        .resolve_approval_batch(&tuulik_core::ResolveApprovalBatchRequest {
            decisions: vec![tuulik_core::ApprovalDecisionDto {
                proposal_id,
                approved: true,
                reviewer_note: Some("lgtm".to_owned()),
            }],
        })
        .expect("resolve");
    assert_eq!(resolved.results.len(), 1);
    assert_eq!(
        resolved.results[0].status,
        tuulik_core::BatchApprovalResultStatus::Executed
    );

    let calls = stub.calls.lock().expect("lock");
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].account_id, "acc-1");
    assert_eq!(calls[0].to, vec!["alice@example.com"]);
    assert_eq!(calls[0].cc, vec!["cc@example.com"]);
    assert_eq!(calls[0].subject, "Status Update");
    assert_eq!(calls[0].body_text, "All systems green.");
    drop(calls);

    let logs = service
        .list_audit_logs(&tuulik_core::ListAuditLogsRequest {
            action: Some("send_email".to_owned()),
            ..tuulik_core::ListAuditLogsRequest::default()
        })
        .expect("audit logs");
    assert!(
        logs.items
            .iter()
            .any(|l| l.detail_json.contains("<stub-sent-1@tuulik.test>")),
        "expected send_email audit log containing rfcMessageId"
    );
}

/// [TC-005] `urgentInteractive = false` downgrades `send_email` to
/// `queuedForReview`; assistant A2UI `send_email` action routes through L3
/// approval queue and emits `ApprovalReviewRequested`.
#[test]
fn tc_005_send_email_downgrade_and_assistant_a2ui_action_routing() {
    let dir = TempDir::new().expect("tempdir");
    seed_db_at(dir.path());
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("open");
    let service = Arc::new(tuulik_core::TuulikService::new(
        storage,
        tuulik_core::PlatformAdapters::headless_default(),
        tuulik_core::BatchedApprovalPolicy::default(),
        tuulik_core::ServiceRuntimeInfo::default(),
    ));
    let bus = tuulik_daemon::sync_supervisor::DaemonEventBus::new(16);
    let mut rx = bus.subscribe();
    let runtime =
        tuulik_daemon::assistant::AssistantRuntime::new(service.clone(), bus);

    let queued = service
        .call_mcp_tool(
            McpAccessMode::ReadWrite,
            "send_email",
            json!({
                "to": ["bob@example.com"],
                "subject": "Queued",
                "bodyText": "Later",
                "urgentInteractive": false
            }),
            true,
        )
        .expect("queue send_email");
    assert_eq!(queued["status"], "queuedForReview");
    assert_eq!(queued["downgradedUrgentInteractive"], false);

    // Headless session (`gui_session_available = false`) downgrades
    // `urgentInteractive = true` to `queuedForReview`.
    let headless_queued = service
        .call_mcp_tool(
            McpAccessMode::ReadWrite,
            "send_email",
            json!({
                "to": ["bob@example.com"],
                "subject": "Headless Queued",
                "bodyText": "Later",
                "urgentInteractive": true
            }),
            false,
        )
        .expect("queue headless send_email");
    assert_eq!(headless_queued["status"], "queuedForReview");
    assert_eq!(headless_queued["downgradedUrgentInteractive"], true);

    let a2ui_res = runtime
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                surface_id: "surf-send-1".to_owned(),
                action_name: "send_email".to_owned(),
                assistant_message_id: None,
                context: json!({
                    "to": ["carol@example.com"],
                    "subject": "Draft via A2UI",
                    "bodyText": "Please review."
                }),
                confirmed_in_ui: false,
            },
        )
        .expect("a2ui send_email");
    assert_eq!(a2ui_res.status, "queued_for_approval");
    assert!(a2ui_res.approval_id.is_some());

    let ev = rx.try_recv().expect("ApprovalReviewRequested event");
    assert!(matches!(
        ev,
        tuulik_daemon::sync_supervisor::DaemonEvent::ApprovalReviewRequested { .. }
    ));
}

/// [TC-004] Rejecting `send_email` makes zero SMTP calls; SMTP delivery errors
/// keep proposal `pending_batch_review` and record `send_email:failed`.
#[test]
fn tc_004_reject_skips_smtp_and_executor_error_keeps_pending_with_audit() {
    let dir = TempDir::new().expect("tempdir");
    seed_db_at(dir.path());
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("open");
    let service = Arc::new(tuulik_core::TuulikService::new(
        storage,
        tuulik_core::PlatformAdapters::headless_default(),
        tuulik_core::BatchedApprovalPolicy::default(),
        tuulik_core::ServiceRuntimeInfo::default(),
    ));
    let stub = Arc::new(StubSendMailExecutor::default());
    let dispatcher = tuulik_daemon::IpcDispatcher::new(service.clone(), "tok")
        .with_send_mail_executor(stub.clone());

    let queue_one = |subject: &str| {
        let resp = dispatcher.call_mcp_tool(tuulik_daemon::IpcMcpCallRequest {
            name: "send_email".to_owned(),
            arguments: json!({
                "to": ["alice@example.com"],
                "subject": subject,
                "bodyText": "Body",
                "urgentInteractive": false
            }),
            read_only: false,
        });
        assert!(resp.ok, "queue failed: {:?}", resp.error);
        resp.result
            .as_ref()
            .and_then(|v| v["proposalId"].as_str())
            .expect("proposalId")
            .to_owned()
    };

    // 1. Rejecting does not invoke SendMailExecutor.
    let reject_id = queue_one("Reject Me");
    let rej_res = dispatcher
        .resolve_approval_batch(&tuulik_core::ResolveApprovalBatchRequest {
            decisions: vec![tuulik_core::ApprovalDecisionDto {
                proposal_id: reject_id.clone(),
                approved: false,
                reviewer_note: Some("no".to_owned()),
            }],
        })
        .expect("reject");
    assert_eq!(
        rej_res.results[0].status,
        tuulik_core::BatchApprovalResultStatus::Rejected
    );
    assert_eq!(stub.calls.lock().expect("lock").len(), 0);
    assert!(
        !service
            .list_pending_approvals()
            .expect("pending")
            .iter()
            .any(|p| p.id == reject_id)
    );

    // 2. Approving while SMTP returns Err keeps proposal pending_batch_review.
    *stub.fail_with.lock().expect("lock") =
        Some("smtp transient 421".to_owned());
    let retry_id = queue_one("Retry Me");
    let err_res = dispatcher
        .resolve_approval_batch(&tuulik_core::ResolveApprovalBatchRequest {
            decisions: vec![tuulik_core::ApprovalDecisionDto {
                proposal_id: retry_id.clone(),
                approved: true,
                reviewer_note: None,
            }],
        })
        .expect("approve failing");
    assert_eq!(
        err_res.results[0].status,
        tuulik_core::BatchApprovalResultStatus::Failed
    );
    assert_eq!(stub.calls.lock().expect("lock").len(), 1);
    assert!(
        service
            .list_pending_approvals()
            .expect("pending after err")
            .iter()
            .any(|p| p.id == retry_id),
        "failed send_email proposal must stay pending_batch_review for retry"
    );

    let logs = service
        .list_audit_logs(&tuulik_core::ListAuditLogsRequest {
            action: Some("send_email:failed".to_owned()),
            ..tuulik_core::ListAuditLogsRequest::default()
        })
        .expect("audit logs");
    assert!(
        logs.items.iter().any(|l| l.detail_json.contains(&retry_id)),
        "expected send_email:failed audit log for failed proposal"
    );
}

/// [TC-001] Confirmed A2UI `send_email` executes lock-free SMTP directly with
/// zero `approval_queue` row and zero `ApprovalReviewRequested` wake.
#[test]
fn tc_001_confirmed_a2ui_send_email_executes_directly_and_audits() {
    let dir = TempDir::new().expect("tempdir");
    seed_db_at(dir.path());
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("open");
    let service = Arc::new(tuulik_core::TuulikService::new(
        storage,
        tuulik_core::PlatformAdapters::headless_default(),
        tuulik_core::BatchedApprovalPolicy::default(),
        tuulik_core::ServiceRuntimeInfo::default(),
    ));
    let bus = tuulik_daemon::sync_supervisor::DaemonEventBus::new(16);
    let mut rx = bus.subscribe();
    let stub = Arc::new(StubSendMailExecutor::default());
    let runtime = Arc::new(tuulik_daemon::assistant::AssistantRuntime::new(
        service.clone(),
        bus.clone(),
    ));
    let dispatcher = tuulik_daemon::IpcDispatcher::new(service.clone(), "tok")
        .with_event_bus(bus)
        .with_assistant_runtime(runtime)
        .with_send_mail_executor(stub.clone());

    let res = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                surface_id: "surf-direct-send".to_owned(),
                action_name: "send_email".to_owned(),
                assistant_message_id: None,
                context: json!({
                    "to": ["alice@example.com"],
                    "subject": "Direct Send",
                    "bodyText": "Sent after explicit UI confirmation."
                }),
                confirmed_in_ui: true,
            },
        )
        .expect("direct send succeeds");
    assert_eq!(res.status, "executed");
    assert!(res.approval_id.is_none());
    assert_eq!(stub.calls.lock().expect("lock").len(), 1);
    assert!(
        service
            .list_pending_approvals()
            .expect("pending")
            .is_empty()
    );
    assert!(
        rx.try_recv().is_err(),
        "must not emit ApprovalReviewRequested"
    );

    let logs = service
        .list_audit_logs(&tuulik_core::ListAuditLogsRequest {
            action: Some("send_email".to_owned()),
            ..tuulik_core::ListAuditLogsRequest::default()
        })
        .expect("audit logs");
    assert!(logs.items.iter().any(|l| {
        l.actor == "user_assistant_confirm"
            && l.detail_json.contains("<stub-sent-1@tuulik.test>")
    }));
}

/// [TC-002] Multi-account email resolution and tolerant LLM field aliases
/// (`sendEmail`, single-string `to`, `null` `cc`/`bcc`, display-name address,
/// `body`, `from`).
#[test]
fn tc_002_send_email_normalizes_aliases_and_resolves_account_by_email() {
    let dir = TempDir::new().expect("tempdir");
    seed_db_at(dir.path());
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("open");
    storage
        .insert_account(&tuulik_core::NewAccount {
            id: "acc-2".to_owned(),
            email: "work@example.com".to_owned(),
            display_name: "Work".to_owned(),
            provider_id: "outlook".to_owned(),
            auth_mode: AuthMode::AppPassword,
            credential_ref: "cred-ref-2".to_owned(),
            imap_host: "imap.example.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.example.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: 1_760_000_001,
        })
        .expect("insert second account");

    let service = Arc::new(tuulik_core::TuulikService::new(
        storage,
        tuulik_core::PlatformAdapters::headless_default(),
        tuulik_core::BatchedApprovalPolicy::default(),
        tuulik_core::ServiceRuntimeInfo::default(),
    ));
    let summaries = tuulik_daemon::assistant::format_assistant_accounts_summary(
        &service.list_accounts().expect("accounts"),
    );
    let assembled = tuulik_core::build_assistant_context_prompt(
        &tuulik_core::AssistantContextInput {
            accounts_summary: &summaries,
            user_prompt: "send",
            ..tuulik_core::AssistantContextInput::default()
        },
    );
    assert!(assembled.system_prompt.contains("<user_accounts>"));
    assert!(assembled.system_prompt.contains("[accountId: acc-2]"));

    let stub = Arc::new(StubSendMailExecutor::default());
    let dispatcher = tuulik_daemon::IpcDispatcher::new(service, "tok")
        .with_send_mail_executor(stub.clone());

    let res = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                surface_id: "surf-alias".to_owned(),
                action_name: "sendEmail".to_owned(),
                assistant_message_id: None,
                context: json!({
                    "from": "WORK@EXAMPLE.COM",
                    "to": "Alice <alice@example.com>",
                    "cc": null,
                    "bcc": null,
                    "subject": "Aliased Subject",
                    "body": "Hello from body alias"
                }),
                confirmed_in_ui: true,
            },
        )
        .expect("aliased send_email succeeds");
    assert_eq!(res.status, "executed");
    let calls = stub.calls.lock().expect("lock");
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].account_id, "acc-2");
    assert_eq!(calls[0].to, vec!["alice@example.com"]);
    assert!(calls[0].cc.is_empty());
    assert!(calls[0].bcc.is_empty());
    assert_eq!(calls[0].body_text, "Hello from body alias");
    drop(calls);
}

/// [TC-003] `confirmed_in_ui = false` still queues approval; CRLF in display
/// name or subject is rejected; SMTP failure surfaces real error and logs
/// `send_email:failed`.
#[test]
fn tc_003_unconfirmed_queues_crlf_rejected_and_smtp_error_surfaces() {
    let dir = TempDir::new().expect("tempdir");
    seed_db_at(dir.path());
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("open");
    let service = Arc::new(tuulik_core::TuulikService::new(
        storage,
        tuulik_core::PlatformAdapters::headless_default(),
        tuulik_core::BatchedApprovalPolicy::default(),
        tuulik_core::ServiceRuntimeInfo::default(),
    ));
    let bus = tuulik_daemon::sync_supervisor::DaemonEventBus::new(16);
    let mut rx = bus.subscribe();
    let stub = Arc::new(StubSendMailExecutor::default());
    let runtime = Arc::new(tuulik_daemon::assistant::AssistantRuntime::new(
        service.clone(),
        bus.clone(),
    ));
    let dispatcher = tuulik_daemon::IpcDispatcher::new(service.clone(), "tok")
        .with_event_bus(bus)
        .with_assistant_runtime(runtime)
        .with_send_mail_executor(stub.clone());

    // 1. Unconfirmed button click still queues L3 approval.
    let queued = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                surface_id: "surf-unconf".to_owned(),
                action_name: "send_email".to_owned(),
                assistant_message_id: None,
                context: json!({
                    "to": ["bob@example.com"],
                    "subject": "Need Approval",
                    "bodyText": "Hi"
                }),
                confirmed_in_ui: false,
            },
        )
        .expect("queues approval");
    assert_eq!(queued.status, "queued_for_approval");
    assert_eq!(stub.calls.lock().expect("lock").len(), 0);
    assert!(matches!(
        rx.try_recv().expect("wake event"),
        tuulik_daemon::sync_supervisor::DaemonEvent::ApprovalReviewRequested { .. }
    ));

    // 2. CRLF inside RFC 5322 display name or subject is rejected.
    let crlf_to = dispatcher.execute_assistant_a2ui_action(
        &tuulik_core::ExecuteAssistantA2uiActionRequest {
            surface_id: "surf-crlf-1".to_owned(),
            action_name: "send_email".to_owned(),
            assistant_message_id: None,
            context: json!({
                "to": "Alice <a@b.com>\r\nBcc: evil@x.com",
                "subject": "Hi",
                "bodyText": "Body"
            }),
            confirmed_in_ui: true,
        },
    );
    assert!(crlf_to.is_err());

    let crlf_subj = dispatcher.execute_assistant_a2ui_action(
        &tuulik_core::ExecuteAssistantA2uiActionRequest {
            surface_id: "surf-crlf-2".to_owned(),
            action_name: "send_email".to_owned(),
            assistant_message_id: None,
            context: json!({
                "to": ["a@b.com"],
                "subject": "Hi\nInjected: 1",
                "bodyText": "Body"
            }),
            confirmed_in_ui: true,
        },
    );
    assert!(crlf_subj.is_err());
    assert_eq!(stub.calls.lock().expect("lock").len(), 0);

    // 3. SMTP failure returns real error and audits `send_email:failed`.
    *stub.fail_with.lock().expect("lock") =
        Some("smtp auth failed 535".to_owned());
    let fail_res = dispatcher.execute_assistant_a2ui_action(
        &tuulik_core::ExecuteAssistantA2uiActionRequest {
            surface_id: "surf-smtp-err".to_owned(),
            action_name: "send_email".to_owned(),
            assistant_message_id: None,
            context: json!({
                "to": ["bob@example.com"],
                "subject": "Fail Test",
                "bodyText": "Body"
            }),
            confirmed_in_ui: true,
        },
    );
    let err_msg = fail_res.expect_err("must surface smtp error").to_string();
    assert!(err_msg.contains("smtp auth failed 535"));
    let logs = service
        .list_audit_logs(&tuulik_core::ListAuditLogsRequest {
            action: Some("send_email:failed".to_owned()),
            ..tuulik_core::ListAuditLogsRequest::default()
        })
        .expect("audit logs");
    assert!(
        logs.items
            .iter()
            .any(|l| l.detail_json.contains("smtp auth failed 535"))
    );
}

/// [TC-004] Other L3 actions (`delete_category`) execute directly with
/// `confirmed_in_ui = true` and zero wake popup; `list_pending_approvals`
/// populates `payload_preview` for queued proposals.
#[test]
fn tc_004_confirmed_delete_category_and_approval_payload_preview() {
    let dir = TempDir::new().expect("tempdir");
    seed_db_at(dir.path());
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("open");
    storage
        .upsert_category(&tuulik_core::NewCategory {
            id: "tmp_cat".to_owned(),
            name: "Temp Cat".to_owned(),
            description_prompt: "temp".to_owned(),
            default_urgency: tuulik_core::Urgency::Digest,
            color_token: "slate".to_owned(),
            sort_order: 99,
            is_builtin: false,
        })
        .expect("insert category");
    let service = Arc::new(tuulik_core::TuulikService::new(
        storage,
        tuulik_core::PlatformAdapters::headless_default(),
        tuulik_core::BatchedApprovalPolicy::default(),
        tuulik_core::ServiceRuntimeInfo::default(),
    ));
    let bus = tuulik_daemon::sync_supervisor::DaemonEventBus::new(16);
    let mut rx = bus.subscribe();
    let runtime = Arc::new(tuulik_daemon::assistant::AssistantRuntime::new(
        service.clone(),
        bus.clone(),
    ));
    let dispatcher = tuulik_daemon::IpcDispatcher::new(service.clone(), "tok")
        .with_event_bus(bus)
        .with_assistant_runtime(runtime);

    // 1. Queued send_email exposes structured payload_preview.
    let queued = dispatcher.call_mcp_tool(tuulik_daemon::IpcMcpCallRequest {
        name: "send_email".to_owned(),
        arguments: json!({
            "to": ["preview@example.com"],
            "subject": "Preview Subject",
            "bodyText": "Preview body text",
            "urgentInteractive": false
        }),
        read_only: false,
    });
    assert!(queued.ok);
    let pending = service.list_pending_approvals().expect("pending");
    assert_eq!(pending.len(), 1);
    let preview = pending[0]
        .payload_preview
        .as_ref()
        .expect("payloadPreview must be populated");
    assert_eq!(preview["subject"], "Preview Subject");
    assert_eq!(preview["to"][0], "preview@example.com");
    assert_eq!(preview["bodyPreview"], "Preview body text");

    // 2. Confirmed delete_category executes directly without waking modal.
    let del_res = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                surface_id: "surf-del-cat".to_owned(),
                action_name: "delete_category".to_owned(),
                assistant_message_id: None,
                context: json!({ "categoryId": "tmp_cat" }),
                confirmed_in_ui: true,
            },
        )
        .expect("confirmed delete_category");
    assert_eq!(del_res.status, "executed");
    assert!(
        rx.try_recv().is_err(),
        "must not emit ApprovalReviewRequested"
    );
    assert!(
        !service
            .list_categories()
            .expect("categories")
            .iter()
            .any(|c| c.id == "tmp_cat"),
        "confirmed delete_category must remove tmp_cat"
    );
    assert_eq!(
        service.list_pending_approvals().expect("pending").len(),
        1,
        "only the earlier queued send_email proposal should remain pending"
    );
}

fn seed_assistant_surface_message(
    service: &tuulik_core::TuulikService,
    thread_id: &str,
    msg_id: &str,
    surface_id: &str,
) {
    let _ = service
        .insert_assistant_message(
            msg_id,
            thread_id,
            tuulik_core::AssistantMessageRole::Assistant,
            "",
            &[tuulik_core::AssistantBlockDto::A2uiSurface {
                surface_id: surface_id.to_owned(),
                messages: vec![json!({
                    "version": "1.0",
                    "createSurface": {
                        "surfaceId": surface_id,
                        "catalogId": tuulik_core::A2UI_TUULIK_CATALOG_ID,
                    }
                })],
                action_state: None,
            }],
            tuulik_core::AssistantTurnStatus::Completed,
            None,
            None,
        )
        .expect("insert assistant surface message");
}

fn surface_action_state_of(
    service: &tuulik_core::TuulikService,
    thread_id: &str,
    msg_id: &str,
    surface_id: &str,
) -> Option<tuulik_core::A2uiSurfaceActionStateDto> {
    let detail = service
        .get_assistant_thread(thread_id)
        .expect("get assistant thread");
    detail
        .messages
        .into_iter()
        .find(|m| m.id == msg_id)
        .and_then(|m| {
            m.blocks.into_iter().find_map(|b| match b {
                tuulik_core::AssistantBlockDto::A2uiSurface {
                    surface_id: sid,
                    action_state,
                    ..
                } if sid == surface_id => action_state,
                _ => None,
            })
        })
}

/// [TC-001] [TC-002] Persisted terminal state after confirmed `send_email`
/// blocks repeat execution (even with tampered action/payload) without extra
/// SMTP sends or duplicate audit logs.
#[test]
fn tc_001_tc_002_a2ui_send_email_persists_state_and_blocks_repeat() {
    let dir = TempDir::new().expect("tempdir");
    seed_db_at(dir.path());
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("open");
    let service = Arc::new(tuulik_core::TuulikService::new(
        storage,
        tuulik_core::PlatformAdapters::headless_default(),
        tuulik_core::BatchedApprovalPolicy::default(),
        tuulik_core::ServiceRuntimeInfo::default(),
    ));
    let thread = service
        .create_assistant_thread(&tuulik_core::CreateAssistantThreadRequest {
            title: Some("state-test".to_owned()),
            ..tuulik_core::CreateAssistantThreadRequest::default()
        })
        .expect("create thread");
    seed_assistant_surface_message(
        &service,
        &thread.id,
        "amsg-send-1",
        "send_email_confirm",
    );

    let stub = Arc::new(StubSendMailExecutor::default());
    let dispatcher = tuulik_daemon::IpcDispatcher::new(service.clone(), "tok")
        .with_send_mail_executor(stub.clone());

    let first = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: Some("amsg-send-1".to_owned()),
                surface_id: "send_email_confirm".to_owned(),
                action_name: "send_email".to_owned(),
                context: json!({
                    "to": ["alice@example.com"],
                    "subject": "Once Only",
                    "bodyText": "Send exactly once."
                }),
                confirmed_in_ui: true,
            },
        )
        .expect("first send succeeds");
    assert_eq!(first.status, "executed");
    assert!(!first.already_executed);
    assert_eq!(stub.calls.lock().expect("lock").len(), 1);

    let persisted = surface_action_state_of(
        &service,
        &thread.id,
        "amsg-send-1",
        "send_email_confirm",
    )
    .expect("TC-001: actionState must be persisted in blocks_json");
    assert_eq!(persisted.status, "executed");
    assert_eq!(persisted.action_name, "send_email");
    assert_eq!(persisted.message, first.message);
    assert!(!persisted.undone);
    assert!(persisted.undo_token.is_none());

    let audit_before = service
        .list_audit_logs(&tuulik_core::ListAuditLogsRequest {
            action: Some("send_email".to_owned()),
            ..tuulik_core::ListAuditLogsRequest::default()
        })
        .expect("audit logs before")
        .items
        .len();

    // [TC-002] Repeat call with tampered actionName/recipient is blocked.
    let second = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: Some("amsg-send-1".to_owned()),
                surface_id: "send_email_confirm".to_owned(),
                action_name: "archive_messages".to_owned(),
                context: json!({ "messageIds": ["msg-1"] }),
                confirmed_in_ui: true,
            },
        )
        .expect("repeat call returns idempotent ok");
    assert!(second.already_executed);
    assert_eq!(second.status, "executed");
    assert_eq!(second.message, first.message);
    assert_eq!(stub.calls.lock().expect("lock").len(), 1);

    let audit_after = service
        .list_audit_logs(&tuulik_core::ListAuditLogsRequest {
            action: Some("send_email".to_owned()),
            ..tuulik_core::ListAuditLogsRequest::default()
        })
        .expect("audit logs after")
        .items
        .len();
    assert_eq!(audit_after, audit_before);
}

/// [TC-003] Multiple assistant messages reusing the same `surfaceId` are
/// isolated by `assistantMessageId`.
#[test]
fn tc_003_same_surface_id_isolated_by_assistant_message_id() {
    let dir = TempDir::new().expect("tempdir");
    seed_db_at(dir.path());
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("open");
    let service = Arc::new(tuulik_core::TuulikService::new(
        storage,
        tuulik_core::PlatformAdapters::headless_default(),
        tuulik_core::BatchedApprovalPolicy::default(),
        tuulik_core::ServiceRuntimeInfo::default(),
    ));
    let thread = service
        .create_assistant_thread(&tuulik_core::CreateAssistantThreadRequest {
            title: Some("multi-turn".to_owned()),
            ..tuulik_core::CreateAssistantThreadRequest::default()
        })
        .expect("create thread");
    seed_assistant_surface_message(
        &service,
        &thread.id,
        "amsg-1",
        "send_email_confirm",
    );
    seed_assistant_surface_message(
        &service,
        &thread.id,
        "amsg-2",
        "send_email_confirm",
    );

    let stub = Arc::new(StubSendMailExecutor::default());
    let dispatcher = tuulik_daemon::IpcDispatcher::new(service.clone(), "tok")
        .with_send_mail_executor(stub.clone());

    let res1 = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: Some("amsg-1".to_owned()),
                surface_id: "send_email_confirm".to_owned(),
                action_name: "send_email".to_owned(),
                context: json!({
                    "to": ["one@example.com"],
                    "subject": "First",
                    "bodyText": "First body"
                }),
                confirmed_in_ui: true,
            },
        )
        .expect("first message send");
    assert!(!res1.already_executed);
    assert!(
        surface_action_state_of(
            &service,
            &thread.id,
            "amsg-1",
            "send_email_confirm"
        )
        .is_some()
    );
    assert!(
        surface_action_state_of(
            &service,
            &thread.id,
            "amsg-2",
            "send_email_confirm"
        )
        .is_none()
    );

    let res2 = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: Some("amsg-2".to_owned()),
                surface_id: "send_email_confirm".to_owned(),
                action_name: "send_email".to_owned(),
                context: json!({
                    "to": ["two@example.com"],
                    "subject": "Second",
                    "bodyText": "Second body"
                }),
                confirmed_in_ui: true,
            },
        )
        .expect("second message send");
    assert!(!res2.already_executed);
    assert_eq!(stub.calls.lock().expect("lock").len(), 2);
}

/// [TC-004] Undoable L2 action persists `undoToken`, blocks duplicate submit,
/// flips `undone=true` atomically on `undo_audit_action`, and allows re-run.
#[test]
fn tc_004_undo_marks_surface_undone_and_allows_reexecute() {
    let dir = TempDir::new().expect("tempdir");
    seed_db_at(dir.path());
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("open");
    let service = Arc::new(tuulik_core::TuulikService::new(
        storage,
        tuulik_core::PlatformAdapters::headless_default(),
        tuulik_core::BatchedApprovalPolicy::default(),
        tuulik_core::ServiceRuntimeInfo::default(),
    ));
    let thread = service
        .create_assistant_thread(&tuulik_core::CreateAssistantThreadRequest {
            title: Some("undo-test".to_owned()),
            ..tuulik_core::CreateAssistantThreadRequest::default()
        })
        .expect("create thread");
    seed_assistant_surface_message(&service, &thread.id, "amsg-arch", "s-arch");

    let bus = tuulik_daemon::sync_supervisor::DaemonEventBus::new(16);
    let runtime = Arc::new(tuulik_daemon::assistant::AssistantRuntime::new(
        service.clone(),
        bus.clone(),
    ));
    let dispatcher = tuulik_daemon::IpcDispatcher::new(service.clone(), "tok")
        .with_event_bus(bus)
        .with_assistant_runtime(runtime);

    let first = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: Some("amsg-arch".to_owned()),
                surface_id: "s-arch".to_owned(),
                action_name: "archive_messages".to_owned(),
                context: json!({ "messageIds": ["msg-1"] }),
                confirmed_in_ui: true,
            },
        )
        .expect("first archive");
    assert_eq!(first.status, "executed");
    let token_1 = first.undo_token.expect("first undo token");

    let dup = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: Some("amsg-arch".to_owned()),
                surface_id: "s-arch".to_owned(),
                action_name: "archive_messages".to_owned(),
                context: json!({ "messageIds": ["msg-1"] }),
                confirmed_in_ui: true,
            },
        )
        .expect("dup archive");
    assert!(dup.already_executed);
    assert_eq!(dup.undo_token.as_deref(), Some(token_1.as_str()));

    service.undo_audit_action(&token_1).expect("undo first");
    let undone_state =
        surface_action_state_of(&service, &thread.id, "amsg-arch", "s-arch")
            .expect("state exists after undo");
    assert!(undone_state.undone);
    assert_eq!(undone_state.message, "已撤销操作");

    let second = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: Some("amsg-arch".to_owned()),
                surface_id: "s-arch".to_owned(),
                action_name: "archive_messages".to_owned(),
                context: json!({ "messageIds": ["msg-1"] }),
                confirmed_in_ui: true,
            },
        )
        .expect("re-execute after undo");
    assert!(!second.already_executed);
    let token_2 = second.undo_token.expect("second undo token");
    assert_ne!(token_2, token_1);
    let reexec_state =
        surface_action_state_of(&service, &thread.id, "amsg-arch", "s-arch")
            .expect("state after re-execute");
    assert!(!reexec_state.undone);
    assert_eq!(reexec_state.undo_token.as_deref(), Some(token_2.as_str()));
}

/// [TC-006] Failed execution must NOT persist terminal state; retry succeeds.
#[test]
fn tc_006_failed_action_does_not_persist_terminal_state() {
    let dir = TempDir::new().expect("tempdir");
    seed_db_at(dir.path());
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("open");
    let service = Arc::new(tuulik_core::TuulikService::new(
        storage,
        tuulik_core::PlatformAdapters::headless_default(),
        tuulik_core::BatchedApprovalPolicy::default(),
        tuulik_core::ServiceRuntimeInfo::default(),
    ));
    let thread = service
        .create_assistant_thread(&tuulik_core::CreateAssistantThreadRequest {
            title: Some("fail-retry".to_owned()),
            ..tuulik_core::CreateAssistantThreadRequest::default()
        })
        .expect("create thread");
    seed_assistant_surface_message(&service, &thread.id, "amsg-fail", "s-fail");

    let stub = Arc::new(StubSendMailExecutor::default());
    *stub.fail_with.lock().expect("lock") = Some("smtp timeout".to_owned());
    let dispatcher = tuulik_daemon::IpcDispatcher::new(service.clone(), "tok")
        .with_send_mail_executor(stub.clone());

    let err = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: Some("amsg-fail".to_owned()),
                surface_id: "s-fail".to_owned(),
                action_name: "send_email".to_owned(),
                context: json!({
                    "to": ["alice@example.com"],
                    "subject": "Retry",
                    "bodyText": "Body"
                }),
                confirmed_in_ui: true,
            },
        )
        .expect_err("must fail");
    assert!(err.to_string().contains("smtp timeout"));
    assert!(
        surface_action_state_of(&service, &thread.id, "amsg-fail", "s-fail")
            .is_none()
    );

    *stub.fail_with.lock().expect("lock") = None;
    let ok = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: Some("amsg-fail".to_owned()),
                surface_id: "s-fail".to_owned(),
                action_name: "send_email".to_owned(),
                context: json!({
                    "to": ["alice@example.com"],
                    "subject": "Retry",
                    "bodyText": "Body"
                }),
                confirmed_in_ui: true,
            },
        )
        .expect("retry succeeds");
    assert!(!ok.already_executed);
    assert_eq!(ok.status, "executed");
    // Stub records every attempted call (1 failed + 1 succeeded); verify via
    // audit logs that exactly 1 send_email succeeded and 1 failed.
    assert_eq!(stub.calls.lock().expect("lock").len(), 2);
    let succeeded_audits = service
        .list_audit_logs(&tuulik_core::ListAuditLogsRequest {
            action: Some("send_email".to_owned()),
            ..tuulik_core::ListAuditLogsRequest::default()
        })
        .expect("succeeded audits")
        .items
        .len();
    let failed_audits = service
        .list_audit_logs(&tuulik_core::ListAuditLogsRequest {
            action: Some("send_email:failed".to_owned()),
            ..tuulik_core::ListAuditLogsRequest::default()
        })
        .expect("failed audits")
        .items
        .len();
    assert_eq!(succeeded_audits, 1);
    assert_eq!(failed_audits, 1);
    assert!(
        surface_action_state_of(&service, &thread.id, "amsg-fail", "s-fail")
            .is_some()
    );
}

/// [TC-008] Backward compatibility: legacy `blocks_json` without `actionState`
/// deserializes to `None`, and requests omitting `assistantMessageId` match
/// the latest active message containing `surfaceId`.
#[test]
fn tc_008_legacy_blocks_json_and_missing_message_id_fallback() {
    let legacy_json = json!([
        {
            "type": "a2uiSurface",
            "surfaceId": "surf-legacy",
            "messages": []
        }
    ]);
    let parsed: Vec<tuulik_core::AssistantBlockDto> =
        serde_json::from_value(legacy_json).expect("deserialize legacy block");
    assert!(matches!(
        parsed.first(),
        Some(tuulik_core::AssistantBlockDto::A2uiSurface {
            surface_id,
            action_state: None,
            ..
        }) if surface_id == "surf-legacy"
    ));

    let dir = TempDir::new().expect("tempdir");
    seed_db_at(dir.path());
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("open");
    let service = Arc::new(tuulik_core::TuulikService::new(
        storage,
        tuulik_core::PlatformAdapters::headless_default(),
        tuulik_core::BatchedApprovalPolicy::default(),
        tuulik_core::ServiceRuntimeInfo::default(),
    ));
    let thread = service
        .create_assistant_thread(&tuulik_core::CreateAssistantThreadRequest {
            title: Some("legacy".to_owned()),
            ..tuulik_core::CreateAssistantThreadRequest::default()
        })
        .expect("create thread");
    seed_assistant_surface_message(
        &service,
        &thread.id,
        "amsg-legacy",
        "surf-legacy",
    );

    let stub = Arc::new(StubSendMailExecutor::default());
    let dispatcher = tuulik_daemon::IpcDispatcher::new(service.clone(), "tok")
        .with_send_mail_executor(stub.clone());

    let first = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: None,
                surface_id: "surf-legacy".to_owned(),
                action_name: "send_email".to_owned(),
                context: json!({
                    "to": ["legacy@example.com"],
                    "subject": "Legacy",
                    "bodyText": "Body"
                }),
                confirmed_in_ui: true,
            },
        )
        .expect("first legacy call");
    assert!(!first.already_executed);
    assert!(
        surface_action_state_of(
            &service,
            &thread.id,
            "amsg-legacy",
            "surf-legacy"
        )
        .is_some()
    );

    let second = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: None,
                surface_id: "surf-legacy".to_owned(),
                action_name: "send_email".to_owned(),
                context: json!({
                    "to": ["legacy@example.com"],
                    "subject": "Legacy",
                    "bodyText": "Body"
                }),
                confirmed_in_ui: true,
            },
        )
        .expect("second legacy call");
    assert!(second.already_executed);
    assert_eq!(stub.calls.lock().expect("lock").len(), 1);
}

#[derive(Debug)]
struct BarrierSendMailExecutor {
    entered: Arc<std::sync::Barrier>,
    release: Arc<std::sync::Barrier>,
    calls: Arc<AtomicUsize>,
}

impl tuulik_daemon::SendMailExecutor for BarrierSendMailExecutor {
    fn send_mail(
        &self,
        _service: &tuulik_core::TuulikService,
        _sync_executor: &tuulik_daemon::sync_runner::LiveImapSyncExecutor,
        _req: &tuulik_core::SendMailRequest,
    ) -> Result<tuulik_core::SendMailResponseDto, tuulik_core::CoreError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.entered.wait();
        self.release.wait();
        Ok(tuulik_core::SendMailResponseDto {
            sent: true,
            rfc_message_id: "<barrier-sent-1@tuulik.test>".to_owned(),
            smtp_response: "250 OK".to_owned(),
            deleted_draft_id: None,
        })
    }
}

/// [TC-009][HOLDOUT] Concurrent duplicate submit is rejected by
/// `in_flight_a2ui_surfaces` (`CoreError::Conflict`), and unconfirmed L3
/// `queued_for_approval` persists and blocks duplicate approval enqueue.
#[test]
fn tc_009_holdout_concurrent_in_flight_guard_and_queued_approval_idempotency() {
    let dir = TempDir::new().expect("tempdir");
    seed_db_at(dir.path());
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("open");
    let service = Arc::new(tuulik_core::TuulikService::new(
        storage,
        tuulik_core::PlatformAdapters::headless_default(),
        tuulik_core::BatchedApprovalPolicy::default(),
        tuulik_core::ServiceRuntimeInfo::default(),
    ));
    let thread = service
        .create_assistant_thread(&tuulik_core::CreateAssistantThreadRequest {
            title: Some("holdout-race".to_owned()),
            ..tuulik_core::CreateAssistantThreadRequest::default()
        })
        .expect("create thread");
    seed_assistant_surface_message(&service, &thread.id, "amsg-race", "s-race");
    seed_assistant_surface_message(
        &service,
        &thread.id,
        "amsg-expunge",
        "s-expunge",
    );

    let entered = Arc::new(std::sync::Barrier::new(2));
    let release = Arc::new(std::sync::Barrier::new(2));
    let calls = Arc::new(AtomicUsize::new(0));
    let barrier_exec = Arc::new(BarrierSendMailExecutor {
        entered: entered.clone(),
        release: release.clone(),
        calls: calls.clone(),
    });
    let bus = tuulik_daemon::sync_supervisor::DaemonEventBus::new(16);
    let runtime = Arc::new(tuulik_daemon::assistant::AssistantRuntime::new(
        service.clone(),
        bus.clone(),
    ));
    let dispatcher = Arc::new(
        tuulik_daemon::IpcDispatcher::new(service.clone(), "tok")
            .with_event_bus(bus)
            .with_assistant_runtime(runtime)
            .with_send_mail_executor(barrier_exec),
    );

    let disp_bg = dispatcher.clone();
    let worker = std::thread::spawn(move || {
        disp_bg.execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: Some("amsg-race".to_owned()),
                surface_id: "s-race".to_owned(),
                action_name: "send_email".to_owned(),
                context: json!({
                    "to": ["race@example.com"],
                    "subject": "Race",
                    "bodyText": "Race body"
                }),
                confirmed_in_ui: true,
            },
        )
    });

    // Wait until call #1 is guaranteed inside `send_mail`.
    entered.wait();

    let concurrent_err = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: Some("amsg-race".to_owned()),
                surface_id: "s-race".to_owned(),
                action_name: "send_email".to_owned(),
                context: json!({
                    "to": ["race@example.com"],
                    "subject": "Race",
                    "bodyText": "Race body"
                }),
                confirmed_in_ui: true,
            },
        )
        .expect_err("concurrent duplicate must be rejected");
    assert!(
        matches!(concurrent_err, tuulik_core::CoreError::Conflict(_)),
        "expected Conflict, got {concurrent_err:?}"
    );

    release.wait();
    let first = worker
        .join()
        .expect("join worker")
        .expect("first send succeeds");
    assert_eq!(first.status, "executed");
    assert!(!first.already_executed);
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // Part 2: unconfirmed L3 `expunge_messages` queues once and returns
    // `already_executed = true` on repeat without creating a second approval.
    let q1 = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: Some("amsg-expunge".to_owned()),
                surface_id: "s-expunge".to_owned(),
                action_name: "expunge_messages".to_owned(),
                context: json!({ "messageIds": ["msg-1"], "reason": "cleanup" }),
                confirmed_in_ui: false,
            },
        )
        .expect("first expunge enqueue");
    assert_eq!(q1.status, "queued_for_approval");
    assert!(!q1.already_executed);
    let approval_id = q1.approval_id.expect("approval id");

    let persisted = surface_action_state_of(
        &service,
        &thread.id,
        "amsg-expunge",
        "s-expunge",
    )
    .expect("queued state persisted");
    assert_eq!(persisted.status, "queued_for_approval");
    assert_eq!(persisted.approval_id.as_deref(), Some(approval_id.as_str()));

    let q2 = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: Some("amsg-expunge".to_owned()),
                surface_id: "s-expunge".to_owned(),
                action_name: "expunge_messages".to_owned(),
                context: json!({ "messageIds": ["msg-1"], "reason": "cleanup" }),
                confirmed_in_ui: false,
            },
        )
        .expect("repeat expunge enqueue returns idempotent ok");
    assert!(q2.already_executed);
    assert_eq!(q2.status, "queued_for_approval");
    assert_eq!(q2.approval_id.as_deref(), Some(approval_id.as_str()));
    assert_eq!(
        service.list_pending_approvals().expect("pending").len(),
        1,
        "approval_queue must contain only one pending item"
    );
}

#[test]
fn a2ui_action_result_messages_use_natural_chinese() {
    let dir = TempDir::new().expect("tempdir");
    seed_db_at(dir.path());
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("open");
    storage
        .upsert_message_record(&NewMessageRecord {
            id: "msg-bulk-1".to_owned(),
            account_id: "acc-1".to_owned(),
            remote_uid: 99,
            thread_id: "thr-bulk-1".to_owned(),
            rfc_message_id: None,
            reply_to_email: None,
            in_reply_to: None,
            references_header: None,
            from_name: None,
            from_email: "promo@shop.test".to_owned(),
            from_domain: "shop.test".to_owned(),
            to_emails: vec![],
            cc_emails: vec![],
            subject: "Bulk trash test".to_owned(),
            snippet: "Body".to_owned(),
            body_text: "Body".to_owned(),
            body_html: None,
            attachments: vec![],
            list_id: None,
            list_unsubscribe: None,
            list_unsub_post: None,
            folder_role: Some(FolderRole::Inbox),
            remote_msg_id: None,
            body_truncated: false,
            category_id: "promo".to_owned(),
            urgency: Urgency::Digest,
            triage_source: TriageSource::L1Decision,
            is_read: false,
            is_starred: false,
            received_at: 1_760_000_001,
        })
        .expect("seed msg-bulk-1");
    storage
        .set_message_remote_location("msg-bulk-1", "INBOX", Some(99), true)
        .expect("set remote location");
    let service = Arc::new(tuulik_core::TuulikService::new(
        storage,
        tuulik_core::PlatformAdapters::headless_default(),
        tuulik_core::BatchedApprovalPolicy::default(),
        tuulik_core::ServiceRuntimeInfo::default(),
    ));
    let bus = tuulik_daemon::sync_supervisor::DaemonEventBus::new(16);
    let runtime = Arc::new(tuulik_daemon::assistant::AssistantRuntime::new(
        service.clone(),
        bus.clone(),
    ));
    let dispatcher = tuulik_daemon::IpcDispatcher::new(service, "tok")
        .with_event_bus(bus)
        .with_assistant_runtime(runtime);

    let archive = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: None,
                surface_id: "surf-cn-archive".to_owned(),
                action_name: "archive_messages".to_owned(),
                context: json!({ "messageIds": ["msg-1"] }),
                confirmed_in_ui: true,
            },
        )
        .expect("archive_messages succeeds");
    assert_eq!(archive.message, "已归档 1 封邮件");

    let rule = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: None,
                surface_id: "surf-cn-rule".to_owned(),
                action_name: "rule_apply".to_owned(),
                context: json!({
                    "matchType": "domain",
                    "matchValue": "example.com",
                    "targetCategoryId": "work",
                    "urgency": "digest",
                }),
                confirmed_in_ui: true,
            },
        )
        .expect("rule_apply succeeds");
    assert_eq!(rule.message, "已应用分类规则");

    let bulk_trash = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: None,
                surface_id: "surf-cn-bulk-trash".to_owned(),
                action_name: "bulk_cross_category_delete".to_owned(),
                context: json!({
                    "action": "trash",
                    "messageIds": ["msg-bulk-1"],
                    "reason": "清理测试邮件",
                }),
                confirmed_in_ui: true,
            },
        )
        .expect("bulk_cross_category_delete trash succeeds");
    assert_eq!(bulk_trash.message, "已将 1 封邮件移入回收站");
}

#[derive(Debug, Default)]
struct DirectStubUnsubscribeExecutor {
    calls: std::sync::Mutex<Vec<String>>,
}

impl tuulik_daemon::ipc::UnsubscribeExecutor for DirectStubUnsubscribeExecutor {
    fn unsubscribe(
        &self,
        info: &tuulik_core::MessageUnsubscribeInfo,
    ) -> tuulik_core::UnsubscribeSenderResponseDto {
        self.calls
            .lock()
            .expect("lock")
            .push(info.message_id.clone());
        tuulik_core::UnsubscribeSenderResponseDto {
            status: tuulik_core::UnsubscribeStatus::Unsubscribed,
            method: tuulik_core::UnsubscribeMethod::Rfc8058OneClick,
            target: Some("https://unsub.example.com/one-click".to_owned()),
            message: "已退订".to_owned(),
        }
    }
}

fn seed_verified_msg(
    storage: &Storage,
    id: &str,
    uid: u32,
    category_id: &str,
    starred: bool,
    verified_uid: bool,
) {
    storage
        .upsert_message_record(&NewMessageRecord {
            id: id.to_owned(),
            account_id: "acc-1".to_owned(),
            remote_uid: i64::from(uid),
            thread_id: format!("thr-{id}"),
            rfc_message_id: None,
            reply_to_email: None,
            in_reply_to: None,
            references_header: None,
            from_name: None,
            from_email: "news@shop.test".to_owned(),
            from_domain: "shop.test".to_owned(),
            to_emails: vec![],
            cc_emails: vec![],
            subject: format!("Subject {id}"),
            snippet: "Body".to_owned(),
            body_text: "Body".to_owned(),
            body_html: None,
            attachments: vec![],
            list_id: None,
            list_unsubscribe: Some(
                "<https://unsub.example.com/one-click>".to_owned(),
            ),
            list_unsub_post: Some("List-Unsubscribe=One-Click".to_owned()),
            folder_role: Some(FolderRole::Inbox),
            remote_msg_id: None,
            body_truncated: false,
            category_id: category_id.to_owned(),
            urgency: Urgency::Digest,
            triage_source: TriageSource::L1Decision,
            is_read: false,
            is_starred: starred,
            received_at: 1_760_000_000 + i64::from(uid),
        })
        .expect("seed verified msg");
    storage
        .set_message_remote_location(id, "INBOX", Some(uid), verified_uid)
        .expect("set remote location");
}

/// [TC-005] Confirmed A2UI cleanup & bulk delete actions execute directly via
/// native business RPCs with zero `approval_queue` inserts, zero
/// `ApprovalReviewRequested` wakes, `actor == "user_assistant_confirm"`, and
/// reversible `undoToken` support.
#[test]
fn tc_005_confirmed_a2ui_cleanup_actions_use_direct_rpc_without_approvals() {
    let dir = TempDir::new().expect("tempdir");
    seed_db_at(dir.path());
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("open");
    seed_verified_msg(&storage, "msg-arch", 101, "promo", false, true);
    seed_verified_msg(&storage, "msg-trash", 102, "promo", false, true);
    seed_verified_msg(&storage, "msg-exp", 103, "promo", false, true);
    seed_verified_msg(&storage, "msg-bulk-t", 104, "promo", false, true);
    seed_verified_msg(&storage, "msg-bulk-e", 105, "work", false, true);

    let service = Arc::new(tuulik_core::TuulikService::new(
        storage,
        tuulik_core::PlatformAdapters::headless_default(),
        tuulik_core::BatchedApprovalPolicy::default(),
        tuulik_core::ServiceRuntimeInfo::default(),
    ));
    let bus = tuulik_daemon::sync_supervisor::DaemonEventBus::new(16);
    let mut rx = bus.subscribe();
    let dispatcher = tuulik_daemon::IpcDispatcher::new(service.clone(), "tok")
        .with_event_bus(bus);

    let arch = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: None,
                surface_id: "s-tc005-arch".to_owned(),
                action_name: "archive_messages".to_owned(),
                context: json!({ "messageIds": ["msg-arch"] }),
                confirmed_in_ui: true,
            },
        )
        .expect("archive");
    assert_eq!(arch.status, "executed");
    let arch_undo = arch.undo_token.expect("archive undo token");
    assert_eq!(arch.message, "已归档 1 封邮件");
    service.undo_audit_action(&arch_undo).expect("undo archive");
    assert_eq!(
        service
            .get_message_detail("msg-arch")
            .expect("detail")
            .folder_role,
        "inbox"
    );

    let trash = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: None,
                surface_id: "s-tc005-trash".to_owned(),
                action_name: "trash_messages".to_owned(),
                context: json!({ "messageIds": ["msg-trash"] }),
                confirmed_in_ui: true,
            },
        )
        .expect("trash");
    assert_eq!(trash.status, "executed");
    let trash_undo = trash.undo_token.expect("trash undo token");
    assert_eq!(trash.message, "已将 1 封邮件移入回收站");
    assert!(
        service
            .list_mutations(Some("acc-1"))
            .expect("list mutations before undo")
            .iter()
            .any(|m| {
                m.action == tuulik_core::MutationAction::Trash
                    && m.message_ids.contains(&"msg-trash".to_owned())
            }),
        "expected Trash mutation for msg-trash before undo"
    );
    service.undo_audit_action(&trash_undo).expect("undo trash");
    assert_eq!(
        service
            .get_message_detail("msg-trash")
            .expect("detail")
            .folder_role,
        "inbox"
    );

    let exp = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: None,
                surface_id: "s-tc005-exp".to_owned(),
                action_name: "expunge_messages".to_owned(),
                context: json!({ "messageIds": ["msg-exp"] }),
                confirmed_in_ui: true,
            },
        )
        .expect("expunge");
    assert_eq!(exp.status, "executed");
    assert_eq!(exp.message, "已彻底删除 1 封邮件");
    assert!(matches!(
        service.get_message_detail("msg-exp"),
        Err(tuulik_core::CoreError::NotFound(_))
    ));

    let bulk_t = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: None,
                surface_id: "s-tc005-bt".to_owned(),
                action_name: "bulk_cross_category_delete".to_owned(),
                context: json!({ "action": "trash", "messageIds": ["msg-bulk-t"] }),
                confirmed_in_ui: true,
            },
        )
        .expect("bulk trash");
    assert_eq!(bulk_t.status, "executed");
    assert!(bulk_t.undo_token.is_some());
    assert_eq!(bulk_t.message, "已将 1 封邮件移入回收站");

    let bulk_e = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: None,
                surface_id: "s-tc005-be".to_owned(),
                action_name: "bulk_cross_category_delete".to_owned(),
                context: json!({ "action": "expunge", "messageIds": ["msg-bulk-e"] }),
                confirmed_in_ui: true,
            },
        )
        .expect("bulk expunge");
    assert_eq!(bulk_e.status, "executed");
    assert_eq!(bulk_e.message, "已彻底删除 1 封邮件");

    let mutations = service
        .list_mutations(Some("acc-1"))
        .expect("list mutations");
    assert!(
        mutations.iter().any(|m| {
            m.action == tuulik_core::MutationAction::Expunge
                && m.message_ids.contains(&"msg-exp".to_owned())
        }),
        "expected Expunge mutation for msg-exp"
    );
    assert!(
        mutations.iter().any(|m| {
            m.action == tuulik_core::MutationAction::Trash
                && m.message_ids.contains(&"msg-bulk-t".to_owned())
        }),
        "expected Trash mutation for msg-bulk-t"
    );
    assert!(
        mutations.iter().any(|m| {
            m.action == tuulik_core::MutationAction::Expunge
                && m.message_ids.contains(&"msg-bulk-e".to_owned())
        }),
        "expected Expunge mutation for msg-bulk-e"
    );

    assert!(
        service
            .list_pending_approvals()
            .expect("pending")
            .is_empty()
    );
    assert!(
        rx.try_recv().is_err(),
        "no ApprovalReviewRequested expected"
    );

    let logs = service
        .list_audit_logs(&tuulik_core::ListAuditLogsRequest {
            actor: Some("user_assistant_confirm".to_owned()),
            ..tuulik_core::ListAuditLogsRequest::default()
        })
        .expect("audit logs");
    assert!(logs.items.len() >= 5, "expected direct confirm audits");
    assert!(
        logs.items.iter().all(|l| !l.action.starts_with("mcp.")),
        "direct confirmed actions must not emit mcp.* audit actions: {:?}",
        logs.items
    );
}

/// [TC-006] Confirmed A2UI category, classify, rule, and unsubscribe actions
/// execute directly via native business RPCs with `user_assistant_confirm`
/// audits and `undoToken` support for reversible operations.
#[test]
fn tc_006_confirmed_a2ui_categories_classify_rules_and_unsubscribe_direct() {
    let dir = TempDir::new().expect("tempdir");
    seed_db_at(dir.path());
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("open");
    seed_verified_msg(&storage, "msg-cls", 201, "promo", false, true);
    seed_verified_msg(&storage, "msg-unsub", 202, "promo", false, true);
    let service = Arc::new(tuulik_core::TuulikService::new(
        storage,
        tuulik_core::PlatformAdapters::headless_default(),
        tuulik_core::BatchedApprovalPolicy::default(),
        tuulik_core::ServiceRuntimeInfo::default(),
    ));
    let bus = tuulik_daemon::sync_supervisor::DaemonEventBus::new(16);
    let mut rx = bus.subscribe();
    let unsub_stub = Arc::new(DirectStubUnsubscribeExecutor::default());
    let dispatcher = tuulik_daemon::IpcDispatcher::new(service.clone(), "tok")
        .with_event_bus(bus)
        .with_unsubscribe_executor(unsub_stub.clone());

    let create_cat = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: None,
                surface_id: "s-tc006-cc".to_owned(),
                action_name: "create_category".to_owned(),
                context: json!({
                    "id": "cat_direct",
                    "name": "Direct Cat",
                    "descriptionPrompt": "direct",
                    "defaultUrgency": "digest"
                }),
                confirmed_in_ui: true,
            },
        )
        .expect("create_category");
    assert_eq!(create_cat.status, "executed");
    let cat_undo = create_cat.undo_token.expect("create_category undo");

    let upd_cat = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: None,
                surface_id: "s-tc006-uc".to_owned(),
                action_name: "update_category".to_owned(),
                context: json!({
                    "categoryId": "cat_direct",
                    "name": "Direct Cat Renamed"
                }),
                confirmed_in_ui: true,
            },
        )
        .expect("update_category");
    assert_eq!(upd_cat.status, "executed");
    assert!(
        service
            .list_categories()
            .expect("cats")
            .iter()
            .any(|c| c.id == "cat_direct" && c.name == "Direct Cat Renamed")
    );

    let cls = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: None,
                surface_id: "s-tc006-cls".to_owned(),
                action_name: "classify_messages".to_owned(),
                context: json!({
                    "messageIds": ["msg-cls"],
                    "categoryId": "work"
                }),
                confirmed_in_ui: true,
            },
        )
        .expect("classify_messages");
    assert_eq!(cls.status, "executed");
    let cls_undo = cls.undo_token.expect("classify undo");
    service.undo_audit_action(&cls_undo).expect("undo classify");
    assert_eq!(
        service
            .get_message_detail("msg-cls")
            .expect("detail")
            .category_id,
        "promo"
    );

    let rule = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: None,
                surface_id: "s-tc006-rule".to_owned(),
                action_name: "rule_apply".to_owned(),
                context: json!({
                    "matchType": "domain",
                    "matchValue": "direct.test",
                    "targetCategoryId": "work",
                    "urgency": "digest"
                }),
                confirmed_in_ui: true,
            },
        )
        .expect("rule_apply");
    assert_eq!(rule.status, "executed");
    let rule_undo = rule.undo_token.expect("rule undo");
    service.undo_audit_action(&rule_undo).expect("undo rule");

    let unsub = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: None,
                surface_id: "s-tc006-unsub".to_owned(),
                action_name: "high_risk_unsubscribe".to_owned(),
                context: json!({ "messageId": "msg-unsub" }),
                confirmed_in_ui: true,
            },
        )
        .expect("unsubscribe");
    assert_eq!(unsub.status, "executed");
    assert_eq!(
        unsub_stub.calls.lock().expect("lock").as_slice(),
        &["msg-unsub".to_owned()]
    );

    let del_cat = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: None,
                surface_id: "s-tc006-dc".to_owned(),
                action_name: "delete_category".to_owned(),
                context: json!({ "categoryId": "cat_direct" }),
                confirmed_in_ui: true,
            },
        )
        .expect("delete_category");
    assert_eq!(del_cat.status, "executed");
    assert!(
        !service
            .list_categories()
            .expect("cats")
            .iter()
            .any(|c| c.id == "cat_direct")
    );
    let undo_cat = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: None,
                surface_id: "s-tc006-cc-undo".to_owned(),
                action_name: "create_category".to_owned(),
                context: json!({
                    "id": "cat_undo_tmp",
                    "name": "Undo Cat",
                    "descriptionPrompt": "undo me",
                    "defaultUrgency": "digest"
                }),
                confirmed_in_ui: true,
            },
        )
        .expect("create_category undo target");
    let undo_cat_token = undo_cat.undo_token.expect("undo_cat token");
    service
        .undo_audit_action(&undo_cat_token)
        .expect("undo create_category");
    assert!(
        !service
            .list_categories()
            .expect("cats")
            .iter()
            .any(|c| c.id == "cat_undo_tmp")
    );
    let _ = cat_undo;

    assert!(
        service
            .list_pending_approvals()
            .expect("pending")
            .is_empty()
    );
    assert!(rx.try_recv().is_err());

    let logs = service
        .list_audit_logs(&tuulik_core::ListAuditLogsRequest {
            actor: Some("user_assistant_confirm".to_owned()),
            ..tuulik_core::ListAuditLogsRequest::default()
        })
        .expect("audit logs");
    assert!(logs.items.len() >= 6);
    assert!(logs.items.iter().all(|l| !l.action.starts_with("mcp.")));
}

/// [TC-007] Unconfirmed L3 actions fail closed to `approval_queue`; confirmed
/// `expunge_messages` still enforces `CleanupGuard` and verified `remote_uid`.
#[test]
fn tc_007_unconfirmed_l3_queues_and_confirmed_cleanup_enforces_guards() {
    let dir = TempDir::new().expect("tempdir");
    seed_db_at(dir.path());
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("open");
    seed_verified_msg(&storage, "msg-star", 301, "promo", true, true);
    seed_verified_msg(&storage, "msg-unver", 302, "promo", false, false);
    seed_verified_msg(&storage, "msg-ok", 303, "promo", false, true);
    let service = Arc::new(tuulik_core::TuulikService::new(
        storage,
        tuulik_core::PlatformAdapters::headless_default(),
        tuulik_core::BatchedApprovalPolicy::default(),
        tuulik_core::ServiceRuntimeInfo::default(),
    ));
    let bus = tuulik_daemon::sync_supervisor::DaemonEventBus::new(16);
    let mut rx = bus.subscribe();
    let runtime = Arc::new(tuulik_daemon::assistant::AssistantRuntime::new(
        service.clone(),
        bus.clone(),
    ));
    let dispatcher = tuulik_daemon::IpcDispatcher::new(service.clone(), "tok")
        .with_event_bus(bus)
        .with_assistant_runtime(runtime);

    let unconfirmed = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: None,
                surface_id: "s-tc007-unconf".to_owned(),
                action_name: "expunge_messages".to_owned(),
                context: json!({ "messageIds": ["msg-ok"] }),
                confirmed_in_ui: false,
            },
        )
        .expect("unconfirmed queues");
    assert_eq!(unconfirmed.status, "queued_for_approval");
    assert!(unconfirmed.approval_id.is_some());
    assert!(rx.try_recv().is_ok());

    assert!(
        dispatcher
            .execute_assistant_a2ui_action(
                &tuulik_core::ExecuteAssistantA2uiActionRequest {
                    assistant_message_id: None,
                    surface_id: "s-tc007-star".to_owned(),
                    action_name: "expunge_messages".to_owned(),
                    context: json!({ "messageIds": ["msg-star"] }),
                    confirmed_in_ui: true,
                },
            )
            .is_err()
    );
    assert_eq!(
        service
            .get_message_detail("msg-star")
            .expect("star")
            .folder_role,
        "inbox"
    );

    assert!(
        dispatcher
            .execute_assistant_a2ui_action(
                &tuulik_core::ExecuteAssistantA2uiActionRequest {
                    assistant_message_id: None,
                    surface_id: "s-tc007-unver".to_owned(),
                    action_name: "expunge_messages".to_owned(),
                    context: json!({ "messageIds": ["msg-unver"] }),
                    confirmed_in_ui: true,
                },
            )
            .is_err()
    );
    assert_eq!(
        service
            .get_message_detail("msg-unver")
            .expect("unver")
            .folder_role,
        "inbox"
    );
    assert!(
        service
            .list_mutations(Some("acc-1"))
            .expect("mutations")
            .is_empty(),
        "rejected starred/unverified expunge must enqueue zero mutations"
    );

    // Mixed batch [starred, ok]: skips starred, expunges only valid msg-ok,
    // and reports skipped protected count in the status message.
    let mixed = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: None,
                surface_id: "s-tc007-mixed".to_owned(),
                action_name: "expunge_messages".to_owned(),
                context: json!({ "messageIds": ["msg-star", "msg-ok"] }),
                confirmed_in_ui: true,
            },
        )
        .expect("mixed expunge skips starred and expunges valid");
    assert_eq!(mixed.status, "executed");
    assert_eq!(
        mixed.message,
        "已彻底删除 1 封邮件（已跳过 1 封受保护邮件）"
    );
    assert_eq!(
        service
            .get_message_detail("msg-star")
            .expect("star remains")
            .folder_role,
        "inbox"
    );
}

/// [TC-008] Confirmed cross-category trash of >20 messages executes directly
/// without bouncing to `approval_queue`, and repeating on the same
/// `(assistantMessageId, surfaceId)` returns `already_executed: true`.
#[test]
fn tc_008_confirmed_bulk_trash_bypasses_escalation_and_stays_idempotent() {
    let dir = TempDir::new().expect("tempdir");
    seed_db_at(dir.path());
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("open");
    let mut ids = Vec::new();
    for i in 0..22_u32 {
        let id = format!("msg-b22-{i}");
        let cat = if i < 11 { "promo" } else { "work" };
        seed_verified_msg(&storage, &id, 400 + i, cat, false, true);
        ids.push(id);
    }
    let service = Arc::new(tuulik_core::TuulikService::new(
        storage,
        tuulik_core::PlatformAdapters::headless_default(),
        tuulik_core::BatchedApprovalPolicy::default(),
        tuulik_core::ServiceRuntimeInfo::default(),
    ));
    let thread = service
        .create_assistant_thread(&tuulik_core::CreateAssistantThreadRequest {
            title: Some("bulk-22".to_owned()),
            ..tuulik_core::CreateAssistantThreadRequest::default()
        })
        .expect("thread");
    seed_assistant_surface_message(&service, &thread.id, "amsg-b22", "s-b22");

    let dispatcher = tuulik_daemon::IpcDispatcher::new(service.clone(), "tok");
    let first = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: Some("amsg-b22".to_owned()),
                surface_id: "s-b22".to_owned(),
                action_name: "trash_messages".to_owned(),
                context: json!({ "messageIds": ids }),
                confirmed_in_ui: true,
            },
        )
        .expect("first bulk trash");
    assert_eq!(first.status, "executed");
    assert!(!first.already_executed);
    assert_eq!(first.message, "已将 22 封邮件移入回收站");
    assert!(
        service
            .list_pending_approvals()
            .expect("pending")
            .is_empty()
    );

    let second = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: Some("amsg-b22".to_owned()),
                surface_id: "s-b22".to_owned(),
                action_name: "trash_messages".to_owned(),
                context: json!({ "messageIds": ["msg-b22-0"] }),
                confirmed_in_ui: true,
            },
        )
        .expect("repeat bulk trash");
    assert!(second.already_executed);
}

#[derive(Debug)]
struct FlakyUnsubscribeExecutor {
    fail: std::sync::atomic::AtomicBool,
    calls: AtomicUsize,
}

impl tuulik_daemon::ipc::UnsubscribeExecutor for FlakyUnsubscribeExecutor {
    fn unsubscribe(
        &self,
        _info: &tuulik_core::MessageUnsubscribeInfo,
    ) -> tuulik_core::UnsubscribeSenderResponseDto {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.fail.load(Ordering::SeqCst) {
            tuulik_core::UnsubscribeSenderResponseDto {
                status: tuulik_core::UnsubscribeStatus::Failed,
                method: tuulik_core::UnsubscribeMethod::Rfc8058OneClick,
                target: Some("https://unsub.example.com/one-click".to_owned()),
                message: "remote HTTP 502".to_owned(),
            }
        } else {
            tuulik_core::UnsubscribeSenderResponseDto {
                status: tuulik_core::UnsubscribeStatus::Unsubscribed,
                method: tuulik_core::UnsubscribeMethod::Rfc8058OneClick,
                target: Some("https://unsub.example.com/one-click".to_owned()),
                message: "已退订".to_owned(),
            }
        }
    }
}

/// [TC-010][HOLDOUT] (a) `bulk_cross_category_delete` rejects `archive` even
/// when `confirmed_in_ui = true`; (b) failed `high_risk_unsubscribe` returns
/// `Err(Adapter)`, records `user_assistant_confirm` audit, and does NOT lock
/// `action_state` so retry succeeds once the remote endpoint recovers.
#[test]
fn tc_010_holdout_bulk_archive_rejected_and_failed_unsubscribe_stays_retryable()
{
    let dir = TempDir::new().expect("tempdir");
    seed_db_at(dir.path());
    let storage = Storage::open(&dir.path().join("tuulik.db")).expect("open");
    seed_verified_msg(&storage, "msg-h10-arch", 501, "promo", false, true);
    seed_verified_msg(&storage, "msg-h10-unsub", 502, "promo", false, true);

    let service = Arc::new(tuulik_core::TuulikService::new(
        storage,
        tuulik_core::PlatformAdapters::headless_default(),
        tuulik_core::BatchedApprovalPolicy::default(),
        tuulik_core::ServiceRuntimeInfo::default(),
    ));
    let thread = service
        .create_assistant_thread(&tuulik_core::CreateAssistantThreadRequest {
            title: Some("holdout-tc010".to_owned()),
            ..tuulik_core::CreateAssistantThreadRequest::default()
        })
        .expect("thread");
    seed_assistant_surface_message(
        &service,
        &thread.id,
        "amsg-h10-unsub",
        "s-h10-unsub",
    );

    let flaky = Arc::new(FlakyUnsubscribeExecutor {
        fail: std::sync::atomic::AtomicBool::new(true),
        calls: AtomicUsize::new(0),
    });
    let dispatcher = tuulik_daemon::IpcDispatcher::new(service.clone(), "tok")
        .with_unsubscribe_executor(flaky.clone());

    let bulk_arch_err = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: None,
                surface_id: "s-h10-ba".to_owned(),
                action_name: "bulk_cross_category_delete".to_owned(),
                context: json!({
                    "action": "archive",
                    "messageIds": ["msg-h10-arch"]
                }),
                confirmed_in_ui: true,
            },
        )
        .expect_err("bulk_cross_category_delete must reject archive");
    assert!(matches!(
        bulk_arch_err,
        tuulik_core::CoreError::InvalidInput(_)
    ));
    assert!(
        service
            .list_pending_approvals()
            .expect("pending")
            .is_empty()
    );
    assert!(
        service
            .list_mutations(Some("acc-1"))
            .expect("mutations")
            .is_empty()
    );

    let unsub_err = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: Some("amsg-h10-unsub".to_owned()),
                surface_id: "s-h10-unsub".to_owned(),
                action_name: "high_risk_unsubscribe".to_owned(),
                context: json!({ "messageId": "msg-h10-unsub" }),
                confirmed_in_ui: true,
            },
        )
        .expect_err("failed unsubscribe must return Err");
    assert!(matches!(unsub_err, tuulik_core::CoreError::Adapter(_)));
    assert!(
        surface_action_state_of(
            &service,
            &thread.id,
            "amsg-h10-unsub",
            "s-h10-unsub"
        )
        .is_none(),
        "failed unsubscribe must not lock surface action_state"
    );

    let failed_logs = service
        .list_audit_logs(&tuulik_core::ListAuditLogsRequest {
            actor: Some("user_assistant_confirm".to_owned()),
            ..tuulik_core::ListAuditLogsRequest::default()
        })
        .expect("audit logs");
    assert!(!failed_logs.items.is_empty());

    flaky.fail.store(false, Ordering::SeqCst);
    let retry_ok = dispatcher
        .execute_assistant_a2ui_action(
            &tuulik_core::ExecuteAssistantA2uiActionRequest {
                assistant_message_id: Some("amsg-h10-unsub".to_owned()),
                surface_id: "s-h10-unsub".to_owned(),
                action_name: "high_risk_unsubscribe".to_owned(),
                context: json!({ "messageId": "msg-h10-unsub" }),
                confirmed_in_ui: true,
            },
        )
        .expect("retry unsubscribe succeeds");
    assert_eq!(retry_ok.status, "executed");
    assert!(!retry_ok.already_executed);
    assert_eq!(flaky.calls.load(Ordering::SeqCst), 2);
    assert!(
        surface_action_state_of(
            &service,
            &thread.id,
            "amsg-h10-unsub",
            "s-h10-unsub"
        )
        .is_some()
    );
}
