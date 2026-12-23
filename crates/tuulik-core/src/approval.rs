//! MCP three-tier permission model and scheduled batched approval policy
//! (ADR-002).

use serde::{Deserialize, Serialize};

use crate::domain::{McpAccessMode, McpToolTier};

/// Metadata describing an MCP tool's permission tier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct McpToolSpec {
    pub name: &'static str,
    pub tier: McpToolTier,
    pub description: &'static str,
}

/// Complete ADR-002 MCP tool catalog across L1, L2, and L3 tiers.
pub const MCP_TOOL_CATALOG: &[McpToolSpec] = &[
    // L1: Read-only (always available)
    McpToolSpec {
        name: "list_accounts",
        tier: McpToolTier::L1ReadOnly,
        description: "List configured accounts without credentials",
    },
    McpToolSpec {
        name: "list_categories",
        tier: McpToolTier::L1ReadOnly,
        description: "List categories with urgency and counts",
    },
    McpToolSpec {
        name: "search_messages",
        tier: McpToolTier::L1ReadOnly,
        description: "Search messages via SQLite FTS5",
    },
    McpToolSpec {
        name: "get_message",
        tier: McpToolTier::L1ReadOnly,
        description: "Read sanitized message content and metadata",
    },
    McpToolSpec {
        name: "get_digest_summary",
        tier: McpToolTier::L1ReadOnly,
        description: "Read aggregated digest summary for a window",
    },
    McpToolSpec {
        name: "list_rules",
        tier: McpToolTier::L1ReadOnly,
        description: "List L0 rules, correction memories, and proposals",
    },
    McpToolSpec {
        name: "get_analysis_stats",
        tier: McpToolTier::L1ReadOnly,
        description: "Read L0 hit rate and AI telemetry",
    },
    McpToolSpec {
        name: "plan_cleanup",
        tier: McpToolTier::L1ReadOnly,
        description: "Dry-run cleanup plan excluding starred/whitelisted mail",
    },
    McpToolSpec {
        name: "list_pending_approvals",
        tier: McpToolTier::L1ReadOnly,
        description: "List high-risk proposals queued for batched review",
    },
    // L2: Classification and reversible organization (disabled under --read-only)
    McpToolSpec {
        name: "create_category",
        tier: McpToolTier::L2ReversibleWrite,
        description: "Create a custom email category",
    },
    McpToolSpec {
        name: "classify_messages",
        tier: McpToolTier::L2ReversibleWrite,
        description: "Reclassify messages with audit trail",
    },
    McpToolSpec {
        name: "mark_rule",
        tier: McpToolTier::L2ReversibleWrite,
        description: "Record an L0 rule or semantic correction memory",
    },
    McpToolSpec {
        name: "archive_messages",
        tier: McpToolTier::L2ReversibleWrite,
        description: "Reversibly archive messages",
    },
    McpToolSpec {
        name: "trash_messages",
        tier: McpToolTier::L2ReversibleWrite,
        description: "Reversibly move non-protected messages to trash",
    },
    // L3: High-risk or confirmation-required operations (approval_queue)
    McpToolSpec {
        name: "update_category",
        tier: McpToolTier::L3HighRiskApproval,
        description: "Queue category update for human confirmation",
    },
    McpToolSpec {
        name: "delete_category",
        tier: McpToolTier::L3HighRiskApproval,
        description: "Queue category deletion for human confirmation",
    },
    McpToolSpec {
        name: "expunge_messages",
        tier: McpToolTier::L3HighRiskApproval,
        description: "Permanently expunge messages after review and OS auth",
    },
    McpToolSpec {
        name: "bulk_cross_category_delete",
        tier: McpToolTier::L3HighRiskApproval,
        description: "Delete messages across multiple categories",
    },
    McpToolSpec {
        name: "high_risk_unsubscribe",
        tier: McpToolTier::L3HighRiskApproval,
        description: "Execute high-risk external unsubscribe or outbound action",
    },
    McpToolSpec {
        name: "send_email",
        tier: McpToolTier::L3HighRiskApproval,
        description: "Queue an outbound email for desktop confirmation and SMTP delivery",
    },
];

