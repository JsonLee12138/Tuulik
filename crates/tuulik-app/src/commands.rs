//! Thin async Tauri v2 command handlers forwarding directly to `tuulik-daemon`
//! over Local IPC.
//!
//! Strictly follows ADR-001: zero business logic, SQL, credential encryption,
//! IMAP, or AI routing lives in `tuulik-app`. Every command offloads blocking
//! IPC I/O and cold-start backoff onto `tauri::async_runtime::spawn_blocking`
//! so the GUI main event loop is never blocked.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use tuulik_core::{
    AccountSummaryDto, AcpConfigDto, AiEngineConfigDto, AiRoutingStatusDto,
    AiSlotKind, AnalysisStatsDto, ApprovalDecisionDto, ApprovalPolicyDto,
    ApprovalProposalSummaryDto, ApprovalReviewTrigger, AuthMode,
    AuthenticateAcpRequest, AuthenticateAcpResponseDto, AutostartStatusDto,
    BatchTriageScope, BatchTriageStatusDto, CancelBatchTriageResponseDto,
    CancelLayaDownloadResponseDto, CancelLocalLlmDownloadResponseDto,
    CancelOAuthLoginResponseDto, CategorySummaryDto, CleanupAction,
    CleanupPlanDto, CleanupScope, CliPreset, ComposeAttachmentDto,
    ComposeDraftDto, CopyCredentialSecretResponseDto,
    CopyMessageOtpResponseDto, CreateAccountRequest, CreateCategoryRequest,
    CredentialKind, CredentialSummaryDto, DaemonStatusDto,
    DecisionSlotConfigDto, DeleteAccountResponseDto, DeleteCategoryRequest,
    DeleteCategoryResponseDto, DeleteComposeDraftRequest,
    DeleteComposeDraftResponseDto, DeleteCredentialResponse,
    DeleteLayaModelResponseDto, DeleteLocalLlmRequest,
    DeleteLocalLlmResponseDto, DeleteRuleResponseDto,
    DetectLocalAiToolsResponseDto, DigestDeliveryMode,
    DistillationRunSummaryDto, DistillationTier, DownloadAttachmentRequest,
    DownloadAttachmentResponseDto, DownloadLayaModelRequest,
    DownloadLayaModelResponseDto, DownloadLocalLlmRequest,
    DownloadLocalLlmResponseDto, ExecuteCleanupRequest,
    ExecuteCleanupResponseDto, FailedReplyDraftDto, FolderCountsDto,
    FolderRole, GenerativeSlotConfigDto, LayaMirrorSource, LayaModelVariant,
    LayaRuntimeStatusDto, ListAcpModelsRequest, ListAiModelsRequest,
    ListAiModelsResponseDto, ListAuditLogsRequest, ListAuditLogsResponseDto,
    ListDigestBatchResponseDto, ListDistillationRunsResponseDto,
    ListFolderSyncStatesRequest, ListFolderSyncStatesResponseDto,
    ListMessagesRequest, LocalLlmMirrorSource, LocalLlmRuntimeStatusDto,
    LocalLlmTier, MarkMessageReadResponseDto, MarkMessageTriageRequest,
    MarkMessageTriageResponseDto, MarkNotSpamRequest, MessageBehaviorAction,
    MessageDetailDto, MessageFolderActionResponseDto, MessageListResponseDto,
    MessageSearchHitDto, NotificationPolicyDto, PlanCleanupRequest,
    ProbeAcpConnectionResponseDto, ProbeAiSlotRequest, ProbeAiSlotResponseDto,
    ProviderDetectionDto, ReauthorizeAccountRequest,
    RecordMessageBehaviorRequest, RecordMessageBehaviorResponseDto,
    ReportSpamRequest, ResetMessageCacheRequest, ResetMessageCacheResponseDto,
    ResolveApprovalBatchRequest, ResolveApprovalBatchResponseDto,
    RestoreMessagesRequest, RollbackDistillationRunResponseDto,
    RulesListResponseDto, RunDistillationRequest, SaveApprovalPolicyRequest,
    SaveComposeDraftRequest, SaveCredentialRequest, SaveUpdateSettingsRequest,
    SearchMessagesRequest, SendMailRequest, SendMailResponseDto,
    SendQuickReplyRequest, SendQuickReplyResponseDto, SetMessageStarredRequest,
    SetMessageStarredResponseDto, StartOAuthLoginRequest,
    StartOAuthLoginResponseDto, TestAccountConnectionRequest,
    TestAccountConnectionResponseDto, TestAcpEventRequest,
    TestAcpEventResponseDto, TraySyncSummaryDto, TriageAllMessagesRequest,
    TriageAllMessagesResponseDto, TriageMarkScope, TriggerAccountSyncRequest,
    TriggerSyncResponseDto, UndoAuditActionResponseDto,
    UnsubscribeSenderResponseDto, UpdateAccountRequest, UpdateCategoryRequest,
    UpdateSettingsDto, UpdateUserProfilePromptRequest,
    UpdateUserProfilePromptResponseDto, Urgency,
};

use crate::cli_install::{
    CliInstallStatusDto, current_cli_status_dto, install_current_cli_dto,
    uninstall_current_cli_dto,
};
use crate::ipc_client::DaemonBridge;
use crate::lifecycle::WindowLifecycleController;
use crate::mcp_install::{
    McpIntegrationItemDto, McpIntegrationsListDto,
    install_mcp_integration as install_mcp_client,
    list_mcp_integrations as list_mcp_clients,
    uninstall_mcp_integration as uninstall_mcp_client,
};
use crate::notifications::{
    GuiNotificationSink, NotificationNavigationEvent,
    OsNotificationPermissionStatus,
};
use crate::updater::{
    AppUpdateApplyDto, AppUpdateCheckDto, AppUpdateManager,
    DownloadAppUpdateResultDto, EVENT_UPDATE_PROGRESS, PendingUpdateWakeDto,
    current_unix_secs, touch_last_checked_request,
};

/// Pending approval-review wake payload captured when Zero-WebView is
/// recreated or `--confirm-cleanup` launches cold so the UI opens
/// `ApprovalsSheet` immediately upon mount.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalReviewWakePayload {
    pub trigger: ApprovalReviewTrigger,
    pub proposal_ids: Vec<String>,
    pub pending_count: u32,
    pub urgent: bool,
}

/// Shared application state managed by Tauri.
#[derive(Clone, Debug)]
pub struct AppState {
    pub bridge: Arc<dyn DaemonBridge>,
    pub lifecycle: Arc<WindowLifecycleController>,
    pub notification_sink: Arc<GuiNotificationSink>,
    pub pending_approval_review: Arc<Mutex<Option<ApprovalReviewWakePayload>>>,
    pub updater: Arc<AppUpdateManager>,
}

impl AppState {
    pub fn new(bridge: Arc<dyn DaemonBridge>) -> Self {
        Self::with_lifecycle_and_notification_sink(
            bridge,
            Arc::new(WindowLifecycleController::default()),
            GuiNotificationSink::new(),
        )
    }

    pub fn with_lifecycle(
        bridge: Arc<dyn DaemonBridge>,
        lifecycle: Arc<WindowLifecycleController>,
    ) -> Self {
        Self::with_lifecycle_and_notification_sink(
            bridge,
            lifecycle,
            GuiNotificationSink::new(),
        )
    }

    pub fn with_notification_sink(
        bridge: Arc<dyn DaemonBridge>,
        notification_sink: Arc<GuiNotificationSink>,
    ) -> Self {
        Self::with_lifecycle_and_notification_sink(
            bridge,
            Arc::new(WindowLifecycleController::default()),
            notification_sink,
        )
    }

    pub fn with_lifecycle_and_notification_sink(
        bridge: Arc<dyn DaemonBridge>,
        lifecycle: Arc<WindowLifecycleController>,
        notification_sink: Arc<GuiNotificationSink>,
    ) -> Self {
        Self {
            bridge,
            lifecycle,
            notification_sink,
            pending_approval_review: Arc::new(Mutex::new(None)),
            updater: Arc::new(AppUpdateManager::new()),
        }
    }

    pub fn set_pending_approval_review(
        &self,
        payload: ApprovalReviewWakePayload,
    ) {
        if let Ok(mut guard) = self.pending_approval_review.lock() {
            *guard = Some(payload);
        }
    }

    pub fn consume_pending_approval_review(
        &self,
    ) -> Option<ApprovalReviewWakePayload> {
        self.pending_approval_review.lock().ok()?.take()
    }

    pub fn daemon_status(&self) -> Result<DaemonStatusDto, String> {
        self.bridge.get_daemon_status()
    }

