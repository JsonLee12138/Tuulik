//! Thin Local IPC forwarding bridge from `tuulik-app` to `tuulik-daemon`.
//!
//! Strictly contains zero business logic, SQL, credential encryption, or mail
//! protocol handling: every operation simply forwards an authenticated RPC to
//! `tuulik-daemon` (reconnecting once transparently if the daemon restarted).

use std::fmt;
use std::io::ErrorKind;
use std::sync::Mutex;
use std::time::Duration;

use tuulik_core::{
    AccountSummaryDto, AcpConfigDto, AiEngineConfigDto, AiRoutingStatusDto,
    AnalysisStatsDto, ApprovalPolicyDto, ApprovalProposalSummaryDto,
    AuthenticateAcpRequest, AuthenticateAcpResponseDto, AutostartStatusDto,
    BatchTriageStatusDto, CancelBatchTriageResponseDto,
    CancelLayaDownloadResponseDto, CancelLocalLlmDownloadResponseDto,
    CancelOAuthLoginResponseDto, CategorySummaryDto, CleanupPlanDto,
    ComposeDraftDto, CreateAccountRequest, CreateCategoryRequest,
    CredentialSummaryDto, DaemonStatusDto, DeleteAccountResponseDto,
    DeleteCategoryRequest, DeleteCategoryResponseDto,
    DeleteComposeDraftRequest, DeleteComposeDraftResponseDto,
    DeleteCredentialResponse, DeleteLayaModelResponseDto,
    DeleteLocalLlmRequest, DeleteLocalLlmResponseDto, DeleteRuleResponseDto,
    DetectLocalAiToolsResponseDto, DistillationRunSummaryDto,
    DownloadAttachmentRequest, DownloadAttachmentResponseDto,
    DownloadLayaModelRequest, DownloadLayaModelResponseDto,
    DownloadLocalLlmRequest, DownloadLocalLlmResponseDto,
    ExecuteCleanupRequest, ExecuteCleanupResponseDto, FailedReplyDraftDto,
    FolderCountsDto, LaunchAiCliLoginRequest, LaunchAiCliLoginResponseDto,
    LayaRuntimeStatusDto, ListAcpModelsRequest, ListAiModelsRequest,
    ListAiModelsResponseDto, ListAuditLogsRequest, ListAuditLogsResponseDto,
    ListDigestBatchResponseDto, ListDistillationRunsResponseDto,
    ListFolderSyncStatesRequest, ListFolderSyncStatesResponseDto,
    ListMessagesRequest, LocalLlmRuntimeStatusDto, MarkMessageReadResponseDto,
    MarkMessageTriageRequest, MarkMessageTriageResponseDto, MarkNotSpamRequest,
    MessageDetailDto, MessageFolderActionResponseDto, MessageListResponseDto,
    MessageSearchHitDto, NotificationPolicyDto, PlanCleanupRequest,
    ProbeAcpConnectionResponseDto, ProbeAiSlotRequest, ProbeAiSlotResponseDto,
    ProviderDetectionDto, ReauthorizeAccountRequest,
    RecordMessageBehaviorRequest, RecordMessageBehaviorResponseDto,
    RenderedMessageHtmlDto, ReportSpamRequest, ResetMessageCacheRequest,
    ResetMessageCacheResponseDto, ResolveApprovalBatchRequest,
    ResolveApprovalBatchResponseDto, RestoreMessagesRequest,
    RollbackDistillationRunResponseDto, RulesListResponseDto,
    RunDistillationRequest, SaveApprovalPolicyRequest, SaveComposeDraftRequest,
    SaveCredentialRequest, SaveUpdateSettingsRequest, SearchMessagesRequest,
    SendMailRequest, SendMailResponseDto, SendQuickReplyRequest,
    SendQuickReplyResponseDto, SetMessageStarredRequest,
    SetMessageStarredResponseDto, StartOAuthLoginRequest,
    StartOAuthLoginResponseDto, TestAccountConnectionRequest,
    TestAccountConnectionResponseDto, TestAcpEventRequest,
    TestAcpEventResponseDto, TraySyncSummaryDto, TriageAllMessagesRequest,
    TriageAllMessagesResponseDto, TriggerAccountSyncRequest,
    TriggerSyncResponseDto, UndoAuditActionResponseDto,
    UnsubscribeSenderResponseDto, UpdateAccountRequest, UpdateCategoryRequest,
    UpdateSettingsDto, UpdateUserProfilePromptRequest,
    UpdateUserProfilePromptResponseDto,
};
use tuulik_daemon::{
    DEFAULT_CONNECTION_PROBE_IPC_TIMEOUT, DEFAULT_OAUTH_IPC_TIMEOUT,
    DEFAULT_OS_AUTH_TIMEOUT, DEFAULT_QUICK_REPLY_IPC_TIMEOUT,
    DEFAULT_SHUTDOWN_IO_TIMEOUT, GuiEventSubscription, IpcClient, IpcError,
};
use zeroize::Zeroizing;

use crate::daemon_launcher::{DaemonConnectError, DaemonLauncher};

/// Dedicated socket timeout for long-running `trigger_account_sync` IPC calls
/// executed on an isolated short-lived connection.
pub const DEFAULT_SYNC_IPC_TIMEOUT: Duration = Duration::from_secs(90);

/// Dedicated socket timeout for potentially slow Phase 3B/4A operations
/// (distillation runs, RFC 8058 HTTP POST).
pub const DEFAULT_ISOLATED_OP_IPC_TIMEOUT: Duration = Duration::from_mins(1);

/// Dedicated socket timeout for `resolve_approval_batch` (150s).
///
/// Strictly exceeds `tuulik_daemon::DEFAULT_OS_AUTH_TIMEOUT` (120s) by 30s so
/// interactive OS authentication prompts (`Touch ID` / `Polkit` / `CredUI`)
/// cannot trigger a premature client timeout while the daemon executes an
/// approved `expunge`.
pub const DEFAULT_APPROVAL_IPC_TIMEOUT: Duration =
    Duration::from_secs(DEFAULT_OS_AUTH_TIMEOUT.as_secs() + 30);

/// In-process concealed clipboard copy payload: `(plaintext_secret, masked_preview)`.
pub type SecretCopyPayload = (Zeroizing<String>, Option<String>);

