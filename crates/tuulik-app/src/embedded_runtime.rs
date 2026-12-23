//! In-process embedded daemon runtime (`EmbeddedDaemonBridge`, ADR-004).
//!
//! Launches `tuulik_daemon::DaemonServer` inside background threads hosted by
//! `tuulik-app`, routes all Tauri commands directly through `Arc<IpcDispatcher>`
//! without external socket serialization, and continues serving the Local IPC
//! socket (with protocol v2 handshake) for CLI/MCP clients.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use thiserror::Error;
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
    ListDigestBatchRequest, ListDigestBatchResponseDto,
    ListDistillationRunsResponseDto, ListFolderSyncStatesRequest,
    ListFolderSyncStatesResponseDto, ListMessagesRequest,
    LocalLlmRuntimeStatusDto, MarkMessageReadResponseDto,
    MarkMessageTriageRequest, MarkMessageTriageResponseDto, MarkNotSpamRequest,
    MessageDetailDto, MessageFolderActionResponseDto, MessageListResponseDto,
    MessageSearchHitDto, NotificationPolicyDto, NotificationSink,
    PlanCleanupRequest, ProbeAcpConnectionResponseDto, ProbeAiSlotRequest,
    ProbeAiSlotResponseDto, ProviderDetectionDto, ReauthorizeAccountRequest,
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
    TriggerSyncResponseDto, TuulikService, UndoAuditActionResponseDto,
    UnsubscribeSenderResponseDto, UpdateAccountRequest, UpdateCategoryRequest,
    UpdateSettingsDto, UpdateUserProfilePromptRequest,
    UpdateUserProfilePromptResponseDto,
};
use tuulik_daemon::{
    DaemonConfig, DaemonEventBus, DaemonServer, DaemonServerHandle,
    GuiEventSubscription, IpcDispatcher, IpcEndpoint, IpcError,
};
use zeroize::Zeroizing;

use crate::daemon_launcher::DaemonLaunchConfig;
use crate::ipc_client::DaemonBridge;

/// Startup failure when booting the in-process embedded daemon runtime.
#[derive(Debug, Error)]
pub enum EmbeddedDaemonError {
    #[error(
        "another tuulik-daemon or Tuulik instance already holds lock `{}`{}; stop the running instance before starting desktop runtime (refusing to connect to a potentially mismatched external daemon)",
        lock_path.display(),
        holder_pid.map_or_else(String::new, |pid| format!(" (pid: {pid})"))
    )]
    AlreadyRunning {
        lock_path: PathBuf,
        holder_pid: Option<u32>,
    },

    #[error("failed to start embedded Tuulik daemon runtime: {0}")]
    StartupFailed(String),
}

/// In-process runtime bridge hosting [`DaemonServer`] directly inside
/// `tuulik-app` (ADR-004).
pub struct EmbeddedDaemonBridge {
    data_dir: PathBuf,
    endpoint: IpcEndpoint,
    dispatcher: Arc<IpcDispatcher>,
    event_bus: Option<DaemonEventBus>,
    handle: Mutex<Option<DaemonServerHandle>>,
}

impl fmt::Debug for EmbeddedDaemonBridge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EmbeddedDaemonBridge")
            .field("data_dir", &self.data_dir)
            .field("endpoint", &self.endpoint)
            .finish_non_exhaustive()
    }
}

impl Drop for EmbeddedDaemonBridge {
    fn drop(&mut self) {
        let _ = self.shutdown_daemon();
    }
}

impl EmbeddedDaemonBridge {
    /// Boot the in-process daemon runtime using the host's canonical `data_dir`
    /// (honoring `TUULIK_DATA_DIR` when non-empty).
    pub fn start_default() -> Result<Self, EmbeddedDaemonError> {
        let launch_cfg =
            DaemonLaunchConfig::default_for_host().map_err(|err| {
                EmbeddedDaemonError::StartupFailed(err.to_string())
            })?;
        Self::start(DaemonConfig::for_data_dir(launch_cfg.data_dir))
    }

