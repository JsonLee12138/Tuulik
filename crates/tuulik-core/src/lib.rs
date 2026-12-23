//! `tuulik-core`: 100% cross-platform core domain, storage, credentials,
//! zero-trust HTML sanitizer, approval policy, and unified [`TuulikService`]
//! facade.
//!
//! This crate is intentionally free of desktop GUI, Tauri, tray, and desktop-
//! specific OS dependencies so desktop and future Flutter mobile targets share
//! the exact same business logic and DTO contract (ADR-001).

pub mod a2ui;
pub mod acp;
pub mod adapters;
pub mod analytics;
pub mod approval;
pub mod assistant;
pub mod bell;
pub mod cleanup;
pub mod credentials;
pub mod diagnostics;
pub mod distillation;
pub mod domain;
pub mod dto;
pub mod error;
pub mod mcp;
pub mod sanitizer;
mod sanitizer_css;
pub mod service;
pub mod storage;
pub mod translation;
pub mod triage;

pub use a2ui::{
    A2UI_PROTOCOL_VERSION, A2UI_TUULIK_CATALOG_ID, A2uiSurfacePayload,
    ALLOWED_A2UI_COMPONENTS, build_cleanup_plan_surface,
    build_rule_proposal_surface, build_search_results_surface,
    extract_and_validate_a2ui_blocks, validate_a2ui_messages,
};
pub use assistant::{
    AssembledAssistantContext, AssistantContextInput,
    build_assistant_context_prompt,
};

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
pub use cleanup::approval_exec::{
    McpSendEmailPrepareOutcome, McpUnsubscribePrepareOutcome,
};
pub use cleanup::{
    BatchApprovalItemResultDto, BatchApprovalResultStatus, CleanupAction,
    CleanupExecutionStatus, CleanupMessageErrorDto, CleanupPlanDto,
    CleanupScope, CleanupSenderCountDto, DEFAULT_MUTATION_MAX_RETRIES,
    ExecuteCleanupRequest, ExecuteCleanupResponseDto,
    McpHighRiskUnsubscribePayload, McpSendEmailApprovalPayload,
    MessageProtectionCheck, MessageUnsubscribeInfo, MutationAction,
    MutationQueueItem, MutationStatus, NewWhitelistEntry, PlanCleanupRequest,
    PreparedMcpSendEmail, PreparedMcpUnsubscribe, ResolveApprovalBatchRequest,
    ResolveApprovalBatchResponseDto, UnsubscribeMethod,
    UnsubscribeSenderRequest, UnsubscribeSenderResponseDto, UnsubscribeStatus,
    WhitelistEntryDto, WhitelistMatchType, compute_mutation_backoff_secs,
    compute_mutation_idempotency_key, is_sender_whitelisted,
};
pub use credentials::{
    AI_CREDENTIAL_SERVICE, CREDENTIALS_FILE_NAME, CUSTOM_CREDENTIAL_SERVICE,
    LazyCredentialStore, MAIL_CREDENTIAL_SERVICE, SecretString,
    mask_secret_preview, write_atomic_private,
};
pub use diagnostics::{
    DiagnosticEventCode, DiagnosticLevel, DiagnosticRateLimiter,
    ReportDiagnosticEventRequest, ReportDiagnosticEventResponseDto,
    ScrubbedDiagnosticEvent, scrub_diagnostic_event, scrub_diagnostic_text,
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
    A2uiSurfaceActionStateDto, AccountFolderCountsDto, AccountSummaryDto,
    AccountSyncErrorDto, AiAuthStatus, AiEngineConfigDto, AiModelOptionDto,
    AiRoutingStatusDto, AiSlotKind, ApprovalDecisionDto,
    ApprovalProposalSummaryDto, ApprovalResolutionDto, AssistantBlockDto,
    AssistantContextSnapshotDto, AssistantMessageDto, AssistantMessageRole,
    AssistantStreamEventDto, AssistantStreamEventKind,
    AssistantThreadDetailDto, AssistantThreadSummaryDto, AssistantToolStatus,
    AssistantTurnStatus, AutostartStatusDto, BatchItemErrorDto,
    CancelAssistantRunRequest, CancelAssistantRunResponseDto,
    CancelLayaDownloadResponseDto, CancelLocalLlmDownloadResponseDto,
    CancelOAuthLoginRequest, CancelOAuthLoginResponseDto, CategorySummaryDto,
    CliPreset, ComposeAttachmentDto, ComposeDraftDto,
    CopyCredentialSecretResponseDto, CopyMessageOtpResponseDto,
    CreateAccountRequest, CreateAssistantThreadRequest, CreateCategoryRequest,
    CredentialSummaryDto, DEFAULT_AI_CONFIDENCE_THRESHOLD,
    DEFAULT_GENERATIVE_ENDPOINT, DEFAULT_GENERATIVE_MODEL,
    DEFAULT_LAYA_ENDPOINT, DEFAULT_LAYA_MODEL, DEFAULT_LOCAL_LLM_ENDPOINT,
    DEFAULT_LOCAL_LLM_MODEL, DTO_SCHEMA_VERSION, DaemonStatusDto,
    DecisionSlotConfigDto, DecisionSlotProvider, DeleteAccountRequest,
    DeleteAccountResponseDto, DeleteAssistantThreadRequest,
    DeleteAssistantThreadResponseDto, DeleteCategoryRequest,
    DeleteCategoryResponseDto, DeleteComposeDraftRequest,
    DeleteComposeDraftResponseDto, DeleteCredentialRequest,
    DeleteCredentialResponse, DeleteLayaModelResponseDto,
    DeleteLocalLlmRequest, DeleteLocalLlmResponseDto,
    DetectLocalAiToolsResponseDto, DetectMailProviderRequest,
    DetectedLocalToolDto, DownloadAttachmentRequest,
    DownloadAttachmentResponseDto, DownloadLayaModelRequest,
    DownloadLayaModelResponseDto, DownloadLocalLlmRequest,
    DownloadLocalLlmResponseDto, ExecuteAssistantA2uiActionRequest,
    ExecuteAssistantA2uiActionResponseDto, FolderCountsDto, FolderSyncStateDto,
    GenerativeSlotConfigDto, GenerativeSlotProvider, GetAssistantThreadRequest,
    GetFolderCountsRequest, GetMessageDetailRequest,
    GetMessageOtpDisplayRequest, GetMessageTranslationRequest,
    GetThreadMessagesRequest, LaunchAiCliLoginRequest,
    LaunchAiCliLoginResponseDto, LayaMirrorSource, LayaModelVariant,
    LayaRuntimeStatusDto, ListAiModelsRequest, ListAiModelsResponseDto,
    ListAssistantThreadsRequest, ListFolderSyncStatesRequest,
    ListFolderSyncStatesResponseDto, ListMessagesRequest, LocalLlmMirrorSource,
    LocalLlmRuntimeStatusDto, LocalLlmTier, LocalToolInstallStatus,
    MarkMessageReadRequest, MarkMessageReadResponseDto, MarkNotSpamRequest,
    MessageAttachmentDto, MessageBatchActionStatus, MessageDetailDto,
    MessageFolderActionResponseDto, MessageListResponseDto,
    MessageOtpDisplayDto, MessageSearchHitDto, MessageSummaryDto,
    MessageTranslationDto, NewAccount, NewAnalysisRecord, NewApprovalProposal,
    NewAuditLog, NewCategory, NewCorrectionMemory, NewDistillationRun,
    NewMessage, NewMessageRecord, NewRule, NewUserProfilePrompt,
    OAuthLoginStatus, PrivacySettingsDto, ProbeAiSlotRequest,
    ProbeAiSlotResponseDto, ProviderDetectionDto, ReauthorizeAccountRequest,
    RecordAssistantRepairLessonRequest, RecordAssistantRepairLessonResponseDto,
    RenderMessageHtmlRequest, RenderedMessageHtmlDto, ReportSpamRequest,
    ResetMessageCacheRequest, ResetMessageCacheResponseDto,
    RestoreMessagesRequest, RevertAssistantMessageRequest,
    RevertAssistantMessageResponseDto, SaveComposeDraftRequest,
    SaveCredentialRequest, SaveUpdateSettingsRequest, SearchMessagesRequest,
    SendAssistantMessageRequest, SendAssistantMessageResponseDto,
    SendMailRequest, SendMailResponseDto, SetAutostartEnabledRequest,
    SetMessageStarredRequest, SetMessageStarredResponseDto,
    StartOAuthLoginRequest, StartOAuthLoginResponseDto,
    TestAccountConnectionRequest, TestAccountConnectionResponseDto,
    ThreadMessageDirection, ThreadMessageItemDto, ThreadMessagesResponseDto,
    TranslateMessageRequest, TraySyncSummaryDto, TriggerAccountSyncRequest,
    TriggerSyncRequest, TriggerSyncResponseDto, UpdateAccountRequest,
    UpdateCategoryRequest, UpdateSettingsDto, is_cli_model_flag,
    validate_ai_engine_config, validate_http_or_https_endpoint,
    validate_loopback_http_endpoint,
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
    EmailRenderTheme, SanitizedHtmlResult, html_has_visible_content,
    render_plaintext_as_email_document,
    render_plaintext_as_email_document_with_theme,
    render_plaintext_as_html_fragment, render_sandboxed_email_document,
    render_sandboxed_email_document_with_theme, sanitize_email_html,
    split_quoted_plaintext, wrap_email_document_with_theme,
};
pub use service::{ServiceRuntimeInfo, TuulikService, validate_message_id};
pub use storage::{
    AccountSyncRecord, AiWindowStats, ApprovalRecord, AttachmentFetchContext,
    CredentialMetadataRecord, FinalizeQuickReplyInput,
    LOCAL_SENT_REMOTE_FOLDER, MAX_QUICK_REPLY_CHARS, MailEventRecord,
    PrepareQuickReplyOutcome, PreparedQuickReply, SaveMessageTranslationRecord,
    Storage, StoredMessageHtml, SyncCheckpointRecord, build_sanitized_html_url,
    sanitize_account_error_message, sanitize_account_sync_error_for_display,
};
pub use translation::{
    DEFAULT_TRANSLATION_BATCH_MAX_CHARS, ParsedTranslationBatch,
    TranslatableSegment, apply_translated_html_segments,
    chunk_translation_segments, compute_translation_source_hash,
    extract_translatable_html_segments, parse_translation_batch_output,
};
pub use triage::{
    BatchTriageScope, BatchTriageStatusDto, CURRENT_TRIAGE_CLEAN_VERSION,
    CancelBatchTriageResponseDto, CategoryPromptRecord, CorrectionMemoryRecord,
    CorrectionMemorySummaryDto, DeleteRuleRequest, DeleteRuleResponseDto,
    EnabledHardRule, HIGH_CONFIDENCE_OTP_THRESHOLD, HardRuleMatchType,
    HardRuleSource, HardRuleSummaryDto, L0EvalInput, L0RuleMatch,
    MAX_CACHED_CLEAN_BODY_CHARS, MarkMessageTriageRequest,
    MarkMessageTriageResponseDto, OTP_DISPLAY_MASK, OtpActionKind,
    OtpExtraction, RulesListResponseDto, TriageAllMessagesRequest,
    TriageAllMessagesResponseDto, TriageMarkScope, TriageMessageSnapshot,
    TriagePersistenceUpdate, clean_body_for_triage,
    clean_message_body_for_triage, compute_subject_fingerprint,
    evaluate_l0_rules, extract_otp_heuristic, mask_otp_in_html,
    redact_otp_in_text, strip_html_to_plain_text,
};

#[cfg(test)]
mod tests;