/// Thin transport trait forwarding Tauri commands to `tuulik-daemon`.
pub trait DaemonBridge: Send + Sync + fmt::Debug {
    fn get_daemon_status(&self) -> Result<DaemonStatusDto, String>;
    fn list_accounts(&self) -> Result<Vec<AccountSummaryDto>, String>;
    fn list_categories(&self) -> Result<Vec<CategorySummaryDto>, String>;
    fn create_category(
        &self,
        _req: &CreateCategoryRequest,
    ) -> Result<CategorySummaryDto, String> {
        Err("create_category is not supported on this bridge".to_owned())
    }
    fn update_category(
        &self,
        _req: &UpdateCategoryRequest,
    ) -> Result<CategorySummaryDto, String> {
        Err("update_category is not supported on this bridge".to_owned())
    }
    fn delete_category(
        &self,
        _req: &DeleteCategoryRequest,
    ) -> Result<DeleteCategoryResponseDto, String> {
        Err("delete_category is not supported on this bridge".to_owned())
    }
    fn list_pending_approvals(
        &self,
    ) -> Result<Vec<ApprovalProposalSummaryDto>, String>;
    fn get_ai_routing_status(&self) -> Result<AiRoutingStatusDto, String>;
    fn list_credentials(&self) -> Result<Vec<CredentialSummaryDto>, String>;
    fn save_credential(
        &self,
        req: &SaveCredentialRequest,
    ) -> Result<CredentialSummaryDto, String>;
    fn delete_credential(
        &self,
        id: &str,
    ) -> Result<DeleteCredentialResponse, String>;
    fn detect_mail_provider(
        &self,
        email: &str,
        provider_id: Option<&str>,
    ) -> Result<ProviderDetectionDto, String>;
    fn create_account(
        &self,
        req: &CreateAccountRequest,
    ) -> Result<AccountSummaryDto, String>;
    fn trigger_account_sync(
        &self,
        account_id: Option<&str>,
    ) -> Result<TriggerSyncResponseDto, String>;
    fn trigger_account_sync_request(
        &self,
        req: &TriggerAccountSyncRequest,
    ) -> Result<TriggerSyncResponseDto, String> {
        self.trigger_account_sync(req.account_id.as_deref())
    }
    fn reset_message_cache(
        &self,
        req: &ResetMessageCacheRequest,
    ) -> Result<ResetMessageCacheResponseDto, String> {
        let _ = req;
        Err("reset_message_cache is not supported by this bridge".to_owned())
    }
    fn list_folder_sync_states(
        &self,
        req: &ListFolderSyncStatesRequest,
    ) -> Result<ListFolderSyncStatesResponseDto, String> {
        let _ = req;
        Ok(ListFolderSyncStatesResponseDto::default())
    }
    fn list_messages(
        &self,
        req: &ListMessagesRequest,
    ) -> Result<MessageListResponseDto, String>;
    fn search_messages(
        &self,
        req: &SearchMessagesRequest,
    ) -> Result<Vec<MessageSearchHitDto>, String>;
    fn get_message_detail(
        &self,
        message_id: &str,
    ) -> Result<MessageDetailDto, String>;
    fn mark_message_read(
        &self,
        message_id: &str,
        is_read: bool,
    ) -> Result<MarkMessageReadResponseDto, String>;
    fn render_message_html(
        &self,
        message_id: &str,
        allow_remote_images: bool,
    ) -> Result<RenderedMessageHtmlDto, String>;
    fn render_message_html_masked(
        &self,
        message_id: &str,
        allow_remote_images: bool,
        _mask_otp: bool,
    ) -> Result<RenderedMessageHtmlDto, String> {
        self.render_message_html(message_id, allow_remote_images)
    }
    fn get_thread_messages(
        &self,
        _req: &tuulik_core::GetThreadMessagesRequest,
    ) -> Result<tuulik_core::ThreadMessagesResponseDto, String> {
        Err("unsupported".to_owned())
    }
    fn translate_message(
        &self,
        _req: &tuulik_core::TranslateMessageRequest,
    ) -> Result<tuulik_core::MessageTranslationDto, String> {
        Err("unsupported".to_owned())
    }
    fn get_message_translation(
        &self,
        _req: &tuulik_core::GetMessageTranslationRequest,
    ) -> Result<Option<tuulik_core::MessageTranslationDto>, String> {
        Ok(None)
    }
    fn get_message_translated_html(
        &self,
        _message_id: &str,
        _target_lang: &str,
        _mask_otp: bool,
    ) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn list_assistant_threads(
        &self,
        _req: &tuulik_core::ListAssistantThreadsRequest,
    ) -> Result<Vec<tuulik_core::AssistantThreadSummaryDto>, String> {
        Ok(Vec::new())
    }
    fn get_assistant_thread(
        &self,
        _thread_id: &str,
    ) -> Result<tuulik_core::AssistantThreadDetailDto, String> {
        Err("unsupported".to_owned())
    }
    fn create_assistant_thread(
        &self,
        _req: &tuulik_core::CreateAssistantThreadRequest,
    ) -> Result<tuulik_core::AssistantThreadSummaryDto, String> {
        Err("unsupported".to_owned())
    }
    fn delete_assistant_thread(
        &self,
        _thread_id: &str,
    ) -> Result<tuulik_core::DeleteAssistantThreadResponseDto, String> {
        Err("unsupported".to_owned())
    }
    fn revert_assistant_message(
        &self,
        _req: &tuulik_core::RevertAssistantMessageRequest,
    ) -> Result<tuulik_core::RevertAssistantMessageResponseDto, String> {
        Err("unsupported".to_owned())
    }
    fn send_assistant_message(
        &self,
        _req: &tuulik_core::SendAssistantMessageRequest,
    ) -> Result<tuulik_core::SendAssistantMessageResponseDto, String> {
        Err("unsupported".to_owned())
    }
    fn cancel_assistant_run(
        &self,
        _run_id: &str,
    ) -> Result<tuulik_core::CancelAssistantRunResponseDto, String> {
        Err("unsupported".to_owned())
    }
    fn execute_assistant_a2ui_action(
        &self,
        _req: &tuulik_core::ExecuteAssistantA2uiActionRequest,
    ) -> Result<tuulik_core::ExecuteAssistantA2uiActionResponseDto, String>
    {
        Err("unsupported".to_owned())
    }
    fn record_assistant_repair_lesson(
        &self,
        _req: &tuulik_core::RecordAssistantRepairLessonRequest,
    ) -> Result<tuulik_core::RecordAssistantRepairLessonResponseDto, String>
    {
        Err("unsupported".to_owned())
    }
    fn get_privacy_settings(
        &self,
    ) -> Result<tuulik_core::PrivacySettingsDto, String> {
        Ok(tuulik_core::PrivacySettingsDto::default())
    }
    fn save_privacy_settings(
        &self,
        _settings: &tuulik_core::PrivacySettingsDto,
    ) -> Result<tuulik_core::PrivacySettingsDto, String> {
        Err("unsupported".to_owned())
    }
    fn get_message_otp_display(
        &self,
        _message_id: &str,
    ) -> Result<tuulik_core::MessageOtpDisplayDto, String> {
        Err("unsupported".to_owned())
    }
    fn get_autostart_status(&self) -> Result<AutostartStatusDto, String>;
    fn set_autostart_enabled(
        &self,
        enabled: bool,
    ) -> Result<AutostartStatusDto, String>;
    fn get_tray_summary(&self) -> Result<TraySyncSummaryDto, String>;
    fn get_ai_config(&self) -> Result<AiEngineConfigDto, String>;
    fn save_ai_config(
        &self,
        config: &AiEngineConfigDto,
    ) -> Result<AiEngineConfigDto, String>;
    fn probe_ai_slot(
        &self,
        req: &ProbeAiSlotRequest,
    ) -> Result<ProbeAiSlotResponseDto, String>;
    fn triage_all_messages(
        &self,
        req: &TriageAllMessagesRequest,
    ) -> Result<TriageAllMessagesResponseDto, String> {
        let _ = req;
        Err("triage_all_messages is not supported on this DaemonBridge"
            .to_owned())
    }
    fn get_batch_triage_status(&self) -> Result<BatchTriageStatusDto, String> {
        Ok(BatchTriageStatusDto::default())
    }
    fn cancel_batch_triage(
        &self,
    ) -> Result<CancelBatchTriageResponseDto, String> {
        Ok(CancelBatchTriageResponseDto { cancelled: false })
    }
    fn get_laya_runtime_status(&self) -> Result<LayaRuntimeStatusDto, String> {
        Err(
            "get_laya_runtime_status is not supported on this DaemonBridge"
                .to_owned(),
        )
    }
    fn download_laya_model(
        &self,
        req: &DownloadLayaModelRequest,
    ) -> Result<DownloadLayaModelResponseDto, String> {
        let _ = req;
        Err("download_laya_model is not supported on this DaemonBridge"
            .to_owned())
    }
    fn cancel_laya_download(
        &self,
    ) -> Result<CancelLayaDownloadResponseDto, String> {
        Ok(CancelLayaDownloadResponseDto { cancelled: false })
    }
    fn delete_laya_model(&self) -> Result<DeleteLayaModelResponseDto, String> {
        Ok(DeleteLayaModelResponseDto { deleted: false })
    }
    fn get_local_llm_runtime_status(
        &self,
    ) -> Result<LocalLlmRuntimeStatusDto, String> {
        Err(
            "get_local_llm_runtime_status is not supported on this DaemonBridge"
                .to_owned(),
        )
    }
    fn download_local_llm(
        &self,
        req: &DownloadLocalLlmRequest,
    ) -> Result<DownloadLocalLlmResponseDto, String> {
        let _ = req;
        Err("download_local_llm is not supported on this DaemonBridge"
            .to_owned())
    }
    fn cancel_local_llm_download(
        &self,
    ) -> Result<CancelLocalLlmDownloadResponseDto, String> {
        Ok(CancelLocalLlmDownloadResponseDto { cancelled: false })
    }
    fn delete_local_llm(
        &self,
        req: &DeleteLocalLlmRequest,
    ) -> Result<DeleteLocalLlmResponseDto, String> {
        let _ = req;
        Ok(DeleteLocalLlmResponseDto { deleted: false })
    }
    fn list_rules(&self) -> Result<RulesListResponseDto, String>;
    fn mark_message_triage(
        &self,
        req: &MarkMessageTriageRequest,
    ) -> Result<MarkMessageTriageResponseDto, String>;
    fn delete_rule(
        &self,
        rule_id: &str,
    ) -> Result<DeleteRuleResponseDto, String>;
    fn get_notification_policy(&self) -> Result<NotificationPolicyDto, String>;
    fn save_notification_policy(
        &self,
        policy: &NotificationPolicyDto,
    ) -> Result<NotificationPolicyDto, String>;
    fn record_message_behavior(
        &self,
        req: &RecordMessageBehaviorRequest,
    ) -> Result<RecordMessageBehaviorResponseDto, String>;
    fn get_analysis_stats(
        &self,
        window_days: Option<u32>,
    ) -> Result<AnalysisStatsDto, String>;
    fn list_distillation_runs(
        &self,
        limit: Option<u32>,
    ) -> Result<ListDistillationRunsResponseDto, String>;
    fn run_distillation(
        &self,
        req: &RunDistillationRequest,
    ) -> Result<DistillationRunSummaryDto, String>;
    fn rollback_distillation_run(
        &self,
        run_id: &str,
    ) -> Result<RollbackDistillationRunResponseDto, String>;
    fn update_user_profile_prompt(
        &self,
        req: &UpdateUserProfilePromptRequest,
    ) -> Result<UpdateUserProfilePromptResponseDto, String>;
    fn plan_cleanup(
        &self,
        req: &PlanCleanupRequest,
    ) -> Result<CleanupPlanDto, String>;
    fn execute_cleanup(
        &self,
        req: &ExecuteCleanupRequest,
    ) -> Result<ExecuteCleanupResponseDto, String>;
    fn resolve_approval_batch(
        &self,
        req: &ResolveApprovalBatchRequest,
    ) -> Result<ResolveApprovalBatchResponseDto, String>;
    fn unsubscribe_sender(
        &self,
        message_id: &str,
    ) -> Result<UnsubscribeSenderResponseDto, String>;
    fn get_folder_counts(
        &self,
        account_id: Option<&str>,
    ) -> Result<FolderCountsDto, String>;
    fn set_message_starred(
        &self,
        req: &SetMessageStarredRequest,
    ) -> Result<SetMessageStarredResponseDto, String>;
    fn restore_messages(
        &self,
        req: &RestoreMessagesRequest,
    ) -> Result<MessageFolderActionResponseDto, String>;
    fn report_spam(
        &self,
        req: &ReportSpamRequest,
    ) -> Result<MessageFolderActionResponseDto, String>;
    fn mark_not_spam(
        &self,
        req: &MarkNotSpamRequest,
    ) -> Result<MessageFolderActionResponseDto, String>;
    fn test_account_connection(
        &self,
        req: &TestAccountConnectionRequest,
    ) -> Result<TestAccountConnectionResponseDto, String>;
    fn start_oauth_login(
        &self,
        req: &StartOAuthLoginRequest,
    ) -> Result<StartOAuthLoginResponseDto, String>;
    fn cancel_oauth_login(
        &self,
        session_id: &str,
    ) -> Result<CancelOAuthLoginResponseDto, String> {
        let _ = session_id;
        Ok(CancelOAuthLoginResponseDto { cancelled: false })
    }
    fn reauthorize_account(
        &self,
        req: &ReauthorizeAccountRequest,
    ) -> Result<AccountSummaryDto, String> {
        let _ = req;
        Err("reauthorize_account is not supported on this DaemonBridge"
            .to_owned())
    }
    fn update_account(
        &self,
        req: &UpdateAccountRequest,
    ) -> Result<AccountSummaryDto, String> {
        let _ = req;
        Err("update_account is not supported on this DaemonBridge".to_owned())
    }
    fn delete_account(
        &self,
        account_id: &str,
    ) -> Result<DeleteAccountResponseDto, String>;
    fn send_quick_reply(
        &self,
        req: &SendQuickReplyRequest,
    ) -> Result<SendQuickReplyResponseDto, String>;
    fn list_compose_drafts(&self) -> Result<Vec<ComposeDraftDto>, String> {
        Err("list_compose_drafts is not supported on this DaemonBridge"
            .to_owned())
    }
    fn save_compose_draft(
        &self,
        req: &SaveComposeDraftRequest,
    ) -> Result<ComposeDraftDto, String> {
        let _ = req;
        Err("save_compose_draft is not supported on this DaemonBridge"
            .to_owned())
    }
    fn delete_compose_draft(
        &self,
        req: &DeleteComposeDraftRequest,
    ) -> Result<DeleteComposeDraftResponseDto, String> {
        let _ = req;
        Err("delete_compose_draft is not supported on this DaemonBridge"
            .to_owned())
    }
    fn send_mail(
        &self,
        req: &SendMailRequest,
    ) -> Result<SendMailResponseDto, String> {
        let _ = req;
        Err("send_mail is not supported on this DaemonBridge".to_owned())
    }
    fn download_message_attachment(
        &self,
        req: &DownloadAttachmentRequest,
    ) -> Result<DownloadAttachmentResponseDto, String> {
        let _ = req;
        Err(
            "download_message_attachment is not supported on this DaemonBridge"
                .to_owned(),
        )
    }
    fn list_digest_batch_messages(
        &self,
        batch_id: &str,
    ) -> Result<ListDigestBatchResponseDto, String>;
    fn get_outbound_reply(
        &self,
        reply_id: &str,
    ) -> Result<Option<FailedReplyDraftDto>, String>;
    fn list_audit_logs(
        &self,
        req: &ListAuditLogsRequest,
    ) -> Result<ListAuditLogsResponseDto, String>;
    fn undo_audit_action(
        &self,
        undo_token: &str,
    ) -> Result<UndoAuditActionResponseDto, String>;
    fn get_approval_policy(&self) -> Result<ApprovalPolicyDto, String> {
        Ok(ApprovalPolicyDto::default())
    }
    fn save_approval_policy(
        &self,
        _req: &SaveApprovalPolicyRequest,
    ) -> Result<ApprovalPolicyDto, String> {
        Err("save_approval_policy is not supported on this bridge".to_owned())
    }
    fn get_update_settings(&self) -> Result<UpdateSettingsDto, String> {
        Err("get_update_settings is not supported on this bridge".to_owned())
    }
    fn save_update_settings(
        &self,
        _req: &SaveUpdateSettingsRequest,
    ) -> Result<UpdateSettingsDto, String> {
        Err("save_update_settings is not supported on this bridge".to_owned())
    }
    /// Retrieve plaintext OTP secret in-process only.
    ///
    /// Default implementation fails closed so Local IPC JSON bridges never
    /// transport plaintext OTP secrets across process boundaries.
    fn get_message_otp_secret(
        &self,
        _message_id: &str,
    ) -> Result<Option<Zeroizing<String>>, String> {
        Err(
            "OTP secret access is restricted to embedded desktop runtime"
                .to_owned(),
        )
    }
    /// Retrieve plaintext credential secret in-process only.
    ///
    /// Default implementation fails closed so Local IPC JSON bridges never
    /// transport plaintext credential secrets across process boundaries.
    fn get_credential_secret_for_copy(
        &self,
        _id: &str,
    ) -> Result<Option<SecretCopyPayload>, String> {
        Err(
            "Credential secret copy is restricted to embedded desktop runtime"
                .to_owned(),
        )
    }
    fn get_acp_config(&self) -> Result<AcpConfigDto, String> {
        Err("get_acp_config is not supported on this bridge".to_owned())
    }
    fn save_acp_config(
        &self,
        _config: &AcpConfigDto,
    ) -> Result<AcpConfigDto, String> {
        Err("save_acp_config is not supported on this bridge".to_owned())
    }
    fn probe_acp_connection(
        &self,
        _config: Option<&AcpConfigDto>,
    ) -> Result<ProbeAcpConnectionResponseDto, String> {
        Err("probe_acp_connection is not supported on this bridge".to_owned())
    }
    fn list_ai_models(
        &self,
        _req: &ListAiModelsRequest,
    ) -> Result<ListAiModelsResponseDto, String> {
        Err("list_ai_models is not supported on this bridge".to_owned())
    }
    fn authenticate_acp_agent(
        &self,
        _req: &AuthenticateAcpRequest,
    ) -> Result<AuthenticateAcpResponseDto, String> {
        Err("authenticate_acp_agent is not supported on this bridge".to_owned())
    }
    fn launch_ai_cli_login(
        &self,
        _req: &LaunchAiCliLoginRequest,
    ) -> Result<LaunchAiCliLoginResponseDto, String> {
        Err("launch_ai_cli_login is not supported on this bridge".to_owned())
    }
    fn detect_local_ai_tools(
        &self,
    ) -> Result<DetectLocalAiToolsResponseDto, String> {
        Err("detect_local_ai_tools is not supported on this bridge".to_owned())
    }
    fn list_acp_models(
        &self,
        _req: &ListAcpModelsRequest,
    ) -> Result<ListAiModelsResponseDto, String> {
        Err("list_acp_models is not supported on this bridge".to_owned())
    }
    fn send_acp_test_event(
        &self,
        _req: &TestAcpEventRequest,
    ) -> Result<TestAcpEventResponseDto, String> {
        Err("send_acp_test_event is not supported on this bridge".to_owned())
    }
    fn subscribe_events(&self) -> Option<GuiEventSubscription> {
        None
    }
    fn shutdown_daemon(&self) -> Result<(), String>;
}

