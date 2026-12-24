//! `tuulik-app`: thin Tauri v2 desktop shell forwarding Day-1 and Day-2
//! commands to headless `tuulik-daemon` over authenticated Local IPC, with
//! zero-`WebView` close-to-tray lifecycle management.

pub mod cli_install;
pub mod commands;
pub mod daemon_launcher;
pub mod diagnostics;
pub mod embedded_runtime;
pub mod ipc_client;
pub mod lifecycle;
pub mod mail_protocol;
pub mod mcp_install;
pub mod notifications;
pub mod updater;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use tauri::menu::{
    MenuBuilder, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder,
};
use tauri::tray::{
    MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
};
use tauri::{
    Emitter, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};
use tokio::sync::broadcast::error::RecvError;
use tuulik_core::ApprovalReviewTrigger;
use tuulik_daemon::{DaemonEvent, IpcClient, OpenApprovalReviewResponseDto};

use crate::commands::{
    AppState, ApprovalReviewWakePayload, apply_app_update,
    authenticate_acp_agent, cancel_app_update_download, cancel_assistant_run,
    cancel_batch_triage, cancel_laya_download, cancel_local_llm_download,
    cancel_oauth_login, check_for_updates, close_approval_window,
    consume_pending_approval_review, consume_pending_notification_target,
    consume_pending_update_event, copy_credential_secret, copy_external_url,
    copy_message_otp, create_account, create_assistant_thread, create_category,
    delete_account, delete_assistant_thread, delete_category,
    delete_compose_draft, delete_credential, delete_laya_model,
    delete_local_llm, delete_rule, detect_local_ai_tools, detect_mail_provider,
    download_app_update, download_laya_model, download_local_llm,
    download_message_attachment, execute_assistant_a2ui_action,
    execute_cleanup, focus_message_in_main_window, get_acp_config,
    get_ai_config, get_ai_routing_status, get_analysis_stats,
    get_approval_policy, get_assistant_thread, get_autostart_status,
    get_batch_triage_status, get_cli_install_status, get_daemon_status,
    get_folder_counts, get_laya_runtime_status, get_local_llm_runtime_status,
    get_message_detail, get_message_otp_display, get_message_translation,
    get_notification_policy, get_os_notification_permission_status,
    get_outbound_reply, get_privacy_settings, get_thread_messages,
    get_update_settings, install_cli_command, install_mcp_integration,
    launch_ai_cli_login, list_accounts, list_acp_models, list_ai_models,
    list_assistant_threads, list_audit_logs, list_categories,
    list_compose_drafts, list_credentials, list_digest_batch_messages,
    list_distillation_runs, list_folder_sync_states, list_mcp_integrations,
    list_messages, list_pending_approvals, list_rules, mark_message_read,
    mark_message_triage, mark_not_spam, open_approval_window,
    open_external_url, open_os_notification_settings, plan_cleanup,
    probe_acp_connection, probe_ai_slot, reauthorize_account,
    record_assistant_repair_lesson, record_message_behavior,
    report_diagnostic_event, report_spam, request_os_notification_permission,
    reset_message_cache, resolve_approval_batch, restore_messages,
    revert_assistant_message, rollback_distillation_run, run_distillation,
    save_acp_config, save_ai_config, save_approval_policy, save_compose_draft,
    save_credential, save_notification_policy, save_privacy_settings,
    save_update_settings, search_messages, send_acp_test_event,
    send_assistant_message, send_mail, send_quick_reply, set_autostart_enabled,
    set_message_starred, skip_update_version, start_oauth_login,
    test_account_connection, translate_message, triage_all_messages,
    trigger_account_sync, undo_audit_action, uninstall_cli_command,
    uninstall_mcp_integration, unsubscribe_sender, update_account,
    update_category, update_user_profile_prompt,
};
use crate::daemon_launcher::{DaemonLaunchConfig, DaemonLauncher};
use crate::embedded_runtime::{EmbeddedDaemonBridge, EmbeddedDaemonError};
use crate::ipc_client::{DaemonBridge, LiveDaemonBridge};
use crate::lifecycle::{
    APPROVAL_WINDOW_LABEL, APPROVAL_WINDOW_ROUTE, CloseDecision, ExitDecision,
    MAIN_WINDOW_LABEL, OpenWindowAction, StartupWindowPlan, TRAY_ID,
    TRAY_MENU_CHECK_UPDATES, TRAY_MENU_OPEN_MAIN, TRAY_MENU_QUIT,
    TRAY_MENU_STATUS, TRAY_MENU_SYNC_ALL, startup_window_plan,
};
use crate::mail_protocol::{
    MAIL_PROTOCOL_SCHEME, handle_mail_protocol_request,
};
use crate::notifications::{EVENT_DAEMON_EVENT, GuiNotificationSink};

