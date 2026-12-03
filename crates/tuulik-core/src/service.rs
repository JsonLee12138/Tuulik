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
use crate::domain::{ApprovalStatus, McpAccessMode};
use crate::dto::{
    AccountSummaryDto, AiRoutingStatusDto, ApprovalDecisionDto,
    ApprovalProposalSummaryDto, ApprovalResolutionDto, CategorySummaryDto,
    DaemonStatusDto, MessageSearchHitDto, NewAccount, NewAnalysisRecord,
    NewApprovalProposal, NewAuditLog, NewCategory, NewMessage, NewRule,
};
use crate::error::CoreError;
use crate::storage::Storage;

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
        }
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

    fn lock_storage(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, Storage>, CoreError> {
        self.storage.lock().map_err(|_| CoreError::LockPoisoned)
    }
}

fn unix_now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs().cast_signed())
}
