//! Multi-account isolated `IMAP IDLE` supervisor for `tuulik-daemon`.
//!
//! Responsibilities (aligned with `JSO-380` & `docs/ARCHITECTURE.md` §5.2):
//! - Runs one independent async worker task per configured email account so a
//!   slow or broken server never blocks other accounts or Local IPC.
//! - Drives every account through [`IdleStateMachine`] with jittered
//!   exponential backoff, provider-tuned RFC 2177 heartbeats, QQ `<= 2`
//!   concurrency limiting, and single-flight `OAuth2` token refresh.
//! - Routes manual sync requests (`IPC` / tray) exclusively through each
//!   account's active worker (reusing its existing `IDLE` session/permit so
//!   even `max_concurrency == 1` never deadlocks, and `DaemonEvent::MailArrived`
//!   + `mail_events` are always emitted).
//! - Listens to injectable network-change, OS sleep/wake (plus cross-platform
//!   [`WallClockJumpDetector`]), manual-sync, re-authorization, and graceful-
//!   shutdown signals.
//! - Immediately trips the `AuthExpired` circuit breaker on terminal auth
//!   failure, persisting `SyncStatus::AuthExpired` and stopping retries until
//!   re-authorized.

mod worker;

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex as StdMutex, RwLock as StdRwLock};
use std::time::Duration;

use tokio::sync::{broadcast, oneshot};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tuulik_core::{
    AccountSyncErrorDto, AccountSyncRecord, CoreError, SyncStatus,
    TriggerSyncResponseDto, TuulikService,
};
use tuulik_mail::{DEFAULT_IMAP_IO_TIMEOUT, NewMailEvent};

use self::worker::{
    AccountSyncReport, PendingManualSyncs, WorkerContext, run_account_worker,
    run_wall_clock_watcher,
};
use crate::idle_fsm::{
    BackoffPolicy, DEFAULT_WAKE_JUMP_THRESHOLD, IdleFsmState,
};
use crate::sync_runner::LiveImapSyncExecutor;

/// Default bounded capacity of the daemon event broadcast channel.
pub const DEFAULT_EVENT_BUS_CAPACITY: usize = 256;

/// Default interval for checking monotonic vs wall-clock skew (`2s`), ensuring
/// OS sleep/wake recovery triggers well within the `<= 10s` SLA.
pub const DEFAULT_WAKE_CHECK_INTERVAL: Duration = Duration::from_secs(2);

/// Default polling interval when an IMAP server does not support RFC 2177
/// `IDLE` (`1 min`).
pub const DEFAULT_POLL_FALLBACK_INTERVAL: Duration = Duration::from_mins(1);

/// Default bounded wait timeout for synchronous IPC/tray manual sync requests
/// routed through the active [`SyncSupervisor`].
pub const DEFAULT_MANUAL_SYNC_TIMEOUT: Duration = Duration::from_secs(25);

/// Pluggable network reachability probe (injectable for deterministic tests).
pub trait NetworkProbe: Send + Sync + fmt::Debug {
    fn is_reachable(&self) -> bool;
}

/// Default reachability probe assuming the OS network stack is reachable until
/// an explicit `NetworkDown` event or socket error occurs.
#[derive(Clone, Copy, Debug, Default)]
pub struct AlwaysReachableProbe;

impl NetworkProbe for AlwaysReachableProbe {
    fn is_reachable(&self) -> bool {
        true
    }
}

/// Control signals broadcast to supervised account workers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SupervisorSignal {
    NetworkDown,
    NetworkUp,
    SystemSleep,
    SystemWake,
    ManualSync { account_id: Option<String> },
    AccountReauthorized { account_id: String },
    Shutdown,
}

