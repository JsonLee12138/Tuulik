//! Per-request IPC-First & zero-sticky offline [`McpBackend`] for
//! `tuulik mcp` (`JSO-392`).

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use tuulik_core::{
    McpAccessMode, McpBackend, McpToolError, McpToolTier, PlatformAdapters,
    Storage, dispatch_storage_l1_tool, dispatch_storage_mcp_tool_with_gui,
    lookup_mcp_tool,
};

use crate::approval_scheduler::{
    ApprovalGuiLauncher, SiblingAppConfirmCleanupLauncher,
};

use crate::ipc::{
    DEFAULT_MCP_IPC_TIMEOUT, IPC_TOKEN_FILE_NAME, IpcClient, IpcEndpoint,
    IpcError, IpcMcpCallRequest, read_ipc_token,
};
use crate::lock::InstanceLock;
use crate::platform::{AppChannel, DesktopEnv};

const LOCK_RETRY_BUDGET: Duration = Duration::from_millis(1500);
const LOCK_RETRY_STEP: Duration = Duration::from_millis(100);
const DB_FILE_NAME: &str = "tuulik.db";

/// Configuration governing channel-isolated IPC routing and offline `SQLite`
/// access for [`HybridMcpBackend`].
#[derive(Clone, Debug)]
pub struct HybridMcpConfig {
    pub data_dir: PathBuf,
    pub channel: AppChannel,
    pub access_mode: McpAccessMode,
    pub ipc_timeout: Duration,
    pub lock_retry_budget: Duration,
    pub lock_retry_step: Duration,
}

impl HybridMcpConfig {
    /// Construct a configuration targeting an explicit `data_dir` and `channel`.
    pub const fn new(
        data_dir: PathBuf,
        channel: AppChannel,
        access_mode: McpAccessMode,
    ) -> Self {
        Self {
            data_dir,
            channel,
            access_mode,
            ipc_timeout: DEFAULT_MCP_IPC_TIMEOUT,
            lock_retry_budget: LOCK_RETRY_BUDGET,
            lock_retry_step: LOCK_RETRY_STEP,
        }
    }

    /// Resolve data directory and channel from CLI overrides or environment
    /// (`TUULIK_DATA_DIR`, compiled [`AppChannel`]).
    pub fn resolve(
        access_mode: McpAccessMode,
        data_dir_override: Option<PathBuf>,
        channel_override: Option<AppChannel>,
    ) -> Result<Self, String> {
        let channel = channel_override.unwrap_or_else(AppChannel::compiled);
        let env = DesktopEnv::current().with_channel(channel);
        let data_dir = if let Some(explicit) = data_dir_override {
            explicit
        } else if let Some(env_dir) = std::env::var_os("TUULIK_DATA_DIR")
            && !env_dir.is_empty()
        {
            PathBuf::from(env_dir)
        } else {
            env.app_data_dir().ok_or_else(|| {
                "unable to resolve Tuulik app data directory".to_owned()
            })?
        };
        Ok(Self::new(data_dir, channel, access_mode))
    }

    /// Derive the [`DesktopEnv`] scoped to the configured channel.
    pub fn desktop_env(&self) -> DesktopEnv {
        DesktopEnv::current().with_channel(self.channel)
    }

    /// Resolve the Local IPC endpoint for this configuration's `data_dir`.
    pub fn ipc_endpoint(&self) -> IpcEndpoint {
        let env = self.desktop_env();
        IpcEndpoint::resolve_for_data_dir(
            env.os,
            &self.data_dir,
            env.username.as_deref(),
        )
    }
}

/// Hybrid headless backend combining per-request Local IPC delegation with a
/// zero-sticky, lock-respecting offline `SQLite` fallback.
///
/// Guarantees:
/// - Never holds `daemon.lock` and never auto-launches `tuulik-daemon`.
/// - Never creates `data_dir`, `tuulik.db`, or `daemon.lock` under
///   `--read-only` or L1 reads (`Storage::open_read_only`).
/// - Fails closed (`DAEMON_PROTOCOL_MISMATCH`, `DAEMON_UNAUTHORIZED`,
///   `DAEMON_BUSY_OR_UNREACHABLE`) rather than bypassing a live daemon.
/// - Touches zero OS Keychain items in offline mode (`PlatformAdapters::headless_default`).
#[derive(Clone, Debug)]
pub struct HybridMcpBackend {
    config: HybridMcpConfig,
}

