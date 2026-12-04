//! Per-account async `IMAP IDLE` worker loop and wall-clock jump watcher for
//! [`super::SyncSupervisor`].

use std::collections::HashMap;
use std::pin::pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, RwLock as StdRwLock};
use std::time::{Duration, Instant, SystemTime};

use tokio::sync::{broadcast, mpsc, oneshot};
use tuulik_core::{
    AccountSyncRecord, MailEventRecord, SyncStatus, TuulikService,
};
use tuulik_mail::{
    DEFAULT_IMAP_HANDSHAKE_BUDGET, FetchedEnvelope, IdleEngineConfig,
    IdleInterrupt, IdleWaitOutcome, ImapSession, MailError, NewMailEvent,
    SyncCheckpoint, imap_limiter_key, open_imap_session_with_timeout,
    parse_cn_tolerant_message,
};
use uuid::Uuid;

use super::{
    AccountRuntimeStatus, DaemonEvent, DaemonEventBus, NetworkProbe,
    SupervisorConfig, SupervisorSignal,
};
use crate::idle_fsm::{
    IdleFsmAction, IdleFsmEvent, IdleFsmState, IdleStateMachine,
    WallClockJumpDetector,
};
use crate::sync_runner::{
    LiveImapSyncExecutor, persist_sync_batch, resolve_provider_profile,
    unix_now_secs,
};

/// Tight timeout for best-effort `LOGOUT` on error / `IdleUnsupported` paths so
/// cleanup never stalls the worker loop.
const BEST_EFFORT_LOGOUT_TIMEOUT: Duration = Duration::from_millis(500);

/// Result sent back to callers awaiting a coordinated manual sync on one
/// account.
#[derive(Clone, Debug)]
pub(super) struct AccountSyncReport {
    pub fetched_messages: u32,
    pub error: Option<String>,
}

/// Shared registry of oneshot waiters keyed by `account_id`.
pub(super) type PendingManualSyncs =
    Arc<StdMutex<HashMap<String, Vec<oneshot::Sender<AccountSyncReport>>>>>;

pub(super) struct WorkerContext {
    pub service: Arc<TuulikService>,
    pub executor: Arc<LiveImapSyncExecutor>,
    pub config: SupervisorConfig,
    pub network_probe: Arc<dyn NetworkProbe>,
    pub signal_rx: broadcast::Receiver<SupervisorSignal>,
    pub event_bus: DaemonEventBus,
    pub statuses: Arc<StdRwLock<HashMap<String, AccountRuntimeStatus>>>,
    pub pending_manual_syncs: PendingManualSyncs,
    pub jitter_counter: Arc<AtomicU64>,
}

