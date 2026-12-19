//! Crash-safe idempotent `mutation_queue` outbox worker (`JSO-390`).
//!
//! Guarantees:
//! - Startup `recover_in_flight_mutations` reset without duplicating completed
//!   remote actions,
//! - Strict per-account isolation and FIFO ordering (at most one `in_flight`
//!   mutation claimed per `account_id`),
//! - Live IMAP `UID MOVE` / `UID STORE` / `UID EXPUNGE` replay via
//!   [`LiveImapSyncExecutor`],
//! - Exponential backoff retries and terminal `dead_letter` transition.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{Semaphore, watch};
use tokio::task::JoinSet;
use tracing::{debug, warn};
use tuulik_core::{
    AccountSyncRecord, AuthMode, CoreError, MutationAction, MutationQueueItem,
    MutationStatus, TuulikService,
};
use tuulik_mail::{
    CanonicalFolderRole, DEFAULT_IMAP_HANDSHAKE_BUDGET,
    DEFAULT_IMAP_IO_TIMEOUT, DiscoveredFolder, ImapCredentials,
    ImapMoveOutcome, MailError, ProviderProfile, RemoteMutation,
    decode_mutf7_lossy, imap_limiter_key, open_imap_session_with_timeout,
};

use crate::sync_runner::{LiveImapSyncExecutor, resolve_provider_profile};

/// Default outbox polling interval when draining queued remote mutations.
pub const DEFAULT_OUTBOX_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// Maximum number of accounts whose due outbox mutations execute in parallel.
pub const DEFAULT_OUTBOX_MAX_CONCURRENCY: usize = 8;

/// Boxed future alias returned by [`RemoteMutationExecutor`].
pub type BoxMutationFuture<'a> =
    Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;

/// Remote IMAP/provider execution boundary for [`OutboxWorker`].
pub trait RemoteMutationExecutor: Send + Sync + fmt::Debug {
    fn execute<'a>(
        &'a self,
        service: &'a Arc<TuulikService>,
        item: &'a MutationQueueItem,
    ) -> BoxMutationFuture<'a>;
}

/// Production IMAP executor reusing [`LiveImapSyncExecutor`]'s concurrency
/// limiter, TLS/loopback connector, RFC 2971 ID quirk, and `OAuth2`
/// single-flight refresh flow.
#[derive(Clone, Debug)]
pub struct LiveImapMutationExecutor {
    sync_executor: Arc<LiveImapSyncExecutor>,
}

impl LiveImapMutationExecutor {
    /// Wrap a shared [`LiveImapSyncExecutor`].
    pub const fn new(sync_executor: Arc<LiveImapSyncExecutor>) -> Self {
        Self { sync_executor }
    }