/// Default threshold review cooldown in seconds (`30 minutes`).
pub const DEFAULT_THRESHOLD_COOLDOWN_SECS: u64 = 1_800;

/// Maximum number of scheduled `HH:MM` review windows accepted by policy validation.
pub const MAX_APPROVAL_REVIEW_WINDOWS: usize = 24;

/// Maximum `batch_threshold` accepted by policy validation.
pub const MAX_APPROVAL_BATCH_THRESHOLD: u32 = 500;

/// Maximum cooldown duration in seconds (`24 hours`).
pub const MAX_APPROVAL_COOLDOWN_SECS: u64 = 86_400;

/// Minimum proposal TTL in seconds (`1 minute`).
pub const MIN_PROPOSAL_TTL_SECS: u64 = 60;

/// Maximum proposal TTL in seconds (`30 days`).
pub const MAX_PROPOSAL_TTL_SECS: u64 = 2_592_000;

/// Reason why a scheduled or threshold-based approval review wake fired.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ApprovalReviewTrigger {
    ScheduledWindow,
    ThresholdReached,
    UrgentInteractive,
    ManualWake,
}

/// Wake decision returned by `Storage::evaluate_approval_scheduler_tick`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalSchedulerWake {
    pub trigger: ApprovalReviewTrigger,
    pub proposal_ids: Vec<String>,
    pub pending_count: u32,
    pub urgent: bool,
    pub expired_count: u32,
}

/// User-editable fields of `approval_policy` persisted via `save_approval_policy`
/// without clobbering runtime cooldown or window deduplication markers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveApprovalPolicyRequest {
    pub review_windows: Vec<String>,
    pub batch_threshold: u32,
    pub allow_urgent_interactive: bool,
    pub urgent_cooldown_secs: u64,
    pub threshold_cooldown_secs: u64,
    pub proposal_ttl_secs: u64,
}

impl From<&ApprovalPolicyDto> for SaveApprovalPolicyRequest {
    fn from(dto: &ApprovalPolicyDto) -> Self {
        Self {
            review_windows: dto.review_windows.clone(),
            batch_threshold: dto.batch_threshold,
            allow_urgent_interactive: dto.allow_urgent_interactive,
            urgent_cooldown_secs: dto.urgent_cooldown_secs,
            threshold_cooldown_secs: dto.threshold_cooldown_secs,
            proposal_ttl_secs: dto.proposal_ttl_secs,
        }
    }
}

/// Normalize and validate a [`SaveApprovalPolicyRequest`].
pub fn validate_save_approval_policy(
    req: &SaveApprovalPolicyRequest,
) -> Result<SaveApprovalPolicyRequest, crate::error::CoreError> {
    if req.review_windows.len() > MAX_APPROVAL_REVIEW_WINDOWS {
        return Err(crate::error::CoreError::InvalidInput(format!(
            "reviewWindows cannot exceed {MAX_APPROVAL_REVIEW_WINDOWS} entries"
        )));
    }
    if req.batch_threshold > MAX_APPROVAL_BATCH_THRESHOLD {
        return Err(crate::error::CoreError::InvalidInput(format!(
            "batchThreshold must be <= {MAX_APPROVAL_BATCH_THRESHOLD}"
        )));
    }
    if req.urgent_cooldown_secs > MAX_APPROVAL_COOLDOWN_SECS {
        return Err(crate::error::CoreError::InvalidInput(format!(
            "urgentCooldownSecs must be <= {MAX_APPROVAL_COOLDOWN_SECS}"
        )));
    }
    if req.threshold_cooldown_secs > MAX_APPROVAL_COOLDOWN_SECS {
        return Err(crate::error::CoreError::InvalidInput(format!(
            "thresholdCooldownSecs must be <= {MAX_APPROVAL_COOLDOWN_SECS}"
        )));
    }
    if req.proposal_ttl_secs < MIN_PROPOSAL_TTL_SECS
        || req.proposal_ttl_secs > MAX_PROPOSAL_TTL_SECS
    {
        return Err(crate::error::CoreError::InvalidInput(format!(
            "proposalTtlSecs must be between {MIN_PROPOSAL_TTL_SECS} and {MAX_PROPOSAL_TTL_SECS}"
        )));
    }

    let mut normalized_windows: Vec<((u8, u8), String)> =
        Vec::with_capacity(req.review_windows.len());
    for raw in &req.review_windows {
        let Some((h, m)) = parse_hhmm(raw) else {
            return Err(crate::error::CoreError::InvalidInput(format!(
                "invalid HH:MM review window `{raw}`"
            )));
        };
        let label = format!("{h:02}:{m:02}");
        if !normalized_windows.iter().any(|(hm, _)| *hm == (h, m)) {
            normalized_windows.push(((h, m), label));
        }
    }
    normalized_windows.sort_by_key(|(hm, _)| *hm);

    Ok(SaveApprovalPolicyRequest {
        review_windows: normalized_windows
            .into_iter()
            .map(|(_, label)| label)
            .collect(),
        batch_threshold: req.batch_threshold,
        allow_urgent_interactive: req.allow_urgent_interactive,
        urgent_cooldown_secs: req.urgent_cooldown_secs,
        threshold_cooldown_secs: req.threshold_cooldown_secs,
        proposal_ttl_secs: req.proposal_ttl_secs,
    })
}

