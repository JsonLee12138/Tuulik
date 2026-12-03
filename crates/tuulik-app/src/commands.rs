//! Thin async Tauri v2 command handlers forwarding directly to `tuulik-daemon`
//! over Local IPC.
//!
//! Strictly follows ADR-001: zero business logic, SQL, credential encryption,
//! IMAP, or AI routing lives in `tuulik-app`. Every command offloads blocking
//! IPC I/O and cold-start backoff onto `tauri::async_runtime::spawn_blocking`
//! so the GUI main event loop is never blocked.

use std::sync::Arc;

use tauri::State;
use tuulik_core::{
    AccountSummaryDto, AiRoutingStatusDto, ApprovalProposalSummaryDto,
    CategorySummaryDto, CredentialKind, CredentialSummaryDto, DaemonStatusDto,
    DeleteCredentialResponse, SaveCredentialRequest,
};

use crate::ipc_client::DaemonBridge;
use crate::lifecycle::WindowLifecycleController;

/// Shared application state managed by Tauri.
#[derive(Clone, Debug)]
pub struct AppState {
    pub bridge: Arc<dyn DaemonBridge>,
    pub lifecycle: Arc<WindowLifecycleController>,
}

impl AppState {
    pub fn new(bridge: Arc<dyn DaemonBridge>) -> Self {
        Self::with_lifecycle(
            bridge,
            Arc::new(WindowLifecycleController::default()),
        )
    }

    pub const fn with_lifecycle(
        bridge: Arc<dyn DaemonBridge>,
        lifecycle: Arc<WindowLifecycleController>,
    ) -> Self {
        Self { bridge, lifecycle }
    }

    pub fn daemon_status(&self) -> Result<DaemonStatusDto, String> {
        self.bridge.get_daemon_status()
    }

    pub fn accounts(&self) -> Result<Vec<AccountSummaryDto>, String> {
        self.bridge.list_accounts()
    }

    pub fn categories(&self) -> Result<Vec<CategorySummaryDto>, String> {
        self.bridge.list_categories()
    }

    pub fn pending_approvals(
        &self,
    ) -> Result<Vec<ApprovalProposalSummaryDto>, String> {
        self.bridge.list_pending_approvals()
    }

    pub fn ai_routing_status(&self) -> Result<AiRoutingStatusDto, String> {
        self.bridge.get_ai_routing_status()
    }

    pub fn credentials(&self) -> Result<Vec<CredentialSummaryDto>, String> {
        self.bridge.list_credentials()
    }

    pub fn save_credential(
        &self,
        request: &SaveCredentialRequest,
    ) -> Result<CredentialSummaryDto, String> {
        self.bridge.save_credential(request)
    }

    pub fn delete_credential(
        &self,
        id: &str,
    ) -> Result<DeleteCredentialResponse, String> {
        self.bridge.delete_credential(id)
    }

    pub fn shutdown_daemon(&self) -> Result<(), String> {
        self.bridge.shutdown_daemon()
    }
}

async fn run_blocking_ipc<T, F>(
    bridge: Arc<dyn DaemonBridge>,
    op: F,
) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(&(dyn DaemonBridge + 'static)) -> Result<T, String>
        + Send
        + 'static,
{
    tauri::async_runtime::spawn_blocking(move || op(bridge.as_ref()))
        .await
        .map_err(|err| format!("daemon IPC task failed: {err}"))?
}

/// Day-1 Contract #1: `get_daemon_status`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn get_daemon_status(
    state: State<'_, AppState>,
) -> Result<DaemonStatusDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::get_daemon_status).await
}

/// Day-1 Contract #2: `list_accounts`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn list_accounts(
    state: State<'_, AppState>,
) -> Result<Vec<AccountSummaryDto>, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::list_accounts).await
}

/// Day-1 Contract #3: `list_categories`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn list_categories(
    state: State<'_, AppState>,
) -> Result<Vec<CategorySummaryDto>, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::list_categories).await
}

/// Day-1 Contract #4: `list_pending_approvals`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn list_pending_approvals(
    state: State<'_, AppState>,
) -> Result<Vec<ApprovalProposalSummaryDto>, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::list_pending_approvals).await
}

/// Day-1 Contract #5: `get_ai_routing_status`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn get_ai_routing_status(
    state: State<'_, AppState>,
) -> Result<AiRoutingStatusDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::get_ai_routing_status).await
}

/// Day-2 Credentials Contract #1: `list_credentials`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn list_credentials(
    state: State<'_, AppState>,
) -> Result<Vec<CredentialSummaryDto>, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::list_credentials).await
}

/// Day-2 Credentials Contract #2: `save_credential`.
///
/// Matches frontend `invoke('save_credential', { id, label, kind,
/// accountOrProvider, secret })`. Secret is immediately wrapped in
/// [`SaveCredentialRequest`] (redacted `Debug`, zeroized on drop) and
/// forwarded to `tuulik-daemon` on a blocking worker thread.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn save_credential(
    state: State<'_, AppState>,
    id: String,
    label: String,
    kind: CredentialKind,
    account_or_provider: String,
    secret: String,
) -> Result<CredentialSummaryDto, String> {
    let request = SaveCredentialRequest {
        id,
        label,
        kind,
        account_or_provider,
        secret,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| {
        let res = b.save_credential(&request);
        drop(request);
        res
    })
    .await
}

/// Day-2 Credentials Contract #3: `delete_credential`.
///
/// Matches frontend `invoke('delete_credential', { id })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn delete_credential(
    state: State<'_, AppState>,
    id: String,
) -> Result<DeleteCredentialResponse, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.delete_credential(&id)).await
}