    pub fn accounts(&self) -> Result<Vec<AccountSummaryDto>, String> {
        self.bridge.list_accounts()
    }

    pub fn categories(&self) -> Result<Vec<CategorySummaryDto>, String> {
        self.bridge.list_categories()
    }

    pub fn pending_approvals(
        &self,
    ) -> Result<Vec<ApprovalProposalSummaryDto>, String> {
        self.bridge.list_pending_approvals()
    }

    pub fn ai_routing_status(&self) -> Result<AiRoutingStatusDto, String> {
        self.bridge.get_ai_routing_status()
    }

    pub fn credentials(&self) -> Result<Vec<CredentialSummaryDto>, String> {
        self.bridge.list_credentials()
    }

    pub fn save_credential(
        &self,
        request: &SaveCredentialRequest,
    ) -> Result<CredentialSummaryDto, String> {
        self.bridge.save_credential(request)
    }

    pub fn delete_credential(
        &self,
        id: &str,
    ) -> Result<DeleteCredentialResponse, String> {
        self.bridge.delete_credential(id)
    }

    pub fn detect_mail_provider(
        &self,
        email: &str,
        provider_id: Option<&str>,
    ) -> Result<ProviderDetectionDto, String> {
        self.bridge.detect_mail_provider(email, provider_id)
    }

    pub fn create_account(
        &self,
        request: &CreateAccountRequest,
    ) -> Result<AccountSummaryDto, String> {
        self.bridge.create_account(request)
    }

    pub fn trigger_account_sync(
        &self,
        account_id: Option<&str>,
    ) -> Result<TriggerSyncResponseDto, String> {
        self.bridge.trigger_account_sync(account_id)
    }

    pub fn list_messages(
        &self,
        request: &ListMessagesRequest,
    ) -> Result<MessageListResponseDto, String> {
        self.bridge.list_messages(request)
    }

    pub fn search_messages(
        &self,
        request: &SearchMessagesRequest,
    ) -> Result<Vec<MessageSearchHitDto>, String> {
        self.bridge.search_messages(request)
    }

    pub fn get_message_detail(
        &self,
        message_id: &str,
    ) -> Result<MessageDetailDto, String> {
        self.bridge.get_message_detail(message_id)
    }

    pub fn mark_message_read(
        &self,
        message_id: &str,
        is_read: bool,
    ) -> Result<MarkMessageReadResponseDto, String> {
        self.bridge.mark_message_read(message_id, is_read)
    }

    pub fn autostart_status(&self) -> Result<AutostartStatusDto, String> {
        self.bridge.get_autostart_status()
    }

    pub fn set_autostart_enabled(
        &self,
        enabled: bool,
    ) -> Result<AutostartStatusDto, String> {
        self.bridge.set_autostart_enabled(enabled)
    }

    pub fn tray_summary(&self) -> Result<TraySyncSummaryDto, String> {
        self.bridge.get_tray_summary()
    }

    pub fn ai_config(&self) -> Result<AiEngineConfigDto, String> {
        self.bridge.get_ai_config()
    }

    pub fn save_ai_config(
        &self,
        config: &AiEngineConfigDto,
    ) -> Result<AiEngineConfigDto, String> {
        self.bridge.save_ai_config(config)
    }

    pub fn probe_ai_slot(
        &self,
        request: &ProbeAiSlotRequest,
    ) -> Result<ProbeAiSlotResponseDto, String> {
        self.bridge.probe_ai_slot(request)
    }

    pub fn list_rules(&self) -> Result<RulesListResponseDto, String> {
        self.bridge.list_rules()
    }

    pub fn mark_message_triage(
        &self,
        request: &MarkMessageTriageRequest,
    ) -> Result<MarkMessageTriageResponseDto, String> {
        self.bridge.mark_message_triage(request)
    }

    pub fn delete_rule(
        &self,
        rule_id: &str,
    ) -> Result<DeleteRuleResponseDto, String> {
        self.bridge.delete_rule(rule_id)
    }

    pub fn notification_policy(&self) -> Result<NotificationPolicyDto, String> {
        self.bridge.get_notification_policy()
    }

    pub fn save_notification_policy(
        &self,
        policy: &NotificationPolicyDto,
    ) -> Result<NotificationPolicyDto, String> {
        self.bridge.save_notification_policy(policy)
    }

    pub fn record_message_behavior(
        &self,
        req: &RecordMessageBehaviorRequest,
    ) -> Result<RecordMessageBehaviorResponseDto, String> {
        self.bridge.record_message_behavior(req)
    }

    pub fn get_analysis_stats(
        &self,
        window_days: Option<u32>,
    ) -> Result<AnalysisStatsDto, String> {
        self.bridge.get_analysis_stats(window_days)
    }

    pub fn list_distillation_runs(
        &self,
        limit: Option<u32>,
    ) -> Result<ListDistillationRunsResponseDto, String> {
        self.bridge.list_distillation_runs(limit)
    }

    pub fn triage_all_messages(
        &self,
        req: &TriageAllMessagesRequest,
    ) -> Result<TriageAllMessagesResponseDto, String> {
        self.bridge.triage_all_messages(req)
    }

    pub fn get_batch_triage_status(
        &self,
    ) -> Result<BatchTriageStatusDto, String> {
        self.bridge.get_batch_triage_status()
    }

    pub fn cancel_batch_triage(
        &self,
    ) -> Result<CancelBatchTriageResponseDto, String> {
        self.bridge.cancel_batch_triage()
    }

    pub fn get_laya_runtime_status(
        &self,
    ) -> Result<LayaRuntimeStatusDto, String> {
        self.bridge.get_laya_runtime_status()
    }

    pub fn download_laya_model(
        &self,
        req: &DownloadLayaModelRequest,
    ) -> Result<DownloadLayaModelResponseDto, String> {
        self.bridge.download_laya_model(req)
    }

    pub fn cancel_laya_download(
        &self,
    ) -> Result<CancelLayaDownloadResponseDto, String> {
        self.bridge.cancel_laya_download()
    }

    pub fn delete_laya_model(
        &self,
    ) -> Result<DeleteLayaModelResponseDto, String> {
        self.bridge.delete_laya_model()
    }

    pub fn run_distillation(
        &self,
        tier: DistillationTier,
    ) -> Result<DistillationRunSummaryDto, String> {
        self.bridge
            .run_distillation(&RunDistillationRequest { tier, locale: None })
    }

    pub fn rollback_distillation_run(
        &self,
        run_id: &str,
    ) -> Result<RollbackDistillationRunResponseDto, String> {
        self.bridge.rollback_distillation_run(run_id)
    }

    pub fn update_user_profile_prompt(
        &self,
        prompt_text: String,
    ) -> Result<UpdateUserProfilePromptResponseDto, String> {
        self.bridge.update_user_profile_prompt(
            &UpdateUserProfilePromptRequest { prompt_text },
        )
    }

    pub fn plan_cleanup(
        &self,
        req: &PlanCleanupRequest,
    ) -> Result<CleanupPlanDto, String> {
        self.bridge.plan_cleanup(req)
    }

    pub fn execute_cleanup(
        &self,
        req: &ExecuteCleanupRequest,
    ) -> Result<ExecuteCleanupResponseDto, String> {
        self.bridge.execute_cleanup(req)
    }

    pub fn resolve_approval_batch(
        &self,
        decisions: Vec<ApprovalDecisionDto>,
    ) -> Result<ResolveApprovalBatchResponseDto, String> {
        self.bridge
            .resolve_approval_batch(&ResolveApprovalBatchRequest { decisions })
    }

    pub fn unsubscribe_sender(
        &self,
        message_id: &str,
    ) -> Result<UnsubscribeSenderResponseDto, String> {
        self.bridge.unsubscribe_sender(message_id)
    }

    pub fn get_folder_counts(
        &self,
        account_id: Option<&str>,
    ) -> Result<FolderCountsDto, String> {
        self.bridge.get_folder_counts(account_id)
    }

    pub fn set_message_starred(
        &self,
        req: &SetMessageStarredRequest,
    ) -> Result<SetMessageStarredResponseDto, String> {
        self.bridge.set_message_starred(req)
    }

    pub fn restore_messages(
        &self,
        req: &RestoreMessagesRequest,
    ) -> Result<MessageFolderActionResponseDto, String> {
        self.bridge.restore_messages(req)
    }

    pub fn report_spam(
        &self,
        req: &ReportSpamRequest,
    ) -> Result<MessageFolderActionResponseDto, String> {
        self.bridge.report_spam(req)
    }