static TRAY_REFRESH_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static TRAY_REFRESH_PENDING: AtomicBool = AtomicBool::new(false);

/// Tauri application menu item ID & emitted frontend event for `CmdOrCtrl+K`
/// so opening the Command Palette works even when child inputs or `iframe`s
/// hold focus inside the `WebView`.
pub const APP_MENU_COMMAND_PALETTE: &str = "app.command_palette";
pub const APP_MENU_CHECK_UPDATES: &str = "app.check_updates";
pub const EVENT_TOGGLE_COMMAND_PALETTE: &str =
    "tuulik://toggle-command-palette";
pub const EVENT_EXTERNAL_LINK_REQUESTED: &str =
    "tuulik://external-link-requested";
pub const EVENT_ASSISTANT_STREAM: &str = "tuulik://assistant-stream";
pub const EVENT_APPROVALS_RESOLVED: &str = "tuulik://approvals-resolved";

/// Payload emitted when a user clicks an external link inside the main
/// `WebView` or an embedded email `iframe`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct ExternalLinkRequestedPayload {
    pub url: String,
}

/// Decision for a main `WebView` navigation request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebviewNavigationDecision {
    AllowInWebview,
    PromptExternalLink,
    Block,
}

/// Upper bound waited on tray "退出" for best-effort graceful daemon shutdown
/// so a hung daemon can never freeze GUI exit.
pub const TRAY_QUIT_SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(1500);