/// Reason an `urgent_interactive = true` L3 request was downgraded to
/// `pendingBatchReview` without consuming `last_urgent_prompt_epoch`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UrgentPromptEligibility {
    Allowed,
    DisabledByPolicy,
    CooldownActive,
    NoGuiSession,
}

impl UrgentPromptEligibility {
    pub const fn downgrade_reason(self) -> Option<&'static str> {
        match self {
            Self::Allowed => None,
            Self::DisabledByPolicy => {
                Some("urgent_interactive_disabled_by_policy")
            }
            Self::CooldownActive => Some("urgent_cooldown_active"),
            Self::NoGuiSession => Some("no_gui_session"),
        }
    }
}

/// Evaluate whether an `urgent_interactive = true` L3 request may emit an
/// immediate wake without violating policy, cooldown, or GUI availability.
pub const fn evaluate_urgent_prompt_eligibility(
    policy: &ApprovalPolicyDto,
    now_epoch: u64,
    gui_session_available: bool,
) -> UrgentPromptEligibility {
    if !policy.allow_urgent_interactive {
        return UrgentPromptEligibility::DisabledByPolicy;
    }
    if let Some(last) = policy.last_urgent_prompt_epoch
        && now_epoch.saturating_sub(last) < policy.urgent_cooldown_secs
    {
        return UrgentPromptEligibility::CooldownActive;
    }
    if !gui_session_available {
        return UrgentPromptEligibility::NoGuiSession;
    }
    UrgentPromptEligibility::Allowed
}

/// Default TTL in seconds for `approval_queue` proposals (`72 hours`).
pub const DEFAULT_PROPOSAL_TTL_SECS: u64 = 259_200;

/// Persisted singleton row of `approval_policy` (`SQLite` single source of truth).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalPolicyDto {
    pub review_windows: Vec<String>,
    pub batch_threshold: u32,
    pub allow_urgent_interactive: bool,
    pub urgent_cooldown_secs: u64,
    pub threshold_cooldown_secs: u64,
    pub proposal_ttl_secs: u64,
    pub last_urgent_prompt_epoch: Option<u64>,
    pub last_triggered_window_key: Option<String>,
    pub last_threshold_prompt_epoch: Option<u64>,
    pub updated_at: i64,
}

impl Default for ApprovalPolicyDto {
    fn default() -> Self {
        let base = BatchedApprovalPolicy::default();
        Self {
            review_windows: base.review_windows,
            batch_threshold: base.batch_threshold,
            allow_urgent_interactive: base.allow_urgent_interactive,
            urgent_cooldown_secs: base.urgent_cooldown_secs,
            threshold_cooldown_secs: DEFAULT_THRESHOLD_COOLDOWN_SECS,
            proposal_ttl_secs: DEFAULT_PROPOSAL_TTL_SECS,
            last_urgent_prompt_epoch: None,
            last_triggered_window_key: None,
            last_threshold_prompt_epoch: None,
            updated_at: 0,
        }
    }
}