    pub fn mark_not_spam(
        &self,
        req: &MarkNotSpamRequest,
    ) -> Result<MessageFolderActionResponseDto, String> {
        self.bridge.mark_not_spam(req)
    }

    pub fn test_account_connection(
        &self,
        req: &TestAccountConnectionRequest,
    ) -> Result<TestAccountConnectionResponseDto, String> {
        self.bridge.test_account_connection(req)
    }

    pub fn start_oauth_login(
        &self,
        req: &StartOAuthLoginRequest,
    ) -> Result<StartOAuthLoginResponseDto, String> {
        self.bridge.start_oauth_login(req)
    }

    pub fn cancel_oauth_login(
        &self,
        session_id: &str,
    ) -> Result<CancelOAuthLoginResponseDto, String> {
        self.bridge.cancel_oauth_login(session_id)
    }

    pub fn reauthorize_account(
        &self,
        req: &ReauthorizeAccountRequest,
    ) -> Result<AccountSummaryDto, String> {
        self.bridge.reauthorize_account(req)
    }

    pub fn update_account(
        &self,
        req: &UpdateAccountRequest,
    ) -> Result<AccountSummaryDto, String> {
        self.bridge.update_account(req)
    }

    pub fn delete_account(
        &self,
        account_id: &str,
    ) -> Result<DeleteAccountResponseDto, String> {
        self.bridge.delete_account(account_id)
    }

    pub fn shutdown_daemon(&self) -> Result<(), String> {
        self.bridge.shutdown_daemon()
    }
}

async fn run_blocking_ipc<T, F>(
    bridge: Arc<dyn DaemonBridge>,
    op: F,
) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(&(dyn DaemonBridge + 'static)) -> Result<T, String>
        + Send
        + 'static,
{
    tauri::async_runtime::spawn_blocking(move || op(bridge.as_ref()))
        .await
        .map_err(|err| format!("daemon IPC task failed: {err}"))?
}

/// Day-1 Contract #1: `get_daemon_status`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn get_daemon_status(
    state: State<'_, AppState>,
) -> Result<DaemonStatusDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::get_daemon_status).await
}

/// Day-1 Contract #2: `list_accounts`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn list_accounts(
    state: State<'_, AppState>,
) -> Result<Vec<AccountSummaryDto>, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::list_accounts).await
}

/// Day-1 Contract #3: `list_categories`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn list_categories(
    state: State<'_, AppState>,
) -> Result<Vec<CategorySummaryDto>, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::list_categories).await
}

/// Create a new dynamic AI triage category.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "Tauri v2 flat camelCase command signature matches frontend contract"
)]
pub async fn create_category(
    state: State<'_, AppState>,
    id: Option<String>,
    name: String,
    description_prompt: String,
    default_urgency: Urgency,
    default_merge: Option<bool>,
    color_token: Option<String>,
    sort_order: Option<i32>,
) -> Result<CategorySummaryDto, String> {
    let request = CreateCategoryRequest {
        id,
        name,
        description_prompt,
        default_urgency,
        default_merge,
        color_token,
        sort_order,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.create_category(&request)).await
}

/// Update an existing AI triage category.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "Tauri v2 flat camelCase command signature matches frontend contract"
)]
pub async fn update_category(
    state: State<'_, AppState>,
    category_id: String,
    name: Option<String>,
    description_prompt: Option<String>,
    default_urgency: Option<Urgency>,
    default_merge: Option<bool>,
    color_token: Option<String>,
    sort_order: Option<i32>,
) -> Result<CategorySummaryDto, String> {
    let request = UpdateCategoryRequest {
        category_id,
        name,
        description_prompt,
        default_urgency,
        default_merge,
        color_token,
        sort_order,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.update_category(&request)).await
}

/// Delete an AI triage category and reassign its messages to a fallback category.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri v2 flat camelCase command signature matches frontend contract"
)]
pub async fn delete_category(
    state: State<'_, AppState>,
    category_id: String,
    fallback_category_id: Option<String>,
) -> Result<DeleteCategoryResponseDto, String> {
    let request = DeleteCategoryRequest {
        category_id,
        fallback_category_id,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.delete_category(&request)).await
}

/// Day-1 Contract #4: `list_pending_approvals`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn list_pending_approvals(
    state: State<'_, AppState>,
) -> Result<Vec<ApprovalProposalSummaryDto>, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::list_pending_approvals).await
}

/// Day-1 Contract #5: `get_ai_routing_status`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn get_ai_routing_status(
    state: State<'_, AppState>,
) -> Result<AiRoutingStatusDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::get_ai_routing_status).await
}

/// Day-2 Credentials Contract #1: `list_credentials`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn list_credentials(
    state: State<'_, AppState>,
) -> Result<Vec<CredentialSummaryDto>, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::list_credentials).await
}

/// Day-2 Credentials Contract #2: `save_credential`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn save_credential(
    state: State<'_, AppState>,
    id: String,
    label: String,
    kind: CredentialKind,
    account_or_provider: String,
    secret: String,
) -> Result<CredentialSummaryDto, String> {
    let request = SaveCredentialRequest {
        id,
        label,
        kind,
        account_or_provider,
        secret,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| {
        let res = b.save_credential(&request);
        drop(request);
        res
    })
    .await
}

/// Day-2 Credentials Contract #3: `delete_credential`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn delete_credential(
    state: State<'_, AppState>,
    id: String,
) -> Result<DeleteCredentialResponse, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.delete_credential(&id)).await
}

/// Write a stored credential secret directly to the concealed OS clipboard in
/// process and return only `copied` + `maskedPreview` (zero plaintext secret
/// ever enters `WebView` JS).
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn copy_credential_secret(
    state: State<'_, AppState>,
    id: String,
) -> Result<CopyCredentialSecretResponseDto, String> {
    copy_credential_secret_with_state(&state, id).await
}

pub(crate) async fn copy_credential_secret_with_state(
    state: &AppState,
    id: String,
) -> Result<CopyCredentialSecretResponseDto, String> {
    if id.trim().is_empty() {
        return Err("credential id must not be empty".to_owned());
    }

    let bridge = state.bridge.clone();
    let sink = state.notification_sink.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let Some((secret, masked_preview)) =
            bridge.get_credential_secret_for_copy(&id)?
        else {
            return Ok(CopyCredentialSecretResponseDto {
                copied: false,
                masked_preview: None,
            });
        };
        if secret.trim().is_empty() {
            drop(secret);
            return Ok(CopyCredentialSecretResponseDto {
                copied: false,
                masked_preview: None,
            });
        }
        sink.copy_secret_to_clipboard_concealed(secret)?;
        Ok(CopyCredentialSecretResponseDto {
            copied: true,
            masked_preview,
        })
    })
    .await
    .map_err(|err| format!("credential copy task failed: {err}"))?
}

/// Phase 2 Contract #1: `detect_mail_provider`.
///
/// Matches frontend `invoke('detect_mail_provider', { email, providerId? })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn detect_mail_provider(
    state: State<'_, AppState>,
    email: String,
    provider_id: Option<String>,
) -> Result<ProviderDetectionDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| {
        b.detect_mail_provider(&email, provider_id.as_deref())
    })
    .await
}

/// Phase 2 Contract #2: `create_account`.
///
/// Matches frontend `invoke('create_account', { email, displayName,
/// providerId?, authMode, imapHost?, imapPort?, smtpHost?, smtpPort?,
/// secret })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "Tauri v2 flat camelCase command signature matches frontend contract"
)]
pub async fn create_account(
    state: State<'_, AppState>,
    email: String,
    display_name: String,
    provider_id: Option<String>,
    auth_mode: AuthMode,
    imap_host: Option<String>,
    imap_port: Option<u16>,
    smtp_host: Option<String>,
    smtp_port: Option<u16>,
    secret: String,
) -> Result<AccountSummaryDto, String> {
    let request = CreateAccountRequest {
        email,
        display_name,
        provider_id,
        auth_mode,
        imap_host,
        imap_port,
        smtp_host,
        smtp_port,
        secret,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| {
        let res = b.create_account(&request);
        drop(request);
        res
    })
    .await
}

/// Phase 2 Contract #3: `trigger_account_sync`.
///
/// Matches frontend `invoke('trigger_account_sync', { accountId?, folderRole?, fetchOlder? })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn trigger_account_sync(
    state: State<'_, AppState>,
    account_id: Option<String>,
    folder_role: Option<FolderRole>,
    fetch_older: Option<bool>,
) -> Result<TriggerSyncResponseDto, String> {
    let req = TriggerAccountSyncRequest {
        account_id,
        folder_role,
        fetch_older: fetch_older.unwrap_or(false),
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.trigger_account_sync_request(&req))
        .await
}

