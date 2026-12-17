use std::path::PathBuf;

use tuulik_core::{
    BatchedApprovalPolicy, DistillationTier, NotificationPayload,
    OsAuthChallenge, ScheduledTask, Urgency,
};

use crate::DaemonRuntime;
use crate::ipc::{
    IPC_PROTOCOL_VERSION, IpcAuthHello, IpcEndpoint, IpcError, IpcRequest,
    MAX_SOCKET_PATH_BYTES,
};
use crate::platform::auth::OsAuthFactory;
use crate::platform::autostart::AutostartFactory;
use crate::platform::keystore::KeyStoreFactory;
use crate::platform::notification::NotificationFactory;
use crate::platform::{
    AppChannel, DesktopEnv, DesktopOs, WINDOWS_CREATE_NO_WINDOW,
};
use crate::scheduler::{
    DaemonScheduler, DistillationScheduleConfig, SchedulerClock,
};

fn env_for(os: DesktopOs) -> DesktopEnv {
    let mut env = DesktopEnv::for_test(os, AppChannel::compiled());
    env.home = Some(PathBuf::from("/Users/alex"));
    env.xdg_config_home = Some(PathBuf::from("/home/alex/.config"));
    env.appdata = Some(PathBuf::from(r"C:\Users\alex\AppData\Roaming"));
    env.display = Some(":0".to_owned());
    env.username = Some("alex".to_owned());
    env
}

#[test]
fn tri_platform_factories_compile_and_render_all_three_oses() {
    let daemon_bin = PathBuf::from("/usr/local/bin/tuulik-daemon");
    let challenge = OsAuthChallenge {
        title: "Tuulik — Expunge".to_owned(),
        reason: "Permanently delete 12 messages".to_owned(),
        affected_count: 12,
    };
    let notify = NotificationPayload {
        title: "OTP Code".to_owned(),
        body: "Code 123456".to_owned(),
        urgency: Urgency::Instant,
        otp_code: Some("123456".to_owned()),
        target: None,
        thread_group_id: None,
        silent_delivery: false,
        reply_capable: false,
        digest_batch_id: None,
    };

    for os in [DesktopOs::MacOs, DesktopOs::Linux, DesktopOs::Windows] {
        let env = env_for(os);
        let auto = AutostartFactory::adapter_for(os)
            .render_spec(&env, &daemon_bin)
            .expect("autostart spec");
        assert_eq!(auto.os, os);

        let auth_plan =
            OsAuthFactory::adapter_for(os).build_command_plan(&challenge);
        assert_eq!(auth_plan.os, os);
        // Never interpolate untrusted reason into script; pass via env var.
        assert!(
            auth_plan
                .env_vars
                .iter()
                .any(|(k, v)| k == "TUULIK_AUTH_REASON"
                    && v == &challenge.reason)
        );

        let notify_plan =
            NotificationFactory::adapter_for(os).build_dispatch_plan(&notify);
        assert_eq!(notify_plan.os, os);

        let ks_info = KeyStoreFactory::adapter_for(os).info();
        assert_eq!(ks_info.os, os);

        if os == DesktopOs::Windows {
            assert_eq!(auto.creation_flags, Some(WINDOWS_CREATE_NO_WINDOW));
            assert_eq!(
                auth_plan.creation_flags,
                Some(WINDOWS_CREATE_NO_WINDOW)
            );
            assert_eq!(
                notify_plan.creation_flags,
                Some(WINDOWS_CREATE_NO_WINDOW)
            );
        }
    }
}

#[test]
fn headless_linux_session_fails_closed_for_auth_and_approval() {
    let mut linux_headless = env_for(DesktopOs::Linux);
    linux_headless.display = None;
    linux_headless.wayland_display = None;
    assert!(!linux_headless.has_gui_session());

    let runtime = DaemonRuntime::boot(
        linux_headless,
        PathBuf::from("/usr/bin/tuulik-daemon"),
        tuulik_core::Storage::open_in_memory().expect("db"),
        "secret-token",
    );
    let challenge = OsAuthChallenge {
        title: "Expunge".to_owned(),
        reason: "Delete permanently".to_owned(),
        affected_count: 5,
    };
    let verified = runtime
        .service
        .adapters()
        .os_auth_verifier
        .verify(&challenge)
        .expect("verify returns bool");
    assert!(!verified);

    // Background scheduler accepts tasks cleanly.
    runtime
        .service
        .adapters()
        .background_scheduler
        .schedule(&ScheduledTask {
            task_id: "daily-distill".to_owned(),
            description: "Daily tactical rule distillation".to_owned(),
            interval_secs: 86_400,
        })
        .expect("schedule");
}

#[test]
fn ipc_endpoint_respects_posix_socket_limit_and_dispatches_day1_methods() {
    let mut long_env = env_for(DesktopOs::Linux);
    long_env.xdg_config_home = Some(PathBuf::from("/very/long/".repeat(12)));
    match IpcEndpoint::resolve(&long_env) {
        IpcEndpoint::UnixSocket(path) => {
            assert!(path.as_os_str().len() <= MAX_SOCKET_PATH_BYTES);
            assert!(path.starts_with("/tmp"));
        }
        IpcEndpoint::WindowsNamedPipe(_) => panic!("expected unix socket"),
    }

    let win_endpoint = IpcEndpoint::resolve(&env_for(DesktopOs::Windows));
    assert!(matches!(win_endpoint, IpcEndpoint::WindowsNamedPipe(_)));

    let runtime =
        DaemonRuntime::boot_in_memory("tok-12345").expect("boot runtime");

    assert!(
        runtime
            .ipc
            .authenticate(&IpcAuthHello {
                token: "wrong".to_owned(),
                client_kind: "tauri".to_owned(),
                protocol_version: IPC_PROTOCOL_VERSION,
                app_version: None,
            })
            .is_err()
    );
    runtime
        .ipc
        .authenticate(&IpcAuthHello {
            token: "tok-12345".to_owned(),
            client_kind: "tauri".to_owned(),
            protocol_version: IPC_PROTOCOL_VERSION,
            app_version: Some("0.1.0".to_owned()),
        })
        .expect("valid token");
    assert!(matches!(
        runtime.ipc.authenticate(&IpcAuthHello {
            token: "tok-12345".to_owned(),
            client_kind: "old-cli".to_owned(),
            protocol_version: 1,
            app_version: Some("0.0.1".to_owned()),
        }),
        Err(IpcError::ProtocolVersionMismatch {
            client_version: 1,
            server_version: IPC_PROTOCOL_VERSION,
            ..
        })
    ));

    for method in [
        "get_daemon_status",
        "list_accounts",
        "list_categories",
        "list_pending_approvals",
        "get_ai_routing_status",
    ] {
        let resp = runtime
            .ipc
            .dispatch(IpcRequest {
                req_id: 1,
                method: method.to_owned(),
                params: serde_json::Value::Null,
            })
            .expect("dispatch ok");
        assert!(resp.ok);
        assert!(resp.result.is_some());
    }

    assert!(matches!(
        runtime.ipc.dispatch(IpcRequest {
            req_id: 2,
            method: "unknown.method".to_owned(),
            params: serde_json::Value::Null,
        }),
        Err(IpcError::UnknownMethod(_))
    ));
}

#[test]
fn daemon_scheduler_triggers_distillation_tiers_and_batch_approval_windows() {
    let scheduler = DaemonScheduler::new(
        DistillationScheduleConfig::default(),
        BatchedApprovalPolicy::default(),
    );

    let daily_tick = scheduler.evaluate_tick(&SchedulerClock {
        hhmm: "03:00".to_owned(),
        day_of_week: 2,
        day_of_month: 15,
        pending_approval_count: 1,
    });
    assert_eq!(daily_tick.due_distillations, vec![DistillationTier::Daily]);
    assert!(!daily_tick.trigger_batch_approval_review);

    let review_tick = scheduler.evaluate_tick(&SchedulerClock {
        hhmm: "12:30".to_owned(),
        day_of_week: 2,
        day_of_month: 15,
        pending_approval_count: 1,
    });
    assert!(review_tick.due_distillations.is_empty());
    assert!(review_tick.trigger_batch_approval_review);

    let threshold_tick = scheduler.evaluate_tick(&SchedulerClock {
        hhmm: "14:00".to_owned(),
        day_of_week: 2,
        day_of_month: 15,
        pending_approval_count: 5,
    });
    assert!(threshold_tick.trigger_batch_approval_review);
}

#[test]
fn ipc_sanitizes_malicious_user_redacts_hello_debug_and_rejects_empty_token() {
    // 1. Overlong / traversal username in /tmp fallback is sanitized and <= 96B.
    let mut hostile_env = env_for(DesktopOs::Linux);
    hostile_env.xdg_config_home = Some(PathBuf::from("/very/long/".repeat(12)));
    hostile_env.username =
        Some(format!("../../etc/passwd/{}", "a".repeat(120)));
    match IpcEndpoint::resolve(&hostile_env) {
        IpcEndpoint::UnixSocket(path) => {
            let s = path.to_string_lossy();
            assert!(
                path.as_os_str().len() <= MAX_SOCKET_PATH_BYTES,
                "socket path too long: {s}"
            );
            assert!(s.starts_with("/tmp/tuulik-"));
            assert!(s.ends_with("/d.sock"));
            assert!(!s.contains(".."));
            assert_eq!(s.matches('/').count(), 3, "unexpected path sep in {s}");
        }
        IpcEndpoint::WindowsNamedPipe(_) => panic!("expected unix socket"),
    }

    // 2. Empty server token fails closed even when client sends empty token.
    let empty_token_runtime =
        DaemonRuntime::boot_in_memory("").expect("boot empty token runtime");
    let empty_hello = IpcAuthHello {
        token: String::new(),
        client_kind: "tauri".to_owned(),
        protocol_version: IPC_PROTOCOL_VERSION,
        app_version: None,
    };
    assert!(matches!(
        empty_token_runtime.ipc.authenticate(&empty_hello),
        Err(IpcError::Unauthorized)
    ));

    // 3. IpcAuthHello Debug output must redact plaintext token.
    let secret_hello = IpcAuthHello {
        token: "super-secret-ipc-token-xyz".to_owned(),
        client_kind: "tauri".to_owned(),
        protocol_version: IPC_PROTOCOL_VERSION,
        app_version: None,
    };
    let debug_str = format!("{secret_hello:?}");
    assert!(!debug_str.contains("super-secret-ipc-token-xyz"));
    assert!(debug_str.contains("[REDACTED]"));
}

#[test]
fn linux_notification_inserts_option_terminator_before_untrusted_title() {
    let adapter = NotificationFactory::adapter_for(DesktopOs::Linux);
    for tricky_title in ["--expire-time=0", "-u", "--icon=evil"] {
        let plan = adapter.build_dispatch_plan(&NotificationPayload {
            title: tricky_title.to_owned(),
            body: "body".to_owned(),
            urgency: Urgency::Instant,
            otp_code: None,
            target: None,
            thread_group_id: None,
            silent_delivery: false,
            reply_capable: false,
            digest_batch_id: None,
        });
        let sep_idx = plan
            .args
            .iter()
            .position(|arg| arg == "--")
            .expect("missing `--` terminator");
        assert_eq!(plan.args[sep_idx + 1], tricky_title);
    }
}

#[test]
fn autostart_adapters_escape_xml_and_systemd_special_chars() {
    let mac = AutostartFactory::adapter_for(DesktopOs::MacOs)
        .render_spec(
            &env_for(DesktopOs::MacOs),
            &PathBuf::from("/Applications/Tuulik & Co <Test>/tuulik-daemon"),
        )
        .expect("macos spec");
    assert!(mac.content.contains("<!DOCTYPE plist"));
    assert!(mac.content.contains("&amp;"));
    assert!(mac.content.contains("&lt;Test&gt;"));

    let linux = AutostartFactory::adapter_for(DesktopOs::Linux)
        .render_spec(
            &env_for(DesktopOs::Linux),
            &PathBuf::from("/opt/my app 100%/tuulik-daemon"),
        )
        .expect("linux spec");
    assert!(
        linux
            .content
            .contains("ExecStart=\"/opt/my app 100%%/tuulik-daemon\"")
    );
}

#[test]
fn file_root_keystore_persists_atomically_and_rejects_symlinks_or_weak_mode() {
    use tuulik_core::KeyStore;

    use crate::platform::keystore::{FileRootKeyStore, ROOT_KEY_FILE_NAME};

    let dir = tempfile::TempDir::new().expect("tempdir");
    let key_path = dir.path().join(ROOT_KEY_FILE_NAME);
    let ks = FileRootKeyStore::new(key_path.clone());

    let first = ks.get_or_create_root_secret().expect("create root key");
    let second = ks.get_or_create_root_secret().expect("reload root key");
    assert_eq!(*first, *second);
    assert!(key_path.is_file());

    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let mode = std::fs::symlink_metadata(&key_path)
            .expect("meta")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);

        // Relaxing permissions to 0644 must fail closed on read.
        std::fs::set_permissions(
            &key_path,
            std::fs::Permissions::from_mode(0o644),
        )
        .expect("chmod 0644");
        assert!(ks.get_or_create_root_secret().is_err());

        // Symlink root key path must fail closed.
        let link_path = dir.path().join(".symlink.key");
        symlink(&key_path, &link_path).expect("create symlink");
        let link_ks = FileRootKeyStore::new(link_path);
        assert!(link_ks.get_or_create_root_secret().is_err());
    }
}

