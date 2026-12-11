//! Rule distillation runs, versioned user preference prompt, and rollback
//! DTO contracts.

use serde::{Deserialize, Serialize};

use crate::domain::{DistillationStatus, DistillationTier};

/// Request payload for `list_distillation_runs`.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct ListDistillationRunsRequest {
    #[serde(default)]
    pub limit: Option<u32>,
}

/// Summary item for a distillation execution.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DistillationRunSummaryDto {
    pub id: String,
    pub tier: DistillationTier,
    pub status: DistillationStatus,
    pub records_analyzed: u64,
    pub rules_created: u32,
    pub rules_disabled: u32,
    pub proposals_queued: u32,
    pub rollback_available: bool,
    pub rolled_back_at: Option<String>,
    pub summary: String,
    pub created_at: String,
}

/// Active versioned user preference prompt DTO.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserProfilePromptDto {
    pub id: String,
    pub version: u32,
    pub prompt_text: String,
    pub token_count: u32,
    pub source_run_id: Option<String>,
    pub created_at: String,
}

/// Request payload for `update_user_profile_prompt`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateUserProfilePromptRequest {
    pub prompt_text: String,
}

/// Response payload for `update_user_profile_prompt`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateUserProfilePromptResponseDto {
    pub active_profile: Option<UserProfilePromptDto>,
}

/// Response payload for `list_distillation_runs`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListDistillationRunsResponseDto {
    pub runs: Vec<DistillationRunSummaryDto>,
    pub active_profile: Option<UserProfilePromptDto>,
}

/// Request payload for `run_distillation`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunDistillationRequest {
    pub tier: DistillationTier,
    #[serde(default)]
    pub locale: Option<String>,
}

/// Request payload for `rollback_distillation_run`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RollbackDistillationRunRequest {
    pub run_id: String,
}

/// Response payload for `rollback_distillation_run`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RollbackDistillationRunResponseDto {
    pub rolled_back: bool,
    pub restored_rules_count: u32,
    pub restored_profile_version: Option<u32>,
}
