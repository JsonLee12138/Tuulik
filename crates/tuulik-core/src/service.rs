//! Unified cross-platform [`TuulikService`] facade (ADR-001).
//!
//! Both desktop Tauri IPC commands and future Flutter FFI/RPC bindings call
//! into this single service facade and consume its versioned `camelCase` DTOs.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use uuid::Uuid;
use zeroize::Zeroizing;

use crate::acp::AcpConfigDto;
use crate::adapters::{NotificationPayload, PlatformAdapters};
use crate::analytics::{
    AnalysisStatsDto, RecordMessageBehaviorRequest,
    RecordMessageBehaviorResponseDto,
};
use crate::analytics::{
    DEFAULT_LEDGER_RETENTION_DAYS, DEFAULT_STATS_WINDOW_DAYS,
    LedgerArchiveOutcome, RichAnalysisRecord,
};
use crate::approval::{
    ApprovalPolicyDto, ApprovalSchedulerWake, BatchedApprovalPolicy,
    McpCallDecision, SaveApprovalPolicyRequest, evaluate_mcp_tool_call,
};
use crate::bell::{
    BellMailEvent, BellRouteOutcome, DigestFlushOutcome, PreparedBellAction,
    PreparedDigestBatch, is_in_quiet_hours, prepare_bell_dispatch,
    prepare_due_digest_batch,
};
use crate::bell::{
    FailedReplyDraftDto, ListDigestBatchResponseDto, NotificationPolicyDto,
    SendQuickReplyRequest, SendQuickReplyResponseDto,
    validate_notification_policy,
};
use crate::cleanup::approval_exec::{
    McpUnsubscribePrepareOutcome, PreparedApprovalContext,
    PreparedMcpUnsubscribe,
};
use crate::cleanup::{
    BatchApprovalItemResultDto, BatchApprovalResultStatus, CleanupPlanDto,
    ExecuteCleanupRequest, ExecuteCleanupResponseDto, MessageUnsubscribeInfo,
    MutationAction, MutationQueueItem, MutationStatus, NewWhitelistEntry,
    PlanCleanupRequest, ResolveApprovalBatchRequest,
    ResolveApprovalBatchResponseDto, UnsubscribeSenderResponseDto,
    WhitelistEntryDto,
};
use crate::credentials::{
    AI_CREDENTIAL_SERVICE, LazyCredentialStore, MAIL_CREDENTIAL_SERVICE,
    SecretString, mask_secret_preview,
};
use crate::distillation::{
    DistillationRunSummaryDto, ListDistillationRunsResponseDto,
    RollbackDistillationRunResponseDto, UserProfilePromptDto,
};
use crate::domain::{
    ApprovalStatus, AuthMode, CredentialKind, DistillationTier, FolderRole,
    McpAccessMode, SyncStatus, Urgency,
};
use crate::dto::{
    AccountSummaryDto, AiEngineConfigDto, AiRoutingStatusDto,
    ApprovalDecisionDto, ApprovalProposalSummaryDto, ApprovalResolutionDto,
    AutostartStatusDto, CategorySummaryDto, ComposeDraftDto,
    CreateAccountRequest, CreateCategoryRequest, CredentialSummaryDto,
    DaemonStatusDto, DecisionSlotProvider, DeleteAccountResponseDto,
    DeleteCategoryRequest, DeleteCategoryResponseDto, DeleteCredentialResponse,
    FolderCountsDto, ListFolderSyncStatesRequest,
    ListFolderSyncStatesResponseDto, ListMessagesRequest,
    MarkMessageReadResponseDto, MarkNotSpamRequest, MessageDetailDto,
    MessageFolderActionResponseDto, MessageListResponseDto,
    MessageSearchHitDto, NewAccount, NewAnalysisRecord, NewApprovalProposal,
    NewAuditLog, NewCategory, NewMessage, NewMessageRecord, NewRule,
    ProviderDetectionDto, RenderedMessageHtmlDto, ReportSpamRequest,
    RestoreMessagesRequest, SaveComposeDraftRequest, SaveCredentialRequest,
    SaveUpdateSettingsRequest, SearchMessagesRequest, SetMessageStarredRequest,
    SetMessageStarredResponseDto, UpdateAccountRequest, UpdateCategoryRequest,
    UpdateSettingsDto, validate_ai_engine_config,
};
use crate::error::CoreError;
use crate::sanitizer::{
    render_plaintext_as_html_fragment, sanitize_email_html,
};
use crate::storage::{
    AccountSyncRecord, AttachmentFetchContext, CredentialMetadataRecord,
    FinalizeQuickReplyInput, MailEventRecord, PrepareQuickReplyOutcome,
    PreparedQuickReply, Storage, SyncCheckpointRecord,
};
use crate::triage::{
    BatchTriageScope, CategoryPromptRecord, CorrectionMemoryRecord,
    DeleteRuleResponseDto, L0EvalInput, L0RuleMatch, MarkMessageTriageRequest,
    MarkMessageTriageResponseDto, RulesListResponseDto, TriageMessageSnapshot,
    TriagePersistenceUpdate,
};

const THIRTY_DAYS_SECS: i64 = 30 * 24 * 60 * 60;

/// Runtime metadata injected into [`TuulikService`] by the host runtime
/// (`tuulik-daemon`, `tuulik-app`, or future mobile host).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceRuntimeInfo {
    pub connected: bool,
    pub daemon_version: String,
    pub rss_bytes: u64,
    pub next_distillation_at: Option<String>,
    pub decision_provider: String,
    pub generative_provider: String,
}

impl Default for ServiceRuntimeInfo {
    fn default() -> Self {
        Self {
            connected: true,
            daemon_version: env!("CARGO_PKG_VERSION").to_owned(),
            rss_bytes: 0,
            next_distillation_at: None,
            decision_provider: "laya-local".to_owned(),
            generative_provider: "direct-api".to_owned(),
        }
    }
}

/// Unified cross-platform domain service facade.
#[derive(Debug)]
pub struct TuulikService {
    storage: Mutex<Storage>,
    adapters: PlatformAdapters,
    runtime_info: Mutex<ServiceRuntimeInfo>,
    credential_store: Option<Arc<LazyCredentialStore>>,
    credential_op_lock: Mutex<()>,
    global_silent_mode: AtomicBool,
}