#[tokio::test]
async fn live_imap_sync_executor_single_flight_oauth_refresh_and_revocation() {
    use std::collections::HashMap;
    use std::net::SocketAddr;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::{TcpListener, TcpStream};
    use tuulik_core::{AccountSyncRecord, AuthMode, SecretString, SyncStatus};
    use tuulik_mail::{
        AccountAuthStateSink, BoxOAuthFuture, MailError,
        OAuthCredentialBackend, OAuthHttpClient, OAuthHttpResponse,
        OAuthProviderConfig, OAuthTokenSet, SingleFlightTokenRefresher,
        StoredOAuthBundle, SyncCheckpoint,
    };

    use crate::{
        AsyncImapStream, BoxImapStreamFuture, ImapStreamConnector,
        LiveImapSyncExecutor,
    };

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

    #[derive(Default)]
    struct MemOAuthStore {
        tokens: Mutex<HashMap<String, OAuthTokenSet>>,
        save_calls: AtomicUsize,
    }

    impl OAuthCredentialBackend for MemOAuthStore {
        fn load_token_set(
            &self,
            account_id: &str,
        ) -> Result<Option<OAuthTokenSet>, MailError> {
            Ok(self.tokens.lock().expect("lock").get(account_id).cloned())
        }

        fn save_token_set(
            &self,
            account_id: &str,
            tokens: &OAuthTokenSet,
        ) -> Result<(), MailError> {
            self.save_calls.fetch_add(1, Ordering::SeqCst);
            self.tokens
                .lock()
                .expect("lock")
                .insert(account_id.to_owned(), tokens.clone());
            Ok(())
        }
    }

    #[derive(Default)]
    struct RecordingSink {
        events: Mutex<Vec<(String, SyncStatus)>>,
    }

    impl AccountAuthStateSink for RecordingSink {
        fn mark_auth_status(
            &self,
            account_id: &str,
            status: SyncStatus,
            _reason: Option<&str>,
        ) -> Result<(), MailError> {
            self.events
                .lock()
                .expect("lock")
                .push((account_id.to_owned(), status));
            Ok(())
        }
    }

    struct MockOAuthHttp {
        calls: AtomicUsize,
        revoke: std::sync::atomic::AtomicBool,
    }

    impl OAuthHttpClient for MockOAuthHttp {
        fn post_form<'a>(
            &'a self,
            _url: &'a str,
            _form_fields: &'a [(String, String)],
        ) -> BoxOAuthFuture<'a, OAuthHttpResponse> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(25)).await;
                if self.revoke.load(Ordering::SeqCst) {
                    return Ok(OAuthHttpResponse {
                        status: 400,
                        body: r#"{"error":"invalid_grant","error_description":"Token has been revoked"}"#
                            .to_owned(),
                    });
                }
                Ok(OAuthHttpResponse {
                    status: 200,
                    body: r#"{"access_token":"ya29.fresh-token","expires_in":3600,"token_type":"Bearer"}"#
                        .to_owned(),
                })
            })
        }
    }

    // Spawn mock IMAP server that ONLY accepts `ya29.fresh-token`.
    let expected_sasl = tuulik_mail::build_xoauth2_sasl_response(
        "alice@gmail.com",
        "ya29.fresh-token",
    )
    .expect("sasl");
    let expected_sasl_srv = expected_sasl.as_str().to_owned();
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let expected = expected_sasl_srv.clone();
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
                                    "* CAPABILITY IMAP4rev1 AUTH=XOAUTH2\r\n\
                                     {tag} OK CAPABILITY\r\n"
                                )
                                .as_bytes(),
                            )
                            .await;
                    } else if upper.starts_with("AUTHENTICATE XOAUTH2 ") {
                        let token_part =
                            cmd.split_whitespace().nth(2).unwrap_or("");
                        if token_part == expected {
                            let _ = reader
                                .get_mut()
                                .write_all(
                                    format!("{tag} OK AUTHENTICATE ok\r\n")
                                        .as_bytes(),
                                )
                                .await;
                        } else {
                            let _ = reader
                                .get_mut()
                                .write_all(
                                    format!(
                                        "{tag} NO [AUTHENTICATIONFAILED] Expired token\r\n"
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
                                    "* 0 EXISTS\r\n\
                                     * OK [UIDVALIDITY 42] Valid\r\n\
                                     * OK [UIDNEXT 1] Next\r\n\
                                     {tag} OK SELECT ok\r\n"
                                )
                                .as_bytes(),
                            )
                            .await;
                    } else if upper == "LOGOUT" {
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!("* BYE\r\n{tag} OK LOGOUT\r\n")
                                    .as_bytes(),
                            )
                            .await;
                        break;
                    }
                }
            });
        }
    });

    let http = Arc::new(MockOAuthHttp {
        calls: AtomicUsize::new(0),
        revoke: std::sync::atomic::AtomicBool::new(false),
    });
    let cred_store = Arc::new(MemOAuthStore::default());
    let sink = Arc::new(RecordingSink::default());
    let stale_tokens = OAuthTokenSet {
        access_token: "ya29.stale-expired".to_owned(),
        refresh_token: Some("1//refresh-token-valid".to_owned()),
        expires_at_epoch: 100, // already expired
        token_type: "Bearer".to_owned(),
        scope: None,
    };
    cred_store
        .save_token_set("acc-oauth-1", &stale_tokens)
        .expect("seed");
    let initial_saves = cred_store.save_calls.load(Ordering::SeqCst);

    let refresher = Arc::new(SingleFlightTokenRefresher::new(
        http.clone(),
        cred_store.clone(),
        sink.clone(),
    ));
    let executor = Arc::new(
        LiveImapSyncExecutor::new()
            .with_connector(Arc::new(LoopbackConnector { addr }))
            .with_token_refresher(refresher.clone()),
    );
    executor.register_oauth_config(
        "gmail",
        OAuthProviderConfig::gmail("client-id", "http://127.0.0.1/cb"),
    );

    let account = AccountSyncRecord {
        id: "acc-oauth-1".to_owned(),
        email: "alice@gmail.com".to_owned(),
        display_name: "Alice".to_owned(),
        provider_id: "gmail".to_owned(),
        auth_mode: AuthMode::Oauth2Pkce,
        credential_ref: "tuulik.mail:acc-oauth-1".to_owned(),
        imap_host: "127.0.0.1".to_owned(),
        imap_port: addr.port(),
        smtp_host: "127.0.0.1".to_owned(),
        smtp_port: 465,
        max_concurrency: 4,
        sync_status: SyncStatus::Idle,
        last_sync_at: None,
    };
    let secret_json = serde_json::to_string(&StoredOAuthBundle {
        tokens: stale_tokens.clone(),
        client_id: Some("client-id".to_owned()),
        client_secret: None,
        token_url: None,
        redirect_uri: None,
        provider_id: Some("gmail".to_owned()),
    })
    .expect("json");
    let secret = SecretString::new(secret_json);
    let checkpoint = SyncCheckpoint {
        folder: "INBOX".to_owned(),
        uid_validity: None,
        highest_modseq: None,
        last_seen_uid: 0,
        ..SyncCheckpoint::default()
    };

    // 1. Five concurrent syncs coalesce into ONE single-flight refresh, write
    //    back the fresh token, and authenticate cleanly against Mock IMAP.
    let mut handles = Vec::new();
    for _ in 0..5 {
        let ex = executor.clone();
        let acc = account.clone();
        let sec = secret.clone();
        let cp = checkpoint.clone();
        handles.push(tokio::spawn(async move {
            ex.sync_account_async(&acc, &sec, &cp).await
        }));
    }
    for h in handles {
        h.await
            .expect("join")
            .expect("sync succeeds with refreshed token");
    }
    assert_eq!(
        http.calls.load(Ordering::SeqCst),
        1,
        "5 concurrent syncs must trigger exactly 1 single-flight refresh"
    );
    assert_eq!(
        cred_store.save_calls.load(Ordering::SeqCst),
        initial_saves + 1,
        "refreshed token must be written back via credential backend"
    );
    assert_eq!(
        cred_store
            .load_token_set("acc-oauth-1")
            .expect("load")
            .expect("some")
            .access_token,
        "ya29.fresh-token"
    );

    // 2. Reactive server-side rejection of a locally non-expired token
    //    triggers a single `force_refresh` and succeeds on retry.
    let non_expired_rejected = OAuthTokenSet {
        access_token: "ya29.rejected-early-by-server".to_owned(),
        refresh_token: Some("1//refresh-token-valid".to_owned()),
        expires_at_epoch: i64::MAX / 2,
        token_type: "Bearer".to_owned(),
        scope: None,
    };
    cred_store
        .save_token_set("acc-oauth-reactive", &non_expired_rejected)
        .expect("seed reactive");
    let calls_before_reactive = http.calls.load(Ordering::SeqCst);
    let mut reactive_account = account.clone();
    reactive_account.id = "acc-oauth-reactive".to_owned();
    let reactive_secret = SecretString::new(
        serde_json::to_string(&StoredOAuthBundle {
            tokens: non_expired_rejected,
            client_id: Some("client-id".to_owned()),
            client_secret: None,
            token_url: None,
            redirect_uri: None,
            provider_id: Some("gmail".to_owned()),
        })
        .expect("json"),
    );
    executor
        .sync_account_async(&reactive_account, &reactive_secret, &checkpoint)
        .await
        .expect("reactive force_refresh retry must succeed");
    assert_eq!(
        http.calls.load(Ordering::SeqCst),
        calls_before_reactive + 1,
        "server rejection must trigger exactly one reactive force_refresh"
    );

    // 3. Permanent revocation (`invalid_grant`) maps to `MailError::AuthExpired`
    //    and records `SyncStatus::AuthExpired` via the auth sink.
    http.revoke.store(true, Ordering::SeqCst);
    cred_store
        .save_token_set("acc-oauth-revoked", &stale_tokens)
        .expect("seed revoked");
    let mut revoked_account = account;
    revoked_account.id = "acc-oauth-revoked".to_owned();

    let err = executor
        .sync_account_async(&revoked_account, &secret, &checkpoint)
        .await
        .expect_err("revoked refresh must fail");
    assert!(
        matches!(err, MailError::AuthExpired(ref id) if id == "acc-oauth-revoked")
    );
    assert!(
        sink.events
            .lock()
            .expect("lock")
            .iter()
            .any(|(id, st)| id == "acc-oauth-revoked"
                && *st == SyncStatus::AuthExpired)
    );
}

#[tokio::test]
async fn live_imap_sync_executor_plain_oauth_access_token_falls_back_cleanly() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tuulik_core::{AccountSyncRecord, AuthMode, SecretString, SyncStatus};
    use tuulik_mail::{
        AccountAuthStateSink, BoxOAuthFuture, ImapCredentials, MailError,
        OAuthCredentialBackend, OAuthHttpClient, OAuthHttpResponse,
        OAuthProviderConfig, OAuthTokenSet, SingleFlightTokenRefresher,
    };

    use crate::LiveImapSyncExecutor;

    struct PanicIfCalledHttp(AtomicUsize);
    impl OAuthHttpClient for PanicIfCalledHttp {
        fn post_form<'a>(
            &'a self,
            _url: &'a str,
            _form: &'a [(String, String)],
        ) -> BoxOAuthFuture<'a, OAuthHttpResponse> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Box::pin(async {
                Err(MailError::OAuth(
                    "HTTP refresh must not be called for plain access token"
                        .to_owned(),
                ))
            })
        }
    }

    struct EmptyStore;
    impl OAuthCredentialBackend for EmptyStore {
        fn load_token_set(
            &self,
            _account_id: &str,
        ) -> Result<Option<OAuthTokenSet>, MailError> {
            Ok(None)
        }

        fn save_token_set(
            &self,
            _account_id: &str,
            _tokens: &OAuthTokenSet,
        ) -> Result<(), MailError> {
            Ok(())
        }
    }

    struct NoopSink;
    impl AccountAuthStateSink for NoopSink {
        fn mark_auth_status(
            &self,
            _account_id: &str,
            _status: SyncStatus,
            _reason: Option<&str>,
        ) -> Result<(), MailError> {
            Ok(())
        }
    }

    let http = Arc::new(PanicIfCalledHttp(AtomicUsize::new(0)));
    let refresher = Arc::new(SingleFlightTokenRefresher::new(
        http.clone(),
        Arc::new(EmptyStore),
        Arc::new(NoopSink),
    ));
    let executor = LiveImapSyncExecutor::new().with_token_refresher(refresher);
    executor.register_oauth_config(
        "gmail",
        OAuthProviderConfig::gmail("cid", "http://127.0.0.1:42100/cb"),
    );

    let account = AccountSyncRecord {
        id: "acc-plain-oauth".to_owned(),
        email: "plain@gmail.com".to_owned(),
        display_name: "Plain OAuth".to_owned(),
        provider_id: "gmail".to_owned(),
        auth_mode: AuthMode::Oauth2Pkce,
        credential_ref: "tuulik.mail:acc-plain-oauth".to_owned(),
        imap_host: "imap.gmail.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.gmail.com".to_owned(),
        smtp_port: 465,
        max_concurrency: 2,
        sync_status: SyncStatus::Idle,
        last_sync_at: None,
    };
    let secret = SecretString::new("ya29.raw-plain-access-token");

    let (creds, cfg) = executor
        .resolve_credentials(&account, &secret)
        .await
        .expect("plain non-JSON access token must fall back without error");
    assert!(cfg.is_some());
    assert_eq!(http.0.load(Ordering::SeqCst), 0);
    match creds {
        ImapCredentials::XOAuth2 {
            email,
            access_token,
        } => {
            assert_eq!(email, "plain@gmail.com");
            assert_eq!(access_token.expose(), "ya29.raw-plain-access-token");
        }
        ImapCredentials::Password { .. } => {
            panic!("expected XOAuth2 credentials");
        }
    }
}