impl WorkerContext {
    pub(super) fn next_jitter_seed(&self, account_id: &str) -> u64 {
        let seq = self.jitter_counter.fetch_add(1, Ordering::Relaxed);
        let mut h: u64 =
            0xcbf2_9ce4_8422_2325 ^ seq.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        for b in account_id.as_bytes() {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        h
    }

    pub(super) fn has_pending_manual_sync(&self, account_id: &str) -> bool {
        self.pending_manual_syncs
            .lock()
            .ok()
            .and_then(|map| {
                map.get(account_id)
                    .map(|list| list.iter().any(|tx| !tx.is_closed()))
            })
            .unwrap_or(false)
    }

    pub(super) fn take_pending_manual_syncs(
        &self,
        account_id: &str,
    ) -> Vec<oneshot::Sender<AccountSyncReport>> {
        self.pending_manual_syncs
            .lock()
            .ok()
            .and_then(|mut map| map.remove(account_id))
            .unwrap_or_default()
    }

    pub(super) fn resolve_waiters(
        waiters: Vec<oneshot::Sender<AccountSyncReport>>,
        fetched_messages: u32,
        error: Option<&str>,
    ) {
        for tx in waiters {
            let _ = tx.send(AccountSyncReport {
                fetched_messages,
                error: error.map(str::to_owned),
            });
        }
    }

    pub(super) fn resolve_all_pending_manual_syncs(
        &self,
        account_id: &str,
        fetched_messages: u32,
        error: Option<&str>,
    ) {
        let waiters = self.take_pending_manual_syncs(account_id);
        Self::resolve_waiters(waiters, fetched_messages, error);
    }

    pub(super) fn update_status(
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

    async fn clear_refresher_expired(&self, account_id: &str) {
        if let Some(refresher) = self.executor.token_refresher() {
            refresher.clear_expired(account_id).await;
        }
    }

    async fn persist_account_sync_status(
        &self,
        account_id: &str,
        status: SyncStatus,
        last_sync_at: Option<String>,
        last_error: Option<String>,
    ) {
        let service = self.service.clone();
        let id = account_id.to_owned();
        let _ = tokio::task::spawn_blocking(move || {
            let _ = service.update_account_sync_status(
                &id,
                status,
                last_sync_at.as_deref(),
                last_error.as_deref(),
            );
        })
        .await;
    }
}

pub(super) async fn run_wall_clock_watcher(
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

pub(super) async fn run_account_worker(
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
                ctx.resolve_all_pending_manual_syncs(
                    &account.id,
                    0,
                    Some("sync supervisor shutting down"),
                );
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
                ctx.resolve_all_pending_manual_syncs(
                    &account.id,
                    0,
                    Some(&reason),
                );
                ctx.persist_account_sync_status(
                    &account.id,
                    SyncStatus::AuthExpired,
                    None,
                    Some(reason.clone()),
                )
                .await;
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
                ctx.resolve_all_pending_manual_syncs(
                    &account.id,
                    0,
                    Some("account sync suspended (offline or sleeping)"),
                );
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
                let last_err = fsm.last_error().map(str::to_owned);
                ctx.persist_account_sync_status(
                    &account.id,
                    SyncStatus::Error,
                    None,
                    last_err.clone(),
                )
                .await;
                ctx.update_status(
                    &account,
                    IdleFsmState::BackoffWait,
                    SyncStatus::Error,
                    None,
                    last_err,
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

    // Load encrypted account secret off the Tokio worker thread.
    let secret_service = ctx.service.clone();
    let secret_acc_id = account.id.clone();
    let secret_res = tokio::task::spawn_blocking(move || {
        secret_service.get_account_secret(&secret_acc_id)
    })
    .await;

    let secret = match secret_res {
        Ok(Ok(Some(secret))) => secret,
        Ok(Ok(None)) => {
            let reason = "encrypted mail credentials not configured".to_owned();
            ctx.resolve_all_pending_manual_syncs(&account.id, 0, Some(&reason));
            let seed = ctx.next_jitter_seed(&account.id);
            return fsm.apply(IdleFsmEvent::AuthExpired { reason }, seed);
        }
        Ok(Err(err)) => {
            let reason = format!("failed to load credentials: {err}");
            ctx.resolve_all_pending_manual_syncs(&account.id, 0, Some(&reason));
            let seed = ctx.next_jitter_seed(&account.id);
            return fsm.apply(IdleFsmEvent::TransientFailure { reason }, seed);
        }
        Err(err) => {
            let reason = format!("credential load task failed: {err}");
            ctx.resolve_all_pending_manual_syncs(&account.id, 0, Some(&reason));
            let seed = ctx.next_jitter_seed(&account.id);
            return fsm.apply(IdleFsmEvent::TransientFailure { reason }, seed);
        }
    };

    // Resolve credentials (including proactive single-flight OAuth2 refresh).
    let (mut creds, oauth_cfg) = match ctx
        .executor
        .resolve_credentials(account, &secret)
        .await
    {
        Ok(pair) => pair,
        Err(MailError::AuthExpired(_)) => {
            let reason = "OAuth2 refresh token expired or revoked".to_owned();
            ctx.resolve_all_pending_manual_syncs(&account.id, 0, Some(&reason));
            let seed = ctx.next_jitter_seed(&account.id);
            return fsm.apply(IdleFsmEvent::AuthExpired { reason }, seed);
        }
        Err(err) => {
            let reason = err.to_string();
            ctx.resolve_all_pending_manual_syncs(&account.id, 0, Some(&reason));
            let seed = ctx.next_jitter_seed(&account.id);
            return fsm.apply(IdleFsmEvent::TransientFailure { reason }, seed);
        }
    };

    // Acquire ONE shared `(imap_host, email)` concurrency permit BEFORE dialing
    // TCP/TLS.
    let limiter_key = imap_limiter_key(&account.imap_host, &account.email);
    let _permit = match ctx.executor.limiter().acquire(&limiter_key, cap).await
    {
        Ok(permit) => permit,
        Err(err) => {
            let reason = err.to_string();
            ctx.resolve_all_pending_manual_syncs(&account.id, 0, Some(&reason));
            let seed = ctx.next_jitter_seed(&account.id);
            return fsm.apply(IdleFsmEvent::TransientFailure { reason }, seed);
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
                                let reason = "IMAP authentication rejected after token refresh"
                                    .to_owned();
                                ctx.resolve_all_pending_manual_syncs(
                                    &account.id,
                                    0,
                                    Some(&reason),
                                );
                                let seed = ctx.next_jitter_seed(&account.id);
                                return fsm.apply(
                                    IdleFsmEvent::AuthExpired { reason },
                                    seed,
                                );
                            }
                            Err(err) => {
                                let reason = err.to_string();
                                ctx.resolve_all_pending_manual_syncs(
                                    &account.id,
                                    0,
                                    Some(&reason),
                                );
                                let seed = ctx.next_jitter_seed(&account.id);
                                return fsm.apply(
                                    IdleFsmEvent::TransientFailure { reason },
                                    seed,
                                );
                            }
                        }
                    }
                    Err(MailError::AuthExpired(_)) => {
                        let reason =
                            "OAuth2 token revoked or expired".to_owned();
                        ctx.resolve_all_pending_manual_syncs(
                            &account.id,
                            0,
                            Some(&reason),
                        );
                        let seed = ctx.next_jitter_seed(&account.id);
                        return fsm
                            .apply(IdleFsmEvent::AuthExpired { reason }, seed);
                    }
                    Err(err) => {
                        let reason = err.to_string();
                        ctx.resolve_all_pending_manual_syncs(
                            &account.id,
                            0,
                            Some(&reason),
                        );
                        let seed = ctx.next_jitter_seed(&account.id);
                        return fsm.apply(
                            IdleFsmEvent::TransientFailure { reason },
                            seed,
                        );
                    }
                }
            } else {
                let reason = "IMAP credentials rejected".to_owned();
                ctx.resolve_all_pending_manual_syncs(
                    &account.id,
                    0,
                    Some(&reason),
                );
                let seed = ctx.next_jitter_seed(&account.id);
                return fsm.apply(IdleFsmEvent::AuthExpired { reason }, seed);
            }
        }
        Err(err) => {
            let reason = err.to_string();
            ctx.resolve_all_pending_manual_syncs(&account.id, 0, Some(&reason));
            let seed = ctx.next_jitter_seed(&account.id);
            return fsm.apply(IdleFsmEvent::TransientFailure { reason }, seed);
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
    // sync/heartbeat without dropping the connection or acquiring a 2nd permit.
    loop {
        // Claim manual-sync waiters registered BEFORE this sync pass begins so
        // any request arriving mid-sync triggers a fresh pass right after.
        let in_flight_waiters = ctx.take_pending_manual_syncs(&account.id);

        ctx.update_status(
            account,
            IdleFsmState::IncrementalSync,
            SyncStatus::Syncing,
            None,
            None,
            fsm.consecutive_failures(),
        );
        ctx.persist_account_sync_status(
            &account.id,
            SyncStatus::Syncing,
            None,
            None,
        )
        .await;

        let sync_res = run_incremental_sync_on_session(
            &mut session,
            account,
            profile,
            ctx,
        )
        .await;

        match sync_res {
            Ok((ingested, sync_ts)) => {
                ctx.persist_account_sync_status(
                    &account.id,
                    SyncStatus::Idle,
                    Some(sync_ts.clone()),
                    None,
                )
                .await;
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
                WorkerContext::resolve_waiters(
                    in_flight_waiters,
                    ingested,
                    None,
                );
            }
            Err(MailError::AuthExpired(_)) => {
                let reason = "authentication expired during sync".to_owned();
                WorkerContext::resolve_waiters(
                    in_flight_waiters,
                    0,
                    Some(&reason),
                );
                ctx.resolve_all_pending_manual_syncs(
                    &account.id,
                    0,
                    Some(&reason),
                );
                let _ = session
                    .logout_with_timeout(BEST_EFFORT_LOGOUT_TIMEOUT)
                    .await;
                let seed = ctx.next_jitter_seed(&account.id);
                return fsm.apply(IdleFsmEvent::AuthExpired { reason }, seed);
            }
            Err(err) => {
                let reason = err.to_string();
                WorkerContext::resolve_waiters(
                    in_flight_waiters,
                    0,
                    Some(&reason),
                );
                ctx.resolve_all_pending_manual_syncs(
                    &account.id,
                    0,
                    Some(&reason),
                );
                let _ = session
                    .logout_with_timeout(BEST_EFFORT_LOGOUT_TIMEOUT)
                    .await;
                let seed = ctx.next_jitter_seed(&account.id);
                return fsm
                    .apply(IdleFsmEvent::TransientFailure { reason }, seed);
            }
        }

        // If a manual sync request arrived while the previous pass was running,
        // execute a fresh incremental sync immediately before entering IDLE.
        if ctx.has_pending_manual_sync(&account.id) {
            let seed = ctx.next_jitter_seed(&account.id);
            fsm.apply(IdleFsmEvent::ManualSyncRequested, seed);
            continue;
        }

        // Inner IDLE + HeartbeatRenew loop until push, manual sync, interrupt,
        // or connection loss.
        loop {
            if ctx.has_pending_manual_sync(&account.id) {
                let seed = ctx.next_jitter_seed(&account.id);
                fsm.apply(IdleFsmEvent::ManualSyncRequested, seed);
                break;
            }

            let idle_res = wait_idle_with_signals(
                &mut session,
                &idle_cfg,
                &account.id,
                ctx,
            )
            .await;

            match idle_res {
                Ok(IdleWaitOutcome::MailboxChanged(_)) => {
                    let seed = ctx.next_jitter_seed(&account.id);
                    fsm.apply(IdleFsmEvent::MailboxPush, seed);
                    break; // Run incremental sync on the same session.
                }
                Ok(IdleWaitOutcome::HeartbeatRenewed) => {
                    // `idle_once` executes the full `DONE -> NOOP` renewal
                    // internally; mirror the `Idling -> HeartbeatRenew ->
                    // Idling` transitions so FSM failure counters stay reset.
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
                }
                Ok(IdleWaitOutcome::ServerEndedIdle) => {
                    // Server ended IDLE cleanly; re-enter IDLE immediately.
                }
                Ok(IdleWaitOutcome::IdleUnsupported) => {
                    let _ = session
                        .logout_with_timeout(BEST_EFFORT_LOGOUT_TIMEOUT)
                        .await;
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
                    // Skip blocking `LOGOUT` on Suspend so half-open sockets
                    // cannot delay OS sleep teardown; dropping `session` closes
                    // the TCP stream cleanly.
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
                    // Skip blocking `LOGOUT` on Shutdown; dropping `session`
                    // closes the TCP stream cleanly within milliseconds.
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
    let deadline = tokio::time::Instant::now() + DEFAULT_IMAP_HANDSHAKE_BUDGET;
    let connected = ctx
        .executor
        .connect_stream_with_deadline(
            &account.imap_host,
            account.imap_port,
            deadline,
        )
        .await?;
    let mut session = open_imap_session_with_timeout(
        connected.stream,
        connected.greeting_consumed,
        ctx.config.io_timeout,
    )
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
    let cp_service = ctx.service.clone();
    let cp_acc_id = account.id.clone();
    let cp_folder = ctx.config.folder.clone();
    let saved_cp = tokio::task::spawn_blocking(move || {
        cp_service.get_sync_checkpoint(&cp_acc_id, &cp_folder)
    })
    .await
    .map_err(|err| {
        MailError::Transport(format!("checkpoint query task failed: {err}"))
    })?
    .map_err(MailError::from)?;

    let checkpoint = saved_cp.map_or_else(
        || SyncCheckpoint {
            folder: ctx.config.folder.clone(),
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
    let prev_last_seen_uid = checkpoint.last_seen_uid;

    let batch = session
        .sync_folder(profile, &checkpoint, Some(parse_cn_tolerant_message))
        .await?;

    // Separate truly newly arrived envelopes from `CONDSTORE` flag updates on
    // previously ingested UIDs so `NewMailEvent.new_count` stays exact.
    let newly_arrived: Vec<FetchedEnvelope> = batch
        .messages
        .iter()
        .filter(|m| {
            batch.uid_validity_reset || m.remote_uid > prev_last_seen_uid
        })
        .cloned()
        .collect();
    let expunged_count = batch.expunged_uids.len() as u32;
    let uid_validity_reset = batch.uid_validity_reset;
    let folder_name = batch.next_checkpoint.folder.clone();

    let now_secs = unix_now_secs();
    let persist_service = ctx.service.clone();
    let persist_acc_id = account.id.clone();
    let (ingested, sync_ts) = tokio::task::spawn_blocking(move || {
        persist_sync_batch(&persist_service, &persist_acc_id, &batch)
    })
    .await
    .map_err(|err| {
        MailError::Transport(format!("persist batch task failed: {err}"))
    })?
    .map_err(MailError::from)?;

    if !newly_arrived.is_empty() || expunged_count > 0 || uid_validity_reset {
        let event = NewMailEvent::from_new_envelopes(
            &account.id,
            folder_name,
            &newly_arrived,
            expunged_count,
            uid_validity_reset,
            now_secs,
        );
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
        let evt_service = ctx.service.clone();
        let evt_acc_id = account.id.clone();
        let record_res = tokio::task::spawn_blocking(move || {
            evt_service.record_mail_event(&record)
        })
        .await;
        match record_res {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                tracing::warn!(
                    account_id = %evt_acc_id,
                    error = %err,
                    "failed to persist mail arrival event"
                );
            }
            Err(err) => {
                tracing::warn!(
                    account_id = %evt_acc_id,
                    error = %err,
                    "mail arrival persistence task failed"
                );
            }
        }
        ctx.event_bus.publish(DaemonEvent::MailArrived(event));
    }

    Ok((ingested, sync_ts))
}

async fn wait_idle_with_signals<S>(
    session: &mut ImapSession<S>,
    idle_cfg: &IdleEngineConfig,
    account_id: &str,
    ctx: &mut WorkerContext,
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
            sig = ctx.signal_rx.recv() => {
                if let Ok(SupervisorSignal::AccountReauthorized {
                    account_id: ref target,
                }) = sig
                    && target == account_id
                {
                    ctx.clear_refresher_expired(account_id).await;
                    continue;
                }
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
    if ctx.has_pending_manual_sync(account_id) {
        return fsm.apply(IdleFsmEvent::ManualSyncRequested, 0);
    }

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
                    Ok(SupervisorSignal::AccountReauthorized {
                        account_id: target,
                    }) if target == account_id => {
                        ctx.clear_refresher_expired(account_id).await;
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
            Ok(SupervisorSignal::AccountReauthorized {
                account_id: target,
            }) if target == account_id => {
                ctx.clear_refresher_expired(account_id).await;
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
                ctx.clear_refresher_expired(account_id).await;
                return fsm.apply(IdleFsmEvent::Reauthorized, 0);
            }
            _ => {}
        }
    }
}
