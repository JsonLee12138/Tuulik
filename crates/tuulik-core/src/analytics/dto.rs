//! Analytics ledger and user behavior telemetry DTO contracts.

use serde::{Deserialize, Serialize};

/// Locked behavior signal action for `record_message_behavior`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MessageBehaviorAction {
    Opened,
    Archived,
    Trashed,
    Deleted,
    Ignored,
}

impl MessageBehaviorAction {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Opened => "opened",
            Self::Archived => "archived",
            Self::Trashed => "trashed",
            Self::Deleted => "deleted",
            Self::Ignored => "ignored",
        }
    }

    pub fn from_db(value: &str) -> Option<Self> {
        match value {
            "opened" => Some(Self::Opened),
            "archived" => Some(Self::Archived),
            "trashed" => Some(Self::Trashed),
            "deleted" => Some(Self::Deleted),
            "ignored" => Some(Self::Ignored),
            _ => None,
        }
    }
}

/// Request payload for `record_message_behavior`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordMessageBehaviorRequest {
    pub message_id: String,
    pub action: MessageBehaviorAction,
}

/// Response payload for `record_message_behavior`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordMessageBehaviorResponseDto {
    pub recorded: bool,
}

/// Request payload for `get_analysis_stats`.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct GetAnalysisStatsRequest {
    #[serde(default)]
    pub window_days: Option<u32>,
}

/// Response payload for `get_analysis_stats`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisStatsDto {
    pub window_days: u32,
    pub total_analyzed: u64,
    pub l0_rule_hits: u64,
    pub l1_decision_calls: u64,
    pub l2_llm_calls: u64,
    pub user_marks: u64,
    pub corrected_count: u64,
    pub l0_hit_rate: f64,
    pub estimated_tokens_saved: u64,
    pub total_prompt_tokens: u64,
    pub total_completion_tokens: u64,
    pub avg_latency_ms: f64,
}
