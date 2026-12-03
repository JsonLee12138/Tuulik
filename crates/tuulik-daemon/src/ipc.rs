//! Local IPC server boundary between `tuulik-daemon` and `tuulik-app` / CLI /
//! MCP clients.
//!
//! Enforces POSIX `sun_path` length safety (`<= 96` bytes with `/tmp` fallback),
//! `1 MiB` frame ceiling, and `ipc.token` authentication before dispatching
//! Day-1 contract calls to [`TuulikService`].

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use tuulik_core::{CoreError, TuulikService};
use zeroize::Zeroizing;

use crate::platform::{DesktopEnv, DesktopOs};

/// Safe Unix domain socket path byte cap below POSIX `sun_path` 104/108 limit.
pub const MAX_SOCKET_PATH_BYTES: usize = 96;

/// Maximum NDJSON frame length (`1 MiB`).
pub const MAX_IPC_FRAME_BYTES: usize = 1 << 20;

/// Current local IPC protocol version.
pub const IPC_PROTOCOL_VERSION: u32 = 1;

/// Errors emitted by local IPC endpoint validation or request dispatch.
#[derive(Debug, Error)]
pub enum IpcError {
    #[error("IPC frame exceeds {MAX_IPC_FRAME_BYTES} bytes")]
    FrameTooLarge,

    #[error("IPC authentication failed")]
    Unauthorized,

    #[error("unknown IPC method `{0}`")]
    UnknownMethod(String),

    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("core service error: {0}")]
    Core(#[from] CoreError),
}

/// Resolved local IPC transport endpoint across macOS, Linux, and Windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IpcEndpoint {
    UnixSocket(PathBuf),
    WindowsNamedPipe(String),
}

impl IpcEndpoint {
    /// Resolve the local IPC endpoint for `env`, enforcing
    /// [`MAX_SOCKET_PATH_BYTES`] on Unix systems and sanitizing untrusted
    /// username values against path traversal.
    pub fn resolve(env: &DesktopEnv) -> Self {
        let user_tag = sanitize_user_tag(env.username.as_deref());
        match env.os {
            DesktopOs::Windows => Self::WindowsNamedPipe(format!(
                r"\\.\pipe\tuulik-daemon-{user_tag}"
            )),
            DesktopOs::MacOs | DesktopOs::Linux => {
                let preferred = env.app_data_dir().map_or_else(
                    || PathBuf::from(format!("/tmp/tuulik-{user_tag}.sock")),
                    |dir| dir.join("daemon.sock"),
                );
                if preferred.as_os_str().len() <= MAX_SOCKET_PATH_BYTES {
                    Self::UnixSocket(preferred)
                } else {
                    Self::UnixSocket(PathBuf::from(format!(
                        "/tmp/tuulik-{user_tag}.sock"
                    )))
                }
            }
        }
    }
}

/// Sanitize an OS username into a short, path-safe ASCII token.
///
/// Keeps only `[a-zA-Z0-9_-]` and appends an FNV-1a hash so fallback
/// `/tmp/tuulik-<tag>.sock` paths never contain `/` or `..` and fit under
/// `MAX_SOCKET_PATH_BYTES`.
fn sanitize_user_tag(username: Option<&str>) -> String {
    let raw = username.unwrap_or("user");
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in raw.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let prefix: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(16)
        .collect();
    if prefix.is_empty() {
        format!("u-{hash:012x}")
    } else {
        format!("{prefix}-{hash:012x}")
    }
}

/// First-frame authentication handshake payload.
///
/// Manual [`fmt::Debug`] redacts `token` so secrets never leak to logs.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcAuthHello {
    pub token: String,
    pub client_kind: String,
    pub protocol_version: u32,
}

impl fmt::Debug for IpcAuthHello {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IpcAuthHello")
            .field("token", &"[REDACTED]")
            .field("client_kind", &self.client_kind)
            .field("protocol_version", &self.protocol_version)
            .finish()
    }
}

/// Client-to-daemon NDJSON request frame.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcRequest {
    pub req_id: u64,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

/// Daemon-to-client NDJSON response frame.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcResponse {
    pub req_id: u64,
    pub ok: bool,
    pub result: Option<Value>,
    pub error: Option<String>,
}

/// Authenticated RPC dispatcher fronting [`TuulikService`].
pub struct IpcDispatcher {
    service: Arc<TuulikService>,
    expected_token: Zeroizing<String>,
}

impl std::fmt::Debug for IpcDispatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IpcDispatcher")
            .field("expected_token", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl IpcDispatcher {
    pub fn new(
        service: Arc<TuulikService>,
        expected_token: impl Into<String>,
    ) -> Self {
        Self {
            service,
            expected_token: Zeroizing::new(expected_token.into()),
        }
    }

    /// Validate a client handshake frame using constant-time byte comparison.
    ///
    /// Fails closed whenever the server's configured `expected_token` is empty.
    pub fn authenticate(&self, hello: &IpcAuthHello) -> Result<(), IpcError> {
        if self.expected_token.is_empty()
            || hello.protocol_version != IPC_PROTOCOL_VERSION
        {
            return Err(IpcError::Unauthorized);
        }
        if !constant_time_eq(
            hello.token.as_bytes(),
            self.expected_token.as_bytes(),
        ) {
            return Err(IpcError::Unauthorized);
        }
        Ok(())
    }

    /// Dispatch a single NDJSON request line to [`TuulikService`].
    pub fn dispatch_line(&self, line: &str) -> Result<IpcResponse, IpcError> {
        if line.len() > MAX_IPC_FRAME_BYTES {
            return Err(IpcError::FrameTooLarge);
        }
        let req: IpcRequest = serde_json::from_str(line)?;
        self.dispatch(&req)
    }

    /// Dispatch a parsed [`IpcRequest`] to [`TuulikService`].
    pub fn dispatch(&self, req: &IpcRequest) -> Result<IpcResponse, IpcError> {
        let value = match req.method.as_str() {
            "get_daemon_status" | "system.status" => {
                serde_json::to_value(self.service.get_daemon_status()?)?
            }
            "list_accounts" | "account.list" => {
                serde_json::to_value(self.service.list_accounts()?)?
            }
            "list_categories" | "triage.list_categories" => {
                serde_json::to_value(self.service.list_categories()?)?
            }
            "list_pending_approvals" | "approval.list_pending" => {
                serde_json::to_value(self.service.list_pending_approvals()?)?
            }
            "get_ai_routing_status" | "ai.routing_status" => {
                serde_json::to_value(self.service.get_ai_routing_status()?)?
            }
            other => return Err(IpcError::UnknownMethod(other.to_owned())),
        };

        Ok(IpcResponse {
            req_id: req.req_id,
            ok: true,
            result: Some(value),
            error: None,
        })
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0_u8;
    for (lhs, rhs) in a.iter().zip(b.iter()) {
        diff |= lhs ^ rhs;
    }
    diff == 0
}