/// Build a configured Tauri application builder with async Day-1 + Day-2
/// commands, system tray menu ("打开主窗口" / "退出"), and
/// close-destroys-`WebView` interception.
pub fn build_tauri_app(state: AppState) -> tauri::Builder<tauri::Wry> {
    let protocol_bridge = state.bridge.clone();
    tauri::Builder::default()
        .manage(state)
        .register_asynchronous_uri_scheme_protocol(
            MAIL_PROTOCOL_SCHEME,
            move |_ctx, request, responder| {
                let bridge = protocol_bridge.clone();
                let uri = request.uri().to_string();
                tauri::async_runtime::spawn_blocking(move || {
                    let response =
                        handle_mail_protocol_request(&uri, bridge.as_ref());
                    responder.respond(response);
                });
            },
        )
        .setup(|app| {
            let state = app.state::<AppState>();
            // Register OS notification delegate on the main thread BEFORE
            // attaching AppHandle or dispatching any notifications.
            state
                .notification_sink
                .register_native_delegate_on_main_thread();
            state
                .notification_sink
                .attach_runtime(app.handle().clone(), state.bridge.clone());
            setup_app_menu(app)?;
            setup_system_tray(app)?;
            if !cfg!(test) {
                match startup_window_plan(state.start_with_approval_window) {
                    StartupWindowPlan::MainWindow => {
                        if let Err(err) = build_main_window(app.handle()) {
                            tracing::error!(
                                error = %err,
                                "failed to build initial main WebView window"
                            );
                        }
                    }
                    StartupWindowPlan::ApprovalWindowOnly => {
                        activate_approval_window(app.handle(), None);
                    }
                }
            }
            if !cfg!(test) && !crate::notifications::os_notifications_disabled()
            {
                let _ = thread::Builder::new()
                    .name("tuulik-icon-sync".to_owned())
                    .spawn(|| {
                        if let Err(err) =
                            crate::notifications::sync_notification_icon()
                        {
                            tracing::warn!(
                                error = %err,
                                "background notification icon sync failed"
                            );
                        }
                    });
            }
            spawn_daemon_event_forwarder(
                app.handle().clone(),
                state.bridge.as_ref(),
            );
            if !cfg!(test) {
                spawn_startup_update_tasks(app.handle());
            }
            Ok(())
        })
        .on_menu_event(|app, event| match event.id().as_ref() {
            APP_MENU_COMMAND_PALETTE => {
                let _ = open_or_recreate_main_window(app);
                let _ = app.emit(EVENT_TOGGLE_COMMAND_PALETTE, ());
            }
            APP_MENU_CHECK_UPDATES => handle_open_update_dialog(app),
            _ => {}
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                let state = window.state::<AppState>();
                if state.lifecycle.on_close_requested(window.label())
                    == CloseDecision::DestroyWebViewAndStayResident
                {
                    api.prevent_close();
                    if let Err(err) = window.destroy() {
                        tracing::warn!(
                            error = %err,
                            "failed to destroy main WebView window"
                        );
                    }
                }
            }
            WindowEvent::Focused(true)
                if !cfg!(test) && window.label() == MAIN_WINDOW_LABEL =>
            {
                spawn_foreground_update_check(window.app_handle());
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            get_daemon_status,
            list_accounts,
            list_categories,
            create_category,
            update_category,
            delete_category,
            list_pending_approvals,
            get_ai_routing_status,
            list_credentials,
            save_credential,
            delete_credential,
            copy_credential_secret,
            detect_mail_provider,
            create_account,
            trigger_account_sync,
            list_messages,
            search_messages,
            get_message_detail,
            mark_message_read,
            get_autostart_status,
            set_autostart_enabled,
            get_ai_config,
            save_ai_config,
            probe_ai_slot,
            list_ai_models,
            triage_all_messages,
            get_batch_triage_status,
            cancel_batch_triage,
            get_laya_runtime_status,
            download_laya_model,
            cancel_laya_download,
            delete_laya_model,
            get_local_llm_runtime_status,
            download_local_llm,
            cancel_local_llm_download,
            delete_local_llm,
            get_acp_config,
            save_acp_config,
            probe_acp_connection,
            authenticate_acp_agent,
            launch_ai_cli_login,
            detect_local_ai_tools,
            list_acp_models,
            send_acp_test_event,
            list_mcp_integrations,
            install_mcp_integration,
            uninstall_mcp_integration,
            list_rules,
            mark_message_triage,
            delete_rule,
            get_notification_policy,
            save_notification_policy,
            record_message_behavior,
            get_analysis_stats,
            list_distillation_runs,
            run_distillation,
            rollback_distillation_run,
            update_user_profile_prompt,
            plan_cleanup,
            execute_cleanup,
            resolve_approval_batch,
            unsubscribe_sender,
            get_folder_counts,
            set_message_starred,
            restore_messages,
            report_spam,
            mark_not_spam,
            test_account_connection,
            start_oauth_login,
            cancel_oauth_login,
            reauthorize_account,
            update_account,
            delete_account,
            consume_pending_notification_target,
            get_os_notification_permission_status,
            request_os_notification_permission,
            open_os_notification_settings,
            reset_message_cache,
            send_quick_reply,
            list_compose_drafts,
            save_compose_draft,
            delete_compose_draft,
            send_mail,
            download_message_attachment,
            list_digest_batch_messages,
            get_outbound_reply,
            list_folder_sync_states,
            copy_message_otp,
            list_audit_logs,
            undo_audit_action,
            get_approval_policy,
            save_approval_policy,
            consume_pending_approval_review,
            open_approval_window,
            close_approval_window,
            focus_message_in_main_window,
            get_cli_install_status,
            install_cli_command,
            uninstall_cli_command,
            open_external_url,
            copy_external_url,
            get_update_settings,
            save_update_settings,
            check_for_updates,
            download_app_update,
            cancel_app_update_download,
            apply_app_update,
            skip_update_version,
            consume_pending_update_event,
            get_thread_messages,
            translate_message,
            get_message_translation,
            list_assistant_threads,
            get_assistant_thread,
            create_assistant_thread,
            delete_assistant_thread,
            revert_assistant_message,
            send_assistant_message,
            cancel_assistant_run,
            execute_assistant_a2ui_action,
            record_assistant_repair_lesson,
            get_privacy_settings,
            save_privacy_settings,
            get_message_otp_display,
            report_diagnostic_event,
        ])
}

/// Generate the compile-time Tauri context from `tauri.conf.json`.
///
/// With default features (`custom-protocol` disabled) and `devUrl` configured
/// in `tauri.conf.json`, Tauri v2 uses empty dev assets and builds cleanly even
/// when `apps/web/dist` has not been produced yet.
pub fn tauri_context() -> tauri::Context<tauri::Wry> {
    tauri::generate_context!()
}

/// Launch the Tuulik Tauri v2 desktop shell with in-process embedded daemon
/// runtime (`EmbeddedDaemonBridge`, ADR-004), supporting `--confirm-cleanup`
/// single-instance wake fallback.
pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    run_with_args(&args)
}

