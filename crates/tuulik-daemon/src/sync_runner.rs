//! Account synchronization orchestrator inside `tuulik-daemon`.
//!
//! Coordinates [`tuulik_mail`] async IMAP TLS sync, per-account concurrency
//! limiting, single-flight `OAuth2` token refresh, `UIDVALIDITY` resets,
//! sanitized message persistence, and [`SyncStatus`] updates in
//! [`TuulikService`].

use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncRead, AsyncWrite};
use tuulik_core::{
    AccountSyncErrorDto, AccountSyncRecord, AuthMode, LazyCredentialStore,
    MessageAttachmentDto, NewMessageRecord, SecretString, SyncCheckpointRecord,
    SyncStatus, TriageSource, TriggerSyncResponseDto, TuulikService, Urgency,
};
use tuulik_mail::{
    AccountAuthStateSink, AccountConcurrencyLimiter, ConnectedImapStream,
    DEFAULT_IMAP_HANDSHAKE_BUDGET, ImapCredentials, LazyStoreOAuthBackend,
    MailError, OAuthProviderConfig, OAuthTokenSet, ProviderProfile,
    ProviderRegistry, RustlsOAuthHttpClient, SingleFlightTokenRefresher,
    StoredOAuthBundle, SyncBatch, SyncCheckpoint, builtin_oauth_credentials,
    connect_imap_stream, connect_imap_stream_with_deadline, imap_limiter_key,
    parse_cn_tolerant_message, resolve_oauth_client_credentials,
    sync_connected_imap_stream_permitted,
};
use uuid::Uuid;

use crate::oauth_login::{BuiltinCredentialReader, EnvVarReader};

/// Trait alias for any boxed async IMAP byte stream (`TlsStream<TcpStream>` in
/// production or plain loopback `TcpStream` / duplex stream in tests).
pub trait AsyncImapStream: AsyncRead + AsyncWrite + Unpin + Send {}

impl<T: AsyncRead + AsyncWrite + Unpin + Send> AsyncImapStream for T {}

/// Boxed future yielding a [`ConnectedImapStream`].
pub type BoxImapStreamFuture<'a> = Pin<
    Box<
        dyn Future<
                Output = Result<
                    ConnectedImapStream<Box<dyn AsyncImapStream>>,
                    MailError,
                >,
            > + Send
            + 'a,
    >,
>;

/// Pluggable async IMAP transport connector (production uses implicit TLS or
/// `STARTTLS` via `tokio-rustls`; tests can inject plain loopback TCP or
/// duplex streams).
pub trait ImapStreamConnector: Send + Sync + fmt::Debug {
    fn connect<'a>(
        &'a self,
        host: &'a str,
        port: u16,
    ) -> BoxImapStreamFuture<'a>;

    fn connect_with_deadline<'a>(
        &'a self,
        host: &'a str,
        port: u16,
        _deadline: tokio::time::Instant,
    ) -> BoxImapStreamFuture<'a> {
        self.connect(host, port)
    }
}

/// Default production connector establishing implicit TLS (`port != 143`) or
/// explicit `STARTTLS` (`port == 143`) via `rustls` + `webpki-roots`.
#[derive(Clone, Copy, Debug, Default)]
pub struct TlsImapStreamConnector;

impl ImapStreamConnector for TlsImapStreamConnector {
    fn connect<'a>(
        &'a self,
        host: &'a str,
        port: u16,
    ) -> BoxImapStreamFuture<'a> {
        Box::pin(async move {
            let connected = connect_imap_stream(host, port).await?;
            Ok(connected.map_stream(|tls| {
                let boxed: Box<dyn AsyncImapStream> = Box::new(tls);
                boxed
            }))
        })
    }

    fn connect_with_deadline<'a>(
        &'a self,
        host: &'a str,
        port: u16,
        deadline: tokio::time::Instant,
    ) -> BoxImapStreamFuture<'a> {
        Box::pin(async move {
            let connected =
                connect_imap_stream_with_deadline(host, port, deadline).await?;
            Ok(connected.map_stream(|tls| {
                let boxed: Box<dyn AsyncImapStream> = Box::new(tls);
                boxed
            }))
        })
    }
}

/// [`AccountAuthStateSink`] persisting terminal `OAuth2` `AuthExpired` status
/// back into [`TuulikService`].
#[derive(Clone)]
pub struct ServiceAuthStateSink {
    service: Arc<TuulikService>,
}