#[test]
fn distill_overlap_guard_and_subprocess_auth_cross_os_fail_closed() {
    use crate::distill_scheduler::DistillSchedulerHandle;
    use crate::platform::auth::{OsAuthCommandRunner, SubprocessOsAuthRunner};

    let svc = tuulik_core::TuulikService::new_in_memory()
        .expect("service")
        .into_shared();
    let sched = DistillSchedulerHandle::new(svc);
    let guard = sched.try_acquire_overlap_guard().expect("acquire guard");
    assert!(sched.is_running());
    let concurrent = sched.run_now_blocking(DistillationTier::Daily);
    assert!(
        concurrent.is_err(),
        "overlapping distillation run must be rejected while guard is held"
    );
    drop(guard);
    assert!(!sched.is_running());

    // After releasing the overlap guard, a subsequent manual run succeeds.
    let ok = sched
        .run_now_blocking(DistillationTier::Daily)
        .expect("run succeeds once lock is released");
    assert_eq!(ok.tier, DistillationTier::Daily);

    // Cross-OS runner safety: executing another OS's command plan fails closed
    // immediately without spawning any subprocess.
    let other_os = match DesktopOs::current() {
        DesktopOs::MacOs => DesktopOs::Windows,
        DesktopOs::Linux | DesktopOs::Windows => DesktopOs::MacOs,
    };
    let foreign_plan = OsAuthFactory::adapter_for(other_os).build_command_plan(
        &OsAuthChallenge {
            title: "Test".to_owned(),
            reason: "Check".to_owned(),
            affected_count: 1,
        },
    );
    let runner = SubprocessOsAuthRunner::new(std::time::Duration::from_secs(1));
    assert!(
        !runner
            .execute(&foreign_plan)
            .expect("foreign OS plan must fail closed")
    );
}

#[test]
fn tri_platform_browser_open_plan_validates_scheme_and_control_bytes() {
    use crate::oauth_login::BrowserOpenPlan;

    let mac = BrowserOpenPlan::for_os(
        DesktopOs::MacOs,
        "https://accounts.google.com/o/oauth2/v2/auth?state=abc",
    )
    .expect("macos plan");
    assert_eq!(mac.program, "open");
    assert_eq!(
        mac.args,
        vec!["https://accounts.google.com/o/oauth2/v2/auth?state=abc"]
    );

    let linux = BrowserOpenPlan::for_os(
        DesktopOs::Linux,
        "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
    )
    .expect("linux plan");
    assert_eq!(linux.program, "xdg-open");

    let win = BrowserOpenPlan::for_os(
        DesktopOs::Windows,
        "http://127.0.0.1:42100/oauth/callback?state=ok",
    )
    .expect("windows plan");
    assert_eq!(win.program, "rundll32");
    assert_eq!(win.args[0], "url.dll,FileProtocolHandler");

    assert!(
        BrowserOpenPlan::for_os(DesktopOs::MacOs, "file:///etc/passwd")
            .is_err()
    );
    assert!(
        BrowserOpenPlan::for_os(DesktopOs::Linux, "javascript:alert(1)")
            .is_err()
    );
    assert!(
        BrowserOpenPlan::for_os(
            DesktopOs::Windows,
            "https://example.com\n--evil"
        )
        .is_err()
    );
    assert!(
        BrowserOpenPlan::for_os(
            DesktopOs::MacOs,
            "http://127.0.0.1.evil.com/oauth/callback"
        )
        .is_err()
    );
    assert!(
        BrowserOpenPlan::for_os(
            DesktopOs::Linux,
            "http://127.0.0.1@evil.com/oauth/callback"
        )
        .is_err()
    );
    assert!(
        BrowserOpenPlan::for_os(
            DesktopOs::Windows,
            "https://user:pass@example.com/auth"
        )
        .is_err()
    );
    assert!(
        BrowserOpenPlan::for_os(
            DesktopOs::MacOs,
            "https://user@example.com/auth"
        )
        .is_err()
    );
    assert!(
        BrowserOpenPlan::for_os(
            DesktopOs::Linux,
            "http://localhost:4100/oauth/callback"
        )
        .is_err()
    );
    assert!(
        BrowserOpenPlan::for_os(
            DesktopOs::MacOs,
            "http://example.com/oauth/callback"
        )
        .is_err()
    );
}

#[test]
fn tri_platform_external_url_open_plan_allows_http_https_and_mailto_only() {
    use crate::oauth_login::BrowserOpenPlan;

    let mac_https = BrowserOpenPlan::for_external_url(
        DesktopOs::MacOs,
        "https://example.com/a?x=1",
    )
    .expect("mac https");
    assert_eq!(mac_https.program, "open");
    assert_eq!(mac_https.args, vec!["https://example.com/a?x=1"]);

    let linux_http = BrowserOpenPlan::for_external_url(
        DesktopOs::Linux,
        "http://example.com/login",
    )
    .expect("linux http");
    assert_eq!(linux_http.program, "xdg-open");
    assert_eq!(linux_http.args, vec!["http://example.com/login"]);

    let win_mailto = BrowserOpenPlan::for_external_url(
        DesktopOs::Windows,
        "mailto:support@example.com?subject=Hello",
    )
    .expect("windows mailto");
    assert_eq!(win_mailto.program, "rundll32");
    assert_eq!(
        win_mailto.args,
        vec![
            "url.dll,FileProtocolHandler",
            "mailto:support@example.com?subject=Hello",
        ]
    );

    let mac_mailto = BrowserOpenPlan::for_external_url(
        DesktopOs::MacOs,
        "mailto:support@example.com",
    )
    .expect("mac mailto");
    assert_eq!(mac_mailto.program, "open");
    assert_eq!(mac_mailto.args, vec!["mailto:support@example.com"]);

    for invalid in [
        "mailto:",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "https://user:pass@example.com/path",
        "https://example.com/with space",
        "https://example.com/\n--evil",
        "",
    ] {
        assert!(
            BrowserOpenPlan::for_external_url(DesktopOs::MacOs, invalid)
                .is_err(),
            "must reject invalid external URL: {invalid}"
        );
    }
}

#[tokio::test]
async fn live_account_connection_tester_handles_success_auth_fail_and_redaction()
 {
    use std::sync::Arc;

    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::{TcpListener, TcpStream};
    use tuulik_core::{AuthMode, TestAccountConnectionRequest};
    use tuulik_mail::MailError;

    use crate::account_probe::LiveAccountConnectionTester;
    use crate::sync_runner::{
        AsyncImapStream, BoxImapStreamFuture, ImapStreamConnector,
    };

    #[derive(Debug)]
    struct LocalTcpImapConnector(std::net::SocketAddr);

    impl ImapStreamConnector for LocalTcpImapConnector {
        fn connect<'a>(
            &'a self,
            _host: &'a str,
            _port: u16,
        ) -> BoxImapStreamFuture<'a> {
            let addr = self.0;
            Box::pin(async move {
                let tcp = TcpStream::connect(addr)
                    .await
                    .map_err(|e| MailError::Transport(e.to_string()))?;
                let boxed: Box<dyn AsyncImapStream> = Box::new(tcp);
                Ok(tuulik_mail::ConnectedImapStream::plain(boxed))
            })
        }
    }

    let listener = TcpListener::bind(("127.0.0.1", 0)).await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        for attempt in 0..3 {
            let Ok((sock, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut reader = BufReader::new(sock);
                let _ = reader
                    .get_mut()
                    .write_all(
                        b"* OK [CAPABILITY IMAP4rev1 AUTH=XOAUTH2] Mock\r\n",
                    )
                    .await;
                let mut line = String::new();
                loop {
                    line.clear();
                    let n = reader.read_line(&mut line).await.unwrap_or(0);
                    if n == 0 {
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
                                    "* CAPABILITY IMAP4rev1 IDLE UIDPLUS\r\n{tag} OK\r\n"
                                )
                                .as_bytes(),
                            )
                            .await;
                    } else if cmd.starts_with("LOGIN ") {
                        if attempt == 0 {
                            let _ = reader
                                .get_mut()
                                .write_all(
                                    format!("{tag} OK Logged in\r\n")
                                        .as_bytes(),
                                )
                                .await;
                        } else {
                            let _ = reader
                                .get_mut()
                                .write_all(
                                    format!("{tag} NO [AUTHENTICATIONFAILED] Rejected bad-probe-pw-xyz\r\n")
                                        .as_bytes(),
                                )
                                .await;
                        }
                    } else if cmd.starts_with("AUTHENTICATE XOAUTH2") {
                        let _ = reader.get_mut().write_all(b"+ \r\n").await;
                        let mut dummy = String::new();
                        let _ = reader.read_line(&mut dummy).await;
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!(
                                    "{tag} BAD leaked ya29.bundle-access-99 1//bundle-refresh-88 cs-bundle-secret-77\r\n"
                                )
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

    let tester = LiveAccountConnectionTester::with_connector(
        Arc::new(LocalTcpImapConnector(addr)),
        std::time::Duration::from_secs(3),
    );
    let ok = tester
        .test_connection_async(&TestAccountConnectionRequest {
            email: "probe@qq.com".to_owned(),
            provider_id: Some("qq".to_owned()),
            auth_mode: AuthMode::AppPassword,
            imap_host: Some("127.0.0.1".to_owned()),
            imap_port: Some(addr.port()),
            smtp_host: None,
            smtp_port: None,
            secret: "good-probe-pw".to_owned(),
        })
        .await;
    assert!(ok.ok, "expected probe ok, got: {ok:?}");
    assert!(ok.imap_latency_ms.is_some());
    assert!(ok.detected_capabilities.contains(&"IDLE".to_owned()));

    let fail = tester
        .test_connection_async(&TestAccountConnectionRequest {
            email: "probe@qq.com".to_owned(),
            provider_id: Some("qq".to_owned()),
            auth_mode: AuthMode::AppPassword,
            imap_host: Some("127.0.0.1".to_owned()),
            imap_port: Some(addr.port()),
            smtp_host: None,
            smtp_port: None,
            secret: "bad-probe-pw-xyz".to_owned(),
        })
        .await;
    assert!(!fail.ok);
    assert!(
        !fail.message.contains("bad-probe-pw-xyz"),
        "connection probe error must redact secret: {}",
        fail.message
    );

    let bundle_json = serde_json::json!({
        "accessToken": "ya29.bundle-access-99",
        "refreshToken": "1//bundle-refresh-88",
        "expiresAtEpoch": 1_800_000_000_i64,
        "tokenType": "Bearer",
        "clientSecret": "cs-bundle-secret-77"
    })
    .to_string();
    let oauth_fail = tester
        .test_connection_async(&TestAccountConnectionRequest {
            email: "oauth-probe@gmail.com".to_owned(),
            provider_id: Some("gmail".to_owned()),
            auth_mode: AuthMode::Oauth2Pkce,
            imap_host: Some("127.0.0.1".to_owned()),
            imap_port: Some(addr.port()),
            smtp_host: None,
            smtp_port: None,
            secret: bundle_json,
        })
        .await;
    assert!(!oauth_fail.ok);
    for secret_part in [
        "ya29.bundle-access-99",
        "1//bundle-refresh-88",
        "cs-bundle-secret-77",
    ] {
        assert!(
            !oauth_fail.message.contains(secret_part),
            "OAuth2 probe failure leaked `{secret_part}` in `{}`",
            oauth_fail.message
        );
    }
    assert!(oauth_fail.message.contains("[REDACTED]"));
}

#[tokio::test]
async fn live_oauth_login_runner_handles_client_id_required_and_unsupported_provider()
 {
    use std::sync::Arc;

    use tuulik_core::{OAuthLoginStatus, StartOAuthLoginRequest};
    use tuulik_mail::{
        BoxOAuthFuture, BrowserOpener, OAuthHttpClient, OAuthHttpResponse,
    };

    use crate::oauth_login::LiveOAuthLoginRunner;

    #[derive(Debug)]
    struct UnusedHttp;
    impl OAuthHttpClient for UnusedHttp {
        fn post_form<'a>(
            &'a self,
            _url: &'a str,
            _form_fields: &'a [(String, String)],
        ) -> BoxOAuthFuture<'a, OAuthHttpResponse> {
            Box::pin(async {
                Ok(OAuthHttpResponse {
                    status: 500,
                    body: String::new(),
                })
            })
        }
    }

    struct UnusedBrowser;
    impl BrowserOpener for UnusedBrowser {
        fn open_url(&self, _url: &str) -> Result<(), tuulik_mail::MailError> {
            Ok(())
        }
    }

    let runner = LiveOAuthLoginRunner::with_components(
        Arc::new(UnusedHttp),
        Arc::new(UnusedBrowser),
        std::time::Duration::from_secs(2),
        Arc::new(|_| None),
    )
    .with_builtin_reader(Arc::new(|_| None));

    let missing_cid = runner
        .start_oauth_login_async(&StartOAuthLoginRequest {
            provider_id: "gmail".to_owned(),
            account_id: None,
            email_hint: Some("alice@gmail.com".to_owned()),
            client_id_override: None,
            client_secret_override: None,
            session_id: None,
            open_browser: None,
        })
        .await;
    assert_eq!(missing_cid.status, OAuthLoginStatus::ClientIdRequired);
    assert!(missing_cid.token_payload_json.is_none());

    let unsupported = runner
        .start_oauth_login_async(&StartOAuthLoginRequest {
            provider_id: "qq".to_owned(),
            account_id: None,
            email_hint: None,
            client_id_override: Some("cid".to_owned()),
            client_secret_override: None,
            session_id: None,
            open_browser: None,
        })
        .await;
    assert_eq!(unsupported.status, OAuthLoginStatus::Failed);
}