/// Live Local IPC client wrapper backed by [`DaemonLauncher`].
///
/// Reuses an authenticated [`IpcClient`] connection across commands and
/// automatically re-runs [`DaemonLauncher::connect_or_launch`] on cold start or
/// transient transport disconnect so frontend "Retry connection" works
/// seamlessly.
#[derive(Debug)]
pub struct LiveDaemonBridge {
    launcher: DaemonLauncher,
    client: Mutex<Option<IpcClient>>,
    owns_daemon: bool,
}

impl LiveDaemonBridge {
    pub const fn new(launcher: DaemonLauncher) -> Self {
        Self {
            launcher,
            client: Mutex::new(None),
            owns_daemon: true,
        }
    }

    /// Construct a read/action IPC bridge attached to an already-running
    /// standalone `tuulik-daemon` (used by `--confirm-cleanup` when no GUI
    /// shell is subscribed). Exiting the window drops the local client cleanly
    /// without shutting down the external daemon.
    pub const fn new_external(launcher: DaemonLauncher) -> Self {
        Self {
            launcher,
            client: Mutex::new(None),
            owns_daemon: false,
        }
    }

    /// Eagerly verify or start `tuulik-daemon` and cache the authenticated IPC
    /// session.
    pub fn ensure_connected(&self) -> Result<(), DaemonConnectError> {
        #[cfg(not(windows))]
        let mut guard = self.client.lock().map_err(|_| DaemonConnectError {
            code: "IPC_LOCK_POISONED".to_owned(),
            endpoint_label: format!("{:?}", self.launcher.config().endpoint),
            attempts: 0,
            elapsed_ms: 0,
            retryable: true,
            last_error: "internal IPC client lock poisoned".to_owned(),
        })?;
        #[cfg(windows)]
        let guard = self.client.lock().map_err(|_| DaemonConnectError {
            code: "IPC_LOCK_POISONED".to_owned(),
            endpoint_label: format!("{:?}", self.launcher.config().endpoint),
            attempts: 0,
            elapsed_ms: 0,
            retryable: true,
            last_error: "internal IPC client lock poisoned".to_owned(),
        })?;
        if guard.is_none() {
            let connected = self.launcher.connect_or_launch()?;
            // On Windows, `interprocess` creates Named Pipes with
            // `FILE_FLAG_FIRST_PIPE_INSTANCE`, so keeping an idle client
            // handle open prevents a restarted daemon from rebinding the pipe.
            #[cfg(not(windows))]
            {
                *guard = Some(connected);
            }
            #[cfg(windows)]
            drop(connected);
        }
        drop(guard);
        Ok(())
    }

