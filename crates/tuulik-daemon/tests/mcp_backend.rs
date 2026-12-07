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