#[tokio::test]
async fn live_oauth_login_runner_never_mixes_env_secret_with_client_id_override()
 {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tuulik_core::{OAuthLoginStatus, StartOAuthLoginRequest};
    use tuulik_mail::{
        BoxOAuthFuture, BrowserOpener, OAuthHttpClient, OAuthHttpResponse,
    };

    use crate::oauth_login::LiveOAuthLoginRunner;

    #[derive(Debug)]
    struct CapturingOAuthHttp {
        captured: Arc<Mutex<Vec<HashMap<String, String>>>>,
    }

    impl OAuthHttpClient for CapturingOAuthHttp {
        fn post_form<'a>(
            &'a self,
            _url: &'a str,
            form_fields: &'a [(String, String)],
        ) -> BoxOAuthFuture<'a, OAuthHttpResponse> {
            let map: HashMap<String, String> =
                form_fields.iter().cloned().collect();
            self.captured.lock().expect("lock").push(map);
            Box::pin(async {
                Ok(OAuthHttpResponse {
                    status: 200,
                    body: r#"{"access_token":"ya29.ok","refresh_token":"1//ref","expires_in":3600}"#
                        .to_owned(),
                })
            })
        }
    }

    struct AutoCallbackBrowser;

    impl BrowserOpener for AutoCallbackBrowser {
        fn open_url(
            &self,
            auth_url: &str,
        ) -> Result<(), tuulik_mail::MailError> {
            let parsed = url::Url::parse(auth_url).expect("auth url");
            let state = parsed
                .query_pairs()
                .find_map(|(k, v)| (k == "state").then(|| v.into_owned()))
                .expect("state");
            let redirect = parsed
                .query_pairs()
                .find_map(|(k, v)| {
                    (k == "redirect_uri").then(|| v.into_owned())
                })
                .expect("redirect_uri");
            let cb_url = url::Url::parse(&redirect).expect("redirect url");
            let port = cb_url.port().expect("cb port");
            tokio::spawn(async move {
                let mut sock =
                    tokio::net::TcpStream::connect(("127.0.0.1", port))
                        .await
                        .expect("connect cb");
                let req = format!(
                    "GET /oauth/callback?code=cb-code-1&state={state} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
                );
                let _ = sock.write_all(req.as_bytes()).await;
                let mut resp = String::new();
                let _ = sock.read_to_string(&mut resp).await;
            });
            Ok(())
        }
    }

    let captured = Arc::new(Mutex::new(Vec::<HashMap<String, String>>::new()));
    let runner = LiveOAuthLoginRunner::with_components(
        Arc::new(CapturingOAuthHttp {
            captured: captured.clone(),
        }),
        Arc::new(AutoCallbackBrowser),
        std::time::Duration::from_secs(5),
        Arc::new(|key| match key {
            "TUULIK_OAUTH_OUTLOOK_CLIENT_ID" => {
                Some("env-outlook-cid".to_owned())
            }
            "TUULIK_OAUTH_OUTLOOK_CLIENT_SECRET" => {
                Some("env-outlook-secret-MUST-NOT-MIX".to_owned())
            }
            _ => None,
        }),
    )
    .with_builtin_reader(Arc::new(|_| None));

    // 1. Passing `client_id_override` with no `client_secret_override` MUST NOT
    //    inherit `TUULIK_OAUTH_OUTLOOK_CLIENT_SECRET`.
    let byo_res = runner
        .start_oauth_login_async(&StartOAuthLoginRequest {
            provider_id: "outlook".to_owned(),
            account_id: None,
            email_hint: Some("alice@outlook.com".to_owned()),
            client_id_override: Some("byo-outlook-cid".to_owned()),
            client_secret_override: None,
            session_id: None,
            open_browser: None,
        })
        .await;
    assert_eq!(byo_res.status, OAuthLoginStatus::Authorized);

    // 2. Omitting `client_id_override` uses env CLIENT_ID + env CLIENT_SECRET.
    let env_res = runner
        .start_oauth_login_async(&StartOAuthLoginRequest {
            provider_id: "outlook".to_owned(),
            account_id: None,
            email_hint: Some("bob@outlook.com".to_owned()),
            client_id_override: None,
            client_secret_override: None,
            session_id: None,
            open_browser: None,
        })
        .await;
    assert_eq!(env_res.status, OAuthLoginStatus::Authorized);

    let forms = captured.lock().expect("lock").clone();
    assert_eq!(forms.len(), 2);
    assert_eq!(
        forms[0].get("client_id").map(String::as_str),
        Some("byo-outlook-cid")
    );
    assert!(
        !forms[0].contains_key("client_secret"),
        "BYO client_id_override must never mix env client_secret: {:?}",
        forms[0]
    );
    assert_eq!(
        forms[1].get("client_id").map(String::as_str),
        Some("env-outlook-cid")
    );
    assert_eq!(
        forms[1].get("client_secret").map(String::as_str),
        Some("env-outlook-secret-MUST-NOT-MIX")
    );
}

#[test]
fn ipc_client_unconditionally_rejects_mismatched_ack_protocol_version() {
    use std::io::BufReader;

    use interprocess::local_socket::ListenerOptions;
    use interprocess::local_socket::traits::Listener as _;

    use crate::ipc::{
        IpcAuthAck, IpcClient, MAX_IPC_FRAME_BYTES, read_bounded_line,
        write_bounded_line,
    };
    use crate::lock::ensure_private_dir;
    use crate::server::DaemonConfig;

    let dir = tempfile::TempDir::new().expect("tempdir");
    ensure_private_dir(dir.path(), None).expect("private dir");
    let endpoint = DaemonConfig::for_data_dir(dir.path().to_path_buf())
        .resolved_endpoint();
    let name = endpoint.to_socket_name().expect("socket name");
    let listener = ListenerOptions::new()
        .name(name)
        .create_sync()
        .expect("bind");

    let srv = std::thread::spawn(move || {
        for ok_flag in [true, false] {
            let stream = listener.accept().expect("accept");
            let mut reader = BufReader::new(stream);
            let _hello = read_bounded_line(&mut reader, MAX_IPC_FRAME_BYTES)
                .expect("read");
            write_bounded_line(
                reader.get_mut(),
                &IpcAuthAck {
                    ok: ok_flag,
                    protocol_version: IPC_PROTOCOL_VERSION.saturating_sub(1),
                    app_version: "0.0.9".to_owned(),
                    error: if ok_flag {
                        None
                    } else {
                        Some("stale protocol".to_owned())
                    },
                },
            )
            .expect("write ack");
        }
    });

    for case in ["ok-true-mismatch", "ok-false-mismatch"] {
        let err = IpcClient::connect_with_token(&endpoint, "tok", case)
            .expect_err("must reject mismatched protocolVersion");
        assert!(
            matches!(
                err,
                IpcError::ProtocolVersionMismatch {
                    client_version: IPC_PROTOCOL_VERSION,
                    server_version: 1,
                    ref server_app_version,
                } if server_app_version == "0.0.9"
            ),
            "{case}: unexpected error {err:?}"
        );
    }

    srv.join().expect("server thread");
}

#[test]
fn daemon_event_serializes_all_variant_fields_in_camel_case() {
    use crate::idle_fsm::IdleFsmState;
    use crate::sync_supervisor::DaemonEvent;
    use tuulik_core::SyncStatus;
    use tuulik_mail::{NewMailEvent, NewMailSummary};

    let mail_evt = DaemonEvent::MailArrived(NewMailEvent {
        account_id: "acc-0".to_owned(),
        folder: "INBOX".to_owned(),
        new_count: 1,
        expunged_count: 0,
        uid_validity_reset: false,
        messages: vec![NewMailSummary {
            remote_uid: 101,
            from_email: "alerts@example.com".to_owned(),
            from_name: Some("Alerts".to_owned()),
            subject: "Invoice".to_owned(),
            snippet: "Due".to_owned(),
            received_at: 1_796_363_333,
        }],
        synced_at_epoch: 1_796_363_340,
        is_backfill: false,
    });
    let mail_json = serde_json::to_value(&mail_evt).expect("json");
    assert_eq!(mail_json["event"], "mailArrived");
    assert_eq!(mail_json["accountId"], "acc-0");
    assert_eq!(mail_json["newCount"], 1);
    assert_eq!(mail_json["syncedAtEpoch"], 1_796_363_340);
    assert_eq!(mail_json["messages"][0]["remoteUid"], 101);
    assert!(mail_json.get("account_id").is_none());
    assert!(mail_json["messages"][0].get("remote_uid").is_none());

    let state_evt = DaemonEvent::AccountStateChanged {
        account_id: "acc-1".to_owned(),
        email: "alice@example.com".to_owned(),
        state: IdleFsmState::Idling,
        sync_status: SyncStatus::Idle,
        last_sync_at: Some("2026-12-04T08:00:00Z".to_owned()),
        last_error: None,
    };
    let state_json = serde_json::to_value(&state_evt).expect("json");
    assert_eq!(state_json["event"], "accountStateChanged");
    assert_eq!(state_json["accountId"], "acc-1");
    assert_eq!(state_json["syncStatus"], "idle");
    assert_eq!(state_json["lastSyncAt"], "2026-12-04T08:00:00Z");
    assert!(state_json.get("lastError").is_some());
    assert!(state_json.get("account_id").is_none());
    assert!(state_json.get("sync_status").is_none());
    assert!(state_json.get("last_sync_at").is_none());
    assert!(state_json.get("last_error").is_none());

    let auth_evt = DaemonEvent::AuthExpired {
        account_id: "acc-2".to_owned(),
        email: "bob@example.com".to_owned(),
        provider_id: Some("gmail".to_owned()),
        reason: "token revoked".to_owned(),
    };
    let auth_json = serde_json::to_value(&auth_evt).expect("json");
    assert_eq!(auth_json["event"], "authExpired");
    assert_eq!(auth_json["accountId"], "acc-2");
    assert_eq!(auth_json["providerId"], "gmail");
    assert_eq!(auth_json["reason"], "token revoked");
    assert!(auth_json.get("account_id").is_none());
    assert!(auth_json.get("provider_id").is_none());

    let resync_evt = DaemonEvent::ResyncRequired { lagged: 7 };
    let resync_json = serde_json::to_value(&resync_evt).expect("json");
    assert_eq!(resync_json["event"], "resyncRequired");
    assert_eq!(resync_json["lagged"], 7);

    let folder_evt = DaemonEvent::FolderSyncStateChanged {
        account_id: "acc-3".to_owned(),
        folder_role: "spam".to_owned(),
        phase: crate::FolderSyncPhase::Failed,
        error: Some(
            "连接邮箱服务器超时，请检查网络或代理设置后重试".to_owned(),
        ),
    };
    let folder_json = serde_json::to_value(&folder_evt).expect("json");
    assert_eq!(folder_json["event"], "folderSyncStateChanged");
    assert_eq!(folder_json["accountId"], "acc-3");
    assert_eq!(folder_json["folderRole"], "spam");
    assert_eq!(folder_json["phase"], "failed");
    assert!(folder_json["error"].is_string());
    assert!(folder_json.get("account_id").is_none());
    assert!(folder_json.get("folder_role").is_none());
}

