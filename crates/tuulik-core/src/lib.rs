//! `tuulik-core`: 100% cross-platform core domain, storage, credentials,
//! approval policy, and unified [`TuulikService`] facade.
//!
//! This crate is intentionally free of desktop GUI, Tauri, tray, and desktop-
//! specific OS dependencies so desktop and future Flutter mobile targets share
//! the exact same business logic and DTO contract (ADR-001).

pub mod adapters;
pub mod approval;
pub mod credentials;
pub mod domain;
pub mod dto;
pub mod error;
pub mod service;
pub mod storage;

pub use adapters::{
    ApprovalPrompter, AutostartManager, BackgroundScheduler, KeyStore,
    NoopPlatformAdapter, NotificationPayload, NotificationSink,
    OsAuthChallenge, OsAuthVerifier, PlatformAdapters, ScheduledTask,
};
pub use approval::{
    BatchedApprovalPolicy, MCP_TOOL_CATALOG, McpCallDecision, McpToolSpec,
    evaluate_mcp_tool_call, lookup_mcp_tool,
};
pub use credentials::{
    AI_CREDENTIAL_SERVICE, CREDENTIALS_FILE_NAME, CUSTOM_CREDENTIAL_SERVICE,
    LazyCredentialStore, MAIL_CREDENTIAL_SERVICE, SecretString,
    write_atomic_private,
};
pub use domain::{
    ApprovalKind, ApprovalSource, ApprovalStatus, AuthMode, CredentialKind,
    DistillationStatus, DistillationTier, McpAccessMode, McpToolTier,
    ProviderRegion, RuleMatchType, RuleSource, SyncStatus, TriageSource,
    Urgency,
};
pub use dto::{
    AccountSummaryDto, AiRoutingStatusDto, ApprovalDecisionDto,
    ApprovalProposalSummaryDto, ApprovalResolutionDto, CategorySummaryDto,
    CredentialSummaryDto, DTO_SCHEMA_VERSION, DaemonStatusDto,
    DeleteCredentialRequest, DeleteCredentialResponse, MessageSearchHitDto,
    NewAccount, NewAnalysisRecord, NewApprovalProposal, NewAuditLog,
    NewCategory, NewCorrectionMemory, NewDistillationRun, NewMessage, NewRule,
    NewUserProfilePrompt, ProviderDetectionDto, SaveCredentialRequest,
};
pub use error::CoreError;
pub use service::{ServiceRuntimeInfo, TuulikService};
pub use storage::{
    AiWindowStats, ApprovalRecord, CredentialMetadataRecord, Storage,
};

#[cfg(test)]
mod tests;