/// Clear real-folder sync checkpoints and immediately trigger re-sync so
/// cached message HTML bodies are refreshed with the latest sanitizer.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn reset_message_cache(
    state: State<'_, AppState>,
    account_id: Option<String>,
) -> Result<ResetMessageCacheResponseDto, String> {
    let req = ResetMessageCacheRequest { account_id };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.reset_message_cache(&req)).await
}

/// PR 0 contract entry: `list_folder_sync_states`.
///
/// Matches frontend `invoke('list_folder_sync_states', { accountId? })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn list_folder_sync_states(
    state: State<'_, AppState>,
    account_id: Option<String>,
) -> Result<ListFolderSyncStatesResponseDto, String> {
    let req = ListFolderSyncStatesRequest { account_id };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.list_folder_sync_states(&req)).await
}

/// Phase 2 Contract #4: `list_messages`.
///
/// Matches frontend `invoke('list_messages', { accountId?, categoryId?,
/// folderRole?, unreadOnly?, limit?, offset?, cursor? })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "Tauri v2 flat camelCase command signature matches frontend contract"
)]
pub async fn list_messages(
    state: State<'_, AppState>,
    account_id: Option<String>,
    category_id: Option<String>,
    folder_role: Option<String>,
    unread_only: Option<bool>,
    limit: Option<u32>,
    offset: Option<u32>,
    cursor: Option<String>,
) -> Result<MessageListResponseDto, String> {
    let request = ListMessagesRequest {
        account_id,
        category_id,
        folder_role,
        unread_only,
        limit,
        offset,
        cursor,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.list_messages(&request)).await
}

/// Phase 2 Contract #5: `search_messages`.
///
/// Matches frontend `invoke('search_messages', { query, accountId?,
/// categoryId?, limit? })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn search_messages(
    state: State<'_, AppState>,
    query: String,
    account_id: Option<String>,
    category_id: Option<String>,
    limit: Option<u32>,
) -> Result<Vec<MessageSearchHitDto>, String> {
    let request = SearchMessagesRequest {
        query,
        account_id,
        category_id,
        folder_role: None,
        limit,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.search_messages(&request)).await
}

/// Phase 2 Contract #6: `get_message_detail`.
///
/// Matches frontend `invoke('get_message_detail', { messageId })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn get_message_detail(
    state: State<'_, AppState>,
    message_id: String,
) -> Result<MessageDetailDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.get_message_detail(&message_id)).await
}

/// Phase 2 Contract #7: `mark_message_read`.
///
/// Matches frontend `invoke('mark_message_read', { messageId, isRead })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn mark_message_read(
    state: State<'_, AppState>,
    message_id: String,
    is_read: bool,
) -> Result<MarkMessageReadResponseDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.mark_message_read(&message_id, is_read))
        .await
}

/// Phase 2B Autostart Contract #1: `get_autostart_status`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn get_autostart_status(
    state: State<'_, AppState>,
) -> Result<AutostartStatusDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::get_autostart_status).await
}

/// Phase 2B Autostart Contract #2: `set_autostart_enabled`.
///
/// Matches frontend `invoke('set_autostart_enabled', { enabled })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn set_autostart_enabled(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<AutostartStatusDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.set_autostart_enabled(enabled)).await
}

/// Phase 3A Contract #1: `get_ai_config`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn get_ai_config(
    state: State<'_, AppState>,
) -> Result<AiEngineConfigDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::get_ai_config).await
}

/// Phase 3A Contract #2: `save_ai_config`.
///
/// Matches frontend `invoke('save_ai_config', { decisionSlot, generativeSlot,
/// globalPreferencePrompt, otpBypassSilent })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn save_ai_config(
    state: State<'_, AppState>,
    decision_slot: DecisionSlotConfigDto,
    generative_slot: GenerativeSlotConfigDto,
    global_preference_prompt: String,
    otp_bypass_silent: bool,
) -> Result<AiEngineConfigDto, String> {
    let config = AiEngineConfigDto {
        decision_slot,
        generative_slot,
        global_preference_prompt,
        otp_bypass_silent,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.save_ai_config(&config)).await
}

/// Phase 3A Contract #3: `probe_ai_slot`.
///
/// Matches frontend `invoke('probe_ai_slot', { slot, modelOverride? })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn probe_ai_slot(
    state: State<'_, AppState>,
    slot: AiSlotKind,
    model_override: Option<String>,
) -> Result<ProbeAiSlotResponseDto, String> {
    let request = ProbeAiSlotRequest {
        slot,
        model_override,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.probe_ai_slot(&request)).await
}

/// Load persisted ACP forwarding configuration.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn get_acp_config(
    state: State<'_, AppState>,
) -> Result<AcpConfigDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::get_acp_config).await
}

/// Validate and save ACP forwarding configuration.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn save_acp_config(
    state: State<'_, AppState>,
    config: AcpConfigDto,
) -> Result<AcpConfigDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.save_acp_config(&config)).await
}

/// List available model IDs for a slot using either inline `apiKey` or saved
/// `credentialId` (inline `apiKey` is redacted and never persisted here).
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn list_ai_models(
    state: State<'_, AppState>,
    slot: AiSlotKind,
    provider: String,
    endpoint: String,
    credential_id: Option<String>,
    api_key: Option<String>,
    cli_preset: Option<CliPreset>,
    cli_command: Option<String>,
) -> Result<ListAiModelsResponseDto, String> {
    let request = ListAiModelsRequest {
        slot,
        provider,
        endpoint,
        credential_id,
        api_key,
        cli_preset,
        cli_command,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.list_ai_models(&request)).await
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn triage_all_messages(
    state: State<'_, AppState>,
    account_id: Option<String>,
    include_already_triaged: Option<bool>,
    scope: Option<BatchTriageScope>,
    limit: Option<u32>,
) -> Result<TriageAllMessagesResponseDto, String> {
    let request = TriageAllMessagesRequest {
        account_id,
        include_already_triaged: include_already_triaged.unwrap_or(false),
        scope,
        limit,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.triage_all_messages(&request)).await
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn get_batch_triage_status(
    state: State<'_, AppState>,
) -> Result<BatchTriageStatusDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::get_batch_triage_status).await
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn cancel_batch_triage(
    state: State<'_, AppState>,
) -> Result<CancelBatchTriageResponseDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::cancel_batch_triage).await
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn get_laya_runtime_status(
    state: State<'_, AppState>,
) -> Result<LayaRuntimeStatusDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::get_laya_runtime_status).await
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn download_laya_model(
    state: State<'_, AppState>,
    variant: Option<LayaModelVariant>,
    mirror: Option<LayaMirrorSource>,
) -> Result<DownloadLayaModelResponseDto, String> {
    let request = DownloadLayaModelRequest {
        variant: variant.unwrap_or_default(),
        mirror: mirror.unwrap_or_default(),
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.download_laya_model(&request)).await
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn cancel_laya_download(
    state: State<'_, AppState>,
) -> Result<CancelLayaDownloadResponseDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::cancel_laya_download).await
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn delete_laya_model(
    state: State<'_, AppState>,
) -> Result<DeleteLayaModelResponseDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::delete_laya_model).await
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn get_local_llm_runtime_status(
    state: State<'_, AppState>,
) -> Result<LocalLlmRuntimeStatusDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::get_local_llm_runtime_status).await
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn download_local_llm(
    state: State<'_, AppState>,
    tier: Option<LocalLlmTier>,
    mirror: Option<LocalLlmMirrorSource>,
) -> Result<DownloadLocalLlmResponseDto, String> {
    let request = DownloadLocalLlmRequest {
        tier: tier.unwrap_or_default(),
        mirror: mirror.unwrap_or_default(),
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.download_local_llm(&request)).await
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn cancel_local_llm_download(
    state: State<'_, AppState>,
) -> Result<CancelLocalLlmDownloadResponseDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::cancel_local_llm_download).await
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn delete_local_llm(
    state: State<'_, AppState>,
    tier: Option<LocalLlmTier>,
) -> Result<DeleteLocalLlmResponseDto, String> {
    let request = DeleteLocalLlmRequest { tier };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.delete_local_llm(&request)).await
}

/// Probe an ACP agent CLI over JSON-RPC 2.0 `initialize` + `session/new`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn probe_acp_connection(
    state: State<'_, AppState>,
    config: Option<AcpConfigDto>,
) -> Result<ProbeAcpConnectionResponseDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.probe_acp_connection(config.as_ref()))
        .await
}