/// Execute `tuulik-app` with explicit CLI arguments (supporting
/// `--confirm-cleanup` single-instance wake when another instance holds
/// `daemon.lock`).
pub fn run_with_args(
    args: &[String],
) -> Result<(), Box<dyn std::error::Error>> {
    let confirm_cleanup = args.iter().any(|arg| arg == "--confirm-cleanup");
    let notification_sink = GuiNotificationSink::new();
    match EmbeddedDaemonBridge::start_default_with_notification_sink(
        notification_sink.clone(),
    ) {
        Ok(bridge) => {
            let bridge = Arc::new(bridge);
            let pending = if confirm_cleanup {
                let proposal_ids = bridge
                    .service()
                    .list_pending_approval_ids()
                    .unwrap_or_default();
                let pending_count =
                    u32::try_from(proposal_ids.len()).unwrap_or(u32::MAX);
                Some(ApprovalReviewWakePayload {
                    trigger: ApprovalReviewTrigger::ManualWake,
                    proposal_ids,
                    pending_count,
                    urgent: false,
                })
            } else {
                None
            };
            let state =
                AppState::with_notification_sink(bridge, notification_sink)
                    .with_start_approval_window(confirm_cleanup);
            if let Some(payload) = pending {
                state.set_pending_approval_review(payload);
            }
            run_with_state(state)
        }
        Err(EmbeddedDaemonError::AlreadyRunning { .. }) if confirm_cleanup => {
            match wake_existing_instance_for_confirm_cleanup()? {
                ConfirmCleanupWakeOutcome::WokeExistingGui => Ok(()),
                ConfirmCleanupWakeOutcome::NeedsExternalGuiBridge {
                    proposal_ids,
                    pending_count,
                } => {
                    let launch_cfg = DaemonLaunchConfig::default_for_host()?;
                    let bridge = LiveDaemonBridge::new_external(
                        DaemonLauncher::new(launch_cfg),
                    );
                    let state = AppState::with_notification_sink(
                        Arc::new(bridge),
                        notification_sink,
                    )
                    .with_start_approval_window(true);
                    state.set_pending_approval_review(
                        ApprovalReviewWakePayload {
                            trigger: ApprovalReviewTrigger::ManualWake,
                            proposal_ids,
                            pending_count,
                            urgent: false,
                        },
                    );
                    run_with_state(state)
                }
            }
        }
        Err(err) => Err(Box::new(err)),
    }
}

/// Resolution of `tuulik-app --confirm-cleanup` when another process already
/// holds `daemon.lock`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfirmCleanupWakeOutcome {
    WokeExistingGui,
    NeedsExternalGuiBridge {
        proposal_ids: Vec<String>,
        pending_count: u32,
    },
}

/// Map `ui.open_approval_review` result to a `--confirm-cleanup` action.
///
/// Determines whether an active GUI shell already received the wake event
/// (`true`) or an external headless `tuulik-daemon` has zero GUI subscribers.
pub fn decide_confirm_cleanup_outcome(
    resp: &OpenApprovalReviewResponseDto,
) -> ConfirmCleanupWakeOutcome {
    if resp.gui_subscribed {
        ConfirmCleanupWakeOutcome::WokeExistingGui
    } else {
        ConfirmCleanupWakeOutcome::NeedsExternalGuiBridge {
            proposal_ids: resp.proposal_ids.clone(),
            pending_count: resp.pending_count,
        }
    }
}

/// Wake an active desktop instance or detect an external headless daemon.
///
/// Calls `ui.open_approval_review` over authenticated Local IPC when
/// `--confirm-cleanup` hits `EmbeddedDaemonError::AlreadyRunning`.
pub fn wake_existing_instance_for_confirm_cleanup()
-> Result<ConfirmCleanupWakeOutcome, String> {
    let launch_cfg = DaemonLaunchConfig::default_for_host()
        .map_err(|err| err.to_string())?;
    let mut client = IpcClient::connect_from_data_dir(
        &launch_cfg.endpoint,
        &launch_cfg.data_dir,
        "tuulik-confirm-cleanup",
    )
    .map_err(|err| err.to_string())?;
    let resp = client
        .open_approval_review()
        .map_err(|err| err.to_string())?;
    Ok(decide_confirm_cleanup_outcome(&resp))
}

/// Build and run the Tauri event loop using `state`, keeping the process alive
/// in the system tray when the main `WebView` is destroyed and reopening the
/// main window on macOS Dock clicks.
pub fn run_with_state(
    state: AppState,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Ok(privacy) = state.bridge.get_privacy_settings() {
        crate::diagnostics::set_diagnostics_enabled(
            privacy.diagnostics_enabled,
        );
    }
    let app = build_tauri_app(state).build(tauri_context())?;
    app.run(|app_handle, event| match event {
        RunEvent::ExitRequested { api, code, .. } => {
            let state = app_handle.state::<AppState>();
            if state.lifecycle.on_exit_requested(code)
                == ExitDecision::PreventExitStayInTray
            {
                api.prevent_exit();
            }
        }
        RunEvent::Exit => {
            let state = app_handle.state::<AppState>();
            if let Err(err) = shutdown_daemon_with_bound(
                state.bridge.clone(),
                TRAY_QUIT_SHUTDOWN_TIMEOUT,
            ) {
                tracing::warn!(
                    error = %err,
                    "embedded daemon runtime shutdown failed during app exit"
                );
            }
        }
        #[cfg(target_os = "macos")]
        RunEvent::Reopen {
            has_visible_windows: false,
            ..
        } => {
            let _ = open_or_recreate_main_window(app_handle);
        }
        _ => {}
    });
    Ok(())
}

