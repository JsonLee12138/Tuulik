//! Integration tests for JSO-372: `tuulik-daemon` single-instance lock,
//! `0700`/`0600` Unix socket + `ipc.token` permissions, `AuthHello` handshake,
//! `1 MiB` bounded frame rejection, and Day-1 RPC dispatch over real Local IPC.

use std::io::{BufRead, BufReader, Write};

use interprocess::local_socket::traits::Stream as _;
use interprocess::local_socket::{
    GenericFilePath, Stream as LocalSocketStream, ToFsName,
};
use serde_json::Value;
use tempfile::TempDir;
use tuulik_daemon::{
    DaemonConfig, DaemonServer, IPC_PROTOCOL_VERSION, IpcAuthAck, IpcClient,
    IpcEndpoint, IpcError, IpcRequest, IpcResponse, MAX_IPC_FRAME_BYTES,
    MAX_SOCKET_PATH_BYTES, read_ipc_token,
};

fn connect_raw_stream(endpoint: &IpcEndpoint) -> LocalSocketStream {
    match endpoint {
        IpcEndpoint::UnixSocket(path) => {
            let name = path
                .as_path()
                .to_fs_name::<GenericFilePath>()
                .expect("valid fs name");
            LocalSocketStream::connect(name).expect("connect raw unix socket")
        }
        IpcEndpoint::WindowsNamedPipe(pipe) => {
            use interprocess::local_socket::{GenericNamespaced, ToNsName};
            let bare = pipe.strip_prefix(r"\\.\pipe\").unwrap_or(pipe);
            let name = bare
                .to_ns_name::<GenericNamespaced>()
                .expect("valid ns name");
            LocalSocketStream::connect(name).expect("connect raw named pipe")
        }
    }
}

#[test]
fn valid_auth_handshake_and_day1_rpc_roundtrip_with_strict_permissions() {
    let dir = TempDir::new().expect("tempdir");
    let config = DaemonConfig::for_data_dir(dir.path().to_path_buf());
    let server = DaemonServer::start(config).expect("start daemon server");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let dir_mode = std::fs::metadata(server.data_dir())
            .expect("data dir meta")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700, "data_dir must be 0700");

        let token_mode = std::fs::metadata(server.token_path())
            .expect("token meta")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(token_mode, 0o600, "ipc.token must be 0600");

        if let IpcEndpoint::UnixSocket(sock_path) = server.endpoint() {
            assert!(sock_path.as_os_str().len() <= MAX_SOCKET_PATH_BYTES);
            let sock_mode = std::fs::metadata(sock_path)
                .expect("sock meta")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(sock_mode, 0o600, "unix socket must be 0600");
        }
    }

    let token = read_ipc_token(server.data_dir()).expect("read ipc.token");
    assert_eq!(token.len(), 64, "32 random bytes hex-encoded = 64 chars");

    let mut client = IpcClient::connect_from_data_dir(
        server.endpoint(),
        server.data_dir(),
        "integration-test",
    )
    .expect("authenticated connect");

    client.ping().expect("system.ping");

    let status = client.get_daemon_status().expect("system.status");
    assert!(status.connected);
    assert_eq!(status.active_accounts, 0);
    assert_eq!(status.pending_approval_count, 0);

    let accounts = client.list_accounts().expect("account.list");
    assert!(accounts.is_empty());

    let categories = client.list_categories().expect("triage.list_categories");
    assert!(!categories.is_empty());
    assert!(categories.iter().any(|c| c.id == "verification"));

    let approvals = client
        .list_pending_approvals()
        .expect("approval.list_pending");
    assert!(approvals.is_empty());

    let ai_routing = client.get_ai_routing_status().expect("ai.routing_status");
    assert_eq!(ai_routing.decision_provider, "laya-sidecar");
    assert_eq!(ai_routing.generative_provider, "direct-api");

    server.shutdown();
}