/// Trigger Orca-style interactive ACP authentication (`methodId`, e.g.
/// `oauth-personal` for `agy`).
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn authenticate_acp_agent(
    state: State<'_, AppState>,
    method_id: String,
    config: Option<AcpConfigDto>,
) -> Result<AuthenticateAcpResponseDto, String> {
    let request = AuthenticateAcpRequest { method_id, config };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.authenticate_acp_agent(&request)).await
}

/// Detect locally installed AI CLI tools and ACP agents via `ai-dock`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State by value"
)]
pub async fn detect_local_ai_tools(
    state: State<'_, AppState>,
) -> Result<DetectLocalAiToolsResponseDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(
        bridge,
        super::ipc_client::DaemonBridge::detect_local_ai_tools,
    )
    .await
}

/// Discover selectable models advertised by an ACP agent during `session/new`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn list_acp_models(
    state: State<'_, AppState>,
    config: Option<AcpConfigDto>,
) -> Result<ListAiModelsResponseDto, String> {
    let request = ListAcpModelsRequest { config };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.list_acp_models(&request)).await
}

/// Dispatch a simulated email notification event to the configured ACP agent.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn send_acp_test_event(
    state: State<'_, AppState>,
    config: Option<AcpConfigDto>,
    sample_prompt: Option<String>,
) -> Result<TestAcpEventResponseDto, String> {
    let request = TestAcpEventRequest {
        config,
        sample_prompt,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.send_acp_test_event(&request)).await
}

/// Phase 3A Contract #4: `list_rules`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn list_rules(
    state: State<'_, AppState>,
) -> Result<RulesListResponseDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::list_rules).await
}

/// Phase 3A Contract #5: `mark_message_triage`.
///
/// Matches frontend `invoke('mark_message_triage', { messageId, categoryId,
/// urgency?, scope, userNote? })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn mark_message_triage(
    state: State<'_, AppState>,
    message_id: String,
    category_id: String,
    urgency: Option<Urgency>,
    scope: TriageMarkScope,
    user_note: Option<String>,
) -> Result<MarkMessageTriageResponseDto, String> {
    let request = MarkMessageTriageRequest {
        message_id,
        category_id,
        urgency,
        scope,
        user_note,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.mark_message_triage(&request)).await
}

/// Phase 3A Contract #6: `delete_rule`.
///
/// Matches frontend `invoke('delete_rule', { ruleId })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn delete_rule(
    state: State<'_, AppState>,
    rule_id: String,
) -> Result<DeleteRuleResponseDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.delete_rule(&rule_id)).await
}

/// Phase 3A Contract #7: `get_notification_policy`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn get_notification_policy(
    state: State<'_, AppState>,
) -> Result<NotificationPolicyDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::get_notification_policy).await
}

/// Phase 3A Contract #8: `save_notification_policy`.
///
/// Matches frontend `invoke('save_notification_policy', {
/// digestIntervalMinutes, digestFixedTimes, quietHoursEnabled,
/// quietHoursStart, quietHoursEnd, otpBypassQuietHours, otpBypassSilent })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "Tauri v2 flat camelCase command signature matches frontend contract"
)]
pub async fn save_notification_policy(
    state: State<'_, AppState>,
    digest_interval_minutes: u32,
    digest_fixed_times: Vec<String>,
    quiet_hours_enabled: bool,
    quiet_hours_start: String,
    quiet_hours_end: String,
    otp_bypass_quiet_hours: bool,
    otp_bypass_silent: bool,
    digest_delivery_mode: Option<DigestDeliveryMode>,
) -> Result<NotificationPolicyDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| {
        save_notification_policy_preserving_mode(
            b,
            digest_interval_minutes,
            digest_fixed_times,
            quiet_hours_enabled,
            quiet_hours_start,
            quiet_hours_end,
            otp_bypass_quiet_hours,
            otp_bypass_silent,
            digest_delivery_mode,
        )
    })
    .await
}

#[allow(
    clippy::too_many_arguments,
    reason = "Matches Tauri v2 flat camelCase save_notification_policy arguments"
)]
pub(crate) fn save_notification_policy_preserving_mode(
    bridge: &dyn DaemonBridge,
    digest_interval_minutes: u32,
    digest_fixed_times: Vec<String>,
    quiet_hours_enabled: bool,
    quiet_hours_start: String,
    quiet_hours_end: String,
    otp_bypass_quiet_hours: bool,
    otp_bypass_silent: bool,
    digest_delivery_mode: Option<DigestDeliveryMode>,
) -> Result<NotificationPolicyDto, String> {
    let resolved_mode = match digest_delivery_mode {
        Some(mode) => mode,
        None => bridge.get_notification_policy()?.digest_delivery_mode,
    };
    let policy = NotificationPolicyDto {
        digest_interval_minutes,
        digest_fixed_times,
        quiet_hours_enabled,
        quiet_hours_start,
        quiet_hours_end,
        otp_bypass_quiet_hours,
        otp_bypass_silent,
        digest_delivery_mode: resolved_mode,
    };
    bridge.save_notification_policy(&policy)
}

/// Phase 3B Contract #1: `record_message_behavior`.
///
/// Matches frontend `invoke('record_message_behavior', { messageId, action })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn record_message_behavior(
    state: State<'_, AppState>,
    message_id: String,
    action: MessageBehaviorAction,
) -> Result<RecordMessageBehaviorResponseDto, String> {
    let req = RecordMessageBehaviorRequest { message_id, action };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.record_message_behavior(&req)).await
}

/// Phase 3B Contract #2: `get_analysis_stats`.
///
/// Matches frontend `invoke('get_analysis_stats', { windowDays? })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn get_analysis_stats(
    state: State<'_, AppState>,
    window_days: Option<u32>,
) -> Result<AnalysisStatsDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.get_analysis_stats(window_days)).await
}

/// Phase 3B Contract #3: `list_distillation_runs`.
///
/// Matches frontend `invoke('list_distillation_runs', { limit? })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn list_distillation_runs(
    state: State<'_, AppState>,
    limit: Option<u32>,
) -> Result<ListDistillationRunsResponseDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.list_distillation_runs(limit)).await
}

/// Phase 3B Contract #4: `run_distillation`.
///
/// Matches frontend `invoke('run_distillation', { tier, locale })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn run_distillation(
    state: State<'_, AppState>,
    tier: DistillationTier,
    locale: Option<String>,
) -> Result<DistillationRunSummaryDto, String> {
    let req = RunDistillationRequest { tier, locale };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.run_distillation(&req)).await
}

/// Phase 3B Contract #5: `rollback_distillation_run`.
///
/// Matches frontend `invoke('rollback_distillation_run', { runId })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn rollback_distillation_run(
    state: State<'_, AppState>,
    run_id: String,
) -> Result<RollbackDistillationRunResponseDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.rollback_distillation_run(&run_id))
        .await
}

/// Update (or clear) the active user preference profile prompt manually.
///
/// Matches frontend `invoke('update_user_profile_prompt', { promptText })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn update_user_profile_prompt(
    state: State<'_, AppState>,
    prompt_text: String,
) -> Result<UpdateUserProfilePromptResponseDto, String> {
    let req = UpdateUserProfilePromptRequest { prompt_text };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.update_user_profile_prompt(&req)).await
}

/// Phase 4A Contract #6: `plan_cleanup`.
///
/// Matches frontend `invoke('plan_cleanup', { scope, accountId?, categoryId?,
/// messageIds?, olderThanDays?, senderEmail?, unreadOnly?, readOnly?, action
/// })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "Tauri v2 flat camelCase command signature matches frontend contract"
)]
pub async fn plan_cleanup(
    state: State<'_, AppState>,
    scope: CleanupScope,
    account_id: Option<String>,
    category_id: Option<String>,
    message_ids: Option<Vec<String>>,
    older_than_days: Option<u32>,
    sender_email: Option<String>,
    unread_only: Option<bool>,
    read_only: Option<bool>,
    action: CleanupAction,
) -> Result<CleanupPlanDto, String> {
    let req = PlanCleanupRequest {
        scope,
        account_id,
        category_id,
        message_ids,
        older_than_days,
        sender_email,
        unread_only,
        read_only,
        action,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.plan_cleanup(&req)).await
}

/// Phase 4A Contract #7: `execute_cleanup`.
///
/// Matches frontend `invoke('execute_cleanup', { action, messageIds, reason?,
/// urgentInteractive? })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn execute_cleanup(
    state: State<'_, AppState>,
    action: CleanupAction,
    message_ids: Vec<String>,
    reason: Option<String>,
    urgent_interactive: Option<bool>,
) -> Result<ExecuteCleanupResponseDto, String> {
    let req = ExecuteCleanupRequest {
        action,
        message_ids,
        reason,
        urgent_interactive,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.execute_cleanup(&req)).await
}