/// Request graceful daemon shutdown on a background thread with a hard timeout
/// bound so a hung daemon cannot freeze desktop app exit.
pub fn shutdown_daemon_with_bound(
    bridge: Arc<dyn DaemonBridge>,
    timeout: Duration,
) -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    let _ = thread::Builder::new()
        .name("tuulik-daemon-shutdown".to_owned())
        .spawn(move || {
            let _ = tx.send(bridge.shutdown_daemon());
        });

    match rx.recv_timeout(timeout) {
        Ok(result) => result,
        Err(mpsc::RecvTimeoutError::Timeout) => Err(format!(
            "timed out waiting {}ms for tuulik-daemon shutdown",
            timeout.as_millis()
        )),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            Err("daemon shutdown helper exited unexpectedly".to_owned())
        }
    }
}

fn setup_app_menu(app: &tauri::App) -> tauri::Result<()> {
    let command_palette_item = MenuItemBuilder::with_id(
        APP_MENU_COMMAND_PALETTE,
        "命令面板与快捷跳转",
    )
    .accelerator("CmdOrCtrl+K")
    .build(app)?;

    let check_updates_item =
        MenuItemBuilder::with_id(APP_MENU_CHECK_UPDATES, "检查更新...")
            .build(app)?;

    let edit_submenu = SubmenuBuilder::new(app, "Edit")
        .undo()
        .redo()
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .build()?;

    #[cfg(target_os = "macos")]
    let navigate_submenu = SubmenuBuilder::new(app, "Navigate")
        .item(&command_palette_item)
        .build()?;

    #[cfg(not(target_os = "macos"))]
    let navigate_submenu = SubmenuBuilder::new(app, "Navigate")
        .item(&command_palette_item)
        .separator()
        .item(&check_updates_item)
        .build()?;

    let window_submenu = SubmenuBuilder::new(app, "Window")
        .minimize()
        .item(&PredefinedMenuItem::close_window(app, None)?)
        .build()?;

    #[cfg(target_os = "macos")]
    let menu = {
        let app_submenu = SubmenuBuilder::new(app, "Tuulik")
            .about(None)
            .item(&check_updates_item)
            .separator()
            .hide()
            .hide_others()
            .show_all()
            .separator()
            .quit()
            .build()?;
        MenuBuilder::new(app)
            .items(&[
                &app_submenu,
                &edit_submenu,
                &navigate_submenu,
                &window_submenu,
            ])
            .build()?
    };

    #[cfg(not(target_os = "macos"))]
    let menu = MenuBuilder::new(app)
        .items(&[&edit_submenu, &navigate_submenu, &window_submenu])
        .build()?;

    app.set_menu(menu)?;
    Ok(())
}

