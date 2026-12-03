//! `tuulik-app`: thin Tauri v2 desktop shell exposing Day-1 commands forwarded
//! directly to [`tuulik_core::TuulikService`].

pub mod commands;

use commands::{
    AppState, get_ai_routing_status, get_daemon_status, list_accounts,
    list_categories, list_pending_approvals,
};
use tuulik_daemon::DaemonRuntime;

/// Build a configured Tauri application builder with Day-1 commands registered.
pub fn build_tauri_app(state: AppState) -> tauri::Builder<tauri::Wry> {
    tauri::Builder::default().manage(state).invoke_handler(
        tauri::generate_handler![
            get_daemon_status,
            list_accounts,
            list_categories,
            list_pending_approvals,
            get_ai_routing_status,
        ],
    )
}

/// Generate the compile-time Tauri context from `tauri.conf.json`.
///
/// With default features (`custom-protocol` disabled) and `devUrl` configured
/// in `tauri.conf.json`, Tauri v2 uses empty dev assets and builds cleanly even
/// when `apps/web/dist` has not been produced yet.
pub fn tauri_context() -> tauri::Context<tauri::Wry> {
    tauri::generate_context!()
}

/// Launch the Tuulik Tauri v2 desktop shell.
pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = DaemonRuntime::boot_in_memory("tauri-local-bootstrap")?;
    let state = AppState::new(runtime.service);
    build_tauri_app(state).run(tauri_context())?;
    Ok(())
}

#[cfg(test)]
mod tests;
