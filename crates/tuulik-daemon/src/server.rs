//! Live single-instance Local IPC server for `tuulik-daemon`.
//!
//! Coordinates:
//! 1. OS-level `daemon.lock` single-instance exclusivity,
//! 2. `SQLite` WAL database initialization + `LazyCredentialStore`,
//! 3. `0600` 32-byte random `ipc.token` atomic creation,
//! 4. Cross-platform Local IPC listener (`0700` dir + `0600` Unix socket, or
//!    Windows Named Pipe via `interprocess`),
//! 5. Per-connection authenticated bounded NDJSON request loop.

use std::fmt;
use std::fs;
use std::io::{BufReader, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use interprocess::local_socket::traits::{Listener as _, Stream as _};
use interprocess::local_socket::{
    Listener, ListenerNonblockingMode, ListenerOptions,
    Stream as LocalSocketStream,
};
use tuulik_core::{
    BatchedApprovalPolicy, CREDENTIALS_FILE_NAME, KeyStore,
    LazyCredentialStore, ServiceRuntimeInfo, Storage, TuulikService,
};

use crate::ipc::{
    IPC_PROTOCOL_VERSION, IPC_TOKEN_FILE_NAME, IpcAuthAck, IpcAuthHello,
    IpcDispatcher, IpcEndpoint, IpcError, IpcRequest, IpcResponse,
    MAX_IPC_FRAME_BYTES, generate_and_write_ipc_token, read_bounded_line,
    write_bounded_line,
};
use crate::lock::{InstanceLock, ensure_private_dir};
use crate::platform::keystore::{DesktopKeyStore, ROOT_KEY_FILE_NAME};
use crate::platform::{DesktopEnv, DesktopPlatformFactory};
use crate::scheduler::{DaemonScheduler, DistillationScheduleConfig};

const ACCEPT_POLL_INTERVAL: Duration = Duration::from_millis(15);

/// Configuration for booting a live persistent [`DaemonServer`].
#[derive(Clone)]
pub struct DaemonConfig {
    pub env: DesktopEnv,
    pub data_dir: PathBuf,
    pub daemon_executable: PathBuf,
    pub endpoint_override: Option<IpcEndpoint>,
    pub key_store_override: Option<Arc<dyn KeyStore>>,
}

impl fmt::Debug for DaemonConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DaemonConfig")
            .field("env", &self.env)
            .field("data_dir", &self.data_dir)
            .field("daemon_executable", &self.daemon_executable)
            .field("endpoint_override", &self.endpoint_override)
            .finish_non_exhaustive()
    }
}

impl DaemonConfig {
    /// Construct a default daemon config for `data_dir` using the current host
    /// desktop environment.
    pub fn for_data_dir(data_dir: PathBuf) -> Self {
        let env = DesktopEnv::current();
        let daemon_executable = std::env::current_exe()
            .unwrap_or_else(|_| PathBuf::from("tuulik-daemon"));
        Self {
            env,
            data_dir,
            daemon_executable,
            endpoint_override: None,
            key_store_override: None,
        }
    }

    /// Resolve the effective [`IpcEndpoint`] for this configuration.
    pub fn resolved_endpoint(&self) -> IpcEndpoint {
        self.endpoint_override.clone().unwrap_or_else(|| {
            IpcEndpoint::resolve_for_data_dir(
                self.env.os,
                &self.data_dir,
                self.env.username.as_deref(),
            )
        })
    }
}

/// Running headless daemon server handle.
///
/// Dropping this handle gracefully shuts down the accept loop, cleans up the
/// Unix socket file, and releases `daemon.lock`.
pub struct DaemonServerHandle {
    data_dir: PathBuf,
    endpoint: IpcEndpoint,
    service: Arc<TuulikService>,
    scheduler: DaemonScheduler,
    shutdown_flag: Arc<AtomicBool>,
    accept_thread: Option<JoinHandle<()>>,
    _lock: InstanceLock,
}

impl fmt::Debug for DaemonServerHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DaemonServerHandle")
            .field("data_dir", &self.data_dir)
            .field("endpoint", &self.endpoint)
            .finish_non_exhaustive()
    }
}

impl DaemonServerHandle {
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub const fn endpoint(&self) -> &IpcEndpoint {
        &self.endpoint
    }

    pub fn token_path(&self) -> PathBuf {
        self.data_dir.join(IPC_TOKEN_FILE_NAME)
    }

    pub const fn service(&self) -> &Arc<TuulikService> {
        &self.service
    }

    pub const fn scheduler(&self) -> &DaemonScheduler {
        &self.scheduler
    }

    pub fn is_shutdown_requested(&self) -> bool {
        self.shutdown_flag.load(Ordering::Acquire)
    }

    /// Block the current thread until shutdown is signaled (e.g. via
    /// `system.shutdown` IPC call).
    pub fn wait_until_shutdown(&self) {
        while !self.shutdown_flag.load(Ordering::Acquire) {
            thread::sleep(Duration::from_millis(25));
        }
    }

