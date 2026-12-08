//! `tuulik-core`: 100% cross-platform core domain, storage, credentials,
//! zero-trust HTML sanitizer, approval policy, and unified [`TuulikService`]
//! facade.
//!
//! This crate is intentionally free of desktop GUI, Tauri, tray, and desktop-
//! specific OS dependencies so desktop and future Flutter mobile targets share
//! the exact same business logic and DTO contract (ADR-001).

pub mod acp;
pub mod adapters;
pub mod analytics;
pub mod approval;
pub mod bell;
pub mod cleanup;
pub mod credentials;
pub mod distillation;
pub mod domain;
pub mod dto;
pub mod dto_compose;
pub mod dto_phase3;
pub mod dto_phase3b_4a;
pub mod dto_polish;
pub mod error;
pub mod mcp;
pub mod sanitizer;
pub mod service;
pub mod storage;
pub mod triage;

pub use acp::{
    AcpAgentPreset, AcpAuthMethodDto, AcpConfigDto, AuthenticateAcpRequest,
    AuthenticateAcpResponseDto, MAX_ACP_SYSTEM_PROMPT_CHARS,
    ProbeAcpConnectionResponseDto, should_forward_to_acp, validate_acp_config,
};
pub use adapters::{
    ApprovalPrompter, AutostartManager, BackgroundScheduler,
    DigestBatchPayload, DigestDeliveryMode, KeyStore, NoopPlatformAdapter,
    NotificationActionIntent, NotificationPayload, NotificationSink,
    NotificationTarget, NotificationTargetKind, OsAuthChallenge,
    OsAuthVerifier, PlatformAdapters, ScheduledTask,
};
pub use analytics::{
    DEFAULT_FALLBACK_L2_TOKENS_PER_MESSAGE, DEFAULT_LEDGER_RETENTION_DAYS,
    DEFAULT_STATS_WINDOW_DAYS, LedgerArchiveOutcome, MAX_STATS_WINDOW_DAYS,
    MIN_STATS_WINDOW_DAYS, MessageBehaviorRecord, RichAnalysisRecord,
};
pub use approval::{
    ApprovalPolicyDto, ApprovalReviewTrigger, ApprovalSchedulerWake,
    BatchedApprovalPolicy, DEFAULT_PROPOSAL_TTL_SECS,
    DEFAULT_THRESHOLD_COOLDOWN_SECS, MCP_TOOL_CATALOG, McpCallDecision,
    McpToolSpec, SaveApprovalPolicyRequest, UrgentPromptEligibility,
    evaluate_mcp_tool_call, evaluate_urgent_prompt_eligibility,
    lookup_mcp_tool, validate_save_approval_policy,
};
pub use bell::{
    BellMailEvent, BellRouteOutcome, DigestBufferItem, DigestFlushOutcome,
    MAX_NATIVE_DIGEST_STACK, PendingDigestRow, PreparedBellAction,
    PreparedDigestBatch, PreparedDigestFlush, account_digest_thread_group_id,
    build_digest_batch_payload, build_digest_summary_payload,
    build_instant_payload, compute_reply_capable, dispatch_bell_event,
    flush_digest_buffer_if_due, is_in_quiet_hours, prepare_bell_dispatch,
    prepare_due_digest_batch, prepare_due_digest_flush,
};
pub use cleanup::approval_exec::McpUnsubscribePrepareOutcome;
pub use cleanup::{
    DEFAULT_MUTATION_MAX_RETRIES, McpHighRiskUnsubscribePayload,
    MessageProtectionCheck, PreparedMcpUnsubscribe,
    compute_mutation_backoff_secs, compute_mutation_idempotency_key,
    is_sender_whitelisted,
};
pub use credentials::{
    AI_CREDENTIAL_SERVICE, CREDENTIALS_FILE_NAME, CUSTOM_CREDENTIAL_SERVICE,
    LazyCredentialStore, MAIL_CREDENTIAL_SERVICE, SecretString,
    mask_secret_preview, write_atomic_private,
};
pub use distillation::{
    DAILY_MIN_CONFIDENCE, DAILY_MIN_SAMPLES, DORMANT_MIN_CLEAN_OR_IGNORE_RATIO,
    DORMANT_MIN_MESSAGES, DORMANT_MIN_UNOPENED_RATIO,
    DistillationApprovalPayload, DistillationRollbackSnapshot,
    MAX_ACTIVE_CORRECTION_MEMORIES, MAX_USER_PROFILE_TOKENS,
    MONTHLY_MIN_MESSAGES_GUARD, RuleStateSnapshot, WEEKLY_FAILING_ERROR_RATE,
    WEEKLY_FAILING_MIN_CORRECTIONS, estimate_text_tokens,
    is_high_risk_rule_change, truncate_text_to_tokens,
};
pub use distillation::{
    MonthlyCategoryStat, MonthlyCorrectionNote, MonthlyDomainStat,
    MonthlyProfileContext, MonthlySynthesizedProfile,
};
pub use domain::{
    ApprovalKind, ApprovalSource, ApprovalStatus, AuthMode, CredentialKind,
    DistillationStatus, DistillationTier, FolderRole, McpAccessMode,
    McpToolTier, ProviderRegion, RuleMatchType, RuleSource, SyncErrorKind,
    SyncStatus, TriageSource, Urgency,
};
pub use dto::{
    AccountSummaryDto, AccountSyncErrorDto, AiRoutingStatusDto,
    ApprovalDecisionDto, ApprovalProposalSummaryDto, ApprovalResolutionDto,
    AutostartStatusDto, CategorySummaryDto, CopyCredentialSecretResponseDto,
    CopyMessageOtpResponseDto, CreateAccountRequest, CreateCategoryRequest,
    CredentialSummaryDto, DTO_SCHEMA_VERSION, DaemonStatusDto,
    DeleteCategoryRequest, DeleteCategoryResponseDto, DeleteCredentialRequest,
    DeleteCredentialResponse, DetectMailProviderRequest, FolderSyncStateDto,
    GetMessageDetailRequest, ListFolderSyncStatesRequest,
    ListFolderSyncStatesResponseDto, ListMessagesRequest,
    MarkMessageReadRequest, MarkMessageReadResponseDto, MessageAttachmentDto,
    MessageDetailDto, MessageListResponseDto, MessageSearchHitDto,
    MessageSummaryDto, NewAccount, NewAnalysisRecord, NewApprovalProposal,
    NewAuditLog, NewCategory, NewCorrectionMemory, NewDistillationRun,
    NewMessage, NewMessageRecord, NewRule, NewUserProfilePrompt,
    ProviderDetectionDto, RenderMessageHtmlRequest, RenderedMessageHtmlDto,
    SaveCredentialRequest, SearchMessagesRequest, SetAutostartEnabledRequest,
    TraySyncSummaryDto, TriggerAccountSyncRequest, TriggerSyncRequest,
    TriggerSyncResponseDto, UpdateCategoryRequest,
};
pub use dto_compose::{
    ComposeAttachmentDto, ComposeDraftDto, DeleteComposeDraftRequest,
    DeleteComposeDraftResponseDto, DownloadAttachmentRequest,
    DownloadAttachmentResponseDto, SaveComposeDraftRequest, SendMailRequest,
    SendMailResponseDto,
};
pub use dto_phase3::{
    AiEngineConfigDto, AiSlotKind, BatchTriageScope, BatchTriageStatusDto,
    CancelBatchTriageResponseDto, CancelLayaDownloadResponseDto, CliPreset,
    CorrectionMemorySummaryDto, DEFAULT_AI_CONFIDENCE_THRESHOLD,
    DEFAULT_GENERATIVE_ENDPOINT, DEFAULT_GENERATIVE_MODEL,
    DEFAULT_LAYA_ENDPOINT, DEFAULT_LAYA_MODEL, DecisionSlotConfigDto,
    DecisionSlotProvider, DeleteLayaModelResponseDto, DeleteRuleRequest,
    DeleteRuleResponseDto, DigestBatchMessageDto, DownloadLayaModelRequest,
    DownloadLayaModelResponseDto, FailedReplyDraftDto, GenerativeSlotConfigDto,
    GenerativeSlotProvider, GetOutboundReplyRequest, HardRuleMatchType,
    HardRuleSource, HardRuleSummaryDto, LayaMirrorSource, LayaModelVariant,
    LayaRuntimeStatusDto, ListAiModelsRequest, ListAiModelsResponseDto,
    ListDigestBatchRequest, ListDigestBatchResponseDto,
    MarkMessageTriageRequest, MarkMessageTriageResponseDto,
    NotificationPolicyDto, ProbeAiSlotRequest, ProbeAiSlotResponseDto,
    RulesListResponseDto, SendQuickReplyRequest, SendQuickReplyResponseDto,
    TriageAllMessagesRequest, TriageAllMessagesResponseDto, TriageMarkScope,
    parse_hhmm_minutes, validate_ai_engine_config,
    validate_http_or_https_endpoint, validate_loopback_http_endpoint,
    validate_notification_policy,
};
pub use dto_phase3b_4a::{
    AnalysisStatsDto, BatchApprovalItemResultDto, BatchApprovalResultStatus,
    CleanupAction, CleanupExecutionStatus, CleanupMessageErrorDto,
    CleanupPlanDto, CleanupScope, CleanupSenderCountDto,
    DistillationRunSummaryDto, ExecuteCleanupRequest,
    ExecuteCleanupResponseDto, GetAnalysisStatsRequest,
    ListDistillationRunsRequest, ListDistillationRunsResponseDto,
    MessageBehaviorAction, MessageUnsubscribeInfo, MutationAction,
    MutationQueueItem, MutationStatus, NewWhitelistEntry, PlanCleanupRequest,
    RecordMessageBehaviorRequest, RecordMessageBehaviorResponseDto,
    ResolveApprovalBatchRequest, ResolveApprovalBatchResponseDto,
    RollbackDistillationRunRequest, RollbackDistillationRunResponseDto,
    RunDistillationRequest, UnsubscribeMethod, UnsubscribeSenderRequest,
    UnsubscribeSenderResponseDto, UnsubscribeStatus, UserProfilePromptDto,
    WhitelistEntryDto, WhitelistMatchType,
};
pub use dto_polish::{
    AccountFolderCountsDto, BatchItemErrorDto, CancelOAuthLoginRequest,
    CancelOAuthLoginResponseDto, DeleteAccountRequest,
    DeleteAccountResponseDto, FolderCountsDto, GetFolderCountsRequest,
    MarkNotSpamRequest, MessageBatchActionStatus,
    MessageFolderActionResponseDto, OAuthLoginStatus,
    ReauthorizeAccountRequest, ReportSpamRequest, RestoreMessagesRequest,
    SetMessageStarredRequest, SetMessageStarredResponseDto,
    StartOAuthLoginRequest, StartOAuthLoginResponseDto,
    TestAccountConnectionRequest, TestAccountConnectionResponseDto,
    UpdateAccountRequest,
};
pub use error::CoreError;
pub use mcp::{
    AuditLogSummaryDto, ListAuditLogsRequest, ListAuditLogsResponseDto,
    MAX_LINE, McpAnalysisStatsRequest, McpApprovalProposalDto,
    McpArchiveMessagesRequest, McpBackend, McpBulkCrossCategoryDeleteRequest,
    McpCategoryDto, McpCategoryWriteResponseDto, McpClassifyMessagesRequest,
    McpClassifyMessagesResponseDto, McpCreateCategoryRequest,
    McpDeleteCategoryRequest, McpDigestCategoryGroupDto, McpDigestItemDto,
    McpDigestSummaryRequest, McpDigestSummaryResponseDto,
    McpDistillationProposalDto, McpExpungeMessagesRequest,
    McpGetMessageRequest, McpHighRiskUnsubscribeRequest,
    McpListAccountsResponseDto, McpListCategoriesResponseDto,
    McpListPendingApprovalsRequest, McpListRulesRequest, McpMarkRuleRequest,
    McpMarkRuleResponseDto, McpPendingApprovalsResponseDto,
    McpQueuedApprovalResponseDto, McpReversibleCleanupResponseDto,
    McpRulesListResponseDto, McpSearchMessagesRequest,
    McpSearchMessagesResponseDto, McpServer, McpToolError,
    McpTrashMessagesRequest, McpUpdateCategoryRequest, PROTOCOL_VERSION,
    ServiceMcpBackend, UndoAuditActionRequest, UndoAuditActionResponseDto,
    UndoAuditStatus, dispatch_storage_l1_tool, dispatch_storage_mcp_tool,
    dispatch_storage_mcp_tool_with_gui,
};
pub use sanitizer::{
    SanitizedHtmlResult, render_plaintext_as_email_document,
    render_plaintext_as_html_fragment, render_sandboxed_email_document,
    sanitize_email_html,
};
pub use service::{ServiceRuntimeInfo, TuulikService, validate_message_id};
pub use storage::{
    AccountSyncRecord, AiWindowStats, ApprovalRecord, AttachmentFetchContext,
    CredentialMetadataRecord, FinalizeQuickReplyInput,
    LOCAL_SENT_REMOTE_FOLDER, MAX_QUICK_REPLY_CHARS, MailEventRecord,
    PrepareQuickReplyOutcome, PreparedQuickReply, Storage, StoredMessageHtml,
    SyncCheckpointRecord, build_sanitized_html_url,
    sanitize_account_error_message, sanitize_account_sync_error_for_display,
};
pub use triage::{
    CategoryPromptRecord, CorrectionMemoryRecord, EnabledHardRule,
    HIGH_CONFIDENCE_OTP_THRESHOLD, L0EvalInput, L0RuleMatch, OtpActionKind,
    OtpExtraction, TriageMessageSnapshot, TriagePersistenceUpdate,
    compute_subject_fingerprint, evaluate_l0_rules, extract_otp_heuristic,
};

#[cfg(test)]
mod tests;