    fn execute<T>(
        &self,
        op: impl Fn(&mut IpcClient) -> Result<T, IpcError>,
    ) -> Result<T, String> {
        let mut guard = self
            .client
            .lock()
            .map_err(|_| "internal IPC client lock poisoned".to_owned())?;

        if guard.is_none() {
            *guard = Some(
                self.launcher
                    .connect_or_launch()
                    .map_err(|err| err.to_string())?,
            );
        }

        let first_attempt = guard.as_mut().map(&op);
        let outcome = match first_attempt {
            Some(Ok(val)) => Ok(val),
            Some(Err(err)) if is_reconnectable(&err) => {
                // Connection dropped (e.g., daemon restarted); reconnect once.
                *guard = None;
                let mut fresh = self
                    .launcher
                    .connect_or_launch()
                    .map_err(|e| e.to_string())?;
                let retried = op(&mut fresh).map_err(|e| e.to_string())?;
                *guard = Some(fresh);
                Ok(retried)
            }
            Some(Err(err)) => {
                if is_timeout_error(&err) {
                    // Drop the timed-out stream so a delayed server response
                    // cannot desynchronize subsequent requests, without
                    // automatically retrying the timed-out operation.
                    *guard = None;
                }
                Err(err.to_string())
            }
            None => Err("daemon IPC client unavailable".to_owned()),
        };
        #[cfg(windows)]
        {
            *guard = None;
        }
        drop(guard);
        outcome
    }