impl TuulikService {
    /// Construct a new service facade backed by `storage` and `adapters`.
    ///
    /// `approval_policy` is persisted only when it differs from
    /// [`BatchedApprovalPolicy::default()`] so existing `SQLite`
    /// `approval_policy` settings remain the single source of truth across
    /// restarts while deterministic unit tests can inject custom policies.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "constructor accepts owned BatchedApprovalPolicy matching public service API"
    )]
    pub fn new(
        storage: Storage,
        adapters: PlatformAdapters,
        approval_policy: BatchedApprovalPolicy,
        runtime_info: ServiceRuntimeInfo,
    ) -> Self {
        if approval_policy != BatchedApprovalPolicy::default() {
            let _ = storage.save_batched_approval_policy(
                &approval_policy,
                unix_now_secs(),
            );
        }
        Self {
            storage: Mutex::new(storage),
            adapters,
            runtime_info: Mutex::new(runtime_info),
            credential_store: None,
            credential_op_lock: Mutex::new(()),
            global_silent_mode: AtomicBool::new(false),
        }
    }

    /// Attach a [`LazyCredentialStore`] for Day-2 credential operations.
    #[must_use]
    pub fn with_credential_store(
        mut self,
        credential_store: Arc<LazyCredentialStore>,
    ) -> Self {
        self.credential_store = Some(credential_store);
        self
    }

    /// Return the attached encrypted credential store, if configured.
    pub const fn credential_store(&self) -> Option<&Arc<LazyCredentialStore>> {
        self.credential_store.as_ref()
    }

    /// Construct an in-memory service with fail-closed default adapters.
    pub fn new_in_memory() -> Result<Self, CoreError> {
        Ok(Self::new(
            Storage::open_in_memory()?,
            PlatformAdapters::headless_default(),
            BatchedApprovalPolicy::default(),
            ServiceRuntimeInfo::default(),
        ))
    }

    /// Wrap this service in an [`Arc`] for shared host state.
    pub fn into_shared(self) -> Arc<Self> {
        Arc::new(self)
    }

    pub const fn adapters(&self) -> &PlatformAdapters {
        &self.adapters
    }

    pub fn approval_policy(&self) -> Result<BatchedApprovalPolicy, CoreError> {
        Ok(self.get_approval_policy()?.to_batched_policy())
    }

    /// Read the singleton persisted `approval_policy` row from `SQLite`.
    pub fn get_approval_policy(&self) -> Result<ApprovalPolicyDto, CoreError> {
        self.lock_storage()?.get_approval_policy()
    }

    /// Persist user-configurable `approval_policy` settings into `SQLite` while
    /// preserving runtime cooldown and deduplication markers.
    pub fn save_approval_policy(
        &self,
        req: &SaveApprovalPolicyRequest,
    ) -> Result<ApprovalPolicyDto, CoreError> {
        self.lock_storage()?
            .save_approval_policy(req, unix_now_secs())
    }

    /// Read the singleton persisted `update_settings` row from `SQLite`.
    pub fn get_update_settings(&self) -> Result<UpdateSettingsDto, CoreError> {
        self.lock_storage()?.get_update_settings(unix_now_secs())
    }

    /// Partially update `update_settings` in `SQLite`.
    pub fn save_update_settings(
        &self,
        req: &SaveUpdateSettingsRequest,
    ) -> Result<UpdateSettingsDto, CoreError> {
        self.lock_storage()?
            .save_update_settings(req, unix_now_secs())
    }

    /// Transition stale `pending_batch_review` proposals (`expires_at <= now`)
    /// to `expired` with `approval.expired` audit logs.
    pub fn expire_stale_approvals(&self) -> Result<Vec<String>, CoreError> {
        self.lock_storage()?.expire_stale_approvals(unix_now_secs())
    }

    /// Atomically evaluate one `approval_scheduler` tick using explicit local
    /// date/time (`YYYY-MM-DD`, `HH:MM`) and Unix epoch seconds.
    pub fn evaluate_approval_scheduler_tick(
        &self,
        local_date: &str,
        local_hhmm: &str,
        now_secs: i64,
    ) -> Result<Option<ApprovalSchedulerWake>, CoreError> {
        self.lock_storage()?
            .evaluate_approval_scheduler_tick(local_date, local_hhmm, now_secs)
    }

    /// List IDs of currently `pending_batch_review` proposals (after expiring
    /// stale items).
    pub fn list_pending_approval_ids(&self) -> Result<Vec<String>, CoreError> {
        let mut storage = self.lock_storage()?;
        let _ = storage.expire_stale_approvals(unix_now_secs())?;
        storage.list_pending_approval_ids()
    }

    /// Update dynamic runtime metadata (e.g., RSS telemetry or active AI
    /// provider labels).
    pub fn update_runtime_info(
        &self,
        info: ServiceRuntimeInfo,
    ) -> Result<(), CoreError> {
        let mut guard = self
            .runtime_info
            .lock()
            .map_err(|_| CoreError::LockPoisoned)?;
        *guard = info;
        drop(guard);
        Ok(())
    }

    /// Day-1 Contract #1: `get_daemon_status`.
    pub fn get_daemon_status(&self) -> Result<DaemonStatusDto, CoreError> {
        let mut storage = self.lock_storage()?;
        let _ = storage.expire_stale_approvals(unix_now_secs())?;
        let active_accounts = storage.count_accounts()?;
        let pending_approval_count = storage.count_pending_approvals()?;
        drop(storage);

        let info = self
            .runtime_info
            .lock()
            .map_err(|_| CoreError::LockPoisoned)?
            .clone();

        Ok(DaemonStatusDto {
            connected: info.connected,
            daemon_version: info.daemon_version,
            rss_bytes: info.rss_bytes,
            active_accounts,
            next_distillation_at: info.next_distillation_at,
            pending_approval_count,
        })
    }

    /// Phase 2B Autostart Contract: query OS login autostart registration
    /// status via [`PlatformAdapters::autostart_manager`].
    pub fn get_autostart_status(
        &self,
    ) -> Result<AutostartStatusDto, CoreError> {
        self.adapters.autostart_manager.status_detail()
    }

    /// Phase 2B Autostart Contract: enable or disable OS login autostart via
    /// [`PlatformAdapters::autostart_manager`] and return the updated status.
    pub fn set_autostart_enabled(
        &self,
        enabled: bool,
    ) -> Result<AutostartStatusDto, CoreError> {
        self.adapters.autostart_manager.set_enabled(enabled)?;
        self.adapters.autostart_manager.status_detail()
    }

    /// Day-1 Contract #2: `list_accounts`.
    pub fn list_accounts(&self) -> Result<Vec<AccountSummaryDto>, CoreError> {
        self.lock_storage()?.list_accounts()
    }

    /// Day-1 Contract #3: `list_categories`.
    pub fn list_categories(
        &self,
    ) -> Result<Vec<CategorySummaryDto>, CoreError> {
        self.lock_storage()?.list_categories()
    }

    /// Create a new user-defined category directly from the UI.
    pub fn create_category(
        &self,
        req: &CreateCategoryRequest,
    ) -> Result<CategorySummaryDto, CoreError> {
        self.lock_storage()?.create_category_direct(
            req,
            "gui_user",
            unix_now_secs(),
        )
    }

    /// Update an existing category directly from the UI after user confirmation.
    pub fn update_category(
        &self,
        req: &UpdateCategoryRequest,
    ) -> Result<CategorySummaryDto, CoreError> {
        self.update_category_with_actor(req, "gui_user")
    }

    /// Update an existing category with an explicit audit actor.
    pub fn update_category_with_actor(
        &self,
        req: &UpdateCategoryRequest,
        actor: &str,
    ) -> Result<CategorySummaryDto, CoreError> {
        self.lock_storage()?
            .update_category_direct(req, actor, unix_now_secs())
    }

    /// Delete an existing category and reassign its messages to a fallback
    /// category.
    pub fn delete_category(
        &self,
        req: &DeleteCategoryRequest,
    ) -> Result<DeleteCategoryResponseDto, CoreError> {
        self.delete_category_with_actor(req, "gui_user")
    }

    /// Delete an existing category with an explicit audit actor.
    pub fn delete_category_with_actor(
        &self,
        req: &DeleteCategoryRequest,
        actor: &str,
    ) -> Result<DeleteCategoryResponseDto, CoreError> {
        self.lock_storage()?
            .delete_category_direct(req, actor, unix_now_secs())
    }

    /// Day-1 Contract #4: `list_pending_approvals`.
    pub fn list_pending_approvals(
        &self,
    ) -> Result<Vec<ApprovalProposalSummaryDto>, CoreError> {
        let mut storage = self.lock_storage()?;
        let _ = storage.expire_stale_approvals(unix_now_secs())?;
        storage.list_pending_approvals()
    }

    /// Day-1 Contract #5: `get_ai_routing_status`.
    pub fn get_ai_routing_status(
        &self,
    ) -> Result<AiRoutingStatusDto, CoreError> {
        let now = unix_now_secs();
        let since = now.saturating_sub(THIRTY_DAYS_SECS);
        let stats = self.lock_storage()?.compute_ai_stats_since(since)?;
        let info = self
            .runtime_info
            .lock()
            .map_err(|_| CoreError::LockPoisoned)?
            .clone();

        Ok(AiRoutingStatusDto {
            decision_provider: info.decision_provider,
            generative_provider: info.generative_provider,
            l0_hit_rate_30d: stats.l0_hit_rate_30d,
            ai_calls_30d: stats.ai_calls_30d,
            prompt_tokens_30d: stats.prompt_tokens_30d,
            completion_tokens_30d: stats.completion_tokens_30d,
            total_tokens_30d: stats.total_tokens_30d,
        })
    }

    /// Register a mail account.
    pub fn add_account(&self, account: &NewAccount) -> Result<(), CoreError> {
        self.lock_storage()?.insert_account(account)
    }

    /// Create a mail account with encrypted credential storage via
    /// [`LazyCredentialStore`], returning a sanitized [`AccountSummaryDto`]
    /// with zero plaintext secrets.
    pub fn create_account_with_secret(
        &self,
        req: &CreateAccountRequest,
        resolved: &ProviderDetectionDto,
    ) -> Result<AccountSummaryDto, CoreError> {
        let email = req.email.trim().to_ascii_lowercase();
        if email.is_empty()
            || !email.contains('@')
            || email.chars().any(char::is_whitespace)
            || email.chars().any(char::is_control)
        {
            return Err(CoreError::InvalidInput(
                "account `email` must be a valid email address".to_owned(),
            ));
        }
        let display_name =
            validate_credential_text("displayName", &req.display_name)?;
        validate_credential_secret(&req.secret)?;

        let store = self.credential_store.as_ref().ok_or_else(|| {
            CoreError::Credential(
                "credential store is not configured".to_owned(),
            )
        })?;

        let account_id = format!("acc-{}", Uuid::new_v4());
        let imap_host = req
            .imap_host
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&resolved.imap_host)
            .to_ascii_lowercase();
        let imap_port = req
            .imap_port
            .filter(|&p| p > 0)
            .unwrap_or(resolved.imap_port);
        let smtp_host = req
            .smtp_host
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&resolved.smtp_host)
            .to_ascii_lowercase();
        let smtp_port = req
            .smtp_port
            .filter(|&p| p > 0)
            .unwrap_or(resolved.smtp_port);
        let provider_id = req
            .provider_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&resolved.provider_id)
            .to_ascii_lowercase();

        let duplicate = self.lock_storage()?.account_identity_exists(
            &email,
            &provider_id,
            &imap_host,
            None,
        )?;
        if duplicate {
            return Err(CoreError::Conflict(format!(
                "mail account `{email}` ({provider_id} / {imap_host}) already exists"
            )));
        }
        validate_oauth_secret_provider(
            req.auth_mode,
            &provider_id,
            req.secret.as_str(),
        )?;

        let credential_ref = format!("{MAIL_CREDENTIAL_SERVICE}:{account_id}");
        let cred_kind = match req.auth_mode {
            AuthMode::Oauth2Pkce => CredentialKind::MailOauthToken,
            AuthMode::AppPassword | AuthMode::BasicTls => {
                CredentialKind::MailPassword
            }
        };

        let _cred_guard = self.lock_credential_ops()?;
        let secret = SecretString::new(req.secret.as_str());
        store.set(MAIL_CREDENTIAL_SERVICE, &account_id, &secret)?;

        let now_secs = unix_now_secs();
        let updated_at = format_unix_rfc3339(now_secs);
        let imap_host_val = imap_host.clone();
        let smtp_host_val = smtp_host.clone();
        let new_account = NewAccount {
            id: account_id.clone(),
            email: email.clone(),
            display_name: display_name.clone(),
            provider_id: provider_id.clone(),
            auth_mode: req.auth_mode,
            credential_ref: credential_ref.clone(),
            imap_host,
            imap_port,
            smtp_host,
            smtp_port,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: now_secs,
        };
        let account_audit = NewAuditLog {
            id: Uuid::new_v4().to_string(),
            actor: "ipc_client".to_owned(),
            action: "account.create".to_owned(),
            affected_count: 1,
            os_auth_verified: false,
            detail_json: serde_json::json!({
                "accountId": account_id,
                "providerId": provider_id,
                "authMode": req.auth_mode,
                "credentialRef": credential_ref,
            })
            .to_string(),
            created_at: now_secs,
        };
        let cred_meta = CredentialMetadataRecord {
            id: account_id.clone(),
            label: format!("{display_name} ({email} · {provider_id})"),
            kind: cred_kind,
            account_or_provider: email.clone(),
            service_namespace: MAIL_CREDENTIAL_SERVICE.to_owned(),
            credential_ref: credential_ref.clone(),
            masked_preview: Some(mask_secret_preview(req.secret.as_str())),
            updated_at: updated_at.clone(),
            created_at: updated_at,
        };
        let cred_audit = NewAuditLog {
            id: Uuid::new_v4().to_string(),
            actor: "ipc_client".to_owned(),
            action: "credential.save".to_owned(),
            affected_count: 1,
            os_auth_verified: false,
            detail_json: serde_json::json!({
                "credentialId": account_id,
                "kind": cred_kind,
                "accountOrProvider": email,
                "credentialRef": credential_ref,
            })
            .to_string(),
            created_at: now_secs,
        };

        let db_outcome = {
            let mut storage = self.lock_storage()?;
            let res = storage.create_account_with_credential_and_audits(
                &new_account,
                resolved.max_concurrent_connections,
                &account_audit,
                &cred_meta,
                &cred_audit,
            );
            drop(storage);
            res
        };

        if let Err(err) = db_outcome {
            let _ = store.delete(MAIL_CREDENTIAL_SERVICE, &account_id);
            return Err(err);
        }

        tracing::info!(
            account_id = %account_id,
            provider_id = %provider_id,
            "created mail account with encrypted credential"
        );

        Ok(AccountSummaryDto {
            id: account_id,
            email,
            display_name,
            provider_id,
            sync_status: SyncStatus::Idle,
            unread_count: 0,
            last_sync_at: None,
            last_error: None,
            auth_mode: Some(req.auth_mode),
            imap_host: Some(imap_host_val),
            imap_port: Some(imap_port),
            smtp_host: Some(smtp_host_val),
            smtp_port: Some(smtp_port),
        })
    }

    /// List internal sync records for all configured accounts or a single
    /// `account_id`.
    pub fn list_account_sync_records(
        &self,
        account_id: Option<&str>,
    ) -> Result<Vec<AccountSyncRecord>, CoreError> {
        self.lock_storage()?.list_account_sync_records(account_id)
    }

    /// Read a mail account's decrypted secret from [`LazyCredentialStore`]
    /// without ever exposing it to DTOs or logs.
    pub fn get_account_secret(
        &self,
        account_id: &str,
    ) -> Result<Option<SecretString>, CoreError> {
        let Some(store) = &self.credential_store else {
            return Ok(None);
        };
        store.get(MAIL_CREDENTIAL_SERVICE, account_id)
    }

    /// Update an account's sync status and last sync timestamp.
    pub fn update_account_sync_status(
        &self,
        account_id: &str,
        status: SyncStatus,
        last_sync_at: Option<&str>,
        last_error: Option<&str>,
    ) -> Result<bool, CoreError> {
        self.lock_storage()?.update_account_sync_status(
            account_id,
            status,
            last_sync_at,
            last_error,
            unix_now_secs(),
        )
    }

    /// Clear crash-leftover `syncing` status to `idle` on daemon startup.
    pub fn recover_stale_syncing_accounts(&self) -> Result<usize, CoreError> {
        self.lock_storage()?
            .recover_stale_syncing_accounts(unix_now_secs())
    }

    /// Fetch persisted sync checkpoint for `(account_id, folder)`.
    pub fn get_sync_checkpoint(
        &self,
        account_id: &str,
        folder: &str,
    ) -> Result<Option<SyncCheckpointRecord>, CoreError> {
        self.lock_storage()?.get_sync_checkpoint(account_id, folder)
    }

    /// Persist or update a sync checkpoint for `(account_id, folder)`.
    pub fn upsert_sync_checkpoint(
        &self,
        checkpoint: &SyncCheckpointRecord,
    ) -> Result<(), CoreError> {
        self.lock_storage()?.upsert_sync_checkpoint(checkpoint)
    }

    /// Persist a structured mail arrival / sync event for Phase 3 notification
    /// engine subscribers.
    pub fn record_mail_event(
        &self,
        event: &MailEventRecord,
    ) -> Result<(), CoreError> {
        self.lock_storage()?.insert_mail_event(event)
    }

    /// List unconsumed mail arrival events in chronological order.
    pub fn list_unconsumed_mail_events(
        &self,
        limit: u32,
    ) -> Result<Vec<MailEventRecord>, CoreError> {
        self.lock_storage()?.list_unconsumed_mail_events(limit)
    }

    /// Mark a mail arrival event as consumed.
    pub fn mark_mail_event_consumed(
        &self,
        event_id: &str,
    ) -> Result<bool, CoreError> {
        self.lock_storage()?
            .mark_mail_event_consumed(event_id, unix_now_secs())
    }

    /// Batch-mark unconsumed mail arrival events for `(account_id, folder)` up
    /// to `max_created_at` as consumed.
    pub fn mark_mail_events_consumed_up_to(
        &self,
        account_id: &str,
        folder: &str,
        max_created_at: i64,
    ) -> Result<usize, CoreError> {
        self.lock_storage()?.mark_mail_events_consumed_up_to(
            account_id,
            folder,
            max_created_at,
            unix_now_secs(),
        )
    }

    /// Upsert a rich message record (sanitizing HTML automatically).
    pub fn upsert_message_record(
        &self,
        msg: &NewMessageRecord,
    ) -> Result<(), CoreError> {
        self.lock_storage()?.upsert_message_record(msg)
    }

    /// Atomically apply a synced folder batch (optional `UIDVALIDITY` reset,
    /// message upserts preserving local triage `category_id`/`urgency`, and
    /// sync checkpoint update) inside one `SQLite` transaction.
    pub fn apply_synced_folder_batch(
        &self,
        account_id: &str,
        uid_validity_reset: bool,
        messages: &[NewMessageRecord],
        checkpoint: &SyncCheckpointRecord,
    ) -> Result<u32, CoreError> {
        self.lock_storage()?.apply_synced_folder_batch(
            account_id,
            uid_validity_reset,
            messages,
            checkpoint,
        )
    }

    /// Atomically apply a synced folder batch with an explicit [`FolderRole`]
    /// so real-folder slices purge any prior `__absent__:<role>` sentinel.
    pub fn apply_synced_folder_batch_with_role(
        &self,
        account_id: &str,
        uid_validity_reset: bool,
        messages: &[NewMessageRecord],
        checkpoint: &SyncCheckpointRecord,
        explicit_role: Option<FolderRole>,
    ) -> Result<u32, CoreError> {
        self.lock_storage()?.apply_synced_folder_batch_with_role(
            account_id,
            uid_validity_reset,
            messages,
            checkpoint,
            explicit_role,
        )
    }

    /// Delete all locally cached messages for `account_id` (used on
    /// `UIDVALIDITY` reset).
    pub fn delete_messages_for_account(
        &self,
        account_id: &str,
    ) -> Result<usize, CoreError> {
        self.lock_storage()?.delete_messages_for_account(account_id)
    }

    /// Return the subset of `uids` already persisted in `(account_id,
    /// remote_folder)`.
    pub fn list_existing_uids_in_folder(
        &self,
        account_id: &str,
        remote_folder: &str,
        uids: &[u32],
    ) -> Result<std::collections::HashSet<u32>, CoreError> {
        self.lock_storage()?.list_existing_uids_in_folder(
            account_id,
            remote_folder,
            uids,
        )
    }

    /// Phase 2 Contract #4: `list_messages`.
    pub fn list_messages(
        &self,
        req: &ListMessagesRequest,
    ) -> Result<MessageListResponseDto, CoreError> {
        self.lock_storage()?.list_messages(req)
    }

    /// Phase 2 Contract #5: `search_messages` with optional account/category
    /// filters and short-query fallback.
    pub fn search_messages_filtered(
        &self,
        req: &SearchMessagesRequest,
    ) -> Result<Vec<MessageSearchHitDto>, CoreError> {
        self.lock_storage()?.search_messages_filtered(req)
    }

    /// Query chronological messages in a conversation thread (`get_thread_messages`).
    pub fn get_thread_messages(
        &self,
        req: &crate::dto::GetThreadMessagesRequest,
    ) -> Result<crate::dto::ThreadMessagesResponseDto, CoreError> {
        self.lock_storage()?
            .get_thread_messages(req)?
            .ok_or_else(|| CoreError::NotFound("thread not found".to_owned()))
    }

    /// Load persisted privacy settings (`maskOtpInDisplay`).
    pub fn get_privacy_settings(
        &self,
    ) -> Result<crate::dto::PrivacySettingsDto, CoreError> {
        self.lock_storage()?.get_privacy_settings()
    }

    /// Save privacy settings (`maskOtpInDisplay`).
    pub fn save_privacy_settings(
        &self,
        settings: crate::dto::PrivacySettingsDto,
    ) -> Result<crate::dto::PrivacySettingsDto, CoreError> {
        let now = unix_now_secs();
        self.lock_storage()?.save_privacy_settings(settings, now)
    }

    /// Lookup cached message translation (`get_message_translation`).
    pub fn get_message_translation(
        &self,
        req: &crate::dto::GetMessageTranslationRequest,
    ) -> Result<Option<crate::dto::MessageTranslationDto>, CoreError> {
        let id = validate_message_id(&req.message_id)?;
        let storage = self.lock_storage()?;
        storage.get_message_translation(id, req.target_lang.trim(), None)
    }

    /// Lookup cached message translation validating `source_hash` freshness.
    pub fn get_message_translation_with_hash(
        &self,
        message_id: &str,
        target_lang: &str,
        expected_source_hash: &str,
    ) -> Result<Option<crate::dto::MessageTranslationDto>, CoreError> {
        let id = validate_message_id(message_id)?;
        let storage = self.lock_storage()?;
        storage.get_message_translation(
            id,
            target_lang.trim(),
            Some(expected_source_hash),
        )
    }

    /// Persist a message row into `LOCAL_SENT` after SMTP send succeeds.
    pub fn record_local_sent_mail(
        &self,
        record: &crate::dto::NewMessageRecord,
    ) -> Result<(), CoreError> {
        let storage = self.lock_storage()?;
        storage.upsert_message_record_in_folder(
            record,
            crate::storage::LOCAL_SENT_REMOTE_FOLDER,
        )
    }

    /// Insert a user or assistant message row into an assistant thread.
    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors Storage::insert_assistant_message explicit columns"
    )]
    pub fn insert_assistant_message(
        &self,
        id: &str,
        thread_id: &str,
        role: crate::dto::AssistantMessageRole,
        content_text: &str,
        blocks: &[crate::dto::AssistantBlockDto],
        status: crate::dto::AssistantTurnStatus,
        context_snapshot: Option<&crate::dto::AssistantContextSnapshotDto>,
        error_message: Option<&str>,
    ) -> Result<crate::dto::AssistantMessageDto, CoreError> {
        let now = unix_now_secs();
        self.lock_storage()?.insert_assistant_message(
            id,
            thread_id,
            role,
            content_text,
            blocks,
            status,
            context_snapshot,
            error_message,
            now,
        )
    }

    /// Finalize an assistant message with accumulated text, trace blocks,
    /// turn status, and optional error message.
    pub fn update_assistant_message_result(
        &self,
        message_id: &str,
        content_text: &str,
        blocks: &[crate::dto::AssistantBlockDto],
        status: crate::dto::AssistantTurnStatus,
        error_message: Option<&str>,
    ) -> Result<(), CoreError> {
        let now = unix_now_secs();
        self.lock_storage()?.update_assistant_message_result(
            message_id,
            content_text,
            blocks,
            status,
            error_message,
            now,
        )
    }

    /// Save a translated message into `message_translations` cache.
    pub fn save_message_translation(
        &self,
        rec: &crate::storage::SaveMessageTranslationRecord<'_>,
    ) -> Result<crate::dto::MessageTranslationDto, CoreError> {
        self.lock_storage()?.save_message_translation(rec)
    }

    /// Load sanitized translated HTML for `tuulik-mail://?lang=...`.
    pub fn get_message_translated_html(
        &self,
        message_id: &str,
        target_lang: &str,
    ) -> Result<Option<String>, CoreError> {
        self.get_message_translated_html_with_options(
            message_id,
            target_lang,
            false,
        )
    }

    /// Load sanitized translated HTML for `tuulik-mail://?lang=...`,
    /// validating `source_hash` freshness and applying OTP masking when
    /// `force_mask_otp || mask_otp_in_display`.
    pub fn get_message_translated_html_with_options(
        &self,
        message_id: &str,
        target_lang: &str,
        force_mask_otp: bool,
    ) -> Result<Option<String>, CoreError> {
        let id = validate_message_id(message_id)?;
        let (stored_opt, mask_otp, html_opt) = {
            let storage = self.lock_storage()?;
            let mask_setting =
                storage.get_privacy_settings()?.mask_otp_in_display;
            let stored_opt = storage.get_message_html_source(id)?;
            let html_opt = if let Some(ref stored) = stored_opt {
                let source_hash =
                    crate::translation::compute_translation_source_hash(
                        &stored.subject,
                        &stored.body_text,
                        stored.body_html_sanitized.as_deref(),
                    );
                storage.get_message_translated_html_checked(
                    id,
                    target_lang.trim(),
                    Some(&source_hash),
                )?
            } else {
                None
            };
            (stored_opt, force_mask_otp || mask_setting, html_opt)
        };
        Ok(match (html_opt, stored_opt) {
            (Some(html), Some(stored)) if mask_otp => {
                Some(crate::triage::mask_otp_in_html(
                    &html,
                    stored.extracted_otp.as_deref(),
                    &stored.subject,
                    &stored.body_text,
                ))
            }
            (Some(html), _) => Some(html),
            (None, _) => None,
        })
    }

    /// Load stored HTML/text body source for translation or `tuulik-mail://`.
    pub fn get_message_html_source(
        &self,
        message_id: &str,
    ) -> Result<Option<crate::storage::StoredMessageHtml>, CoreError> {
        let id = validate_message_id(message_id)?;
        self.lock_storage()?.get_message_html_source(id)
    }

    /// List persisted assistant conversation threads.
    pub fn list_assistant_threads(
        &self,
        req: &crate::dto::ListAssistantThreadsRequest,
    ) -> Result<Vec<crate::dto::AssistantThreadSummaryDto>, CoreError> {
        self.lock_storage()?.list_assistant_threads(req.limit)
    }

    /// Load full assistant thread detail with ordered messages and trace blocks.
    pub fn get_assistant_thread(
        &self,
        thread_id: &str,
    ) -> Result<crate::dto::AssistantThreadDetailDto, CoreError> {
        self.lock_storage()?
            .get_assistant_thread(thread_id.trim())?
            .ok_or_else(|| {
                CoreError::NotFound(format!("assistant thread `{thread_id}`"))
            })
    }

    /// Create a new assistant conversation thread.
    pub fn create_assistant_thread(
        &self,
        req: &crate::dto::CreateAssistantThreadRequest,
    ) -> Result<crate::dto::AssistantThreadSummaryDto, CoreError> {
        let now = unix_now_secs();
        self.lock_storage()?.create_assistant_thread(req, now)
    }

    /// Delete an assistant conversation thread (cascades to messages).
    pub fn delete_assistant_thread(
        &self,
        thread_id: &str,
    ) -> Result<crate::dto::DeleteAssistantThreadResponseDto, CoreError> {
        let deleted = self
            .lock_storage()?
            .delete_assistant_thread(thread_id.trim())?;
        Ok(crate::dto::DeleteAssistantThreadResponseDto { deleted })
    }

    /// Soft-revert a user message and all subsequent messages in a thread.
    pub fn revert_assistant_message(
        &self,
        req: &crate::dto::RevertAssistantMessageRequest,
    ) -> Result<crate::dto::RevertAssistantMessageResponseDto, CoreError> {
        let now = unix_now_secs();
        let tid = req.thread_id.trim();
        let (reverted_count, restored_prompt, messages) =
            self.lock_storage()?.revert_assistant_thread_to_message(
                tid,
                req.message_id.trim(),
                now,
            )?;
        Ok(crate::dto::RevertAssistantMessageResponseDto {
            thread_id: tid.to_owned(),
            reverted_count,
            restored_prompt,
            messages,
        })
    }

    /// Look up persisted action state for an embedded A2UI v1.0 surface.
    pub fn get_assistant_surface_action_state(
        &self,
        assistant_message_id: Option<&str>,
        surface_id: &str,
    ) -> Result<Option<crate::dto::A2uiSurfaceActionStateDto>, CoreError> {
        self.lock_storage()?.get_assistant_surface_action_state(
            assistant_message_id,
            surface_id,
        )
    }

    /// Persist execution state for an embedded A2UI v1.0 surface inside
    /// `assistant_messages.blocks_json`.
    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors A2uiSurfaceActionStateDto explicit fields for facade writeback"
    )]
    pub fn record_assistant_surface_action_state(
        &self,
        assistant_message_id: Option<&str>,
        surface_id: &str,
        action_name: &str,
        status: &str,
        message: &str,
        undo_token: Option<String>,
        approval_id: Option<String>,
    ) -> Result<bool, CoreError> {
        let now = unix_now_secs();
        let state = crate::dto::A2uiSurfaceActionStateDto {
            action_name: action_name.to_owned(),
            status: status.to_owned(),
            message: message.to_owned(),
            undo_token,
            approval_id,
            undone: false,
            executed_at: now,
        };
        self.lock_storage()?.record_assistant_surface_action_state(
            assistant_message_id,
            surface_id,
            &state,
            now,
        )
    }

    /// Return OTP display payload honoring `mask_otp_in_display`.
    ///
    /// When `mask_otp_in_display == true`, never returns plaintext `code`.
    pub fn get_message_otp_display(
        &self,
        message_id: &str,
    ) -> Result<crate::dto::MessageOtpDisplayDto, CoreError> {
        let id = validate_message_id(message_id)?;
        let storage = self.lock_storage()?;
        let privacy = storage.get_privacy_settings()?;
        let secret = storage.get_message_otp_secret(id)?;
        drop(storage);
        let has_otp = secret.is_some();
        if privacy.mask_otp_in_display {
            Ok(crate::dto::MessageOtpDisplayDto {
                message_id: id.to_owned(),
                has_otp,
                masked: true,
                code: None,
            })
        } else {
            Ok(crate::dto::MessageOtpDisplayDto {
                message_id: id.to_owned(),
                has_otp,
                masked: false,
                code: secret.map(|s| s.as_str().to_owned()),
            })
        }
    }

    /// Phase 2 Contract #6: `get_message_detail`.
    pub fn get_message_detail(
        &self,
        message_id: &str,
    ) -> Result<MessageDetailDto, CoreError> {
        let id = validate_message_id(message_id)?;
        self.lock_storage()?
            .get_message_detail(id)?
            .ok_or_else(|| CoreError::NotFound(format!("message `{id}`")))
    }

    /// Return the stored OTP secret for `message_id` inside a zeroizing
    /// buffer (strictly for in-process desktop invocation; never exposed over
    /// Local IPC JSON or `WebView` DOM).
    pub fn get_message_otp_secret(
        &self,
        message_id: &str,
    ) -> Result<Option<Zeroizing<String>>, CoreError> {
        let id = validate_message_id(message_id)?;
        self.lock_storage()?.get_message_otp_secret(id)
    }

    /// Query persisted folder sync/backfill checkpoint states.
    pub fn list_folder_sync_states(
        &self,
        req: &ListFolderSyncStatesRequest,
    ) -> Result<ListFolderSyncStatesResponseDto, CoreError> {
        let states = self
            .lock_storage()?
            .list_folder_sync_states(req.account_id.as_deref())?;
        Ok(ListFolderSyncStatesResponseDto { states })
    }

    /// Clear real-folder sync checkpoints (optionally scoped to `account_id`)
    /// so subsequent sync re-fetches and re-sanitizes cached message HTML
    /// while preserving `__absent__:` sentinels and triage metadata.
    pub fn clear_sync_checkpoints(
        &self,
        account_id: Option<&str>,
    ) -> Result<u64, CoreError> {
        let normalized = match account_id {
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    return Err(CoreError::InvalidInput(
                        "account_id must not be blank".to_owned(),
                    ));
                }
                Some(trimmed)
            }
            None => None,
        };
        self.lock_storage()?.clear_sync_checkpoints(normalized)
    }

    /// Render a message's sanitized HTML document for `tuulik-mail://`.
    ///
    /// Always runs the zero-trust sanitizer before returning HTML.
    pub fn render_message_html(
        &self,
        message_id: &str,
        allow_remote_images: bool,
    ) -> Result<RenderedMessageHtmlDto, CoreError> {
        self.render_message_html_with_options(
            message_id,
            allow_remote_images,
            false,
        )
    }

    /// Render a message's sanitized HTML document for `tuulik-mail://`,
    /// masking OTPs server-side when `force_mask_otp || mask_otp_in_display`.
    pub fn render_message_html_with_options(
        &self,
        message_id: &str,
        allow_remote_images: bool,
        force_mask_otp: bool,
    ) -> Result<RenderedMessageHtmlDto, CoreError> {
        let id = validate_message_id(message_id)?;
        let (stored, mask_otp) = {
            let storage = self.lock_storage()?;
            let mask_setting =
                storage.get_privacy_settings()?.mask_otp_in_display;
            let stored =
                storage.get_message_html_source(id)?.ok_or_else(|| {
                    CoreError::NotFound(format!("message `{id}`"))
                })?;
            drop(storage);
            (stored, force_mask_otp || mask_setting)
        };

        let (mut rendered, is_plaintext) = match stored
            .body_html_sanitized
            .as_deref()
        {
            Some(html) if !html.trim().is_empty() => {
                let sanitized = sanitize_email_html(html, allow_remote_images);
                if crate::html_has_visible_content(&sanitized.html) {
                    (sanitized, false)
                } else {
                    (render_plaintext_as_html_fragment(&stored.body_text), true)
                }
            }
            _ => (render_plaintext_as_html_fragment(&stored.body_text), true),
        };
        if mask_otp {
            rendered.html = crate::triage::mask_otp_in_html(
                &rendered.html,
                stored.extracted_otp.as_deref(),
                &stored.subject,
                &stored.body_text,
            );
        }

        Ok(RenderedMessageHtmlDto {
            message_id: stored.id,
            html: rendered.html,
            has_remote_images: rendered.has_remote_images,
            remote_image_count: rendered.remote_image_count,
            is_plaintext,
        })
    }

    /// Phase 2 Contract #7: `mark_message_read`.
    pub fn mark_message_read(
        &self,
        message_id: &str,
        is_read: bool,
    ) -> Result<MarkMessageReadResponseDto, CoreError> {
        let id = validate_message_id(message_id)?;
        let updated = self.lock_storage()?.mark_message_read(id, is_read)?;
        Ok(MarkMessageReadResponseDto { updated })
    }

    // -------------------------------------------------------------------------
    // Polish Sprint (JSO-412): Folder counts, Gmail actions & account deletion
    // -------------------------------------------------------------------------

    /// Polish Sprint Contract #1: `get_folder_counts`.
    pub fn get_folder_counts(
        &self,
        account_id: Option<&str>,
    ) -> Result<FolderCountsDto, CoreError> {
        self.lock_storage()?.get_folder_counts(account_id)
    }

    /// Polish Sprint Contract #2: `set_message_starred`.
    pub fn set_message_starred(
        &self,
        req: &SetMessageStarredRequest,
    ) -> Result<SetMessageStarredResponseDto, CoreError> {
        self.lock_storage()?.set_message_starred(
            &req.message_ids,
            req.is_starred,
            unix_now_secs(),
        )
    }

    /// Polish Sprint Contract #3: `restore_messages`.
    pub fn restore_messages(
        &self,
        req: &RestoreMessagesRequest,
    ) -> Result<MessageFolderActionResponseDto, CoreError> {
        self.lock_storage()?.restore_messages(
            &req.message_ids,
            req.target_folder.as_deref(),
            unix_now_secs(),
        )
    }

    /// Polish Sprint Contract #4: `report_spam`.
    pub fn report_spam(
        &self,
        req: &ReportSpamRequest,
    ) -> Result<MessageFolderActionResponseDto, CoreError> {
        self.lock_storage()?
            .report_spam(&req.message_ids, unix_now_secs())
    }

    /// Polish Sprint Contract #5: `mark_not_spam`.
    pub fn mark_not_spam(
        &self,
        req: &MarkNotSpamRequest,
    ) -> Result<MessageFolderActionResponseDto, CoreError> {
        self.lock_storage()?
            .mark_not_spam(&req.message_ids, unix_now_secs())
    }

    /// Polish Sprint Contract #8: `delete_account`.
    ///
    /// Atomically removes the account, cascading local messages/FTS/events/
    /// checkpoints/outbox rows, scoped rules, archived telemetry, credential
    /// metadata, and its encrypted secret from [`LazyCredentialStore`].
    /// Idempotent: returns `{ deleted: false }` if the account is absent.
    pub fn delete_account(
        &self,
        account_id: &str,
    ) -> Result<DeleteAccountResponseDto, CoreError> {
        let id = validate_credential_id(account_id)?;
        let _cred_guard = self.lock_credential_ops()?;
        let now_secs = unix_now_secs();
        let audit_id = Uuid::new_v4().to_string();

        let deleted_ref = self
            .lock_storage()?
            .delete_account_with_audit(id, &audit_id, "gui_user", now_secs)?;

        if deleted_ref.is_none() {
            return Ok(DeleteAccountResponseDto { deleted: false });
        }

        if let Some(store) = &self.credential_store
            && let Err(err) = store.delete(MAIL_CREDENTIAL_SERVICE, id)
        {
            tracing::warn!(
                account_id = %id,
                error = %err,
                "deleted account in SQLite, but failed removing encrypted credential secret"
            );
        }

        tracing::info!(account_id = %id, "deleted mail account and local data");
        Ok(DeleteAccountResponseDto { deleted: true })
    }

    /// Reauthorize an existing mail account by rotating its encrypted secret
    /// in [`LazyCredentialStore`], optionally updating server endpoints/auth
    /// mode, and clearing `sync_status`/`last_error` back to `idle`.
    pub fn reauthorize_account(
        &self,
        req: &crate::ReauthorizeAccountRequest,
    ) -> Result<AccountSummaryDto, CoreError> {
        let id = validate_credential_id(&req.account_id)?;
        validate_credential_secret(&req.secret)?;
        let store = self.credential_store.as_ref().ok_or_else(|| {
            CoreError::Credential(
                "credential store is not configured".to_owned(),
            )
        })?;

        let existing = {
            let storage = self.lock_storage()?;
            let mut rows = storage.list_account_sync_records(Some(id))?;
            drop(storage);
            rows.pop()
                .ok_or_else(|| CoreError::NotFound(format!("account `{id}`")))?
        };

        let auth_mode = req.auth_mode.unwrap_or(existing.auth_mode);
        let imap_host = req
            .imap_host
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&existing.imap_host)
            .to_ascii_lowercase();
        let imap_port = req
            .imap_port
            .filter(|&p| p > 0)
            .unwrap_or(existing.imap_port);
        let smtp_host = req
            .smtp_host
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&existing.smtp_host)
            .to_ascii_lowercase();
        let smtp_port = req
            .smtp_port
            .filter(|&p| p > 0)
            .unwrap_or(existing.smtp_port);

        let duplicate = self.lock_storage()?.account_identity_exists(
            &existing.email,
            &existing.provider_id,
            &imap_host,
            Some(&existing.id),
        )?;
        if duplicate {
            return Err(CoreError::Conflict(format!(
                "mail account `{}` ({} / {imap_host}) already exists",
                existing.email, existing.provider_id
            )));
        }
        validate_oauth_secret_provider(
            auth_mode,
            &existing.provider_id,
            req.secret.as_str(),
        )?;

        let (cred_service, cred_key) = existing
            .credential_ref
            .split_once(':')
            .filter(|(svc, key)| !svc.is_empty() && !key.is_empty())
            .unwrap_or((MAIL_CREDENTIAL_SERVICE, existing.id.as_str()));
        let cred_kind = match auth_mode {
            AuthMode::Oauth2Pkce => CredentialKind::MailOauthToken,
            AuthMode::AppPassword | AuthMode::BasicTls => {
                CredentialKind::MailPassword
            }
        };

        let _cred_guard = self.lock_credential_ops()?;
        let secret = SecretString::new(req.secret.as_str());
        store.set(cred_service, cred_key, &secret)?;

        let now_secs = unix_now_secs();
        let updated_at = format_unix_rfc3339(now_secs);
        let cred_meta = CredentialMetadataRecord {
            id: existing.id.clone(),
            label: format!(
                "{} ({} · {})",
                existing.display_name, existing.email, existing.provider_id
            ),
            kind: cred_kind,
            account_or_provider: existing.email.clone(),
            service_namespace: cred_service.to_owned(),
            credential_ref: existing.credential_ref.clone(),
            masked_preview: Some(mask_secret_preview(req.secret.as_str())),
            updated_at: updated_at.clone(),
            created_at: updated_at,
        };
        let account_audit = NewAuditLog {
            id: Uuid::new_v4().to_string(),
            actor: "ipc_client".to_owned(),
            action: "account.reauthorize".to_owned(),
            affected_count: 1,
            os_auth_verified: false,
            detail_json: serde_json::json!({
                "accountId": existing.id,
                "providerId": existing.provider_id,
                "authMode": auth_mode,
                "credentialRef": existing.credential_ref,
            })
            .to_string(),
            created_at: now_secs,
        };
        let cred_audit = NewAuditLog {
            id: Uuid::new_v4().to_string(),
            actor: "ipc_client".to_owned(),
            action: "credential.save".to_owned(),
            affected_count: 1,
            os_auth_verified: false,
            detail_json: serde_json::json!({
                "credentialId": existing.id,
                "kind": cred_kind,
                "accountOrProvider": existing.email,
                "credentialRef": existing.credential_ref,
            })
            .to_string(),
            created_at: now_secs,
        };

        let updated = {
            let mut storage = self.lock_storage()?;
            let res = storage.reauthorize_account_and_audit(
                &existing.id,
                auth_mode,
                &imap_host,
                imap_port,
                &smtp_host,
                smtp_port,
                &cred_meta,
                &account_audit,
                &cred_audit,
                now_secs,
            )?;
            let summary = if res {
                storage.get_account_summary(&existing.id)?
            } else {
                None
            };
            drop(storage);
            summary
        };

        updated.ok_or_else(|| CoreError::NotFound(format!("account `{id}`")))
    }

    /// Update an existing mail account's display name, auth mode, server
    /// settings, and optionally rotate its encrypted credential secret.
    pub fn update_account(
        &self,
        req: &UpdateAccountRequest,
    ) -> Result<AccountSummaryDto, CoreError> {
        let id = validate_credential_id(&req.account_id)?;
        let existing = {
            let storage = self.lock_storage()?;
            let mut rows = storage.list_account_sync_records(Some(id))?;
            drop(storage);
            rows.pop()
                .ok_or_else(|| CoreError::NotFound(format!("account `{id}`")))?
        };

        let display_name = match req
            .display_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(name) => validate_credential_text("displayName", name)?,
            None => existing.display_name.clone(),
        };
        let auth_mode = req.auth_mode.unwrap_or(existing.auth_mode);
        let imap_host = req
            .imap_host
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&existing.imap_host)
            .to_ascii_lowercase();
        let imap_port = req
            .imap_port
            .filter(|&p| p > 0)
            .unwrap_or(existing.imap_port);
        let smtp_host = req
            .smtp_host
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&existing.smtp_host)
            .to_ascii_lowercase();
        let smtp_port = req
            .smtp_port
            .filter(|&p| p > 0)
            .unwrap_or(existing.smtp_port);

        let duplicate = self.lock_storage()?.account_identity_exists(
            &existing.email,
            &existing.provider_id,
            &imap_host,
            Some(&existing.id),
        )?;
        if duplicate {
            return Err(CoreError::Conflict(format!(
                "mail account `{}` ({} / {imap_host}) already exists",
                existing.email, existing.provider_id
            )));
        }

        let new_secret = req
            .secret
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let (cred_service, cred_key) = existing
            .credential_ref
            .split_once(':')
            .filter(|(svc, key)| !svc.is_empty() && !key.is_empty())
            .unwrap_or((MAIL_CREDENTIAL_SERVICE, existing.id.as_str()));
        let cred_kind = match auth_mode {
            AuthMode::Oauth2Pkce => CredentialKind::MailOauthToken,
            AuthMode::AppPassword | AuthMode::BasicTls => {
                CredentialKind::MailPassword
            }
        };

        let now_secs = unix_now_secs();
        let updated_at = format_unix_rfc3339(now_secs);
        let mut cred_meta: Option<CredentialMetadataRecord> = None;
        let cred_audit = if let Some(secret_raw) = new_secret {
            validate_credential_secret(secret_raw)?;
            validate_oauth_secret_provider(
                auth_mode,
                &existing.provider_id,
                secret_raw,
            )?;
            let store = self.credential_store.as_ref().ok_or_else(|| {
                CoreError::Credential(
                    "credential store is not configured".to_owned(),
                )
            })?;
            let _cred_guard = self.lock_credential_ops()?;
            let secret = SecretString::new(secret_raw);
            store.set(cred_service, cred_key, &secret)?;
            cred_meta = Some(CredentialMetadataRecord {
                id: existing.id.clone(),
                label: format!(
                    "{display_name} ({} · {})",
                    existing.email, existing.provider_id
                ),
                kind: cred_kind,
                account_or_provider: existing.email.clone(),
                service_namespace: cred_service.to_owned(),
                credential_ref: existing.credential_ref.clone(),
                masked_preview: Some(mask_secret_preview(secret_raw)),
                updated_at: updated_at.clone(),
                created_at: updated_at,
            });
            Some(NewAuditLog {
                id: Uuid::new_v4().to_string(),
                actor: "ipc_client".to_owned(),
                action: "credential.save".to_owned(),
                affected_count: 1,
                os_auth_verified: false,
                detail_json: serde_json::json!({
                    "credentialId": existing.id,
                    "kind": cred_kind,
                    "accountOrProvider": existing.email,
                    "credentialRef": existing.credential_ref,
                })
                .to_string(),
                created_at: now_secs,
            })
        } else {
            None
        };

        let account_audit = NewAuditLog {
            id: Uuid::new_v4().to_string(),
            actor: "ipc_client".to_owned(),
            action: "account.update".to_owned(),
            affected_count: 1,
            os_auth_verified: false,
            detail_json: serde_json::json!({
                "accountId": existing.id,
                "displayName": display_name,
                "authMode": auth_mode,
                "imapHost": imap_host,
                "imapPort": imap_port,
                "smtpHost": smtp_host,
                "smtpPort": smtp_port,
                "rotatedSecret": new_secret.is_some(),
            })
            .to_string(),
            created_at: now_secs,
        };

        let mut audits = vec![&account_audit];
        if let Some(ref c_audit) = cred_audit {
            audits.push(c_audit);
        }

        let updated = {
            let mut storage = self.lock_storage()?;
            let res = storage.update_account_and_audit(
                &existing.id,
                &display_name,
                auth_mode,
                &imap_host,
                imap_port,
                &smtp_host,
                smtp_port,
                cred_meta.as_ref(),
                &audits,
                now_secs,
            )?;
            let summary = if res {
                storage.get_account_summary(&existing.id)?
            } else {
                None
            };
            drop(storage);
            summary
        };

        updated.ok_or_else(|| CoreError::NotFound(format!("account `{id}`")))
    }

    /// Upsert a category definition.
    pub fn upsert_category(
        &self,
        category: &NewCategory,
    ) -> Result<(), CoreError> {
        self.lock_storage()?.upsert_category(category)
    }

    /// Store an indexed message.
    pub fn add_message(&self, msg: &NewMessage) -> Result<(), CoreError> {
        self.lock_storage()?.insert_message(msg)
    }

    /// Search indexed messages via FTS5.
    pub fn search_messages(
        &self,
        query: &str,
        limit: u32,
    ) -> Result<Vec<MessageSearchHitDto>, CoreError> {
        self.lock_storage()?.search_messages_fts(query, limit)
    }

    /// Add an L0 deterministic rule.
    pub fn add_rule(&self, rule: &NewRule) -> Result<(), CoreError> {
        self.lock_storage()?.insert_rule(rule)
    }

    /// Append a triage telemetry record into `analysis_records`.
    pub fn record_analysis(
        &self,
        record: &NewAnalysisRecord,
    ) -> Result<(), CoreError> {
        self.lock_storage()?.insert_analysis_record(record)
    }

    /// Evaluate an MCP tool request under ADR-002's 3-tier permission model.
    pub fn evaluate_mcp_tool(
        &self,
        tool_name: &str,
        access_mode: McpAccessMode,
        urgent_interactive: bool,
        current_hhmm: &str,
        last_urgent_prompt_epoch: Option<u64>,
        now_epoch: u64,
    ) -> McpCallDecision {
        let policy = self
            .lock_storage()
            .and_then(|s| s.get_approval_policy())
            .map(|p| p.to_batched_policy())
            .unwrap_or_default();
        evaluate_mcp_tool_call(
            tool_name,
            access_mode,
            &policy,
            urgent_interactive,
            current_hhmm,
            last_urgent_prompt_epoch,
            now_epoch,
        )
    }

    /// Submit a high-risk proposal into `approval_queue` for consolidated
    /// batched review (ADR-002).
    pub fn submit_approval_proposal(
        &self,
        mut proposal: NewApprovalProposal,
        current_hhmm: &str,
    ) -> Result<ApprovalProposalSummaryDto, CoreError> {
        let storage = self.lock_storage()?;
        if proposal.scheduled_window.is_none() {
            let policy = storage.get_approval_policy()?.to_batched_policy();
            proposal.scheduled_window = policy.next_window_label(current_hhmm);
        }
        storage.enqueue_approval(&proposal)
    }

    /// Resolve a queued approval proposal upon explicit human confirmation.
    pub fn resolve_approval(
        &self,
        decision: &ApprovalDecisionDto,
        resolved_at: &str,
    ) -> Result<ApprovalResolutionDto, CoreError> {
        let record = self
            .lock_storage()?
            .get_approval(&decision.proposal_id)?
            .ok_or_else(|| {
                CoreError::NotFound(format!(
                    "approval proposal `{}`",
                    decision.proposal_id
                ))
            })?;

        if record.status != ApprovalStatus::PendingBatchReview {
            return Err(CoreError::InvalidInput(format!(
                "approval proposal `{}` is already resolved",
                decision.proposal_id
            )));
        }

        let final_status = if decision.approved {
            ApprovalStatus::Approved
        } else {
            ApprovalStatus::Rejected
        };
        let os_auth_verified = false;

        let audit = NewAuditLog {
            id: Uuid::new_v4().to_string(),
            actor: "gui_user".to_owned(),
            action: record.summary.kind.as_str().to_owned(),
            affected_count: record.summary.affected_count,
            os_auth_verified,
            detail_json: serde_json::json!({
                "proposalId": decision.proposal_id,
                "status": final_status,
                "reviewerNote": decision.reviewer_note,
            })
            .to_string(),
            created_at: unix_now_secs(),
        };

        let mut storage = self.lock_storage()?;
        storage.resolve_approval_atomic(
            &decision.proposal_id,
            final_status,
            resolved_at,
            decision.reviewer_note.as_deref(),
            &audit,
        )?;
        drop(storage);

        Ok(ApprovalResolutionDto {
            proposal_id: decision.proposal_id.clone(),
            status: final_status,
            os_auth_verified,
        })
    }

    /// Trigger a consolidated batch review prompt via [`PlatformAdapters`] when
    /// the policy threshold or scheduled review window is met.
    pub fn flush_batch_review_if_due(
        &self,
        current_hhmm: &str,
        resolved_at: &str,
    ) -> Result<Vec<ApprovalResolutionDto>, CoreError> {
        let policy = self.get_approval_policy()?.to_batched_policy();
        let pending = self.list_pending_approvals()?;
        let pending_count = pending.len() as u32;
        if !policy.should_trigger_batch_review(pending_count, current_hhmm) {
            return Ok(Vec::new());
        }

        let decisions = self
            .adapters
            .approval_prompter
            .prompt_batch_review(&pending)?;
        let mut results = Vec::with_capacity(decisions.len());
        for decision in &decisions {
            results.push(self.resolve_approval(decision, resolved_at)?);
        }
        Ok(results)
    }

    /// Count persisted audit log entries.
    pub fn count_audit_logs(&self) -> Result<u64, CoreError> {
        self.lock_storage()?.count_audit_logs()
    }

    /// Day-2 Credentials Contract: `list_credentials`.
    ///
    /// Returns only sanitized credential metadata — never plaintext secrets.
    /// When no credential metadata rows exist, avoids touching the encrypted
    /// store entirely (preserving lazy `KeyStore` short-circuiting).
    pub fn list_credentials(
        &self,
    ) -> Result<Vec<CredentialSummaryDto>, CoreError> {
        let _cred_guard = self.lock_credential_ops()?;
        let records = self.lock_storage()?.list_credential_metadata()?;
        if records.is_empty() {
            return Ok(Vec::new());
        }

        let configured_keys = match &self.credential_store {
            Some(store) => store.list_configured_keys()?,
            None => std::collections::BTreeSet::new(),
        };
        let needs_fallback_previews = records.iter().any(|rec| {
            rec.masked_preview.is_none()
                && configured_keys
                    .contains(&(rec.service_namespace.clone(), rec.id.clone()))
        });
        let fallback_previews = if needs_fallback_previews {
            match &self.credential_store {
                Some(store) => store.list_configured_previews()?,
                None => std::collections::BTreeMap::new(),
            }
        } else {
            std::collections::BTreeMap::new()
        };

        Ok(records
            .into_iter()
            .map(|rec| {
                let key = (rec.service_namespace.clone(), rec.id.clone());
                let configured = configured_keys.contains(&key);
                let masked_preview = if configured {
                    rec.masked_preview
                        .or_else(|| fallback_previews.get(&key).cloned())
                } else {
                    None
                };
                CredentialSummaryDto {
                    id: rec.id,
                    label: rec.label,
                    kind: rec.kind,
                    account_or_provider: rec.account_or_provider,
                    updated_at: rec.updated_at,
                    configured,
                    masked_preview,
                }
            })
            .collect())
    }

    /// Day-2 Credentials Contract: `save_credential`.
    ///
    /// Serialized via `credential_op_lock`, validates inputs, encrypts the
    /// secret via [`LazyCredentialStore`], persists sanitized metadata + audit
    /// log in `SQLite` (with full rollback on failure, including namespace
    /// changes), and returns the sanitized [`CredentialSummaryDto`] without
    /// any plaintext material.
    pub fn save_credential(
        &self,
        req: &SaveCredentialRequest,
    ) -> Result<CredentialSummaryDto, CoreError> {
        let id = validate_credential_id(&req.id)?;
        let label = validate_credential_text("label", &req.label)?;
        let account_or_provider = validate_credential_text(
            "accountOrProvider",
            &req.account_or_provider,
        )?;
        validate_credential_secret(&req.secret)?;

        let store = self.credential_store.as_ref().ok_or_else(|| {
            CoreError::Credential(
                "credential store is not configured".to_owned(),
            )
        })?;

        let _cred_guard = self.lock_credential_ops()?;
        let existing = self.lock_storage()?.get_credential_metadata(id)?;
        let service_namespace = req.kind.service_namespace();
        let credential_ref = format!("{service_namespace}:{id}");
        let secret = SecretString::new(req.secret.as_str());

        let namespace_changed = existing
            .as_ref()
            .is_some_and(|prev| prev.service_namespace != service_namespace);
        let previous_same_ns_secret =
            if existing.is_some() && !namespace_changed {
                store.get(service_namespace, id)?
            } else {
                None
            };

        store.set(service_namespace, id, &secret)?;

        let now_secs = unix_now_secs();
        let updated_at = format_unix_rfc3339(now_secs);
        let created_at = existing
            .as_ref()
            .map_or_else(|| updated_at.clone(), |r| r.created_at.clone());
        let masked_preview = Some(mask_secret_preview(req.secret.as_str()));
        let record = CredentialMetadataRecord {
            id: id.to_owned(),
            label: label.clone(),
            kind: req.kind,
            account_or_provider: account_or_provider.clone(),
            service_namespace: service_namespace.to_owned(),
            credential_ref: credential_ref.clone(),
            masked_preview: masked_preview.clone(),
            updated_at: updated_at.clone(),
            created_at,
        };
        let audit = NewAuditLog {
            id: Uuid::new_v4().to_string(),
            actor: "ipc_client".to_owned(),
            action: "credential.save".to_owned(),
            affected_count: 1,
            os_auth_verified: false,
            detail_json: serde_json::json!({
                "credentialId": id,
                "kind": req.kind,
                "accountOrProvider": account_or_provider,
                "credentialRef": credential_ref,
            })
            .to_string(),
            created_at: now_secs,
        };

        let db_result = self
            .lock_storage()?
            .upsert_credential_metadata_with_audit(&record, &audit);
        if let Err(err) = db_result {
            if existing.is_none() || namespace_changed {
                // Roll back the newly written entry in the new namespace while
                // leaving any prior namespace untouched.
                let _ = store.delete(service_namespace, id);
            } else if let Some(prev_secret) = previous_same_ns_secret {
                let _ = store.set(service_namespace, id, &prev_secret);
            }
            return Err(err);
        }

        if let Some(prev) = existing
            && prev.service_namespace != service_namespace
        {
            let _ = store.delete(&prev.service_namespace, id);
        }

        tracing::info!(
            credential_id = %id,
            kind = req.kind.as_str(),
            "saved encrypted credential metadata"
        );

        Ok(CredentialSummaryDto {
            id: id.to_owned(),
            label,
            kind: req.kind,
            account_or_provider,
            updated_at,
            configured: true,
            masked_preview,
        })
    }

    /// Read a decrypted credential secret solely for Rust-side clipboard copy
    /// (`copy_credential_secret`), writing a sanitized audit entry and never
    /// returning plaintext across the `WebView` boundary.
    pub fn get_credential_secret_for_copy(
        &self,
        id: &str,
    ) -> Result<Option<(SecretString, Option<String>)>, CoreError> {
        let id = validate_credential_id(id)?;
        let Some(store) = &self.credential_store else {
            return Ok(None);
        };
        let _cred_guard = self.lock_credential_ops()?;
        let meta = self.lock_storage()?.get_credential_metadata(id)?;
        let Some(meta) = meta else {
            return Ok(None);
        };
        let Some(secret) = store.get(&meta.service_namespace, id)? else {
            return Ok(None);
        };
        let preview = meta
            .masked_preview
            .or_else(|| Some(mask_secret_preview(secret.expose())));
        let audit = NewAuditLog {
            id: Uuid::new_v4().to_string(),
            actor: "gui_user".to_owned(),
            action: "credential.copy".to_owned(),
            affected_count: 1,
            os_auth_verified: false,
            detail_json: serde_json::json!({
                "credentialId": id,
                "kind": meta.kind,
            })
            .to_string(),
            created_at: unix_now_secs(),
        };
        self.lock_storage()?.insert_audit_log(&audit)?;
        Ok(Some((secret, preview)))
    }

    /// Day-2 Credentials Contract: `delete_credential`.
    ///
    /// Serialized via `credential_op_lock`, removes the encrypted secret and
    /// `SQLite` metadata (idempotent `{ deleted: false }` when absent), and
    /// writes an audit log reflecting the exact deletion outcome.
    pub fn delete_credential(
        &self,
        id: &str,
    ) -> Result<DeleteCredentialResponse, CoreError> {
        let id = validate_credential_id(id)?;
        let store = self.credential_store.as_ref().ok_or_else(|| {
            CoreError::Credential(
                "credential store is not configured".to_owned(),
            )
        })?;

        let _cred_guard = self.lock_credential_ops()?;
        let existing = self.lock_storage()?.get_credential_metadata(id)?;
        let removed_secret = if let Some(prev) = &existing {
            store.delete(&prev.service_namespace, id)?
        } else {
            false
        };

        let now_secs = unix_now_secs();
        let audit_id = Uuid::new_v4().to_string();
        let deleted =
            self.lock_storage()?.delete_credential_metadata_with_audit(
                id,
                removed_secret,
                &audit_id,
                "ipc_client",
                now_secs,
            )?;

        tracing::info!(
            credential_id = %id,
            deleted,
            "processed credential deletion"
        );

        Ok(DeleteCredentialResponse { deleted })
    }

    /// Check whether a credential exists in both metadata and encrypted store
    /// without exposing plaintext.
    pub fn credential_exists(&self, id: &str) -> Result<bool, CoreError> {
        let id = validate_credential_id(id)?;
        let _cred_guard = self.lock_credential_ops()?;
        let Some(record) = self.lock_storage()?.get_credential_metadata(id)?
        else {
            return Ok(false);
        };
        let Some(store) = &self.credential_store else {
            return Ok(false);
        };
        store.contains(&record.service_namespace, id)
    }

    /// Read a decrypted AI provider API key from [`LazyCredentialStore`] by
    /// `credential_id` without ever exposing it to DTOs or logs.
    pub fn get_ai_credential_secret(
        &self,
        credential_id: &str,
    ) -> Result<Option<SecretString>, CoreError> {
        let id = validate_credential_id(credential_id)?;
        let Some(store) = &self.credential_store else {
            return Ok(None);
        };
        if let Some(secret) = store.get(AI_CREDENTIAL_SERVICE, id)? {
            return Ok(Some(secret));
        }
        let meta = self.lock_storage()?.get_credential_metadata(id)?;
        if let Some(meta) = meta {
            return store.get(&meta.service_namespace, id);
        }
        Ok(None)
    }

    /// Phase 3A Contract #1: `get_ai_config`.
    pub fn get_ai_config(&self) -> Result<AiEngineConfigDto, CoreError> {
        self.lock_storage()?.get_ai_config()
    }

    /// Phase 3A Contract #2: `save_ai_config`.
    ///
    /// Validates endpoints/thresholds/CLI arguments, persists only
    /// `credentialId` references (never plaintext secrets), synchronizes
    /// `otpBypassSilent` with `notification_policy`, and refreshes live
    /// provider labels in `runtime_info`.
    pub fn save_ai_config(
        &self,
        config: &AiEngineConfigDto,
    ) -> Result<AiEngineConfigDto, CoreError> {
        validate_ai_engine_config(config)?;
        let saved = self
            .lock_storage()?
            .save_ai_config(config, unix_now_secs())?;
        if let Ok(mut info) = self.runtime_info.lock() {
            info.decision_provider = if !saved.decision_slot.enabled
                || saved.decision_slot.provider
                    == DecisionSlotProvider::Disabled
            {
                "disabled".to_owned()
            } else {
                saved.decision_slot.provider.as_str().to_owned()
            };
            saved
                .generative_slot
                .provider
                .as_str()
                .clone_into(&mut info.generative_provider);
        }
        Ok(saved)
    }

    /// Load active global preference prompt (`user_profile_prompts` with
    /// fallback to `ai_config.global_preference_prompt`).
    pub fn get_active_preference_prompt(&self) -> Result<String, CoreError> {
        self.lock_storage()?.get_active_preference_prompt()
    }

    /// Load persisted ACP forwarding configuration.
    pub fn get_acp_config(&self) -> Result<AcpConfigDto, CoreError> {
        self.lock_storage()?.get_acp_config()
    }

    /// Validate and persist ACP forwarding configuration.
    pub fn save_acp_config(
        &self,
        config: &AcpConfigDto,
    ) -> Result<AcpConfigDto, CoreError> {
        self.lock_storage()?
            .save_acp_config(config, unix_now_secs())
    }

    /// Phase 3A Contract #7: `get_notification_policy`.
    pub fn get_notification_policy(
        &self,
    ) -> Result<NotificationPolicyDto, CoreError> {
        self.lock_storage()?.get_notification_policy()
    }

    /// Phase 3A Contract #8: `save_notification_policy`.
    pub fn save_notification_policy(
        &self,
        policy: &NotificationPolicyDto,
    ) -> Result<NotificationPolicyDto, CoreError> {
        validate_notification_policy(policy)?;
        self.lock_storage()?
            .save_notification_policy(policy, unix_now_secs())
    }

    /// Return whether global silent mode is active for system notifications.
    pub fn is_global_silent_mode(&self) -> bool {
        self.global_silent_mode.load(Ordering::Relaxed)
    }

    /// Toggle global silent mode for system notifications.
    pub fn set_global_silent_mode(&self, enabled: bool) {
        self.global_silent_mode.store(enabled, Ordering::Relaxed);
    }

    /// Pure-Rust entry point for dispatching a system notification through
    /// [`PlatformAdapters::notification_sink`].
    ///
    /// Checks `global_silent_mode` and quiet hours (`is_in_quiet_hours`) under
    /// a brief `Storage` lock and releases the lock before invoking
    /// `notification_sink.send`. `Urgency::Silent` is always suppressed;
    /// `Urgency::Instant` (and non-silent alerts) bypass `digest_buffer`
    /// batching and deliver immediately unless gated by silent mode / quiet
    /// hours (with standard OTP bypass rules when `otp_code` is present).
    /// Returns `Ok(true)` if dispatched or `Ok(false)` if suppressed.
    pub fn send_system_notification(
        &self,
        payload: &NotificationPayload,
        current_hhmm: Option<&str>,
    ) -> Result<bool, CoreError> {
        if payload.urgency == Urgency::Silent {
            return Ok(false);
        }

        let policy = {
            let storage = self.lock_storage()?;
            storage.get_notification_policy()?
        };

        let has_otp = payload
            .otp_code
            .as_deref()
            .is_some_and(|code| !code.trim().is_empty());

        if self.is_global_silent_mode()
            && !(has_otp && policy.otp_bypass_silent)
        {
            return Ok(false);
        }

        let hhmm = current_hhmm
            .map_or_else(|| format_local_hhmm(unix_now_secs()), str::to_owned);
        if is_in_quiet_hours(&policy, &hhmm)
            && !(has_otp && policy.otp_bypass_quiet_hours)
        {
            return Ok(false);
        }

        self.adapters.notification_sink.send(payload)?;
        Ok(true)
    }

    /// Route a triaged mail event through the Wind Chime 3-tier notification
    /// scheduler using the persisted policy and injected [`NotificationSink`].
    ///
    /// Never holds the `Storage` mutex across [`NotificationSink::send`].
    pub fn route_bell_notification(
        &self,
        event: &BellMailEvent,
        current_hhmm: &str,
    ) -> Result<BellRouteOutcome, CoreError> {
        let (action, mask_otp) = {
            let storage = self.lock_storage()?;
            let policy = storage.get_notification_policy()?;
            let mask_otp = storage
                .get_privacy_settings()
                .is_ok_and(|p| p.mask_otp_in_display);
            let res = prepare_bell_dispatch(
                &storage,
                &policy,
                event,
                current_hhmm,
                unix_now_secs(),
            );
            drop(storage);
            (res?, mask_otp)
        };
        match action {
            PreparedBellAction::SendInstant {
                mut payload,
                bypassed_silent,
                bypassed_quiet_hours,
            } => {
                if mask_otp {
                    let known_otp = payload.otp_code.take();
                    let (masked_title, _) = crate::triage::redact_otp_in_text(
                        &payload.title,
                        known_otp.as_deref(),
                        crate::triage::OTP_DISPLAY_MASK,
                        &event.subject,
                        &payload.body,
                    );
                    let (masked_body, _) = crate::triage::redact_otp_in_text(
                        &payload.body,
                        known_otp.as_deref(),
                        crate::triage::OTP_DISPLAY_MASK,
                        &event.subject,
                        &payload.body,
                    );
                    payload.title = masked_title;
                    payload.body = masked_body;
                }
                self.adapters.notification_sink.send(&payload)?;
                Ok(BellRouteOutcome::SentInstant {
                    payload,
                    bypassed_silent,
                    bypassed_quiet_hours,
                })
            }
            PreparedBellAction::QueuedDigest {
                buffer_id,
                deferred_by_quiet_hours,
            } => Ok(BellRouteOutcome::QueuedDigest {
                buffer_id,
                deferred_by_quiet_hours,
            }),
            PreparedBellAction::SuppressedSilent => {
                Ok(BellRouteOutcome::SuppressedSilent)
            }
        }
    }

    /// Flush due persistent `digest_buffer` notifications through the injected
    /// [`NotificationSink`].
    pub fn flush_digest_notifications(
        &self,
        current_hhmm: &str,
        last_fixed_flush_hhmm: Option<&str>,
        force: bool,
    ) -> Result<DigestFlushOutcome, CoreError> {
        self.flush_digest_notifications_with_key(
            current_hhmm,
            current_hhmm,
            last_fixed_flush_hhmm,
            force,
        )
    }

    /// Flush due persistent `digest_buffer` notifications using a caller-
    /// provided dedupe slot key (for example `"YYYY-MM-DD HH:MM"` so identical
    /// wall-clock slots flush on consecutive calendar days).
    ///
    /// Never holds the `Storage` mutex across [`NotificationSink::send_digest_batch`].
    pub fn flush_digest_notifications_with_key(
        &self,
        current_hhmm: &str,
        current_slot_key: &str,
        last_fixed_flush_key: Option<&str>,
        force: bool,
    ) -> Result<DigestFlushOutcome, CoreError> {
        let now_secs = unix_now_secs();
        let prepared = {
            let storage = self.lock_storage()?;
            let policy = storage.get_notification_policy()?;
            let res = prepare_due_digest_batch(
                &storage,
                &policy,
                current_hhmm,
                current_slot_key,
                now_secs,
                last_fixed_flush_key,
                force,
            );
            drop(storage);
            res?
        };
        match prepared {
            PreparedDigestBatch::Empty => Ok(DigestFlushOutcome::Empty),
            PreparedDigestBatch::StaleOnly { stale_ids } => {
                let _ =
                    self.lock_storage()?.mark_digest_items_flushed_with_batch(
                        &stale_ids, now_secs, None,
                    )?;
                Ok(DigestFlushOutcome::Empty)
            }
            PreparedDigestBatch::DeferredQuietHours { pending_count } => {
                Ok(DigestFlushOutcome::DeferredQuietHours { pending_count })
            }
            PreparedDigestBatch::NotDueYet { pending_count } => {
                Ok(DigestFlushOutcome::NotDueYet { pending_count })
            }
            PreparedDigestBatch::Due {
                live_ids,
                stale_ids,
                batch,
            } => {
                self.adapters.notification_sink.send_digest_batch(&batch)?;
                let item_count = live_ids.len();
                let mut all_ids = live_ids;
                all_ids.extend(stale_ids);
                let _ =
                    self.lock_storage()?.mark_digest_items_flushed_with_batch(
                        &all_ids,
                        now_secs,
                        Some(&batch.batch_id),
                    )?;
                Ok(DigestFlushOutcome::Flushed {
                    item_count,
                    payload: batch.summary,
                })
            }
        }
    }

    /// Query live messages associated with a flushed digest batch (`JSO-444`).
    pub fn list_digest_batch_messages(
        &self,
        batch_id: &str,
    ) -> Result<ListDigestBatchResponseDto, CoreError> {
        let trimmed = batch_id.trim();
        if trimmed.is_empty() || trimmed != batch_id {
            return Err(CoreError::InvalidInput(
                "batch_id must be non-empty without surrounding whitespace"
                    .to_owned(),
            ));
        }
        if trimmed.len() > 128 {
            return Err(CoreError::InvalidInput(
                "batch_id exceeds 128 characters".to_owned(),
            ));
        }
        self.lock_storage()?.list_digest_batch_messages(trimmed)
    }

    /// Evaluate `reply_capable` for a persisted message using its stored
    /// headers and account email (falling back safely on storage error).
    pub fn compute_message_reply_capable(
        &self,
        message_id: &str,
        from_email: &str,
        has_otp: bool,
    ) -> bool {
        self.lock_storage()
            .and_then(|storage| {
                storage
                    .load_message_reply_capable(message_id, from_email, has_otp)
            })
            .unwrap_or_else(|_| {
                crate::bell::compute_reply_capable(
                    from_email, None, None, false, has_otp,
                )
            })
    }

    /// Count pending unflushed entries in `digest_buffer`.
    pub fn count_pending_digest_items(&self) -> Result<u64, CoreError> {
        self.lock_storage()?.count_pending_digest_items()
    }

    /// Phase 3A Contract #4: `list_rules`.
    pub fn list_rules(&self) -> Result<RulesListResponseDto, CoreError> {
        self.lock_storage()?.list_rules_and_memories()
    }

    /// Phase 3A Contract #5: `mark_message_triage`.
    pub fn mark_message_triage(
        &self,
        req: &MarkMessageTriageRequest,
    ) -> Result<MarkMessageTriageResponseDto, CoreError> {
        self.lock_storage()?
            .mark_message_triage(req, unix_now_secs())
    }

    /// Phase 3A Contract #6: `delete_rule`.
    pub fn delete_rule(
        &self,
        rule_id: &str,
    ) -> Result<DeleteRuleResponseDto, CoreError> {
        self.lock_storage()?
            .delete_rule_with_audit(rule_id, unix_now_secs())
    }

    /// Evaluate enabled L0 hard rules against `input` and increment `hit_count`
    /// atomically on match (`< 5ms`, `0` tokens).
    pub fn evaluate_and_record_l0_rule(
        &self,
        input: &L0EvalInput<'_>,
    ) -> Result<Option<L0RuleMatch>, CoreError> {
        self.lock_storage()?
            .evaluate_and_record_l0_rule(input, unix_now_secs())
    }

    /// List category natural-language prompt specifications for L2 prompt
    /// assembly.
    pub fn list_categories_for_prompt(
        &self,
    ) -> Result<Vec<CategoryPromptRecord>, CoreError> {
        self.lock_storage()?.list_categories_for_prompt()
    }

    /// Fetch `(category_name, default_urgency)` for a category ID.
    pub fn get_category_meta(
        &self,
        category_id: &str,
    ) -> Result<Option<(String, crate::domain::Urgency)>, CoreError> {
        self.lock_storage()?.get_category_meta(category_id)
    }

    /// List active `correction_memory` records for L2 Top-K few-shot recall.
    pub fn list_active_correction_memories(
        &self,
    ) -> Result<Vec<CorrectionMemoryRecord>, CoreError> {
        self.lock_storage()?.list_active_correction_memories()
    }

    /// Load a message snapshot for 3-layer triage evaluation.
    pub fn get_message_for_triage(
        &self,
        message_id: &str,
    ) -> Result<Option<TriageMessageSnapshot>, CoreError> {
        self.lock_storage()?.get_message_for_triage(message_id)
    }

    /// Load message snapshots for `(account_id, remote_folder, remote_uids)`
    /// arrived in a sync batch.
    pub fn list_messages_for_triage_by_folder_uids(
        &self,
        account_id: &str,
        remote_folder: &str,
        remote_uids: &[u32],
    ) -> Result<Vec<TriageMessageSnapshot>, CoreError> {
        self.lock_storage()?
            .list_messages_for_triage_by_folder_uids(
                account_id,
                remote_folder,
                remote_uids,
            )
    }

    /// Load message snapshots for `(account_id, remote_uids)` arrived in a sync
    /// batch.
    pub fn list_messages_for_triage_by_uids(
        &self,
        account_id: &str,
        remote_uids: &[u32],
    ) -> Result<Vec<TriageMessageSnapshot>, CoreError> {
        self.lock_storage()?
            .list_messages_for_triage_by_uids(account_id, remote_uids)
    }

    /// Count inbox messages eligible for batch AI classification (`scope`).
    pub fn count_messages_for_batch_triage(
        &self,
        account_id: Option<&str>,
        scope: BatchTriageScope,
    ) -> Result<u32, CoreError> {
        self.lock_storage()?
            .count_messages_for_batch_triage(account_id, scope)
    }

    /// Load one Keyset-paginated slice of [`TriageMessageSnapshot`] for batch
    /// classification without materializing the full inbox in memory.
    pub fn list_triage_snapshots_page(
        &self,
        account_id: Option<&str>,
        scope: BatchTriageScope,
        cursor: Option<(i64, &str)>,
        page_size: u32,
    ) -> Result<Vec<TriageMessageSnapshot>, CoreError> {
        self.lock_storage()?
            .list_triage_snapshots_page(account_id, scope, cursor, page_size)
    }

    /// List inbox message IDs eligible for batch AI classification.
    pub fn list_messages_for_batch_triage(
        &self,
        account_id: Option<&str>,
        include_already_triaged: bool,
        limit: u32,
    ) -> Result<Vec<String>, CoreError> {
        self.lock_storage()?.list_messages_for_batch_triage(
            account_id,
            include_already_triaged,
            limit,
        )
    }

    /// Load a single [`TriageMessageSnapshot`] by message ID for batch triage.
    pub fn get_triage_snapshot_by_id(
        &self,
        message_id: &str,
    ) -> Result<Option<TriageMessageSnapshot>, CoreError> {
        self.lock_storage()?.get_triage_snapshot_by_id(message_id)
    }

    /// Ensure every specified message has an up-to-date AI cleaned body cached
    /// at [`crate::CURRENT_TRIAGE_CLEAN_VERSION`].
    pub fn ensure_triage_bodies_cleaned(
        &self,
        message_ids: &[String],
    ) -> Result<std::collections::HashMap<String, String>, CoreError> {
        self.lock_storage()?
            .ensure_triage_bodies_cleaned(message_ids)
    }

    /// Atomically persist a 3-layer triage outcome to `messages` and
    /// `analysis_records`, returning the newly created `analysis_records.id`.
    pub fn apply_triage_result(
        &self,
        update: &TriagePersistenceUpdate,
    ) -> Result<String, CoreError> {
        self.lock_storage()?.apply_triage_result(update)
    }

    /// Count analysis records persisted for a message.
    pub fn count_analysis_records_for_message(
        &self,
        message_id: &str,
    ) -> Result<u64, CoreError> {
        self.lock_storage()?
            .count_analysis_records_for_message(message_id)
    }

    /// Insert a semantic correction memory record for triage few-shot recall.
    pub fn add_correction_memory_for_triage(
        &self,
        memory: &crate::dto::NewCorrectionMemory,
    ) -> Result<(), CoreError> {
        self.lock_storage()?.insert_correction_memory(memory)
    }

    // -------------------------------------------------------------------------
    // Phase 3B (JSO-388): Analytics ledger, behavior signals & cost statistics
    // -------------------------------------------------------------------------

    /// Append a rich triage ledger record (`list_id`, `rule_id`, `model_id`,
    /// behavior timestamps) to `analysis_records`.
    pub fn record_analysis_entry(
        &self,
        record: &RichAnalysisRecord,
    ) -> Result<(), CoreError> {
        self.lock_storage()?.record_analysis_entry(record)
    }

    /// Phase 3B Contract #1: `record_message_behavior`.
    pub fn record_message_behavior(
        &self,
        req: &RecordMessageBehaviorRequest,
    ) -> Result<RecordMessageBehaviorResponseDto, CoreError> {
        self.lock_storage()?.record_message_behavior(
            &req.message_id,
            req.action,
            unix_now_secs(),
        )
    }

    /// Phase 3B Contract #2: `get_analysis_stats`.
    pub fn get_analysis_stats(
        &self,
        window_days: Option<u32>,
    ) -> Result<AnalysisStatsDto, CoreError> {
        let days = window_days.unwrap_or(DEFAULT_STATS_WINDOW_DAYS);
        self.lock_storage()?
            .get_analysis_stats(days, unix_now_secs())
    }

    /// Archive and prune `analysis_records` older than `retention_days` (365 by
    /// default).
    pub fn archive_old_analysis_records(
        &self,
        retention_days: Option<u32>,
    ) -> Result<LedgerArchiveOutcome, CoreError> {
        let days = retention_days.unwrap_or(DEFAULT_LEDGER_RETENTION_DAYS);
        self.lock_storage()?
            .archive_and_prune_analysis_ledger(days, unix_now_secs())
    }

    // -------------------------------------------------------------------------
    // Phase 3B (JSO-389): 3-tier rule distillation & atomic snapshot rollback
    // -------------------------------------------------------------------------

    /// Phase 3B Contract #3: `list_distillation_runs`.
    pub fn list_distillation_runs(
        &self,
        limit: Option<u32>,
    ) -> Result<ListDistillationRunsResponseDto, CoreError> {
        self.lock_storage()?
            .list_distillation_runs(limit.unwrap_or(50))
    }

    /// Phase 3B Contract #4: `run_distillation`.
    pub fn run_distillation(
        &self,
        tier: DistillationTier,
    ) -> Result<DistillationRunSummaryDto, CoreError> {
        let now_secs = unix_now_secs();
        let hhmm = format_local_hhmm(now_secs);
        self.run_distillation_at(tier, &hhmm, now_secs)
    }

    /// Execute a distillation run at an explicit wall-clock timestamp and
    /// `HH:MM` window label (used by the background scheduler and deterministic
    /// tests).
    pub fn run_distillation_at(
        &self,
        tier: DistillationTier,
        current_hhmm: &str,
        now_secs: i64,
    ) -> Result<DistillationRunSummaryDto, CoreError> {
        self.run_distillation_with_options(
            tier,
            current_hhmm,
            now_secs,
            None,
            None,
        )
    }

    /// Collect 30-day context for monthly L2 AI profile synthesis while
    /// guarding `< 30` effective-message cold starts.
    pub fn collect_monthly_profile_context(
        &self,
        now_secs: i64,
    ) -> Result<Option<crate::MonthlyProfileContext>, CoreError> {
        self.lock_storage()?
            .collect_monthly_profile_context(now_secs)
    }

    /// Execute a distillation run with optional UI locale formatting and an
    /// L2-synthesized monthly user profile prompt.
    pub fn run_distillation_with_options(
        &self,
        tier: DistillationTier,
        current_hhmm: &str,
        now_secs: i64,
        locale: Option<&str>,
        synthesized_profile: Option<&crate::MonthlySynthesizedProfile>,
    ) -> Result<DistillationRunSummaryDto, CoreError> {
        let mut storage = self.lock_storage()?;
        let policy = storage.get_approval_policy()?.to_batched_policy();
        storage.run_distillation_with_options(
            tier,
            &policy,
            current_hhmm,
            now_secs,
            locale,
            synthesized_profile,
        )
    }

    /// Phase 3B Contract #5: `rollback_distillation_run`.
    pub fn rollback_distillation_run(
        &self,
        run_id: &str,
    ) -> Result<RollbackDistillationRunResponseDto, CoreError> {
        self.lock_storage()?
            .rollback_distillation_run(run_id, unix_now_secs())
    }

    /// Return the currently active monthly preference profile prompt, if any.
    pub fn get_active_user_profile(
        &self,
    ) -> Result<Option<UserProfilePromptDto>, CoreError> {
        self.lock_storage()?.get_active_user_profile()
    }

    /// Manually update (or clear) the active user preference profile prompt,
    /// creating a new versioned `user_profile_prompts` row (`distill_run_id =
    /// NULL`) and keeping `ai_config.global_preference_prompt` synchronized.
    pub fn update_user_profile_prompt(
        &self,
        req: &crate::UpdateUserProfilePromptRequest,
    ) -> Result<crate::UpdateUserProfilePromptResponseDto, CoreError> {
        self.lock_storage()?
            .update_user_profile_prompt(&req.prompt_text, unix_now_secs())
    }

    // -------------------------------------------------------------------------
    // Phase 4A (JSO-390): CleanupGuard, idempotent outbox, batch approval &
    // unsubscribe persistence helpers
    // -------------------------------------------------------------------------

    /// Add or update a cleanup protection whitelist entry.
    pub fn upsert_whitelist_entry(
        &self,
        entry: &NewWhitelistEntry,
    ) -> Result<(), CoreError> {
        self.lock_storage()?.upsert_whitelist_entry(entry)
    }

    /// List all cleanup protection whitelist entries.
    pub fn list_whitelist_entries(
        &self,
    ) -> Result<Vec<WhitelistEntryDto>, CoreError> {
        self.lock_storage()?.list_whitelist_entries()
    }

    /// Delete a cleanup protection whitelist entry by ID.
    pub fn delete_whitelist_entry(&self, id: &str) -> Result<bool, CoreError> {
        self.lock_storage()?.delete_whitelist_entry(id)
    }

    /// Update `list_id`, `list_unsubscribe`, and `list_unsub_post` headers on a
    /// stored message.
    pub fn set_message_list_headers(
        &self,
        message_id: &str,
        list_id: Option<&str>,
        list_unsubscribe: Option<&str>,
        list_unsub_post: Option<&str>,
    ) -> Result<bool, CoreError> {
        self.lock_storage()?.set_message_list_headers(
            message_id,
            list_id,
            list_unsubscribe,
            list_unsub_post,
        )
    }

    /// Update `folder_role` (`inbox` / `archive` / `trash` / `expunged`) on a
    /// stored message.
    pub fn set_message_folder_role(
        &self,
        message_id: &str,
        role: &str,
    ) -> Result<bool, CoreError> {
        self.lock_storage()?
            .set_message_folder_role(message_id, role)
    }

    /// Load unsubscribe headers for `message_id`.
    pub fn get_message_unsubscribe_info(
        &self,
        message_id: &str,
    ) -> Result<Option<MessageUnsubscribeInfo>, CoreError> {
        let id = validate_message_id(message_id)?;
        self.lock_storage()?.get_message_unsubscribe_info(id)
    }

    /// Persist an `audit_logs` record for an unsubscribe outcome.
    pub fn record_unsubscribe_audit(
        &self,
        message_id: &str,
        result: &UnsubscribeSenderResponseDto,
        actor: &str,
    ) -> Result<String, CoreError> {
        self.lock_storage()?.record_unsubscribe_audit(
            message_id,
            result,
            actor,
            unix_now_secs(),
        )
    }

    /// Phase 4A Contract #6: `plan_cleanup` (strictly read-only dry run).
    pub fn plan_cleanup(
        &self,
        req: &PlanCleanupRequest,
    ) -> Result<CleanupPlanDto, CoreError> {
        self.lock_storage()?.plan_cleanup(req, unix_now_secs())
    }

    /// Phase 4A Contract #7: `execute_cleanup`.
    pub fn execute_cleanup(
        &self,
        req: &ExecuteCleanupRequest,
    ) -> Result<ExecuteCleanupResponseDto, CoreError> {
        let now_secs = unix_now_secs();
        let hhmm = format_local_hhmm(now_secs);
        let mut storage = self.lock_storage()?;
        let policy = storage.get_approval_policy()?.to_batched_policy();
        storage.execute_cleanup(req, &policy, &hhmm, now_secs)
    }

    /// Phase 4A Contract #8: `resolve_approval_batch`.
    ///
    /// Processes each decision atomically without holding the `Storage` mutex
    /// across [`OsAuthVerifier::verify`]. Any OS auth failure, cancellation, or
    /// adapter error fails closed (`status: failed`, `osAuthVerified: false`)
    /// without blocking other items in the batch.
    pub fn resolve_approval_batch(
        &self,
        req: &ResolveApprovalBatchRequest,
    ) -> Result<ResolveApprovalBatchResponseDto, CoreError> {
        let mut results = Vec::with_capacity(req.decisions.len());
        let now_secs = unix_now_secs();

        {
            let mut storage = self.lock_storage()?;
            let _ = storage.expire_stale_approvals(now_secs)?;
        }

        for decision in &req.decisions {
            let prepared = {
                let mut storage = self.lock_storage()?;
                let res = storage.prepare_approval_decision(decision, now_secs);
                drop(storage);
                res
            };

            let ctx = match prepared {
                Ok(ctx) => ctx,
                Err(err) => {
                    results.push(BatchApprovalItemResultDto {
                        proposal_id: decision.proposal_id.clone(),
                        status: BatchApprovalResultStatus::Failed,
                        os_auth_verified: false,
                        message: err.to_string(),
                    });
                    continue;
                }
            };

            match ctx {
                PreparedApprovalContext::ImmediateOutcome(outcome) => {
                    results.push(outcome);
                }
                PreparedApprovalContext::NeedsExecution {
                    record,
                    decision,
                } => {
                    let os_auth_verified = false;

                    let outcome = {
                        let mut storage = self.lock_storage()?;
                        let res = storage.apply_approved_proposal_atomic(
                            &record,
                            decision.reviewer_note.as_deref(),
                            os_auth_verified,
                            now_secs,
                        );
                        drop(storage);
                        res
                    };

                    match outcome {
                        Ok(item) => results.push(item),
                        Err(err) => {
                            results.push(BatchApprovalItemResultDto {
                                proposal_id: decision.proposal_id,
                                status: BatchApprovalResultStatus::Failed,
                                os_auth_verified: false,
                                message: err.to_string(),
                            });
                        }
                    }
                }
            }
        }

        Ok(ResolveApprovalBatchResponseDto { results })
    }

    /// Recover any stale `in_flight` outbox rows back to `pending` on startup.
    pub fn recover_in_flight_mutations(&self) -> Result<u64, CoreError> {
        self.lock_storage()?
            .recover_in_flight_mutations(unix_now_secs())
    }

    /// List accounts with at least one due `pending` mutation in `mutation_queue`.
    pub fn list_accounts_with_due_mutations(
        &self,
    ) -> Result<Vec<String>, CoreError> {
        self.lock_storage()?
            .list_accounts_with_due_mutations(unix_now_secs())
    }

    /// Atomically claim the next due mutation for `account_id` while enforcing
    /// strict per-account FIFO isolation.
    pub fn claim_next_due_mutation_for_account(
        &self,
        account_id: &str,
    ) -> Result<Option<MutationQueueItem>, CoreError> {
        self.lock_storage()?
            .claim_next_due_mutation_for_account(account_id, unix_now_secs())
    }

    /// Mark an `in_flight` mutation completed.
    pub fn mark_mutation_completed(
        &self,
        mutation_id: &str,
    ) -> Result<bool, CoreError> {
        self.lock_storage()?
            .mark_mutation_completed(mutation_id, unix_now_secs())
    }

    /// Record a failed remote mutation attempt with exponential backoff or
    /// `dead_letter` promotion.
    pub fn mark_mutation_failed(
        &self,
        mutation_id: &str,
        error_msg: &str,
    ) -> Result<MutationStatus, CoreError> {
        self.lock_storage()?.mark_mutation_failed(
            mutation_id,
            error_msg,
            unix_now_secs(),
        )
    }

    /// List `mutation_queue` rows optionally filtered by `account_id`.
    pub fn list_mutations(
        &self,
        account_id: Option<&str>,
    ) -> Result<Vec<MutationQueueItem>, CoreError> {
        self.lock_storage()?.list_mutations(account_id)
    }

    /// Explicitly set a message's IMAP `remote_folder`, optional `remote_uid`,
    /// and folder-scoped `remote_uid_valid` flag.
    pub fn set_message_remote_location(
        &self,
        message_id: &str,
        remote_folder: &str,
        remote_uid: Option<u32>,
        remote_uid_valid: bool,
    ) -> Result<bool, CoreError> {
        self.lock_storage()?.set_message_remote_location(
            message_id,
            remote_folder,
            remote_uid,
            remote_uid_valid,
        )
    }

    /// Inspect a message's persisted `(remote_folder, remote_uid, remote_uid_valid)`.
    pub fn get_message_remote_location(
        &self,
        message_id: &str,
    ) -> Result<Option<(String, u32, bool)>, CoreError> {
        self.lock_storage()?.get_message_remote_location(message_id)
    }

    /// Record remote folder/UID updates after an IMAP `UID MOVE` / `UID COPY`
    /// finishes (applying RFC 4315 `COPYUID` remapping or fail-closed invalidation).
    pub fn record_remote_folder_move(
        &self,
        account_id: &str,
        message_ids: &[String],
        old_uids: &[u32],
        dest_folder: &str,
        copied_uids: &BTreeMap<u32, u32>,
    ) -> Result<usize, CoreError> {
        self.lock_storage()?.record_remote_folder_move(
            account_id,
            message_ids,
            old_uids,
            dest_folder,
            copied_uids,
        )
    }

    /// Directly enqueue an idempotent mutation batch into `mutation_queue`.
    #[expect(
        clippy::too_many_arguments,
        reason = "public idempotent enqueue mirrors mutation_queue fields explicitly"
    )]
    pub fn enqueue_mutation_idempotent(
        &self,
        idempotency_key: &str,
        account_id: &str,
        source_folder: &str,
        action: MutationAction,
        message_ids: &[String],
        remote_uids: &[u32],
        audit_id: Option<&str>,
    ) -> Result<Option<String>, CoreError> {
        self.lock_storage()?.enqueue_mutation_idempotent(
            &crate::cleanup::NewMutationBatch {
                idempotency_key,
                account_id,
                source_folder,
                action,
                message_ids,
                remote_uids,
                audit_id,
                now_secs: unix_now_secs(),
            },
        )
    }

    fn lock_storage(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, Storage>, CoreError> {
        self.storage.lock().map_err(|_| CoreError::LockPoisoned)
    }

    fn lock_credential_ops(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, ()>, CoreError> {
        self.credential_op_lock
            .lock()
            .map_err(|_| CoreError::LockPoisoned)
    }

    /// Phase 1 (short lock): reserve an `outbound_replies` row with
    /// `status = 'sending'` after validating single recipient, anti-loop,
    /// length, and `idempotency_key`.
    pub fn prepare_quick_reply_send(
        &self,
        req: &SendQuickReplyRequest,
    ) -> Result<PrepareQuickReplyOutcome, CoreError> {
        let now = unix_now_secs();
        self.lock_storage()?.prepare_quick_reply_send(req, now)
    }

    /// Phase 3 (short lock): persist SMTP delivery outcome (`sent` with
    /// `LOCAL_SENT` isolated message row, `uncertain`, or `failed`) and write
    /// a sanitized audit entry.
    pub fn finalize_quick_reply_send(
        &self,
        prepared: &PreparedQuickReply,
        outcome: &FinalizeQuickReplyInput,
    ) -> Result<SendQuickReplyResponseDto, CoreError> {
        self.lock_storage()?
            .finalize_quick_reply_send(prepared, outcome)
    }

    /// Fetch an outbound quick-reply draft by `reply_id` for retry/inspection.
    pub fn get_outbound_reply(
        &self,
        reply_id: &str,
    ) -> Result<Option<FailedReplyDraftDto>, CoreError> {
        self.lock_storage()?.get_outbound_reply(reply_id)
    }

    /// List persisted audit log entries (`list_audit_logs`).
    pub fn list_audit_logs(
        &self,
        req: &crate::mcp::ListAuditLogsRequest,
    ) -> Result<crate::mcp::ListAuditLogsResponseDto, CoreError> {
        self.lock_storage()?.list_audit_logs(req)
    }

    /// Atomically undo an L2 MCP action by `undoToken` (`undo_audit_action`).
    pub fn undo_audit_action(
        &self,
        undo_token: &str,
    ) -> Result<crate::mcp::UndoAuditActionResponseDto, CoreError> {
        let now = unix_now_secs();
        self.lock_storage()?.undo_audit_action(undo_token, now)
    }

    /// Inspect whether `proposal_id` is an MCP `high_risk_unsubscribe` item
    /// that must run under `IpcDispatcher`'s per-proposal in-flight guard.
    pub fn is_mcp_unsubscribe_proposal(
        &self,
        proposal_id: &str,
    ) -> Result<bool, CoreError> {
        self.lock_storage()?
            .is_mcp_unsubscribe_proposal(proposal_id)
    }

    /// Prepare an MCP `high_risk_unsubscribe` decision inside a short `Storage`
    /// lock prior to executing external RFC 8058 HTTP requests lock-free.
    pub fn prepare_mcp_unsubscribe_execution(
        &self,
        decision: &ApprovalDecisionDto,
    ) -> Result<McpUnsubscribePrepareOutcome, CoreError> {
        self.lock_storage()?
            .prepare_mcp_unsubscribe_execution(decision, unix_now_secs())
    }

    /// Finalize an MCP `high_risk_unsubscribe` decision atomically after
    /// external RFC 8058 execution completes.
    pub fn finalize_mcp_unsubscribe_execution(
        &self,
        prepared: &PreparedMcpUnsubscribe,
        result: &UnsubscribeSenderResponseDto,
    ) -> Result<BatchApprovalItemResultDto, CoreError> {
        self.lock_storage()?.finalize_mcp_unsubscribe_execution(
            prepared,
            result,
            unix_now_secs(),
        )
    }

    /// Inspect whether `proposal_id` is an MCP `send_email` item that must run
    /// under `IpcDispatcher`'s per-proposal in-flight guard.
    pub fn is_mcp_send_email_proposal(
        &self,
        proposal_id: &str,
    ) -> Result<bool, CoreError> {
        self.lock_storage()?.is_mcp_send_email_proposal(proposal_id)
    }

    /// Prepare an MCP `send_email` decision inside a short `Storage` lock prior
    /// to executing external SMTP delivery lock-free.
    pub fn prepare_mcp_send_email_execution(
        &self,
        decision: &ApprovalDecisionDto,
    ) -> Result<crate::McpSendEmailPrepareOutcome, CoreError> {
        self.lock_storage()?
            .prepare_mcp_send_email_execution(decision, unix_now_secs())
    }

    /// Finalize an MCP `send_email` decision atomically after external SMTP
    /// delivery completes.
    pub fn finalize_mcp_send_email_execution(
        &self,
        prepared: &crate::PreparedMcpSendEmail,
        outcome: Result<&crate::SendMailResponseDto, &str>,
    ) -> Result<BatchApprovalItemResultDto, CoreError> {
        self.lock_storage()?.finalize_mcp_send_email_execution(
            prepared,
            outcome,
            unix_now_secs(),
        )
    }

    /// Execute `archive`, `trash`, or `expunge` directly after explicit user
    /// confirmation inside the assistant UI (zero `approval_queue` inserts).
    pub fn execute_assistant_confirmed_cleanup(
        &self,
        message_ids: &[String],
        action: crate::cleanup::CleanupAction,
        reason: Option<&str>,
        daemon_connected: bool,
    ) -> Result<crate::mcp::storage_ops::AssistantDirectCleanupOutcome, CoreError>
    {
        self.lock_storage()?.execute_assistant_confirmed_cleanup(
            message_ids,
            action,
            reason,
            daemon_connected,
            unix_now_secs(),
        )
    }

    /// Create a category directly after explicit user confirmation inside the
    /// assistant UI, preserving `undoToken`.
    pub fn assistant_create_category(
        &self,
        req: &crate::mcp::types::McpCreateCategoryRequest,
    ) -> Result<crate::mcp::types::McpCategoryWriteResponseDto, CoreError> {
        self.lock_storage()?
            .assistant_create_category(req, unix_now_secs())
    }

    /// Classify messages directly after explicit user confirmation inside the
    /// assistant UI, preserving `undoToken`.
    pub fn assistant_classify_messages(
        &self,
        req: &crate::mcp::types::McpClassifyMessagesRequest,
    ) -> Result<crate::mcp::types::McpClassifyMessagesResponseDto, CoreError>
    {
        self.lock_storage()?
            .assistant_classify_messages(req, unix_now_secs())
    }

    /// Apply a classification rule directly after explicit user confirmation
    /// inside the assistant UI, preserving `undoToken`.
    pub fn assistant_mark_rule(
        &self,
        req: &crate::mcp::types::McpMarkRuleRequest,
    ) -> Result<crate::mcp::types::McpMarkRuleResponseDto, CoreError> {
        self.lock_storage()?
            .assistant_mark_rule(req, unix_now_secs())
    }

    /// Validate an explicitly UI-confirmed assistant unsubscribe request
    /// against `CleanupGuard` protections.
    pub fn prepare_direct_confirmed_unsubscribe(
        &self,
        message_id: &str,
    ) -> Result<crate::cleanup::MessageUnsubscribeInfo, CoreError> {
        self.lock_storage()?
            .prepare_direct_confirmed_unsubscribe(message_id)
    }

    /// Prepare an explicitly UI-confirmed assistant `send_email` request
    /// without inserting into `approval_queue`.
    pub fn prepare_direct_confirmed_send_email(
        &self,
        req: &crate::mcp::types::McpSendEmailRequest,
    ) -> Result<(crate::SendMailRequest, String), CoreError> {
        self.lock_storage()?
            .prepare_direct_confirmed_send_email(req)
    }

    /// Record the audit entry for an explicitly UI-confirmed `send_email`
    /// execution.
    pub fn record_direct_confirmed_send_email_audit(
        &self,
        account_email: &str,
        req: &crate::SendMailRequest,
        outcome: Result<&crate::SendMailResponseDto, &str>,
    ) -> Result<String, CoreError> {
        self.lock_storage()?
            .record_direct_confirmed_send_email_audit(
                account_email,
                req,
                outcome,
                unix_now_secs(),
            )
    }

    /// Persist a PII-scrubbed assistant A2UI repair lesson inside `audit_logs`.
    pub fn record_assistant_repair_lesson(
        &self,
        req: &crate::RecordAssistantRepairLessonRequest,
    ) -> Result<crate::RecordAssistantRepairLessonResponseDto, CoreError> {
        self.lock_storage()?
            .record_assistant_repair_lesson(req, unix_now_secs())
    }

    /// List recent deduplicated assistant A2UI repair lessons.
    pub fn list_recent_assistant_repair_lessons(
        &self,
        limit: usize,
    ) -> Result<Vec<String>, CoreError> {
        self.lock_storage()?
            .list_recent_assistant_repair_lessons(limit)
    }

    /// Dispatch an MCP tool call inside [`TuulikService`] (used by tests and
    /// daemon IPC requests).
    pub fn call_mcp_tool(
        &self,
        access_mode: McpAccessMode,
        name: &str,
        arguments: serde_json::Value,
        daemon_connected: bool,
    ) -> Result<serde_json::Value, crate::mcp::McpToolError> {
        let needs_gui_probe = matches!(
            name,
            "update_category" | "delete_category" | "trash_messages"
        ) || (matches!(
            name,
            "expunge_messages"
                | "bulk_cross_category_delete"
                | "high_risk_unsubscribe"
                | "send_email"
        ) && arguments
            .get("urgentInteractive")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true));
        let gui_session_available = needs_gui_probe
            && self.adapters.approval_prompter.has_gui_session();

        let mut storage = self
            .lock_storage()
            .map_err(|err| crate::mcp::McpToolError::from_core(&err))?;
        crate::mcp::dispatch_storage_mcp_tool_with_gui(
            &mut storage,
            access_mode,
            name,
            arguments,
            daemon_connected,
            gui_session_available,
            None,
        )
    }

    #[cfg(test)]
    pub(crate) fn execute_raw_sql_for_test(
        &self,
        sql: &str,
    ) -> Result<(), CoreError> {
        self.lock_storage()?.execute_raw_sql(sql)
    }

    /// List compose drafts newest-first, optionally scoped to `account_id`.
    pub fn list_compose_drafts(
        &self,
        account_id: Option<&str>,
    ) -> Result<Vec<ComposeDraftDto>, CoreError> {
        self.lock_storage()?.list_compose_drafts(account_id)
    }

    /// Create or update a compose draft in `compose_drafts`.
    pub fn save_compose_draft(
        &self,
        req: &SaveComposeDraftRequest,
    ) -> Result<ComposeDraftDto, CoreError> {
        self.lock_storage()?
            .save_compose_draft(req, unix_now_secs())
    }

    /// Delete a compose draft by ID.
    pub fn delete_compose_draft(
        &self,
        draft_id: &str,
    ) -> Result<bool, CoreError> {
        self.lock_storage()?.delete_compose_draft(draft_id)
    }

    /// Fetch account, IMAP folder, UID, and attachment metadata for on-demand
    /// attachment downloads.
    pub fn get_message_attachment_fetch_context(
        &self,
        message_id: &str,
    ) -> Result<Option<AttachmentFetchContext>, CoreError> {
        self.lock_storage()?
            .get_message_attachment_fetch_context(message_id)
    }

    /// Record a sanitized `mail.send` audit entry after SMTP compose delivery.
    pub fn record_mail_send_audit(
        &self,
        account_id: &str,
        recipient_count: usize,
        attachment_count: usize,
        rfc_message_id: &str,
    ) -> Result<(), CoreError> {
        let storage = self.lock_storage()?;
        storage.insert_audit_log(&NewAuditLog {
            id: Uuid::new_v4().to_string(),
            actor: "gui_user".to_owned(),
            action: "mail.send".to_owned(),
            affected_count: u32::try_from(recipient_count).unwrap_or(1),
            os_auth_verified: false,
            detail_json: serde_json::json!({
                "accountId": account_id,
                "recipientCount": recipient_count,
                "attachmentCount": attachment_count,
                "rfcMessageId": rfc_message_id,
            })
            .to_string(),
            created_at: unix_now_secs(),
        })
    }

    #[cfg(test)]
    pub(crate) fn list_audit_log_details_for_test(
        &self,
    ) -> Result<Vec<(String, u32, String)>, CoreError> {
        self.lock_storage()?.list_audit_log_details()
    }

    #[cfg(test)]
    pub(crate) fn query_analysis_urgencies_for_test(
        &self,
        message_id: &str,
    ) -> Result<(String, Option<String>), CoreError> {
        self.lock_storage()?.query_analysis_urgencies(message_id)
    }
}