/// Structured daemon runtime event published on [`DaemonEventBus`] for IPC,
/// tray updates, and Phase 3 notification engine subscriptions.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "event", rename_all = "camelCase")]
pub enum DaemonEvent {
    MailArrived(NewMailEvent),
    #[serde(rename_all = "camelCase")]
    AccountStateChanged {
        account_id: String,
        email: String,
        state: IdleFsmState,
        sync_status: SyncStatus,
        last_sync_at: Option<String>,
        last_error: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    AuthExpired {
        account_id: String,
        email: String,
        reason: String,
    },
    #[serde(rename_all = "camelCase")]
    ResyncRequired {
        lagged: u64,
    },
    #[serde(rename_all = "camelCase")]
    QuickReplyResult {
        reply_id: String,
        message_id: String,
        account_id: String,
        recipient_email: String,
        status: String,
        error_message: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    NotificationToast {
        kind: String,
        title: String,
        description: String,
    },
}

/// Live per-account status snapshot maintained lock-free across `.await` points.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountRuntimeStatus {
    pub account_id: String,
    pub email: String,
    pub provider_id: String,
    pub state: IdleFsmState,
    pub sync_status: SyncStatus,
    pub last_sync_at: Option<String>,
    pub last_error: Option<String>,
    pub consecutive_failures: u32,
}

/// Aggregated multi-account snapshot consumed by [`crate::tray`] and IPC.
#[derive(
    Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct SupervisorSnapshot {
    pub total_accounts: u32,
    pub idling_accounts: u32,
    pub syncing_accounts: u32,
    pub reconnecting_accounts: u32,
    pub suspended_accounts: u32,
    pub auth_expired_accounts: u32,
    pub last_sync_at: Option<String>,
    pub accounts: Vec<AccountRuntimeStatus>,
}

/// Tunable configuration for [`SyncSupervisor`].
#[derive(Clone, Debug)]
pub struct SupervisorConfig {
    pub folder: String,
    pub backoff: BackoffPolicy,
    pub poll_fallback_interval: Duration,
    /// Optional heartbeat override for deterministic tests (`None` uses the
    /// per-provider RFC 2177 policy from [`IdleEngineConfig::from_profile`]).
    pub heartbeat_override: Option<Duration>,
    pub wake_check_interval: Duration,
    pub wake_jump_threshold: Duration,
    pub io_timeout: Duration,
    pub event_bus_capacity: usize,
}

impl Default for SupervisorConfig {
    fn default() -> Self {
        Self {
            folder: "INBOX".to_owned(),
            backoff: BackoffPolicy::default(),
            poll_fallback_interval: DEFAULT_POLL_FALLBACK_INTERVAL,
            heartbeat_override: None,
            wake_check_interval: DEFAULT_WAKE_CHECK_INTERVAL,
            wake_jump_threshold: DEFAULT_WAKE_JUMP_THRESHOLD,
            io_timeout: DEFAULT_IMAP_IO_TIMEOUT,
            event_bus_capacity: DEFAULT_EVENT_BUS_CAPACITY,
        }
    }
}

/// Shared bounded event bus for daemon runtime events.
#[derive(Clone)]
pub struct DaemonEventBus {
    tx: broadcast::Sender<DaemonEvent>,
}

impl fmt::Debug for DaemonEventBus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DaemonEventBus")
            .field("receiver_count", &self.tx.receiver_count())
            .finish()
    }
}

impl DaemonEventBus {
    pub fn new(capacity: usize) -> Self {
        let (tx, _rx) = broadcast::channel(capacity.max(16));
        Self { tx }
    }

    pub fn publish(&self, event: DaemonEvent) {
        let _ = self.tx.send(event);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<DaemonEvent> {
        self.tx.subscribe()
    }
}

/// Cloneable control handle for an active [`SyncSupervisor`].
#[derive(Clone)]
pub struct SyncSupervisorHandle {
    service: Arc<TuulikService>,
    executor: Arc<LiveImapSyncExecutor>,
    config: SupervisorConfig,
    network_probe: Arc<dyn NetworkProbe>,
    signal_tx: broadcast::Sender<SupervisorSignal>,
    event_bus: DaemonEventBus,
    statuses: Arc<StdRwLock<HashMap<String, AccountRuntimeStatus>>>,
    workers: Arc<StdRwLock<HashMap<String, JoinHandle<()>>>>,
    pending_manual_syncs: PendingManualSyncs,
    jitter_counter: Arc<AtomicU64>,
    runtime_handle: tokio::runtime::Handle,
}

impl fmt::Debug for SyncSupervisorHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SyncSupervisorHandle")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

impl SyncSupervisorHandle {
    /// Subscribe to real-time [`DaemonEvent`]s (new mail arrivals, state
    /// changes, auth expiration).
    pub fn subscribe_events(&self) -> broadcast::Receiver<DaemonEvent> {
        self.event_bus.subscribe()
    }

    /// Return the underlying [`DaemonEventBus`].
    pub const fn event_bus(&self) -> &DaemonEventBus {
        &self.event_bus
    }

    /// Emit a control signal (`NetworkDown`, `NetworkUp`, `SystemSleep`,
    /// `SystemWake`, `ManualSync`, `AccountReauthorized`, `Shutdown`).
    pub fn send_signal(&self, signal: SupervisorSignal) {
        let _ = self.signal_tx.send(signal);
    }

    /// Fire-and-forget immediate incremental sync across all supervised
    /// accounts.
    pub fn trigger_sync_all(&self) {
        self.send_signal(SupervisorSignal::ManualSync { account_id: None });
    }