    fn execute_isolated<T>(
        &self,
        io_timeout: Duration,
        op: impl FnOnce(&mut IpcClient) -> Result<T, IpcError>,
    ) -> Result<T, String> {
        let mut client = self
            .launcher
            .connect_or_launch()
            .map_err(|err| err.to_string())?;
        client
            .set_io_timeout(Some(io_timeout))
            .map_err(|err| err.to_string())?;
        op(&mut client).map_err(|err| err.to_string())
    }
}

pub(crate) fn is_reconnectable(err: &IpcError) -> bool {
    match err {
        IpcError::Io(io_err) => !matches!(
            io_err.kind(),
            ErrorKind::TimedOut | ErrorKind::WouldBlock
        ),
        IpcError::Protocol(_) | IpcError::Unauthorized => true,
        _ => false,
    }
}

fn is_timeout_error(err: &IpcError) -> bool {
    matches!(
        err,
        IpcError::Io(io_err)
            if matches!(
                io_err.kind(),
                ErrorKind::TimedOut | ErrorKind::WouldBlock
            )
    )
}

impl DaemonBridge for LiveDaemonBridge {
    fn get_daemon_status(&self) -> Result<DaemonStatusDto, String> {
        self.execute(IpcClient::get_daemon_status)
    }

    fn list_accounts(&self) -> Result<Vec<AccountSummaryDto>, String> {
        self.execute(IpcClient::list_accounts)
    }

    fn list_categories(&self) -> Result<Vec<CategorySummaryDto>, String> {
        self.execute(IpcClient::list_categories)
    }

    fn create_category(
        &self,
        req: &CreateCategoryRequest,
    ) -> Result<CategorySummaryDto, String> {
        self.execute(|client| client.create_category(req))
    }

    fn update_category(
        &self,
        req: &UpdateCategoryRequest,
    ) -> Result<CategorySummaryDto, String> {
        self.execute(|client| client.update_category(req))
    }

    fn delete_category(
        &self,
        req: &DeleteCategoryRequest,
    ) -> Result<DeleteCategoryResponseDto, String> {
        self.execute(|client| client.delete_category(req))
    }

    fn list_pending_approvals(
        &self,
    ) -> Result<Vec<ApprovalProposalSummaryDto>, String> {
        self.execute(IpcClient::list_pending_approvals)
    }

    fn get_ai_routing_status(&self) -> Result<AiRoutingStatusDto, String> {
        self.execute(IpcClient::get_ai_routing_status)
    }

    fn list_credentials(&self) -> Result<Vec<CredentialSummaryDto>, String> {
        self.execute(IpcClient::list_credentials)
    }

    fn save_credential(
        &self,
        req: &SaveCredentialRequest,
    ) -> Result<CredentialSummaryDto, String> {
        self.execute(|client| client.save_credential(req))
    }

    fn delete_credential(
        &self,
        id: &str,
    ) -> Result<DeleteCredentialResponse, String> {
        self.execute(|client| client.delete_credential(id))
    }

    fn detect_mail_provider(
        &self,
        email: &str,
        provider_id: Option<&str>,
    ) -> Result<ProviderDetectionDto, String> {
        self.execute(|client| client.detect_mail_provider(email, provider_id))
    }

    fn create_account(
        &self,
        req: &CreateAccountRequest,
    ) -> Result<AccountSummaryDto, String> {
        self.execute(|client| client.create_account(req))
    }

    fn trigger_account_sync(
        &self,
        account_id: Option<&str>,
    ) -> Result<TriggerSyncResponseDto, String> {
        self.execute_isolated(DEFAULT_SYNC_IPC_TIMEOUT, |client| {
            client.trigger_account_sync(account_id)
        })
    }

    fn trigger_account_sync_request(
        &self,
        req: &TriggerAccountSyncRequest,
    ) -> Result<TriggerSyncResponseDto, String> {
        self.execute_isolated(DEFAULT_SYNC_IPC_TIMEOUT, |client| {
            client.trigger_account_sync_request(req)
        })
    }

    fn reset_message_cache(
        &self,
        req: &ResetMessageCacheRequest,
    ) -> Result<ResetMessageCacheResponseDto, String> {
        self.execute_isolated(DEFAULT_SYNC_IPC_TIMEOUT, |client| {
            client.reset_message_cache(req)
        })
    }

    fn list_folder_sync_states(
        &self,
        req: &ListFolderSyncStatesRequest,
    ) -> Result<ListFolderSyncStatesResponseDto, String> {
        self.execute(|client| client.list_folder_sync_states(req))
    }

    fn list_messages(
        &self,
        req: &ListMessagesRequest,
    ) -> Result<MessageListResponseDto, String> {
        self.execute(|client| client.list_messages(req))
    }

    fn search_messages(
        &self,
        req: &SearchMessagesRequest,
    ) -> Result<Vec<MessageSearchHitDto>, String> {
        self.execute(|client| client.search_messages(req))
    }

    fn get_message_detail(
        &self,
        message_id: &str,
    ) -> Result<MessageDetailDto, String> {
        self.execute(|client| client.get_message_detail(message_id))
    }

