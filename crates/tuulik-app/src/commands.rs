//! Thin async Tauri v2 command handlers forwarding directly to `tuulik-daemon`
//! over Local IPC.
//!
//! Strictly follows ADR-001: zero business logic, SQL, credential encryption,
//! IMAP, or AI routing lives in `tuulik-app`. Every command offloads blocking
//! IPC I/O and cold-start backoff onto `tauri::async_runtime::spawn_blocking`
//! so the GUI main event loop is never blocked.

use std::sync::Arc;

use tauri::State;
use tuulik_core::{
    AccountSummaryDto, AiEngineConfigDto, AiRoutingStatusDto, AiSlotKind,
    ApprovalProposalSummaryDto, AuthMode, AutostartStatusDto,
    CategorySummaryDto, CreateAccountRequest, CredentialKind,
    CredentialSummaryDto, DaemonStatusDto, DecisionSlotConfigDto,
    DeleteCredentialResponse, DeleteRuleResponseDto, GenerativeSlotConfigDto,
    ListMessagesRequest, MarkMessageReadResponseDto, MarkMessageTriageRequest,
    MarkMessageTriageResponseDto, MessageDetailDto, MessageListResponseDto,
    MessageSearchHitDto, NotificationPolicyDto, ProbeAiSlotRequest,
    ProbeAiSlotResponseDto, ProviderDetectionDto, RulesListResponseDto,
    SaveCredentialRequest, SearchMessagesRequest, TraySyncSummaryDto,
    TriageMarkScope, TriggerSyncResponseDto, Urgency,
};

use crate::ipc_client::DaemonBridge;
use crate::lifecycle::WindowLifecycleController;

/// Shared application state managed by Tauri.
#[derive(Clone, Debug)]
pub struct AppState {
    pub bridge: Arc<dyn DaemonBridge>,
    pub lifecycle: Arc<WindowLifecycleController>,
}

impl AppState {
    pub fn new(bridge: Arc<dyn DaemonBridge>) -> Self {
        Self::with_lifecycle(
            bridge,
            Arc::new(WindowLifecycleController::default()),
        )
    }

    pub const fn with_lifecycle(
        bridge: Arc<dyn DaemonBridge>,
        lifecycle: Arc<WindowLifecycleController>,
    ) -> Self {
        Self { bridge, lifecycle }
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
    ) -> Result<ProviderDetectionDto, String> {
        self.bridge.detect_mail_provider(email)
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

/// Phase 2 Contract #1: `detect_mail_provider`.
///
/// Matches frontend `invoke('detect_mail_provider', { email })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn detect_mail_provider(
    state: State<'_, AppState>,
    email: String,
) -> Result<ProviderDetectionDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.detect_mail_provider(&email)).await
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
/// Matches frontend `invoke('trigger_account_sync', { accountId? })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn trigger_account_sync(
    state: State<'_, AppState>,
    account_id: Option<String>,
) -> Result<TriggerSyncResponseDto, String> {
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| {
        b.trigger_account_sync(account_id.as_deref())
    })
    .await
}

/// Phase 2 Contract #4: `list_messages`.
///
/// Matches frontend `invoke('list_messages', { accountId?, categoryId?,
/// unreadOnly?, limit?, offset? })`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command macro injects arguments and tauri::State by value"
)]
pub async fn list_messages(
    state: State<'_, AppState>,
    account_id: Option<String>,
    category_id: Option<String>,
    unread_only: Option<bool>,
    limit: Option<u32>,
    offset: Option<u32>,
) -> Result<MessageListResponseDto, String> {
    let request = ListMessagesRequest {
        account_id,
        category_id,
        unread_only,
        limit,
        offset,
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
) -> Result<NotificationPolicyDto, String> {
    let policy = NotificationPolicyDto {
        digest_interval_minutes,
        digest_fixed_times,
        quiet_hours_enabled,
        quiet_hours_start,
        quiet_hours_end,
        otp_bypass_quiet_hours,
        otp_bypass_silent,
    };
    let bridge = state.bridge.clone();
    run_blocking_ipc(bridge, move |b| b.save_notification_policy(&policy)).await
}
