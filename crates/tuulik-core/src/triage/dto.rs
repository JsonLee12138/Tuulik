//! Triage rules, correction memory, closed-loop marking, and batch triage DTO
//! contracts.

use serde::{Deserialize, Serialize};

use crate::domain::Urgency;

/// External wire match type for L0 hard rules in `list_rules`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HardRuleMatchType {
    Sender,
    Domain,
    ListId,
    SubjectKeyword,
}

impl HardRuleMatchType {
    pub const fn as_db_str(self) -> &'static str {
        match self {
            Self::Sender => "sender",
            Self::Domain => "domain",
            Self::ListId => "list_id",
            Self::SubjectKeyword => "subject_keyword",
        }
    }

    pub fn from_db(raw: &str) -> Option<Self> {
        match raw {
            "sender" => Some(Self::Sender),
            "domain" => Some(Self::Domain),
            "list_id" | "listId" => Some(Self::ListId),
            "subject_keyword" | "subjectKeyword" | "subject_pattern"
            | "subjectPattern" => Some(Self::SubjectKeyword),
            _ => None,
        }
    }
}

/// External wire provenance for L0 hard rules in `list_rules`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HardRuleSource {
    UserMark,
    DailyDistill,
    WeeklyDistill,
    MonthlyDistill,
    McpClient,
}

impl HardRuleSource {
    pub const fn as_db_str(self) -> &'static str {
        match self {
            Self::UserMark => "user_mark",
            Self::DailyDistill => "daily_distill",
            Self::WeeklyDistill => "weekly_distill",
            Self::MonthlyDistill => "monthly_distill",
            Self::McpClient => "mcp_client",
        }
    }

    pub fn from_db(raw: &str) -> Option<Self> {
        match raw {
            "user" | "user_mark" | "userMark" => Some(Self::UserMark),
            "daily_distill" | "dailyDistill" => Some(Self::DailyDistill),
            "weekly_distill" | "weeklyDistill" => Some(Self::WeeklyDistill),
            "monthly_distill" | "monthlyDistill" => Some(Self::MonthlyDistill),
            "mcp_client" | "mcpClient" => Some(Self::McpClient),
            _ => None,
        }
    }
}

/// L0 hard rule summary returned by `list_rules`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HardRuleSummaryDto {
    pub id: String,
    pub match_type: HardRuleMatchType,
    pub match_value: String,
    pub target_category_id: String,
    pub target_urgency: Option<Urgency>,
    pub source: HardRuleSource,
    pub hit_count: u64,
    pub enabled: bool,
    pub created_at: String,
}

/// Semantic correction memory summary returned by `list_rules`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionMemorySummaryDto {
    pub id: String,
    pub sender_domain: String,
    pub subject_pattern: String,
    pub original_category_id: Option<String>,
    pub corrected_category_id: String,
    pub corrected_urgency: Option<Urgency>,
    pub user_note: Option<String>,
    pub created_at: String,
}

/// Response payload for `list_rules`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RulesListResponseDto {
    pub hard_rules: Vec<HardRuleSummaryDto>,
    pub correction_memories: Vec<CorrectionMemorySummaryDto>,
}

/// Scope of a closed-loop user triage correction (`mark_message_triage`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TriageMarkScope {
    SingleMessage,
    SenderRule,
    DomainRule,
    SemanticMemory,
}

/// Request payload for `mark_message_triage`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkMessageTriageRequest {
    pub message_id: String,
    pub category_id: String,
    #[serde(default)]
    pub urgency: Option<Urgency>,
    pub scope: TriageMarkScope,
    #[serde(default)]
    pub user_note: Option<String>,
}

/// Response payload for `mark_message_triage`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkMessageTriageResponseDto {
    pub message_id: String,
    pub category_id: String,
    pub urgency: Option<Urgency>,
    pub scope: TriageMarkScope,
    pub created_rule_id: Option<String>,
    pub created_memory_id: Option<String>,
    pub multi_purpose_sender_warning: Option<String>,
}

/// Request payload for `delete_rule`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteRuleRequest {
    pub rule_id: String,
}

/// Response payload for `delete_rule`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteRuleResponseDto {
    pub deleted: bool,
}

/// Scope selector for user-triggered background batch AI triage.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum BatchTriageScope {
    #[default]
    Unclassified,
    Unread,
    All,
}

/// Request payload for `triage_all_messages`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriageAllMessagesRequest {
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub include_already_triaged: bool,
    #[serde(default)]
    pub scope: Option<BatchTriageScope>,
    #[serde(default)]
    pub limit: Option<u32>,
}

impl TriageAllMessagesRequest {
    /// Resolve the requested scope while staying backward-compatible with
    /// older callers that only pass `includeAlreadyTriaged`.
    pub const fn resolved_scope(&self) -> BatchTriageScope {
        if let Some(scope) = self.scope {
            scope
        } else if self.include_already_triaged {
            BatchTriageScope::All
        } else {
            BatchTriageScope::Unclassified
        }
    }
}

/// Response payload for `triage_all_messages`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriageAllMessagesResponseDto {
    pub started: bool,
    pub job_id: Option<String>,
    pub total: u32,
    pub ai_configured: bool,
    pub message: String,
}

/// Live status snapshot returned by `get_batch_triage_status` for instant UI
/// hydration across route navigation.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchTriageStatusDto {
    pub running: bool,
    pub job_id: Option<String>,
    pub scope: Option<BatchTriageScope>,
    pub processed: u32,
    pub total: u32,
    pub succeeded: u32,
    pub failed: u32,
}

/// Response payload for `cancel_batch_triage`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelBatchTriageResponseDto {
    pub cancelled: bool,
}