impl ApprovalPolicyDto {
    /// Project the core scheduling/gating fields into [`BatchedApprovalPolicy`].
    pub fn to_batched_policy(&self) -> BatchedApprovalPolicy {
        BatchedApprovalPolicy {
            review_windows: self.review_windows.clone(),
            batch_threshold: self.batch_threshold,
            allow_urgent_interactive: self.allow_urgent_interactive,
            urgent_cooldown_secs: self.urgent_cooldown_secs,
        }
    }
}

/// Policy governing how L3 high-risk proposals are batched and presented to the
/// operator without interrupting focus (ADR-002).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchedApprovalPolicy {
    /// Daily `HH:MM` review windows (e.g. `["12:30", "18:30"]`).
    pub review_windows: Vec<String>,
    /// Queue size threshold that triggers an immediate consolidated review.
    pub batch_threshold: u32,
    /// Whether callers declaring `urgent_interactive = true` may open a single
    /// immediate prompt outside scheduled windows.
    pub allow_urgent_interactive: bool,
    /// Global cooldown in seconds between urgent interactive prompts.
    pub urgent_cooldown_secs: u64,
}

impl Default for BatchedApprovalPolicy {
    fn default() -> Self {
        Self {
            review_windows: vec!["12:30".to_owned(), "18:30".to_owned()],
            batch_threshold: 5,
            allow_urgent_interactive: true,
            urgent_cooldown_secs: 0,
        }
    }
}

impl BatchedApprovalPolicy {
    /// Pick the next scheduled window label for a newly queued proposal given
    /// the current `HH:MM` clock string.
    ///
    /// Parses numeric `(hour, minute)` pairs so `"9:30"` sorts before
    /// `"18:30"` instead of falling prey to lexicographical comparison.
    pub fn next_window_label(&self, current_hhmm: &str) -> Option<String> {
        let mut parsed: Vec<((u8, u8), &str)> = self
            .review_windows
            .iter()
            .filter_map(|w| parse_hhmm(w).map(|hm| (hm, w.as_str())))
            .collect();
        if parsed.is_empty() {
            return None;
        }
        parsed.sort_by_key(|(hm, _)| *hm);

        if let Some(now_hm) = parse_hhmm(current_hhmm) {
            parsed
                .iter()
                .find(|(hm, _)| *hm > now_hm)
                .or_else(|| parsed.first())
                .map(|(_, label)| (*label).to_owned())
        } else {
            parsed.first().map(|(_, label)| (*label).to_owned())
        }
    }

    /// Decide whether `tuulik-daemon` should open the consolidated review
    /// window right now.
    pub fn should_trigger_batch_review(
        &self,
        pending_count: u32,
        current_hhmm: &str,
    ) -> bool {
        if pending_count == 0 {
            return false;
        }
        if self.batch_threshold > 0 && pending_count >= self.batch_threshold {
            return true;
        }
        let now_hm = parse_hhmm(current_hhmm);
        self.review_windows.iter().any(|window| {
            match (now_hm, parse_hhmm(window)) {
                (Some(a), Some(b)) => a == b,
                _ => window == current_hhmm,
            }
        })
    }

    /// Check whether an urgent interactive prompt is allowed without violating
    /// global anti-spam cooldown.
    pub const fn can_prompt_urgently(
        &self,
        last_urgent_prompt_epoch: Option<u64>,
        now_epoch: u64,
    ) -> bool {
        if !self.allow_urgent_interactive {
            return false;
        }
        match last_urgent_prompt_epoch {
            None => true,
            Some(last) => {
                now_epoch.saturating_sub(last) >= self.urgent_cooldown_secs
            }
        }
    }
}