    /// Boot the in-process daemon runtime using the host's canonical `data_dir`
    /// with a pre-constructed [`NotificationSink`] (breaking the startup
    /// dependency cycle between [`GuiNotificationSink`] and `AppHandle`).
    pub fn start_default_with_notification_sink(
        notification_sink: Arc<dyn NotificationSink>,
    ) -> Result<Self, EmbeddedDaemonError> {
        let launch_cfg =
            DaemonLaunchConfig::default_for_host().map_err(|err| {
                EmbeddedDaemonError::StartupFailed(err.to_string())
            })?;
        Self::start(
            DaemonConfig::for_data_dir(launch_cfg.data_dir)
                .with_notification_sink(notification_sink),
        )
    }

    /// Boot the in-process daemon runtime with an explicit [`DaemonConfig`].
    pub fn start(config: DaemonConfig) -> Result<Self, EmbeddedDaemonError> {
        let server = match DaemonServer::start(config) {
            Ok(server) => server,
            Err(IpcError::AlreadyRunning {
                lock_path,
                holder_pid,
            }) => {
                return Err(EmbeddedDaemonError::AlreadyRunning {
                    lock_path,
                    holder_pid,
                });
            }
            Err(err) => {
                return Err(EmbeddedDaemonError::StartupFailed(
                    err.to_string(),
                ));
            }
        };

        let data_dir = server.data_dir().to_path_buf();
        let endpoint = server.endpoint().clone();
        let dispatcher = server.dispatcher().clone();
        let event_bus = server.event_bus().cloned();

        Ok(Self {
            data_dir,
            endpoint,
            dispatcher,
            event_bus,
            handle: Mutex::new(Some(server)),
        })
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub const fn endpoint(&self) -> &IpcEndpoint {
        &self.endpoint
    }

    pub const fn dispatcher(&self) -> &Arc<IpcDispatcher> {
        &self.dispatcher
    }

    pub fn service(&self) -> &Arc<TuulikService> {
        self.dispatcher.service()
    }
}

impl DaemonBridge for EmbeddedDaemonBridge {
    fn get_daemon_status(&self) -> Result<DaemonStatusDto, String> {
        self.dispatcher
            .get_daemon_status()
            .map_err(|err| err.to_string())
    }

    fn list_accounts(&self) -> Result<Vec<AccountSummaryDto>, String> {
        self.dispatcher
            .list_accounts()
            .map_err(|err| err.to_string())
    }

    fn list_categories(&self) -> Result<Vec<CategorySummaryDto>, String> {
        self.dispatcher
            .list_categories()
            .map_err(|err| err.to_string())
    }

    fn create_category(
        &self,
        req: &CreateCategoryRequest,
    ) -> Result<CategorySummaryDto, String> {
        self.dispatcher
            .create_category(req)
            .map_err(|err| err.to_string())
    }

    fn update_category(
        &self,
        req: &UpdateCategoryRequest,
    ) -> Result<CategorySummaryDto, String> {
        self.dispatcher
            .update_category(req)
            .map_err(|err| err.to_string())
    }

    fn delete_category(
        &self,
        req: &DeleteCategoryRequest,
    ) -> Result<DeleteCategoryResponseDto, String> {
        self.dispatcher
            .delete_category(req)
            .map_err(|err| err.to_string())
    }

    fn list_pending_approvals(
        &self,
    ) -> Result<Vec<ApprovalProposalSummaryDto>, String> {
        self.dispatcher
            .list_pending_approvals()
            .map_err(|err| err.to_string())
    }

    fn get_ai_routing_status(&self) -> Result<AiRoutingStatusDto, String> {
        self.dispatcher
            .get_ai_routing_status()
            .map_err(|err| err.to_string())
    }

    fn list_credentials(&self) -> Result<Vec<CredentialSummaryDto>, String> {
        self.dispatcher
            .list_credentials()
            .map_err(|err| err.to_string())
    }

    fn save_credential(
        &self,
        req: &SaveCredentialRequest,
    ) -> Result<CredentialSummaryDto, String> {
        self.dispatcher
            .save_credential(req)
            .map_err(|err| err.to_string())
    }