/// Validate a message identifier used by `get_message_detail`,
/// `mark_message_read`, and `tuulik-mail://` protocol requests.
pub fn validate_message_id(raw: &str) -> Result<&str, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed != raw {
        return Err(CoreError::InvalidInput(
            "message `id` must be non-empty without surrounding whitespace"
                .to_owned(),
        ));
    }
    if trimmed.len() > 128 {
        return Err(CoreError::InvalidInput(
            "message `id` exceeds 128 characters".to_owned(),
        ));
    }
    if trimmed.contains("..") {
        return Err(CoreError::InvalidInput(
            "message `id` must not contain `..`".to_owned(),
        ));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(CoreError::InvalidInput(
            "message `id` contains illegal characters".to_owned(),
        ));
    }
    Ok(trimmed)
}

fn validate_credential_id(raw: &str) -> Result<&str, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed != raw {
        return Err(CoreError::InvalidInput(
            "credential `id` must be non-empty without surrounding whitespace"
                .to_owned(),
        ));
    }
    if trimmed.len() > 128 {
        return Err(CoreError::InvalidInput(
            "credential `id` exceeds 128 characters".to_owned(),
        ));
    }
    if trimmed.contains("..") {
        return Err(CoreError::InvalidInput(
            "credential `id` must not contain `..`".to_owned(),
        ));
    }
    if !trimmed.chars().all(|c| {
        c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '@' | '-')
    }) {
        return Err(CoreError::InvalidInput(
            "credential `id` contains illegal characters (allowed: ASCII alphanumeric, `.`, `_`, `:`, `@`, `-`)"
                .to_owned(),
        ));
    }
    Ok(trimmed)
}