impl HybridMcpBackend {
    /// Construct a hybrid backend from `config`.
    pub const fn new(config: HybridMcpConfig) -> Self {
        Self { config }
    }

    /// Borrow the active configuration.
    pub const fn config(&self) -> &HybridMcpConfig {
        &self.config
    }

    fn run_offline(
        &self,
        spec_tier: McpToolTier,
        name: &str,
        arguments: Value,
    ) -> Result<Value, McpToolError> {
        let db_path = self.config.data_dir.join(DB_FILE_NAME);
        let now_secs = unix_now_secs();

        if self.config.access_mode == McpAccessMode::ReadOnly
            || spec_tier == McpToolTier::L1ReadOnly
        {
            let storage = Storage::open_read_only(&db_path)
                .map_err(|err| McpToolError::from_core(&err))?;
            return dispatch_storage_l1_tool(
                &storage, name, arguments, now_secs,
            );
        }

        // Offline ReadWrite path: explicitly instantiate zero-Keychain noop
        // adapters, open existing DB without creating missing files, execute one
        // `BEGIN IMMEDIATE` transaction, and immediately drop the handle.
        let _noop_adapters = PlatformAdapters::headless_default();
        let needs_gui_probe =
            matches!(name, "update_category" | "delete_category")
                || (matches!(
                    name,
                    "expunge_messages"
                        | "bulk_cross_category_delete"
                        | "high_risk_unsubscribe"
                ) && arguments
                    .get("urgentInteractive")
                    .and_then(Value::as_bool)
                    .unwrap_or(false));
        let desktop_env = self.config.desktop_env();
        let gui_available = needs_gui_probe && desktop_env.has_gui_session();

        let mut storage = Storage::open_existing(&db_path)
            .map_err(|err| McpToolError::from_core(&err))?;
        let outcome = dispatch_storage_mcp_tool_with_gui(
            &mut storage,
            self.config.access_mode,
            name,
            arguments,
            false,
            gui_available,
            Some(now_secs),
        )?;
        drop(storage);

        if gui_available
            && outcome.get("status").and_then(Value::as_str)
                == Some("urgentReviewPrompted")
            && let Ok(exe) = std::env::current_exe()
        {
            let resolved_exe = std::fs::canonicalize(&exe).unwrap_or(exe);
            let launcher = SiblingAppConfirmCleanupLauncher::new(
                desktop_env.os,
                resolved_exe,
                self.config.data_dir.clone(),
            );
            let _ = launcher.launch_confirm_cleanup();
        }
        Ok(outcome)
    }
}

impl McpBackend for HybridMcpBackend {
    fn access_mode(&self) -> McpAccessMode {
        self.config.access_mode
    }

    fn call_tool(
        &self,
        name: &str,
        arguments: Value,
    ) -> Result<Value, McpToolError> {
        let spec = lookup_mcp_tool(name).ok_or_else(|| {
            McpToolError::invalid_params(format!("unknown MCP tool `{name}`"))
        })?;
        if self.config.access_mode == McpAccessMode::ReadOnly
            && spec.tier != McpToolTier::L1ReadOnly
        {
            return Err(McpToolError::read_only(name));
        }

        let endpoint = self.config.ipc_endpoint();
        match try_call_over_ipc(&endpoint, &self.config, name, &arguments) {
            IpcAttempt::Done(result) => return result,
            IpcAttempt::FailClosed(err) => return Err(err),
            IpcAttempt::Unavailable => {}
        }

        // IPC unreachable: non-destructively probe `daemon.lock` (only if file
        // exists; never creates `data_dir` or an empty lock file).
        let lock_held = InstanceLock::is_active_lock_held(
            &self.config.data_dir,
        )
        .map_err(|err| McpToolError::new("IO_ERROR", err.to_string()))?;

        if lock_held {
            let deadline = Instant::now() + self.config.lock_retry_budget;
            loop {
                let remaining =
                    deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(McpToolError::new(
                        "DAEMON_BUSY_OR_UNREACHABLE",
                        format!(
                            "tuulik-daemon holds lock in `{}` but Local IPC is unreachable after {:?}",
                            self.config.data_dir.display(),
                            self.config.lock_retry_budget
                        ),
                    ));
                }
                std::thread::sleep(self.config.lock_retry_step.min(remaining));
                match try_call_over_ipc(
                    &endpoint,
                    &self.config,
                    name,
                    &arguments,
                ) {
                    IpcAttempt::Done(result) => return result,
                    IpcAttempt::FailClosed(err) => return Err(err),
                    IpcAttempt::Unavailable => {}
                }
            }
        }