#[test]
fn rejects_wrong_token_empty_token_and_unauthenticated_requests() {
    let dir = TempDir::new().expect("tempdir");
    let config = DaemonConfig::for_data_dir(dir.path().to_path_buf());
    let server = DaemonServer::start(config).expect("start daemon server");

    // 1. Wrong token rejected.
    let wrong = IpcClient::connect_with_token(
        server.endpoint(),
        "0000000000000000000000000000000000000000000000000000000000000000",
        "bad-client",
    );
    assert!(matches!(wrong, Err(IpcError::Unauthorized)));

    // 2. Empty token rejected.
    let empty =
        IpcClient::connect_with_token(server.endpoint(), "", "empty-client");
    assert!(matches!(empty, Err(IpcError::Unauthorized)));

    // 3. Skipping AuthHello and sending an RPC request directly is rejected
    //    and the server immediately closes the connection.
    let mut raw_reader = BufReader::new(connect_raw_stream(server.endpoint()));
    let direct_req = serde_json::to_string(&IpcRequest {
        req_id: 1,
        method: "system.status".to_owned(),
        params: Value::Null,
    })
    .expect("serialize request");
    writeln!(raw_reader.get_mut(), "{direct_req}").expect("write direct req");
    raw_reader.get_mut().flush().expect("flush");

    let mut ack_line = String::new();
    let n = raw_reader.read_line(&mut ack_line).expect("read rejection");
    assert!(n > 0);
    let ack: IpcAuthAck =
        serde_json::from_str(ack_line.trim()).expect("parse ack");
    assert!(!ack.ok);

    // Next read must observe EOF because the server disconnected immediately.
    let mut after = String::new();
    let eof = raw_reader.read_line(&mut after).expect("read eof");
    assert_eq!(eof, 0, "server must close connection after auth failure");

    server.shutdown();
}

#[test]
fn rejects_oversized_frame_above_one_mib_and_disconnects() {
    let dir = TempDir::new().expect("tempdir");
    let config = DaemonConfig::for_data_dir(dir.path().to_path_buf());
    let server = DaemonServer::start(config).expect("start daemon server");
    let token = read_ipc_token(server.data_dir()).expect("read token");

    // Authenticate raw connection first.
    let mut raw_reader = BufReader::new(connect_raw_stream(server.endpoint()));
    let hello = serde_json::json!({
        "token": token.as_str(),
        "clientKind": "oversize-tester",
        "protocolVersion": IPC_PROTOCOL_VERSION,
    });
    writeln!(raw_reader.get_mut(), "{hello}").expect("write hello");
    raw_reader.get_mut().flush().expect("flush hello");

    let mut ack_line = String::new();
    raw_reader.read_line(&mut ack_line).expect("read ack");
    let ack: IpcAuthAck =
        serde_json::from_str(ack_line.trim()).expect("parse ack");
    assert!(ack.ok);

    // Send a frame strictly larger than MAX_IPC_FRAME_BYTES (1 MiB + 4 KiB).
    let oversized_pad = "A".repeat(MAX_IPC_FRAME_BYTES + 4096);
    let oversized_frame = format!(
        "{{\"reqId\":99,\"method\":\"system.ping\",\"params\":\"{oversized_pad}\"}}\n"
    );
    // Writing may either complete or hit BrokenPipe if the server disconnects
    // mid-stream after reading MAX_IPC_FRAME_BYTES + 1 bytes; both prove
    // bounded rejection.
    let _ = raw_reader.get_mut().write_all(oversized_frame.as_bytes());
    let _ = raw_reader.get_mut().flush();

    let mut resp_line = String::new();
    match raw_reader.read_line(&mut resp_line) {
        Ok(0) | Err(_) => {
            // Immediate disconnect or connection reset after oversized frame.
        }
        Ok(_) => {
            let resp: IpcResponse =
                serde_json::from_str(resp_line.trim()).expect("parse error");
            assert!(!resp.ok);
            assert!(
                resp.error.as_deref().is_some_and(|e| e.contains("exceeds")),
                "expected frame size error, got: {:?}",
                resp.error
            );
            let mut eof_buf = String::new();
            let eof = raw_reader.read_line(&mut eof_buf).unwrap_or(0);
            assert_eq!(eof, 0, "server must close oversized client");
        }
    }

    // Subsequent well-behaved clients must continue working cleanly.
    let mut healthy = IpcClient::connect_from_data_dir(
        server.endpoint(),
        server.data_dir(),
        "healthy-client",
    )
    .expect("healthy client still connects");
    healthy.ping().expect("healthy ping");

    server.shutdown();
}