    fn delete_credential(
        &self,
        id: &str,
    ) -> Result<DeleteCredentialResponse, String> {
        self.dispatcher
            .delete_credential(id)
            .map_err(|err| err.to_string())
    }

    fn detect_mail_provider(
        &self,
        email: &str,
        provider_id: Option<&str>,
    ) -> Result<ProviderDetectionDto, String> {
        self.dispatcher
            .detect_mail_provider(email, provider_id)
            .map_err(|err| err.to_string())
    }

    fn create_account(
        &self,
        req: &CreateAccountRequest,
    ) -> Result<AccountSummaryDto, String> {
        self.dispatcher
            .create_account(req)
            .map_err(|err| err.to_string())
    }

    fn trigger_account_sync(
        &self,
        account_id: Option<&str>,
    ) -> Result<TriggerSyncResponseDto, String> {
        self.dispatcher
            .trigger_account_sync(account_id)
            .map_err(|err| err.to_string())
    }

    fn trigger_account_sync_request(
        &self,
        req: &TriggerAccountSyncRequest,
    ) -> Result<TriggerSyncResponseDto, String> {
        self.dispatcher
            .trigger_account_sync_request(req)
            .map_err(|err| err.to_string())
    }

    fn reset_message_cache(
        &self,
        req: &ResetMessageCacheRequest,
    ) -> Result<ResetMessageCacheResponseDto, String> {
        self.dispatcher
            .reset_message_cache(req)
            .map_err(|err| err.to_string())
    }

    fn list_folder_sync_states(
        &self,
        req: &ListFolderSyncStatesRequest,
    ) -> Result<ListFolderSyncStatesResponseDto, String> {
        self.dispatcher
            .list_folder_sync_states(req)
            .map_err(|err| err.to_string())
    }

    fn list_messages(
        &self,
        req: &ListMessagesRequest,
    ) -> Result<MessageListResponseDto, String> {
        self.dispatcher
            .list_messages(req)
            .map_err(|err| err.to_string())
    }

    fn search_messages(
        &self,
        req: &SearchMessagesRequest,
    ) -> Result<Vec<MessageSearchHitDto>, String> {
        self.dispatcher
            .search_messages(req)
            .map_err(|err| err.to_string())
    }

    fn get_message_detail(
        &self,
        message_id: &str,
    ) -> Result<MessageDetailDto, String> {
        self.dispatcher
            .get_message_detail(message_id)
            .map_err(|err| err.to_string())
    }

    fn mark_message_read(
        &self,
        message_id: &str,
        is_read: bool,
    ) -> Result<MarkMessageReadResponseDto, String> {
        self.dispatcher
            .mark_message_read(message_id, is_read)
            .map_err(|err| err.to_string())
    }

    fn render_message_html(
        &self,
        message_id: &str,
        allow_remote_images: bool,
    ) -> Result<RenderedMessageHtmlDto, String> {
        self.dispatcher
            .render_message_html(message_id, allow_remote_images, false)
            .map_err(|err| err.to_string())
    }

    fn render_message_html_masked(
        &self,
        message_id: &str,
        allow_remote_images: bool,
        mask_otp: bool,
    ) -> Result<RenderedMessageHtmlDto, String> {
        self.dispatcher
            .render_message_html(message_id, allow_remote_images, mask_otp)
            .map_err(|err| err.to_string())
    }

    fn get_thread_messages(
        &self,
        req: &tuulik_core::GetThreadMessagesRequest,
    ) -> Result<tuulik_core::ThreadMessagesResponseDto, String> {
        self.dispatcher
            .get_thread_messages(req)
            .map_err(|err| err.to_string())
    }

    fn translate_message(
        &self,
        req: &tuulik_core::TranslateMessageRequest,
    ) -> Result<tuulik_core::MessageTranslationDto, String> {
        self.dispatcher
            .translate_message(req)
            .map_err(|err| err.to_string())
    }

    fn get_message_translation(
        &self,
        req: &tuulik_core::GetMessageTranslationRequest,
    ) -> Result<Option<tuulik_core::MessageTranslationDto>, String> {
        self.dispatcher
            .get_message_translation(req)
            .map_err(|err| err.to_string())
    }