    async fn execute_inner(
        &self,
        service: &Arc<TuulikService>,
        item: &MutationQueueItem,
    ) -> Result<(), MailError> {
        let source_folder = item.source_folder.trim().to_owned();
        if source_folder.is_empty() {
            return Err(MailError::Protocol(format!(
                "fail-closed: outbox mutation `{}` missing source_folder",
                item.id
            )));
        }
        if item.remote_uids.is_empty() || item.remote_uids.contains(&0) {
            return Err(MailError::Protocol(format!(
                "fail-closed: outbox mutation `{}` lacks valid folder-scoped remote UID",
                item.id
            )));
        }
        let remote_uids = item.remote_uids.clone();

        let svc = Arc::clone(service);
        let account_id = item.account_id.clone();
        let mutation_id = item.id.clone();
        let (account, secret) = tokio::task::spawn_blocking(move || {
            let accounts = svc
                .list_account_sync_records(Some(&account_id))
                .map_err(|err| {
                    MailError::Transport(format!(
                        "failed loading accounts: {err}"
                    ))
                })?;
            let account = accounts.into_iter().next().ok_or_else(|| {
                MailError::Transport(format!(
                    "account `{account_id}` not found for outbox mutation `{mutation_id}`"
                ))
            })?;

            let secret = svc
                .get_account_secret(&account.id)
                .map_err(|err| {
                    MailError::Transport(format!(
                        "failed loading secret for `{}`: {err}",
                        account.id
                    ))
                })?
                .ok_or_else(|| {
                    MailError::AuthExpired(format!(
                        "credentials missing for account `{}`",
                        account.id
                    ))
                })?;

            Ok::<_, MailError>((account, secret))
        })
        .await
        .map_err(|err| {
            MailError::Transport(format!(
                "blocking outbox DB/keystore read panicked: {err}"
            ))
        })??;

        let profile = resolve_provider_profile(&account.provider_id);
        let (creds, oauth_cfg) = self
            .sync_executor
            .resolve_credentials(&account, &secret)
            .await?;

        let first = self
            .run_once(
                &account,
                profile,
                &creds,
                &source_folder,
                item.target_folder.as_deref(),
                item.action,
                &remote_uids,
            )
            .await;

        let move_outcome = match first {
            Ok(outcome) => outcome,
            Err(MailError::AuthExpired(_))
                if account.auth_mode == AuthMode::Oauth2Pkce =>
            {
                let Some(cfg) = oauth_cfg else {
                    return Err(MailError::AuthExpired(account.id.clone()));
                };
                if self.sync_executor.token_refresher().is_none() {
                    return Err(MailError::AuthExpired(account.id.clone()));
                }
                let refreshed = self
                    .sync_executor
                    .refresh_credentials_after_auth_failure(
                        &account, &cfg, &creds,
                    )
                    .await?;
                self.run_once(
                    &account,
                    profile,
                    &refreshed,
                    &source_folder,
                    item.target_folder.as_deref(),
                    item.action,
                    &remote_uids,
                )
                .await?
            }
            Err(err) => return Err(err),
        };

        if let Some(outcome) = move_outcome {
            let svc = Arc::clone(service);
            let acct_id = item.account_id.clone();
            let message_ids = item.message_ids.clone();
            let old_uids = remote_uids;
            match tokio::task::spawn_blocking(move || {
                svc.record_remote_folder_move(
                    &acct_id,
                    &message_ids,
                    &old_uids,
                    &outcome.dest_folder,
                    &outcome.copied_uids,
                )
            })
            .await
            {
                Ok(Ok(_)) => {}
                Ok(Err(err)) => {
                    warn!(
                        mutation_id = %item.id,
                        account_id = %item.account_id,
                        "outbox worker failed recording COPYUID move location: {err}"
                    );
                }
                Err(err) => {
                    warn!(
                        mutation_id = %item.id,
                        account_id = %item.account_id,
                        "blocking COPYUID move location task panicked: {err}"
                    );
                }
            }
        }

        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "single outbox execution pass takes explicit account, creds, and session deps"
    )]
    async fn run_once(
        &self,
        account: &AccountSyncRecord,
        profile: &'static ProviderProfile,
        creds: &ImapCredentials,
        source_folder: &str,
        target_folder: Option<&str>,
        action: MutationAction,
        remote_uids: &[u32],
    ) -> Result<Option<ImapMoveOutcome>, MailError> {
        let cap = account
            .max_concurrency
            .min(profile.max_concurrent_conns)
            .max(1);
        let limiter_key = imap_limiter_key(&account.imap_host, &account.email);
        let _permit = self
            .sync_executor
            .limiter()
            .acquire(&limiter_key, cap)
            .await?;

        let deadline =
            tokio::time::Instant::now() + DEFAULT_IMAP_HANDSHAKE_BUDGET;
        let connected = self
            .sync_executor
            .connect_stream_with_deadline(
                &account.imap_host,
                account.imap_port,
                deadline,
            )
            .await?;

        let mut session = open_imap_session_with_timeout(
            connected.stream,
            connected.greeting_consumed,
            DEFAULT_IMAP_IO_TIMEOUT,
        )
        .await?;
        let _ = session.capability().await?;
        session.authenticate(creds).await?;
        if profile.requires_rfc2971_id {
            session.send_rfc2971_id(env!("CARGO_PKG_VERSION")).await?;
        }

        let folders = session
            .list_folders(profile, decode_mutf7_lossy)
            .await
            .unwrap_or_default();
        let (archive_folder, trash_folder) =
            resolve_archive_and_trash_folders(&folders, profile);

        // Strictly select the mutation's verified `source_folder` before
        // issuing ANY UID-scoped command (`UID MOVE`, `UID STORE`, `UID EXPUNGE`).
        let _ = session.select_folder(source_folder, false).await?;

        let move_outcome = match action {
            MutationAction::Expunge => {
                session
                    .apply_remote_mutation(
                        &RemoteMutation::Expunge {
                            remote_uids: remote_uids.to_vec(),
                        },
                        &archive_folder,
                        &trash_folder,
                    )
                    .await?;
                None
            }
            MutationAction::Archive => {
                Some(session.uid_move(remote_uids, &archive_folder).await?)
            }
            MutationAction::Trash => {
                Some(session.uid_move(remote_uids, &trash_folder).await?)
            }
            MutationAction::Restore => {
                let dest = target_folder
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("INBOX");
                Some(session.uid_move(remote_uids, dest).await?)
            }
            MutationAction::MarkRead => {
                session
                    .uid_store_flags(remote_uids, "+FLAGS.SILENT", "\\Seen")
                    .await?;
                None
            }
            MutationAction::MarkUnread => {
                session
                    .uid_store_flags(remote_uids, "-FLAGS.SILENT", "\\Seen")
                    .await?;
                None
            }
        };

        let _ = session.logout().await;
        Ok(move_outcome)
    }
}