#[test]
fn single_instance_lock_rejects_second_daemon_and_recovers_after_shutdown() {
    let dir = TempDir::new().expect("tempdir");

    let first = DaemonServer::start(DaemonConfig::for_data_dir(
        dir.path().to_path_buf(),
    ))
    .expect("start first daemon");

    let duplicate = DaemonServer::start(DaemonConfig::for_data_dir(
        dir.path().to_path_buf(),
    ));
    assert!(
        matches!(duplicate, Err(IpcError::AlreadyRunning { .. })),
        "expected AlreadyRunning error for duplicate daemon"
    );

    // Stopping the first daemon releases `daemon.lock`.
    first.shutdown();

    let restarted = DaemonServer::start(DaemonConfig::for_data_dir(
        dir.path().to_path_buf(),
    ))
    .expect("restart daemon after first shutdown");
    let mut client = IpcClient::connect_from_data_dir(
        restarted.endpoint(),
        restarted.data_dir(),
        "restart-test",
    )
    .expect("connect restarted daemon");
    client.ping().expect("ping restarted daemon");

    restarted.shutdown();
}

#[cfg(unix)]
#[test]
fn overlong_data_dir_falls_back_to_private_tmp_directory() {
    use std::os::unix::fs::PermissionsExt;

    let base = TempDir::new().expect("tempdir");
    let deep_dir = base
        .path()
        .join("a_very_long_nested_directory_segment_one")
        .join("a_very_long_nested_directory_segment_two")
        .join("a_very_long_nested_directory_segment_three");
    assert!(
        deep_dir.join("daemon.sock").as_os_str().len() > MAX_SOCKET_PATH_BYTES
    );

    let server = DaemonServer::start(DaemonConfig::for_data_dir(deep_dir))
        .expect("start daemon with /tmp fallback");

    match server.endpoint() {
        IpcEndpoint::UnixSocket(sock_path) => {
            assert!(sock_path.as_os_str().len() <= MAX_SOCKET_PATH_BYTES);
            assert!(sock_path.to_string_lossy().starts_with("/tmp/tuulik-"));
            let parent = sock_path.parent().expect("socket parent dir");
            let parent_mode = std::fs::metadata(parent)
                .expect("parent meta")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(parent_mode, 0o700, "fallback /tmp dir must be 0700");
            let sock_mode = std::fs::metadata(sock_path)
                .expect("sock meta")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(sock_mode, 0o600, "fallback socket must be 0600");
        }
        IpcEndpoint::WindowsNamedPipe(_) => panic!("expected unix socket"),
    }

    let mut client = IpcClient::connect_from_data_dir(
        server.endpoint(),
        server.data_dir(),
        "fallback-client",
    )
    .expect("connect fallback socket");
    client.ping().expect("ping fallback socket");

    let parent_to_clean = match server.endpoint() {
        IpcEndpoint::UnixSocket(p) => {
            p.parent().map(std::path::Path::to_path_buf)
        }
        IpcEndpoint::WindowsNamedPipe(_) => None,
    };
    server.shutdown();
    if let Some(dir) = parent_to_clean {
        let _ = std::fs::remove_dir(dir);
    }
}

#[test]
fn rejects_oversized_auth_hello_wrong_protocol_version_and_redacts_request_debug()
 {
    // Verify IpcRequest Debug redacts `params` so secrets never leak to logs.
    let secret_req = IpcRequest {
        req_id: 7,
        method: "save_credential".to_owned(),
        params: serde_json::json!({ "secret": "sk-never-appear-in-debug-777" }),
    };
    let req_debug = format!("{secret_req:?}");
    assert!(!req_debug.contains("sk-never-appear-in-debug-777"));
    assert!(req_debug.contains("[REDACTED]"));

    let dir = TempDir::new().expect("tempdir");
    let server = DaemonServer::start(DaemonConfig::for_data_dir(
        dir.path().to_path_buf(),
    ))
    .expect("start daemon server");
    let token = read_ipc_token(server.data_dir()).expect("read token");

    // 1. AuthHello with wrong protocolVersion is rejected and disconnected.
    let mut bad_ver = BufReader::new(connect_raw_stream(server.endpoint()));
    let bad_hello = serde_json::json!({
        "token": token.as_str(),
        "clientKind": "wrong-version-client",
        "protocolVersion": IPC_PROTOCOL_VERSION + 99,
    });
    writeln!(bad_ver.get_mut(), "{bad_hello}").expect("write bad version");
    bad_ver.get_mut().flush().expect("flush");

    let mut ack_line = String::new();
    let n = bad_ver.read_line(&mut ack_line).expect("read ack");
    assert!(n > 0);
    let ack: IpcAuthAck =
        serde_json::from_str(ack_line.trim()).expect("parse ack");
    assert!(!ack.ok);

    let mut eof_buf = String::new();
    assert_eq!(
        bad_ver.read_line(&mut eof_buf).expect("eof"),
        0,
        "server must disconnect wrong protocolVersion"
    );

    // 2. Oversized AuthHello frame (> 1 MiB) is rejected and disconnected.
    let mut huge_hello = BufReader::new(connect_raw_stream(server.endpoint()));
    let pad = "X".repeat(MAX_IPC_FRAME_BYTES + 2048);
    let oversized_hello = format!(
        "{{\"token\":\"{}\",\"clientKind\":\"{pad}\",\"protocolVersion\":{IPC_PROTOCOL_VERSION}}}\n",
        token.as_str()
    );
    let _ = huge_hello.get_mut().write_all(oversized_hello.as_bytes());
    let _ = huge_hello.get_mut().flush();

    let mut huge_ack = String::new();
    match huge_hello.read_line(&mut huge_ack) {
        Ok(0) | Err(_) => {}
        Ok(_) => {
            let ack: IpcAuthAck =
                serde_json::from_str(huge_ack.trim()).expect("parse ack");
            assert!(!ack.ok);
            assert!(
                ack.error.as_deref().is_some_and(|e| e.contains("exceeds")),
                "expected frame size error, got: {:?}",
                ack.error
            );
            let mut after = String::new();
            assert_eq!(huge_hello.read_line(&mut after).unwrap_or(0), 0);
        }
    }

    // Server remains healthy for legitimate clients.
    let mut client = IpcClient::connect_from_data_dir(
        server.endpoint(),
        server.data_dir(),
        "healthy-after-bad-hellos",
    )
    .expect("healthy connect");
    client.ping().expect("healthy ping");

    server.shutdown();
}

