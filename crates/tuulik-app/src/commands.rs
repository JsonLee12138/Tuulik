//! Thin Tauri v2 command handlers forwarding directly to [`TuulikService`].
//!
//! Strictly follows ADR-001: zero business logic, SQL, IMAP, or AI routing
//! lives in `tuulik-app`; every command delegates directly to `tuulik-core`.

use std::sync::Arc;

use tauri::State;
use tuulik_core::{
    AccountSummaryDto, AiRoutingStatusDto, ApprovalProposalSummaryDto,
    CategorySummaryDto, DaemonStatusDto, TuulikService,
};

/// Shared application state managed by Tauri.
#[derive(Clone, Debug)]
pub struct AppState {
    pub service: Arc<TuulikService>,
}

impl AppState {
    pub const fn new(service: Arc<TuulikService>) -> Self {
        Self { service }
    }

    pub fn daemon_status(&self) -> Result<DaemonStatusDto, String> {
        self.service
            .get_daemon_status()
            .map_err(|err| err.to_string())
    }

    pub fn accounts(&self) -> Result<Vec<AccountSummaryDto>, String> {
        self.service.list_accounts().map_err(|err| err.to_string())
    }

    pub fn categories(&self) -> Result<Vec<CategorySummaryDto>, String> {
        self.service
            .list_categories()
            .map_err(|err| err.to_string())
    }

    pub fn pending_approvals(
        &self,
    ) -> Result<Vec<ApprovalProposalSummaryDto>, String> {
        self.service
            .list_pending_approvals()
            .map_err(|err| err.to_string())
    }

    pub fn ai_routing_status(&self) -> Result<AiRoutingStatusDto, String> {
        self.service
            .get_ai_routing_status()
            .map_err(|err| err.to_string())
    }
}

/// Day-1 Contract #1: `get_daemon_status`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub fn get_daemon_status(
    state: State<'_, AppState>,
) -> Result<DaemonStatusDto, String> {
    state.daemon_status()
}

/// Day-1 Contract #2: `list_accounts`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub fn list_accounts(
    state: State<'_, AppState>,
) -> Result<Vec<AccountSummaryDto>, String> {
    state.accounts()
}

/// Day-1 Contract #3: `list_categories`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub fn list_categories(
    state: State<'_, AppState>,
) -> Result<Vec<CategorySummaryDto>, String> {
    state.categories()
}

/// Day-1 Contract #4: `list_pending_approvals`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub fn list_pending_approvals(
    state: State<'_, AppState>,
) -> Result<Vec<ApprovalProposalSummaryDto>, String> {
    state.pending_approvals()
}

/// Day-1 Contract #5: `get_ai_routing_status`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub fn get_ai_routing_status(
    state: State<'_, AppState>,
) -> Result<AiRoutingStatusDto, String> {
    state.ai_routing_status()
}