/// Parse an `H:MM` or `HH:MM` 24-hour clock string into `(hour, minute)`.
pub fn parse_hhmm(value: &str) -> Option<(u8, u8)> {
    let trimmed = value.trim();
    let (hour_str, min_str) = trimmed.split_once(':')?;
    if hour_str.is_empty() || hour_str.len() > 2 || min_str.len() != 2 {
        return None;
    }
    let hour: u8 = hour_str.parse().ok()?;
    let minute: u8 = min_str.parse().ok()?;
    if hour < 24 && minute < 60 {
        Some((hour, minute))
    } else {
        None
    }
}

/// Evaluation verdict for an incoming MCP tool call.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum McpCallDecision {
    /// L1 read-only tool may execute immediately.
    AllowReadOnly,
    /// L2 classification/reversible write may execute and must be audited.
    AllowAuditedWrite,
    /// L3 high-risk tool must be enqueued into `approval_queue`
    /// (`pending_batch_review`) instead of executing immediately.
    QueueForBatchApproval { scheduled_window: Option<String> },
    /// L3 tool with `urgent_interactive = true` allowed by policy & cooldown to
    /// prompt immediately (still requires OS auth before execution).
    PromptUrgentInteractive,
    /// Fail-closed denial (unknown tool or forbidden under `--read-only`).
    Deny { reason: String },
}

/// Lookup an MCP tool specification by name.
pub fn lookup_mcp_tool(name: &str) -> Option<&'static McpToolSpec> {
    MCP_TOOL_CATALOG.iter().find(|spec| spec.name == name)
}

