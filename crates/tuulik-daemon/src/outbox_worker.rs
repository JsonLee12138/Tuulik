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

use tokio::sync::watch;
use tracing::{debug, warn};
use tuulik_core::{
    AccountSyncRecord, AuthMode, CoreError, MutationAction, MutationQueueItem,
    MutationStatus, TuulikService,
};
use tuulik_mail::{
    CanonicalFolderRole, DiscoveredFolder, ImapCredentials, ImapSession,
    MailError, ProviderProfile, RemoteMutation, decode_mutf7_lossy,
};

use crate::sync_runner::{LiveImapSyncExecutor, resolve_provider_profile};

/// Default outbox polling interval when draining queued remote mutations.
pub const DEFAULT_OUTBOX_POLL_INTERVAL: Duration = Duration::from_secs(2);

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
        let remote_uids: Vec<u32> = item
            .remote_uids
            .iter()
            .copied()
            .filter(|&u| u > 0)
            .collect();
        if remote_uids.is_empty() {
            return Ok(());
        }

        let accounts = service
            .list_account_sync_records(Some(&item.account_id))
            .map_err(|err| {
                MailError::Transport(format!("failed loading accounts: {err}"))
            })?;
        let account = accounts.into_iter().next().ok_or_else(|| {
            MailError::Transport(format!(
                "account `{}` not found for outbox mutation `{}`",
                item.account_id, item.id
            ))
        })?;

        let secret = service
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

        let profile = resolve_provider_profile(&account.provider_id);
        let (creds, oauth_cfg) = self
            .sync_executor
            .resolve_credentials(&account, &secret)
            .await?;

        let first = self
            .run_once(&account, profile, &creds, item.action, &remote_uids)
            .await;

        match first {
            Ok(()) => Ok(()),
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
                    item.action,
                    &remote_uids,
                )
                .await
            }
            Err(err) => Err(err),
        }
    }

    async fn run_once(
        &self,
        account: &AccountSyncRecord,
        profile: &'static ProviderProfile,
        creds: &ImapCredentials,
        action: MutationAction,
        remote_uids: &[u32],
    ) -> Result<(), MailError> {
        let cap = account
            .max_concurrency
            .min(profile.max_concurrent_conns)
            .max(1);
        let _permit = self
            .sync_executor
            .limiter()
            .acquire(&account.id, cap)
            .await?;

        let stream = self
            .sync_executor
            .connect_stream(&account.imap_host, account.imap_port)
            .await?;

        let mut session = ImapSession::from_stream(stream).await?;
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

        if action == MutationAction::Expunge {
            if session.select_folder(&trash_folder, false).await.is_err() {
                let _ = session.select_folder("INBOX", false).await?;
            }
            let mutation = RemoteMutation::Expunge {
                remote_uids: remote_uids.to_vec(),
            };
            session
                .apply_remote_mutation(
                    &mutation,
                    &archive_folder,
                    &trash_folder,
                )
                .await?;
        } else {
            let _ = session.select_folder("INBOX", false).await?;
            for &remote_uid in remote_uids {
                let mutation = match action {
                    MutationAction::Archive => {
                        RemoteMutation::Archive { remote_uid }
                    }
                    MutationAction::Trash => {
                        RemoteMutation::MoveToTrash { remote_uid }
                    }
                    MutationAction::MarkRead => RemoteMutation::SetRead {
                        remote_uid,
                        read: true,
                    },
                    MutationAction::MarkUnread => RemoteMutation::SetRead {
                        remote_uid,
                        read: false,
                    },
                    MutationAction::Expunge => unreachable!(),
                };
                session
                    .apply_remote_mutation(
                        &mutation,
                        &archive_folder,
                        &trash_folder,
                    )
                    .await?;
            }
        }

        let _ = session.logout().await;
        Ok(())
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
}

impl OutboxWorker {
    /// Construct an outbox worker around shared `service` and `executor`.
    pub fn new(
        service: Arc<TuulikService>,
        executor: Arc<dyn RemoteMutationExecutor>,
    ) -> Self {
        Self { service, executor }
    }

    /// Reset any stale `in_flight` mutations from an interrupted daemon run
    /// back to `pending`.
    pub fn recover_on_start(&self) -> Result<u64, CoreError> {
        self.service.recover_in_flight_mutations()
    }

    /// Claim and execute at most one due `pending` mutation per account,
    /// isolating errors so failures on Account A never starve Account B.
    ///
    /// Returns the number of mutations claimed and processed (succeeded or
    /// failed/backed off).
    pub async fn process_due_once(&self) -> usize {
        let accounts = match self.service.list_accounts_with_due_mutations() {
            Ok(list) => list,
            Err(err) => {
                warn!("outbox worker failed listing due accounts: {err}");
                return 0;
            }
        };

        let mut processed = 0_usize;
        for account_id in accounts {
            let claimed = match self
                .service
                .claim_next_due_mutation_for_account(&account_id)
            {
                Ok(Some(item)) => item,
                Ok(None) => continue,
                Err(err) => {
                    warn!(
                        account_id = %account_id,
                        "outbox worker failed claiming mutation: {err}"
                    );
                    continue;
                }
            };

            processed = processed.saturating_add(1);
            match self.executor.execute(&self.service, &claimed).await {
                Ok(()) => {
                    if let Err(err) =
                        self.service.mark_mutation_completed(&claimed.id)
                    {
                        warn!(
                            mutation_id = %claimed.id,
                            "outbox worker failed marking completed: {err}"
                        );
                    }
                }
                Err(err_msg) => {
                    match self
                        .service
                        .mark_mutation_failed(&claimed.id, &err_msg)
                    {
                        Ok(MutationStatus::DeadLetter) => {
                            warn!(
                                mutation_id = %claimed.id,
                                account_id = %claimed.account_id,
                                "remote mutation moved to dead_letter: {err_msg}"
                            );
                        }
                        Ok(status) => {
                            debug!(
                                mutation_id = %claimed.id,
                                account_id = %claimed.account_id,
                                ?status,
                                "remote mutation failed and scheduled for backoff: {err_msg}"
                            );
                        }
                        Err(db_err) => {
                            warn!(
                                mutation_id = %claimed.id,
                                "outbox worker failed recording retry state: {db_err}"
                            );
                        }
                    }
                }
            }
        }

        processed
    }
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