    /// Gracefully stop the accept loop and clean up the socket endpoint.
    pub fn shutdown(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.shutdown_flag.store(true, Ordering::Release);
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
        cleanup_unix_socket(&self.endpoint);
    }
}

impl Drop for DaemonServerHandle {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

/// Entrypoint for starting a live single-instance [`DaemonServerHandle`].
#[derive(Clone, Copy, Debug, Default)]
pub struct DaemonServer;

impl DaemonServer {
    /// Acquire `daemon.lock`, initialize `SQLite` WAL + `LazyCredentialStore`,
    /// write `0600` `ipc.token`, bind Local IPC listener, and spawn the accept
    /// loop.
    pub fn start(config: DaemonConfig) -> Result<DaemonServerHandle, IpcError> {
        // 1. Acquire single-instance exclusive lock first.
        let lock = InstanceLock::acquire(&config.data_dir)?;

        // 2. Open SQLite WAL storage and wire LazyCredentialStore.
        let db_path = config.data_dir.join("tuulik.db");
        let storage = Storage::open(&db_path)?;

        let mut adapters = DesktopPlatformFactory::build(
            &config.env,
            config.daemon_executable.clone(),
        );
        let key_store: Arc<dyn KeyStore> =
            config.key_store_override.clone().unwrap_or_else(|| {
                Arc::new(DesktopKeyStore::with_root_key_path(
                    config.env.clone(),
                    config.data_dir.join(ROOT_KEY_FILE_NAME),
                ))
            });
        adapters.key_store = key_store.clone();

        let aad_binding = format!(
            "tuulik:user:{}",
            config.env.username.as_deref().unwrap_or("local")
        );
        let credential_store = Arc::new(LazyCredentialStore::new(
            config.data_dir.join(CREDENTIALS_FILE_NAME),
            aad_binding,
            key_store,
        ));

        let approval_policy = BatchedApprovalPolicy::default();
        let scheduler = DaemonScheduler::new(
            DistillationScheduleConfig::default(),
            approval_policy.clone(),
        );
        let service = TuulikService::new(
            storage,
            adapters,
            approval_policy,
            ServiceRuntimeInfo {
                connected: true,
                daemon_version: env!("CARGO_PKG_VERSION").to_owned(),
                rss_bytes: 0,
                next_distillation_at: Some("03:00".to_owned()),
                decision_provider: "laya-sidecar".to_owned(),
                generative_provider: "direct-api".to_owned(),
            },
        )
        .with_credential_store(credential_store)
        .into_shared();

        // 3. Generate and atomically write 0600 32-byte random ipc.token.
        let token = generate_and_write_ipc_token(&config.data_dir)?;

        // 4. Bind Local IPC listener with 0700 dir + 0600 socket permissions.
        let endpoint = config.resolved_endpoint();
        prepare_endpoint_for_bind(&endpoint)?;
        let listener = bind_listener(&endpoint)?;

        let shutdown_flag = Arc::new(AtomicBool::new(false));
        let dispatcher = Arc::new(IpcDispatcher::with_shutdown_signal(
            service.clone(),
            token.as_str(),
            shutdown_flag.clone(),
        ));

        let accept_shutdown = shutdown_flag.clone();
        let accept_thread = thread::Builder::new()
            .name("tuulik-ipc-accept".to_owned())
            .spawn(move || {
                run_accept_loop(&listener, &dispatcher, &accept_shutdown);
            })?;

        tracing::info!(
            endpoint = ?endpoint,
            data_dir = %config.data_dir.display(),
            "tuulik-daemon local IPC server listening"
        );

        Ok(DaemonServerHandle {
            data_dir: config.data_dir,
            endpoint,
            service,
            scheduler,
            shutdown_flag,
            accept_thread: Some(accept_thread),
            _lock: lock,
        })
    }
}

fn prepare_endpoint_for_bind(endpoint: &IpcEndpoint) -> Result<(), IpcError> {
    if let IpcEndpoint::UnixSocket(sock_path) = endpoint {
        if let Some(parent) = sock_path.parent()
            && !parent.as_os_str().is_empty()
            && parent != Path::new("/tmp")
        {
            ensure_private_dir(parent)?;
        }
        // Safe to remove stale socket because we already hold `daemon.lock`.
        if sock_path.exists() {
            let _ = fs::remove_file(sock_path);
        }
    }
    Ok(())
}

fn bind_listener(endpoint: &IpcEndpoint) -> Result<Listener, IpcError> {
    let name = endpoint.to_socket_name()?;
    let listener = ListenerOptions::new()
        .name(name)
        .nonblocking(ListenerNonblockingMode::Accept)
        .create_sync()?;

    #[cfg(unix)]
    if let IpcEndpoint::UnixSocket(sock_path) = endpoint {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(sock_path, fs::Permissions::from_mode(0o600))?;
    }

    Ok(listener)
}

fn cleanup_unix_socket(endpoint: &IpcEndpoint) {
    if let IpcEndpoint::UnixSocket(sock_path) = endpoint {
        let _ = fs::remove_file(sock_path);
    }
}

fn run_accept_loop(
    listener: &Listener,
    dispatcher: &Arc<IpcDispatcher>,
    shutdown_flag: &Arc<AtomicBool>,
) {
    while !shutdown_flag.load(Ordering::Acquire) {
        match listener.accept() {
            Ok(stream) => {
                let conn_dispatcher = dispatcher.clone();
                let conn_shutdown = shutdown_flag.clone();
                let _ = thread::Builder::new()
                    .name("tuulik-ipc-conn".to_owned())
                    .spawn(move || {
                        handle_connection(
                            stream,
                            &conn_dispatcher,
                            &conn_shutdown,
                        );
                    });
            }
            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                thread::sleep(ACCEPT_POLL_INTERVAL);
            }
            Err(err) => {
                if !shutdown_flag.load(Ordering::Acquire) {
                    tracing::warn!(error = %err, "IPC accept error");
                    thread::sleep(ACCEPT_POLL_INTERVAL);
                }
            }
        }
    }
}