impl fmt::Debug for ServiceAuthStateSink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServiceAuthStateSink")
            .finish_non_exhaustive()
    }
}

impl ServiceAuthStateSink {
    pub const fn new(service: Arc<TuulikService>) -> Self {
        Self { service }
    }
}

impl AccountAuthStateSink for ServiceAuthStateSink {
    fn mark_auth_status(
        &self,
        account_id: &str,
        status: SyncStatus,
        reason: Option<&str>,
    ) -> Result<(), MailError> {
        let _ = self
            .service
            .update_account_sync_status(account_id, status, None, reason)?;
        Ok(())
    }
}

/// Pluggable account sync executor (production uses [`LiveImapSyncExecutor`];
/// integration tests can inject a deterministic mock executor).
pub trait AccountSyncExecutor: Send + Sync + fmt::Debug {
    fn sync_account(
        &self,
        account: &AccountSyncRecord,
        secret: &SecretString,
        checkpoint: &SyncCheckpoint,
    ) -> Result<SyncBatch, MailError>;
}

/// Production IMAP-over-TLS (`rustls`) sync executor honoring provider quirk
/// profiles (RFC 2971 ID, QQ `<= 2` concurrency semaphore, legacy CN charset
/// recovery) and single-flight `OAuth2` token refresh.
pub struct LiveImapSyncExecutor {
    limiter: Arc<AccountConcurrencyLimiter>,
    connector: Arc<dyn ImapStreamConnector>,
    token_refresher: Option<Arc<SingleFlightTokenRefresher>>,
    oauth_configs: StdMutex<HashMap<String, OAuthProviderConfig>>,
    env_reader: EnvVarReader,
    builtin_reader: BuiltinCredentialReader,
}

impl fmt::Debug for LiveImapSyncExecutor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LiveImapSyncExecutor")
            .field("has_token_refresher", &self.token_refresher.is_some())
            .finish_non_exhaustive()
    }
}

impl Default for LiveImapSyncExecutor {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveImapSyncExecutor {
    pub fn new() -> Self {
        Self {
            limiter: Arc::new(AccountConcurrencyLimiter::new()),
            connector: Arc::new(TlsImapStreamConnector),
            token_refresher: None,
            oauth_configs: StdMutex::new(HashMap::new()),
            env_reader: Arc::new(|key| std::env::var(key).ok()),
            builtin_reader: Arc::new(builtin_oauth_credentials),
        }
    }

    /// Construct a production executor wired to the shared
    /// [`AccountConcurrencyLimiter`], [`LazyCredentialStore`], and
    /// [`TuulikService`] auth-status sink for single-flight `OAuth2` refresh.
    pub fn with_service_oauth(
        limiter: Arc<AccountConcurrencyLimiter>,
        credential_store: Arc<LazyCredentialStore>,
        service: Arc<TuulikService>,
    ) -> Self {
        let refresher = Arc::new(SingleFlightTokenRefresher::new(
            Arc::new(RustlsOAuthHttpClient),
            Arc::new(LazyStoreOAuthBackend::new(credential_store)),
            Arc::new(ServiceAuthStateSink::new(service)),
        ));
        Self {
            limiter,
            connector: Arc::new(TlsImapStreamConnector),
            token_refresher: Some(refresher),
            oauth_configs: StdMutex::new(HashMap::new()),
            env_reader: Arc::new(|key| std::env::var(key).ok()),
            builtin_reader: Arc::new(builtin_oauth_credentials),
        }
    }

    /// Override the runtime environment lookup used when legacy
    /// [`StoredOAuthBundle`] records lack `client_id`.
    #[must_use]
    pub fn with_env_reader(mut self, env_reader: EnvVarReader) -> Self {
        self.env_reader = env_reader;
        self
    }

    /// Override the compile-time built-in credential lookup used when legacy
    /// [`StoredOAuthBundle`] records lack `client_id`.
    #[must_use]
    pub fn with_builtin_reader(
        mut self,
        builtin_reader: BuiltinCredentialReader,
    ) -> Self {
        self.builtin_reader = builtin_reader;
        self
    }

    /// Share an external [`AccountConcurrencyLimiter`] (e.g. with
    /// `SyncSupervisor` so IDLE + manual sync obey QQ `<= 2` together).
    #[must_use]
    pub fn with_limiter(
        mut self,
        limiter: Arc<AccountConcurrencyLimiter>,
    ) -> Self {
        self.limiter = limiter;
        self
    }