/// Evaluate an MCP tool request against access mode and batched approval
/// policy.
pub fn evaluate_mcp_tool_call(
    tool_name: &str,
    access_mode: McpAccessMode,
    policy: &BatchedApprovalPolicy,
    urgent_interactive: bool,
    current_hhmm: &str,
    last_urgent_prompt_epoch: Option<u64>,
    now_epoch: u64,
) -> McpCallDecision {
    let Some(spec) = lookup_mcp_tool(tool_name) else {
        return McpCallDecision::Deny {
            reason: format!("unknown MCP tool `{tool_name}`"),
        };
    };

    match spec.tier {
        McpToolTier::L1ReadOnly => McpCallDecision::AllowReadOnly,
        McpToolTier::L2ReversibleWrite => match access_mode {
            McpAccessMode::ReadOnly => McpCallDecision::Deny {
                reason: format!(
                    "tool `{tool_name}` is disabled in --read-only mode"
                ),
            },
            McpAccessMode::ReadWrite => McpCallDecision::AllowAuditedWrite,
        },
        McpToolTier::L3HighRiskApproval => match access_mode {
            McpAccessMode::ReadOnly => McpCallDecision::Deny {
                reason: format!(
                    "high-risk tool `{tool_name}` is disabled in --read-only mode"
                ),
            },
            McpAccessMode::ReadWrite => {
                if urgent_interactive
                    && policy.can_prompt_urgently(
                        last_urgent_prompt_epoch,
                        now_epoch,
                    )
                {
                    McpCallDecision::PromptUrgentInteractive
                } else {
                    McpCallDecision::QueueForBatchApproval {
                        scheduled_window: policy
                            .next_window_label(current_hhmm),
                    }
                }
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{ApprovalKind, ApprovalSource, ApprovalStatus};
    use crate::dto::NewApprovalProposal;
    use crate::storage::Storage;

    #[test]
    fn approval_policy_defaults_and_validation() {
        let dto = ApprovalPolicyDto::default();
        assert_eq!(dto.threshold_cooldown_secs, 1_800);
        assert_eq!(dto.proposal_ttl_secs, 259_200);
        assert!(dto.allow_urgent_interactive);
        assert_eq!(dto.urgent_cooldown_secs, 0);
        assert_eq!(dto.batch_threshold, 5);

        let normalized =
            validate_save_approval_policy(&SaveApprovalPolicyRequest {
                review_windows: vec![
                    "18:00".to_owned(),
                    "09:30".to_owned(),
                    "18:00".to_owned(),
                    "9:05".to_owned(),
                ],
                batch_threshold: 8,
                allow_urgent_interactive: true,
                urgent_cooldown_secs: 600,
                threshold_cooldown_secs: 1_800,
                proposal_ttl_secs: 86_400,
            })
            .expect("valid policy");
        assert_eq!(
            normalized.review_windows,
            vec!["09:05".to_owned(), "09:30".to_owned(), "18:00".to_owned()]
        );

        assert!(
            validate_save_approval_policy(&SaveApprovalPolicyRequest {
                review_windows: vec!["25:00".to_owned()],
                batch_threshold: 5,
                allow_urgent_interactive: false,
                urgent_cooldown_secs: 300,
                threshold_cooldown_secs: 1_800,
                proposal_ttl_secs: 86_400,
            })
            .is_err()
        );
        assert!(
            validate_save_approval_policy(&SaveApprovalPolicyRequest {
                review_windows: vec!["09:30".to_owned()],
                batch_threshold: MAX_APPROVAL_BATCH_THRESHOLD + 1,
                allow_urgent_interactive: false,
                urgent_cooldown_secs: 300,
                threshold_cooldown_secs: 1_800,
                proposal_ttl_secs: 86_400,
            })
            .is_err()
        );
    }

    #[test]
    fn urgent_prompt_eligibility_checks_policy_cooldown_and_gui_in_order() {
        let mut policy = ApprovalPolicyDto {
            allow_urgent_interactive: false,
            urgent_cooldown_secs: 300,
            last_urgent_prompt_epoch: Some(1_000),
            ..ApprovalPolicyDto::default()
        };
        assert_eq!(
            evaluate_urgent_prompt_eligibility(&policy, 1_500, true),
            UrgentPromptEligibility::DisabledByPolicy
        );
        assert_eq!(
            evaluate_urgent_prompt_eligibility(&policy, 1_500, true)
                .downgrade_reason(),
            Some("urgent_interactive_disabled_by_policy")
        );

        policy.allow_urgent_interactive = true;
        assert_eq!(
            evaluate_urgent_prompt_eligibility(&policy, 1_200, true),
            UrgentPromptEligibility::CooldownActive
        );
        assert_eq!(
            evaluate_urgent_prompt_eligibility(&policy, 1_200, true)
                .downgrade_reason(),
            Some("urgent_cooldown_active")
        );

        assert_eq!(
            evaluate_urgent_prompt_eligibility(&policy, 1_300, false),
            UrgentPromptEligibility::NoGuiSession
        );
        assert_eq!(
            evaluate_urgent_prompt_eligibility(&policy, 1_300, false)
                .downgrade_reason(),
            Some("no_gui_session")
        );

        assert_eq!(
            evaluate_urgent_prompt_eligibility(&policy, 1_300, true),
            UrgentPromptEligibility::Allowed
        );
        assert_eq!(
            evaluate_urgent_prompt_eligibility(&policy, 1_300, true)
                .downgrade_reason(),
            None
        );
    }

    #[test]
    fn storage_expires_stale_approvals_and_deduplicates_local_windows() {
        let mut storage = Storage::open_in_memory().expect("in-memory sqlite");
        storage
            .save_approval_policy(
                &SaveApprovalPolicyRequest {
                    review_windows: vec!["09:30".to_owned()],
                    batch_threshold: 2,
                    allow_urgent_interactive: false,
                    urgent_cooldown_secs: 300,
                    threshold_cooldown_secs: 1_800,
                    proposal_ttl_secs: 86_400,
                },
                100,
            )
            .expect("save policy");

        storage
            .enqueue_approval(&NewApprovalProposal {
                id: "prop-stale".to_owned(),
                kind: ApprovalKind::HighRiskUnsubscribe,
                title: "Stale proposal".to_owned(),
                affected_count: 1,
                source: ApprovalSource::McpClient,
                payload_json: "{}".to_owned(),
                urgent_interactive: false,
                created_at: "2026-12-06T09:00:00Z".to_owned(),
                scheduled_window: Some("09:30".to_owned()),
            })
            .expect("enqueue stale");
        storage
            .conn
            .execute(
                "UPDATE approval_queue SET expires_at = ?2 WHERE id = ?1",
                rusqlite::params!["prop-stale", 500_i64],
            )
            .expect("set expires_at");

        storage
            .enqueue_approval(&NewApprovalProposal {
                id: "prop-live-1".to_owned(),
                kind: ApprovalKind::ExpungeMessages,
                title: "Live proposal 1".to_owned(),
                affected_count: 2,
                source: ApprovalSource::BulkCleanup,
                payload_json: "{}".to_owned(),
                urgent_interactive: false,
                created_at: "2026-12-07T09:20:00Z".to_owned(),
                scheduled_window: Some("09:30".to_owned()),
            })
            .expect("enqueue live");
        storage
            .conn
            .execute(
                "UPDATE approval_queue SET expires_at = ?2 WHERE id = ?1",
                rusqlite::params!["prop-live-1", 5_000_i64],
            )
            .expect("set live expires_at");

        // Tick at window 09:30, unix=1000: expires prop-stale -> only prop-live-1 remains -> wakes once for ScheduledWindow.
        let wake1 = storage
            .evaluate_approval_scheduler_tick("2026-12-07", "09:30", 1_000)
            .expect("tick 1")
            .expect("should wake for scheduled window");
        assert_eq!(wake1.trigger, ApprovalReviewTrigger::ScheduledWindow);
        assert_eq!(wake1.expired_count, 1);
        assert_eq!(wake1.pending_count, 1);
        assert_eq!(wake1.proposal_ids, vec!["prop-live-1".to_owned()]);

        let stale_row = storage
            .get_approval("prop-stale")
            .expect("get stale")
            .expect("exists");
        assert_eq!(stale_row.status, ApprovalStatus::Expired);
        assert!(
            storage
                .resolve_approval_atomic(
                    "prop-stale",
                    ApprovalStatus::Approved,
                    "2026-12-07T09:30:01Z",
                    None,
                    &crate::dto::NewAuditLog {
                        id: "aud-replay-blocked".to_owned(),
                        actor: "user".to_owned(),
                        action: "approval.replay".to_owned(),
                        affected_count: 1,
                        os_auth_verified: false,
                        detail_json: "{}".to_owned(),
                        created_at: 1_733_563_801,
                    }
                )
                .is_err(),
            "terminal expired proposal must reject CAS transition"
        );

        // Second tick in the same minute must NOT re-trigger.
        let wake2 = storage
            .evaluate_approval_scheduler_tick("2026-12-07", "09:30", 1_015)
            .expect("tick 2");
        assert!(wake2.is_none());

        // Add a second live proposal outside a scheduled window to reach batch_threshold = 2.
        storage
            .enqueue_approval(&NewApprovalProposal {
                id: "prop-live-2".to_owned(),
                kind: ApprovalKind::HighRiskUnsubscribe,
                title: "Live proposal 2".to_owned(),
                affected_count: 1,
                source: ApprovalSource::McpClient,
                payload_json: "{}".to_owned(),
                urgent_interactive: false,
                created_at: "2026-12-07T09:31:00Z".to_owned(),
                scheduled_window: None,
            })
            .expect("enqueue live 2");
        let wake3 = storage
            .evaluate_approval_scheduler_tick("2026-12-07", "09:31", 1_100)
            .expect("tick 3")
            .expect("threshold wake");
        assert_eq!(wake3.trigger, ApprovalReviewTrigger::ThresholdReached);
        assert_eq!(wake3.pending_count, 2);

        // Cooldown active (< 1800s): must not spam another threshold wake.
        assert!(
            storage
                .evaluate_approval_scheduler_tick("2026-12-07", "09:32", 1_500)
                .expect("tick 4")
                .is_none()
        );
        // After cooldown elapsed (>= 1800s): wakes again cleanly.
        let wake5 = storage
            .evaluate_approval_scheduler_tick("2026-12-07", "10:01", 2_900)
            .expect("tick 5")
            .expect("cooldown elapsed");
        assert_eq!(wake5.trigger, ApprovalReviewTrigger::ThresholdReached);
    }
}