    fn get_message_translated_html(
        &self,
        message_id: &str,
        target_lang: &str,
        mask_otp: bool,
    ) -> Result<Option<String>, String> {
        self.dispatcher
            .get_message_translated_html(message_id, target_lang, mask_otp)
            .map_err(|err| err.to_string())
    }

    fn list_assistant_threads(
        &self,
        req: &tuulik_core::ListAssistantThreadsRequest,
    ) -> Result<Vec<tuulik_core::AssistantThreadSummaryDto>, String> {
        self.dispatcher
            .list_assistant_threads(req)
            .map_err(|err| err.to_string())
    }

    fn get_assistant_thread(
        &self,
        thread_id: &str,
    ) -> Result<tuulik_core::AssistantThreadDetailDto, String> {
        self.dispatcher
            .get_assistant_thread(thread_id)
            .map_err(|err| err.to_string())
    }

    fn create_assistant_thread(
        &self,
        req: &tuulik_core::CreateAssistantThreadRequest,
    ) -> Result<tuulik_core::AssistantThreadSummaryDto, String> {
        self.dispatcher
            .create_assistant_thread(req)
            .map_err(|err| err.to_string())
    }

    fn delete_assistant_thread(
        &self,
        thread_id: &str,
    ) -> Result<tuulik_core::DeleteAssistantThreadResponseDto, String> {
        self.dispatcher
            .delete_assistant_thread(thread_id)
            .map_err(|err| err.to_string())
    }

    fn revert_assistant_message(
        &self,
        req: &tuulik_core::RevertAssistantMessageRequest,
    ) -> Result<tuulik_core::RevertAssistantMessageResponseDto, String> {
        self.dispatcher
            .revert_assistant_message(req)
            .map_err(|err| err.to_string())
    }

    fn send_assistant_message(
        &self,
        req: &tuulik_core::SendAssistantMessageRequest,
    ) -> Result<tuulik_core::SendAssistantMessageResponseDto, String> {
        self.dispatcher
            .send_assistant_message(req)
            .map_err(|err| err.to_string())
    }

    fn cancel_assistant_run(
        &self,
        run_id: &str,
    ) -> Result<tuulik_core::CancelAssistantRunResponseDto, String> {
        self.dispatcher
            .cancel_assistant_run(run_id)
            .map_err(|err| err.to_string())
    }

    fn execute_assistant_a2ui_action(
        &self,
        req: &tuulik_core::ExecuteAssistantA2uiActionRequest,
    ) -> Result<tuulik_core::ExecuteAssistantA2uiActionResponseDto, String>
    {
        self.dispatcher
            .execute_assistant_a2ui_action(req)
            .map_err(|err| err.to_string())
    }

    fn record_assistant_repair_lesson(
        &self,
        req: &tuulik_core::RecordAssistantRepairLessonRequest,
    ) -> Result<tuulik_core::RecordAssistantRepairLessonResponseDto, String>
    {
        self.dispatcher
            .record_assistant_repair_lesson(req)
            .map_err(|err| err.to_string())
    }

    fn get_privacy_settings(
        &self,
    ) -> Result<tuulik_core::PrivacySettingsDto, String> {
        self.dispatcher
            .get_privacy_settings()
            .map_err(|err| err.to_string())
    }

    fn save_privacy_settings(
        &self,
        settings: &tuulik_core::PrivacySettingsDto,
    ) -> Result<tuulik_core::PrivacySettingsDto, String> {
        self.dispatcher
            .save_privacy_settings(settings)
            .map_err(|err| err.to_string())
    }

    fn get_message_otp_display(
        &self,
        message_id: &str,
    ) -> Result<tuulik_core::MessageOtpDisplayDto, String> {
        self.dispatcher
            .get_message_otp_display(message_id)
            .map_err(|err| err.to_string())
    }

    fn get_autostart_status(&self) -> Result<AutostartStatusDto, String> {
        self.dispatcher
            .get_autostart_status()
            .map_err(|err| err.to_string())
    }

