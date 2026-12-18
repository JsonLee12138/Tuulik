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
pub mod error;
pub mod mcp;
pub mod sanitizer;
mod sanitizer_css;
pub mod service;
pub mod storage;
pub mod triage;

pub use acp::{
    AcpAgentPreset, AcpAuthMethodDto, AcpConfigDto, AcpPermissionPolicy,
    AuthenticateAcpRequest, AuthenticateAcpResponseDto, ListAcpModelsRequest,
    MAX_ACP_SYSTEM_PROMPT_CHARS, ProbeAcpConnectionResponseDto,
    TestAcpEventRequest, TestAcpEventResponseDto, should_forward_to_acp,
    validate_acp_config,
};
pub use adapters::{
    ApprovalPrompter, AutostartManager, BackgroundScheduler,
    DigestBatchPayload, DigestDeliveryMode, KeyStore, NoopPlatformAdapter,
    NotificationActionIntent, NotificationPayload, NotificationSink,
    NotificationTarget, NotificationTargetKind, OsAuthChallenge,
    OsAuthVerifier, PlatformAdapters, ScheduledTask,
};
pub use analytics::{
    AnalysisStatsDto, DEFAULT_FALLBACK_L2_TOKENS_PER_MESSAGE,
    DEFAULT_LEDGER_RETENTION_DAYS, DEFAULT_STATS_WINDOW_DAYS,
    GetAnalysisStatsRequest, LedgerArchiveOutcome, MAX_STATS_WINDOW_DAYS,
    MIN_STATS_WINDOW_DAYS, MessageBehaviorAction, MessageBehaviorRecord,
    RecordMessageBehaviorRequest, RecordMessageBehaviorResponseDto,
    RichAnalysisRecord,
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
    BellMailEvent, BellRouteOutcome, DigestBatchMessageDto, DigestBufferItem,
    DigestFlushOutcome, FailedReplyDraftDto, GetOutboundReplyRequest,
    ListDigestBatchRequest, ListDigestBatchResponseDto,
    MAX_NATIVE_DIGEST_STACK, NotificationPolicyDto, PendingDigestRow,
    PreparedBellAction, PreparedDigestBatch, PreparedDigestFlush,
    SendQuickReplyRequest, SendQuickReplyResponseDto,
    account_digest_thread_group_id, build_digest_batch_payload,
    build_digest_summary_payload, build_instant_payload, compute_reply_capable,
    dispatch_bell_event, flush_digest_buffer_if_due, is_in_quiet_hours,
    parse_hhmm_minutes, prepare_bell_dispatch, prepare_due_digest_batch,
    prepare_due_digest_flush, validate_notification_policy,
};
pub use cleanup::approval_exec::McpUnsubscribePrepareOutcome;
pub use cleanup::{
    BatchApprovalItemResultDto, BatchApprovalResultStatus, CleanupAction,
    CleanupExecutionStatus, CleanupMessageErrorDto, CleanupPlanDto,
    CleanupScope, CleanupSenderCountDto, DEFAULT_MUTATION_MAX_RETRIES,
    ExecuteCleanupRequest, ExecuteCleanupResponseDto,
    McpHighRiskUnsubscribePayload, MessageProtectionCheck,
    MessageUnsubscribeInfo, MutationAction, MutationQueueItem, MutationStatus,
    NewWhitelistEntry, PlanCleanupRequest, PreparedMcpUnsubscribe,
    ResolveApprovalBatchRequest, ResolveApprovalBatchResponseDto,
    UnsubscribeMethod, UnsubscribeSenderRequest, UnsubscribeSenderResponseDto,
    UnsubscribeStatus, WhitelistEntryDto, WhitelistMatchType,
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
    DistillationRunSummaryDto, ListDistillationRunsRequest,
    ListDistillationRunsResponseDto, MAX_ACTIVE_CORRECTION_MEMORIES,
    MAX_MANUAL_USER_PROFILE_CHARS, MAX_USER_PROFILE_TOKENS,
    MONTHLY_MIN_MESSAGES_GUARD, RollbackDistillationRunRequest,
    RollbackDistillationRunResponseDto, RuleStateSnapshot,
    RunDistillationRequest, UpdateUserProfilePromptRequest,
    UpdateUserProfilePromptResponseDto, UserProfilePromptDto,
    WEEKLY_FAILING_ERROR_RATE, WEEKLY_FAILING_MIN_CORRECTIONS,
    estimate_text_tokens, is_high_risk_rule_change,
    is_multipurpose_automated_sender, is_public_or_platform_domain,
    truncate_text_to_tokens,
};
pub use distillation::{
    MonthlyCategoryStat, MonthlyCorrectionNote, MonthlyDomainStat,
    MonthlyProfileContext, MonthlySubjectStat, MonthlySynthesizedProfile,
};
pub use domain::{
    ApprovalKind, ApprovalSource, ApprovalStatus, AuthMode, CredentialKind,
    DistillationStatus, DistillationTier, FolderRole, McpAccessMode,
    McpToolTier, ProviderRegion, RuleMatchType, RuleSource, SyncErrorKind,
    SyncStatus, TriageSource, Urgency,
};
pub use dto::{
    AccountFolderCountsDto, AccountSummaryDto, AccountSyncErrorDto,
    AiEngineConfigDto, AiModelOptionDto, AiRoutingStatusDto, AiSlotKind,
    ApprovalDecisionDto, ApprovalProposalSummaryDto, ApprovalResolutionDto,
    AutostartStatusDto, BatchItemErrorDto, CancelLayaDownloadResponseDto,
    CancelLocalLlmDownloadResponseDto, CancelOAuthLoginRequest,
    CancelOAuthLoginResponseDto, CategorySummaryDto, CliPreset,
    ComposeAttachmentDto, ComposeDraftDto, CopyCredentialSecretResponseDto,
    CopyMessageOtpResponseDto, CreateAccountRequest, CreateCategoryRequest,
    CredentialSummaryDto, DEFAULT_AI_CONFIDENCE_THRESHOLD,
    DEFAULT_GENERATIVE_ENDPOINT, DEFAULT_GENERATIVE_MODEL,
    DEFAULT_LAYA_ENDPOINT, DEFAULT_LAYA_MODEL, DEFAULT_LOCAL_LLM_ENDPOINT,
    DEFAULT_LOCAL_LLM_MODEL, DTO_SCHEMA_VERSION, DaemonStatusDto,
    DecisionSlotConfigDto, DecisionSlotProvider, DeleteAccountRequest,
    DeleteAccountResponseDto, DeleteCategoryRequest, DeleteCategoryResponseDto,
    DeleteComposeDraftRequest, DeleteComposeDraftResponseDto,
    DeleteCredentialRequest, DeleteCredentialResponse,
    DeleteLayaModelResponseDto, DeleteLocalLlmRequest,
    DeleteLocalLlmResponseDto, DetectLocalAiToolsResponseDto,
    DetectMailProviderRequest, DetectedLocalToolDto, DownloadAttachmentRequest,
    DownloadAttachmentResponseDto, DownloadLayaModelRequest,
    DownloadLayaModelResponseDto, DownloadLocalLlmRequest,
    DownloadLocalLlmResponseDto, FolderCountsDto, FolderSyncStateDto,
    GenerativeSlotConfigDto, GenerativeSlotProvider, GetFolderCountsRequest,
    GetMessageDetailRequest, LayaMirrorSource, LayaModelVariant,
    LayaRuntimeStatusDto, ListAiModelsRequest, ListAiModelsResponseDto,
    ListFolderSyncStatesRequest, ListFolderSyncStatesResponseDto,
    ListMessagesRequest, LocalLlmMirrorSource, LocalLlmRuntimeStatusDto,
    LocalLlmTier, LocalToolInstallStatus, MarkMessageReadRequest,
    MarkMessageReadResponseDto, MarkNotSpamRequest, MessageAttachmentDto,
    MessageBatchActionStatus, MessageDetailDto, MessageFolderActionResponseDto,
    MessageListResponseDto, MessageSearchHitDto, MessageSummaryDto, NewAccount,
    NewAnalysisRecord, NewApprovalProposal, NewAuditLog, NewCategory,
    NewCorrectionMemory, NewDistillationRun, NewMessage, NewMessageRecord,
    NewRule, NewUserProfilePrompt, OAuthLoginStatus, ProbeAiSlotRequest,
    ProbeAiSlotResponseDto, ProviderDetectionDto, ReauthorizeAccountRequest,
    RenderMessageHtmlRequest, RenderedMessageHtmlDto, ReportSpamRequest,
    ResetMessageCacheRequest, ResetMessageCacheResponseDto,
    RestoreMessagesRequest, SaveComposeDraftRequest, SaveCredentialRequest,
    SaveUpdateSettingsRequest, SearchMessagesRequest, SendMailRequest,
    SendMailResponseDto, SetAutostartEnabledRequest, SetMessageStarredRequest,
    SetMessageStarredResponseDto, StartOAuthLoginRequest,
    StartOAuthLoginResponseDto, TestAccountConnectionRequest,
    TestAccountConnectionResponseDto, TraySyncSummaryDto,
    TriggerAccountSyncRequest, TriggerSyncRequest, TriggerSyncResponseDto,
    UpdateAccountRequest, UpdateCategoryRequest, UpdateSettingsDto,
    is_cli_model_flag, validate_ai_engine_config,
    validate_http_or_https_endpoint, validate_loopback_http_endpoint,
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
    EmailRenderTheme, SanitizedHtmlResult, render_plaintext_as_email_document,
    render_plaintext_as_email_document_with_theme,
    render_plaintext_as_html_fragment, render_sandboxed_email_document,
    render_sandboxed_email_document_with_theme, sanitize_email_html,
    wrap_email_document_with_theme,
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
    BatchTriageScope, BatchTriageStatusDto, CURRENT_TRIAGE_CLEAN_VERSION,
    CancelBatchTriageResponseDto, CategoryPromptRecord, CorrectionMemoryRecord,
    CorrectionMemorySummaryDto, DeleteRuleRequest, DeleteRuleResponseDto,
    EnabledHardRule, HIGH_CONFIDENCE_OTP_THRESHOLD, HardRuleMatchType,
    HardRuleSource, HardRuleSummaryDto, L0EvalInput, L0RuleMatch,
    MAX_CACHED_CLEAN_BODY_CHARS, MarkMessageTriageRequest,
    MarkMessageTriageResponseDto, OtpActionKind, OtpExtraction,
    RulesListResponseDto, TriageAllMessagesRequest,
    TriageAllMessagesResponseDto, TriageMarkScope, TriageMessageSnapshot,
    TriagePersistenceUpdate, clean_body_for_triage,
    clean_message_body_for_triage, compute_subject_fingerprint,
    evaluate_l0_rules, extract_otp_heuristic, strip_html_to_plain_text,
};

#[cfg(test)]
mod tests;