/// Phase 4A Contract #8: `resolve_approval_batch`.
///
/// Matches frontend `invoke('resolve_approval_batch', { decisions })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn resolve_approval_batch(
    state: State<'_, AppState>,
    decisions: Vec<ApprovalDecisionDto>,
) -> Result<ResolveApprovalBatchResponseDto, String> {
    let req = ResolveApprovalBatchRequest { decisions };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.resolve_approval_batch(&req)).await
}

/// Phase 4A Contract #9: `unsubscribe_sender`.
///
/// Matches frontend `invoke('unsubscribe_sender', { messageId })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn unsubscribe_sender(
    state: State<'_, AppState>,
    message_id: String,
) -> Result<UnsubscribeSenderResponseDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.unsubscribe_sender(&message_id)).await
}

/// Polish Sprint Contract #1: `get_folder_counts`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn get_folder_counts(
    state: State<'_, AppState>,
    account_id: Option<String>,
) -> Result<FolderCountsDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| {
        b.get_folder_counts(account_id.as_deref())
    })
    .await
}

/// Polish Sprint Contract #2: `set_message_starred`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn set_message_starred(
    state: State<'_, AppState>,
    message_ids: Vec<String>,
    is_starred: bool,
) -> Result<SetMessageStarredResponseDto, String> {
    let req = SetMessageStarredRequest {
        message_ids,
        is_starred,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.set_message_starred(&req)).await
}

/// Polish Sprint Contract #3: `restore_messages`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn restore_messages(
    state: State<'_, AppState>,
    message_ids: Vec<String>,
    target_folder: Option<String>,
) -> Result<MessageFolderActionResponseDto, String> {
    let req = RestoreMessagesRequest {
        message_ids,
        target_folder,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.restore_messages(&req)).await
}

/// Polish Sprint Contract #4: `report_spam`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn report_spam(
    state: State<'_, AppState>,
    message_ids: Vec<String>,
) -> Result<MessageFolderActionResponseDto, String> {
    let req = ReportSpamRequest { message_ids };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.report_spam(&req)).await
}

/// Polish Sprint Contract #5: `mark_not_spam`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn mark_not_spam(
    state: State<'_, AppState>,
    message_ids: Vec<String>,
) -> Result<MessageFolderActionResponseDto, String> {
    let req = MarkNotSpamRequest { message_ids };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.mark_not_spam(&req)).await
}

/// Polish Sprint Contract #6: `test_account_connection`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "Tauri v2 flat camelCase command signature matches frontend contract"
)]
pub async fn test_account_connection(
    state: State<'_, AppState>,
    email: String,
    provider_id: Option<String>,
    auth_mode: AuthMode,
    imap_host: Option<String>,
    imap_port: Option<u16>,
    smtp_host: Option<String>,
    smtp_port: Option<u16>,
    secret: String,
) -> Result<TestAccountConnectionResponseDto, String> {
    let req = TestAccountConnectionRequest {
        email,
        provider_id,
        auth_mode,
        imap_host,
        imap_port,
        smtp_host,
        smtp_port,
        secret,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| {
        let res = b.test_account_connection(&req);
        drop(req);
        res
    })
    .await
}

/// Polish Sprint Contract #7: `start_oauth_login`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "Tauri v2 flat camelCase command signature matches frontend contract"
)]
pub async fn start_oauth_login(
    state: State<'_, AppState>,
    provider_id: Option<String>,
    account_id: Option<String>,
    email_hint: Option<String>,
    client_id_override: Option<String>,
    client_secret_override: Option<String>,
    session_id: Option<String>,
    open_browser: Option<bool>,
) -> Result<StartOAuthLoginResponseDto, String> {
    let req = StartOAuthLoginRequest {
        provider_id: provider_id.unwrap_or_default(),
        account_id,
        email_hint,
        client_id_override,
        client_secret_override,
        session_id,
        open_browser,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| {
        let res = b.start_oauth_login(&req);
        drop(req);
        res
    })
    .await
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn cancel_oauth_login(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<CancelOAuthLoginResponseDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.cancel_oauth_login(&session_id)).await
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
#[allow(
    clippy::too_many_arguments,
    reason = "Tauri IPC command exposes optional account server overrides individually for camelCase frontend args"
)]
pub async fn reauthorize_account(
    state: State<'_, AppState>,
    account_id: String,
    auth_mode: Option<AuthMode>,
    secret: String,
    imap_host: Option<String>,
    imap_port: Option<u16>,
    smtp_host: Option<String>,
    smtp_port: Option<u16>,
) -> Result<AccountSummaryDto, String> {
    let req = ReauthorizeAccountRequest {
        account_id,
        auth_mode,
        secret,
        imap_host,
        imap_port,
        smtp_host,
        smtp_port,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| {
        let res = b.reauthorize_account(&req);
        drop(req);
        res
    })
    .await
}

/// Update account display name, auth mode, server endpoints, and optional secret.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "Tauri command macro injects arguments by value and exposes camelCase optional overrides"
)]
pub async fn update_account(
    state: State<'_, AppState>,
    account_id: String,
    display_name: Option<String>,
    auth_mode: Option<AuthMode>,
    secret: Option<String>,
    imap_host: Option<String>,
    imap_port: Option<u16>,
    smtp_host: Option<String>,
    smtp_port: Option<u16>,
) -> Result<AccountSummaryDto, String> {
    let req = UpdateAccountRequest {
        account_id,
        display_name,
        auth_mode,
        secret,
        imap_host,
        imap_port,
        smtp_host,
        smtp_port,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| {
        let res = b.update_account(&req);
        drop(req);
        res
    })
    .await
}

/// Polish Sprint Contract #8: `delete_account`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn delete_account(
    state: State<'_, AppState>,
    account_id: String,
) -> Result<DeleteAccountResponseDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.delete_account(&account_id)).await
}

/// Notification deep-link: atomically consume any pending navigation target
/// recorded when the user clicked a system notification (cold-start / Zero-WebView).
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn consume_pending_notification_target(
    state: State<'_, AppState>,
) -> Result<Option<NotificationNavigationEvent>, String> {
    Ok(state.notification_sink.consume_pending_target())
}

/// Query current OS notification permission status for the permission guide.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn get_os_notification_permission_status(
    state: State<'_, AppState>,
) -> Result<OsNotificationPermissionStatus, String> {
    let sink = state.notification_sink.clone();
    tauri::async_runtime::spawn_blocking(move || sink.permission_status())
        .await
        .map_err(|err| format!("notification permission query failed: {err}"))
}

/// Wire result for `open_os_notification_settings`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenOsNotificationSettingsResponseDto {
    pub opened: bool,
}

/// Open host OS notification settings pane for Tuulik so disabled notifications
/// can be re-enabled directly from the toast action button.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn open_os_notification_settings(
    state: State<'_, AppState>,
) -> Result<OpenOsNotificationSettingsResponseDto, String> {
    let sink = state.notification_sink.clone();
    let opened = tauri::async_runtime::spawn_blocking(move || {
        sink.open_os_notification_settings()
    })
    .await
    .map_err(|err| {
        format!("open notification settings task failed: {err}")
    })??;
    Ok(OpenOsNotificationSettingsResponseDto { opened })
}

/// Request OS notification permission once when `notDetermined`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State<'_, AppState> by value"
)]
pub async fn request_os_notification_permission(
    state: State<'_, AppState>,
) -> Result<OsNotificationPermissionStatus, String> {
    let sink = state.notification_sink.clone();
    tauri::async_runtime::spawn_blocking(move || sink.request_permission())
        .await
        .map_err(|err| format!("notification permission request failed: {err}"))
}

/// PR 0 contract entry: `send_quick_reply` (`JSO-442` / `JSO-445`).
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn send_quick_reply(
    state: State<'_, AppState>,
    parent_message_id: String,
    body_text: String,
    idempotency_key: Option<String>,
) -> Result<SendQuickReplyResponseDto, String> {
    let req = SendQuickReplyRequest {
        parent_message_id,
        body_text,
        idempotency_key,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.send_quick_reply(&req)).await
}

/// List saved compose drafts ordered by most recently updated first.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn list_compose_drafts(
    state: State<'_, AppState>,
) -> Result<Vec<ComposeDraftDto>, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::list_compose_drafts).await
}

