//! Multi-account isolated `IMAP IDLE` supervisor for `tuulik-daemon`.
//!
//! Responsibilities (aligned with `JSO-380` & `docs/ARCHITECTURE.md` §5.2):
//! - Runs one independent async worker task per configured email account so a
//!   slow or broken server never blocks other accounts or Local IPC.
//! - Drives every account through [`IdleStateMachine`] with jittered
//!   exponential backoff, provider-tuned RFC 2177 heartbeats, QQ `<= 2`
//!   concurrency limiting, and single-flight `OAuth2` token refresh.
//! - Listens to injectable network-change, OS sleep/wake (plus cross-platform
//!   [`WallClockJumpDetector`]), manual-sync, and graceful-shutdown signals.
//! - Immediately trips the `AuthExpired` circuit breaker on terminal auth
//!   failure, persisting `SyncStatus::AuthExpired` and stopping retries.
//! - Broadcasts structured [`DaemonEvent`]s (including [`NewMailEvent`]) on a
//!   bounded `tokio::sync::broadcast` bus and persists arrival events into
//!   `SQLite`'s `mail_events` table for Phase 3 notification engine subscribers.

use std::collections::HashMap;
use std::fmt;
use std::pin::pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock as StdRwLock};
use std::time::{Duration, Instant, SystemTime};

use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;
use tuulik_core::{
    AccountSyncRecord, MailEventRecord, SyncStatus, TuulikService,
};
use tuulik_mail::{
    DEFAULT_IMAP_IO_TIMEOUT, IdleEngineConfig, IdleInterrupt, IdleWaitOutcome,
    ImapSession, MailError, NewMailEvent, SyncCheckpoint,
    parse_cn_tolerant_message,
};
use uuid::Uuid;

use crate::idle_fsm::{
    BackoffPolicy, DEFAULT_WAKE_JUMP_THRESHOLD, IdleFsmAction, IdleFsmEvent,
    IdleFsmState, IdleStateMachine, WallClockJumpDetector,
};
use crate::sync_runner::{
    LiveImapSyncExecutor, format_unix_rfc3339, persist_sync_batch,
    resolve_provider_profile, unix_now_secs,
};

/// Default bounded capacity of the daemon event broadcast channel.
pub const DEFAULT_EVENT_BUS_CAPACITY: usize = 256;

/// Default interval for checking monotonic vs wall-clock skew (`2s`), ensuring
/// OS sleep/wake recovery triggers well within the `<= 10s` SLA.
pub const DEFAULT_WAKE_CHECK_INTERVAL: Duration = Duration::from_secs(2);