    fn set_autostart_enabled(
        &self,
        enabled: bool,
    ) -> Result<AutostartStatusDto, String> {
        self.dispatcher
            .set_autostart_enabled(enabled)
            .map_err(|err| err.to_string())
    }

    fn get_tray_summary(&self) -> Result<TraySyncSummaryDto, String> {
        self.dispatcher
            .get_tray_summary()
            .map_err(|err| err.to_string())
    }

    fn get_ai_config(&self) -> Result<AiEngineConfigDto, String> {
        self.dispatcher
            .get_ai_config()
            .map_err(|err| err.to_string())
    }

    fn save_ai_config(
        &self,
        config: &AiEngineConfigDto,
    ) -> Result<AiEngineConfigDto, String> {
        self.dispatcher
            .save_ai_config(config)
            .map_err(|err| err.to_string())
    }

    fn probe_ai_slot(
        &self,
        req: &ProbeAiSlotRequest,
    ) -> Result<ProbeAiSlotResponseDto, String> {
        self.dispatcher
            .probe_ai_slot(req)
            .map_err(|err| err.to_string())
    }

    fn list_rules(&self) -> Result<RulesListResponseDto, String> {
        self.dispatcher.list_rules().map_err(|err| err.to_string())
    }

    fn mark_message_triage(
        &self,
        req: &MarkMessageTriageRequest,
    ) -> Result<MarkMessageTriageResponseDto, String> {
        self.dispatcher
            .mark_message_triage(req)
            .map_err(|err| err.to_string())
    }

    fn delete_rule(
        &self,
        rule_id: &str,
    ) -> Result<DeleteRuleResponseDto, String> {
        self.dispatcher
            .delete_rule(rule_id)
            .map_err(|err| err.to_string())
    }

    fn get_notification_policy(&self) -> Result<NotificationPolicyDto, String> {
        self.dispatcher
            .get_notification_policy()
            .map_err(|err| err.to_string())
    }

    fn triage_all_messages(
        &self,
        req: &TriageAllMessagesRequest,
    ) -> Result<TriageAllMessagesResponseDto, String> {
        self.dispatcher
            .triage_all_messages(req)
            .map_err(|err| err.to_string())
    }

    fn get_batch_triage_status(&self) -> Result<BatchTriageStatusDto, String> {
        Ok(self.dispatcher.get_batch_triage_status())
    }

    fn cancel_batch_triage(
        &self,
    ) -> Result<CancelBatchTriageResponseDto, String> {
        Ok(self.dispatcher.cancel_batch_triage())
    }

    fn get_laya_runtime_status(&self) -> Result<LayaRuntimeStatusDto, String> {
        Ok(self.dispatcher.get_laya_runtime_status())
    }

    fn download_laya_model(
        &self,
        req: &DownloadLayaModelRequest,
    ) -> Result<DownloadLayaModelResponseDto, String> {
        Ok(self.dispatcher.download_laya_model(req))
    }

    fn cancel_laya_download(
        &self,
    ) -> Result<CancelLayaDownloadResponseDto, String> {
        Ok(self.dispatcher.cancel_laya_download())
    }

    fn delete_laya_model(&self) -> Result<DeleteLayaModelResponseDto, String> {
        self.dispatcher
            .delete_laya_model()
            .map_err(|err| err.to_string())
    }

    fn get_local_llm_runtime_status(
        &self,
    ) -> Result<LocalLlmRuntimeStatusDto, String> {
        Ok(self.dispatcher.get_local_llm_runtime_status())
    }

    fn download_local_llm(
        &self,
        req: &DownloadLocalLlmRequest,
    ) -> Result<DownloadLocalLlmResponseDto, String> {
        Ok(self.dispatcher.download_local_llm(req))
    }

    fn cancel_local_llm_download(
        &self,
    ) -> Result<CancelLocalLlmDownloadResponseDto, String> {
        Ok(self.dispatcher.cancel_local_llm_download())
    }

    fn delete_local_llm(
        &self,
        req: &DeleteLocalLlmRequest,
    ) -> Result<DeleteLocalLlmResponseDto, String> {
        self.dispatcher
            .delete_local_llm(req)
            .map_err(|err| err.to_string())
    }