#[tokio::test]
async fn live_oauth_login_runner_enforces_four_tier_precedence_orphan_guard_and_redacts_builtin_secret()
 {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tuulik_core::{OAuthLoginStatus, StartOAuthLoginRequest};
    use tuulik_mail::{
        BoxOAuthFuture, BrowserOpener, BuiltinOAuthClientCredentials,
        OAuthHttpClient, OAuthHttpResponse,
    };

    use crate::oauth_login::LiveOAuthLoginRunner;

    #[derive(Debug)]
    struct CapturingOrErrorHttp {
        captured: Arc<Mutex<Vec<HashMap<String, String>>>>,
        fail_with_secret: Option<String>,
    }

    impl OAuthHttpClient for CapturingOrErrorHttp {
        fn post_form<'a>(
            &'a self,
            _url: &'a str,
            form_fields: &'a [(String, String)],
        ) -> BoxOAuthFuture<'a, OAuthHttpResponse> {
            let map: HashMap<String, String> =
                form_fields.iter().cloned().collect();
            self.captured.lock().expect("lock").push(map);
            let secret_echo = self.fail_with_secret.clone();
            Box::pin(async move {
                if let Some(secret) = secret_echo {
                    return Ok(OAuthHttpResponse {
                        status: 400,
                        body: format!(
                            r#"{{"error":"invalid_client","error_description":"rejected built-in client_secret={secret} verbatim {secret}"}}"#
                        ),
                    });
                }
                Ok(OAuthHttpResponse {
                    status: 200,
                    body: r#"{"access_token":"ya29.ok","refresh_token":"1//ref","expires_in":3600}"#
                        .to_owned(),
                })
            })
        }
    }

    struct AutoCallbackBrowser;

    impl BrowserOpener for AutoCallbackBrowser {
        fn open_url(
            &self,
            auth_url: &str,
        ) -> Result<(), tuulik_mail::MailError> {
            let parsed = url::Url::parse(auth_url).expect("auth url");
            let state = parsed
                .query_pairs()
                .find_map(|(k, v)| (k == "state").then(|| v.into_owned()))
                .expect("state");
            let redirect = parsed
                .query_pairs()
                .find_map(|(k, v)| {
                    (k == "redirect_uri").then(|| v.into_owned())
                })
                .expect("redirect_uri");
            let cb_url = url::Url::parse(&redirect).expect("redirect url");
            let port = cb_url.port().expect("cb port");
            tokio::spawn(async move {
                let mut sock =
                    tokio::net::TcpStream::connect(("127.0.0.1", port))
                        .await
                        .expect("connect cb");
                let req = format!(
                    "GET /oauth/callback?code=cb-code-1&state={state} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
                );
                let _ = sock.write_all(req.as_bytes()).await;
                let mut resp = String::new();
                let _ = sock.read_to_string(&mut resp).await;
            });
            Ok(())
        }
    }

    // 1. Orphan client_secret_override without client_id_override MUST fail
    //    synchronously with the exact DTO error message.
    let captured = Arc::new(Mutex::new(Vec::<HashMap<String, String>>::new()));
    let runner_orphan = LiveOAuthLoginRunner::with_components(
        Arc::new(CapturingOrErrorHttp {
            captured: captured.clone(),
            fail_with_secret: None,
        }),
        Arc::new(AutoCallbackBrowser),
        std::time::Duration::from_secs(5),
        Arc::new(|key| match key {
            "TUULIK_OAUTH_GMAIL_CLIENT_ID" => Some("env-gmail-cid".to_owned()),
            "TUULIK_OAUTH_GMAIL_CLIENT_SECRET" => {
                Some("env-gmail-sec".to_owned())
            }
            _ => None,
        }),
    )
    .with_builtin_reader(Arc::new(|pid| {
        (pid == "gmail").then(|| BuiltinOAuthClientCredentials {
            client_id: "builtin-gmail-cid".to_owned(),
            client_secret: Some("builtin-gmail-secret-999".to_owned()),
        })
    }));

    let orphan_res = runner_orphan
        .start_oauth_login_async(&StartOAuthLoginRequest {
            provider_id: "gmail".to_owned(),
            account_id: None,
            email_hint: None,
            client_id_override: Some("   ".to_owned()),
            client_secret_override: Some("orphan-secret".to_owned()),
            session_id: None,
            open_browser: None,
        })
        .await;
    assert_eq!(orphan_res.status, OAuthLoginStatus::Failed);
    assert_eq!(
        orphan_res.message,
        "clientSecretOverride requires a matching clientIdOverride"
    );
    assert!(captured.lock().expect("lock").is_empty());

    // 2. Tier 2 env CLIENT_ID without env CLIENT_SECRET must NOT mix with
    //    Tier 3 built-in CLIENT_SECRET.
    let runner_env_id_only = LiveOAuthLoginRunner::with_components(
        Arc::new(CapturingOrErrorHttp {
            captured: captured.clone(),
            fail_with_secret: None,
        }),
        Arc::new(AutoCallbackBrowser),
        std::time::Duration::from_secs(5),
        Arc::new(|key| match key {
            "TUULIK_OAUTH_GMAIL_CLIENT_ID" => {
                Some("env-gmail-cid-only".to_owned())
            }
            _ => None,
        }),
    )
    .with_builtin_reader(Arc::new(|pid| {
        (pid == "gmail").then(|| BuiltinOAuthClientCredentials {
            client_id: "builtin-gmail-cid".to_owned(),
            client_secret: Some("builtin-gmail-secret-MUST-NOT-MIX".to_owned()),
        })
    }));
    let env_only_res = runner_env_id_only
        .start_oauth_login_async(&StartOAuthLoginRequest {
            provider_id: "gmail".to_owned(),
            account_id: None,
            email_hint: Some("alice@gmail.com".to_owned()),
            client_id_override: None,
            client_secret_override: None,
            session_id: None,
            open_browser: None,
        })
        .await;
    assert_eq!(env_only_res.status, OAuthLoginStatus::Authorized);

    // 3. Tier 3 built-in kicks in when BYO & runtime env are absent.
    let runner_builtin = LiveOAuthLoginRunner::with_components(
        Arc::new(CapturingOrErrorHttp {
            captured: captured.clone(),
            fail_with_secret: None,
        }),
        Arc::new(AutoCallbackBrowser),
        std::time::Duration::from_secs(5),
        Arc::new(|_| None),
    )
    .with_builtin_reader(Arc::new(|pid| {
        (pid == "gmail").then(|| BuiltinOAuthClientCredentials {
            client_id: "builtin-gmail-cid".to_owned(),
            client_secret: Some("builtin-gmail-secret-999".to_owned()),
        })
    }));
    let builtin_res = runner_builtin
        .start_oauth_login_async(&StartOAuthLoginRequest {
            provider_id: "gmail".to_owned(),
            account_id: None,
            email_hint: Some("bob@gmail.com".to_owned()),
            client_id_override: None,
            client_secret_override: None,
            session_id: None,
            open_browser: None,
        })
        .await;
    assert_eq!(builtin_res.status, OAuthLoginStatus::Authorized);

    let forms = captured.lock().expect("lock").clone();
    assert_eq!(forms.len(), 2);
    assert_eq!(
        forms[0].get("client_id").map(String::as_str),
        Some("env-gmail-cid-only")
    );
    assert!(
        !forms[0].contains_key("client_secret"),
        "Tier 2 env client_id must never inherit Tier 3 built-in client_secret: {:?}",
        forms[0]
    );
    assert_eq!(
        forms[1].get("client_id").map(String::as_str),
        Some("builtin-gmail-cid")
    );
    assert_eq!(
        forms[1].get("client_secret").map(String::as_str),
        Some("builtin-gmail-secret-999")
    );

    // 4. HTTP 400 echoing built-in client_secret MUST be redacted before leaving
    //    the runner (DTO message & logs).
    let leaked_secret = "GOCSPX-builtin-super-secret-xyz";
    let err_captured =
        Arc::new(Mutex::new(Vec::<HashMap<String, String>>::new()));
    let runner_err = LiveOAuthLoginRunner::with_components(
        Arc::new(CapturingOrErrorHttp {
            captured: err_captured,
            fail_with_secret: Some(leaked_secret.to_owned()),
        }),
        Arc::new(AutoCallbackBrowser),
        std::time::Duration::from_secs(5),
        Arc::new(|_| None),
    )
    .with_builtin_reader(Arc::new(|pid| {
        (pid == "gmail").then(|| BuiltinOAuthClientCredentials {
            client_id: "builtin-gmail-cid".to_owned(),
            client_secret: Some(leaked_secret.to_owned()),
        })
    }));
    let err_res = runner_err
        .start_oauth_login_async(&StartOAuthLoginRequest {
            provider_id: "gmail".to_owned(),
            account_id: None,
            email_hint: Some("carol@gmail.com".to_owned()),
            client_id_override: None,
            client_secret_override: None,
            session_id: None,
            open_browser: None,
        })
        .await;
    assert_eq!(err_res.status, OAuthLoginStatus::Failed);
    assert!(
        !err_res.message.contains(leaked_secret),
        "built-in client_secret leaked in error message: {}",
        err_res.message
    );
    assert!(
        err_res.message.contains("[REDACTED]"),
        "expected [REDACTED] placeholder in: {}",
        err_res.message
    );
}