    /// Override the underlying IMAP stream connector (for loopback mock tests).
    #[must_use]
    pub fn with_connector(
        mut self,
        connector: Arc<dyn ImapStreamConnector>,
    ) -> Self {
        self.connector = connector;
        self
    }

    /// Attach a [`SingleFlightTokenRefresher`] for automatic single-flight
    /// `OAuth2` refresh and write-back.
    #[must_use]
    pub fn with_token_refresher(
        mut self,
        refresher: Arc<SingleFlightTokenRefresher>,
    ) -> Self {
        self.token_refresher = Some(refresher);
        self
    }

    /// Register an [`OAuthProviderConfig`] keyed by either `account_id` or
    /// `provider_id` (e.g. `"gmail"`, `"outlook"`).
    pub fn register_oauth_config(
        &self,
        account_or_provider_id: impl Into<String>,
        config: OAuthProviderConfig,
    ) {
        if let Ok(mut map) = self.oauth_configs.lock() {
            map.insert(account_or_provider_id.into(), config);
        }
    }

    /// Return the shared [`AccountConcurrencyLimiter`].
    pub const fn limiter(&self) -> &Arc<AccountConcurrencyLimiter> {
        &self.limiter
    }

    /// Return the configured [`SingleFlightTokenRefresher`], if any.
    pub const fn token_refresher(
        &self,
    ) -> Option<&Arc<SingleFlightTokenRefresher>> {
        self.token_refresher.as_ref()
    }

    /// Establish a raw async IMAP stream via the configured connector.
    pub async fn connect_stream(
        &self,
        host: &str,
        port: u16,
    ) -> Result<ConnectedImapStream<Box<dyn AsyncImapStream>>, MailError> {
        self.connector.connect(host, port).await
    }

    /// Establish a raw async IMAP stream bounded by `deadline`.
    pub async fn connect_stream_with_deadline(
        &self,
        host: &str,
        port: u16,
        deadline: tokio::time::Instant,
    ) -> Result<ConnectedImapStream<Box<dyn AsyncImapStream>>, MailError> {
        self.connector
            .connect_with_deadline(host, port, deadline)
            .await
    }

    /// Resolve effective [`ImapCredentials`] for `account`, performing a
    /// proactive single-flight `OAuth2` refresh when `AuthMode::Oauth2Pkce` is
    /// active and refresh metadata is available.
    pub async fn resolve_credentials(
        &self,
        account: &AccountSyncRecord,
        secret: &SecretString,
    ) -> Result<(ImapCredentials, Option<OAuthProviderConfig>), MailError> {
        if account.auth_mode != AuthMode::Oauth2Pkce {
            return Ok((
                ImapCredentials::Password {
                    username: account.email.clone(),
                    password: secret.clone(),
                },
                None,
            ));
        }

        let parsed_bundle =
            serde_json::from_str::<StoredOAuthBundle>(secret.expose()).ok();
        let oauth_cfg =
            self.lookup_oauth_config(account, parsed_bundle.as_ref());

        if let (Some(refresher), Some(cfg)) =
            (&self.token_refresher, oauth_cfg.as_ref())
        {
            let has_refresh_token = parsed_bundle.as_ref().is_some_and(|b| {
                b.tokens
                    .refresh_token
                    .as_deref()
                    .is_some_and(|rt| !rt.is_empty())
            });
            if has_refresh_token {
                let valid =
                    refresher.get_valid_token(&account.id, cfg, None).await?;
                return Ok((
                    ImapCredentials::XOAuth2 {
                        email: account.email.clone(),
                        access_token: SecretString::new(
                            valid.access_token.as_str(),
                        ),
                    },
                    Some(cfg.clone()),
                ));
            }
        }

        Ok((build_imap_credentials(account, secret), oauth_cfg))
    }