/// Create or update a compose draft in `SQLite`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "Tauri command macro binds camelCase JSON parameters directly"
)]
pub async fn save_compose_draft(
    state: State<'_, AppState>,
    id: Option<String>,
    account_id: String,
    to: Vec<String>,
    cc: Vec<String>,
    bcc: Vec<String>,
    subject: String,
    body_html: String,
    body_text: String,
    attachments: Vec<ComposeAttachmentDto>,
) -> Result<ComposeDraftDto, String> {
    let req = SaveComposeDraftRequest {
        id,
        account_id,
        to,
        cc,
        bcc,
        subject,
        body_html,
        body_text,
        attachments,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.save_compose_draft(&req)).await
}

/// Delete a compose draft by ID.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn delete_compose_draft(
    state: State<'_, AppState>,
    draft_id: String,
) -> Result<DeleteComposeDraftResponseDto, String> {
    let req = DeleteComposeDraftRequest { draft_id };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.delete_compose_draft(&req)).await
}

/// Compose and deliver an HTML/plaintext email with optional attachments over SMTP.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "Tauri command macro binds camelCase JSON parameters directly"
)]
pub async fn send_mail(
    state: State<'_, AppState>,
    account_id: String,
    to: Vec<String>,
    cc: Vec<String>,
    bcc: Vec<String>,
    subject: String,
    body_html: String,
    body_text: String,
    attachments: Vec<ComposeAttachmentDto>,
    draft_id: Option<String>,
) -> Result<SendMailResponseDto, String> {
    let req = SendMailRequest {
        account_id,
        to,
        cc,
        bcc,
        subject,
        body_html,
        body_text,
        attachments,
        draft_id,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.send_mail(&req)).await
}

/// Download a message attachment from daemon cache or IMAP and save to `~/Downloads`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn download_message_attachment(
    state: State<'_, AppState>,
    message_id: String,
    attachment_id: String,
) -> Result<DownloadAttachmentResponseDto, String> {
    let req = DownloadAttachmentRequest {
        message_id,
        attachment_id,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| {
        let mut resp = b.download_message_attachment(&req)?;
        let bytes = if !resp.data_base64.is_empty() {
            STANDARD.decode(resp.data_base64.trim()).map_err(|err| {
                format!("failed decoding attachment payload: {err}")
            })?
        } else if let Some(cache_path) = resp.saved_path.as_deref() {
            std::fs::read(cache_path).map_err(|err| {
                format!(
                    "failed reading cached attachment `{cache_path}`: {err}"
                )
            })?
        } else {
            return Err("attachment payload missing".to_owned());
        };

        if let Some(downloads_dir) = resolve_downloads_dir()
            && std::fs::create_dir_all(&downloads_dir).is_ok()
        {
            let dest =
                collision_free_download_path(&downloads_dir, &resp.filename);
            if std::fs::write(&dest, &bytes).is_ok() {
                resp.saved_path = Some(dest.to_string_lossy().into_owned());
                resp.data_base64.clear();
            }
        }
        Ok(resp)
    })
    .await
}

fn resolve_downloads_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    let home = std::env::var_os("USERPROFILE");
    #[cfg(not(windows))]
    let home = std::env::var_os("HOME");
    home.filter(|v| !v.is_empty())
        .map(|v| PathBuf::from(v).join("Downloads"))
}

fn collision_free_download_path(
    dir: &std::path::Path,
    raw_name: &str,
) -> PathBuf {
    let clean: String = raw_name
        .chars()
        .filter(|&c| !c.is_control() && !matches!(c, '\0' | '/' | '\\'))
        .collect();
    let trimmed = clean.trim();
    let safe_name = if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        "attachment.bin"
    } else {
        trimmed
    };
    let candidate = dir.join(safe_name);
    if !candidate.exists() {
        return candidate;
    }
    let path_obj = std::path::Path::new(safe_name);
    let stem = path_obj
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("attachment");
    let ext = path_obj
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty());
    for idx in 1..=9999 {
        let numbered = match ext {
            Some(e) => format!("{stem} ({idx}).{e}"),
            None => format!("{stem} ({idx})"),
        };
        let next = dir.join(numbered);
        if !next.exists() {
            return next;
        }
    }
    dir.join(format!("{stem}-{}", uuid::Uuid::new_v4().simple()))
}

/// PR 0 contract entry: `list_digest_batch_messages` (`JSO-442` / `JSO-444`).
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn list_digest_batch_messages(
    state: State<'_, AppState>,
    batch_id: String,
) -> Result<ListDigestBatchResponseDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.list_digest_batch_messages(&batch_id))
        .await
}

/// PR 0 contract entry: `get_outbound_reply` (`JSO-442` / `JSO-445`).
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn get_outbound_reply(
    state: State<'_, AppState>,
    reply_id: String,
) -> Result<Option<FailedReplyDraftDto>, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.get_outbound_reply(&reply_id)).await
}

/// Phase 4B Wave 2 (`JSO-393`): read persisted batched approval policy.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State by value"
)]
pub async fn get_approval_policy(
    state: State<'_, AppState>,
) -> Result<ApprovalPolicyDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, DaemonBridge::get_approval_policy).await
}

/// Phase 4B Wave 2 (`JSO-393`): save user-configurable batched approval policy.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "Tauri v2 flat camelCase command signature matches frontend contract"
)]
pub async fn save_approval_policy(
    state: State<'_, AppState>,
    review_windows: Vec<String>,
    batch_threshold: u32,
    allow_urgent_interactive: bool,
    urgent_cooldown_secs: u64,
    threshold_cooldown_secs: u64,
    proposal_ttl_secs: u64,
) -> Result<ApprovalPolicyDto, String> {
    let req = SaveApprovalPolicyRequest {
        review_windows,
        batch_threshold,
        allow_urgent_interactive,
        urgent_cooldown_secs,
        threshold_cooldown_secs,
        proposal_ttl_secs,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.save_approval_policy(&req)).await
}

/// Phase 4B Wave 2 (`JSO-393`): atomically consume any pending approval-review
/// wake queued before the `WebView` mounted (cold `--confirm-cleanup` or
/// Zero-WebView reconstruction).
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects tauri::State by value"
)]
pub async fn consume_pending_approval_review(
    state: State<'_, AppState>,
) -> Result<Option<ApprovalReviewWakePayload>, String> {
    Ok(state.consume_pending_approval_review())
}

/// Phase 4B Wave 1 (`JSO-392`): list `audit_logs` entries.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn list_audit_logs(
    state: State<'_, AppState>,
    actor: Option<String>,
    action: Option<String>,
    undoable_only: Option<bool>,
    limit: Option<u32>,
) -> Result<ListAuditLogsResponseDto, String> {
    let req = ListAuditLogsRequest {
        actor,
        action,
        undoable_only: undoable_only.unwrap_or(false),
        limit,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.list_audit_logs(&req)).await
}

/// Phase 4B Wave 1 (`JSO-392`): atomically undo an audited L2 MCP action by
/// `undoToken`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn undo_audit_action(
    state: State<'_, AppState>,
    undo_token: String,
) -> Result<UndoAuditActionResponseDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.undo_audit_action(&undo_token)).await
}

/// PR 4 (`JSO-455`): copy a message OTP secret to the concealed clipboard.
///
/// Reads `Zeroizing<String>` in-process, drops it immediately after writing,
/// and triggers the sanitized 3-second auto-dismiss confirmation notice (or
/// signals an in-app fallback toast).
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn copy_message_otp(
    state: State<'_, AppState>,
    message_id: String,
) -> Result<CopyMessageOtpResponseDto, String> {
    copy_message_otp_with_state(&state, message_id).await
}

pub(crate) async fn copy_message_otp_with_state(
    state: &AppState,
    message_id: String,
) -> Result<CopyMessageOtpResponseDto, String> {
    tuulik_core::validate_message_id(&message_id)
        .map_err(|err| err.to_string())?;

    let bridge = state.bridge.clone();
    let sink = state.notification_sink.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let maybe_secret = bridge.get_message_otp_secret(&message_id)?;
        let Some(secret) = maybe_secret else {
            return Ok(CopyMessageOtpResponseDto {
                copied: false,
                native_notice_sent: false,
                fallback_toast_required: false,
            });
        };
        if secret.trim().is_empty() {
            drop(secret);
            return Ok(CopyMessageOtpResponseDto {
                copied: false,
                native_notice_sent: false,
                fallback_toast_required: false,
            });
        }
        sink.copy_otp_secret_to_clipboard_and_notify(secret)
    })
    .await
    .map_err(|err| format!("OTP copy task failed: {err}"))?
}