    fn mark_message_read(
        &self,
        message_id: &str,
        is_read: bool,
    ) -> Result<MarkMessageReadResponseDto, String> {
        self.execute(|client| client.mark_message_read(message_id, is_read))
    }

    fn render_message_html(
        &self,
        message_id: &str,
        allow_remote_images: bool,
    ) -> Result<RenderedMessageHtmlDto, String> {
        self.execute(|client| {
            client.render_message_html(message_id, allow_remote_images, false)
        })
    }

    fn render_message_html_masked(
        &self,
        message_id: &str,
        allow_remote_images: bool,
        mask_otp: bool,
    ) -> Result<RenderedMessageHtmlDto, String> {
        self.execute(|client| {
            client.render_message_html(
                message_id,
                allow_remote_images,
                mask_otp,
            )
        })
    }

    fn get_thread_messages(
        &self,
        req: &tuulik_core::GetThreadMessagesRequest,
    ) -> Result<tuulik_core::ThreadMessagesResponseDto, String> {
        self.execute(|client| client.get_thread_messages(req))
    }

    fn translate_message(
        &self,
        req: &tuulik_core::TranslateMessageRequest,
    ) -> Result<tuulik_core::MessageTranslationDto, String> {
        self.execute(|client| client.translate_message(req))
    }

    fn get_message_translation(
        &self,
        req: &tuulik_core::GetMessageTranslationRequest,
    ) -> Result<Option<tuulik_core::MessageTranslationDto>, String> {
        self.execute(|client| client.get_message_translation(req))
    }

    fn get_message_translated_html(
        &self,
        message_id: &str,
        target_lang: &str,
        mask_otp: bool,
    ) -> Result<Option<String>, String> {
        self.execute(|client| {
            client.get_message_translated_html(
                message_id,
                target_lang,
                mask_otp,
            )
        })
    }

    fn list_assistant_threads(
        &self,
        req: &tuulik_core::ListAssistantThreadsRequest,
    ) -> Result<Vec<tuulik_core::AssistantThreadSummaryDto>, String> {
        self.execute(|client| client.list_assistant_threads(req))
    }

    fn get_assistant_thread(
        &self,
        thread_id: &str,
    ) -> Result<tuulik_core::AssistantThreadDetailDto, String> {
        self.execute(|client| client.get_assistant_thread(thread_id))
    }

    fn create_assistant_thread(
        &self,
        req: &tuulik_core::CreateAssistantThreadRequest,
    ) -> Result<tuulik_core::AssistantThreadSummaryDto, String> {
        self.execute(|client| client.create_assistant_thread(req))
    }

    fn delete_assistant_thread(
        &self,
        thread_id: &str,
    ) -> Result<tuulik_core::DeleteAssistantThreadResponseDto, String> {
        self.execute(|client| client.delete_assistant_thread(thread_id))
    }

    fn revert_assistant_message(
        &self,
        req: &tuulik_core::RevertAssistantMessageRequest,
    ) -> Result<tuulik_core::RevertAssistantMessageResponseDto, String> {
        self.execute(|client| client.revert_assistant_message(req))
    }

    fn send_assistant_message(
        &self,
        req: &tuulik_core::SendAssistantMessageRequest,
    ) -> Result<tuulik_core::SendAssistantMessageResponseDto, String> {
        self.execute(|client| client.send_assistant_message(req))
    }

    fn cancel_assistant_run(
        &self,
        run_id: &str,
    ) -> Result<tuulik_core::CancelAssistantRunResponseDto, String> {
        self.execute(|client| client.cancel_assistant_run(run_id))
    }

    fn execute_assistant_a2ui_action(
        &self,
        req: &tuulik_core::ExecuteAssistantA2uiActionRequest,
    ) -> Result<tuulik_core::ExecuteAssistantA2uiActionResponseDto, String>
    {
        self.execute(|client| client.execute_assistant_a2ui_action(req))
    }

    fn record_assistant_repair_lesson(
        &self,
        req: &tuulik_core::RecordAssistantRepairLessonRequest,
    ) -> Result<tuulik_core::RecordAssistantRepairLessonResponseDto, String>
    {
        self.execute(|client| client.record_assistant_repair_lesson(req))
    }

    fn get_privacy_settings(
        &self,
    ) -> Result<tuulik_core::PrivacySettingsDto, String> {
        self.execute(IpcClient::get_privacy_settings)
    }

    fn save_privacy_settings(
        &self,
        settings: &tuulik_core::PrivacySettingsDto,
    ) -> Result<tuulik_core::PrivacySettingsDto, String> {
        self.execute(|client| client.save_privacy_settings(settings))
    }

    fn get_message_otp_display(
        &self,
        message_id: &str,
    ) -> Result<tuulik_core::MessageOtpDisplayDto, String> {
        self.execute(|client| client.get_message_otp_display(message_id))
    }

    fn get_autostart_status(&self) -> Result<AutostartStatusDto, String> {
        self.execute(IpcClient::get_autostart_status)
    }

    fn set_autostart_enabled(
        &self,
        enabled: bool,
    ) -> Result<AutostartStatusDto, String> {
        self.execute(|client| client.set_autostart_enabled(enabled))
    }

    fn get_tray_summary(&self) -> Result<TraySyncSummaryDto, String> {
        self.execute(IpcClient::get_tray_summary)
    }

    fn get_ai_config(&self) -> Result<AiEngineConfigDto, String> {
        self.execute(IpcClient::get_ai_config)
    }

    fn save_ai_config(
        &self,
        config: &AiEngineConfigDto,
    ) -> Result<AiEngineConfigDto, String> {
        self.execute(|client| client.save_ai_config(config))
    }

    fn probe_ai_slot(
        &self,
        req: &ProbeAiSlotRequest,
    ) -> Result<ProbeAiSlotResponseDto, String> {
        // Isolate AI network/CLI probe onto a dedicated short-lived IPC
        // connection so slow endpoints never block concurrent UI reads.
        let mut client = self
            .launcher
            .connect_or_launch()
            .map_err(|err| err.to_string())?;
        client
            .set_io_timeout(Some(Duration::from_secs(25)))
            .map_err(|err| err.to_string())?;
        client.probe_ai_slot(req).map_err(|err| err.to_string())
    }

    fn list_rules(&self) -> Result<RulesListResponseDto, String> {
        self.execute(IpcClient::list_rules)
    }

    fn triage_all_messages(
        &self,
        req: &TriageAllMessagesRequest,
    ) -> Result<TriageAllMessagesResponseDto, String> {
        self.execute(|client| client.triage_all_messages(req))
    }

    fn get_batch_triage_status(&self) -> Result<BatchTriageStatusDto, String> {
        self.execute(IpcClient::get_batch_triage_status)
    }

    fn cancel_batch_triage(
        &self,
    ) -> Result<CancelBatchTriageResponseDto, String> {
        self.execute(IpcClient::cancel_batch_triage)
    }