    /// Force a single-flight `OAuth2` refresh after a server-side auth
    /// rejection, returning updated [`ImapCredentials`] ready for one retry.
    pub async fn refresh_credentials_after_auth_failure(
        &self,
        account: &AccountSyncRecord,
        oauth_cfg: &OAuthProviderConfig,
        failed_creds: &ImapCredentials,
    ) -> Result<ImapCredentials, MailError> {
        let Some(refresher) = &self.token_refresher else {
            return Err(MailError::AuthExpired(account.id.clone()));
        };
        let failed_token = match failed_creds {
            ImapCredentials::XOAuth2 { access_token, .. } => {
                Some(access_token.expose())
            }
            ImapCredentials::Password { .. } => None,
        };
        let refreshed = refresher
            .force_refresh(&account.id, oauth_cfg, failed_token, None)
            .await?;
        Ok(ImapCredentials::XOAuth2 {
            email: account.email.clone(),
            access_token: SecretString::new(refreshed.access_token.as_str()),
        })
    }

    /// Execute one incremental IMAP sync pass asynchronously (reusable from
    /// both `AccountSyncExecutor::sync_account` and async supervisors).
    pub async fn sync_account_async(
        &self,
        account: &AccountSyncRecord,
        secret: &SecretString,
        checkpoint: &SyncCheckpoint,
    ) -> Result<SyncBatch, MailError> {
        let profile = resolve_provider_profile(&account.provider_id);
        let (creds, oauth_cfg) =
            self.resolve_credentials(account, secret).await?;

        let first_attempt = self
            .run_imap_sync_once(account, profile, &creds, checkpoint)
            .await;

        match first_attempt {
            Ok(batch) => Ok(batch),
            Err(MailError::AuthExpired(_))
                if account.auth_mode == AuthMode::Oauth2Pkce =>
            {
                let Some(cfg) = oauth_cfg else {
                    return Err(MailError::AuthExpired(account.id.clone()));
                };
                if self.token_refresher.is_none() {
                    return Err(MailError::AuthExpired(account.id.clone()));
                }
                let refreshed_creds = self
                    .refresh_credentials_after_auth_failure(
                        account, &cfg, &creds,
                    )
                    .await?;
                self.run_imap_sync_once(
                    account,
                    profile,
                    &refreshed_creds,
                    checkpoint,
                )
                .await
            }
            Err(err) => Err(err),
        }
    }

    async fn run_imap_sync_once(
        &self,
        account: &AccountSyncRecord,
        profile: &'static ProviderProfile,
        creds: &ImapCredentials,
        checkpoint: &SyncCheckpoint,
    ) -> Result<SyncBatch, MailError> {
        let cap = account
            .max_concurrency
            .min(profile.max_concurrent_conns)
            .max(1);
        // Acquire the shared `(imap_host, email)` concurrency permit BEFORE
        // dialing TCP/TLS so strict servers (e.g. QQ Mail <= 2) never see
        // excess simultaneous sockets across sync, IDLE, outbox, and probe.
        let limiter_key = imap_limiter_key(&account.imap_host, &account.email);
        let _permit = self.limiter.acquire(&limiter_key, cap).await?;
        let deadline =
            tokio::time::Instant::now() + DEFAULT_IMAP_HANDSHAKE_BUDGET;
        let connected = self
            .connector
            .connect_with_deadline(
                &account.imap_host,
                account.imap_port,
                deadline,
            )
            .await?;
        sync_connected_imap_stream_permitted(
            connected,
            profile,
            creds,
            checkpoint,
            Some(parse_cn_tolerant_message),
        )
        .await
    }

    fn lookup_oauth_config(
        &self,
        account: &AccountSyncRecord,
        bundle: Option<&StoredOAuthBundle>,
    ) -> Option<OAuthProviderConfig> {
        if let Ok(map) = self.oauth_configs.lock() {
            if let Some(cfg) = map.get(&account.id) {
                return Some(cfg.clone());
            }
            if let Some(cfg) = map.get(&account.provider_id) {
                return Some(cfg.clone());
            }
        }
        bundle.and_then(|b| {
            b.resolve_provider_config(&account.provider_id)
                .or_else(|| self.resolve_fallback_oauth_config(account, b))
        })
    }

    fn resolve_fallback_oauth_config(
        &self,
        account: &AccountSyncRecord,
        bundle: &StoredOAuthBundle,
    ) -> Option<OAuthProviderConfig> {
        let provider_id = bundle
            .provider_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(account.provider_id.as_str());
        let resolved = resolve_oauth_client_credentials(
            provider_id,
            None,
            None,
            &*self.env_reader,
            &*self.builtin_reader,
        )
        .ok()?;
        let redirect_uri = bundle
            .redirect_uri
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("http://127.0.0.1/callback");
        let mut cfg = OAuthProviderConfig::for_provider(
            provider_id,
            resolved.client_id.clone(),
            resolved.client_secret.clone(),
            redirect_uri,
        )?;
        if let Some(token_url) = bundle
            .token_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            token_url.clone_into(&mut cfg.token_url);
        }
        Some(cfg)
    }
}