fn setup_system_tray(app: &tauri::App) -> tauri::Result<()> {
    let status_item = MenuItemBuilder::with_id(
        TRAY_MENU_STATUS,
        "Tuulik · 后台守护进程运行中",
    )
    .enabled(false)
    .build(app)?;
    let open_item = MenuItemBuilder::with_id(TRAY_MENU_OPEN_MAIN, "打开主窗口")
        .build(app)?;
    let sync_all_item =
        MenuItemBuilder::with_id(TRAY_MENU_SYNC_ALL, "立即同步全部账号")
            .build(app)?;
    let check_updates_item =
        MenuItemBuilder::with_id(TRAY_MENU_CHECK_UPDATES, "检查更新...")
            .build(app)?;
    let quit_item =
        MenuItemBuilder::with_id(TRAY_MENU_QUIT, "退出").build(app)?;
    let menu = MenuBuilder::new(app)
        .items(&[
            &status_item,
            &open_item,
            &sync_all_item,
            &check_updates_item,
            &quit_item,
        ])
        .build()?;

    let mut tray_builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip("Tuulik")
        .on_menu_event(|app, event| match event.id().as_ref() {
            TRAY_MENU_OPEN_MAIN => {
                let _ = open_or_recreate_main_window(app);
            }
            TRAY_MENU_SYNC_ALL => handle_tray_sync_all(app),
            TRAY_MENU_CHECK_UPDATES => handle_open_update_dialog(app),
            TRAY_MENU_QUIT => handle_tray_quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = open_or_recreate_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        tray_builder = tray_builder.icon(icon);
    }

    tray_builder.build(app)?;
    refresh_tray_tooltip_async(app.handle());
    Ok(())
}

fn handle_tray_sync_all(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    let bridge = state.bridge.clone();
    let app_handle = app.clone();
    let _ = thread::Builder::new()
        .name("tuulik-tray-sync-all".to_owned())
        .spawn(move || {
            match bridge.trigger_account_sync(None) {
                Ok(outcome) => {
                    tracing::info!(
                        synced_accounts = outcome.synced_accounts,
                        fetched_messages = outcome.fetched_messages,
                        errors = outcome.errors.len(),
                        "tray sync-all completed"
                    );
                }
                Err(err) => {
                    tracing::warn!(
                        error = %err,
                        "tray sync-all failed"
                    );
                }
            }
            if let Ok(summary) = bridge.get_tray_summary()
                && let Some(tray) = app_handle.tray_by_id(TRAY_ID)
            {
                let _ = tray.set_tooltip(Some(summary.tooltip));
            }
        });
}

fn handle_open_update_dialog(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    state.updater.mark_pending_open_dialog();
    let _ = open_or_recreate_main_window(app);
    let _ = app.emit(crate::updater::EVENT_OPEN_UPDATE_DIALOG, ());
}

fn spawn_foreground_update_check(app: &tauri::AppHandle) {
    if crate::updater::is_auto_check_disabled() {
        return;
    }

    let app_handle = app.clone();
    let _ = thread::Builder::new()
        .name("tuulik-foreground-update-check".to_owned())
        .spawn(move || {
            let state = app_handle.state::<AppState>();
            let Ok(settings) = state.bridge.get_update_settings() else {
                return;
            };
            let now = crate::updater::current_unix_secs();
            let Some(_guard) = state
                .updater
                .try_begin_foreground_auto_check(&settings, now)
            else {
                return;
            };
            match state.updater.check(&settings, None, "en") {
                Ok(dto) => {
                    let _ = state.bridge.save_update_settings(
                        &crate::updater::touch_last_checked_request(
                            crate::updater::current_unix_secs(),
                        ),
                    );
                    if dto.update_available && !dto.skipped_by_user {
                        let _ = app_handle
                            .emit(crate::updater::EVENT_UPDATE_AVAILABLE, dto);
                    }
                }
                Err(err) => {
                    tracing::debug!(
                        error = %err,
                        "foreground background update check failed"
                    );
                }
            }
        });
}

fn spawn_startup_update_tasks(app: &tauri::AppHandle) {
    let _ = thread::Builder::new()
        .name("tuulik-win-cli-sync".to_owned())
        .spawn(|| {
            if let Err(err) =
                crate::updater::sync_installed_windows_cli_if_needed()
            {
                tracing::warn!(
                    error = %err,
                    "windows installed CLI binary sync failed"
                );
            }
        });

    if crate::updater::is_auto_check_disabled() {
        return;
    }

    let app_handle = app.clone();
    let _ = thread::Builder::new()
        .name("tuulik-startup-update-check".to_owned())
        .spawn(move || {
            thread::sleep(Duration::from_secs(
                crate::updater::STARTUP_UPDATE_CHECK_DELAY_SECS,
            ));
            spawn_foreground_update_check(&app_handle);
        });
}

fn spawn_daemon_event_forwarder(
    app_handle: tauri::AppHandle,
    bridge: &dyn DaemonBridge,
) {
    let Some(mut rx) = bridge.subscribe_events() else {
        return;
    };
    tauri::async_runtime::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(evt) => {
                    if let DaemonEvent::ApprovalReviewRequested {
                        trigger,
                        ref proposal_ids,
                        pending_count,
                        urgent,
                    } = evt
                    {
                        let state = app_handle.state::<AppState>();
                        state.set_pending_approval_review(
                            ApprovalReviewWakePayload {
                                trigger,
                                proposal_ids: proposal_ids.clone(),
                                pending_count,
                                urgent,
                            },
                        );
                        let app_for_ui = app_handle.clone();
                        let evt_for_emit = evt.clone();
                        let _ = app_handle.run_on_main_thread(move || {
                            activate_approval_window(
                                &app_for_ui,
                                Some(&evt_for_emit),
                            );
                        });
                        continue;
                    }
                    if let DaemonEvent::AssistantStream(ref stream_evt) = evt {
                        let _ =
                            app_handle.emit(EVENT_ASSISTANT_STREAM, stream_evt);
                        continue;
                    }
                    let should_refresh_tray = matches!(
                        evt,
                        DaemonEvent::MailArrived(_)
                            | DaemonEvent::AccountStateChanged { .. }
                            | DaemonEvent::AuthExpired { .. }
                    );
                    let _ = app_handle.emit(EVENT_DAEMON_EVENT, &evt);
                    if should_refresh_tray {
                        refresh_tray_tooltip_async(&app_handle);
                    }
                }
                Err(RecvError::Lagged(lagged)) => {
                    let _ = app_handle.emit(
                        EVENT_DAEMON_EVENT,
                        &DaemonEvent::ResyncRequired { lagged },
                    );
                    refresh_tray_tooltip_async(&app_handle);
                }
                Err(RecvError::Closed) => break,
            }
        }
    });
}