impl RemoteMutationExecutor for LiveImapMutationExecutor {
    fn execute<'a>(
        &'a self,
        service: &'a Arc<TuulikService>,
        item: &'a MutationQueueItem,
    ) -> BoxMutationFuture<'a> {
        Box::pin(async move {
            self.execute_inner(service, item)
                .await
                .map_err(|err| err.to_string())
        })
    }
}

/// Outbox worker draining `mutation_queue` with strict per-account FIFO
/// isolation and exponential backoff retry semantics.
#[derive(Clone, Debug)]
pub struct OutboxWorker {
    service: Arc<TuulikService>,
    executor: Arc<dyn RemoteMutationExecutor>,
    max_concurrency: usize,
}

impl OutboxWorker {
    /// Construct an outbox worker around shared `service` and `executor`.
    pub fn new(
        service: Arc<TuulikService>,
        executor: Arc<dyn RemoteMutationExecutor>,
    ) -> Self {
        Self::with_max_concurrency(
            service,
            executor,
            DEFAULT_OUTBOX_MAX_CONCURRENCY,
        )
    }

    /// Construct an outbox worker with an explicit bounded concurrency cap across
    /// distinct accounts.
    pub fn with_max_concurrency(
        service: Arc<TuulikService>,
        executor: Arc<dyn RemoteMutationExecutor>,
        max_concurrency: usize,
    ) -> Self {
        Self {
            service,
            executor,
            max_concurrency: max_concurrency.max(1),
        }
    }

    /// Reset any stale `in_flight` mutations from an interrupted daemon run
    /// back to `pending`.
    pub fn recover_on_start(&self) -> Result<u64, CoreError> {
        self.service.recover_in_flight_mutations()
    }

    /// Claim and execute at most one due `pending` mutation per account with
    /// bounded cross-account concurrency, isolating errors and avoiding
    /// head-of-line blocking when one account stalls.
    ///
    /// Returns the number of mutations claimed and processed (succeeded or
    /// failed/backed off).
    pub async fn process_due_once(&self) -> usize {
        let list_svc = Arc::clone(&self.service);
        let accounts = match tokio::task::spawn_blocking(move || {
            list_svc.list_accounts_with_due_mutations()
        })
        .await
        {
            Ok(Ok(list)) => list,
            Ok(Err(err)) => {
                warn!("outbox worker failed listing due accounts: {err}");
                return 0;
            }
            Err(err) => {
                warn!("outbox worker failed joining due accounts task: {err}");
                return 0;
            }
        };

        if accounts.is_empty() {
            return 0;
        }

        let sem = Arc::new(Semaphore::new(self.max_concurrency.max(1)));
        let mut join_set = JoinSet::new();
        for account_id in accounts {
            let Ok(permit) = Arc::clone(&sem).acquire_owned().await else {
                break;
            };
            let svc = Arc::clone(&self.service);
            let executor = Arc::clone(&self.executor);
            join_set.spawn(async move {
                let _permit = permit;
                process_account_due_mutation(svc, executor, account_id).await
            });
        }

        let mut processed = 0_usize;
        while let Some(joined) = join_set.join_next().await {
            match joined {
                Ok(count) => processed = processed.saturating_add(count),
                Err(err) => {
                    warn!("outbox worker per-account task panicked: {err}");
                }
            }
        }
        processed
    }
}