    fn save_notification_policy(
        &self,
        policy: &NotificationPolicyDto,
    ) -> Result<NotificationPolicyDto, String> {
        self.dispatcher
            .save_notification_policy(policy)
            .map_err(|err| err.to_string())
    }

    fn record_message_behavior(
        &self,
        req: &RecordMessageBehaviorRequest,
    ) -> Result<RecordMessageBehaviorResponseDto, String> {
        self.dispatcher
            .record_message_behavior(req)
            .map_err(|err| err.to_string())
    }

    fn get_analysis_stats(
        &self,
        window_days: Option<u32>,
    ) -> Result<AnalysisStatsDto, String> {
        self.dispatcher
            .get_analysis_stats(window_days)
            .map_err(|err| err.to_string())
    }

    fn list_distillation_runs(
        &self,
        limit: Option<u32>,
    ) -> Result<ListDistillationRunsResponseDto, String> {
        self.dispatcher
            .list_distillation_runs(limit)
            .map_err(|err| err.to_string())
    }

    fn run_distillation(
        &self,
        req: &RunDistillationRequest,
    ) -> Result<DistillationRunSummaryDto, String> {
        self.dispatcher
            .run_distillation_with_locale(req.tier, req.locale.as_deref())
            .map_err(|err| err.to_string())
    }

    fn rollback_distillation_run(
        &self,
        run_id: &str,
    ) -> Result<RollbackDistillationRunResponseDto, String> {
        self.dispatcher
            .rollback_distillation_run(run_id)
            .map_err(|err| err.to_string())
    }

    fn update_user_profile_prompt(
        &self,
        req: &UpdateUserProfilePromptRequest,
    ) -> Result<UpdateUserProfilePromptResponseDto, String> {
        self.dispatcher
            .update_user_profile_prompt(req)
            .map_err(|err| err.to_string())
    }

    fn plan_cleanup(
        &self,
        req: &PlanCleanupRequest,
    ) -> Result<CleanupPlanDto, String> {
        self.dispatcher
            .plan_cleanup(req)
            .map_err(|err| err.to_string())
    }

    fn execute_cleanup(
        &self,
        req: &ExecuteCleanupRequest,
    ) -> Result<ExecuteCleanupResponseDto, String> {
        self.dispatcher
            .execute_cleanup(req)
            .map_err(|err| err.to_string())
    }

    fn resolve_approval_batch(
        &self,
        req: &ResolveApprovalBatchRequest,
    ) -> Result<ResolveApprovalBatchResponseDto, String> {
        self.dispatcher
            .resolve_approval_batch(req)
            .map_err(|err| err.to_string())
    }

    fn unsubscribe_sender(
        &self,
        message_id: &str,
    ) -> Result<UnsubscribeSenderResponseDto, String> {
        self.dispatcher
            .unsubscribe_sender(message_id)
            .map_err(|err| err.to_string())
    }

    fn get_folder_counts(
        &self,
        account_id: Option<&str>,
    ) -> Result<FolderCountsDto, String> {
        self.dispatcher
            .get_folder_counts(account_id)
            .map_err(|err| err.to_string())
    }

    fn set_message_starred(
        &self,
        req: &SetMessageStarredRequest,
    ) -> Result<SetMessageStarredResponseDto, String> {
        self.dispatcher
            .set_message_starred(req)
            .map_err(|err| err.to_string())
    }

    fn restore_messages(
        &self,
        req: &RestoreMessagesRequest,
    ) -> Result<MessageFolderActionResponseDto, String> {
        self.dispatcher
            .restore_messages(req)
            .map_err(|err| err.to_string())
    }

    fn report_spam(
        &self,
        req: &ReportSpamRequest,
    ) -> Result<MessageFolderActionResponseDto, String> {
        self.dispatcher
            .report_spam(req)
            .map_err(|err| err.to_string())
    }

    fn mark_not_spam(
        &self,
        req: &MarkNotSpamRequest,
    ) -> Result<MessageFolderActionResponseDto, String> {
        self.dispatcher
            .mark_not_spam(req)
            .map_err(|err| err.to_string())
    }

