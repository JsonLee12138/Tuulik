//! Pure-trait platform adapter abstractions (`PlatformAdapters`).
//!
//! `tuulik-core` intentionally defines only traits and plain data structs so
//! desktop (`tuulik-daemon` / `tuulik-app`) and future mobile (Flutter via
//! `flutter_rust_bridge` / `UniFFI`) supply platform-specific implementations
//! without leaking OS or GUI dependencies into the core crate.

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::domain::Urgency;
use crate::dto::{
    ApprovalDecisionDto, ApprovalProposalSummaryDto, AutostartStatusDto,
};
use crate::error::CoreError;

/// Delivery mode for Wind Chime (`风铃`) digest batches (`JSO-442`).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum DigestDeliveryMode {
    #[default]
    NativeThreadStack,
    SingleSummaryCard,
}

impl DigestDeliveryMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NativeThreadStack => "nativeThreadStack",
            Self::SingleSummaryCard => "singleSummaryCard",
        }
    }

    pub fn from_db(raw: &str) -> Option<Self> {
        match raw {
            "nativeThreadStack" | "native_thread_stack" => {
                Some(Self::NativeThreadStack)
            }
            "singleSummaryCard" | "single_summary_card" => {
                Some(Self::SingleSummaryCard)
            }
            _ => None,
        }
    }
}

/// Deep-link target kind carried by a desktop notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NotificationTargetKind {
    Message,
    Digest,
    Account,
}

/// Action intent triggered when activating or interacting with a notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NotificationActionIntent {
    OpenMessage,
    OpenQuickReply,
    OpenDigestBatch,
    RetryFailedReply,
    ReauthorizeAccount,
}

/// Deep-link navigation target attached to [`NotificationPayload`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationTarget {
    pub kind: NotificationTargetKind,
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub folder_role: Option<String>,
    #[serde(default)]
    pub category_id: Option<String>,
    #[serde(default)]
    pub message_id: Option<String>,
    #[serde(default)]
    pub action_intent: Option<NotificationActionIntent>,
    #[serde(default)]
    pub digest_batch_id: Option<String>,
    #[serde(default)]
    pub failed_reply_id: Option<String>,
}

/// Payload sent to [`NotificationSink`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationPayload {
    pub title: String,
    pub body: String,
    pub urgency: Urgency,
    pub otp_code: Option<String>,
    #[serde(default)]
    pub target: Option<NotificationTarget>,
    #[serde(default)]
    pub thread_group_id: Option<String>,
    #[serde(default)]
    pub silent_delivery: bool,
    #[serde(default)]
    pub reply_capable: bool,
    #[serde(default)]
    pub digest_batch_id: Option<String>,
}

/// Aggregated digest batch payload dispatched through [`NotificationSink::send_digest_batch`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DigestBatchPayload {
    pub batch_id: String,
    pub delivery_mode: DigestDeliveryMode,
    pub max_native_stack: usize,
    pub summary: NotificationPayload,
    pub items: Vec<NotificationPayload>,
}

/// Periodic or delayed background work descriptor for [`BackgroundScheduler`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledTask {
    pub task_id: String,
    pub description: String,
    pub interval_secs: u64,
}

/// Challenge presented by [`OsAuthVerifier`] prior to destructive actions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OsAuthChallenge {
    pub title: String,
    pub reason: String,
    pub affected_count: u32,
}

/// Secure platform keychain/keystore holding only the single 32-byte root
/// secret used by [`crate::credentials::LazyCredentialStore`].
pub trait KeyStore: Send + Sync {
    fn get_or_create_root_secret(
        &self,
    ) -> Result<Zeroizing<[u8; 32]>, CoreError>;
}

/// Platform-native notification dispatcher (OS notifications / mobile push).
pub trait NotificationSink: Send + Sync {
    fn send(&self, payload: &NotificationPayload) -> Result<(), CoreError>;

    /// Dispatch a digest batch according to the configured [`DigestDeliveryMode`].
    fn send_digest_batch(
        &self,
        batch: &DigestBatchPayload,
    ) -> Result<(), CoreError> {
        self.send(&batch.summary)
    }
}

/// Interactive confirmation UI for batched Mark-and-Review approvals.
pub trait ApprovalPrompter: Send + Sync {
    fn prompt_batch_review(
        &self,
        proposals: &[ApprovalProposalSummaryDto],
    ) -> Result<Vec<ApprovalDecisionDto>, CoreError>;