impl AccountSyncExecutor for LiveImapSyncExecutor {
    fn sync_account(
        &self,
        account: &AccountSyncRecord,
        secret: &SecretString,
        checkpoint: &SyncCheckpoint,
    ) -> Result<SyncBatch, MailError> {
        crate::ipc::block_on_isolated(
            self.sync_account_async(account, secret, checkpoint),
        )
        .map_err(|err| {
            MailError::Transport(format!(
                "failed to create async sync runtime: {err}"
            ))
        })?
    }
}

/// Synchronize either a single account (`Some(account_id)`) or all configured
/// accounts (`None`) using `executor`, persisting fetched messages and updated
/// sync checkpoints into `service`.
pub fn run_account_sync(
    service: &TuulikService,
    executor: &dyn AccountSyncExecutor,
    account_id: Option<&str>,
) -> Result<TriggerSyncResponseDto, tuulik_core::CoreError> {
    let accounts = service.list_account_sync_records(account_id)?;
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

    let mut synced_accounts = 0_u32;
    let mut fetched_messages = 0_u32;
    let mut errors = Vec::new();

    for acc in &accounts {
        let _ = service.update_account_sync_status(
            &acc.id,
            SyncStatus::Syncing,
            None,
            None,
        );

        let secret = match service.get_account_secret(&acc.id) {
            Ok(Some(secret)) => secret,
            Ok(None) => {
                let msg =
                    "encrypted mail credentials not configured".to_owned();
                let _ = service.update_account_sync_status(
                    &acc.id,
                    SyncStatus::AuthExpired,
                    None,
                    Some(&msg),
                );
                errors.push(AccountSyncErrorDto {
                    account_id: acc.id.clone(),
                    message: msg,
                });
                continue;
            }
            Err(err) => {
                let msg = format!("failed to load account credentials: {err}");
                let _ = service.update_account_sync_status(
                    &acc.id,
                    SyncStatus::Error,
                    None,
                    Some(&msg),
                );
                errors.push(AccountSyncErrorDto {
                    account_id: acc.id.clone(),
                    message: msg,
                });
                continue;
            }
        };

        let saved_cp = service.get_sync_checkpoint(&acc.id, "INBOX")?;
        let checkpoint = saved_cp.map_or_else(
            || SyncCheckpoint {
                folder: "INBOX".to_owned(),
                uid_validity: None,
                highest_modseq: None,
                last_seen_uid: 0,
                initial_sync_completed: false,
                backfill_oldest_uid: None,
                backfill_target_uid: None,
            },
            |cp| SyncCheckpoint {
                folder: cp.folder,
                uid_validity: cp.uid_validity,
                highest_modseq: cp.highest_modseq,
                last_seen_uid: cp.last_seen_uid,
                initial_sync_completed: cp.initial_sync_completed,
                backfill_oldest_uid: cp.backfill_oldest_uid,
                backfill_target_uid: cp.backfill_target_uid,
            },
        );

        match executor.sync_account(acc, &secret, &checkpoint) {
            Ok(batch) => {
                let (ingested, sync_ts) =
                    persist_sync_batch(service, &acc.id, &batch)?;
                let _ = service.update_account_sync_status(
                    &acc.id,
                    SyncStatus::Idle,
                    Some(&sync_ts),
                    None,
                );
                synced_accounts = synced_accounts.saturating_add(1);
                fetched_messages = fetched_messages.saturating_add(ingested);
            }
            Err(MailError::AuthExpired(_)) => {
                let msg =
                    "账号授权已过期或凭据无效，请重新登录后继续同步".to_owned();
                let _ = service.update_account_sync_status(
                    &acc.id,
                    SyncStatus::AuthExpired,
                    None,
                    Some(&msg),
                );
                errors.push(AccountSyncErrorDto {
                    account_id: acc.id.clone(),
                    message: msg,
                });
            }
            Err(err) => {
                let (_, msg) =
                    crate::sync_supervisor::classify_mail_error_zh(&err);
                let _ = service.update_account_sync_status(
                    &acc.id,
                    SyncStatus::Error,
                    None,
                    Some(&msg),
                );
                errors.push(AccountSyncErrorDto {
                    account_id: acc.id.clone(),
                    message: msg,
                });
            }
        }
    }

    Ok(TriggerSyncResponseDto {
        synced_accounts,
        fetched_messages,
        errors,
        accepted_accounts: Vec::new(),
        in_progress_accounts: Vec::new(),
    })
}

