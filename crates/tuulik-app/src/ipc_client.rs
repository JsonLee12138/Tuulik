//! Thin Local IPC forwarding bridge from `tuulik-app` to `tuulik-daemon`.
//!
//! Strictly contains zero business logic, SQL, credential encryption, or mail
//! protocol handling: every operation simply forwards an authenticated RPC to
//! `tuulik-daemon` (reconnecting once transparently if the daemon restarted).

use std::fmt;
use std::sync::Mutex;

use tuulik_core::{
    AccountSummaryDto, AiRoutingStatusDto, ApprovalProposalSummaryDto,
    CategorySummaryDto, CredentialSummaryDto, DaemonStatusDto,
    DeleteCredentialResponse, SaveCredentialRequest,
};
use tuulik_daemon::{DEFAULT_SHUTDOWN_IO_TIMEOUT, IpcClient, IpcError};

use crate::daemon_launcher::{DaemonConnectError, DaemonLauncher};

/// Thin transport trait forwarding Tauri commands to `tuulik-daemon`.
pub trait DaemonBridge: Send + Sync + fmt::Debug {
    fn get_daemon_status(&self) -> Result<DaemonStatusDto, String>;
    fn list_accounts(&self) -> Result<Vec<AccountSummaryDto>, String>;
    fn list_categories(&self) -> Result<Vec<CategorySummaryDto>, String>;
    fn list_pending_approvals(
        &self,
    ) -> Result<Vec<ApprovalProposalSummaryDto>, String>;
    fn get_ai_routing_status(&self) -> Result<AiRoutingStatusDto, String>;
    fn list_credentials(&self) -> Result<Vec<CredentialSummaryDto>, String>;
    fn save_credential(
        &self,
        req: &SaveCredentialRequest,
    ) -> Result<CredentialSummaryDto, String>;
    fn delete_credential(
        &self,
        id: &str,
    ) -> Result<DeleteCredentialResponse, String>;
    fn shutdown_daemon(&self) -> Result<(), String>;
}

/// Live Local IPC client wrapper backed by [`DaemonLauncher`].
///
/// Reuses an authenticated [`IpcClient`] connection across commands and
/// automatically re-runs [`DaemonLauncher::connect_or_launch`] on cold start or
/// transient transport disconnect so frontend "Retry connection" works
/// seamlessly.
#[derive(Debug)]
pub struct LiveDaemonBridge {
    launcher: DaemonLauncher,
    client: Mutex<Option<IpcClient>>,
}

impl LiveDaemonBridge {
    pub const fn new(launcher: DaemonLauncher) -> Self {
        Self {
            launcher,
            client: Mutex::new(None),
        }
    }

    /// Eagerly verify or start `tuulik-daemon` and cache the authenticated IPC
    /// session.
    pub fn ensure_connected(&self) -> Result<(), DaemonConnectError> {
        let mut guard = self.client.lock().map_err(|_| DaemonConnectError {
            code: "IPC_LOCK_POISONED".to_owned(),
            endpoint_label: format!("{:?}", self.launcher.config().endpoint),
            attempts: 0,
            elapsed_ms: 0,
            retryable: true,
            last_error: "internal IPC client lock poisoned".to_owned(),
        })?;
        if guard.is_none() {
            *guard = Some(self.launcher.connect_or_launch()?);
        }
        drop(guard);
        Ok(())
    }

    fn execute<T>(
        &self,
        op: impl Fn(&mut IpcClient) -> Result<T, IpcError>,
    ) -> Result<T, String> {
        let mut guard = self
            .client
            .lock()
            .map_err(|_| "internal IPC client lock poisoned".to_owned())?;

        if guard.is_none() {
            *guard = Some(
                self.launcher
                    .connect_or_launch()
                    .map_err(|err| err.to_string())?,
            );
        }

        let first_attempt = guard.as_mut().map(&op);
        let outcome = match first_attempt {
            Some(Ok(val)) => Ok(val),
            Some(Err(err)) if is_reconnectable(&err) => {
                // Connection dropped (e.g., daemon restarted); reconnect once.
                *guard = None;
                let mut fresh = self
                    .launcher
                    .connect_or_launch()
                    .map_err(|e| e.to_string())?;
                let retried = op(&mut fresh).map_err(|e| e.to_string())?;
                *guard = Some(fresh);
                Ok(retried)
            }
            Some(Err(err)) => Err(err.to_string()),
            None => Err("daemon IPC client unavailable".to_owned()),
        };
        drop(guard);
        outcome
    }
}

const fn is_reconnectable(err: &IpcError) -> bool {
    matches!(
        err,
        IpcError::Io(_) | IpcError::Protocol(_) | IpcError::Unauthorized
    )
}

impl DaemonBridge for LiveDaemonBridge {
    fn get_daemon_status(&self) -> Result<DaemonStatusDto, String> {
        self.execute(IpcClient::get_daemon_status)
    }

    fn list_accounts(&self) -> Result<Vec<AccountSummaryDto>, String> {
        self.execute(IpcClient::list_accounts)
    }

    fn list_categories(&self) -> Result<Vec<CategorySummaryDto>, String> {
        self.execute(IpcClient::list_categories)
    }

    fn list_pending_approvals(
        &self,
    ) -> Result<Vec<ApprovalProposalSummaryDto>, String> {
        self.execute(IpcClient::list_pending_approvals)
    }

    fn get_ai_routing_status(&self) -> Result<AiRoutingStatusDto, String> {
        self.execute(IpcClient::get_ai_routing_status)
    }

    fn list_credentials(&self) -> Result<Vec<CredentialSummaryDto>, String> {
        self.execute(IpcClient::list_credentials)
    }

    fn save_credential(
        &self,
        req: &SaveCredentialRequest,
    ) -> Result<CredentialSummaryDto, String> {
        self.execute(|client| client.save_credential(req))
    }

    fn delete_credential(
        &self,
        id: &str,
    ) -> Result<DeleteCredentialResponse, String> {
        self.execute(|client| client.delete_credential(id))
    }

    fn shutdown_daemon(&self) -> Result<(), String> {
        let cached = self
            .client
            .lock()
            .map_err(|_| "internal IPC client lock poisoned".to_owned())?
            .take();

        if let Some(mut client) = cached {
            match client.shutdown_with_timeout(DEFAULT_SHUTDOWN_IO_TIMEOUT) {
                Ok(()) => return Ok(()),
                Err(err) if is_reconnectable(&err) => {
                    // Cached connection went stale (e.g., daemon restarted
                    // with a new ipc.token); fall through to a one-shot fresh
                    // connect with short timeout without spawning a new daemon.
                }
                Err(err) => return Err(err.to_string()),
            }
        }

        // One-shot short-timeout connect only if daemon is already online
        // (never launch a daemon during quit).
        let cfg = self.launcher.config();
        match IpcClient::connect_from_data_dir_timeout(
            &cfg.endpoint,
            &cfg.data_dir,
            "tauri-app-shutdown",
            Some(DEFAULT_SHUTDOWN_IO_TIMEOUT),
        ) {
            Ok(mut client) => client
                .shutdown_with_timeout(DEFAULT_SHUTDOWN_IO_TIMEOUT)
                .map_err(|err| err.to_string()),
            Err(_) => Ok(()),
        }
    }
}