pub(crate) fn refresh_tray_tooltip_async(app: &tauri::AppHandle) {
    TRAY_REFRESH_PENDING.store(true, Ordering::Release);
    if TRAY_REFRESH_IN_FLIGHT
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let state = app.state::<AppState>();
    let bridge = state.bridge.clone();
    let app_handle = app.clone();
    let spawn_res = thread::Builder::new()
        .name("tuulik-tray-status".to_owned())
        .spawn(move || {
            loop {
                TRAY_REFRESH_PENDING.store(false, Ordering::Release);
                if let Ok(summary) = bridge.get_tray_summary()
                    && let Some(tray) = app_handle.tray_by_id(TRAY_ID)
                {
                    let _ = tray.set_tooltip(Some(summary.tooltip));
                }
                if !TRAY_REFRESH_PENDING.load(Ordering::Acquire) {
                    TRAY_REFRESH_IN_FLIGHT.store(false, Ordering::Release);
                    if TRAY_REFRESH_PENDING.load(Ordering::Acquire)
                        && TRAY_REFRESH_IN_FLIGHT
                            .compare_exchange(
                                false,
                                true,
                                Ordering::AcqRel,
                                Ordering::Acquire,
                            )
                            .is_ok()
                    {
                        continue;
                    }
                    break;
                }
            }
        });
    if spawn_res.is_err() {
        TRAY_REFRESH_PENDING.store(false, Ordering::Release);
        TRAY_REFRESH_IN_FLIGHT.store(false, Ordering::Release);
    }
}

/// Returns `true` when `url` is a safe external link (`http`, `https`, or
/// `mailto`) permitted to be handled via the external-link confirmation flow.
pub fn is_safe_external_link_url(url: &url::Url) -> bool {
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    match url.scheme() {
        "http" | "https" => url.host().is_some(),
        "mailto" => !url.path().is_empty() || url.query().is_some(),
        _ => false,
    }
}

/// Classify a main `WebView` navigation target into internal allow, external
/// link prompt, or hard block.
pub fn classify_main_webview_navigation(
    url: &url::Url,
) -> WebviewNavigationDecision {
    if is_allowed_main_webview_navigation(url) {
        WebviewNavigationDecision::AllowInWebview
    } else if is_safe_external_link_url(url) {
        WebviewNavigationDecision::PromptExternalLink
    } else {
        WebviewNavigationDecision::Block
    }
}

fn emit_external_link_requested(app: &tauri::AppHandle, url: &url::Url) {
    if let Err(err) = app.emit(
        EVENT_EXTERNAL_LINK_REQUESTED,
        ExternalLinkRequestedPayload {
            url: url.to_string(),
        },
    ) {
        tracing::warn!(
            error = %err,
            "failed emitting external link confirmation event"
        );
    }
}

/// Returns `true` when `url` is a permitted origin inside the main Tuulik
/// `WebView` shell (app shell origins, `about:blank`/`about:srcdoc`, and the
/// sandboxed `tuulik-mail://` email protocol).
pub fn is_allowed_main_webview_navigation(url: &url::Url) -> bool {
    let raw = url.as_str();
    if raw == "about:blank" || raw == "about:srcdoc" {
        return true;
    }
    let scheme = url.scheme();
    let host = url.host_str().unwrap_or("");
    match (scheme, host) {
        ("tauri" | "tuulik-mail", _)
        | ("http" | "https", "tauri.localhost" | "tuulik-mail.localhost") => {
            true
        }
        ("http", "localhost" | "127.0.0.1") => url.port() == Some(1420),
        _ => false,
    }
}