    fn test_account_connection(
        &self,
        req: &TestAccountConnectionRequest,
    ) -> Result<TestAccountConnectionResponseDto, String> {
        Ok(self.dispatcher.test_account_connection(req))
    }

    fn start_oauth_login(
        &self,
        req: &StartOAuthLoginRequest,
    ) -> Result<StartOAuthLoginResponseDto, String> {
        Ok(self.dispatcher.start_oauth_login(req))
    }

    fn cancel_oauth_login(
        &self,
        session_id: &str,
    ) -> Result<CancelOAuthLoginResponseDto, String> {
        Ok(self.dispatcher.cancel_oauth_login(session_id))
    }

    fn reauthorize_account(
        &self,
        req: &ReauthorizeAccountRequest,
    ) -> Result<AccountSummaryDto, String> {
        self.dispatcher
            .reauthorize_account(req)
            .map_err(|err| err.to_string())
    }

    fn update_account(
        &self,
        req: &UpdateAccountRequest,
    ) -> Result<AccountSummaryDto, String> {
        self.dispatcher
            .update_account(req)
            .map_err(|err| err.to_string())
    }

    fn delete_account(
        &self,
        account_id: &str,
    ) -> Result<DeleteAccountResponseDto, String> {
        self.dispatcher
            .delete_account(account_id)
            .map_err(|err| err.to_string())
    }

    fn send_quick_reply(
        &self,
        req: &SendQuickReplyRequest,
    ) -> Result<SendQuickReplyResponseDto, String> {
        self.dispatcher
            .send_quick_reply(req)
            .map_err(|err| err.to_string())
    }

    fn list_compose_drafts(&self) -> Result<Vec<ComposeDraftDto>, String> {
        self.dispatcher
            .list_compose_drafts()
            .map_err(|err| err.to_string())
    }

    fn save_compose_draft(
        &self,
        req: &SaveComposeDraftRequest,
    ) -> Result<ComposeDraftDto, String> {
        self.dispatcher
            .save_compose_draft(req)
            .map_err(|err| err.to_string())
    }

    fn delete_compose_draft(
        &self,
        req: &DeleteComposeDraftRequest,
    ) -> Result<DeleteComposeDraftResponseDto, String> {
        self.dispatcher
            .delete_compose_draft(req)
            .map_err(|err| err.to_string())
    }

    fn send_mail(
        &self,
        req: &SendMailRequest,
    ) -> Result<SendMailResponseDto, String> {
        self.dispatcher
            .send_mail(req)
            .map_err(|err| err.to_string())
    }

    fn download_message_attachment(
        &self,
        req: &DownloadAttachmentRequest,
    ) -> Result<DownloadAttachmentResponseDto, String> {
        self.dispatcher
            .download_message_attachment(req)
            .map_err(|err| err.to_string())
    }

    fn list_digest_batch_messages(
        &self,
        batch_id: &str,
    ) -> Result<ListDigestBatchResponseDto, String> {
        self.dispatcher
            .list_digest_batch_messages(&ListDigestBatchRequest {
                batch_id: batch_id.to_owned(),
            })
            .map_err(|err| err.to_string())
    }

    fn get_outbound_reply(
        &self,
        reply_id: &str,
    ) -> Result<Option<FailedReplyDraftDto>, String> {
        self.dispatcher
            .get_outbound_reply(reply_id)
            .map_err(|err| err.to_string())
    }

    fn list_audit_logs(
        &self,
        req: &ListAuditLogsRequest,
    ) -> Result<ListAuditLogsResponseDto, String> {
        self.dispatcher
            .list_audit_logs(req)
            .map_err(|err| err.to_string())
    }

    fn undo_audit_action(
        &self,
        undo_token: &str,
    ) -> Result<UndoAuditActionResponseDto, String> {
        self.dispatcher
            .undo_audit_action(undo_token)
            .map_err(|err| err.to_string())
    }

    fn get_approval_policy(&self) -> Result<ApprovalPolicyDto, String> {
        self.dispatcher
            .get_approval_policy()
            .map_err(|err| err.to_string())
    }