fn validate_credential_text(
    field: &str,
    raw: &str,
) -> Result<String, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidInput(format!(
            "credential `{field}` must not be empty"
        )));
    }
    if trimmed.chars().count() > 200 {
        return Err(CoreError::InvalidInput(format!(
            "credential `{field}` exceeds 200 characters"
        )));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(CoreError::InvalidInput(format!(
            "credential `{field}` must not contain control characters"
        )));
    }
    Ok(trimmed.to_owned())
}

fn validate_credential_secret(secret: &str) -> Result<(), CoreError> {
    if secret.trim().is_empty() {
        return Err(CoreError::InvalidInput(
            "credential `secret` must not be empty".to_owned(),
        ));
    }
    if secret.contains('\0') {
        return Err(CoreError::InvalidInput(
            "credential `secret` must not contain NUL bytes".to_owned(),
        ));
    }
    Ok(())
}

fn validate_oauth_secret_provider(
    auth_mode: AuthMode,
    expected_provider_id: &str,
    secret_raw: &str,
) -> Result<(), CoreError> {
    if auth_mode != AuthMode::Oauth2Pkce {
        return Ok(());
    }
    let trimmed = secret_raw.trim();
    let Ok(serde_json::Value::Object(map)) =
        serde_json::from_str::<serde_json::Value>(trimmed)
    else {
        return Ok(());
    };
    let token_provider = map
        .get("providerId")
        .or_else(|| map.get("provider_id"))
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(actual) = token_provider
        && !actual.eq_ignore_ascii_case(expected_provider_id.trim())
    {
        return Err(CoreError::InvalidInput(format!(
            "OAuth2 token provider `{actual}` does not match account provider `{}`",
            expected_provider_id.trim()
        )));
    }
    Ok(())
}

/// Format a Unix epoch timestamp (seconds) into UTC RFC-3339
/// (`YYYY-MM-DDTHH:MM:SSZ`) using pure integer civil-date arithmetic.
pub(crate) fn format_unix_rfc3339(epoch_secs: i64) -> String {
    let secs = epoch_secs.max(0);
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    // Howard Hinnant's civil-from-days algorithm (UTC proleptic Gregorian).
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

pub(crate) fn format_local_hhmm(epoch_secs: i64) -> String {
    chrono::DateTime::from_timestamp(epoch_secs, 0).map_or_else(
        || "00:00".to_owned(),
        |dt| dt.with_timezone(&chrono::Local).format("%H:%M").to_string(),
    )
}

pub(crate) fn unix_now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs().cast_signed())
}