    /// Fire-and-forget immediate incremental sync for a specific account.
    pub fn trigger_sync_account(&self, account_id: impl Into<String>) {
        self.send_signal(SupervisorSignal::ManualSync {
            account_id: Some(account_id.into()),
        });
    }

    /// Request a coordinated manual sync through the active account workers
    /// (single-path, reusing each worker's existing IMAP session/permit so
    /// `max_concurrency == 1` never deadlocks and `MailArrived` events +
    /// `mail_events` are emitted consistently), awaiting completion up to
    /// `timeout`.
    pub async fn request_sync(
        &self,
        account_id: Option<&str>,
        timeout: Duration,
    ) -> Result<TriggerSyncResponseDto, CoreError> {
        let service = self.service.clone();
        let target_owned = account_id.map(str::to_owned);
        let accounts = tokio::task::spawn_blocking(move || {
            service.list_account_sync_records(target_owned.as_deref())
        })
        .await
        .map_err(|err| {
            CoreError::Adapter(format!("failed to list accounts: {err}"))
        })??;

        if let Some(requested_id) = account_id
            && accounts.is_empty()
        {
            return Ok(TriggerSyncResponseDto {
                synced_accounts: 0,
                fetched_messages: 0,
                errors: vec![AccountSyncErrorDto {
                    account_id: requested_id.to_owned(),
                    message: format!("account `{requested_id}` not found"),
                }],
                accepted_accounts: Vec::new(),
                in_progress_accounts: Vec::new(),
            });
        }

        if accounts.is_empty() {
            return Ok(TriggerSyncResponseDto {
                synced_accounts: 0,
                fetched_messages: 0,
                errors: Vec::new(),
                accepted_accounts: Vec::new(),
                in_progress_accounts: Vec::new(),
            });
        }

        let mut synced_accounts = 0_u32;
        let mut fetched_messages = 0_u32;
        let mut errors = Vec::new();
        let mut waiters: Vec<(String, oneshot::Receiver<AccountSyncReport>)> =
            Vec::new();

        for acc in accounts {
            self.ensure_account_worker(acc.clone());

            // Never trigger an IMAP retry against an account whose circuit
            // breaker is currently tripped in `AuthExpired`.
            let is_auth_expired = self
                .statuses
                .read()
                .ok()
                .and_then(|map| map.get(&acc.id).map(|s| s.state))
                .map_or(acc.sync_status == SyncStatus::AuthExpired, |state| {
                    state == IdleFsmState::AuthExpired
                });
            if is_auth_expired {
                errors.push(AccountSyncErrorDto {
                    account_id: acc.id,
                    message:
                        "authentication expired; please re-authorize account"
                            .to_owned(),
                });
                continue;
            }

            let (tx, rx) = oneshot::channel();
            if let Ok(mut pending) = self.pending_manual_syncs.lock() {
                pending.entry(acc.id.clone()).or_default().push(tx);
            }
            waiters.push((acc.id, rx));
        }

        if !waiters.is_empty() {
            self.send_signal(SupervisorSignal::ManualSync {
                account_id: account_id.map(str::to_owned),
            });
        }

        let deadline = Instant::now() + timeout;
        for (acc_id, rx) in waiters {
            let remaining = deadline.saturating_duration_since(Instant::now());
            match tokio::time::timeout(remaining, rx).await {
                Ok(Ok(report)) => {
                    if let Some(err_msg) = report.error {
                        errors.push(AccountSyncErrorDto {
                            account_id: acc_id,
                            message: err_msg,
                        });
                    } else {
                        synced_accounts = synced_accounts.saturating_add(1);
                        fetched_messages = fetched_messages
                            .saturating_add(report.fetched_messages);
                    }
                }
                Ok(Err(_)) => {
                    errors.push(AccountSyncErrorDto {
                        account_id: acc_id,
                        message:
                            "sync worker stopped before completing manual sync"
                                .to_owned(),
                    });
                }
                Err(_) => {
                    errors.push(AccountSyncErrorDto {
                        account_id: acc_id,
                        message: "manual sync timed out".to_owned(),
                    });
                }
            }
        }

        // Prune any closed senders left behind after timeout.
        if let Ok(mut pending) = self.pending_manual_syncs.lock() {
            pending.retain(|_, list| {
                list.retain(|tx| !tx.is_closed());
                !list.is_empty()
            });
        }

        Ok(TriggerSyncResponseDto {
            synced_accounts,
            fetched_messages,
            errors,
            accepted_accounts: Vec::new(),
            in_progress_accounts: Vec::new(),
        })
    }