fn handle_connection(
    stream: LocalSocketStream,
    dispatcher: &IpcDispatcher,
    shutdown_flag: &AtomicBool,
) {
    // On BSD/macOS accepted sockets can inherit O_NONBLOCK from a non-blocking
    // listener; explicitly switch the accepted stream to blocking mode.
    if let Err(err) = stream.set_nonblocking(false) {
        tracing::warn!(error = %err, "failed to switch IPC stream to blocking");
        return;
    }
    let mut reader = BufReader::new(stream);

    // First frame MUST be a bounded `IpcAuthHello`.
    let hello_line = match read_bounded_line(&mut reader, MAX_IPC_FRAME_BYTES) {
        Ok(Some(line)) => line,
        Err(IpcError::FrameTooLarge) => {
            let _ = write_bounded_line(
                reader.get_mut(),
                &IpcAuthAck {
                    ok: false,
                    protocol_version: IPC_PROTOCOL_VERSION,
                    error: Some(IpcError::FrameTooLarge.to_string()),
                },
            );
            return;
        }
        Ok(None) | Err(_) => return,
    };

    let Ok(hello) = serde_json::from_str::<IpcAuthHello>(&hello_line) else {
        let _ = write_bounded_line(
            reader.get_mut(),
            &IpcAuthAck {
                ok: false,
                protocol_version: IPC_PROTOCOL_VERSION,
                error: Some("authentication handshake required".to_owned()),
            },
        );
        return;
    };

    if dispatcher.authenticate(&hello).is_err() {
        tracing::warn!(
            client_kind = %hello.client_kind,
            protocol_version = hello.protocol_version,
            "rejected unauthorized IPC client"
        );
        let _ = write_bounded_line(
            reader.get_mut(),
            &IpcAuthAck {
                ok: false,
                protocol_version: IPC_PROTOCOL_VERSION,
                error: Some("unauthorized".to_owned()),
            },
        );
        return;
    }

    if write_bounded_line(
        reader.get_mut(),
        &IpcAuthAck {
            ok: true,
            protocol_version: IPC_PROTOCOL_VERSION,
            error: None,
        },
    )
    .is_err()
    {
        return;
    }

    tracing::debug!(
        client_kind = %hello.client_kind,
        "authenticated IPC client connection"
    );

    // Authenticated request loop.
    while !shutdown_flag.load(Ordering::Acquire) {
        let line = match read_bounded_line(&mut reader, MAX_IPC_FRAME_BYTES) {
            Ok(Some(line)) => line,
            Err(IpcError::FrameTooLarge) => {
                tracing::warn!(
                    "rejected oversized IPC request frame (> 1 MiB)"
                );
                let _ = write_bounded_line(
                    reader.get_mut(),
                    &IpcResponse {
                        req_id: 0,
                        ok: false,
                        result: None,
                        error: Some(IpcError::FrameTooLarge.to_string()),
                    },
                );
                break;
            }
            Ok(None) | Err(_) => break,
        };

        let req: IpcRequest = match serde_json::from_str(&line) {
            Ok(req) => req,
            Err(err) => {
                let _ = write_bounded_line(
                    reader.get_mut(),
                    &IpcResponse {
                        req_id: 0,
                        ok: false,
                        result: None,
                        error: Some(format!("malformed request: {err}")),
                    },
                );
                break;
            }
        };

        tracing::debug!(
            req_id = req.req_id,
            method = %req.method,
            "dispatching authenticated IPC request"
        );

        let response = match dispatcher.dispatch(&req) {
            Ok(resp) => resp,
            Err(err) => IpcResponse {
                req_id: req.req_id,
                ok: false,
                result: None,
                error: Some(err.to_string()),
            },
        };

        if write_bounded_line(reader.get_mut(), &response).is_err() {
            break;
        }
    }
}