async fn process_account_due_mutation(
    service: Arc<TuulikService>,
    executor: Arc<dyn RemoteMutationExecutor>,
    account_id: String,
) -> usize {
    let claim_svc = Arc::clone(&service);
    let acct_for_claim = account_id.clone();
    let claimed = match tokio::task::spawn_blocking(move || {
        claim_svc.claim_next_due_mutation_for_account(&acct_for_claim)
    })
    .await
    {
        Ok(Ok(Some(item))) => item,
        Ok(Ok(None)) => return 0,
        Ok(Err(err)) => {
            warn!(
                account_id = %account_id,
                "outbox worker failed claiming mutation: {err}"
            );
            return 0;
        }
        Err(err) => {
            warn!(
                account_id = %account_id,
                "outbox worker claim task panicked: {err}"
            );
            return 0;
        }
    };

    match executor.execute(&service, &claimed).await {
        Ok(()) => {
            let complete_svc = Arc::clone(&service);
            let id = claimed.id.clone();
            match tokio::task::spawn_blocking(move || {
                complete_svc.mark_mutation_completed(&id)
            })
            .await
            {
                Ok(Ok(_)) => {}
                Ok(Err(err)) => {
                    warn!(
                        mutation_id = %claimed.id,
                        "outbox worker failed marking completed: {err}"
                    );
                }
                Err(err) => {
                    warn!(
                        mutation_id = %claimed.id,
                        "outbox worker completion task panicked: {err}"
                    );
                }
            }
        }
        Err(err_msg) => {
            let fail_svc = Arc::clone(&service);
            let id = claimed.id.clone();
            let err_copy = err_msg.clone();
            match tokio::task::spawn_blocking(move || {
                fail_svc.mark_mutation_failed(&id, &err_copy)
            })
            .await
            {
                Ok(Ok(MutationStatus::DeadLetter)) => {
                    warn!(
                        mutation_id = %claimed.id,
                        account_id = %claimed.account_id,
                        "remote mutation moved to dead_letter: {err_msg}"
                    );
                }
                Ok(Ok(status)) => {
                    debug!(
                        mutation_id = %claimed.id,
                        account_id = %claimed.account_id,
                        ?status,
                        "remote mutation failed and scheduled for backoff: {err_msg}"
                    );
                }
                Ok(Err(db_err)) => {
                    warn!(
                        mutation_id = %claimed.id,
                        "outbox worker failed recording retry state: {db_err}"
                    );
                }
                Err(err) => {
                    warn!(
                        mutation_id = %claimed.id,
                        "outbox worker retry task panicked: {err}"
                    );
                }
            }
        }
    }

    1
}

/// Spawn the background outbox worker loop with startup `in_flight` recovery
/// and graceful shutdown via `watch::Receiver<bool>`.
pub fn spawn_outbox_worker_loop(
    worker: Arc<OutboxWorker>,
    poll_interval: Duration,
    mut shutdown: watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let cadence = poll_interval.max(Duration::from_millis(25));
        if !*shutdown.borrow() {
            let startup_worker = Arc::clone(&worker);
            let _ = tokio::task::spawn_blocking(move || {
                if let Err(err) = startup_worker.recover_on_start() {
                    warn!("outbox startup crash recovery failed: {err}");
                }
            })
            .await;
        }

        loop {
            if *shutdown.borrow() {
                break;
            }
            tokio::select! {
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        break;
                    }
                }
                () = tokio::time::sleep(cadence) => {
                    if *shutdown.borrow() {
                        break;
                    }
                    let _ = worker.process_due_once().await;
                }
            }
        }
    })
}

fn resolve_archive_and_trash_folders(
    folders: &[DiscoveredFolder],
    profile: &ProviderProfile,
) -> (String, String) {
    let find_role = |target: CanonicalFolderRole, default_name: &str| {
        folders
            .iter()
            .find(|f| f.selectable && f.role == target)
            .map(|f| f.remote_name_raw.clone())
            .or_else(|| {
                profile
                    .folder_aliases
                    .iter()
                    .find(|(_, role)| *role == target)
                    .map(|(name, _)| (*name).to_owned())
            })
            .unwrap_or_else(|| default_name.to_owned())
    };
    (
        find_role(CanonicalFolderRole::Archive, "Archive"),
        find_role(CanonicalFolderRole::Trash, "Trash"),
    )
}