#[test]
fn enforces_max_active_connections_and_releases_slots_on_disconnect() {
    let dir = TempDir::new().expect("tempdir");
    let config = DaemonConfig::for_data_dir(dir.path().to_path_buf())
        .with_max_connections(2);
    let server = DaemonServer::start(config).expect("start daemon server");

    let mut c1 = IpcClient::connect_from_data_dir(
        server.endpoint(),
        server.data_dir(),
        "slot-1",
    )
    .expect("connect c1");
    let mut c2 = IpcClient::connect_from_data_dir(
        server.endpoint(),
        server.data_dir(),
        "slot-2",
    )
    .expect("connect c2");
    c1.ping().expect("c1 ping");
    c2.ping().expect("c2 ping");

    // 3rd simultaneous connection exceeds max_connections = 2 and fails.
    let c3 = IpcClient::connect_from_data_dir(
        server.endpoint(),
        server.data_dir(),
        "slot-3",
    );
    assert!(c3.is_err(), "3rd concurrent client must be rejected");

    // Closing c1 frees a slot so a new client can connect cleanly.
    drop(c1);
    let mut c4 = None;
    for _ in 0..20 {
        if let Ok(client) = IpcClient::connect_from_data_dir(
            server.endpoint(),
            server.data_dir(),
            "slot-4",
        ) {
            c4 = Some(client);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    let mut c4 = c4.expect("slot released after c1 disconnect");
    c4.ping().expect("c4 ping");

    drop(c2);
    drop(c4);
    server.shutdown();
}

#[cfg(unix)]
#[test]
fn refuses_stale_non_socket_file_and_symlink_at_socket_path() {
    use std::os::unix::fs::symlink;

    // 1. Regular file at daemon.sock must fail closed (never blindly unlinked).
    let dir1 = TempDir::new().expect("tempdir");
    let bogus_sock = dir1.path().join("daemon.sock");
    std::fs::write(&bogus_sock, b"do-not-delete").expect("write bogus file");
    let err1 = DaemonServer::start(DaemonConfig::for_data_dir(
        dir1.path().to_path_buf(),
    ));
    assert!(matches!(err1, Err(IpcError::Protocol(_))));
    assert!(bogus_sock.exists(), "regular file must not be removed");

    // 2. Dangling symlink at daemon.sock must fail closed.
    let dir2 = TempDir::new().expect("tempdir");
    let link_sock = dir2.path().join("daemon.sock");
    symlink(dir2.path().join("nonexistent-target"), &link_sock)
        .expect("create dangling symlink");
    let err2 = DaemonServer::start(DaemonConfig::for_data_dir(
        dir2.path().to_path_buf(),
    ));
    assert!(matches!(err2, Err(IpcError::Protocol(_))));
    assert!(std::fs::symlink_metadata(&link_sock).is_ok());
}
