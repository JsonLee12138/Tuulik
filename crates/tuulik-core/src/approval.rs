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
        name: "update_category",
        tier: McpToolTier::L2ReversibleWrite,
        description: "Update category prompt or default urgency",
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
    // L3: High-risk irreversible operations (batched approval_queue)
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
];

/// Default threshold review cooldown in seconds (`5 minutes`).
pub const DEFAULT_THRESHOLD_COOLDOWN_SECS: u64 = 300;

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
            allow_urgent_interactive: false,
            urgent_cooldown_secs: 300,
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