        self.run_offline(spec.tier, name, arguments)
    }
}

enum IpcAttempt {
    Done(Result<Value, McpToolError>),
    FailClosed(McpToolError),
    Unavailable,
}

fn try_call_over_ipc(
    endpoint: &IpcEndpoint,
    config: &HybridMcpConfig,
    name: &str,
    arguments: &Value,
) -> IpcAttempt {
    if !has_ipc_token_file(&config.data_dir) {
        return IpcAttempt::Unavailable;
    }
    let token = match read_ipc_token(&config.data_dir) {
        Ok(t) => t,
        Err(IpcError::Io(err)) if err.kind() == ErrorKind::NotFound => {
            return IpcAttempt::Unavailable;
        }
        Err(err) => {
            return IpcAttempt::FailClosed(McpToolError::new(
                "DAEMON_UNAUTHORIZED",
                format!("failed reading ipc.token: {err}"),
            ));
        }
    };

    let mut client = match IpcClient::connect_with_token_timeout(
        endpoint,
        token.as_str(),
        "tuulik-mcp",
        Some(config.ipc_timeout),
    ) {
        Ok(c) => c,
        Err(err @ IpcError::ProtocolVersionMismatch { .. }) => {
            return IpcAttempt::FailClosed(McpToolError::new(
                "DAEMON_PROTOCOL_MISMATCH",
                err.to_string(),
            ));
        }
        Err(err @ IpcError::Unauthorized) => {
            return IpcAttempt::FailClosed(McpToolError::new(
                "DAEMON_UNAUTHORIZED",
                err.to_string(),
            ));
        }
        Err(_) => return IpcAttempt::Unavailable,
    };

    let req = IpcMcpCallRequest {
        name: name.to_owned(),
        arguments: arguments.clone(),
        read_only: config.access_mode == McpAccessMode::ReadOnly,
    };
    match client.call_mcp_tool(&req) {
        Ok(outcome) => {
            if outcome.ok {
                IpcAttempt::Done(Ok(outcome.result.unwrap_or(Value::Null)))
            } else {
                IpcAttempt::Done(Err(outcome.error.unwrap_or_else(|| {
                    McpToolError::internal(
                        "daemon returned error without payload",
                    )
                })))
            }
        }
        Err(IpcError::ProtocolVersionMismatch { .. }) => {
            IpcAttempt::FailClosed(McpToolError::new(
                "DAEMON_PROTOCOL_MISMATCH",
                "IPC version mismatch",
            ))
        }
        Err(IpcError::Unauthorized) => IpcAttempt::FailClosed(
            McpToolError::new("DAEMON_UNAUTHORIZED", "IPC unauthorized"),
        ),
        Err(IpcError::Io(err))
            if matches!(
                err.kind(),
                ErrorKind::TimedOut | ErrorKind::WouldBlock
            ) =>
        {
            IpcAttempt::FailClosed(McpToolError::new(
                "DAEMON_BUSY_OR_UNREACHABLE",
                format!(
                    "post-dispatch daemon IPC timed out (fail-closed): {err}"
                ),
            ))
        }
        Err(err) => IpcAttempt::FailClosed(McpToolError::new(
            "DAEMON_IPC_ERROR",
            format!("post-dispatch daemon IPC failure (fail-closed): {err}"),
        )),
    }
}

fn has_ipc_token_file(data_dir: &Path) -> bool {
    data_dir.join(IPC_TOKEN_FILE_NAME).is_file()
}

fn unix_now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs().cast_signed())
}
