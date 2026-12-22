//! Per-account async `IMAP IDLE` worker loop and wall-clock jump watcher for
//! [`super::SyncSupervisor`].

use std::collections::{HashMap, VecDeque};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, RwLock as StdRwLock};
use std::time::{Duration, Instant, SystemTime};

use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tuulik_core::{
    AccountSyncRecord, FolderRole, MailEventRecord, SyncErrorKind, SyncStatus,
    TuulikService,
};
use tuulik_mail::{
    BACKFILL_WINDOW_SECS, CanonicalFolderRole, DEFAULT_IMAP_HANDSHAKE_BUDGET,
    FIRST_SCREEN_UID_LIMIT, FetchSlicePlan, FetchedEnvelope,
    INITIAL_TAIL_UID_LIMIT, IdleEngineConfig, IdleInterrupt, IdleWaitOutcome,
    ImapCredentials, ImapSession, MailError, NewMailEvent, ProbedUidInfo,
    ProviderProfile, SECONDARY_PAGE_SIZE, SyncBatch, SyncCheckpoint,
    decode_mutf7_lossy, imap_limiter_key, is_gmail_all_mail_excluded_by_labels,
    is_literal_budget_exceeded, open_imap_session_with_timeout,
    parse_cn_tolerant_message, parse_raw_fetch_batch, plan_byte_packed_slices,
};
use uuid::Uuid;

use super::notifier::{
    SyncErrorNotifier, classify_mail_error_zh, sanitize_raw_error_zh,
};
use super::{
    AccountRuntimeStatus, DaemonEvent, DaemonEventBus, FolderSyncPhase,
    NetworkProbe, SupervisorConfig, SupervisorSignal,
};
use crate::idle_fsm::{
    IdleFsmAction, IdleFsmEvent, IdleFsmState, IdleStateMachine,
    WallClockJumpDetector,
};
use crate::sync_runner::{
    AsyncImapStream, LiveImapSyncExecutor, persist_sync_batch_with_role,
    resolve_provider_profile, unix_now_secs,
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

/// High-priority sync request queued by `request_sync_async` (wakes IDLE/backfill).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PrioritySyncRequest {
    pub folder_role: Option<FolderRole>,
    pub fetch_older: bool,
}

pub(super) type PendingPrioritySyncs =
    Arc<StdMutex<HashMap<String, VecDeque<PrioritySyncRequest>>>>;

pub(super) struct WorkerContext {
    pub service: Arc<TuulikService>,
    pub executor: Arc<LiveImapSyncExecutor>,
    pub config: SupervisorConfig,
    pub network_probe: Arc<dyn NetworkProbe>,
    pub signal_rx: broadcast::Receiver<SupervisorSignal>,
    pub event_bus: DaemonEventBus,
    pub statuses: Arc<StdRwLock<HashMap<String, AccountRuntimeStatus>>>,
    pub pending_manual_syncs: PendingManualSyncs,
    pub pending_priority_syncs: PendingPrioritySyncs,
    pub manual_triggered_in_cycle: Arc<AtomicBool>,
    pub notifier: Arc<SyncErrorNotifier>,
    pub removed: Arc<AtomicBool>,
    pub cancel_rx: watch::Receiver<bool>,
    pub jitter_counter: Arc<AtomicU64>,
}

impl WorkerContext {
    pub(super) fn is_removed(&self) -> bool {
        self.removed.load(Ordering::SeqCst) || *self.cancel_rx.borrow()
    }

    pub(super) fn has_priority_request(&self, account_id: &str) -> bool {
        self.pending_priority_syncs
            .lock()
            .ok()
            .and_then(|map| map.get(account_id).map(|q| !q.is_empty()))
            .unwrap_or(false)
    }

    pub(super) fn pop_priority_request(
        &self,
        account_id: &str,
    ) -> Option<PrioritySyncRequest> {
        self.pending_priority_syncs.lock().ok().and_then(|mut map| {
            map.get_mut(account_id).and_then(VecDeque::pop_front)
        })
    }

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

    pub(super) fn publish_folder_sync_event(
        &self,
        account_id: &str,
        role: FolderRole,
        phase: FolderSyncPhase,
        error: Option<String>,
    ) {
        let sanitized_error = error.map(|raw| {
            let (_, clean) = sanitize_raw_error_zh(&raw);
            clean
        });
        self.event_bus.publish(DaemonEvent::FolderSyncStateChanged {
            account_id: account_id.to_owned(),
            folder_role: role.as_str().to_owned(),
            phase,
            error: sanitized_error,
        });
    }