/// Convert a [`SyncBatch`] into [`NewMessageRecord`]s, persist atomically into
/// [`TuulikService`], and return `(ingested_count, rfc3339_timestamp)`.
pub(crate) fn persist_sync_batch(
    service: &TuulikService,
    account_id: &str,
    batch: &SyncBatch,
) -> Result<(u32, String), tuulik_core::CoreError> {
    persist_sync_batch_with_role(service, account_id, batch, None)
}

pub(crate) fn infer_folder_role_from_name(
    folder: &str,
) -> tuulik_core::FolderRole {
    match tuulik_mail::normalize_cn_folder_role(folder) {
        tuulik_mail::CanonicalFolderRole::Sent => tuulik_core::FolderRole::Sent,
        tuulik_mail::CanonicalFolderRole::Drafts => {
            tuulik_core::FolderRole::Drafts
        }
        tuulik_mail::CanonicalFolderRole::Trash => {
            tuulik_core::FolderRole::Trash
        }
        tuulik_mail::CanonicalFolderRole::Spam => tuulik_core::FolderRole::Spam,
        tuulik_mail::CanonicalFolderRole::Archive => {
            tuulik_core::FolderRole::Archive
        }
        tuulik_mail::CanonicalFolderRole::Inbox
        | tuulik_mail::CanonicalFolderRole::Custom => {
            tuulik_core::FolderRole::Inbox
        }
    }
}

pub(crate) fn persist_sync_batch_with_role(
    service: &TuulikService,
    account_id: &str,
    batch: &SyncBatch,
    explicit_role: Option<tuulik_core::FolderRole>,
) -> Result<(u32, String), tuulik_core::CoreError> {
    let now_secs = unix_now_secs();
    let folder_role = explicit_role.unwrap_or_else(|| {
        infer_folder_role_from_name(&batch.next_checkpoint.folder)
    });
    let records: Vec<NewMessageRecord> = batch
        .messages
        .iter()
        .map(|env| {
            let from_domain = env
                .from_email
                .split_once('@')
                .map_or("unknown", |(_, d)| d)
                .to_ascii_lowercase();
            NewMessageRecord {
                id: format!("msg-{}", Uuid::new_v4()),
                account_id: account_id.to_owned(),
                remote_uid: i64::from(env.remote_uid),
                thread_id: env
                    .thread_id
                    .clone()
                    .or_else(|| env.message_id.clone())
                    .unwrap_or_else(|| format!("uid-{}", env.remote_uid)),
                rfc_message_id: env.message_id.clone(),
                reply_to_email: env.reply_to_email.clone(),
                in_reply_to: env.in_reply_to.clone(),
                references_header: env.references_header.clone(),
                from_name: env.from_name.clone(),
                from_email: env.from_email.clone(),
                from_domain,
                to_emails: env.to_emails.clone(),
                cc_emails: env.cc_emails.clone(),
                subject: env.subject.clone(),
                snippet: env.snippet.clone(),
                body_text: env.body_text.clone(),
                body_html: env.body_html.clone(),
                attachments: env
                    .attachments
                    .iter()
                    .map(|a| MessageAttachmentDto {
                        id: a.id.clone(),
                        filename: a.filename.clone(),
                        mime_type: a.mime_type.clone(),
                        size_bytes: a.size_bytes,
                    })
                    .collect(),
                list_id: env.list_id.clone(),
                list_unsubscribe: env.list_unsubscribe.clone(),
                list_unsub_post: env.list_unsub_post.clone(),
                folder_role: Some(folder_role),
                remote_msg_id: env.remote_msg_id.clone(),
                body_truncated: env.body_truncated,
                category_id: "work".to_owned(),
                urgency: Urgency::Digest,
                triage_source: TriageSource::Fallback,
                is_read: env.is_read,
                is_starred: env.is_starred,
                received_at: if env.received_at > 0 {
                    env.received_at
                } else {
                    now_secs
                },
            }
        })
        .collect();

    let (initial_sync_completed, backfill_oldest_uid, backfill_target_uid) =
        if batch.uid_validity_reset {
            (
                batch.next_checkpoint.initial_sync_completed,
                batch.next_checkpoint.backfill_oldest_uid,
                batch.next_checkpoint.backfill_target_uid,
            )
        } else {
            let existing = service.get_sync_checkpoint(
                account_id,
                &batch.next_checkpoint.folder,
            )?;
            let init_done = batch.next_checkpoint.initial_sync_completed
                || existing
                    .as_ref()
                    .is_some_and(|cp| cp.initial_sync_completed);
            let oldest =
                batch.next_checkpoint.backfill_oldest_uid.or_else(|| {
                    existing.as_ref().and_then(|cp| cp.backfill_oldest_uid)
                });
            let target =
                batch.next_checkpoint.backfill_target_uid.or_else(|| {
                    existing.as_ref().and_then(|cp| cp.backfill_target_uid)
                });
            (init_done, oldest, target)
        };

    let checkpoint_record = SyncCheckpointRecord {
        account_id: account_id.to_owned(),
        folder: batch.next_checkpoint.folder.clone(),
        uid_validity: batch.next_checkpoint.uid_validity,
        highest_modseq: batch.next_checkpoint.highest_modseq,
        last_seen_uid: batch.next_checkpoint.last_seen_uid,
        updated_at: now_secs,
        initial_sync_completed,
        backfill_oldest_uid,
        backfill_target_uid,
    };
    let ingested = service.apply_synced_folder_batch_with_role(
        account_id,
        batch.uid_validity_reset,
        &records,
        &checkpoint_record,
        Some(folder_role),
    )?;

    Ok((ingested, format_unix_rfc3339(now_secs)))
}

