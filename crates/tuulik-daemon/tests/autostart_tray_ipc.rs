//! Integration tests for Phase 2B (`JSO-380`) autostart IPC
//! (`get_autostart_status` / `set_autostart_enabled`), tray status summary
//! (`get_tray_summary`), and `TrayActionDispatcher` ("立即同步全部账号").

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tempfile::TempDir;
use tuulik_core::{
    AccountSyncRecord, AuthMode, CoreError, CreateAccountRequest, SecretString,
};
use tuulik_daemon::platform::{AppChannel, DesktopEnv, DesktopOs};
use tuulik_daemon::{
    AccountSyncExecutor, AutostartCommandRunner, AutostartFactory, AutostartFs,
    CommandOutput, DaemonConfig, DaemonServer, DesktopAutostartManager,
    IpcClient, TrayAction, TrayActionDispatcher, TrayActionResult,
};
use tuulik_mail::{MailError, SyncBatch, SyncCheckpoint};

#[derive(Debug, Default)]
struct MemoryFs {
    files: Mutex<HashMap<PathBuf, String>>,
}

impl AutostartFs for MemoryFs {
    fn exists(&self, path: &Path) -> bool {
        self.files.lock().expect("lock").contains_key(path)
    }

    fn read_to_string(&self, path: &Path) -> Result<String, CoreError> {
        self.files
            .lock()
            .expect("lock")
            .get(path)
            .cloned()
            .ok_or_else(|| CoreError::NotFound(path.display().to_string()))
    }

    fn create_dir_all(&self, _path: &Path) -> Result<(), CoreError> {
        Ok(())
    }

    fn write(&self, path: &Path, content: &str) -> Result<(), CoreError> {
        self.files
            .lock()
            .expect("lock")
            .insert(path.to_path_buf(), content.to_owned());
        Ok(())
    }

    fn remove_file(&self, path: &Path) -> Result<(), CoreError> {
        self.files.lock().expect("lock").remove(path);
        Ok(())
    }
}

#[derive(Debug, Default)]
struct NoopRunner;

impl AutostartCommandRunner for NoopRunner {
    fn run(
        &self,
        _program: &Path,
        _args: &[&str],
        _creation_flags: Option<u32>,
    ) -> Result<CommandOutput, CoreError> {
        Ok(CommandOutput {
            exit_code: 0,
            stdout: String::new(),
            stderr: String::new(),
        })
    }
}

#[derive(Debug, Default)]
struct CountingSyncExecutor {
    calls: AtomicUsize,
}

impl AccountSyncExecutor for CountingSyncExecutor {
    fn sync_account(
        &self,
        _account: &AccountSyncRecord,
        _secret: &SecretString,
        checkpoint: &SyncCheckpoint,
    ) -> Result<SyncBatch, MailError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(SyncBatch {
            next_checkpoint: checkpoint.clone(),
            messages: Vec::new(),
            expunged_uids: Vec::new(),
            uid_validity_reset: false,
            is_backfill: false,
        })
    }
}

#[test]
fn autostart_ipc_and_tray_sync_all_work_end_to_end_with_camel_case_contract() {
    let dir = TempDir::new().expect("tempdir");
    let fake_env = DesktopEnv {
        os: DesktopOs::MacOs,
        channel: AppChannel::compiled(),
        home: Some(PathBuf::from("/Users/tuulik-test")),
        xdg_config_home: None,
        appdata: None,
        display: None,
        wayland_display: None,
        username: Some("tuulik-test".to_owned()),
    };
    let autostart_mgr = Arc::new(DesktopAutostartManager::with_dependencies(
        fake_env,
        PathBuf::from("/Applications/Tuulik.app/Contents/MacOS/tuulik-daemon"),
        Arc::from(AutostartFactory::adapter_for(DesktopOs::MacOs)),
        Arc::new(MemoryFs::default()),
        Arc::new(NoopRunner),
    ));
    let sync_exec = Arc::new(CountingSyncExecutor::default());

    let server = DaemonServer::start(
        DaemonConfig::for_data_dir(dir.path().to_path_buf())
            .with_file_root_key()
            .with_autostart_manager(autostart_mgr)
            .with_sync_executor(sync_exec.clone()),
    )
    .expect("start daemon");

    let mut client = IpcClient::connect_from_data_dir(
        server.endpoint(),
        server.data_dir(),
        "autostart-tray-test",
    )
    .expect("connect");

    // 1. get_autostart_status -> camelCase JSON, initially disabled.
    let status_raw = client
        .call_raw("get_autostart_status", serde_json::Value::Null)
        .expect("get_autostart_status");
    assert!(status_raw.ok);
    let val = status_raw.result.expect("result");
    assert_eq!(val["enabled"], false);
    assert_eq!(val["supported"], true);
    assert_eq!(val["platform"], "macos");
    assert_eq!(val["method"], "launchd");
    assert_eq!(val["requiresApproval"], false);
    let expected_plist_suffix = format!(
        "{}.plist",
        AppChannel::compiled().macos_launch_agent_label()
    );
    assert!(
        val["target"]
            .as_str()
            .is_some_and(|t| { t.ends_with(&expected_plist_suffix) })
    );

    // 2. set_autostart_enabled(true) -> enabled == true.
    let enabled = client.set_autostart_enabled(true).expect("enable");
    assert!(enabled.enabled);
    assert!(client.get_autostart_status().expect("recheck").enabled);

    // 3. set_autostart_enabled(false) -> enabled == false.
    let disabled = client.set_autostart_enabled(false).expect("disable");
    assert!(!disabled.enabled);

    // 4. Create an account, query `get_tray_summary`, and exercise
    //    `TrayAction::SyncAllNow` via `TrayActionDispatcher`.
    let _acc = client
        .create_account(&CreateAccountRequest {
            email: "tray@qq.com".to_owned(),
            display_name: "Tray QQ".to_owned(),
            provider_id: None,
            auth_mode: AuthMode::AppPassword,
            imap_host: None,
            imap_port: None,
            smtp_host: None,
            smtp_port: None,
            secret: "qq-secret-code".to_owned(),
        })
        .expect("create account");

    let tray_summary = client.get_tray_summary().expect("get_tray_summary");
    assert_eq!(tray_summary.total_accounts, 1);
    assert_eq!(tray_summary.idling_accounts, 1);
    assert!(tray_summary.status_line.contains("1/1"));

    let dispatcher = TrayActionDispatcher::new(
        server.service().clone(),
        server.supervisor().cloned(),
        Some(sync_exec.clone()),
    );
    let menu = dispatcher.build_menu().expect("build menu");
    assert!(
        menu.items
            .iter()
            .any(|item| item.label == "立即同步全部账号" && item.enabled)
    );
    let action_res = dispatcher
        .handle(TrayAction::SyncAllNow)
        .expect("tray sync all");
    assert!(matches!(
        action_res,
        TrayActionResult::SyncTriggered {
            sync_response: Some(ref resp),
            ..
        } if resp.synced_accounts == 1
    ));
    assert_eq!(sync_exec.calls.load(Ordering::SeqCst), 1);

    // 5. Daemon status reports real process RSS on macOS/Linux.
    let daemon_status = client.get_daemon_status().expect("daemon status");
    assert!(daemon_status.connected);
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    assert!(
        daemon_status.rss_bytes > 0,
        "expected live sampled RSS bytes > 0"
    );

    server.shutdown();
}