    fn get_laya_runtime_status(&self) -> Result<LayaRuntimeStatusDto, String> {
        self.execute(IpcClient::get_laya_runtime_status)
    }

    fn download_laya_model(
        &self,
        req: &DownloadLayaModelRequest,
    ) -> Result<DownloadLayaModelResponseDto, String> {
        self.execute(|client| client.download_laya_model(req))
    }

    fn cancel_laya_download(
        &self,
    ) -> Result<CancelLayaDownloadResponseDto, String> {
        self.execute(IpcClient::cancel_laya_download)
    }

    fn delete_laya_model(&self) -> Result<DeleteLayaModelResponseDto, String> {
        self.execute(IpcClient::delete_laya_model)
    }

    fn get_local_llm_runtime_status(
        &self,
    ) -> Result<LocalLlmRuntimeStatusDto, String> {
        self.execute(IpcClient::get_local_llm_runtime_status)
    }

    fn download_local_llm(
        &self,
        req: &DownloadLocalLlmRequest,
    ) -> Result<DownloadLocalLlmResponseDto, String> {
        self.execute(|client| client.download_local_llm(req))
    }

    fn cancel_local_llm_download(
        &self,
    ) -> Result<CancelLocalLlmDownloadResponseDto, String> {
        self.execute(IpcClient::cancel_local_llm_download)
    }

    fn delete_local_llm(
        &self,
        req: &DeleteLocalLlmRequest,
    ) -> Result<DeleteLocalLlmResponseDto, String> {
        self.execute(|client| client.delete_local_llm(req))
    }

    fn mark_message_triage(
        &self,
        req: &MarkMessageTriageRequest,
    ) -> Result<MarkMessageTriageResponseDto, String> {
        self.execute(|client| client.mark_message_triage(req))
    }

    fn delete_rule(
        &self,
        rule_id: &str,
    ) -> Result<DeleteRuleResponseDto, String> {
        self.execute(|client| client.delete_rule(rule_id))
    }

    fn get_notification_policy(&self) -> Result<NotificationPolicyDto, String> {
        self.execute(IpcClient::get_notification_policy)
    }

    fn save_notification_policy(
        &self,
        policy: &NotificationPolicyDto,
    ) -> Result<NotificationPolicyDto, String> {
        self.execute(|client| client.save_notification_policy(policy))
    }

    fn record_message_behavior(
        &self,
        req: &RecordMessageBehaviorRequest,
    ) -> Result<RecordMessageBehaviorResponseDto, String> {
        self.execute(|client| client.record_message_behavior(req))
    }

    fn get_analysis_stats(
        &self,
        window_days: Option<u32>,
    ) -> Result<AnalysisStatsDto, String> {
        self.execute(|client| client.get_analysis_stats(window_days))
    }

    fn list_distillation_runs(
        &self,
        limit: Option<u32>,
    ) -> Result<ListDistillationRunsResponseDto, String> {
        self.execute(|client| client.list_distillation_runs(limit))
    }

    fn run_distillation(
        &self,
        req: &RunDistillationRequest,
    ) -> Result<DistillationRunSummaryDto, String> {
        self.execute_isolated(DEFAULT_ISOLATED_OP_IPC_TIMEOUT, |client| {
            client.run_distillation(req)
        })
    }

    fn rollback_distillation_run(
        &self,
        run_id: &str,
    ) -> Result<RollbackDistillationRunResponseDto, String> {
        self.execute(|client| client.rollback_distillation_run(run_id))
    }

    fn update_user_profile_prompt(
        &self,
        req: &UpdateUserProfilePromptRequest,
    ) -> Result<UpdateUserProfilePromptResponseDto, String> {
        self.execute(|client| client.update_user_profile_prompt(req))
    }

    fn plan_cleanup(
        &self,
        req: &PlanCleanupRequest,
    ) -> Result<CleanupPlanDto, String> {
        self.execute(|client| client.plan_cleanup(req))
    }

    fn execute_cleanup(
        &self,
        req: &ExecuteCleanupRequest,
    ) -> Result<ExecuteCleanupResponseDto, String> {
        self.execute(|client| client.execute_cleanup(req))
    }

    fn resolve_approval_batch(
        &self,
        req: &ResolveApprovalBatchRequest,
    ) -> Result<ResolveApprovalBatchResponseDto, String> {
        self.execute_isolated(DEFAULT_APPROVAL_IPC_TIMEOUT, |client| {
            client.resolve_approval_batch(req)
        })
    }

    fn unsubscribe_sender(
        &self,
        message_id: &str,
    ) -> Result<UnsubscribeSenderResponseDto, String> {
        self.execute_isolated(DEFAULT_ISOLATED_OP_IPC_TIMEOUT, |client| {
            client.unsubscribe_sender(message_id)
        })
    }

    fn get_folder_counts(
        &self,
        account_id: Option<&str>,
    ) -> Result<FolderCountsDto, String> {
        self.execute(|client| client.get_folder_counts(account_id))
    }

    fn set_message_starred(
        &self,
        req: &SetMessageStarredRequest,
    ) -> Result<SetMessageStarredResponseDto, String> {
        self.execute(|client| {
            client.set_message_starred(&req.message_ids, req.is_starred)
        })
    }

    fn restore_messages(
        &self,
        req: &RestoreMessagesRequest,
    ) -> Result<MessageFolderActionResponseDto, String> {
        self.execute(|client| {
            client.restore_messages(
                &req.message_ids,
                req.target_folder.as_deref(),
            )
        })
    }

    fn report_spam(
        &self,
        req: &ReportSpamRequest,
    ) -> Result<MessageFolderActionResponseDto, String> {
        self.execute(|client| client.report_spam(&req.message_ids))
    }

    fn mark_not_spam(
        &self,
        req: &MarkNotSpamRequest,
    ) -> Result<MessageFolderActionResponseDto, String> {
        self.execute(|client| client.mark_not_spam(&req.message_ids))
    }

    fn test_account_connection(
        &self,
        req: &TestAccountConnectionRequest,
    ) -> Result<TestAccountConnectionResponseDto, String> {
        self.execute_isolated(DEFAULT_CONNECTION_PROBE_IPC_TIMEOUT, |client| {
            client.test_account_connection(req)
        })
    }

    fn start_oauth_login(
        &self,
        req: &StartOAuthLoginRequest,
    ) -> Result<StartOAuthLoginResponseDto, String> {
        self.execute_isolated(DEFAULT_OAUTH_IPC_TIMEOUT, |client| {
            client.start_oauth_login(req)
        })
    }

    fn cancel_oauth_login(
        &self,
        session_id: &str,
    ) -> Result<CancelOAuthLoginResponseDto, String> {
        self.execute(|client| client.cancel_oauth_login(session_id))
    }

    fn reauthorize_account(
        &self,
        req: &ReauthorizeAccountRequest,
    ) -> Result<AccountSummaryDto, String> {
        self.execute(|client| client.reauthorize_account(req))
    }

    fn update_account(
        &self,
        req: &UpdateAccountRequest,
    ) -> Result<AccountSummaryDto, String> {
        self.execute(|client| client.update_account(req))
    }