    /// Blocking bridge for [`Self::request_sync`], safe to call from OS IPC
    /// handler threads and synchronous tray dispatchers.
    pub fn request_sync_blocking(
        &self,
        account_id: Option<&str>,
        timeout: Duration,
    ) -> Result<TriggerSyncResponseDto, CoreError> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let sup = self.clone();
        let target = account_id.map(str::to_owned);
        self.runtime_handle.spawn(async move {
            let res = sup.request_sync(target.as_deref(), timeout).await;
            let _ = tx.send(res);
        });
        rx.recv_timeout(timeout.saturating_add(Duration::from_secs(2)))
            .unwrap_or_else(|_| {
                Err(CoreError::Adapter(
                    "supervised manual sync timed out".to_owned(),
                ))
            })
    }

    /// Notify that the user updated credentials / re-authorized `account_id`:
    /// unconditionally clears any `AuthExpired` cache entry in
    /// [`tuulik_mail::SingleFlightTokenRefresher`] and signals the account
    /// worker to reset its circuit breaker and reconnect.
    pub fn notify_reauthorized(&self, account_id: impl Into<String>) {
        let account_id = account_id.into();
        if let Some(refresher) = self.executor.token_refresher().cloned() {
            let clear_id = account_id.clone();
            self.runtime_handle.spawn(async move {
                refresher.clear_expired(&clear_id).await;
            });
        }
        self.send_signal(SupervisorSignal::AccountReauthorized { account_id });
    }

    /// Ensure an isolated worker task is running for `account`.
    ///
    /// Acquires `self.workers.write()` once so concurrent `create_account` /
    /// `request_sync` callers can never spawn duplicate worker tasks for the
    /// same account.
    pub fn ensure_account_worker(&self, account: AccountSyncRecord) {
        let account_id = account.id.clone();
        let Ok(mut workers_guard) = self.workers.write() else {
            return;
        };
        if workers_guard
            .get(&account_id)
            .is_some_and(|handle| !handle.is_finished())
        {
            return;
        }

        let initial_state = if account.sync_status == SyncStatus::AuthExpired {
            IdleFsmState::AuthExpired
        } else {
            IdleFsmState::Disconnected
        };
        if let Ok(mut map) = self.statuses.write() {
            map.entry(account_id.clone()).or_insert_with(|| {
                AccountRuntimeStatus {
                    account_id: account.id.clone(),
                    email: account.email.clone(),
                    provider_id: account.provider_id.clone(),
                    state: initial_state,
                    sync_status: account.sync_status,
                    last_sync_at: account.last_sync_at.clone(),
                    last_error: None,
                    consecutive_failures: 0,
                }
            });
        }

        let ctx = WorkerContext {
            service: self.service.clone(),
            executor: self.executor.clone(),
            config: self.config.clone(),
            network_probe: self.network_probe.clone(),
            signal_rx: self.signal_tx.subscribe(),
            event_bus: self.event_bus.clone(),
            statuses: self.statuses.clone(),
            pending_manual_syncs: self.pending_manual_syncs.clone(),
            jitter_counter: self.jitter_counter.clone(),
        };

        let handle =
            self.runtime_handle.spawn(run_account_worker(account, ctx));
        workers_guard.insert(account_id, handle);
    }

    /// Stop and remove any background worker, cached status, and pending manual
    /// sync entries for a deleted `account_id`.
    pub fn remove_account_worker(&self, account_id: &str) {
        if let Ok(mut workers_guard) = self.workers.write()
            && let Some(handle) = workers_guard.remove(account_id)
        {
            handle.abort();
        }
        if let Ok(mut map) = self.statuses.write() {
            map.remove(account_id);
        }
        if let Ok(mut pending) = self.pending_manual_syncs.lock() {
            pending.remove(account_id);
        }
    }