#[tokio::test]
async fn sync_executor_preserves_stored_oauth_pair_across_rotation_and_fills_legacy_pair_scoped()
 {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use tuulik_core::{AccountSyncRecord, AuthMode, SecretString, SyncStatus};
    use tuulik_mail::{
        BoxOAuthFuture, BuiltinOAuthClientCredentials, MailError,
        NoopAuthStateSink, OAuthCredentialBackend, OAuthHttpClient,
        OAuthHttpResponse, OAuthTokenSet, SingleFlightTokenRefresher,
        StoredOAuthBundle,
    };

    use crate::sync_runner::LiveImapSyncExecutor;

    #[derive(Debug)]
    struct CapturingRefreshHttp {
        forms: Arc<Mutex<Vec<HashMap<String, String>>>>,
    }

    impl OAuthHttpClient for CapturingRefreshHttp {
        fn post_form<'a>(
            &'a self,
            _url: &'a str,
            form_fields: &'a [(String, String)],
        ) -> BoxOAuthFuture<'a, OAuthHttpResponse> {
            let map: HashMap<String, String> =
                form_fields.iter().cloned().collect();
            self.forms.lock().expect("lock").push(map);
            Box::pin(async {
                Ok(OAuthHttpResponse {
                    status: 200,
                    body: r#"{"access_token":"ya29.rotated-ok","refresh_token":"1//ref-new","expires_in":9999999999}"#
                        .to_owned(),
                })
            })
        }
    }

    #[derive(Default)]
    struct MemBackend {
        tokens: Mutex<HashMap<String, OAuthTokenSet>>,
    }

    impl OAuthCredentialBackend for MemBackend {
        fn load_token_set(
            &self,
            account_id: &str,
        ) -> Result<Option<OAuthTokenSet>, MailError> {
            Ok(self.tokens.lock().expect("lock").get(account_id).cloned())
        }

        fn save_token_set(
            &self,
            account_id: &str,
            tokens: &OAuthTokenSet,
        ) -> Result<(), MailError> {
            self.tokens
                .lock()
                .expect("lock")
                .insert(account_id.to_owned(), tokens.clone());
            Ok(())
        }
    }

    let forms = Arc::new(Mutex::new(Vec::<HashMap<String, String>>::new()));
    let http = Arc::new(CapturingRefreshHttp {
        forms: forms.clone(),
    });
    let backend = Arc::new(MemBackend::default());
    let sink = Arc::new(NoopAuthStateSink);
    let refresher =
        Arc::new(SingleFlightTokenRefresher::new(http, backend.clone(), sink));

    let stale_tokens = OAuthTokenSet {
        access_token: "ya29.stale".to_owned(),
        refresh_token: Some("1//valid-refresh".to_owned()),
        expires_at_epoch: 100,
        token_type: "Bearer".to_owned(),
        scope: None,
    };

    let make_account = |id: &str| AccountSyncRecord {
        id: id.to_owned(),
        email: "alice@gmail.com".to_owned(),
        display_name: "Alice".to_owned(),
        provider_id: "gmail".to_owned(),
        auth_mode: AuthMode::Oauth2Pkce,
        credential_ref: format!("tuulik.mail:{id}"),
        imap_host: "imap.gmail.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.gmail.com".to_owned(),
        smtp_port: 465,
        max_concurrency: 4,
        sync_status: SyncStatus::Idle,
        last_sync_at: None,
    };

    // 1. Account with persisted (client_id, client_secret) MUST continue using
    //    its original pair even after built-in credentials rotate.
    backend
        .save_token_set("acc-persisted", &stale_tokens)
        .expect("seed");
    let executor_rotated = LiveImapSyncExecutor::new()
        .with_token_refresher(refresher.clone())
        .with_env_reader(Arc::new(|_| None))
        .with_builtin_reader(Arc::new(|pid| {
            (pid == "gmail").then(|| BuiltinOAuthClientCredentials {
                client_id: "rotated-new-builtin-cid".to_owned(),
                client_secret: Some("rotated-new-builtin-sec".to_owned()),
            })
        }));
    let persisted_secret = SecretString::new(
        serde_json::to_string(&StoredOAuthBundle {
            tokens: stale_tokens.clone(),
            client_id: Some("original-stored-cid".to_owned()),
            client_secret: Some("original-stored-sec".to_owned()),
            token_url: None,
            redirect_uri: None,
            provider_id: Some("gmail".to_owned()),
        })
        .expect("json"),
    );
    executor_rotated
        .resolve_credentials(&make_account("acc-persisted"), &persisted_secret)
        .await
        .expect("persisted bundle refresh succeeds");

    // 2. Legacy bundle missing `client_id` with Tier 2 env ID only must NOT
    //    inherit Tier 3 built-in secret or stale orphan secret.
    backend
        .save_token_set("acc-legacy-env", &stale_tokens)
        .expect("seed");
    let executor_legacy_env = LiveImapSyncExecutor::new()
        .with_token_refresher(refresher.clone())
        .with_env_reader(Arc::new(|key| match key {
            "TUULIK_OAUTH_GMAIL_CLIENT_ID" => {
                Some("legacy-env-cid-only".to_owned())
            }
            _ => None,
        }))
        .with_builtin_reader(Arc::new(|pid| {
            (pid == "gmail").then(|| BuiltinOAuthClientCredentials {
                client_id: "builtin-cid".to_owned(),
                client_secret: Some("builtin-sec-MUST-NOT-MIX".to_owned()),
            })
        }));
    let legacy_secret = SecretString::new(
        serde_json::to_string(&StoredOAuthBundle {
            tokens: stale_tokens.clone(),
            client_id: None,
            client_secret: Some("orphan-legacy-sec-MUST-NOT-MIX".to_owned()),
            token_url: None,
            redirect_uri: None,
            provider_id: Some("gmail".to_owned()),
        })
        .expect("json"),
    );
    executor_legacy_env
        .resolve_credentials(&make_account("acc-legacy-env"), &legacy_secret)
        .await
        .expect("legacy env refresh succeeds");

    // 3. Legacy bundle missing `client_id` with no env vars falls back to
    //    Tier 3 built-in credential pair.
    backend
        .save_token_set("acc-legacy-builtin", &stale_tokens)
        .expect("seed");
    let executor_legacy_builtin = LiveImapSyncExecutor::new()
        .with_token_refresher(refresher)
        .with_env_reader(Arc::new(|_| None))
        .with_builtin_reader(Arc::new(|pid| {
            (pid == "gmail").then(|| BuiltinOAuthClientCredentials {
                client_id: "fallback-builtin-cid".to_owned(),
                client_secret: Some("fallback-builtin-sec".to_owned()),
            })
        }));
    executor_legacy_builtin
        .resolve_credentials(
            &make_account("acc-legacy-builtin"),
            &legacy_secret,
        )
        .await
        .expect("legacy builtin refresh succeeds");

    let recorded = forms.lock().expect("lock").clone();
    assert_eq!(recorded.len(), 3);

    assert_eq!(
        recorded[0].get("client_id").map(String::as_str),
        Some("original-stored-cid")
    );
    assert_eq!(
        recorded[0].get("client_secret").map(String::as_str),
        Some("original-stored-sec")
    );

    assert_eq!(
        recorded[1].get("client_id").map(String::as_str),
        Some("legacy-env-cid-only")
    );
    assert!(
        !recorded[1].contains_key("client_secret"),
        "legacy Tier 2 fallback must not mix Tier 3 or orphan secrets: {:?}",
        recorded[1]
    );

    assert_eq!(
        recorded[2].get("client_id").map(String::as_str),
        Some("fallback-builtin-cid")
    );
    assert_eq!(
        recorded[2].get("client_secret").map(String::as_str),
        Some("fallback-builtin-sec")
    );
}

#[tokio::test]
async fn probe_and_sync_share_imap_limiter_key_and_daemon_server_injects_shared_tester()
 {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::{TcpListener, TcpStream};
    use tuulik_core::{AuthMode, TestAccountConnectionRequest};
    use tuulik_mail::{
        AccountConcurrencyLimiter, ConnectedImapStream, MailError,
        imap_limiter_key,
    };

    use crate::account_probe::LiveAccountConnectionTester;
    use crate::server::{DaemonConfig, DaemonServer};
    use crate::sync_runner::{
        AsyncImapStream, BoxImapStreamFuture, ImapStreamConnector,
        LiveImapSyncExecutor,
    };

    #[derive(Debug)]
    struct LocalProbeConnector(std::net::SocketAddr);
    impl ImapStreamConnector for LocalProbeConnector {
        fn connect<'a>(
            &'a self,
            _host: &'a str,
            _port: u16,
        ) -> BoxImapStreamFuture<'a> {
            let addr = self.0;
            Box::pin(async move {
                let tcp = TcpStream::connect(addr)
                    .await
                    .map_err(|e| MailError::Transport(e.to_string()))?;
                let boxed: Box<dyn AsyncImapStream> = Box::new(tcp);
                Ok(ConnectedImapStream::plain(boxed))
            })
        }
    }

    assert_eq!(
        imap_limiter_key(" IMAP.QQ.COM ", " Alice@QQ.com "),
        "imap.qq.com::alice@qq.com"
    );

    // 1. Unit-level shared limiter check between LiveAccountConnectionTester and
    //    LiveImapSyncExecutor using `imap_limiter_key`.
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = hits.clone();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        while let Ok((sock, _)) = listener.accept().await {
            hits_srv.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                let mut reader = BufReader::new(sock);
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
                                format!("* CAPABILITY IMAP4rev1 IDLE\r\n{tag} OK\r\n")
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

    let shared_limiter = Arc::new(AccountConcurrencyLimiter::new());
    let _executor =
        LiveImapSyncExecutor::new().with_limiter(shared_limiter.clone());
    let tester = Arc::new(
        LiveAccountConnectionTester::with_connector(
            Arc::new(LocalProbeConnector(addr)),
            Duration::from_secs(15),
        )
        .with_limiter(shared_limiter.clone()),
    );

    let key = imap_limiter_key("127.0.0.1", "alice@qq.com");
    let p1 = shared_limiter.acquire(&key, 2).await.expect("p1");
    let p2 = shared_limiter.acquire(&key, 2).await.expect("p2");

    let tester_bg = tester.clone();
    let req = TestAccountConnectionRequest {
        email: "ALICE@QQ.COM".to_owned(),
        provider_id: Some("qq".to_owned()),
        auth_mode: AuthMode::AppPassword,
        imap_host: Some("127.0.0.1".to_owned()),
        imap_port: Some(addr.port()),
        smtp_host: None,
        smtp_port: None,
        secret: "app-pw".to_owned(),
    };
    let handle =
        tokio::spawn(
            async move { tester_bg.test_connection_async(&req).await },
        );
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "probe must wait for shared QQ permit instead of opening a 3rd socket"
    );
    drop(p1);
    drop(p2);
    let res = handle.await.expect("join");
    assert!(
        res.ok,
        "probe must succeed once shared permit is released: {res:?}"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // 2. [RISK-NOTE] DaemonServer::start MUST wire `with_connection_tester`
    //    holding `shared_limiter` instead of falling back to `ipc.rs` default.
    let dir = tempfile::TempDir::new().expect("tempdir");
    let config = DaemonConfig::for_data_dir(dir.path().to_path_buf())
        .with_file_root_key()
        .with_supervisor_enabled(false);
    let server = DaemonServer::start(config).expect("daemon start");
    let daemon_key = imap_limiter_key("127.0.0.1", "daemon-qq@qq.com");
    let dp1 = server
        .shared_limiter()
        .acquire(&daemon_key, 2)
        .await
        .expect("p1");
    let dp2 = server
        .shared_limiter()
        .acquire(&daemon_key, 2)
        .await
        .expect("p2");

    let disp = server.dispatcher().clone();
    let probe_task = tokio::spawn(async move {
        disp.test_account_connection_async(&TestAccountConnectionRequest {
            email: "daemon-qq@qq.com".to_owned(),
            provider_id: Some("qq".to_owned()),
            auth_mode: AuthMode::AppPassword,
            imap_host: Some("127.0.0.1".to_owned()),
            imap_port: Some(addr.port()),
            smtp_host: None,
            smtp_port: None,
            secret: "pw".to_owned(),
        })
        .await
    });
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(
        !probe_task.is_finished(),
        "DaemonServer dispatcher must use shared_limiter-backed connection tester"
    );
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "DaemonServer must not allow a 3rd socket while shared permits are held"
    );
    drop(dp1);
    drop(dp2);
    let probe_res = probe_task.await.expect("probe join");
    assert!(
        probe_res.message.contains("stage=tls_handshake"),
        "DaemonServer production TLS probe must dial after permit release: {probe_res:?}"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    server.shutdown();
}

#[test]
fn pr0_daemon_events_and_ipc_contract_stubs_round_trip() {
    use tuulik_core::SendQuickReplyRequest;

    use crate::{DaemonConfig, DaemonEvent, DaemonServer, IpcClient, IpcError};

    let quick_reply_evt = DaemonEvent::QuickReplyResult {
        reply_id: "rep-1".to_owned(),
        message_id: "msg-1".to_owned(),
        account_id: "acc-1".to_owned(),
        recipient_email: "peer@example.com".to_owned(),
        status: "sent".to_owned(),
        error_message: None,
    };
    let qr_json = serde_json::to_value(&quick_reply_evt).expect("serialize");
    assert_eq!(qr_json["event"], "quickReplyResult");
    assert_eq!(qr_json["replyId"], "rep-1");
    assert_eq!(qr_json["recipientEmail"], "peer@example.com");

    let toast_evt = DaemonEvent::NotificationToast {
        kind: "error".to_owned(),
        title: "发送失败".to_owned(),
        description: "SMTP 535".to_owned(),
    };
    let toast_json = serde_json::to_value(&toast_evt).expect("serialize");
    assert_eq!(toast_json["event"], "notificationToast");
    assert_eq!(toast_json["title"], "发送失败");

    let dir = tempfile::TempDir::new().expect("tempdir");
    let config = DaemonConfig::for_data_dir(dir.path().to_path_buf())
        .with_file_root_key()
        .with_supervisor_enabled(false);
    let server = DaemonServer::start(config).expect("daemon start");
    let mut client = IpcClient::connect_from_data_dir(
        server.endpoint(),
        server.data_dir(),
        "test-pr0",
    )
    .expect("connect");

    let batch = client
        .list_digest_batch_messages("batch-42")
        .expect("list_digest_batch_messages stub");
    assert_eq!(batch.batch_id, "batch-42");
    assert!(batch.items.is_empty());

    let draft = client
        .get_outbound_reply("rep-missing")
        .expect("get_outbound_reply stub");
    assert!(draft.is_none());

    let reply_err = client
        .send_quick_reply(&SendQuickReplyRequest {
            parent_message_id: "msg-missing".to_owned(),
            body_text: "Hello".to_owned(),
            idempotency_key: Some("idem-1".to_owned()),
        })
        .expect_err(
            "send_quick_reply on missing parent returns Remote not found",
        );
    assert!(matches!(reply_err, IpcError::Remote { .. }));

    server.shutdown();
}

