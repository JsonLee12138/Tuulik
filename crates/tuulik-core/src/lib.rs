//! `tuulik-core`: 100% cross-platform core domain, storage, credentials,
//! zero-trust HTML sanitizer, approval policy, and unified [`TuulikService`]
//! facade.
//!
//! This crate is intentionally free of desktop GUI, Tauri, tray, and desktop-
//! specific OS dependencies so desktop and future Flutter mobile targets share
//! the exact same business logic and DTO contract (ADR-001).

pub mod adapters;
pub mod approval;
pub mod bell;
pub mod credentials;
pub mod domain;
pub mod dto;
pub mod dto_phase3;
pub mod error;
pub mod sanitizer;
pub mod service;
pub mod storage;
pub mod triage;

pub use adapters::{
    ApprovalPrompter, AutostartManager, BackgroundScheduler, KeyStore,
    NoopPlatformAdapter, NotificationPayload, NotificationSink,
    OsAuthChallenge, OsAuthVerifier, PlatformAdapters, ScheduledTask,
};
pub use approval::{
    BatchedApprovalPolicy, MCP_TOOL_CATALOG, McpCallDecision, McpToolSpec,
    evaluate_mcp_tool_call, lookup_mcp_tool,
};
pub use bell::{
    BellMailEvent, BellRouteOutcome, DigestBufferItem, DigestFlushOutcome,
    PreparedBellAction, PreparedDigestFlush, build_digest_summary_payload,
    build_instant_payload, dispatch_bell_event, flush_digest_buffer_if_due,
    is_in_quiet_hours, prepare_bell_dispatch, prepare_due_digest_flush,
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
    AccountSummaryDto, AccountSyncErrorDto, AiRoutingStatusDto,
    ApprovalDecisionDto, ApprovalProposalSummaryDto, ApprovalResolutionDto,
    AutostartStatusDto, CategorySummaryDto, CreateAccountRequest,
    CredentialSummaryDto, DTO_SCHEMA_VERSION, DaemonStatusDto,
    DeleteCredentialRequest, DeleteCredentialResponse,
    DetectMailProviderRequest, GetMessageDetailRequest, ListMessagesRequest,
    MarkMessageReadRequest, MarkMessageReadResponseDto, MessageAttachmentDto,
    MessageDetailDto, MessageListResponseDto, MessageSearchHitDto,
    MessageSummaryDto, NewAccount, NewAnalysisRecord, NewApprovalProposal,
    NewAuditLog, NewCategory, NewCorrectionMemory, NewDistillationRun,
    NewMessage, NewMessageRecord, NewRule, NewUserProfilePrompt,
    ProviderDetectionDto, RenderMessageHtmlRequest, RenderedMessageHtmlDto,
    SaveCredentialRequest, SearchMessagesRequest, SetAutostartEnabledRequest,
    TraySyncSummaryDto, TriggerAccountSyncRequest, TriggerSyncResponseDto,
};
pub use dto_phase3::{
    AiEngineConfigDto, AiSlotKind, CliPreset, CorrectionMemorySummaryDto,
    DEFAULT_AI_CONFIDENCE_THRESHOLD, DEFAULT_GENERATIVE_ENDPOINT,
    DEFAULT_GENERATIVE_MODEL, DEFAULT_LAYA_ENDPOINT, DEFAULT_LAYA_MODEL,
    DecisionSlotConfigDto, DecisionSlotProvider, DeleteRuleRequest,
    DeleteRuleResponseDto, GenerativeSlotConfigDto, GenerativeSlotProvider,
    HardRuleMatchType, HardRuleSource, HardRuleSummaryDto,
    MarkMessageTriageRequest, MarkMessageTriageResponseDto,
    NotificationPolicyDto, ProbeAiSlotRequest, ProbeAiSlotResponseDto,
    RulesListResponseDto, TriageMarkScope, parse_hhmm_minutes,
    validate_ai_engine_config, validate_http_or_https_endpoint,
    validate_loopback_http_endpoint, validate_notification_policy,
};
pub use error::CoreError;
pub use sanitizer::{
    SanitizedHtmlResult, render_plaintext_as_email_document,
    render_plaintext_as_html_fragment, render_sandboxed_email_document,
    sanitize_email_html,
};
pub use service::{ServiceRuntimeInfo, TuulikService, validate_message_id};
pub use storage::{
    AccountSyncRecord, AiWindowStats, ApprovalRecord, CredentialMetadataRecord,
    MailEventRecord, Storage, StoredMessageHtml, SyncCheckpointRecord,
    build_sanitized_html_url,
};
pub use triage::{
    CategoryPromptRecord, CorrectionMemoryRecord, EnabledHardRule,
    HIGH_CONFIDENCE_OTP_THRESHOLD, L0EvalInput, L0RuleMatch, OtpActionKind,
    OtpExtraction, TriageMessageSnapshot, TriagePersistenceUpdate,
    compute_subject_fingerprint, evaluate_l0_rules, extract_otp_heuristic,
};

#[cfg(test)]
mod tests;