    /// Capture an instantaneous snapshot of all supervised accounts without
    /// blocking any IMAP I/O.
    pub fn snapshot(&self) -> SupervisorSnapshot {
        let mut accounts: Vec<AccountRuntimeStatus> = self
            .statuses
            .read()
            .map(|guard| guard.values().cloned().collect())
            .unwrap_or_default();
        accounts.sort_by(|a, b| a.email.cmp(&b.email));

        let mut snap = SupervisorSnapshot {
            total_accounts: accounts.len() as u32,
            ..SupervisorSnapshot::default()
        };
        for acc in &accounts {
            match acc.state {
                IdleFsmState::Idling | IdleFsmState::HeartbeatRenew => {
                    snap.idling_accounts =
                        snap.idling_accounts.saturating_add(1);
                }
                IdleFsmState::IncrementalSync => {
                    snap.syncing_accounts =
                        snap.syncing_accounts.saturating_add(1);
                }
                IdleFsmState::Connecting
                | IdleFsmState::Authenticating
                | IdleFsmState::BackoffWait => {
                    snap.reconnecting_accounts =
                        snap.reconnecting_accounts.saturating_add(1);
                }
                IdleFsmState::Suspended | IdleFsmState::Disconnected => {
                    snap.suspended_accounts =
                        snap.suspended_accounts.saturating_add(1);
                }
                IdleFsmState::AuthExpired => {
                    snap.auth_expired_accounts =
                        snap.auth_expired_accounts.saturating_add(1);
                }
                IdleFsmState::Stopped => {}
            }
            if let Some(ts) = &acc.last_sync_at
                && snap
                    .last_sync_at
                    .as_deref()
                    .is_none_or(|cur| ts.as_str() > cur)
            {
                snap.last_sync_at = Some(ts.clone());
            }
        }
        snap.accounts = accounts;
        snap
    }

    /// Request graceful shutdown for every supervised account worker.
    pub fn shutdown(&self) {
        self.send_signal(SupervisorSignal::Shutdown);
    }
}

/// Multi-account `IMAP IDLE` supervisor owning the wake detector and worker
/// tasks.
pub struct SyncSupervisor {
    handle: SyncSupervisorHandle,
    wake_watcher: Option<JoinHandle<()>>,
}

impl fmt::Debug for SyncSupervisor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SyncSupervisor")
            .field("handle", &self.handle)
            .finish_non_exhaustive()
    }
}

impl SyncSupervisor {
    /// Start supervising all accounts currently persisted in `service` on the
    /// active Tokio runtime.
    pub fn start(
        service: Arc<TuulikService>,
        executor: Arc<LiveImapSyncExecutor>,
        config: SupervisorConfig,
        network_probe: Arc<dyn NetworkProbe>,
    ) -> Self {
        let runtime_handle = tokio::runtime::Handle::current();
        let (signal_tx, _) = broadcast::channel(64);
        let event_bus = DaemonEventBus::new(config.event_bus_capacity);
        let statuses = Arc::new(StdRwLock::new(HashMap::new()));
        let workers = Arc::new(StdRwLock::new(HashMap::new()));
        let pending_manual_syncs = Arc::new(StdMutex::new(HashMap::new()));
        let jitter_counter = Arc::new(AtomicU64::new(1));

        let wake_check_interval = config.wake_check_interval;
        let wake_jump_threshold = config.wake_jump_threshold;
        let initial_accounts =
            service.list_account_sync_records(None).unwrap_or_default();

        let handle = SyncSupervisorHandle {
            service,
            executor,
            config,
            network_probe,
            signal_tx: signal_tx.clone(),
            event_bus,
            statuses,
            workers,
            pending_manual_syncs,
            jitter_counter,
            runtime_handle: runtime_handle.clone(),
        };

        for acc in initial_accounts {
            handle.ensure_account_worker(acc);
        }

        let wake_watcher = Some(runtime_handle.spawn(run_wall_clock_watcher(
            wake_check_interval,
            wake_jump_threshold,
            signal_tx,
        )));

        Self {
            handle,
            wake_watcher,
        }
    }

    pub const fn handle(&self) -> &SyncSupervisorHandle {
        &self.handle
    }

    /// Gracefully shut down all account workers and await completion within
    /// `timeout`, aborting any stalled worker tasks if `timeout` elapses so
    /// zero orphan tasks remain.
    pub async fn shutdown_and_wait(mut self, timeout: Duration) {
        self.handle.shutdown();
        if let Some(watcher) = self.wake_watcher.take() {
            watcher.abort();
            let _ = watcher.await;
        }
        let mut remaining: VecDeque<JoinHandle<()>> = self
            .handle
            .workers
            .write()
            .map(|mut map| {
                let mut entries: Vec<(String, JoinHandle<()>)> =
                    map.drain().collect();
                entries.sort_by(|a, b| a.0.cmp(&b.0));
                entries.into_iter().map(|(_, h)| h).collect()
            })
            .unwrap_or_default();

        let timed_out = tokio::time::timeout(timeout, async {
            while let Some(h) = remaining.front_mut() {
                let _ = h.await;
                remaining.pop_front();
            }
        })
        .await
        .is_err();

        if timed_out {
            for h in &remaining {
                h.abort();
            }
            for h in remaining {
                let _ = h.await;
            }
        }
    }
}