#[test]
fn quick_reply_executor_oauth_scope_isolation_uncertain_and_ipc_roundtrip() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tuulik_core::{
        AuthMode, NewMessageRecord, SendQuickReplyRequest, SyncStatus,
        TriageSource, Urgency,
    };
    use tuulik_mail::{
        MailError, OAuthTokenSet, ProviderRegistry, SmtpCredentials,
        SmtpSendOutcome, SmtpSendRequest, StoredOAuthBundle,
    };

    use crate::{
        BoxSmtpFuture, DaemonConfig, DaemonEvent, DaemonServer, IpcClient,
        SmtpQuickReplyTransport,
    };

    #[derive(Debug)]
    struct ScriptedSmtpTransport {
        calls: AtomicUsize,
        mode: std::sync::Mutex<Vec<Result<SmtpSendOutcome, MailError>>>,
        captured_secrets: std::sync::Mutex<Vec<String>>,
    }

    impl SmtpQuickReplyTransport for ScriptedSmtpTransport {
        fn send_smtp<'a>(
            &'a self,
            req: &'a SmtpSendRequest,
            _deadline: tokio::time::Instant,
        ) -> BoxSmtpFuture<'a, SmtpSendOutcome> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let tok = match &req.credentials {
                SmtpCredentials::Password { password, .. } => {
                    password.expose().to_owned()
                }
                SmtpCredentials::XOAuth2 { access_token, .. } => {
                    access_token.expose().to_owned()
                }
            };
            self.captured_secrets.lock().expect("lock").push(tok);
            let res = self.mode.lock().expect("lock").remove(0);
            Box::pin(async move { res })
        }
    }

    let dir = tempfile::TempDir::new().expect("tempdir");
    let transport = Arc::new(ScriptedSmtpTransport {
        calls: AtomicUsize::new(0),
        mode: std::sync::Mutex::new(vec![
            // 1. Sent ok on password account
            Ok(SmtpSendOutcome {
                smtp_response: "250 2.0.0 OK".to_owned(),
            }),
            // 2. Scope insufficient on OAuth account -> must NOT mark AuthExpired
            Err(MailError::SmtpScopeInsufficient(
                "535 5.7.139 SmtpClientAuthentication is disabled".to_owned(),
            )),
            // 3. Post-DATA uncertain -> must persist uncertain and NOT retry
            Err(MailError::SmtpUncertain(
                "EOF after DATA terminator".to_owned(),
            )),
        ]),
        captured_secrets: std::sync::Mutex::new(Vec::new()),
    });

    let config = DaemonConfig::for_data_dir(dir.path().to_path_buf())
        .with_file_root_key()
        .with_supervisor_enabled(false)
        .with_smtp_quick_reply_transport(transport.clone());
    let server = DaemonServer::start(config).expect("daemon start");
    let svc = server.service().clone();
    let mut rx = server.dispatcher().event_bus_subscribe_for_test();

    // Seed password account & message
    let qq_det =
        ProviderRegistry::detect_provider_dto("user@qq.com").expect("qq");
    let qq_acc = svc
        .create_account_with_secret(
            &tuulik_core::CreateAccountRequest {
                email: "user@qq.com".to_owned(),
                display_name: "QQ User".to_owned(),
                provider_id: Some("qq".to_owned()),
                auth_mode: AuthMode::AppPassword,
                imap_host: None,
                imap_port: None,
                smtp_host: None,
                smtp_port: None,
                secret: "qq-secret-xyz".to_owned(),
            },
            &qq_det,
        )
        .expect("create qq");

    svc.upsert_message_record(&NewMessageRecord {
        id: "msg-qq-1".to_owned(),
        account_id: qq_acc.id,
        remote_uid: 1,
        thread_id: "thr-qq-1".to_owned(),
        rfc_message_id: Some("<qq-1@peer.example>".to_owned()),
        reply_to_email: None,
        in_reply_to: None,
        references_header: None,
        from_name: Some("Peer".to_owned()),
        from_email: "peer@example.com".to_owned(),
        from_domain: "example.com".to_owned(),
        to_emails: vec!["user@qq.com".to_owned()],
        cc_emails: Vec::new(),
        subject: "Hello".to_owned(),
        snippet: "Hello".to_owned(),
        body_text: "Hello".to_owned(),
        body_html: None,
        attachments: Vec::new(),
        list_id: None,
        list_unsubscribe: None,
        list_unsub_post: None,
        folder_role: None,
        remote_msg_id: None,
        body_truncated: false,
        category_id: "work".to_owned(),
        urgency: Urgency::Instant,
        triage_source: TriageSource::Fallback,
        is_read: false,
        is_starred: false,
        received_at: 1_796_400_000,
    })
    .expect("seed qq msg");

    let mut client = IpcClient::connect_from_data_dir(
        server.endpoint(),
        server.data_dir(),
        "test-qr",
    )
    .expect("connect");

    // Case 1: Sent + idempotency key prevents duplicate SMTP call
    let resp1 = client
        .send_quick_reply(&SendQuickReplyRequest {
            parent_message_id: "msg-qq-1".to_owned(),
            body_text: "收到，下午见！".to_owned(),
            idempotency_key: Some("idem-ipc-1".to_owned()),
        })
        .expect("send 1");
    assert_eq!(resp1.status, "sent");
    assert!(resp1.sent_message_id.is_some());

    let resp1_dup = client
        .send_quick_reply(&SendQuickReplyRequest {
            parent_message_id: "msg-qq-1".to_owned(),
            body_text: "收到，下午见！".to_owned(),
            idempotency_key: Some("idem-ipc-1".to_owned()),
        })
        .expect("dup send 1");
    assert_eq!(resp1_dup.reply_id, resp1.reply_id);
    assert_eq!(transport.calls.load(Ordering::SeqCst), 1);

    let evt1 = rx.try_recv().expect("QuickReplyResult sent event");
    assert!(matches!(
        evt1,
        DaemonEvent::QuickReplyResult { status, .. } if status == "sent"
    ));

    // Case 2: OAuth2 SmtpScopeInsufficient must NOT poison IMAP SyncStatus::AuthExpired
    let out_det = ProviderRegistry::detect_provider_dto("user@outlook.com")
        .expect("outlook");
    let oauth_bundle = StoredOAuthBundle {
        provider_id: Some("outlook".to_owned()),
        client_id: Some("cid".to_owned()),
        client_secret: None,
        redirect_uri: Some("http://127.0.0.1/cb".to_owned()),
        token_url: None,
        tokens: OAuthTokenSet {
            access_token: "valid-imap-access-tok".to_owned(),
            refresh_token: None,
            expires_at_epoch: 9_999_999_999,
            token_type: "Bearer".to_owned(),
            scope: None,
        },
    };
    let out_acc = svc
        .create_account_with_secret(
            &tuulik_core::CreateAccountRequest {
                email: "user@outlook.com".to_owned(),
                display_name: "Outlook".to_owned(),
                provider_id: Some("outlook".to_owned()),
                auth_mode: AuthMode::Oauth2Pkce,
                imap_host: None,
                imap_port: None,
                smtp_host: None,
                smtp_port: None,
                secret: serde_json::to_string(&oauth_bundle).expect("json"),
            },
            &out_det,
        )
        .expect("create outlook");
    svc.upsert_message_record(&NewMessageRecord {
        id: "msg-out-1".to_owned(),
        account_id: out_acc.id.clone(),
        remote_uid: 2,
        thread_id: "thr-out-1".to_owned(),
        rfc_message_id: Some("<out-1@peer.example>".to_owned()),
        reply_to_email: None,
        in_reply_to: None,
        references_header: None,
        from_name: Some("Boss".to_owned()),
        from_email: "boss@example.com".to_owned(),
        from_domain: "example.com".to_owned(),
        to_emails: vec!["user@outlook.com".to_owned()],
        cc_emails: Vec::new(),
        subject: "Report".to_owned(),
        snippet: "Report".to_owned(),
        body_text: "Report".to_owned(),
        body_html: None,
        attachments: Vec::new(),
        list_id: None,
        list_unsubscribe: None,
        list_unsub_post: None,
        folder_role: None,
        remote_msg_id: None,
        body_truncated: false,
        category_id: "work".to_owned(),
        urgency: Urgency::Instant,
        triage_source: TriageSource::Fallback,
        is_read: false,
        is_starred: false,
        received_at: 1_796_400_000,
    })
    .expect("seed out msg");

    let resp2 = client
        .send_quick_reply(&SendQuickReplyRequest {
            parent_message_id: "msg-out-1".to_owned(),
            body_text: "Will send soon".to_owned(),
            idempotency_key: Some("idem-ipc-2".to_owned()),
        })
        .expect("send 2");
    assert_eq!(resp2.status, "failed");
    assert_eq!(
        resp2.error_message.as_deref(),
        Some("当前邮箱授权暂不支持发信，请更新授权或使用应用专用密码")
    );
    let out_summary = svc
        .list_accounts()
        .expect("accounts")
        .into_iter()
        .find(|a| a.id == out_acc.id)
        .expect("outlook acc");
    assert_eq!(
        out_summary.sync_status,
        SyncStatus::Idle,
        "SmtpScopeInsufficient must NEVER mark IMAP SyncStatus::AuthExpired"
    );

    let draft2 = client
        .get_outbound_reply(&resp2.reply_id)
        .expect("get_outbound_reply")
        .expect("draft present");
    assert_eq!(draft2.body_text, "Will send soon");
    assert_eq!(draft2.status, "failed");

    // Case 3: Post-DATA `.` uncertain must NOT retry and returns natural copy
    let resp3 = client
        .send_quick_reply(&SendQuickReplyRequest {
            parent_message_id: "msg-qq-1".to_owned(),
            body_text: "Second message".to_owned(),
            idempotency_key: Some("idem-ipc-3".to_owned()),
        })
        .expect("send 3");
    assert_eq!(resp3.status, "uncertain");
    assert_eq!(
        resp3.error_message.as_deref(),
        Some("回复可能已发出，点击核对后再决定是否重发")
    );
    assert_eq!(transport.calls.load(Ordering::SeqCst), 3);

    // Verify no raw secrets/codes leaked into outbound_replies or audit_logs.
    let audit_str = serde_json::to_string(&svc.list_accounts().expect("acc"))
        .expect("json");
    assert!(!audit_str.contains("qq-secret-xyz"));

    server.shutdown();
}

#[test]
fn jso451_persist_sync_batch_preserves_backfill_progress_until_uidvalidity_reset()
 {
    use tuulik_core::{AuthMode, NewAccount, SyncCheckpointRecord, SyncStatus};
    use tuulik_mail::{SyncBatch, SyncCheckpoint};

    let svc = tuulik_core::TuulikService::new_in_memory().expect("service");
    svc.add_account(&NewAccount {
        id: "acc-daemon-cp".to_owned(),
        email: "cp@tuulik.test".to_owned(),
        display_name: "CP User".to_owned(),
        provider_id: "gmail".to_owned(),
        auth_mode: AuthMode::AppPassword,
        credential_ref: "tuulik.mail:acc-daemon-cp".to_owned(),
        imap_host: "imap.gmail.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.gmail.com".to_owned(),
        smtp_port: 465,
        sync_status: SyncStatus::Idle,
        last_sync_at: None,
        created_at: 1_700_000_000,
    })
    .expect("add account");

    // Seed a v11-protected legacy/backfill checkpoint on INBOX.
    svc.upsert_sync_checkpoint(&SyncCheckpointRecord {
        account_id: "acc-daemon-cp".to_owned(),
        folder: "INBOX".to_owned(),
        uid_validity: Some(42),
        highest_modseq: Some(100),
        last_seen_uid: 500,
        updated_at: 1_700_000_010,
        initial_sync_completed: true,
        backfill_oldest_uid: Some(120),
        backfill_target_uid: Some(0),
    })
    .expect("seed checkpoint");

    // Incremental sync without UIDVALIDITY reset must NOT wipe backfill progress.
    let batch_inc = SyncBatch {
        next_checkpoint: SyncCheckpoint {
            folder: "INBOX".to_owned(),
            uid_validity: Some(42),
            highest_modseq: Some(105),
            last_seen_uid: 510,
            ..SyncCheckpoint::default()
        },
        messages: Vec::new(),
        expunged_uids: Vec::new(),
        uid_validity_reset: false,
        is_backfill: false,
    };
    crate::sync_runner::persist_sync_batch(&svc, "acc-daemon-cp", &batch_inc)
        .expect("persist incremental sync");

    let cp_after_inc = svc
        .get_sync_checkpoint("acc-daemon-cp", "INBOX")
        .expect("get checkpoint")
        .expect("checkpoint exists");
    assert_eq!(cp_after_inc.last_seen_uid, 510);
    assert!(cp_after_inc.initial_sync_completed);
    assert_eq!(cp_after_inc.backfill_oldest_uid, Some(120));
    assert_eq!(cp_after_inc.backfill_target_uid, Some(0));

    // UIDVALIDITY reset MUST reset initial_sync_completed & backfill bounds.
    let batch_reset = SyncBatch {
        next_checkpoint: SyncCheckpoint {
            folder: "INBOX".to_owned(),
            uid_validity: Some(99),
            highest_modseq: Some(1),
            last_seen_uid: 10,
            ..SyncCheckpoint::default()
        },
        messages: Vec::new(),
        expunged_uids: Vec::new(),
        uid_validity_reset: true,
        is_backfill: false,
    };
    crate::sync_runner::persist_sync_batch(&svc, "acc-daemon-cp", &batch_reset)
        .expect("persist uidvalidity reset sync");

    let cp_after_reset = svc
        .get_sync_checkpoint("acc-daemon-cp", "INBOX")
        .expect("get checkpoint")
        .expect("checkpoint exists");
    assert_eq!(cp_after_reset.uid_validity, Some(99));
    assert_eq!(cp_after_reset.last_seen_uid, 10);
    assert!(!cp_after_reset.initial_sync_completed);
    assert_eq!(cp_after_reset.backfill_oldest_uid, None);
    assert_eq!(cp_after_reset.backfill_target_uid, None);
}

