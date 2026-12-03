//! Unified cross-platform [`TuulikService`] facade (ADR-001).
//!
//! Both desktop Tauri IPC commands and future Flutter FFI/RPC bindings call
//! into this single service facade and consume its versioned `camelCase` DTOs.

use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use uuid::Uuid;

use crate::adapters::{OsAuthChallenge, PlatformAdapters};
use crate::approval::{
    BatchedApprovalPolicy, McpCallDecision, evaluate_mcp_tool_call,
};
use crate::credentials::{LazyCredentialStore, SecretString};
use crate::domain::{ApprovalStatus, McpAccessMode};
use crate::dto::{
    AccountSummaryDto, AiRoutingStatusDto, ApprovalDecisionDto,
    ApprovalProposalSummaryDto, ApprovalResolutionDto, CategorySummaryDto,
    CredentialSummaryDto, DaemonStatusDto, DeleteCredentialResponse,
    MessageSearchHitDto, NewAccount, NewAnalysisRecord, NewApprovalProposal,
    NewAuditLog, NewCategory, NewMessage, NewRule, SaveCredentialRequest,
};
use crate::error::CoreError;
use crate::storage::{CredentialMetadataRecord, Storage};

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
    approval_policy: BatchedApprovalPolicy,
    runtime_info: Mutex<ServiceRuntimeInfo>,
    credential_store: Option<Arc<LazyCredentialStore>>,
    credential_op_lock: Mutex<()>,
}

impl TuulikService {
    /// Construct a new service facade backed by `storage` and `adapters`.
    pub const fn new(
        storage: Storage,
        adapters: PlatformAdapters,
        approval_policy: BatchedApprovalPolicy,
        runtime_info: ServiceRuntimeInfo,
    ) -> Self {
        Self {
            storage: Mutex::new(storage),
            adapters,
            approval_policy,
            runtime_info: Mutex::new(runtime_info),
            credential_store: None,
            credential_op_lock: Mutex::new(()),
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

    pub const fn approval_policy(&self) -> &BatchedApprovalPolicy {
        &self.approval_policy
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
        let storage = self.lock_storage()?;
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

    /// Day-1 Contract #4: `list_pending_approvals`.
    pub fn list_pending_approvals(
        &self,
    ) -> Result<Vec<ApprovalProposalSummaryDto>, CoreError> {
        self.lock_storage()?.list_pending_approvals()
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
        })
    }

    /// Register a mail account.
    pub fn add_account(&self, account: &NewAccount) -> Result<(), CoreError> {
        self.lock_storage()?.insert_account(account)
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
        evaluate_mcp_tool_call(
            tool_name,
            access_mode,
            &self.approval_policy,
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
        if proposal.scheduled_window.is_none() {
            proposal.scheduled_window =
                self.approval_policy.next_window_label(current_hhmm);
        }
        self.lock_storage()?.enqueue_approval(&proposal)
    }

    /// Resolve a queued approval proposal.
    ///
    /// Destructive kinds (`ExpungeMessages`, `BulkCrossCategoryDelete`) enforce
    /// Fail-Closed OS authentication via [`crate::adapters::OsAuthVerifier`].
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

        let (final_status, os_auth_verified) = if decision.approved {
            if record.summary.kind.requires_os_auth() {
                let challenge = OsAuthChallenge {
                    title: format!("Tuulik — {}", record.summary.title),
                    reason: format!(
                        "Approve irreversible action affecting {} items",
                        record.summary.affected_count
                    ),
                    affected_count: record.summary.affected_count,
                };
                let verified =
                    self.adapters.os_auth_verifier.verify(&challenge)?;
                if !verified {
                    // Fail-closed: proposal remains in `pending_batch_review`
                    // when OS authentication is cancelled or unavailable, and
                    // the failed verification attempt is audited.
                    let storage = self.lock_storage()?;
                    storage.insert_audit_log(&NewAuditLog {
                        id: Uuid::new_v4().to_string(),
                        actor: "gui_user".to_owned(),
                        action: format!(
                            "{}:os_auth_denied",
                            record.summary.kind.as_str()
                        ),
                        affected_count: record.summary.affected_count,
                        os_auth_verified: false,
                        detail_json: serde_json::json!({
                            "proposalId": decision.proposal_id,
                            "status": ApprovalStatus::PendingBatchReview,
                            "reason": "os_auth_denied",
                        })
                        .to_string(),
                        created_at: unix_now_secs(),
                    })?;
                    drop(storage);
                    return Err(CoreError::PermissionDenied(
                        "OS authentication required and denied (fail-closed)"
                            .to_owned(),
                    ));
                }
                (ApprovalStatus::Approved, true)
            } else {
                (ApprovalStatus::Approved, false)
            }
        } else {
            (ApprovalStatus::Rejected, false)
        };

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
        let pending = self.list_pending_approvals()?;
        let pending_count = pending.len() as u32;
        if !self
            .approval_policy
            .should_trigger_batch_review(pending_count, current_hhmm)
        {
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

        Ok(records
            .into_iter()
            .map(|rec| {
                let configured = configured_keys
                    .contains(&(rec.service_namespace.clone(), rec.id.clone()));
                CredentialSummaryDto {
                    id: rec.id,
                    label: rec.label,
                    kind: rec.kind,
                    account_or_provider: rec.account_or_provider,
                    updated_at: rec.updated_at,
                    configured,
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
        let record = CredentialMetadataRecord {
            id: id.to_owned(),
            label: label.clone(),
            kind: req.kind,
            account_or_provider: account_or_provider.clone(),
            service_namespace: service_namespace.to_owned(),
            credential_ref: credential_ref.clone(),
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
        })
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

    #[cfg(test)]
    pub(crate) fn execute_raw_sql_for_test(
        &self,
        sql: &str,
    ) -> Result<(), CoreError> {
        self.lock_storage()?.execute_raw_sql(sql)
    }

    #[cfg(test)]
    pub(crate) fn list_audit_log_details_for_test(
        &self,
    ) -> Result<Vec<(String, u32, String)>, CoreError> {
        self.lock_storage()?.list_audit_log_details()
    }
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

/// Format a Unix epoch timestamp (seconds) into UTC RFC-3339
/// (`YYYY-MM-DDTHH:MM:SSZ`) using pure integer civil-date arithmetic.
fn format_unix_rfc3339(epoch_secs: i64) -> String {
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

fn unix_now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs().cast_signed())
}