/// Phase 4B Wave 3 (`JSO-394`): probe OS-specific CLI `PATH` installation
/// status off the main GUI thread.
#[tauri::command]
pub async fn get_cli_install_status() -> Result<CliInstallStatusDto, String> {
    tauri::async_runtime::spawn_blocking(|| {
        current_cli_status_dto().map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| format!("CLI status probe failed: {err}"))?
}

/// Phase 4B Wave 3 (`JSO-394`): install or refresh the channel-isolated
/// `tuulik` CLI command into `PATH`.
#[tauri::command]
pub async fn install_cli_command() -> Result<CliInstallStatusDto, String> {
    tauri::async_runtime::spawn_blocking(|| {
        install_current_cli_dto().map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| format!("CLI install failed: {err}"))?
}

/// Phase 4B Wave 3 (`JSO-394`): uninstall the channel-isolated `tuulik` CLI
/// command from `PATH`.
#[tauri::command]
pub async fn uninstall_cli_command() -> Result<CliInstallStatusDto, String> {
    tauri::async_runtime::spawn_blocking(|| {
        uninstall_current_cli_dto().map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| format!("CLI uninstall failed: {err}"))?
}

/// Open a validated `http://`, `https://`, or `mailto:` external URL in the
/// host operating system's default browser or mail handler.
#[tauri::command]
pub async fn open_external_url(url: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        tuulik_daemon::OsBrowserOpener::default().open_external_url(&url)
    })
    .await
    .map_err(|err| format!("open external URL task failed: {err}"))?
}

/// Copy a validated external URL (`http://`, `https://`, or `mailto:`) to the
/// host OS clipboard.
#[tauri::command]
pub async fn copy_external_url(
    state: State<'_, AppState>,
    url: String,
) -> Result<(), String> {
    copy_external_url_with_state(&state, url).await
}

pub(crate) async fn copy_external_url_with_state(
    state: &AppState,
    url: String,
) -> Result<(), String> {
    let trimmed = url.trim().to_owned();
    if trimmed.is_empty()
        || trimmed.chars().any(char::is_whitespace)
        || trimmed.chars().any(char::is_control)
    {
        return Err("invalid external URL".to_owned());
    }
    let parsed = url::Url::parse(&trimmed)
        .map_err(|err| format!("invalid external URL: {err}"))?;
    if !crate::is_safe_external_link_url(&parsed) {
        return Err("external URL must use http, https, or mailto".to_owned());
    }
    let sink = state.notification_sink.clone();
    tauri::async_runtime::spawn_blocking(move || {
        sink.copy_secret_to_clipboard_concealed(zeroize::Zeroizing::new(
            trimmed,
        ))
    })
    .await
    .map_err(|err| format!("copy external URL task failed: {err}"))?
}

/// Probe host detection and installation status for supported external MCP and
/// plugin-capable AI agent tools via `ai-dock`.
#[tauri::command]
pub async fn list_mcp_integrations() -> Result<McpIntegrationsListDto, String> {
    list_mcp_clients().await
}

/// Install or update Tuulik's MCP server entry and skill bundle for an
/// external AI agent client via `ai-dock`.
#[tauri::command]
pub async fn install_mcp_integration(
    client_id: String,
) -> Result<McpIntegrationItemDto, String> {
    install_mcp_client(&client_id).await
}

/// Remove Tuulik's MCP server entry and skill bundle for an external AI agent
/// client via `ai-dock` while keeping unrelated settings intact.
#[tauri::command]
pub async fn uninstall_mcp_integration(
    client_id: String,
) -> Result<McpIntegrationItemDto, String> {
    uninstall_mcp_client(&client_id).await
}

/// Read persisted self-update preferences (`autoCheck`, `includeBeta`,
/// `skippedVersion`, `lastCheckedAtSecs`, `clientId`).
#[tauri::command]
pub async fn get_update_settings(
    state: State<'_, AppState>,
) -> Result<UpdateSettingsDto, String> {
    let bridge = state.bridge.clone();
    tauri::async_runtime::spawn_blocking(move || bridge.get_update_settings())
        .await
        .map_err(|err| format!("get_update_settings task failed: {err}"))?
}

/// Persist self-update preferences (`autoCheck`, `includeBeta`,
/// `skippedVersion`, `clearSkippedVersion`).
#[tauri::command]
pub async fn save_update_settings(
    state: State<'_, AppState>,
    auto_check: Option<bool>,
    include_beta: Option<bool>,
    skipped_version: Option<String>,
    clear_skipped_version: Option<bool>,
) -> Result<UpdateSettingsDto, String> {
    let bridge = state.bridge.clone();
    let updater = state.updater.clone();
    let req = SaveUpdateSettingsRequest {
        auto_check,
        include_beta,
        skipped_version: skipped_version.clone(),
        clear_skipped_version,
        last_checked_at_secs: None,
    };
    tauri::async_runtime::spawn_blocking(move || {
        let saved = bridge.save_update_settings(&req)?;
        if let Some(ref version) = skipped_version {
            updater.mark_version_skipped(version);
        }
        Ok(saved)
    })
    .await
    .map_err(|err| format!("save_update_settings task failed: {err}"))?
}

/// Check for desktop application updates against the signed Worker (with
/// automatic GitHub Releases fallback) and persist `lastCheckedAtSecs`.
#[tauri::command]
pub async fn check_for_updates(
    state: State<'_, AppState>,
    include_beta: Option<bool>,
    lang: Option<String>,
) -> Result<AppUpdateCheckDto, String> {
    let bridge = state.bridge.clone();
    let updater = state.updater.clone();
    let lang = lang.unwrap_or_else(|| "en".to_owned());
    tauri::async_runtime::spawn_blocking(move || {
        let settings = bridge.get_update_settings()?;
        let dto = updater.check(&settings, include_beta, &lang)?;
        let _ = bridge.save_update_settings(&touch_last_checked_request(
            current_unix_secs(),
        ));
        Ok(dto)
    })
    .await
    .map_err(|err| format!("check_for_updates task failed: {err}"))?
}

/// Stream-download and SHA-256 verify the update asset discovered by
/// `check_for_updates`, emitting throttled `tuulik://update-progress` events.
#[tauri::command]
pub async fn download_app_update(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<DownloadAppUpdateResultDto, String> {
    let updater = state.updater.clone();
    tauri::async_runtime::spawn_blocking(move || {
        updater.download_cached_update(|progress| {
            let _ = app.emit(EVENT_UPDATE_PROGRESS, progress);
        })
    })
    .await
    .map_err(|err| format!("download_app_update task failed: {err}"))?
}

/// Cancel an in-flight application update download.
#[tauri::command]
pub async fn cancel_app_update_download(
    state: State<'_, AppState>,
) -> Result<bool, String> {
    Ok(state.updater.cancel_download())
}

/// Apply the verified downloaded update package and gracefully exit when a
/// relaunch or external installer was spawned.
#[tauri::command]
pub async fn apply_app_update(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AppUpdateApplyDto, String> {
    let updater = state.updater.clone();
    let lifecycle = state.lifecycle.clone();
    let outcome = tauri::async_runtime::spawn_blocking(move || {
        updater.apply_downloaded_update()
    })
    .await
    .map_err(|err| format!("apply_app_update task failed: {err}"))??;

    let should_exit = (outcome.kind == "restartRequired"
        && outcome.spawned_relaunch)
        || outcome.kind == "installerLaunched";
    if should_exit {
        let quit = lifecycle.on_tray_quit();
        let exit_code = quit.exit_code;
        std::thread::Builder::new()
            .name("tuulik-update-exit".to_owned())
            .spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(150));
                app.exit(exit_code);
            })
            .ok();
    }
    Ok(outcome)
}

/// Persist `skippedVersion` so startup notifications stay quiet for this
/// release until a newer version ships.
#[tauri::command]
pub async fn skip_update_version(
    state: State<'_, AppState>,
    version: String,
) -> Result<UpdateSettingsDto, String> {
    let trimmed = version.trim().to_owned();
    if trimmed.is_empty() {
        return Err("version must not be empty".to_owned());
    }
    let bridge = state.bridge.clone();
    let updater = state.updater.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let saved =
            bridge.save_update_settings(&SaveUpdateSettingsRequest {
                skipped_version: Some(trimmed.clone()),
                ..SaveUpdateSettingsRequest::default()
            })?;
        updater.mark_version_skipped(&trimmed);
        Ok(saved)
    })
    .await
    .map_err(|err| format!("skip_update_version task failed: {err}"))?
}

/// Consume pending background update state or menu/tray wake flag on frontend
/// mount (preserving state across zero-WebView window destruction).
#[tauri::command]
pub async fn consume_pending_update_event(
    state: State<'_, AppState>,
) -> Result<PendingUpdateWakeDto, String> {
    Ok(state.updater.consume_pending_wake())
}
