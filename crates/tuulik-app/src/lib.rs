//! `tuulik-app`: thin Tauri v2 desktop shell forwarding Day-1 and Day-2
//! commands to headless `tuulik-daemon` over authenticated Local IPC, with
//! zero-`WebView` close-to-tray lifecycle management.

pub mod commands;
pub mod daemon_launcher;
pub mod embedded_runtime;
pub mod ipc_client;
pub mod lifecycle;
pub mod mail_protocol;

use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{
    MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
};
use tauri::{Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use crate::commands::{
    AppState, create_account, delete_account, delete_credential, delete_rule,
    detect_mail_provider, execute_cleanup, get_ai_config,
    get_ai_routing_status, get_analysis_stats, get_autostart_status,
    get_daemon_status, get_folder_counts, get_message_detail,
    get_notification_policy, list_accounts, list_categories, list_credentials,
    list_distillation_runs, list_messages, list_pending_approvals, list_rules,
    mark_message_read, mark_message_triage, mark_not_spam, plan_cleanup,
    probe_ai_slot, record_message_behavior, report_spam,
    resolve_approval_batch, restore_messages, rollback_distillation_run,
    run_distillation, save_ai_config, save_credential,
    save_notification_policy, search_messages, set_autostart_enabled,
    set_message_starred, start_oauth_login, test_account_connection,
    trigger_account_sync, unsubscribe_sender,
};
use crate::embedded_runtime::EmbeddedDaemonBridge;
use crate::ipc_client::DaemonBridge;
use crate::lifecycle::{
    CloseDecision, ExitDecision, MAIN_WINDOW_LABEL, OpenWindowAction, TRAY_ID,
    TRAY_MENU_OPEN_MAIN, TRAY_MENU_QUIT, TRAY_MENU_STATUS, TRAY_MENU_SYNC_ALL,
};
use crate::mail_protocol::{
    MAIL_PROTOCOL_SCHEME, handle_mail_protocol_request,
};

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
            setup_system_tray(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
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
        })
        .invoke_handler(tauri::generate_handler![
            get_daemon_status,
            list_accounts,
            list_categories,
            list_pending_approvals,
            get_ai_routing_status,
            list_credentials,
            save_credential,
            delete_credential,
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
            delete_account,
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
/// runtime (`EmbeddedDaemonBridge`, ADR-004).
pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let bridge = Arc::new(EmbeddedDaemonBridge::start_default()?);
    let state = AppState::new(bridge);
    run_with_state(state)
}

/// Build and run the Tauri event loop using `state`, keeping the process alive
/// in the system tray when the main `WebView` is destroyed and reopening the
/// main window on macOS Dock clicks.
pub fn run_with_state(
    state: AppState,
) -> Result<(), Box<dyn std::error::Error>> {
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
            open_or_recreate_main_window(app_handle);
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
    let quit_item =
        MenuItemBuilder::with_id(TRAY_MENU_QUIT, "退出").build(app)?;
    let menu = MenuBuilder::new(app)
        .items(&[&status_item, &open_item, &sync_all_item, &quit_item])
        .build()?;

    let mut tray_builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip("Tuulik")
        .on_menu_event(|app, event| match event.id().as_ref() {
            TRAY_MENU_OPEN_MAIN => open_or_recreate_main_window(app),
            TRAY_MENU_SYNC_ALL => handle_tray_sync_all(app),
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
                open_or_recreate_main_window(tray.app_handle());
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

fn refresh_tray_tooltip_async(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    let bridge = state.bridge.clone();
    let app_handle = app.clone();
    let _ = thread::Builder::new()
        .name("tuulik-tray-status".to_owned())
        .spawn(move || {
            if let Ok(summary) = bridge.get_tray_summary()
                && let Some(tray) = app_handle.tray_by_id(TRAY_ID)
            {
                let _ = tray.set_tooltip(Some(summary.tooltip));
            }
        });
}

fn open_or_recreate_main_window(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    let existing = app.get_webview_window(MAIN_WINDOW_LABEL);
    match state.lifecycle.on_open_main_window(existing.is_some()) {
        OpenWindowAction::FocusExisting => {
            if let Some(window) = existing {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }
        OpenWindowAction::RecreateWebView => {
            let created = app
                .config()
                .app
                .windows
                .iter()
                .find(|cfg| cfg.label == MAIN_WINDOW_LABEL)
                .map_or_else(
                    || {
                        WebviewWindowBuilder::new(
                            app,
                            MAIN_WINDOW_LABEL,
                            WebviewUrl::default(),
                        )
                        .title("Tuulik")
                        .inner_size(1280.0, 820.0)
                        .min_inner_size(960.0, 640.0)
                        .build()
                    },
                    |cfg| {
                        WebviewWindowBuilder::from_config(app, cfg)
                            .and_then(WebviewWindowBuilder::build)
                    },
                );
            match created {
                Ok(window) => {
                    state.lifecycle.mark_main_window_opened();
                    let _ = window.show();
                    let _ = window.set_focus();
                }
                Err(err) => {
                    tracing::error!(
                        error = %err,
                        "failed to recreate main WebView window"
                    );
                }
            }
        }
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