/// Default polling interval when an IMAP server does not support RFC 2177
/// `IDLE` (`1 min`).
pub const DEFAULT_POLL_FALLBACK_INTERVAL: Duration = Duration::from_mins(1);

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
    AccountStateChanged {
        account_id: String,
        email: String,
        state: IdleFsmState,
        sync_status: SyncStatus,
        last_sync_at: Option<String>,
        last_error: Option<String>,
    },
    AuthExpired {
        account_id: String,
        email: String,
        reason: String,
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

    /// Trigger an immediate incremental sync across all supervised accounts
    /// (used by tray "立即同步全部账号" and IPC `trigger_account_sync`).
    pub fn trigger_sync_all(&self) {
        self.send_signal(SupervisorSignal::ManualSync { account_id: None });
    }

    /// Trigger an immediate incremental sync for a specific account.
    pub fn trigger_sync_account(&self, account_id: impl Into<String>) {
        self.send_signal(SupervisorSignal::ManualSync {
            account_id: Some(account_id.into()),
        });
    }

    /// Notify that the user re-authorized an `AuthExpired` account so its
    /// circuit breaker resets and reconnection resumes.
    pub fn notify_reauthorized(&self, account_id: impl Into<String>) {
        self.send_signal(SupervisorSignal::AccountReauthorized {
            account_id: account_id.into(),
        });
    }

    /// Ensure an isolated worker task is running for `account`.
    pub fn ensure_account_worker(&self, account: AccountSyncRecord) {
        let account_id = account.id.clone();
        if let Ok(guard) = self.workers.read()
            && guard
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
            jitter_counter: self.jitter_counter.clone(),
        };

        let handle =
            self.runtime_handle.spawn(run_account_worker(account, ctx));

        if let Ok(mut guard) = self.workers.write() {
            guard.insert(account_id, handle);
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
    /// `timeout`.
    pub async fn shutdown_and_wait(mut self, timeout: Duration) {
        self.handle.shutdown();
        if let Some(watcher) = self.wake_watcher.take() {
            watcher.abort();
            let _ = watcher.await;
        }
        let handles: Vec<JoinHandle<()>> = self
            .handle
            .workers
            .write()
            .map(|mut map| map.drain().map(|(_, h)| h).collect())
            .unwrap_or_default();
        let _ = tokio::time::timeout(timeout, async {
            for h in handles {
                let _ = h.await;
            }
        })
        .await;
    }
}

struct WorkerContext {
    service: Arc<TuulikService>,
    executor: Arc<LiveImapSyncExecutor>,
    config: SupervisorConfig,
    network_probe: Arc<dyn NetworkProbe>,
    signal_rx: broadcast::Receiver<SupervisorSignal>,
    event_bus: DaemonEventBus,
    statuses: Arc<StdRwLock<HashMap<String, AccountRuntimeStatus>>>,
    jitter_counter: Arc<AtomicU64>,
}

impl WorkerContext {
    fn next_jitter_seed(&self, account_id: &str) -> u64 {
        let seq = self.jitter_counter.fetch_add(1, Ordering::Relaxed);
        let mut h: u64 =
            0xcbf2_9ce4_8422_2325 ^ seq.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        for b in account_id.as_bytes() {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        h
    }

    fn update_status(
        &self,
        account: &AccountSyncRecord,
        state: IdleFsmState,
        sync_status: SyncStatus,
        last_sync_at: Option<String>,
        last_error: Option<String>,
        consecutive_failures: u32,
    ) {
        let updated_sync_ts = if let Ok(mut map) = self.statuses.write() {
            let entry = map.entry(account.id.clone()).or_insert_with(|| {
                AccountRuntimeStatus {
                    account_id: account.id.clone(),
                    email: account.email.clone(),
                    provider_id: account.provider_id.clone(),
                    state,
                    sync_status,
                    last_sync_at: account.last_sync_at.clone(),
                    last_error: None,
                    consecutive_failures: 0,
                }
            });
            entry.state = state;
            entry.sync_status = sync_status;
            if let Some(ts) = last_sync_at {
                entry.last_sync_at = Some(ts);
            }
            entry.last_error.clone_from(&last_error);
            entry.consecutive_failures = consecutive_failures;
            entry.last_sync_at.clone()
        } else {
            last_sync_at
        };

        self.event_bus.publish(DaemonEvent::AccountStateChanged {
            account_id: account.id.clone(),
            email: account.email.clone(),
            state,
            sync_status,
            last_sync_at: updated_sync_ts,
            last_error,
        });
    }
}

async fn run_wall_clock_watcher(
    check_interval: Duration,
    jump_threshold: Duration,
    signal_tx: broadcast::Sender<SupervisorSignal>,
) {
    let mut rx = signal_tx.subscribe();
    let mut detector = WallClockJumpDetector::new(jump_threshold);
    let interval = check_interval.max(Duration::from_millis(20));

    loop {
        tokio::select! {
            biased;
            sig = rx.recv() => {
                if matches!(sig, Ok(SupervisorSignal::Shutdown) | Err(broadcast::error::RecvError::Closed)) {
                    break;
                }
            }
            () = tokio::time::sleep(interval) => {
                if let Some(skew) = detector.check(Instant::now(), SystemTime::now()) {
                    tracing::info!(
                        skew_secs = skew.as_secs(),
                        "detected wall-clock sleep/wake jump; signaling account reconnect"
                    );
                    let _ = signal_tx.send(SupervisorSignal::SystemWake);
                }
            }
        }
    }
}

async fn run_account_worker(
    account: AccountSyncRecord,
    mut ctx: WorkerContext,
) {
    let mut fsm = IdleStateMachine::new(ctx.config.backoff);

    // Respect pre-existing AuthExpired status persisted across daemon restarts.
    let mut next_action = if account.sync_status == SyncStatus::AuthExpired {
        fsm.apply(
            IdleFsmEvent::AuthExpired {
                reason: "account requires re-authorization".to_owned(),
            },
            0,
        )
    } else {
        fsm.apply(IdleFsmEvent::Start, 0)
    };

    loop {
        match next_action {
            IdleFsmAction::Stop => {
                ctx.update_status(
                    &account,
                    IdleFsmState::Stopped,
                    SyncStatus::Idle,
                    None,
                    None,
                    fsm.consecutive_failures(),
                );
                break;
            }
            IdleFsmAction::MarkAuthExpired { reason } => {
                let _ = ctx.service.update_account_sync_status(
                    &account.id,
                    SyncStatus::AuthExpired,
                    None,
                    Some(&reason),
                );
                ctx.update_status(
                    &account,
                    IdleFsmState::AuthExpired,
                    SyncStatus::AuthExpired,
                    None,
                    Some(reason.clone()),
                    fsm.consecutive_failures(),
                );
                ctx.event_bus.publish(DaemonEvent::AuthExpired {
                    account_id: account.id.clone(),
                    email: account.email.clone(),
                    reason,
                });
                next_action = wait_until_reauthorized_or_shutdown(
                    &account.id,
                    &mut fsm,
                    &mut ctx,
                )
                .await;
            }
            IdleFsmAction::WaitSuspended => {
                ctx.update_status(
                    &account,
                    IdleFsmState::Suspended,
                    SyncStatus::Idle,
                    None,
                    None,
                    fsm.consecutive_failures(),
                );
                next_action =
                    wait_while_suspended(&account.id, &mut fsm, &mut ctx).await;
            }
            IdleFsmAction::WaitBackoff(delay) => {
                ctx.update_status(
                    &account,
                    IdleFsmState::BackoffWait,
                    SyncStatus::Error,
                    None,
                    fsm.last_error().map(str::to_owned),
                    fsm.consecutive_failures(),
                );
                next_action = wait_interruptible_delay(
                    &account.id,
                    delay,
                    IdleFsmEvent::BackoffElapsed,
                    &mut fsm,
                    &mut ctx,
                )
                .await;
            }
            IdleFsmAction::WaitPollInterval => {
                ctx.update_status(
                    &account,
                    IdleFsmState::Idling,
                    SyncStatus::Idle,
                    None,
                    None,
                    fsm.consecutive_failures(),
                );
                next_action = wait_interruptible_delay(
                    &account.id,
                    ctx.config.poll_fallback_interval,
                    IdleFsmEvent::ManualSyncRequested,
                    &mut fsm,
                    &mut ctx,
                )
                .await;
            }
            IdleFsmAction::ConnectAndAuthenticate
            | IdleFsmAction::RunIncrementalSync
            | IdleFsmAction::EnterIdle
            | IdleFsmAction::RenewHeartbeat
            | IdleFsmAction::None => {
                if !ctx.network_probe.is_reachable() {
                    let seed = ctx.next_jitter_seed(&account.id);
                    next_action = fsm.apply(IdleFsmEvent::NetworkDown, seed);
                    continue;
                }
                next_action =
                    drive_connected_session(&account, &mut fsm, &mut ctx).await;
            }
        }
    }
}

async fn drive_connected_session(
    account: &AccountSyncRecord,
    fsm: &mut IdleStateMachine,
    ctx: &mut WorkerContext,
) -> IdleFsmAction {
    let profile = resolve_provider_profile(&account.provider_id);
    let cap = account
        .max_concurrency
        .min(profile.max_concurrent_conns)
        .max(1);

    ctx.update_status(
        account,
        IdleFsmState::Connecting,
        SyncStatus::Syncing,
        None,
        None,
        fsm.consecutive_failures(),
    );

    // Load encrypted account secret.
    let secret = match ctx.service.get_account_secret(&account.id) {
        Ok(Some(secret)) => secret,
        Ok(None) => {
            let seed = ctx.next_jitter_seed(&account.id);
            return fsm.apply(
                IdleFsmEvent::AuthExpired {
                    reason: "encrypted mail credentials not configured"
                        .to_owned(),
                },
                seed,
            );
        }
        Err(err) => {
            let seed = ctx.next_jitter_seed(&account.id);
            return fsm.apply(
                IdleFsmEvent::TransientFailure {
                    reason: format!("failed to load credentials: {err}"),
                },
                seed,
            );
        }
    };

    // Resolve credentials (including proactive single-flight OAuth2 refresh).
    let (mut creds, oauth_cfg) =
        match ctx.executor.resolve_credentials(account, &secret).await {
            Ok(pair) => pair,
            Err(MailError::AuthExpired(_)) => {
                let seed = ctx.next_jitter_seed(&account.id);
                return fsm.apply(
                    IdleFsmEvent::AuthExpired {
                        reason: "OAuth2 refresh token expired or revoked"
                            .to_owned(),
                    },
                    seed,
                );
            }
            Err(err) => {
                let seed = ctx.next_jitter_seed(&account.id);
                return fsm.apply(
                    IdleFsmEvent::TransientFailure {
                        reason: err.to_string(),
                    },
                    seed,
                );
            }
        };

    // Acquire ONE per-account concurrency permit BEFORE dialing TCP/TLS.
    let _permit = match ctx.executor.limiter().acquire(&account.id, cap).await {
        Ok(permit) => permit,
        Err(err) => {
            let seed = ctx.next_jitter_seed(&account.id);
            return fsm.apply(
                IdleFsmEvent::TransientFailure {
                    reason: err.to_string(),
                },
                seed,
            );
        }
    };

    // Connect + authenticate (with single reactive OAuth2 force-refresh retry
    // if server rejects a non-expired access token).
    let mut session = match connect_and_auth_session(
        account, profile, &creds, ctx,
    )
    .await
    {
        Ok(session) => session,
        Err(MailError::AuthExpired(_)) => {
            if let Some(cfg) = oauth_cfg.as_ref() {
                match ctx
                    .executor
                    .refresh_credentials_after_auth_failure(
                        account, cfg, &creds,
                    )
                    .await
                {
                    Ok(fresh_creds) => {
                        creds = fresh_creds;
                        match connect_and_auth_session(
                            account, profile, &creds, ctx,
                        )
                        .await
                        {
                            Ok(session) => session,
                            Err(MailError::AuthExpired(_)) => {
                                let seed = ctx.next_jitter_seed(&account.id);
                                return fsm.apply(
                                    IdleFsmEvent::AuthExpired {
                                        reason:
                                            "IMAP authentication rejected after token refresh"
                                                .to_owned(),
                                    },
                                    seed,
                                );
                            }
                            Err(err) => {
                                let seed = ctx.next_jitter_seed(&account.id);
                                return fsm.apply(
                                    IdleFsmEvent::TransientFailure {
                                        reason: err.to_string(),
                                    },
                                    seed,
                                );
                            }
                        }
                    }
                    Err(MailError::AuthExpired(_)) => {
                        let seed = ctx.next_jitter_seed(&account.id);
                        return fsm.apply(
                            IdleFsmEvent::AuthExpired {
                                reason: "OAuth2 token revoked or expired"
                                    .to_owned(),
                            },
                            seed,
                        );
                    }
                    Err(err) => {
                        let seed = ctx.next_jitter_seed(&account.id);
                        return fsm.apply(
                            IdleFsmEvent::TransientFailure {
                                reason: err.to_string(),
                            },
                            seed,
                        );
                    }
                }
            } else {
                let seed = ctx.next_jitter_seed(&account.id);
                return fsm.apply(
                    IdleFsmEvent::AuthExpired {
                        reason: "IMAP credentials rejected".to_owned(),
                    },
                    seed,
                );
            }
        }
        Err(err) => {
            let seed = ctx.next_jitter_seed(&account.id);
            return fsm.apply(
                IdleFsmEvent::TransientFailure {
                    reason: err.to_string(),
                },
                seed,
            );
        }
    };

    let seed = ctx.next_jitter_seed(&account.id);
    fsm.apply(IdleFsmEvent::Connected, seed);
    fsm.apply(IdleFsmEvent::Authenticated, seed);

    let mut idle_cfg = IdleEngineConfig::from_profile(profile)
        .with_folder(ctx.config.folder.clone())
        .with_io_timeout(ctx.config.io_timeout);
    if let Some(hb) = ctx.config.heartbeat_override {
        idle_cfg = idle_cfg.with_heartbeat_interval(hb);
    }

    // Connected loop: incremental sync -> IDLE wait -> repeat on push/manual
    // sync/heartbeat without dropping the connection or acquiring a 2nd permit!
    loop {
        ctx.update_status(
            account,
            IdleFsmState::IncrementalSync,
            SyncStatus::Syncing,
            None,
            None,
            fsm.consecutive_failures(),
        );
        let _ = ctx.service.update_account_sync_status(
            &account.id,
            SyncStatus::Syncing,
            None,
            None,
        );

        let sync_res = run_incremental_sync_on_session(
            &mut session,
            account,
            profile,
            ctx,
        )
        .await;

        let new_messages = match sync_res {
            Ok((ingested, sync_ts)) => {
                let _ = ctx.service.update_account_sync_status(
                    &account.id,
                    SyncStatus::Idle,
                    Some(&sync_ts),
                    None,
                );
                let seed = ctx.next_jitter_seed(&account.id);
                let _ = fsm.apply(
                    IdleFsmEvent::SyncCompleted {
                        new_messages: ingested,
                    },
                    seed,
                );
                ctx.update_status(
                    account,
                    IdleFsmState::Idling,
                    SyncStatus::Idle,
                    Some(sync_ts),
                    None,
                    fsm.consecutive_failures(),
                );
                ingested
            }
            Err(MailError::AuthExpired(_)) => {
                let _ = session.logout().await;
                let seed = ctx.next_jitter_seed(&account.id);
                return fsm.apply(
                    IdleFsmEvent::AuthExpired {
                        reason: "authentication expired during sync".to_owned(),
                    },
                    seed,
                );
            }
            Err(err) => {
                let _ = session.logout().await;
                let seed = ctx.next_jitter_seed(&account.id);
                return fsm.apply(
                    IdleFsmEvent::TransientFailure {
                        reason: err.to_string(),
                    },
                    seed,
                );
            }
        };
        let _ = new_messages;

        // Inner IDLE + HeartbeatRenew loop until push, manual sync, interrupt,
        // or connection loss.
        loop {
            let idle_res = wait_idle_with_signals(
                &mut session,
                &idle_cfg,
                &account.id,
                &mut ctx.signal_rx,
            )
            .await;

            match idle_res {
                Ok(IdleWaitOutcome::MailboxChanged(_)) => {
                    let seed = ctx.next_jitter_seed(&account.id);
                    fsm.apply(IdleFsmEvent::MailboxPush, seed);
                    break; // Run incremental sync on the same session.
                }
                Ok(IdleWaitOutcome::HeartbeatRenewed) => {
                    let seed = ctx.next_jitter_seed(&account.id);
                    fsm.apply(IdleFsmEvent::HeartbeatDue, seed);
                    fsm.apply(IdleFsmEvent::HeartbeatRenewed, seed);
                    ctx.update_status(
                        account,
                        IdleFsmState::Idling,
                        SyncStatus::Idle,
                        None,
                        None,
                        fsm.consecutive_failures(),
                    );
                    // Stay in inner loop to immediately re-enter IDLE.
                }
                Ok(IdleWaitOutcome::ServerEndedIdle) => {
                    // Server ended IDLE cleanly; re-enter IDLE immediately.
                }
                Ok(IdleWaitOutcome::IdleUnsupported) => {
                    let _ = session.logout().await;
                    let seed = ctx.next_jitter_seed(&account.id);
                    return fsm.apply(IdleFsmEvent::IdleUnsupported, seed);
                }
                Ok(IdleWaitOutcome::ServerBye(reason)) => {
                    let seed = ctx.next_jitter_seed(&account.id);
                    return fsm.apply(
                        IdleFsmEvent::TransientFailure {
                            reason: format!("server BYE: {reason}"),
                        },
                        seed,
                    );
                }
                Ok(IdleWaitOutcome::Interrupted(IdleInterrupt::ManualSync)) => {
                    let seed = ctx.next_jitter_seed(&account.id);
                    fsm.apply(IdleFsmEvent::ManualSyncRequested, seed);
                    break; // Sync immediately on the same session.
                }
                Ok(IdleWaitOutcome::Interrupted(IdleInterrupt::Suspend)) => {
                    let _ = session.logout().await;
                    let seed = ctx.next_jitter_seed(&account.id);
                    return fsm.apply(IdleFsmEvent::SystemSleep, seed);
                }
                Ok(IdleWaitOutcome::Interrupted(
                    IdleInterrupt::Wake | IdleInterrupt::NetworkChanged,
                )) => {
                    // Drop potentially half-open socket and reconnect
                    // immediately to catch up all missed mail.
                    let seed = ctx.next_jitter_seed(&account.id);
                    return fsm.apply(IdleFsmEvent::SystemWake, seed);
                }
                Ok(IdleWaitOutcome::Interrupted(IdleInterrupt::Shutdown)) => {
                    let _ = session.logout().await;
                    return fsm.apply(IdleFsmEvent::Shutdown, 0);
                }
                Err(err) => {
                    let seed = ctx.next_jitter_seed(&account.id);
                    return fsm.apply(
                        IdleFsmEvent::TransientFailure {
                            reason: err.to_string(),
                        },
                        seed,
                    );
                }
            }
        }
    }
}

async fn connect_and_auth_session(
    account: &AccountSyncRecord,
    profile: &'static tuulik_mail::ProviderProfile,
    creds: &tuulik_mail::ImapCredentials,
    ctx: &WorkerContext,
) -> Result<ImapSession<Box<dyn crate::sync_runner::AsyncImapStream>>, MailError>
{
    let stream = ctx
        .executor
        .connect_stream(&account.imap_host, account.imap_port)
        .await?;
    let mut session =
        ImapSession::from_stream_with_timeout(stream, ctx.config.io_timeout)
            .await?;
    let _ = session.capability().await?;
    session.authenticate(creds).await?;
    if profile.requires_rfc2971_id {
        session.send_rfc2971_id(env!("CARGO_PKG_VERSION")).await?;
    }
    Ok(session)
}

async fn run_incremental_sync_on_session<S>(
    session: &mut ImapSession<S>,
    account: &AccountSyncRecord,
    profile: &'static tuulik_mail::ProviderProfile,
    ctx: &WorkerContext,
) -> Result<(u32, String), MailError>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send,
{
    let folder = &ctx.config.folder;
    let saved_cp = ctx
        .service
        .get_sync_checkpoint(&account.id, folder)
        .map_err(MailError::from)?;
    let checkpoint = saved_cp.map_or_else(
        || SyncCheckpoint {
            folder: folder.clone(),
            uid_validity: None,
            highest_modseq: None,
            last_seen_uid: 0,
        },
        |cp| SyncCheckpoint {
            folder: cp.folder,
            uid_validity: cp.uid_validity,
            highest_modseq: cp.highest_modseq,
            last_seen_uid: cp.last_seen_uid,
        },
    );

    let batch = session
        .sync_folder(profile, &checkpoint, Some(parse_cn_tolerant_message))
        .await?;

    let now_secs = unix_now_secs();
    let (ingested, sync_ts) =
        persist_sync_batch(&ctx.service, &account.id, &batch)
            .map_err(MailError::from)?;

    if ingested > 0
        || !batch.expunged_uids.is_empty()
        || batch.uid_validity_reset
    {
        let event =
            NewMailEvent::from_sync_batch(&account.id, &batch, now_secs);
        let payload_json =
            serde_json::to_string(&event).unwrap_or_else(|_| "{}".to_owned());
        let record = MailEventRecord {
            id: format!("mevt-{}", Uuid::new_v4()),
            account_id: account.id.clone(),
            folder: event.folder.clone(),
            event_type: "mail.arrived".to_owned(),
            new_count: event.new_count,
            expunged_count: event.expunged_count,
            payload_json,
            created_at: now_secs,
            consumed_at: None,
        };
        if let Err(err) = ctx.service.record_mail_event(&record) {
            tracing::warn!(
                account_id = %account.id,
                error = %err,
                "failed to persist mail arrival event"
            );
        }
        ctx.event_bus.publish(DaemonEvent::MailArrived(event));
    }

    let _ = format_unix_rfc3339(now_secs);
    Ok((ingested, sync_ts))
}

async fn wait_idle_with_signals<S>(
    session: &mut ImapSession<S>,
    idle_cfg: &IdleEngineConfig,
    account_id: &str,
    signal_rx: &mut broadcast::Receiver<SupervisorSignal>,
) -> Result<IdleWaitOutcome, MailError>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send,
{
    let (int_tx, mut int_rx) = mpsc::channel::<IdleInterrupt>(4);
    let mut idle_fut = pin!(session.idle_once(idle_cfg, &mut int_rx));

    loop {
        tokio::select! {
            biased;
            res = &mut idle_fut => return res,
            sig = signal_rx.recv() => {
                if let Some(intr) = map_signal_to_interrupt(account_id, sig) {
                    let _ = int_tx.try_send(intr);
                }
            }
        }
    }
}

fn map_signal_to_interrupt(
    account_id: &str,
    sig: Result<SupervisorSignal, broadcast::error::RecvError>,
) -> Option<IdleInterrupt> {
    match sig {
        Ok(SupervisorSignal::Shutdown)
        | Err(broadcast::error::RecvError::Closed) => {
            Some(IdleInterrupt::Shutdown)
        }
        Ok(SupervisorSignal::SystemSleep | SupervisorSignal::NetworkDown) => {
            Some(IdleInterrupt::Suspend)
        }
        Ok(SupervisorSignal::SystemWake)
        | Err(broadcast::error::RecvError::Lagged(_)) => {
            Some(IdleInterrupt::Wake)
        }
        Ok(SupervisorSignal::NetworkUp) => Some(IdleInterrupt::NetworkChanged),
        Ok(SupervisorSignal::ManualSync { account_id: target }) => {
            if target.as_deref().is_none_or(|id| id == account_id) {
                Some(IdleInterrupt::ManualSync)
            } else {
                None
            }
        }
        Ok(SupervisorSignal::AccountReauthorized { .. }) => None,
    }
}

async fn wait_interruptible_delay(
    account_id: &str,
    delay: Duration,
    on_elapsed: IdleFsmEvent,
    fsm: &mut IdleStateMachine,
    ctx: &mut WorkerContext,
) -> IdleFsmAction {
    let sleep = tokio::time::sleep(delay);
    tokio::pin!(sleep);

    loop {
        tokio::select! {
            biased;
            sig = ctx.signal_rx.recv() => {
                match sig {
                    Ok(SupervisorSignal::Shutdown)
                    | Err(broadcast::error::RecvError::Closed) => {
                        return fsm.apply(IdleFsmEvent::Shutdown, 0);
                    }
                    Ok(SupervisorSignal::SystemSleep) => {
                        return fsm.apply(IdleFsmEvent::SystemSleep, 0);
                    }
                    Ok(SupervisorSignal::NetworkDown) => {
                        return fsm.apply(IdleFsmEvent::NetworkDown, 0);
                    }
                    Ok(SupervisorSignal::SystemWake)
                    | Err(broadcast::error::RecvError::Lagged(_)) => {
                        return fsm.apply(IdleFsmEvent::SystemWake, 0);
                    }
                    Ok(SupervisorSignal::NetworkUp) => {
                        return fsm.apply(IdleFsmEvent::NetworkUp, 0);
                    }
                    Ok(SupervisorSignal::ManualSync { account_id: target })
                        if target.as_deref().is_none_or(|id| id == account_id) =>
                    {
                        return fsm.apply(IdleFsmEvent::ManualSyncRequested, 0);
                    }
                    _ => {}
                }
            }
            () = &mut sleep => {
                let seed = ctx.next_jitter_seed(account_id);
                return fsm.apply(on_elapsed, seed);
            }
        }
    }
}

async fn wait_while_suspended(
    account_id: &str,
    fsm: &mut IdleStateMachine,
    ctx: &mut WorkerContext,
) -> IdleFsmAction {
    loop {
        match ctx.signal_rx.recv().await {
            Ok(SupervisorSignal::Shutdown)
            | Err(broadcast::error::RecvError::Closed) => {
                return fsm.apply(IdleFsmEvent::Shutdown, 0);
            }
            Ok(SupervisorSignal::SystemWake)
            | Err(broadcast::error::RecvError::Lagged(_)) => {
                return fsm.apply(IdleFsmEvent::SystemWake, 0);
            }
            Ok(SupervisorSignal::NetworkUp) => {
                return fsm.apply(IdleFsmEvent::NetworkUp, 0);
            }
            Ok(SupervisorSignal::ManualSync { account_id: target })
                if target.as_deref().is_none_or(|id| id == account_id) =>
            {
                return fsm.apply(IdleFsmEvent::ManualSyncRequested, 0);
            }
            _ => {}
        }
    }
}

async fn wait_until_reauthorized_or_shutdown(
    account_id: &str,
    fsm: &mut IdleStateMachine,
    ctx: &mut WorkerContext,
) -> IdleFsmAction {
    loop {
        match ctx.signal_rx.recv().await {
            Ok(SupervisorSignal::Shutdown)
            | Err(broadcast::error::RecvError::Closed) => {
                return fsm.apply(IdleFsmEvent::Shutdown, 0);
            }
            Ok(SupervisorSignal::AccountReauthorized {
                account_id: target,
            }) if target == account_id => {
                if let Some(refresher) = ctx.executor.token_refresher() {
                    refresher.clear_expired(account_id).await;
                }
                return fsm.apply(IdleFsmEvent::Reauthorized, 0);
            }
            _ => {}
        }
    }
}