    pub(super) fn fail_pending_priority_syncs(
        &self,
        account_id: &str,
        raw_error: &str,
    ) {
        let drained = self
            .pending_priority_syncs
            .lock()
            .ok()
            .and_then(|mut map| map.remove(account_id));
        let Some(reqs) = drained else {
            return;
        };
        let mut seen_roles = std::collections::HashSet::new();
        for req in reqs {
            if let Some(role) = req.folder_role
                && seen_roles.insert(role)
            {
                self.publish_folder_sync_event(
                    account_id,
                    role,
                    FolderSyncPhase::Failed,
                    Some(raw_error.to_owned()),
                );
            }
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
        if self.is_removed() {
            return;
        }
        let updated_sync_ts = if let Ok(mut map) = self.statuses.write() {
            let Some(entry) = map.get_mut(&account.id) else {
                return;
            };
            entry.state = state;
            entry.sync_status = sync_status;
            if let Some(ts) = last_sync_at {
                entry.last_sync_at = Some(ts);
            }
            entry.last_error.clone_from(&last_error);
            entry.consecutive_failures = consecutive_failures;
            entry.last_sync_at.clone()
        } else {
            return;
        };

        if self.is_removed() {
            return;
        }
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

    async fn reload_account(&self, account: &mut AccountSyncRecord) {
        if self.is_removed() {
            return;
        }
        let service = self.service.clone();
        let id = account.id.clone();
        let Ok(Ok(records)) = tokio::task::spawn_blocking(move || {
            service.list_account_sync_records(Some(&id))
        })
        .await
        else {
            return;
        };
        let Some(fresh) = records.into_iter().next() else {
            return;
        };
        if let Ok(mut map) = self.statuses.write()
            && let Some(entry) = map.get_mut(&account.id)
        {
            entry.email.clone_from(&fresh.email);
            entry.provider_id.clone_from(&fresh.provider_id);
        }
        *account = fresh;
    }

    async fn persist_account_sync_status(
        &self,
        account_id: &str,
        status: SyncStatus,
        last_sync_at: Option<String>,
        last_error: Option<String>,
    ) {
        if self.is_removed() {
            return;
        }
        let service = self.service.clone();
        let id = account_id.to_owned();
        let removed_flag = self.removed.clone();
        let _ = tokio::task::spawn_blocking(move || {
            if removed_flag.load(Ordering::SeqCst) {
                return;
            }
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

pub(crate) fn format_account_notification_label(
    account: &AccountSyncRecord,
) -> String {
    let provider_name =
        tuulik_mail::ProviderRegistry::by_id(&account.provider_id)
            .map_or(account.provider_id.as_str(), |p| p.display_name);
    format!("{} ({provider_name})", account.email)
}

pub(super) async fn run_account_worker(
    mut account: AccountSyncRecord,
    mut ctx: WorkerContext,
) {
    let mut fsm = IdleStateMachine::new(ctx.config.backoff);

    // Respect pre-existing AuthExpired status persisted across daemon restarts.
    let mut next_action = if account.sync_status == SyncStatus::AuthExpired {
        fsm.apply(
            IdleFsmEvent::AuthExpired {
                reason: "账号授权已过期或凭据无效，请重新登录后继续同步"
                    .to_owned(),
            },
            0,
        )
    } else {
        fsm.apply(IdleFsmEvent::Start, 0)
    };

    loop {
        if ctx.is_removed() {
            ctx.resolve_all_pending_manual_syncs(
                &account.id,
                0,
                Some("账号已删除，同步任务已中止"),
            );
            ctx.fail_pending_priority_syncs(
                &account.id,
                "账号已删除，同步任务已中止",
            );
            break;
        }
        match next_action {
            IdleFsmAction::Stop => {
                ctx.resolve_all_pending_manual_syncs(
                    &account.id,
                    0,
                    Some("sync supervisor shutting down"),
                );
                ctx.fail_pending_priority_syncs(
                    &account.id,
                    "sync supervisor shutting down",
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
                ctx.fail_pending_priority_syncs(&account.id, &reason);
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
                    provider_id: Some(account.provider_id.clone()),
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
                ctx.fail_pending_priority_syncs(
                    &account.id,
                    "account sync suspended (offline or sleeping)",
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
                ctx.reload_account(&mut account).await;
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
            let reason =
                "账号未配置有效的登录凭据，请重新登录后继续同步".to_owned();
            let is_manual =
                ctx.manual_triggered_in_cycle.swap(false, Ordering::SeqCst);
            let label = format_account_notification_label(account);
            ctx.notifier.notify_failure(
                &ctx.service,
                &ctx.event_bus,
                &account.id,
                &label,
                SyncErrorKind::AuthExpired,
                &reason,
                is_manual,
            );
            ctx.resolve_all_pending_manual_syncs(&account.id, 0, Some(&reason));
            ctx.fail_pending_priority_syncs(&account.id, &reason);
            let seed = ctx.next_jitter_seed(&account.id);
            return fsm.apply(IdleFsmEvent::AuthExpired { reason }, seed);
        }
        Ok(Err(err)) => {
            let (_, reason) =
                crate::sync_supervisor::sanitize_raw_error_zh(&err.to_string());
            let is_manual =
                ctx.manual_triggered_in_cycle.swap(false, Ordering::SeqCst);
            let label = format_account_notification_label(account);
            ctx.notifier.notify_failure(
                &ctx.service,
                &ctx.event_bus,
                &account.id,
                &label,
                SyncErrorKind::Unknown,
                &reason,
                is_manual,
            );
            ctx.resolve_all_pending_manual_syncs(&account.id, 0, Some(&reason));
            ctx.fail_pending_priority_syncs(&account.id, &reason);
            let seed = ctx.next_jitter_seed(&account.id);
            return fsm.apply(IdleFsmEvent::TransientFailure { reason }, seed);
        }
        Err(err) => {
            let _ = err;
            let reason = "读取账号凭据时出现异常，请稍后重试".to_owned();
            let is_manual =
                ctx.manual_triggered_in_cycle.swap(false, Ordering::SeqCst);
            let label = format_account_notification_label(account);
            ctx.notifier.notify_failure(
                &ctx.service,
                &ctx.event_bus,
                &account.id,
                &label,
                SyncErrorKind::Unknown,
                &reason,
                is_manual,
            );
            ctx.resolve_all_pending_manual_syncs(&account.id, 0, Some(&reason));
            ctx.fail_pending_priority_syncs(&account.id, &reason);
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
            let reason =
                "账号授权已过期或凭据无效，请重新登录后继续同步".to_owned();
            let is_manual =
                ctx.manual_triggered_in_cycle.swap(false, Ordering::SeqCst);
            let label = format_account_notification_label(account);
            ctx.notifier.notify_failure(
                &ctx.service,
                &ctx.event_bus,
                &account.id,
                &label,
                SyncErrorKind::AuthExpired,
                &reason,
                is_manual,
            );
            ctx.resolve_all_pending_manual_syncs(&account.id, 0, Some(&reason));
            ctx.fail_pending_priority_syncs(&account.id, &reason);
            let seed = ctx.next_jitter_seed(&account.id);
            return fsm.apply(IdleFsmEvent::AuthExpired { reason }, seed);
        }
        Err(err) => {
            let (kind, reason) = classify_mail_error_zh(&err);
            let is_manual =
                ctx.manual_triggered_in_cycle.swap(false, Ordering::SeqCst);
            let label = format_account_notification_label(account);
            ctx.notifier.notify_failure(
                &ctx.service,
                &ctx.event_bus,
                &account.id,
                &label,
                kind,
                &reason,
                is_manual,
            );
            ctx.resolve_all_pending_manual_syncs(&account.id, 0, Some(&reason));
            ctx.fail_pending_priority_syncs(&account.id, &reason);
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
            let (kind, reason) = classify_mail_error_zh(&err);
            let is_manual =
                ctx.manual_triggered_in_cycle.swap(false, Ordering::SeqCst);
            let label = format_account_notification_label(account);
            ctx.notifier.notify_failure(
                &ctx.service,
                &ctx.event_bus,
                &account.id,
                &label,
                kind,
                &reason,
                is_manual,
            );
            ctx.resolve_all_pending_manual_syncs(&account.id, 0, Some(&reason));
            ctx.fail_pending_priority_syncs(&account.id, &reason);
            let seed = ctx.next_jitter_seed(&account.id);
            return fsm.apply(IdleFsmEvent::TransientFailure { reason }, seed);
        }
    };

    // Connect + authenticate (with single reactive OAuth2 force-refresh retry
    // if server rejects a non-expired access token).
    let session = match connect_and_auth_session(account, profile, &creds, ctx)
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
                                let reason = "账号授权已过期或凭据无效，请重新登录后继续同步"
                                    .to_owned();
                                let is_manual = ctx
                                    .manual_triggered_in_cycle
                                    .swap(false, Ordering::SeqCst);
                                let label =
                                    format_account_notification_label(account);
                                ctx.notifier.notify_failure(
                                    &ctx.service,
                                    &ctx.event_bus,
                                    &account.id,
                                    &label,
                                    SyncErrorKind::AuthExpired,
                                    &reason,
                                    is_manual,
                                );
                                ctx.resolve_all_pending_manual_syncs(
                                    &account.id,
                                    0,
                                    Some(&reason),
                                );
                                ctx.fail_pending_priority_syncs(
                                    &account.id,
                                    &reason,
                                );
                                let seed = ctx.next_jitter_seed(&account.id);
                                return fsm.apply(
                                    IdleFsmEvent::AuthExpired { reason },
                                    seed,
                                );
                            }
                            Err(err) => {
                                let (kind, reason) =
                                    classify_mail_error_zh(&err);
                                let is_manual = ctx
                                    .manual_triggered_in_cycle
                                    .swap(false, Ordering::SeqCst);
                                let label =
                                    format_account_notification_label(account);
                                ctx.notifier.notify_failure(
                                    &ctx.service,
                                    &ctx.event_bus,
                                    &account.id,
                                    &label,
                                    kind,
                                    &reason,
                                    is_manual,
                                );
                                ctx.resolve_all_pending_manual_syncs(
                                    &account.id,
                                    0,
                                    Some(&reason),
                                );
                                ctx.fail_pending_priority_syncs(
                                    &account.id,
                                    &reason,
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
                            "账号授权已过期或凭据无效，请重新登录后继续同步"
                                .to_owned();
                        let is_manual = ctx
                            .manual_triggered_in_cycle
                            .swap(false, Ordering::SeqCst);
                        let label = format_account_notification_label(account);
                        ctx.notifier.notify_failure(
                            &ctx.service,
                            &ctx.event_bus,
                            &account.id,
                            &label,
                            SyncErrorKind::AuthExpired,
                            &reason,
                            is_manual,
                        );
                        ctx.resolve_all_pending_manual_syncs(
                            &account.id,
                            0,
                            Some(&reason),
                        );
                        ctx.fail_pending_priority_syncs(&account.id, &reason);
                        let seed = ctx.next_jitter_seed(&account.id);
                        return fsm
                            .apply(IdleFsmEvent::AuthExpired { reason }, seed);
                    }
                    Err(err) => {
                        let (kind, reason) = classify_mail_error_zh(&err);
                        let is_manual = ctx
                            .manual_triggered_in_cycle
                            .swap(false, Ordering::SeqCst);
                        let label = format_account_notification_label(account);
                        ctx.notifier.notify_failure(
                            &ctx.service,
                            &ctx.event_bus,
                            &account.id,
                            &label,
                            kind,
                            &reason,
                            is_manual,
                        );
                        ctx.resolve_all_pending_manual_syncs(
                            &account.id,
                            0,
                            Some(&reason),
                        );
                        ctx.fail_pending_priority_syncs(&account.id, &reason);
                        let seed = ctx.next_jitter_seed(&account.id);
                        return fsm.apply(
                            IdleFsmEvent::TransientFailure { reason },
                            seed,
                        );
                    }
                }
            } else {
                let reason =
                    "邮箱账号或授权码验证失败，请核对账号凭据后重试".to_owned();
                let is_manual =
                    ctx.manual_triggered_in_cycle.swap(false, Ordering::SeqCst);
                let label = format_account_notification_label(account);
                ctx.notifier.notify_failure(
                    &ctx.service,
                    &ctx.event_bus,
                    &account.id,
                    &label,
                    SyncErrorKind::AuthExpired,
                    &reason,
                    is_manual,
                );
                ctx.resolve_all_pending_manual_syncs(
                    &account.id,
                    0,
                    Some(&reason),
                );
                ctx.fail_pending_priority_syncs(&account.id, &reason);
                let seed = ctx.next_jitter_seed(&account.id);
                return fsm.apply(IdleFsmEvent::AuthExpired { reason }, seed);
            }
        }
        Err(err) => {
            let (kind, reason) = classify_mail_error_zh(&err);
            let is_manual =
                ctx.manual_triggered_in_cycle.swap(false, Ordering::SeqCst);
            let label = format_account_notification_label(account);
            ctx.notifier.notify_failure(
                &ctx.service,
                &ctx.event_bus,
                &account.id,
                &label,
                kind,
                &reason,
                is_manual,
            );
            ctx.resolve_all_pending_manual_syncs(&account.id, 0, Some(&reason));
            ctx.fail_pending_priority_syncs(&account.id, &reason);
            let seed = ctx.next_jitter_seed(&account.id);
            return fsm.apply(IdleFsmEvent::TransientFailure { reason }, seed);
        }
    };
    let mut session_opt = Some(session);

    let seed = ctx.next_jitter_seed(&account.id);
    fsm.apply(IdleFsmEvent::Connected, seed);
    fsm.apply(IdleFsmEvent::Authenticated, seed);

    let mut idle_cfg = IdleEngineConfig::from_profile(profile)
        .with_folder(ctx.config.folder.clone())
        .with_io_timeout(ctx.config.io_timeout);
    if let Some(hb) = ctx.config.heartbeat_override {
        idle_cfg = idle_cfg.with_heartbeat_interval(hb);
    }

    // Connected loop: service priority secondary-folder pulls or progressive
    // INBOX sync (+ interruptible Phase 2 backfill) -> IDLE wait -> repeat
    // without dropping the connection or acquiring a 2nd permit.
    let mut last_sent_auto_sync: Option<Instant> = None;
    loop {
        if ctx.is_removed() {
            ctx.resolve_all_pending_manual_syncs(
                &account.id,
                0,
                Some("账号已删除，同步任务已中止"),
            );
            return fsm.apply(IdleFsmEvent::Shutdown, 0);
        }

        // Claim manual-sync waiters registered BEFORE this sync pass begins so
        // any request arriving mid-sync triggers a fresh pass right after.
        let in_flight_waiters = ctx.take_pending_manual_syncs(&account.id);
        let priority_req = ctx.pop_priority_request(&account.id);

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

        let active_folder_role =
            priority_req.as_ref().and_then(|req| req.folder_role);
        let sync_res: Result<(u32, String, Option<IdleFsmAction>), MailError> =
            if let Some(ref req) = priority_req
                && let Some(role) = req.folder_role
                && matches!(
                    role,
                    FolderRole::Sent
                        | FolderRole::Spam
                        | FolderRole::Archive
                        | FolderRole::Trash
                )
            {
                let page_res = run_secondary_folder_page(
                    &mut session_opt,
                    account,
                    profile,
                    &creds,
                    role,
                    req.fetch_older,
                    ctx,
                )
                .await;
                match page_res {
                    Ok((ingested, sync_ts)) => {
                        ctx.publish_folder_sync_event(
                            &account.id,
                            role,
                            FolderSyncPhase::Completed,
                            None,
                        );
                        // Switch back to INBOX and check watermark before IDLE.
                        match ensure_inbox_watermark_after_switch(
                            &mut session_opt,
                            account,
                            profile,
                            &creds,
                            fsm,
                            ctx,
                        )
                        .await
                        {
                            Ok((extra_ingested, extra_ts, extra_action)) => {
                                Ok((
                                    ingested.saturating_add(extra_ingested),
                                    extra_ts.unwrap_or(sync_ts),
                                    extra_action,
                                ))
                            }
                            Err(err) => Err(err),
                        }
                    }
                    Err(err) => {
                        let (_, reason) = classify_mail_error_zh(&err);
                        ctx.publish_folder_sync_event(
                            &account.id,
                            role,
                            FolderSyncPhase::Failed,
                            Some(reason),
                        );
                        Err(err)
                    }
                }
            } else {
                let res = run_inbox_sync_and_backfill(
                    &mut session_opt,
                    account,
                    profile,
                    &creds,
                    fsm,
                    ctx,
                )
                .await;
                if let Some(role) = active_folder_role {
                    match &res {
                        Ok((_, _, None)) => {
                            ctx.publish_folder_sync_event(
                                &account.id,
                                role,
                                FolderSyncPhase::Completed,
                                None,
                            );
                        }
                        Ok((_, _, Some(_))) => {
                            ctx.publish_folder_sync_event(
                                &account.id,
                                role,
                                FolderSyncPhase::Failed,
                                Some("邮箱同步已暂停，请稍后重试".to_owned()),
                            );
                        }
                        Err(err) => {
                            let (_, reason) = classify_mail_error_zh(err);
                            ctx.publish_folder_sync_event(
                                &account.id,
                                role,
                                FolderSyncPhase::Failed,
                                Some(reason),
                            );
                        }
                    }
                }
                res
            };

        match sync_res {
            Ok((ingested, sync_ts, preempt_action)) => {
                ctx.manual_triggered_in_cycle.store(false, Ordering::SeqCst);
                ctx.notifier.on_sync_completed(&account.id);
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
                if let Some(action) = preempt_action {
                    if let Some(mut s) = session_opt.take() {
                        let _ = s
                            .logout_with_timeout(BEST_EFFORT_LOGOUT_TIMEOUT)
                            .await;
                    }
                    return action;
                }
                // Best-effort automatic Sent sync after INBOX sync so outbound
                // replies appear in Gmail-style conversation threads.
                if ctx.config.auto_sync_sent
                    && !matches!(
                        active_folder_role,
                        Some(
                            FolderRole::Sent
                                | FolderRole::Spam
                                | FolderRole::Archive
                                | FolderRole::Trash
                        )
                    )
                    && last_sent_auto_sync.is_none_or(|prev| {
                        (ingested > 0
                            && prev.elapsed() >= Duration::from_mins(1))
                            || prev.elapsed() >= Duration::from_mins(5)
                    })
                {
                    if let Ok((sent_ingested, _)) = run_secondary_folder_page(
                        &mut session_opt,
                        account,
                        profile,
                        &creds,
                        FolderRole::Sent,
                        false,
                        ctx,
                    )
                    .await
                    {
                        last_sent_auto_sync = Some(Instant::now());
                        if sent_ingested > 0 {
                            ctx.publish_folder_sync_event(
                                &account.id,
                                FolderRole::Sent,
                                FolderSyncPhase::Completed,
                                None,
                            );
                        }
                    }
                    let _ = ensure_inbox_watermark_after_switch(
                        &mut session_opt,
                        account,
                        profile,
                        &creds,
                        fsm,
                        ctx,
                    )
                    .await;
                }
            }
            Err(MailError::AuthExpired(_)) => {
                if ctx.is_removed() {
                    if let Some(mut s) = session_opt.take() {
                        let _ = s
                            .logout_with_timeout(BEST_EFFORT_LOGOUT_TIMEOUT)
                            .await;
                    }
                    WorkerContext::resolve_waiters(
                        in_flight_waiters,
                        0,
                        Some("账号已删除"),
                    );
                    ctx.resolve_all_pending_manual_syncs(
                        &account.id,
                        0,
                        Some("账号已删除"),
                    );
                    ctx.fail_pending_priority_syncs(&account.id, "账号已删除");
                    let seed = ctx.next_jitter_seed(&account.id);
                    return fsm.apply(IdleFsmEvent::Shutdown, seed);
                }
                let reason =
                    "账号授权已过期或凭据无效，请重新登录后继续同步".to_owned();
                let is_manual =
                    ctx.manual_triggered_in_cycle.swap(false, Ordering::SeqCst);
                let label = format_account_notification_label(account);
                ctx.notifier.notify_failure(
                    &ctx.service,
                    &ctx.event_bus,
                    &account.id,
                    &label,
                    SyncErrorKind::AuthExpired,
                    &reason,
                    is_manual,
                );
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
                ctx.fail_pending_priority_syncs(&account.id, &reason);
                if let Some(mut s) = session_opt.take() {
                    let _ =
                        s.logout_with_timeout(BEST_EFFORT_LOGOUT_TIMEOUT).await;
                }
                let seed = ctx.next_jitter_seed(&account.id);
                return fsm.apply(IdleFsmEvent::AuthExpired { reason }, seed);
            }
            Err(err) => {
                if ctx.is_removed() {
                    if let Some(mut s) = session_opt.take() {
                        let _ = s
                            .logout_with_timeout(BEST_EFFORT_LOGOUT_TIMEOUT)
                            .await;
                    }
                    WorkerContext::resolve_waiters(
                        in_flight_waiters,
                        0,
                        Some("账号已删除"),
                    );
                    ctx.resolve_all_pending_manual_syncs(
                        &account.id,
                        0,
                        Some("账号已删除"),
                    );
                    ctx.fail_pending_priority_syncs(&account.id, "账号已删除");
                    let seed = ctx.next_jitter_seed(&account.id);
                    return fsm.apply(IdleFsmEvent::Shutdown, seed);
                }
                let (kind, reason) = classify_mail_error_zh(&err);
                let is_manual =
                    ctx.manual_triggered_in_cycle.swap(false, Ordering::SeqCst);
                let label = format_account_notification_label(account);
                ctx.notifier.notify_failure(
                    &ctx.service,
                    &ctx.event_bus,
                    &account.id,
                    &label,
                    kind,
                    &reason,
                    is_manual,
                );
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
                if let Some(mut s) = session_opt.take() {
                    let _ =
                        s.logout_with_timeout(BEST_EFFORT_LOGOUT_TIMEOUT).await;
                }
                let seed = ctx.next_jitter_seed(&account.id);
                return fsm
                    .apply(IdleFsmEvent::TransientFailure { reason }, seed);
            }
        }

        // If a manual/priority sync request arrived while the previous pass
        // was running, execute a fresh pass immediately before entering IDLE.
        if ctx.has_pending_manual_sync(&account.id)
            || ctx.has_priority_request(&account.id)
        {
            let seed = ctx.next_jitter_seed(&account.id);
            fsm.apply(IdleFsmEvent::ManualSyncRequested, seed);
            continue;
        }

        // Inner IDLE + HeartbeatRenew loop until push, manual sync, interrupt,
        // or connection loss.
        loop {
            if ctx.is_removed() {
                return fsm.apply(IdleFsmEvent::Shutdown, 0);
            }
            if ctx.has_pending_manual_sync(&account.id)
                || ctx.has_priority_request(&account.id)
            {
                let seed = ctx.next_jitter_seed(&account.id);
                fsm.apply(IdleFsmEvent::ManualSyncRequested, seed);
                break;
            }

            let Some(session) = session_opt.as_mut() else {
                let seed = ctx.next_jitter_seed(&account.id);
                return fsm.apply(
                    IdleFsmEvent::TransientFailure {
                        reason: "邮箱连接已断开，准备重新连接".to_owned(),
                    },
                    seed,
                );
            };
            let idle_res =
                wait_idle_with_signals(session, &idle_cfg, &account.id, ctx)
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
                }
                Ok(IdleWaitOutcome::ServerEndedIdle) => {
                    // Server ended IDLE cleanly; re-enter IDLE immediately.
                }
                Ok(IdleWaitOutcome::IdleUnsupported) => {
                    if let Some(mut s) = session_opt.take() {
                        let _ = s
                            .logout_with_timeout(BEST_EFFORT_LOGOUT_TIMEOUT)
                            .await;
                    }
                    let seed = ctx.next_jitter_seed(&account.id);
                    return fsm.apply(IdleFsmEvent::IdleUnsupported, seed);
                }
                Ok(IdleWaitOutcome::ServerBye(_)) => {
                    let seed = ctx.next_jitter_seed(&account.id);
                    return fsm.apply(
                        IdleFsmEvent::TransientFailure {
                            reason: "邮箱服务器主动断开连接，正在重试"
                                .to_owned(),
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
                    let seed = ctx.next_jitter_seed(&account.id);
                    return fsm.apply(IdleFsmEvent::SystemSleep, seed);
                }
                Ok(IdleWaitOutcome::Interrupted(
                    IdleInterrupt::Wake | IdleInterrupt::NetworkChanged,
                )) => {
                    let seed = ctx.next_jitter_seed(&account.id);
                    return fsm.apply(IdleFsmEvent::SystemWake, seed);
                }
                Ok(IdleWaitOutcome::Interrupted(IdleInterrupt::Shutdown)) => {
                    return fsm.apply(IdleFsmEvent::Shutdown, 0);
                }
                Err(err) => {
                    let (_, reason) = classify_mail_error_zh(&err);
                    let seed = ctx.next_jitter_seed(&account.id);
                    return fsm.apply(
                        IdleFsmEvent::TransientFailure { reason },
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

const fn canonical_role_from_core(role: FolderRole) -> CanonicalFolderRole {
    match role {
        FolderRole::Inbox => CanonicalFolderRole::Inbox,
        FolderRole::Sent => CanonicalFolderRole::Sent,
        FolderRole::Drafts => CanonicalFolderRole::Drafts,
        FolderRole::Trash => CanonicalFolderRole::Trash,
        FolderRole::Spam => CanonicalFolderRole::Spam,
        FolderRole::Archive => CanonicalFolderRole::Archive,
    }
}

fn is_gmail_all_mail_folder(folder: &str) -> bool {
    let decoded = decode_mutf7_lossy(folder.trim());
    let lower = decoded.trim().to_ascii_lowercase();
    let leaf = lower
        .rsplit(['/', '.'])
        .next()
        .map_or(lower.as_str(), str::trim);
    matches!(
        lower.as_str(),
        "[gmail]/all mail"
            | "[google mail]/all mail"
            | "[gmail]/所有邮件"
            | "[google mail]/所有邮件"
            | "all mail"
            | "所有邮件"
            | "所有郵件"
    ) || matches!(
        leaf,
        "all mail"
            | "所有邮件"
            | "所有郵件"
            | "alle nachrichten"
            | "tous les messages"
            | "tutti i messaggi"
            | "todos"
    )
}

fn active_session(
    session_opt: &mut Option<ImapSession<Box<dyn AsyncImapStream>>>,
) -> Result<&mut ImapSession<Box<dyn AsyncImapStream>>, MailError> {
    session_opt.as_mut().ok_or_else(|| {
        MailError::Transport("IMAP session unavailable".to_owned())
    })
}

async fn ensure_connected_and_selected(
    session_opt: &mut Option<ImapSession<Box<dyn AsyncImapStream>>>,
    folder: &str,
    account: &AccountSyncRecord,
    profile: &'static ProviderProfile,
    creds: &ImapCredentials,
    ctx: &WorkerContext,
) -> Result<tuulik_mail::SelectedMailbox, MailError> {
    if session_opt.is_none() {
        let s = connect_and_auth_session(account, profile, creds, ctx).await?;
        *session_opt = Some(s);
    }
    let session = session_opt.as_mut().ok_or_else(|| {
        MailError::Transport("IMAP session unavailable".to_owned())
    })?;
    session.select_folder(folder, false).await
}

fn poll_nonblocking_interrupt(
    account_id: &str,
    fsm: &mut IdleStateMachine,
    ctx: &mut WorkerContext,
) -> Option<IdleFsmAction> {
    if ctx.is_removed() {
        return Some(fsm.apply(IdleFsmEvent::Shutdown, 0));
    }
    if ctx.has_priority_request(account_id)
        || ctx.has_pending_manual_sync(account_id)
    {
        return None;
    }
    loop {
        match ctx.signal_rx.try_recv() {
            Ok(SupervisorSignal::Shutdown)
            | Err(broadcast::error::TryRecvError::Closed) => {
                return Some(fsm.apply(IdleFsmEvent::Shutdown, 0));
            }
            Ok(
                SupervisorSignal::SystemSleep | SupervisorSignal::NetworkDown,
            ) => {
                let seed = ctx.next_jitter_seed(account_id);
                return Some(fsm.apply(IdleFsmEvent::SystemSleep, seed));
            }
            Ok(SupervisorSignal::SystemWake) => {
                let seed = ctx.next_jitter_seed(account_id);
                return Some(fsm.apply(IdleFsmEvent::SystemWake, seed));
            }
            Ok(_) => {}
            Err(
                broadcast::error::TryRecvError::Empty
                | broadcast::error::TryRecvError::Lagged(_),
            ) => return None,
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal sync slice helper passes session, checkpoint, and batch state explicitly"
)]
async fn fetch_slice_with_recovery(
    session_opt: &mut Option<ImapSession<Box<dyn AsyncImapStream>>>,
    folder: &str,
    initial_uids: Vec<u32>,
    initial_degraded: bool,
    use_gmail: bool,
    initial_modseq: Option<u64>,
    since_modseq: Option<u64>,
    account: &AccountSyncRecord,
    profile: &'static ProviderProfile,
    creds: &ImapCredentials,
    ctx: &WorkerContext,
) -> Result<(Vec<FetchedEnvelope>, Option<u64>), MailError> {
    let mut stack: Vec<(Vec<u32>, bool)> =
        vec![(initial_uids, initial_degraded)];
    let mut all_envelopes = Vec::new();
    let mut max_modseq = initial_modseq;

    while let Some((uids, degraded)) = stack.pop() {
        if ctx.is_removed() {
            return Err(MailError::Transport("账号已删除".to_owned()));
        }
        if uids.is_empty() {
            continue;
        }
        if degraded {
            for uid in uids {
                if session_opt.is_none() {
                    let _ = ensure_connected_and_selected(
                        session_opt,
                        folder,
                        account,
                        profile,
                        creds,
                        ctx,
                    )
                    .await?;
                }
                let raw = active_session(session_opt)?
                    .fetch_degraded_raw_uid(uid, use_gmail, max_modseq)
                    .await?;
                let charset = profile.fallback_charset;
                let (envs, next_mod) = tokio::task::spawn_blocking(move || {
                    parse_raw_fetch_batch(
                        &raw,
                        charset,
                        Some(parse_cn_tolerant_message),
                        true,
                    )
                })
                .await
                .map_err(|e| {
                    MailError::Transport(format!("parse task failed: {e}"))
                })?;
                if let Some(m) = next_mod {
                    max_modseq = Some(max_modseq.map_or(m, |p| p.max(m)));
                }
                all_envelopes.extend(envs);
            }
            continue;
        }

        if session_opt.is_none() {
            let _ = ensure_connected_and_selected(
                session_opt,
                folder,
                account,
                profile,
                creds,
                ctx,
            )
            .await?;
        }
        let session = active_session(session_opt)?;
        match session
            .fetch_raw_slice(&uids, use_gmail, max_modseq, since_modseq)
            .await
        {
            Ok(raw) => {
                let charset = profile.fallback_charset;
                let (envs, next_mod) = tokio::task::spawn_blocking(move || {
                    parse_raw_fetch_batch(
                        &raw,
                        charset,
                        Some(parse_cn_tolerant_message),
                        false,
                    )
                })
                .await
                .map_err(|e| {
                    MailError::Transport(format!("parse task failed: {e}"))
                })?;
                if let Some(m) = next_mod {
                    max_modseq = Some(max_modseq.map_or(m, |p| p.max(m)));
                }
                all_envelopes.extend(envs);
            }
            Err(err) if is_literal_budget_exceeded(&err) => {
                // Stream framing is tainted once literal pre-allocation aborts;
                // drop the socket cleanly, reconnect under the same permit, and
                // bisect (or degrade single UID).
                drop(session_opt.take());
                let _ = ensure_connected_and_selected(
                    session_opt,
                    folder,
                    account,
                    profile,
                    creds,
                    ctx,
                )
                .await?;
                if uids.len() > 1 {
                    let mid = uids.len() / 2;
                    let (left, right) = uids.split_at(mid);
                    // Push right first so LIFO pop preserves descending order.
                    stack.push((right.to_vec(), false));
                    stack.push((left.to_vec(), false));
                } else {
                    stack.push((uids, true));
                }
            }
            Err(err) => return Err(err),
        }
    }

    Ok((all_envelopes, max_modseq))
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal sync slice helper passes session, checkpoint, and batch state explicitly"
)]
async fn persist_and_publish_slice(
    account: &AccountSyncRecord,
    folder_name: &str,
    explicit_role: Option<FolderRole>,
    uid_validity: Option<u32>,
    uid_validity_reset: bool,
    highest_modseq: Option<u64>,
    last_seen_uid: u32,
    initial_sync_completed: bool,
    backfill_oldest_uid: Option<u32>,
    backfill_target_uid: Option<u32>,
    is_backfill: bool,
    newly_arrived: &[FetchedEnvelope],
    all_envelopes: Vec<FetchedEnvelope>,
    ctx: &WorkerContext,
) -> Result<(u32, String), MailError> {
    let now_secs = unix_now_secs();
    let batch = SyncBatch {
        next_checkpoint: SyncCheckpoint {
            folder: folder_name.to_owned(),
            uid_validity,
            highest_modseq,
            last_seen_uid,
            initial_sync_completed,
            backfill_oldest_uid,
            backfill_target_uid,
        },
        messages: all_envelopes,
        expunged_uids: Vec::new(),
        uid_validity_reset,
        is_backfill,
    };

    let persist_service = ctx.service.clone();
    let persist_acc_id = account.id.clone();
    let check_folder = folder_name.to_owned();
    let candidate_uids: Vec<u32> =
        if !newly_arrived.is_empty() && !uid_validity_reset {
            newly_arrived
                .iter()
                .map(|e| e.remote_uid)
                .filter(|&u| u > 0)
                .collect()
        } else {
            Vec::new()
        };
    let (ingested, sync_ts, existing_uids) =
        tokio::task::spawn_blocking(move || {
            let existing_uids = if candidate_uids.is_empty() {
                std::collections::HashSet::new()
            } else {
                persist_service.list_existing_uids_in_folder(
                    &persist_acc_id,
                    &check_folder,
                    &candidate_uids,
                )?
            };
            let (ingested, sync_ts) = persist_sync_batch_with_role(
                &persist_service,
                &persist_acc_id,
                &batch,
                explicit_role,
            )?;
            Ok::<_, tuulik_core::CoreError>((ingested, sync_ts, existing_uids))
        })
        .await
        .map_err(|err| {
            MailError::Transport(format!("persist batch task failed: {err}"))
        })?
        .map_err(MailError::from)?;

    let effective_newly_arrived: Vec<FetchedEnvelope> = newly_arrived
        .iter()
        .filter(|e| !existing_uids.contains(&e.remote_uid))
        .cloned()
        .collect();

    if explicit_role != Some(FolderRole::Sent)
        && (!effective_newly_arrived.is_empty() || uid_validity_reset)
    {
        let mut event = NewMailEvent::from_new_envelopes(
            &account.id,
            folder_name,
            &effective_newly_arrived,
            0,
            uid_validity_reset,
            now_secs,
        );
        event.is_backfill = is_backfill;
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
        let _ = tokio::task::spawn_blocking(move || {
            let _ = evt_service.record_mail_event(&record);
        })
        .await;
        ctx.event_bus.publish(DaemonEvent::MailArrived(event));
    }

    Ok((ingested, sync_ts))
}

#[derive(Clone, Copy, Debug)]
enum SliceCheckpointMode {
    /// Progressive Phase 1 / Phase 2 on `INBOX`: updates `last_seen_uid` and
    /// `oldest_uid` per persisted slice.
    Progressive {
        complete_on_last: bool,
        clear_target_on_complete: bool,
    },
    /// Multi-slice incremental or secondary pagination: holds `last_seen_uid`
    /// at the pre-batch value until the final slice succeeds, prevents resetting
    /// `initial_sync_completed` to `false` when already complete, and keeps
    /// `has_more_remote` conservative until the last slice commits.
    TransactionalBatch {
        already_completed: bool,
        final_target_anchor: Option<u32>,
    },
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal sync slice helper passes session, checkpoint, and batch state explicitly"
)]
async fn execute_planned_slices(
    session_opt: &mut Option<ImapSession<Box<dyn AsyncImapStream>>>,
    folder: &str,
    explicit_role: Option<FolderRole>,
    probed_desc: &[ProbedUidInfo],
    use_gmail: bool,
    uid_validity: Option<u32>,
    initial_uid_validity_reset: bool,
    mut max_modseq: Option<u64>,
    since_modseq: Option<u64>,
    mut max_uid: u32,
    mut oldest_uid: Option<u32>,
    target_uid_anchor: Option<u32>,
    checkpoint_mode: SliceCheckpointMode,
    is_backfill: bool,
    filter_gt_uid: Option<u32>,
    notify_gt_uid: Option<u32>,
    account: &AccountSyncRecord,
    profile: &'static ProviderProfile,
    creds: &ImapCredentials,
    mut fsm_opt: Option<&mut IdleStateMachine>,
    ctx: &mut WorkerContext,
) -> Result<
    (
        u32,
        Option<String>,
        Option<IdleFsmAction>,
        u32,
        Option<u32>,
        Option<u64>,
    ),
    MailError,
> {
    let pre_batch_max_uid = max_uid;
    let plans = plan_byte_packed_slices(probed_desc);
    let total_plans = plans.len();
    let mut total_ingested = 0_u32;
    let mut last_sync_ts = None;
    let mut reset_pending = initial_uid_validity_reset;

    for (idx, plan) in plans.into_iter().enumerate() {
        if let Some(fsm) = fsm_opt.as_deref_mut()
            && is_backfill
        {
            tokio::task::yield_now().await;
            if let Some(action) =
                poll_nonblocking_interrupt(&account.id, fsm, ctx)
            {
                return Ok((
                    total_ingested,
                    last_sync_ts,
                    Some(action),
                    max_uid,
                    oldest_uid,
                    max_modseq,
                ));
            }
            if ctx.has_priority_request(&account.id)
                || ctx.has_pending_manual_sync(&account.id)
            {
                return Ok((
                    total_ingested,
                    last_sync_ts,
                    None,
                    max_uid,
                    oldest_uid,
                    max_modseq,
                ));
            }
        }

        let (slice_uids, degraded) = match plan {
            FetchSlicePlan::Packed(u) => (u, false),
            FetchSlicePlan::Degraded(u) => (vec![u], true),
        };
        let slice_min_uid = slice_uids.iter().copied().min();
        let (mut envelopes, next_mod) = fetch_slice_with_recovery(
            session_opt,
            folder,
            slice_uids,
            degraded,
            use_gmail,
            max_modseq,
            since_modseq,
            account,
            profile,
            creds,
            ctx,
        )
        .await?;
        max_modseq = next_mod;

        if let Some(floor_exclusive) = filter_gt_uid
            && !reset_pending
        {
            envelopes.retain(|e| e.remote_uid > floor_exclusive);
        }

        let newly_arrived: Vec<FetchedEnvelope> = envelopes
            .iter()
            .filter(|e| {
                reset_pending
                    || notify_gt_uid.is_none_or(|prev| e.remote_uid > prev)
            })
            .cloned()
            .collect();

        for env in &envelopes {
            max_uid = max_uid.max(env.remote_uid);
        }
        if let Some(min_u) = slice_min_uid {
            oldest_uid = Some(oldest_uid.map_or(min_u, |prev| prev.min(min_u)));
        }

        let is_last = idx + 1 == total_plans;
        let (persisted_max_uid, init_done, slice_target) = match checkpoint_mode
        {
            SliceCheckpointMode::Progressive {
                complete_on_last,
                clear_target_on_complete,
            } => {
                let done = complete_on_last && is_last;
                let tgt = if done && clear_target_on_complete {
                    Some(0)
                } else {
                    target_uid_anchor
                };
                (max_uid, done, tgt)
            }
            SliceCheckpointMode::TransactionalBatch {
                already_completed,
                final_target_anchor,
            } => {
                let done = already_completed || is_last;
                let persisted_max =
                    if is_last { max_uid } else { pre_batch_max_uid };
                let tgt = if is_last {
                    final_target_anchor
                } else if final_target_anchor == Some(0) {
                    Some(1)
                } else {
                    final_target_anchor.or(target_uid_anchor)
                };
                (persisted_max, done, tgt)
            }
        };
        let (ingested, sync_ts) = persist_and_publish_slice(
            account,
            folder,
            explicit_role,
            uid_validity,
            reset_pending,
            max_modseq,
            persisted_max_uid,
            init_done,
            oldest_uid,
            slice_target,
            is_backfill,
            &newly_arrived,
            envelopes,
            ctx,
        )
        .await?;
        reset_pending = false;
        total_ingested = total_ingested.saturating_add(ingested);
        last_sync_ts = Some(sync_ts);
    }

    Ok((
        total_ingested,
        last_sync_ts,
        None,
        max_uid,
        oldest_uid,
        max_modseq,
    ))
}

async fn run_inbox_sync_and_backfill(
    session_opt: &mut Option<ImapSession<Box<dyn AsyncImapStream>>>,
    account: &AccountSyncRecord,
    profile: &'static ProviderProfile,
    creds: &ImapCredentials,
    fsm: &mut IdleStateMachine,
    ctx: &mut WorkerContext,
) -> Result<(u32, String, Option<IdleFsmAction>), MailError> {
    let folder = ctx.config.folder.clone();
    let selected = {
        let session = session_opt.as_mut().ok_or_else(|| {
            MailError::Transport("IMAP session unavailable".to_owned())
        })?;
        session.select_folder(&folder, false).await?
    };

    let cp_service = ctx.service.clone();
    let cp_acc_id = account.id.clone();
    let cp_folder = folder.clone();
    let saved_cp = tokio::task::spawn_blocking(move || {
        cp_service.get_sync_checkpoint(&cp_acc_id, &cp_folder)
    })
    .await
    .map_err(|err| {
        MailError::Transport(format!("checkpoint query task failed: {err}"))
    })?
    .map_err(MailError::from)?;

    let uid_validity_reset = matches!(
        (
            saved_cp.as_ref().and_then(|c| c.uid_validity),
            selected.uid_validity
        ),
        (Some(old), Some(new)) if old != new
    );
    let initial_completed = !uid_validity_reset
        && saved_cp.as_ref().is_some_and(|c| c.initial_sync_completed);
    let effective_last_uid = if uid_validity_reset {
        0
    } else {
        saved_cp.as_ref().map_or(0, |c| c.last_seen_uid)
    };
    let effective_modseq = if uid_validity_reset {
        None
    } else {
        saved_cp.as_ref().and_then(|c| c.highest_modseq)
    };
    let mut oldest_uid = if uid_validity_reset {
        None
    } else {
        saved_cp.as_ref().and_then(|c| c.backfill_oldest_uid)
    };
    let mut target_uid_anchor = if uid_validity_reset {
        None
    } else {
        saved_cp.as_ref().and_then(|c| c.backfill_target_uid)
    };

    let Some(session) = session_opt.as_mut() else {
        return Err(MailError::Transport(
            "IMAP session missing after folder select".to_owned(),
        ));
    };
    let use_condstore =
        session.has_capability("CONDSTORE") && effective_modseq.is_some();
    let use_gmail =
        profile.use_gmail_extensions && session.has_capability("X-GM-EXT-1");
    let uid_validity = selected
        .uid_validity
        .or_else(|| saved_cp.as_ref().and_then(|c| c.uid_validity));

    // `already_caught_up` MUST require `initial_sync_completed == true` when
    // `selected.exists > 0` so disconnect/resume never short-circuits!
    let already_caught_up = if selected.exists == 0 {
        true
    } else if !initial_completed || effective_last_uid == 0 {
        false
    } else if use_condstore {
        selected.highest_modseq.is_some()
            && selected.highest_modseq == effective_modseq
            && selected.uid_next.is_some_and(|next| {
                next <= effective_last_uid.saturating_add(1)
            })
    } else {
        selected
            .uid_next
            .is_some_and(|next| next <= effective_last_uid.saturating_add(1))
    };

    if selected.exists == 0 {
        let (_, sync_ts) = persist_and_publish_slice(
            account,
            &folder,
            Some(FolderRole::Inbox),
            uid_validity,
            uid_validity_reset,
            selected.highest_modseq.or(effective_modseq),
            0,
            true,
            None,
            Some(0),
            false,
            &[],
            Vec::new(),
            ctx,
        )
        .await?;
        return Ok((0, sync_ts, None));
    }

    let mut total_ingested = 0_u32;
    let mut max_uid = effective_last_uid;
    let mut max_modseq = selected.highest_modseq.or(effective_modseq);
    let mut last_sync_ts = None;

    if already_caught_up {
        let (_, sync_ts) = persist_and_publish_slice(
            account,
            &folder,
            Some(FolderRole::Inbox),
            uid_validity,
            uid_validity_reset,
            max_modseq,
            max_uid,
            true,
            oldest_uid,
            target_uid_anchor,
            false,
            &[],
            Vec::new(),
            ctx,
        )
        .await?;
        return Ok((0, sync_ts, None));
    }

    if initial_completed && effective_last_uid > 0 {
        // Incremental catch-up on INBOX.
        let range_start = if use_condstore {
            1
        } else {
            effective_last_uid.saturating_add(1)
        };
        let search_uids = {
            let s = active_session(session_opt)?;
            if let (true, Some(modseq)) = (use_condstore, effective_modseq) {
                s.uid_search_modseq(modseq.saturating_add(1)).await?
            } else {
                s.uid_search_from(range_start).await?
            }
        };
        let delta_uids: Vec<u32> = if let Some(mut uids) = search_uids {
            if !use_condstore {
                uids.retain(|&u| u > effective_last_uid);
            }
            uids
        } else {
            // Bounded tail check when UID SEARCH unsupported/oversized.
            let mut uids = active_session(session_opt)?
                .discover_tail_uids(selected.exists, INITIAL_TAIL_UID_LIMIT)
                .await?;
            uids.retain(|&u| u > effective_last_uid);
            uids
        };

        if !delta_uids.is_empty() {
            let mut probed = active_session(session_opt)?
                .probe_uids_metadata(&delta_uids, use_gmail)
                .await?;
            if probed.is_empty() {
                probed = delta_uids
                    .iter()
                    .map(|&uid| ProbedUidInfo {
                        uid,
                        rfc822_size: 0,
                        internal_date_epoch: None,
                        gmail_labels: Vec::new(),
                        remote_msg_id: None,
                    })
                    .collect();
            }
            probed.sort_by_key(|item| std::cmp::Reverse(item.uid));
            let since_modseq = if use_condstore {
                effective_modseq
            } else {
                None
            };
            let filter_gt = if use_condstore {
                None
            } else {
                Some(effective_last_uid)
            };
            let notify_gt = Some(effective_last_uid);
            let (ing, ts_opt, _act, _nxt_max, _nxt_old, _nxt_mod) =
                execute_planned_slices(
                    session_opt,
                    &folder,
                    Some(FolderRole::Inbox),
                    &probed,
                    use_gmail,
                    uid_validity,
                    uid_validity_reset,
                    max_modseq,
                    since_modseq,
                    max_uid,
                    oldest_uid,
                    target_uid_anchor,
                    SliceCheckpointMode::TransactionalBatch {
                        already_completed: true,
                        final_target_anchor: target_uid_anchor,
                    },
                    false,
                    filter_gt,
                    notify_gt,
                    account,
                    profile,
                    creds,
                    None,
                    ctx,
                )
                .await?;
            total_ingested = total_ingested.saturating_add(ing);
            last_sync_ts = ts_opt;
        }
    } else {
        // Phase 1: bounded tail `FETCH <max(1, exists - 299)>:* (UID)` + first 50 descending.
        let tail_uids = active_session(session_opt)?
            .discover_tail_uids(selected.exists, INITIAL_TAIL_UID_LIMIT)
            .await?;

        if tail_uids.is_empty() {
            let (_, sync_ts) = persist_and_publish_slice(
                account,
                &folder,
                Some(FolderRole::Inbox),
                uid_validity,
                uid_validity_reset,
                max_modseq,
                max_uid,
                true,
                oldest_uid,
                Some(0),
                false,
                &[],
                Vec::new(),
                ctx,
            )
            .await?;
            return Ok((0, sync_ts, None));
        }

        let mut tail_desc = tail_uids.clone();
        tail_desc.sort_unstable_by(|a, b| b.cmp(a));
        tail_desc.dedup();

        let tail_start_uid = tail_desc.iter().copied().min().unwrap_or(0);
        let computed_target = if tail_desc.len() <= FIRST_SCREEN_UID_LIMIT {
            0
        } else {
            tail_start_uid
        };
        target_uid_anchor = Some(computed_target);

        let first_screen_all: Vec<u32> = tail_desc
            .iter()
            .copied()
            .take(FIRST_SCREEN_UID_LIMIT)
            .collect();
        // On resume, avoid redundant re-fetch of UIDs strictly between
        // oldest_uid..=effective_last_uid while still catching any new arrivals
        // above effective_last_uid or older missing tail UIDs.
        let first_screen_pending: Vec<u32> = first_screen_all
            .iter()
            .copied()
            .filter(|&u| {
                effective_last_uid == 0
                    || u > effective_last_uid
                    || oldest_uid.is_some_and(|old| u < old)
            })
            .collect();

        if !first_screen_pending.is_empty() {
            let mut probed = active_session(session_opt)?
                .probe_uids_metadata(&first_screen_pending, use_gmail)
                .await?;
            if probed.is_empty() {
                probed = first_screen_pending
                    .iter()
                    .map(|&uid| ProbedUidInfo {
                        uid,
                        rfc822_size: 0,
                        internal_date_epoch: None,
                        gmail_labels: Vec::new(),
                        remote_msg_id: None,
                    })
                    .collect();
            }
            probed.sort_by_key(|item| std::cmp::Reverse(item.uid));
            let no_phase2 = computed_target == 0;
            let (ing, ts_opt, _act, nxt_max, nxt_old, nxt_mod) =
                execute_planned_slices(
                    session_opt,
                    &folder,
                    Some(FolderRole::Inbox),
                    &probed,
                    use_gmail,
                    uid_validity,
                    uid_validity_reset,
                    max_modseq,
                    None,
                    max_uid,
                    oldest_uid,
                    target_uid_anchor,
                    SliceCheckpointMode::Progressive {
                        complete_on_last: no_phase2,
                        clear_target_on_complete: false,
                    },
                    false,
                    None,
                    None,
                    account,
                    profile,
                    creds,
                    None,
                    ctx,
                )
                .await?;
            total_ingested = total_ingested.saturating_add(ing);
            last_sync_ts = ts_opt;
            max_uid = nxt_max;
            oldest_uid = nxt_old;
            max_modseq = nxt_mod;
        }

        // Phase 2: background 30d bounded backfill (`backfill_target_uid .. backfill_oldest_uid - 1`).
        if let (Some(target), Some(oldest)) = (target_uid_anchor, oldest_uid)
            && target > 0
            && oldest > 1
            && target < oldest
        {
            if let Some(action) =
                poll_nonblocking_interrupt(&account.id, fsm, ctx)
            {
                return Ok((
                    total_ingested,
                    last_sync_ts.unwrap_or_else(|| {
                        crate::sync_runner::format_unix_rfc3339(unix_now_secs())
                    }),
                    Some(action),
                ));
            }
            if !ctx.has_priority_request(&account.id)
                && !ctx.has_pending_manual_sync(&account.id)
            {
                let range_end = oldest - 1;
                let mut bf_probed = active_session(session_opt)?
                    .probe_uid_colon_range_metadata(
                        target, range_end, use_gmail,
                    )
                    .await?;
                if bf_probed.is_empty() {
                    bf_probed = tail_uids
                        .iter()
                        .copied()
                        .filter(|&u| u >= target && u <= range_end)
                        .map(|uid| ProbedUidInfo {
                            uid,
                            rfc822_size: 0,
                            internal_date_epoch: None,
                            gmail_labels: Vec::new(),
                            remote_msg_id: None,
                        })
                        .collect();
                }
                bf_probed.sort_by_key(|item| std::cmp::Reverse(item.uid));
                let cutoff_epoch = unix_now_secs() - BACKFILL_WINDOW_SECS;
                let mut within_window = Vec::new();
                for item in bf_probed {
                    if let Some(ep) = item.internal_date_epoch
                        && ep < cutoff_epoch
                    {
                        break;
                    }
                    within_window.push(item);
                }

                if within_window.is_empty() {
                    let (_, ts) = persist_and_publish_slice(
                        account,
                        &folder,
                        Some(FolderRole::Inbox),
                        uid_validity,
                        false,
                        max_modseq,
                        max_uid,
                        true,
                        oldest_uid,
                        Some(0),
                        true,
                        &[],
                        Vec::new(),
                        ctx,
                    )
                    .await?;
                    last_sync_ts = Some(ts);
                } else {
                    let (
                        ing,
                        ts_opt,
                        preempt_action,
                        _nxt_max,
                        _nxt_old,
                        _nxt_mod,
                    ) = execute_planned_slices(
                        session_opt,
                        &folder,
                        Some(FolderRole::Inbox),
                        &within_window,
                        use_gmail,
                        uid_validity,
                        false,
                        max_modseq,
                        None,
                        max_uid,
                        oldest_uid,
                        Some(target),
                        SliceCheckpointMode::Progressive {
                            complete_on_last: true,
                            clear_target_on_complete: true,
                        },
                        true,
                        None,
                        None,
                        account,
                        profile,
                        creds,
                        Some(fsm),
                        ctx,
                    )
                    .await?;
                    total_ingested = total_ingested.saturating_add(ing);
                    if ts_opt.is_some() {
                        last_sync_ts = ts_opt;
                    }
                    if let Some(action) = preempt_action {
                        return Ok((
                            total_ingested,
                            last_sync_ts.unwrap_or_else(|| {
                                crate::sync_runner::format_unix_rfc3339(
                                    unix_now_secs(),
                                )
                            }),
                            Some(action),
                        ));
                    }
                }
            }
        } else {
            // <= 50 messages or already reached anchor -> ensure initial_sync_completed = true
            let (_, ts) = persist_and_publish_slice(
                account,
                &folder,
                Some(FolderRole::Inbox),
                uid_validity,
                false,
                max_modseq,
                max_uid,
                true,
                oldest_uid,
                Some(0),
                false,
                &[],
                Vec::new(),
                ctx,
            )
            .await?;
            if last_sync_ts.is_none() {
                last_sync_ts = Some(ts);
            }
        }
    }

    let sync_ts = last_sync_ts.unwrap_or_else(|| {
        crate::sync_runner::format_unix_rfc3339(unix_now_secs())
    });
    Ok((total_ingested, sync_ts, None))
}

async fn run_secondary_folder_page(
    session_opt: &mut Option<ImapSession<Box<dyn AsyncImapStream>>>,
    account: &AccountSyncRecord,
    profile: &'static ProviderProfile,
    creds: &ImapCredentials,
    target_role: FolderRole,
    fetch_older: bool,
    ctx: &mut WorkerContext,
) -> Result<(u32, String), MailError> {
    let want_canonical = canonical_role_from_core(target_role);
    let folders = session_opt
        .as_mut()
        .ok_or_else(|| {
            MailError::Transport("IMAP session unavailable".to_owned())
        })?
        .list_folders(profile, decode_mutf7_lossy)
        .await?;

    let Some(discovered) = folders
        .into_iter()
        .find(|f| f.selectable && f.role == want_canonical)
    else {
        let sentinel_folder = format!("__absent__:{}", target_role.as_str());
        return persist_and_publish_slice(
            account,
            &sentinel_folder,
            Some(target_role),
            None,
            false,
            None,
            0,
            true,
            None,
            Some(0),
            false,
            &[],
            Vec::new(),
            ctx,
        )
        .await;
    };
    let remote_folder = discovered.remote_name_raw;

    let selected = active_session(session_opt)?
        .select_folder(&remote_folder, false)
        .await?;

    let cp_service = ctx.service.clone();
    let cp_acc = account.id.clone();
    let cp_fld = remote_folder.clone();
    let saved_cp = tokio::task::spawn_blocking(move || {
        cp_service.get_sync_checkpoint(&cp_acc, &cp_fld)
    })
    .await
    .map_err(|err| {
        MailError::Transport(format!("checkpoint query task failed: {err}"))
    })?
    .map_err(MailError::from)?;

    let uid_validity_reset = matches!(
        (
            saved_cp.as_ref().and_then(|c| c.uid_validity),
            selected.uid_validity
        ),
        (Some(old), Some(new)) if old != new
    );
    let uid_validity = selected
        .uid_validity
        .or_else(|| saved_cp.as_ref().and_then(|c| c.uid_validity));
    let max_uid = if uid_validity_reset {
        0
    } else {
        saved_cp.as_ref().map_or(0, |c| c.last_seen_uid)
    };
    let oldest_uid = if uid_validity_reset {
        None
    } else {
        saved_cp.as_ref().and_then(|c| c.backfill_oldest_uid)
    };
    let initial_completed = !uid_validity_reset
        && saved_cp.as_ref().is_some_and(|c| c.initial_sync_completed);

    let session = active_session(session_opt)?;
    let use_gmail =
        profile.use_gmail_extensions && session.has_capability("X-GM-EXT-1");
    let is_all_mail = use_gmail
        && (target_role == FolderRole::Archive
            || is_gmail_all_mail_folder(&discovered.display_name)
            || is_gmail_all_mail_folder(&remote_folder));

    if selected.exists == 0 {
        return persist_and_publish_slice(
            account,
            &remote_folder,
            Some(target_role),
            uid_validity,
            uid_validity_reset,
            selected.highest_modseq,
            max_uid,
            true,
            None,
            Some(0),
            true,
            &[],
            Vec::new(),
            ctx,
        )
        .await;
    }

    let (page_uids, has_more_possible): (Vec<u32>, bool) = if !initial_completed
        || uid_validity_reset
    {
        let mut tail = session
            .discover_tail_uids(selected.exists, INITIAL_TAIL_UID_LIMIT)
            .await?;
        tail.sort_unstable_by(|a, b| b.cmp(a));
        tail.dedup();
        let more = selected.exists as usize > SECONDARY_PAGE_SIZE
            || tail.len() > SECONDARY_PAGE_SIZE;
        tail.truncate(SECONDARY_PAGE_SIZE);
        (tail, more)
    } else if fetch_older {
        let before = oldest_uid.unwrap_or(0);
        if before <= 1 {
            return persist_and_publish_slice(
                account,
                &remote_folder,
                Some(target_role),
                uid_validity,
                false,
                selected.highest_modseq,
                max_uid,
                true,
                oldest_uid,
                Some(0),
                true,
                &[],
                Vec::new(),
                ctx,
            )
            .await;
        }
        let mut older = session
            .discover_uids_before(before, 1, SECONDARY_PAGE_SIZE + 1)
            .await?;
        older.sort_unstable_by(|a, b| b.cmp(a));
        older.dedup();
        let more = older.len() > SECONDARY_PAGE_SIZE;
        older.truncate(SECONDARY_PAGE_SIZE);
        (older, more)
    } else {
        let start = max_uid.saturating_add(1);
        let mut newer = if let Some(mut u) =
            session.uid_search_from(start).await?
        {
            u.retain(|&id| id > max_uid);
            u
        } else {
            let mut u = session
                .discover_tail_uids(selected.exists, SECONDARY_PAGE_SIZE as u32)
                .await?;
            u.retain(|&id| id > max_uid);
            u
        };
        newer.sort_unstable_by(|a, b| b.cmp(a));
        newer.truncate(SECONDARY_PAGE_SIZE);
        let prev_target = saved_cp
            .as_ref()
            .and_then(|c| c.backfill_target_uid)
            .unwrap_or(0);
        (newer, prev_target != 0)
    };

    if page_uids.is_empty() {
        let target_anchor = if has_more_possible { Some(1) } else { Some(0) };
        return persist_and_publish_slice(
            account,
            &remote_folder,
            Some(target_role),
            uid_validity,
            uid_validity_reset,
            selected.highest_modseq,
            max_uid,
            true,
            oldest_uid,
            target_anchor,
            true,
            &[],
            Vec::new(),
            ctx,
        )
        .await;
    }

    let mut page_max_uid = max_uid;
    let mut page_oldest_uid = oldest_uid;
    for &u in &page_uids {
        page_max_uid = page_max_uid.max(u);
        page_oldest_uid = Some(page_oldest_uid.map_or(u, |prev| prev.min(u)));
    }

    let mut probed = active_session(session_opt)?
        .probe_uids_metadata(&page_uids, use_gmail)
        .await?;
    if probed.is_empty() {
        probed = page_uids
            .iter()
            .map(|&uid| ProbedUidInfo {
                uid,
                rfc822_size: 0,
                internal_date_epoch: None,
                gmail_labels: Vec::new(),
                remote_msg_id: None,
            })
            .collect();
    }
    if is_all_mail {
        probed
            .retain(|p| !is_gmail_all_mail_excluded_by_labels(&p.gmail_labels));
    }
    probed.sort_by_key(|item| std::cmp::Reverse(item.uid));

    let target_anchor =
        if has_more_possible && page_oldest_uid.is_some_and(|o| o > 1) {
            Some(1)
        } else {
            Some(0)
        };

    if probed.is_empty() {
        return persist_and_publish_slice(
            account,
            &remote_folder,
            Some(target_role),
            uid_validity,
            uid_validity_reset,
            selected.highest_modseq,
            page_max_uid,
            true,
            page_oldest_uid,
            target_anchor,
            true,
            &[],
            Vec::new(),
            ctx,
        )
        .await;
    }

    let (ingested, mut sync_ts, _, done_max, done_old, done_mod) =
        execute_planned_slices(
            session_opt,
            &remote_folder,
            Some(target_role),
            &probed,
            use_gmail,
            uid_validity,
            uid_validity_reset,
            selected.highest_modseq,
            None,
            max_uid,
            oldest_uid,
            target_anchor,
            SliceCheckpointMode::TransactionalBatch {
                already_completed: initial_completed,
                final_target_anchor: target_anchor,
            },
            true,
            None,
            None,
            account,
            profile,
            creds,
            None,
            ctx,
        )
        .await?;

    if done_max < page_max_uid || done_old != page_oldest_uid {
        let (_, ts) = persist_and_publish_slice(
            account,
            &remote_folder,
            Some(target_role),
            uid_validity,
            false,
            done_mod,
            page_max_uid,
            true,
            page_oldest_uid,
            target_anchor,
            true,
            &[],
            Vec::new(),
            ctx,
        )
        .await?;
        sync_ts = Some(ts);
    }

    Ok((
        ingested,
        sync_ts.unwrap_or_else(|| {
            crate::sync_runner::format_unix_rfc3339(unix_now_secs())
        }),
    ))
}

async fn ensure_inbox_watermark_after_switch(
    session_opt: &mut Option<ImapSession<Box<dyn AsyncImapStream>>>,
    account: &AccountSyncRecord,
    profile: &'static ProviderProfile,
    creds: &ImapCredentials,
    fsm: &mut IdleStateMachine,
    ctx: &mut WorkerContext,
) -> Result<(u32, Option<String>, Option<IdleFsmAction>), MailError> {
    let inbox = ctx.config.folder.clone();
    let selected = active_session(session_opt)?
        .select_folder(&inbox, false)
        .await?;

    let cp_service = ctx.service.clone();
    let cp_acc = account.id.clone();
    let cp_fld = inbox.clone();
    let saved_cp = tokio::task::spawn_blocking(move || {
        cp_service.get_sync_checkpoint(&cp_acc, &cp_fld)
    })
    .await
    .map_err(|err| {
        MailError::Transport(format!("checkpoint query task failed: {err}"))
    })?
    .map_err(MailError::from)?;

    let (
        uidv_changed,
        modseq_changed,
        uidnext_changed,
        missing_watermarks,
        unfinished_initial,
    ) = if let Some(cp) = saved_cp {
        let uidv = matches!(
            (cp.uid_validity, selected.uid_validity),
            (Some(old), Some(new)) if old != new
        );
        let modseq = selected
            .highest_modseq
            .zip(cp.highest_modseq)
            .is_some_and(|(cur, prev)| cur > prev);
        let uidnext = selected
            .uid_next
            .is_some_and(|next| next > cp.last_seen_uid.saturating_add(1));
        let legacy_no_wm =
            selected.uid_next.is_none() && selected.highest_modseq.is_none();
        (
            uidv,
            modseq,
            uidnext,
            legacy_no_wm,
            !cp.initial_sync_completed,
        )
    } else {
        (true, false, false, true, true)
    };

    if uidv_changed
        || modseq_changed
        || uidnext_changed
        || missing_watermarks
        || unfinished_initial
    {
        let (ingested, sync_ts, action) = run_inbox_sync_and_backfill(
            session_opt,
            account,
            profile,
            creds,
            fsm,
            ctx,
        )
        .await?;
        return Ok((ingested, Some(sync_ts), action));
    }

    Ok((0, None, None))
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
    let mut cancel_rx = ctx.cancel_rx.clone();

    loop {
        if ctx.is_removed() {
            let _ = int_tx.try_send(IdleInterrupt::Shutdown);
        }
        tokio::select! {
            biased;
            res = &mut idle_fut => return res,
            _ = cancel_rx.changed() => {
                if *cancel_rx.borrow() {
                    let _ = int_tx.try_send(IdleInterrupt::Shutdown);
                }
            }
            sig = ctx.signal_rx.recv() => {
                if let Ok(SupervisorSignal::AccountReauthorized {
                    account_id: ref target,
                }) = sig
                    && target == account_id
                {
                    ctx.clear_refresher_expired(account_id).await;
                    let _ = int_tx.try_send(IdleInterrupt::NetworkChanged);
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
    if ctx.is_removed() {
        return fsm.apply(IdleFsmEvent::Shutdown, 0);
    }
    if ctx.has_pending_manual_sync(account_id)
        || ctx.has_priority_request(account_id)
    {
        return fsm.apply(IdleFsmEvent::ManualSyncRequested, 0);
    }

    let sleep = tokio::time::sleep(delay);
    tokio::pin!(sleep);
    let mut cancel_rx = ctx.cancel_rx.clone();

    loop {
        tokio::select! {
            biased;
            _ = cancel_rx.changed() => {
                if *cancel_rx.borrow() {
                    return fsm.apply(IdleFsmEvent::Shutdown, 0);
                }
            }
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
    let mut cancel_rx = ctx.cancel_rx.clone();
    loop {
        if ctx.is_removed() {
            return fsm.apply(IdleFsmEvent::Shutdown, 0);
        }
        tokio::select! {
            biased;
            _ = cancel_rx.changed() => {
                if *cancel_rx.borrow() {
                    return fsm.apply(IdleFsmEvent::Shutdown, 0);
                }
            }
            sig = ctx.signal_rx.recv() => {
                match sig {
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
    }
}

async fn wait_until_reauthorized_or_shutdown(
    account_id: &str,
    fsm: &mut IdleStateMachine,
    ctx: &mut WorkerContext,
) -> IdleFsmAction {
    let mut cancel_rx = ctx.cancel_rx.clone();
    loop {
        if ctx.is_removed() {
            return fsm.apply(IdleFsmEvent::Shutdown, 0);
        }
        tokio::select! {
            biased;
            _ = cancel_rx.changed() => {
                if *cancel_rx.borrow() {
                    return fsm.apply(IdleFsmEvent::Shutdown, 0);
                }
            }
            sig = ctx.signal_rx.recv() => {
                match sig {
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
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, AtomicU64};
    use std::sync::{Arc, Mutex as StdMutex, RwLock as StdRwLock};

    use tokio::sync::{broadcast, watch};
    use tuulik_core::{
        AccountSyncRecord, AuthMode, FolderRole, NewAccount, NewMessageRecord,
        SyncStatus, TriageSource, TuulikService, Urgency,
    };
    use tuulik_mail::FetchedEnvelope;

    use super::{WorkerContext, persist_and_publish_slice};
    use crate::sync_runner::LiveImapSyncExecutor;
    use crate::sync_supervisor::notifier::SyncErrorNotifier;
    use crate::sync_supervisor::{
        AlwaysReachableProbe, DaemonEvent, DaemonEventBus, SupervisorConfig,
    };

    #[tokio::test]
    async fn persist_and_publish_slice_skips_mail_arrived_for_existing_uids() {
        let service =
            Arc::new(TuulikService::new_in_memory().expect("open service"));
        service
            .add_account(&NewAccount {
                id: "acc-resync".to_owned(),
                email: "resync@example.com".to_owned(),
                display_name: "Resync".to_owned(),
                provider_id: "custom".to_owned(),
                auth_mode: AuthMode::BasicTls,
                credential_ref: "mail/acc-resync".to_owned(),
                imap_host: "imap.example.com".to_owned(),
                imap_port: 993,
                smtp_host: "smtp.example.com".to_owned(),
                smtp_port: 465,
                sync_status: SyncStatus::Idle,
                last_sync_at: None,
                created_at: 1_700_000_000,
            })
            .expect("insert account");

        // Pre-seed UID 10 with legacy stripped HTML and custom triage category.
        service
            .upsert_message_record(&NewMessageRecord {
                id: "msg-existing-10".to_owned(),
                account_id: "acc-resync".to_owned(),
                remote_uid: 10,
                thread_id: "thr-10".to_owned(),
                rfc_message_id: None,
                reply_to_email: None,
                in_reply_to: None,
                references_header: None,
                from_name: Some("Sender".to_owned()),
                from_email: "sender@example.com".to_owned(),
                from_domain: "example.com".to_owned(),
                to_emails: vec!["resync@example.com".to_owned()],
                cc_emails: Vec::new(),
                subject: "Existing".to_owned(),
                snippet: "Old".to_owned(),
                body_text: "Old".to_owned(),
                body_html: Some("<p>Old</p>".to_owned()),
                attachments: Vec::new(),
                list_id: None,
                list_unsubscribe: None,
                list_unsub_post: None,
                folder_role: Some(FolderRole::Inbox),
                remote_msg_id: None,
                body_truncated: false,
                category_id: "finance".to_owned(),
                urgency: Urgency::Instant,
                triage_source: TriageSource::UserMark,
                is_read: false,
                is_starred: false,
                received_at: 1_700_000_001,
            })
            .expect("seed existing message");

        let (_sig_tx, signal_rx) = broadcast::channel(8);
        let (_cancel_tx, cancel_rx) = watch::channel(false);
        let event_bus = DaemonEventBus::new(16);
        let mut bus_rx = event_bus.subscribe();

        let ctx = WorkerContext {
            service: service.clone(),
            executor: Arc::new(LiveImapSyncExecutor::new()),
            config: SupervisorConfig::default(),
            network_probe: Arc::new(AlwaysReachableProbe),
            signal_rx,
            event_bus,
            statuses: Arc::new(StdRwLock::new(HashMap::new())),
            pending_manual_syncs: Arc::new(StdMutex::new(HashMap::new())),
            pending_priority_syncs: Arc::new(StdMutex::new(HashMap::new())),
            manual_triggered_in_cycle: Arc::new(AtomicBool::new(false)),
            notifier: Arc::new(SyncErrorNotifier::new()),
            removed: Arc::new(AtomicBool::new(false)),
            cancel_rx,
            jitter_counter: Arc::new(AtomicU64::new(1)),
        };

        let account = AccountSyncRecord {
            id: "acc-resync".to_owned(),
            email: "resync@example.com".to_owned(),
            display_name: "Resync".to_owned(),
            provider_id: "custom".to_owned(),
            auth_mode: AuthMode::BasicTls,
            credential_ref: "mail/acc-resync".to_owned(),
            imap_host: "imap.example.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.example.com".to_owned(),
            smtp_port: 465,
            max_concurrency: 2,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
        };

        let existing_env = FetchedEnvelope {
            remote_uid: 10,
            message_id: None,
            remote_msg_id: None,
            reply_to_email: None,
            in_reply_to: None,
            references_header: None,
            thread_id: None,
            gmail_labels: Vec::new(),
            from_name: Some("Sender".to_owned()),
            from_email: "sender@example.com".to_owned(),
            to_emails: vec!["resync@example.com".to_owned()],
            cc_emails: Vec::new(),
            subject: "Existing".to_owned(),
            snippet: "Updated".to_owned(),
            body_text: "Updated".to_owned(),
            body_html: Some(
                concat!(
                    "<style>.b",
                    "{color:red}</style><p class=\"b\">Updated</p>"
                )
                .to_owned(),
            ),
            attachments: Vec::new(),
            list_id: None,
            list_unsubscribe: None,
            list_unsub_post: None,
            is_read: false,
            is_starred: false,
            body_truncated: false,
            internal_date_epoch: None,
            received_at: 1_700_000_001,
        };
        let new_env = FetchedEnvelope {
            remote_uid: 11,
            subject: "Brand New".to_owned(),
            ..existing_env.clone()
        };

        let envelopes = vec![existing_env.clone(), new_env.clone()];
        let _ = persist_and_publish_slice(
            &account,
            "INBOX",
            Some(FolderRole::Inbox),
            Some(1),
            false,
            Some(11),
            11,
            true,
            Some(10),
            Some(0),
            false,
            &envelopes,
            envelopes.clone(),
            &ctx,
        )
        .await
        .expect("persist slice");

        // Existing UID 10 updated in place with preserved triage & new <style>.
        let rendered = service
            .render_message_html("msg-existing-10", false)
            .expect("render updated");
        assert!(
            rendered
                .html
                .contains(concat!("<style>.b", "{color:red}</style>"))
        );
        let detail = service
            .get_message_detail("msg-existing-10")
            .expect("detail");
        assert_eq!(detail.category_id, "finance");
        assert_eq!(detail.urgency, Urgency::Instant);

        // Only genuinely new UID 11 should be included in MailArrived.
        let evt = bus_rx.try_recv().expect("MailArrived event");
        match evt {
            DaemonEvent::MailArrived(mail) => {
                assert_eq!(mail.messages.len(), 1);
                assert_eq!(mail.messages[0].remote_uid, 11);
            }
            other => panic!("unexpected daemon event: {other:?}"),
        }
    }
}