fn attach_window_navigation_guards<'a>(
    builder: tauri::WebviewWindowBuilder<'a, tauri::Wry, tauri::AppHandle>,
    app: &'a tauri::AppHandle,
) -> tauri::WebviewWindowBuilder<'a, tauri::Wry, tauri::AppHandle> {
    let app_for_new_window = app.clone();
    let app_for_navigation = app.clone();
    builder
        .on_new_window(move |url, _features| {
            if is_safe_external_link_url(&url) {
                emit_external_link_requested(&app_for_new_window, &url);
            }
            tauri::webview::NewWindowResponse::Deny
        })
        .on_navigation(move |url| match classify_main_webview_navigation(url) {
            WebviewNavigationDecision::AllowInWebview => true,
            WebviewNavigationDecision::PromptExternalLink => {
                emit_external_link_requested(&app_for_navigation, url);
                false
            }
            WebviewNavigationDecision::Block => false,
        })
}

fn build_approval_window(
    app: &tauri::AppHandle,
) -> tauri::Result<tauri::WebviewWindow> {
    let builder = WebviewWindowBuilder::new(
        app,
        APPROVAL_WINDOW_LABEL,
        WebviewUrl::App(std::path::PathBuf::from(APPROVAL_WINDOW_ROUTE)),
    )
    .title("Tuulik · 待审批")
    .inner_size(540.0, 620.0)
    .min_inner_size(460.0, 480.0)
    .resizable(true)
    .center();
    attach_window_navigation_guards(builder, app).build()
}

pub(crate) fn open_or_recreate_approval_window(
    app: &tauri::AppHandle,
) -> Option<tauri::WebviewWindow> {
    let state = app.state::<AppState>();
    let existing = app.get_webview_window(APPROVAL_WINDOW_LABEL);
    match state.lifecycle.on_open_approval_window(existing.is_some()) {
        OpenWindowAction::FocusExisting => existing,
        OpenWindowAction::RecreateWebView => match build_approval_window(app) {
            Ok(window) => Some(window),
            Err(err) => {
                tracing::error!(
                    error = %err,
                    "failed to build approval-review WebView window"
                );
                None
            }
        },
    }
}

pub(crate) fn activate_approval_window(
    app: &tauri::AppHandle,
    daemon_event: Option<&DaemonEvent>,
) {
    crate::notifications::run_activation_sequence(
        || open_or_recreate_approval_window(app),
        crate::notifications::bring_app_to_foreground,
        |window| {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        },
        || {
            if let Some(evt) = daemon_event {
                let _ = app.emit(EVENT_DAEMON_EVENT, evt);
            }
        },
    );
}

fn build_main_window(
    app: &tauri::AppHandle,
) -> tauri::Result<tauri::WebviewWindow> {
    let builder = app
        .config()
        .app
        .windows
        .iter()
        .find(|cfg| cfg.label == MAIN_WINDOW_LABEL)
        .map_or_else(
            || {
                Ok(WebviewWindowBuilder::new(
                    app,
                    MAIN_WINDOW_LABEL,
                    WebviewUrl::default(),
                )
                .title("Tuulik")
                .inner_size(1280.0, 820.0)
                .min_inner_size(960.0, 640.0))
            },
            |cfg| WebviewWindowBuilder::from_config(app, cfg),
        )?;

    attach_window_navigation_guards(builder, app).build()
}

pub(crate) fn open_or_recreate_main_window(
    app: &tauri::AppHandle,
) -> Option<tauri::WebviewWindow> {
    let state = app.state::<AppState>();
    let existing = app.get_webview_window(MAIN_WINDOW_LABEL);
    match state.lifecycle.on_open_main_window(existing.is_some()) {
        OpenWindowAction::FocusExisting => {
            if let Some(window) = existing {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
                Some(window)
            } else {
                None
            }
        }
        OpenWindowAction::RecreateWebView => match build_main_window(app) {
            Ok(window) => {
                state.lifecycle.mark_main_window_opened();
                let _ = window.show();
                let _ = window.set_focus();
                Some(window)
            }
            Err(err) => {
                tracing::error!(
                    error = %err,
                    "failed to recreate main WebView window"
                );
                None
            }
        },
    }
}

fn handle_tray_quit(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    let action = state.lifecycle.on_tray_quit();
    if action.shutdown_daemon
        && let Err(err) = shutdown_daemon_with_bound(
            state.bridge.clone(),
            TRAY_QUIT_SHUTDOWN_TIMEOUT,
        )
    {
        tracing::warn!(
            error = %err,
            "best-effort tuulik-daemon shutdown failed during tray quit"
        );
    }
    app.exit(action.exit_code);
}

#[cfg(test)]
mod tests;