pub(crate) fn resolve_provider_profile(
    provider_id: &str,
) -> &'static ProviderProfile {
    ProviderRegistry::by_id(provider_id).unwrap_or_else(fallback_custom_profile)
}

pub(crate) fn build_imap_credentials(
    account: &AccountSyncRecord,
    secret: &SecretString,
) -> ImapCredentials {
    build_imap_credentials_for(&account.email, account.auth_mode, secret)
}

pub(crate) fn build_imap_credentials_for(
    email: &str,
    auth_mode: AuthMode,
    secret: &SecretString,
) -> ImapCredentials {
    match auth_mode {
        AuthMode::Oauth2Pkce => {
            let access_token =
                serde_json::from_str::<OAuthTokenSet>(secret.expose())
                    .map_or_else(
                        |_| secret.clone(),
                        |bundle| {
                            SecretString::new(bundle.access_token.as_str())
                        },
                    );
            ImapCredentials::XOAuth2 {
                email: email.to_owned(),
                access_token,
            }
        }
        AuthMode::AppPassword | AuthMode::BasicTls => {
            ImapCredentials::Password {
                username: email.to_owned(),
                password: secret.clone(),
            }
        }
    }
}

fn fallback_custom_profile() -> &'static ProviderProfile {
    // Reuse a neutral TLS profile (iCloud/Fastmail have no RFC2971 ID and
    // no Gmail extension flags) as safe fallback for custom IMAP servers.
    static CUSTOM_FALLBACK: ProviderProfile = ProviderProfile {
        id: "custom",
        display_name: "Custom IMAP Server",
        region: tuulik_core::ProviderRegion::Custom,
        domains: &[],
        mx_suffixes: &[],
        imap_host: "localhost",
        imap_port: 993,
        smtp_host: "localhost",
        smtp_port: 465,
        auth_modes: &[AuthMode::BasicTls, AuthMode::AppPassword],
        requires_rfc2971_id: false,
        use_gmail_extensions: false,
        uses_modified_utf7_folders: true,
        supports_jmap: false,
        max_concurrent_conns: 2,
        idle_renew_secs: 300,
        fallback_charset: Some("GB18030"),
        setup_hint: "Custom IMAP server",
        auth_help_url: None,
        oauth_help_url: None,
        folder_aliases: &[],
    };
    &CUSTOM_FALLBACK
}

pub(crate) fn unix_now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs().cast_signed())
}

pub(crate) fn format_unix_rfc3339(epoch_secs: i64) -> String {
    let secs = epoch_secs.max(0);
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };

    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}