    fn save_approval_policy(
        &self,
        req: &SaveApprovalPolicyRequest,
    ) -> Result<ApprovalPolicyDto, String> {
        self.dispatcher
            .save_approval_policy(req)
            .map_err(|err| err.to_string())
    }

    fn get_update_settings(&self) -> Result<UpdateSettingsDto, String> {
        self.dispatcher
            .get_update_settings()
            .map_err(|err| err.to_string())
    }

    fn save_update_settings(
        &self,
        req: &SaveUpdateSettingsRequest,
    ) -> Result<UpdateSettingsDto, String> {
        self.dispatcher
            .save_update_settings(req)
            .map_err(|err| err.to_string())
    }

    fn get_message_otp_secret(
        &self,
        message_id: &str,
    ) -> Result<Option<Zeroizing<String>>, String> {
        self.service()
            .get_message_otp_secret(message_id)
            .map_err(|err| err.to_string())
    }

    fn get_credential_secret_for_copy(
        &self,
        id: &str,
    ) -> Result<Option<crate::ipc_client::SecretCopyPayload>, String> {
        self.service()
            .get_credential_secret_for_copy(id)
            .map(|opt| {
                opt.map(|(sec, preview)| {
                    (Zeroizing::new(sec.expose().to_owned()), preview)
                })
            })
            .map_err(|err| err.to_string())
    }

    fn get_acp_config(&self) -> Result<AcpConfigDto, String> {
        self.dispatcher
            .get_acp_config()
            .map_err(|err| err.to_string())
    }

    fn save_acp_config(
        &self,
        config: &AcpConfigDto,
    ) -> Result<AcpConfigDto, String> {
        self.dispatcher
            .save_acp_config(config)
            .map_err(|err| err.to_string())
    }

    fn probe_acp_connection(
        &self,
        config: Option<&AcpConfigDto>,
    ) -> Result<ProbeAcpConnectionResponseDto, String> {
        self.dispatcher
            .probe_acp_connection(config)
            .map_err(|err| err.to_string())
    }

    fn list_ai_models(
        &self,
        req: &ListAiModelsRequest,
    ) -> Result<ListAiModelsResponseDto, String> {
        self.dispatcher
            .list_ai_models(req)
            .map_err(|err| err.to_string())
    }

    fn authenticate_acp_agent(
        &self,
        req: &AuthenticateAcpRequest,
    ) -> Result<AuthenticateAcpResponseDto, String> {
        self.dispatcher
            .authenticate_acp_agent(req)
            .map_err(|err| err.to_string())
    }

    fn launch_ai_cli_login(
        &self,
        req: &LaunchAiCliLoginRequest,
    ) -> Result<LaunchAiCliLoginResponseDto, String> {
        self.dispatcher
            .launch_ai_cli_login(req)
            .map_err(|err| err.to_string())
    }

    fn detect_local_ai_tools(
        &self,
    ) -> Result<DetectLocalAiToolsResponseDto, String> {
        self.dispatcher
            .detect_local_ai_tools()
            .map_err(|err| err.to_string())
    }

    fn list_acp_models(
        &self,
        req: &ListAcpModelsRequest,
    ) -> Result<ListAiModelsResponseDto, String> {
        self.dispatcher
            .list_acp_models(req)
            .map_err(|err| err.to_string())
    }

    fn send_acp_test_event(
        &self,
        req: &TestAcpEventRequest,
    ) -> Result<TestAcpEventResponseDto, String> {
        self.dispatcher
            .send_acp_test_event(req)
            .map_err(|err| err.to_string())
    }

    fn subscribe_events(&self) -> Option<GuiEventSubscription> {
        self.event_bus.as_ref().map(DaemonEventBus::subscribe_gui)
    }

    fn shutdown_daemon(&self) -> Result<(), String> {
        let server = self
            .handle
            .lock()
            .map_err(|_| "embedded daemon handle lock poisoned".to_owned())?
            .take();
        if let Some(server) = server {
            server.shutdown();
        }
        Ok(())
    }
}
