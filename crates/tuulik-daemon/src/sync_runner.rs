//! Account synchronization orchestrator inside `tuulik-daemon`.
//!
//! Coordinates [`tuulik_mail`] async IMAP TLS sync, per-account concurrency
//! limiting, `UIDVALIDITY` resets, sanitized message persistence, and
//! [`SyncStatus`] updates in [`TuulikService`].

use std::fmt;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use tuulik_core::{
    AccountSyncErrorDto, AccountSyncRecord, AuthMode, MessageAttachmentDto,
    NewMessageRecord, SecretString, SyncCheckpointRecord, SyncStatus,
    TriageSource, TriggerSyncResponseDto, TuulikService, Urgency,
};
use tuulik_mail::{
    AccountConcurrencyLimiter, ImapCredentials, MailError, OAuthTokenSet,
    ProviderProfile, ProviderRegistry, SyncBatch, SyncCheckpoint,
    connect_imap_tls, parse_cn_tolerant_message, sync_imap_stream,
};
use uuid::Uuid;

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
/// recovery).
pub struct LiveImapSyncExecutor {
    limiter: Arc<AccountConcurrencyLimiter>,
}

impl fmt::Debug for LiveImapSyncExecutor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LiveImapSyncExecutor")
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
        }
    }
}

impl AccountSyncExecutor for LiveImapSyncExecutor {
    fn sync_account(
        &self,
        account: &AccountSyncRecord,
        secret: &SecretString,
        checkpoint: &SyncCheckpoint,
    ) -> Result<SyncBatch, MailError> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|err| {
                MailError::Transport(format!(
                    "failed to create async sync runtime: {err}"
                ))
            })?;

        let profile = ProviderRegistry::by_id(&account.provider_id)
            .unwrap_or_else(fallback_custom_profile);
        let creds = build_imap_credentials(account, secret);

        rt.block_on(async {
            let stream =
                connect_imap_tls(&account.imap_host, account.imap_port).await?;
            sync_imap_stream(
                stream,
                &account.id,
                profile,
                &creds,
                checkpoint,
                &self.limiter,
                Some(parse_cn_tolerant_message),
            )
            .await
        })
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
            },
            |cp| SyncCheckpoint {
                folder: cp.folder,
                uid_validity: cp.uid_validity,
                highest_modseq: cp.highest_modseq,
                last_seen_uid: cp.last_seen_uid,
            },
        );

        match executor.sync_account(acc, &secret, &checkpoint) {
            Ok(batch) => {
                let now_secs = unix_now_secs();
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
                            account_id: acc.id.clone(),
                            remote_uid: i64::from(env.remote_uid),
                            thread_id: env
                                .thread_id
                                .clone()
                                .or_else(|| env.message_id.clone())
                                .unwrap_or_else(|| {
                                    format!("uid-{}", env.remote_uid)
                                }),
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

                let checkpoint_record = SyncCheckpointRecord {
                    account_id: acc.id.clone(),
                    folder: batch.next_checkpoint.folder,
                    uid_validity: batch.next_checkpoint.uid_validity,
                    highest_modseq: batch.next_checkpoint.highest_modseq,
                    last_seen_uid: batch.next_checkpoint.last_seen_uid,
                    updated_at: now_secs,
                };
                let ingested = service.apply_synced_folder_batch(
                    &acc.id,
                    batch.uid_validity_reset,
                    &records,
                    &checkpoint_record,
                )?;

                let sync_ts = format_unix_rfc3339(now_secs);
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
                let msg = "authentication expired; please re-authorize account"
                    .to_owned();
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
                let msg = err.to_string();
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
    })
}

fn build_imap_credentials(
    account: &AccountSyncRecord,
    secret: &SecretString,
) -> ImapCredentials {
    match account.auth_mode {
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
                email: account.email.clone(),
                access_token,
            }
        }
        AuthMode::AppPassword | AuthMode::BasicTls => {
            ImapCredentials::Password {
                username: account.email.clone(),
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
        idle_renew_secs: 600,
        fallback_charset: Some("GB18030"),
        setup_hint: "Custom IMAP server",
        folder_aliases: &[],
    };
    &CUSTOM_FALLBACK
}

fn unix_now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs().cast_signed())
}

fn format_unix_rfc3339(epoch_secs: i64) -> String {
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