    fn delete_account(
        &self,
        account_id: &str,
    ) -> Result<DeleteAccountResponseDto, String> {
        self.execute(|client| client.delete_account(account_id))
    }

    fn send_quick_reply(
        &self,
        req: &SendQuickReplyRequest,
    ) -> Result<SendQuickReplyResponseDto, String> {
        self.execute_isolated(DEFAULT_QUICK_REPLY_IPC_TIMEOUT, |client| {
            client.send_quick_reply(req)
        })
    }

    fn list_compose_drafts(&self) -> Result<Vec<ComposeDraftDto>, String> {
        self.execute(IpcClient::list_compose_drafts)
    }

    fn save_compose_draft(
        &self,
        req: &SaveComposeDraftRequest,
    ) -> Result<ComposeDraftDto, String> {
        self.execute(|client| client.save_compose_draft(req))
    }

    fn delete_compose_draft(
        &self,
        req: &DeleteComposeDraftRequest,
    ) -> Result<DeleteComposeDraftResponseDto, String> {
        self.execute(|client| client.delete_compose_draft(req))
    }

    fn send_mail(
        &self,
        req: &SendMailRequest,
    ) -> Result<SendMailResponseDto, String> {
        self.execute_isolated(DEFAULT_QUICK_REPLY_IPC_TIMEOUT, |client| {
            client.send_mail(req)
        })
    }

    fn download_message_attachment(
        &self,
        req: &DownloadAttachmentRequest,
    ) -> Result<DownloadAttachmentResponseDto, String> {
        self.execute_isolated(DEFAULT_QUICK_REPLY_IPC_TIMEOUT, |client| {
            client.download_message_attachment(req)
        })
    }

    fn list_digest_batch_messages(
        &self,
        batch_id: &str,
    ) -> Result<ListDigestBatchResponseDto, String> {
        self.execute(|client| client.list_digest_batch_messages(batch_id))
    }

    fn get_outbound_reply(
        &self,
        reply_id: &str,
    ) -> Result<Option<FailedReplyDraftDto>, String> {
        self.execute(|client| client.get_outbound_reply(reply_id))
    }

    fn list_audit_logs(
        &self,
        req: &ListAuditLogsRequest,
    ) -> Result<ListAuditLogsResponseDto, String> {
        self.execute(|client| client.list_audit_logs(req))
    }

    fn undo_audit_action(
        &self,
        undo_token: &str,
    ) -> Result<UndoAuditActionResponseDto, String> {
        self.execute(|client| client.undo_audit_action(undo_token))
    }

    fn get_approval_policy(&self) -> Result<ApprovalPolicyDto, String> {
        self.execute(IpcClient::get_approval_policy)
    }

    fn save_approval_policy(
        &self,
        req: &SaveApprovalPolicyRequest,
    ) -> Result<ApprovalPolicyDto, String> {
        self.execute(|client| client.save_approval_policy(req))
    }

    fn get_update_settings(&self) -> Result<UpdateSettingsDto, String> {
        self.execute(IpcClient::get_update_settings)
    }

    fn save_update_settings(
        &self,
        req: &SaveUpdateSettingsRequest,
    ) -> Result<UpdateSettingsDto, String> {
        self.execute(|client| client.save_update_settings(req))
    }

    fn get_acp_config(&self) -> Result<AcpConfigDto, String> {
        self.execute(IpcClient::get_acp_config)
    }

    fn save_acp_config(
        &self,
        config: &AcpConfigDto,
    ) -> Result<AcpConfigDto, String> {
        self.execute(|client| client.save_acp_config(config))
    }

    fn probe_acp_connection(
        &self,
        config: Option<&AcpConfigDto>,
    ) -> Result<ProbeAcpConnectionResponseDto, String> {
        self.execute_isolated(DEFAULT_QUICK_REPLY_IPC_TIMEOUT, |client| {
            client.probe_acp_connection(config)
        })
    }

    fn list_ai_models(
        &self,
        req: &ListAiModelsRequest,
    ) -> Result<ListAiModelsResponseDto, String> {
        self.execute_isolated(DEFAULT_QUICK_REPLY_IPC_TIMEOUT, |client| {
            client.list_ai_models(req)
        })
    }

    fn authenticate_acp_agent(
        &self,
        req: &AuthenticateAcpRequest,
    ) -> Result<AuthenticateAcpResponseDto, String> {
        self.execute_isolated(DEFAULT_OAUTH_IPC_TIMEOUT, |client| {
            client.authenticate_acp_agent(req)
        })
    }

    fn launch_ai_cli_login(
        &self,
        req: &LaunchAiCliLoginRequest,
    ) -> Result<LaunchAiCliLoginResponseDto, String> {
        self.execute_isolated(DEFAULT_OAUTH_IPC_TIMEOUT, |client| {
            client.launch_ai_cli_login(req)
        })
    }

    fn detect_local_ai_tools(
        &self,
    ) -> Result<DetectLocalAiToolsResponseDto, String> {
        self.execute(tuulik_daemon::IpcClient::detect_local_ai_tools)
    }

    fn list_acp_models(
        &self,
        req: &ListAcpModelsRequest,
    ) -> Result<ListAiModelsResponseDto, String> {
        self.execute_isolated(DEFAULT_QUICK_REPLY_IPC_TIMEOUT, |client| {
            client.list_acp_models(req)
        })
    }

    fn send_acp_test_event(
        &self,
        req: &TestAcpEventRequest,
    ) -> Result<TestAcpEventResponseDto, String> {
        self.execute_isolated(DEFAULT_QUICK_REPLY_IPC_TIMEOUT, |client| {
            client.send_acp_test_event(req)
        })
    }

    fn shutdown_daemon(&self) -> Result<(), String> {
        let cached = self
            .client
            .lock()
            .map_err(|_| "internal IPC client lock poisoned".to_owned())?
            .take();

        if !self.owns_daemon {
            drop(cached);
            return Ok(());
        }

        if let Some(mut client) = cached {
            match client.shutdown_with_timeout(DEFAULT_SHUTDOWN_IO_TIMEOUT) {
                Ok(()) => return Ok(()),
                Err(err) if is_reconnectable(&err) => {}
                Err(err) => return Err(err.to_string()),
            }
        }

        let cfg = self.launcher.config();
        match IpcClient::connect_from_data_dir_timeout(
            &cfg.endpoint,
            &cfg.data_dir,
            "tauri-app-shutdown",
            Some(DEFAULT_SHUTDOWN_IO_TIMEOUT),
        ) {
            Ok(mut client) => client
                .shutdown_with_timeout(DEFAULT_SHUTDOWN_IO_TIMEOUT)
                .map_err(|err| err.to_string()),
            Err(_) => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_approval_batch_timeout_strictly_exceeds_os_auth_timeout() {
        assert!(DEFAULT_APPROVAL_IPC_TIMEOUT > DEFAULT_OS_AUTH_TIMEOUT);
        assert!(DEFAULT_APPROVAL_IPC_TIMEOUT >= Duration::from_secs(150));
    }
}
