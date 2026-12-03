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
use crate::platform::{DesktopEnv, DesktopOs, WINDOWS_CREATE_NO_WINDOW};
use crate::scheduler::{
    DaemonScheduler, DistillationScheduleConfig, SchedulerClock,
};

fn env_for(os: DesktopOs) -> DesktopEnv {
    DesktopEnv {
        os,
        home: Some(PathBuf::from("/Users/alex")),
        xdg_config_home: Some(PathBuf::from("/home/alex/.config")),
        appdata: Some(PathBuf::from(r"C:\Users\alex\AppData\Roaming")),
        display: Some(":0".to_owned()),
        wayland_display: None,
        username: Some("alex".to_owned()),
    }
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
            })
            .is_err()
    );
    runtime
        .ipc
        .authenticate(&IpcAuthHello {
            token: "tok-12345".to_owned(),
            client_kind: "tauri".to_owned(),
            protocol_version: IPC_PROTOCOL_VERSION,
        })
        .expect("valid token");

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