    /// Report whether an interactive desktop GUI session is available for
    /// batched or urgent approval review prompts.
    fn has_gui_session(&self) -> bool {
        false
    }
}

/// OS autostart registration (`launchd` / `systemd --user` / `HKCU Run`).
pub trait AutostartManager: Send + Sync {
    fn is_enabled(&self) -> Result<bool, CoreError>;
    fn set_enabled(&self, enabled: bool) -> Result<(), CoreError>;

    /// Return rich platform autostart status metadata for IPC & settings UI.
    fn status_detail(&self) -> Result<AutostartStatusDto, CoreError> {
        Ok(AutostartStatusDto {
            enabled: self.is_enabled()?,
            supported: false,
            platform: "unknown".to_owned(),
            method: "none".to_owned(),
            target: String::new(),
            requires_approval: false,
        })
    }
}

/// Platform background task scheduler (desktop daemon timer / mobile OS fetch).
pub trait BackgroundScheduler: Send + Sync {
    fn schedule(&self, task: &ScheduledTask) -> Result<(), CoreError>;
    fn cancel(&self, task_id: &str) -> Result<(), CoreError>;
}

/// OS-native biometric or password authentication (Touch ID / Polkit / Hello).
pub trait OsAuthVerifier: Send + Sync {
    fn verify(&self, challenge: &OsAuthChallenge) -> Result<bool, CoreError>;
}

/// Bundle of all six platform adapter trait objects injected into
/// [`crate::service::TuulikService`].
#[derive(Clone)]
pub struct PlatformAdapters {
    pub key_store: Arc<dyn KeyStore>,
    pub notification_sink: Arc<dyn NotificationSink>,
    pub approval_prompter: Arc<dyn ApprovalPrompter>,
    pub autostart_manager: Arc<dyn AutostartManager>,
    pub background_scheduler: Arc<dyn BackgroundScheduler>,
    pub os_auth_verifier: Arc<dyn OsAuthVerifier>,
}

impl fmt::Debug for PlatformAdapters {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PlatformAdapters").finish_non_exhaustive()
    }
}

/// Safe fail-closed default adapters for headless tests and non-interactive
/// bootstrap.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopPlatformAdapter;

impl KeyStore for NoopPlatformAdapter {
    fn get_or_create_root_secret(
        &self,
    ) -> Result<Zeroizing<[u8; 32]>, CoreError> {
        Err(CoreError::Adapter(
            "no platform KeyStore configured".to_owned(),
        ))
    }
}

impl NotificationSink for NoopPlatformAdapter {
    fn send(&self, _payload: &NotificationPayload) -> Result<(), CoreError> {
        Ok(())
    }
}

impl ApprovalPrompter for NoopPlatformAdapter {
    fn prompt_batch_review(
        &self,
        _proposals: &[ApprovalProposalSummaryDto],
    ) -> Result<Vec<ApprovalDecisionDto>, CoreError> {
        // Fail-closed when no interactive UI session is attached.
        Err(CoreError::PermissionDenied(
            "no interactive approval UI session available".to_owned(),
        ))
    }
}

impl AutostartManager for NoopPlatformAdapter {
    fn is_enabled(&self) -> Result<bool, CoreError> {
        Ok(false)
    }

    fn set_enabled(&self, _enabled: bool) -> Result<(), CoreError> {
        Ok(())
    }
}

impl BackgroundScheduler for NoopPlatformAdapter {
    fn schedule(&self, _task: &ScheduledTask) -> Result<(), CoreError> {
        Ok(())
    }

    fn cancel(&self, _task_id: &str) -> Result<(), CoreError> {
        Ok(())
    }
}

impl OsAuthVerifier for NoopPlatformAdapter {
    fn verify(&self, _challenge: &OsAuthChallenge) -> Result<bool, CoreError> {
        // Fail-closed: unverified by default.
        Ok(false)
    }
}

impl PlatformAdapters {
    /// Construct a fail-closed headless adapter bundle suitable for unit tests
    /// or safe bootstrap before OS adapters are wired.
    pub fn headless_default() -> Self {
        let noop = Arc::new(NoopPlatformAdapter);
        Self {
            key_store: noop.clone(),
            notification_sink: noop.clone(),
            approval_prompter: noop.clone(),
            autostart_manager: noop.clone(),
            background_scheduler: noop.clone(),
            os_auth_verifier: noop,
        }
    }
}