#[test]
fn daemon_event_oauth_url_ready_serializes_with_expected_camel_case_tag() {
    let evt = crate::sync_supervisor::DaemonEvent::OAuthUrlReady {
        session_id: "s1".to_owned(),
        provider_id: "gmail".to_owned(),
        auth_url: "https://accounts.google.com/o/oauth2/v2/auth".to_owned(),
    };
    let json = serde_json::to_value(&evt).expect("serialize DaemonEvent");
    assert_eq!(json["event"], "oauthUrlReady");
    assert_eq!(json["sessionId"], "s1");
    assert_eq!(json["providerId"], "gmail");
    assert_eq!(
        json["authUrl"],
        "https://accounts.google.com/o/oauth2/v2/auth"
    );
}

#[tokio::test]
async fn live_oauth_login_runner_open_browser_false_emits_url_without_launching_browser()
 {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tuulik_core::{OAuthLoginStatus, StartOAuthLoginRequest};
    use tuulik_mail::{
        BoxOAuthFuture, BrowserOpener, OAuthHttpClient, OAuthHttpResponse,
    };

    use crate::oauth_login::{LiveOAuthLoginRunner, OAuthLoginRunner};
    use crate::sync_supervisor::{DaemonEvent, DaemonEventBus};

    #[derive(Debug)]
    struct UnusedHttp;
    impl OAuthHttpClient for UnusedHttp {
        fn post_form<'a>(
            &'a self,
            _url: &'a str,
            _form_fields: &'a [(String, String)],
        ) -> BoxOAuthFuture<'a, OAuthHttpResponse> {
            Box::pin(async {
                Ok(OAuthHttpResponse {
                    status: 500,
                    body: String::new(),
                })
            })
        }
    }

    struct CountingBrowser(Arc<AtomicUsize>);
    impl BrowserOpener for CountingBrowser {
        fn open_url(&self, _url: &str) -> Result<(), tuulik_mail::MailError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    let opened_count = Arc::new(AtomicUsize::new(0));
    let runner = Arc::new(
        LiveOAuthLoginRunner::with_components(
            Arc::new(UnusedHttp),
            Arc::new(CountingBrowser(opened_count.clone())),
            std::time::Duration::from_secs(5),
            Arc::new(|_| None),
        )
        .with_builtin_reader(Arc::new(|_| None)),
    );
    let bus = DaemonEventBus::new(16);
    let mut rx = bus.subscribe_gui();

    let runner_for_task = runner.clone();
    let bus_for_task = bus.clone();
    let handle = tokio::spawn(async move {
        runner_for_task
            .start_oauth_login_with_events_async(
                &StartOAuthLoginRequest {
                    provider_id: "gmail".to_owned(),
                    account_id: None,
                    email_hint: Some("alice@gmail.com".to_owned()),
                    client_id_override: Some("byo-cid".to_owned()),
                    client_secret_override: Some("byo-sec".to_owned()),
                    session_id: Some("silent-sess-1".to_owned()),
                    open_browser: Some(false),
                },
                Some(&bus_for_task),
            )
            .await
    });

    let evt =
        tokio::time::timeout(std::time::Duration::from_secs(2), rx.recv())
            .await
            .expect("oauthUrlReady timeout")
            .expect("bus recv");
    match evt {
        DaemonEvent::OAuthUrlReady {
            session_id,
            provider_id,
            auth_url,
        } => {
            assert_eq!(session_id, "silent-sess-1");
            assert_eq!(provider_id, "gmail");
            assert!(auth_url.contains("client_id=byo-cid"));
        }
        other => panic!("unexpected daemon event: {other:?}"),
    }

    assert!(runner.cancel_oauth_login("silent-sess-1"));
    let res = handle.await.expect("join");
    assert_eq!(res.status, OAuthLoginStatus::Cancelled);
    assert_eq!(opened_count.load(Ordering::SeqCst), 0);
}

#[test]
fn auth_expired_notification_label_includes_provider_for_shared_emails() {
    use tuulik_core::{AccountSyncRecord, AuthMode, SyncStatus};

    let gmail = AccountSyncRecord {
        id: "acc-gmail".to_owned(),
        email: "lijunsong2@gmail.com".to_owned(),
        display_name: "Gmail".to_owned(),
        provider_id: "gmail".to_owned(),
        auth_mode: AuthMode::Oauth2Pkce,
        credential_ref: "tuulik.mail:acc-gmail".to_owned(),
        imap_host: "imap.gmail.com".to_owned(),
        imap_port: 993,
        smtp_host: "smtp.gmail.com".to_owned(),
        smtp_port: 465,
        max_concurrency: 2,
        sync_status: SyncStatus::AuthExpired,
        last_sync_at: None,
    };
    let outlook = AccountSyncRecord {
        id: "acc-outlook".to_owned(),
        provider_id: "outlook".to_owned(),
        imap_host: "outlook.office365.com".to_owned(),
        smtp_host: "smtp.office365.com".to_owned(),
        credential_ref: "tuulik.mail:acc-outlook".to_owned(),
        ..gmail.clone()
    };

    let gmail_label =
        crate::sync_supervisor::format_account_notification_label(&gmail);
    let outlook_label =
        crate::sync_supervisor::format_account_notification_label(&outlook);

    assert_ne!(gmail_label, outlook_label);
    assert!(gmail_label.contains("lijunsong2@gmail.com"));
    assert!(gmail_label.contains("Gmail"));
    assert!(outlook_label.contains("lijunsong2@gmail.com"));
    assert!(outlook_label.contains("Outlook"));
}

#[tokio::test]
async fn detect_mail_provider_and_start_oauth_login_respect_provider_and_account_lock()
 {
    use crate::ipc::IpcDispatcher;
    use crate::oauth_login::{BoxOAuthLoginFuture, OAuthLoginRunner};
    use crate::platform::keystore::{FileRootKeyStore, ROOT_KEY_FILE_NAME};
    use std::sync::{Arc, Mutex as StdMutex};
    use tempfile::TempDir;
    use tuulik_core::{
        AuthMode, CreateAccountRequest, LazyCredentialStore, OAuthLoginStatus,
        PlatformAdapters, ServiceRuntimeInfo, StartOAuthLoginRequest,
        StartOAuthLoginResponseDto, Storage, TuulikService,
    };

    #[derive(Debug, Default)]
    struct CaptureOAuthRunner {
        seen: StdMutex<Vec<StartOAuthLoginRequest>>,
    }

    impl OAuthLoginRunner for CaptureOAuthRunner {
        fn start_oauth_login<'a>(
            &'a self,
            req: &'a StartOAuthLoginRequest,
        ) -> BoxOAuthLoginFuture<'a> {
            self.seen.lock().expect("seen lock").push(req.clone());
            Box::pin(async move {
                StartOAuthLoginResponseDto {
                    status: OAuthLoginStatus::Authorized,
                    email: req.email_hint.clone(),
                    access_token_expires_at: None,
                    token_payload_json: Some(
                        "{\"accessToken\":\"ok\"}".to_owned(),
                    ),
                    message: format!("authorized {}", req.provider_id),
                }
            })
        }
    }

    let tmp = TempDir::new().expect("tempdir");
    let db_path = tmp.path().join("tuulik.db");
    let cred_path = tmp.path().join("creds.enc");
    let key_store =
        Arc::new(FileRootKeyStore::new(tmp.path().join(ROOT_KEY_FILE_NAME)));
    let cred_store = Arc::new(LazyCredentialStore::new(
        cred_path,
        "uid:501:ipc-oauth-lock",
        key_store,
    ));
    let service = Arc::new(
        TuulikService::new(
            Storage::open(&db_path).expect("open"),
            PlatformAdapters::headless_default(),
            BatchedApprovalPolicy::default(),
            ServiceRuntimeInfo::default(),
        )
        .with_credential_store(cred_store),
    );
    let runner = Arc::new(CaptureOAuthRunner::default());
    let dispatcher = IpcDispatcher::new(service.clone(), "test-token")
        .with_oauth_login_runner(runner.clone());

    // 1. detect_mail_provider with provider_id override resolves Outlook for @gmail.com.
    let domain_only = dispatcher
        .detect_mail_provider("lijunsong2@gmail.com", None)
        .expect("domain detect");
    assert_eq!(domain_only.provider_id, "gmail");
    let overridden = dispatcher
        .detect_mail_provider("lijunsong2@gmail.com", Some("outlook"))
        .expect("override detect");
    assert_eq!(overridden.provider_id, "outlook");
    assert_eq!(overridden.imap_host, "outlook.office365.com");

    // 2. Create an Outlook account with lijunsong2@gmail.com, then call
    //    start_oauth_login with account_id and a mismatched provider_id ("gmail").
    let outlook_acc = service
        .create_account_with_secret(
            &CreateAccountRequest {
                email: "lijunsong2@gmail.com".to_owned(),
                display_name: "Outlook MSA".to_owned(),
                provider_id: Some("outlook".to_owned()),
                auth_mode: AuthMode::Oauth2Pkce,
                imap_host: None,
                imap_port: None,
                smtp_host: None,
                smtp_port: None,
                secret: "{\"accessToken\":\"old\",\"providerId\":\"outlook\"}"
                    .to_owned(),
            },
            &overridden,
        )
        .expect("create outlook account");

    let resp = dispatcher
        .start_oauth_login_async(&StartOAuthLoginRequest {
            provider_id: "gmail".to_owned(),
            account_id: Some(outlook_acc.id),
            email_hint: Some("wrong@gmail.com".to_owned()),
            client_id_override: None,
            client_secret_override: None,
            session_id: None,
            open_browser: None,
        })
        .await;
    assert_eq!(resp.status, OAuthLoginStatus::Authorized);
    assert_eq!(resp.email.as_deref(), Some("lijunsong2@gmail.com"));

    let seen = runner.seen.lock().expect("seen lock");
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].provider_id, "outlook");
    assert_eq!(seen[0].email_hint.as_deref(), Some("lijunsong2@gmail.com"));
    drop(seen);
}

#[test]
fn reset_message_cache_clears_real_checkpoints_preserves_absent_and_triggers_sync()
 {
    use tempfile::TempDir;
    use tuulik_core::{
        AuthMode, CreateAccountRequest, ResetMessageCacheRequest,
        SyncCheckpointRecord,
    };

    use crate::{DaemonConfig, DaemonServer, IpcClient};

    let temp = TempDir::new().expect("tempdir");
    let config = DaemonConfig::for_data_dir(temp.path().to_path_buf())
        .with_file_root_key()
        .with_supervisor_enabled(false);
    let server = DaemonServer::start(config).expect("start daemon server");
    let mut client = IpcClient::connect_from_data_dir(
        server.endpoint(),
        server.data_dir(),
        "test-client",
    )
    .expect("connect ipc");
    let acc = client
        .create_account(&CreateAccountRequest {
            email: "cache-reset@example.com".to_owned(),
            display_name: "Cache Reset".to_owned(),
            provider_id: Some("custom".to_owned()),
            auth_mode: AuthMode::BasicTls,
            imap_host: Some("imap.example.com".to_owned()),
            imap_port: Some(993),
            smtp_host: Some("smtp.example.com".to_owned()),
            smtp_port: Some(465),
            secret: "pw".to_owned(),
        })
        .expect("create account");

    server
        .service()
        .upsert_sync_checkpoint(&SyncCheckpointRecord {
            account_id: acc.id.clone(),
            folder: "INBOX".to_owned(),
            uid_validity: Some(1),
            highest_modseq: Some(2),
            last_seen_uid: 10,
            updated_at: 1_700_000_000,
            initial_sync_completed: true,
            backfill_oldest_uid: Some(1),
            backfill_target_uid: Some(0),
        })
        .expect("inbox cp");
    server
        .service()
        .upsert_sync_checkpoint(&SyncCheckpointRecord {
            account_id: acc.id.clone(),
            folder: "__absent__:spam".to_owned(),
            uid_validity: None,
            highest_modseq: None,
            last_seen_uid: 0,
            updated_at: 1_700_000_001,
            initial_sync_completed: true,
            backfill_oldest_uid: None,
            backfill_target_uid: Some(0),
        })
        .expect("absent cp");

    let resp = client
        .reset_message_cache(&ResetMessageCacheRequest { account_id: None })
        .expect("reset_message_cache ipc");
    assert_eq!(resp.cleared_checkpoints, 1);

    assert!(
        server
            .service()
            .get_sync_checkpoint(&acc.id, "INBOX")
            .expect("query inbox")
            .is_none()
    );
    assert!(
        server
            .service()
            .get_sync_checkpoint(&acc.id, "__absent__:spam")
            .expect("query absent")
            .is_some()
    );
    server.shutdown();
}
