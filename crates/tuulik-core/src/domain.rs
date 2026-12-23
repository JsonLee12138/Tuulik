//! Platform-agnostic domain types shared across desktop and future mobile
//! targets.

use serde::{Deserialize, Serialize};

/// Wind-chime notification urgency level decoupled from mail category.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Urgency {
    Instant,
    Digest,
    Silent,
}

impl Urgency {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Instant => "instant",
            Self::Digest => "digest",
            Self::Silent => "silent",
        }
    }

    pub fn from_db(value: &str) -> Option<Self> {
        match value {
            "instant" => Some(Self::Instant),
            "digest" => Some(Self::Digest),
            "silent" => Some(Self::Silent),
            _ => None,
        }
    }
}

/// Sync health state for a configured email account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SyncStatus {
    Idle,
    Syncing,
    Error,
    AuthExpired,
}

impl SyncStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Syncing => "syncing",
            Self::Error => "error",
            Self::AuthExpired => "auth_expired",
        }
    }

    pub fn from_db(value: &str) -> Option<Self> {
        match value {
            "idle" => Some(Self::Idle),
            "syncing" => Some(Self::Syncing),
            "error" => Some(Self::Error),
            "auth_expired" => Some(Self::AuthExpired),
            _ => None,
        }
    }
}

/// Authentication mechanism for a mail account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AuthMode {
    Oauth2Pkce,
    AppPassword,
    BasicTls,
}

impl AuthMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Oauth2Pkce => "oauth2_pkce",
            Self::AppPassword => "app_password",
            Self::BasicTls => "basic_tls",
        }
    }

    pub fn from_db(value: &str) -> Option<Self> {
        match value {
            "oauth2_pkce" => Some(Self::Oauth2Pkce),
            "app_password" => Some(Self::AppPassword),
            "basic_tls" => Some(Self::BasicTls),
            _ => None,
        }
    }
}

/// Geographic/compatibility classification for an email provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProviderRegion {
    Overseas,
    China,
    Custom,
}

/// Provenance of a message triage decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TriageSource {
    UserMark,
    L0Rule,
    L1Decision,
    L2Llm,
    Fallback,
}

impl TriageSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UserMark => "user_mark",
            Self::L0Rule => "l0_rule",
            Self::L1Decision => "l1_decision",
            Self::L2Llm => "l2_llm",
            Self::Fallback => "fallback",
        }
    }

    pub fn from_db(value: &str) -> Option<Self> {
        match value {
            "user_mark" => Some(Self::UserMark),
            "l0_rule" => Some(Self::L0Rule),
            "l1_decision" => Some(Self::L1Decision),
            "l2_llm" => Some(Self::L2Llm),
            "fallback" => Some(Self::Fallback),
            _ => None,
        }
    }
}

/// Matching strategy for an L0 deterministic rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RuleMatchType {
    Sender,
    Domain,
    ListId,
    Header,
    SubjectPattern,
    SubjectKeyword,
}

impl RuleMatchType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sender => "sender",
            Self::Domain => "domain",
            Self::ListId => "list_id",
            Self::Header => "header",
            Self::SubjectPattern => "subject_pattern",
            Self::SubjectKeyword => "subject_keyword",
        }
    }

    pub fn from_db(value: &str) -> Option<Self> {
        match value {
            "sender" => Some(Self::Sender),
            "domain" => Some(Self::Domain),
            "list_id" | "listId" => Some(Self::ListId),
            "header" => Some(Self::Header),
            "subject_pattern" | "subjectPattern" => Some(Self::SubjectPattern),
            "subject_keyword" | "subjectKeyword" => Some(Self::SubjectKeyword),
            _ => None,
        }
    }
}

/// Origin of an L0 rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RuleSource {
    User,
    UserMark,
    DailyDistill,
    WeeklyDistill,
    MonthlyDistill,
    McpClient,
}

impl RuleSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::UserMark => "user_mark",
            Self::DailyDistill => "daily_distill",
            Self::WeeklyDistill => "weekly_distill",
            Self::MonthlyDistill => "monthly_distill",
            Self::McpClient => "mcp_client",
        }
    }

    pub fn from_db(value: &str) -> Option<Self> {
        match value {
            "user" => Some(Self::User),
            "user_mark" | "userMark" => Some(Self::UserMark),
            "daily_distill" | "dailyDistill" => Some(Self::DailyDistill),
            "weekly_distill" | "weeklyDistill" => Some(Self::WeeklyDistill),
            "monthly_distill" | "monthlyDistill" => Some(Self::MonthlyDistill),
            "mcp_client" | "mcpClient" => Some(Self::McpClient),
            _ => None,
        }
    }
}

/// Cadence tier for periodic rule distillation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DistillationTier {
    Daily,
    Weekly,
    Monthly,
}

impl DistillationTier {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Daily => "daily",
            Self::Weekly => "weekly",
            Self::Monthly => "monthly",
        }
    }

    pub fn from_db(value: &str) -> Option<Self> {
        match value {
            "daily" => Some(Self::Daily),
            "weekly" => Some(Self::Weekly),
            "monthly" => Some(Self::Monthly),
            _ => None,
        }
    }
}

/// Lifecycle state of a distillation run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DistillationStatus {
    Running,
    Completed,
    Failed,
}

impl DistillationStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
        }
    }

    pub fn from_db(value: &str) -> Option<Self> {
        match value {
            "running" => Some(Self::Running),
            "completed" => Some(Self::Completed),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

/// High-risk proposal category stored in `approval_queue` (ADR-002).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ApprovalKind {
    ExpungeMessages,
    BulkCrossCategoryDelete,
    HighRiskUnsubscribe,
    HighRiskRuleChange,
    UpdateCategory,
    DeleteCategory,
    SendEmail,
}

impl ApprovalKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ExpungeMessages => "expunge_messages",
            Self::BulkCrossCategoryDelete => "bulk_cross_category_delete",
            Self::HighRiskUnsubscribe => "high_risk_unsubscribe",
            Self::HighRiskRuleChange => "high_risk_rule_change",
            Self::UpdateCategory => "update_category",
            Self::DeleteCategory => "delete_category",
            Self::SendEmail => "send_email",
        }
    }

    pub fn from_db(value: &str) -> Option<Self> {
        match value {
            "expunge_messages" => Some(Self::ExpungeMessages),
            "bulk_cross_category_delete" => Some(Self::BulkCrossCategoryDelete),
            "high_risk_unsubscribe" => Some(Self::HighRiskUnsubscribe),
            "high_risk_rule_change" => Some(Self::HighRiskRuleChange),
            "update_category" => Some(Self::UpdateCategory),
            "delete_category" => Some(Self::DeleteCategory),
            "send_email" => Some(Self::SendEmail),
            _ => None,
        }
    }

    /// All approval queue items settle upon explicit human click confirmation
    /// inside the desktop UI without prompting for an OS password or Touch ID.
    pub const fn requires_os_auth(self) -> bool {
        false
    }
}

/// Origin of an approval proposal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ApprovalSource {
    McpClient,
    DaemonDistill,
    BulkCleanup,
    UserWorkflow,
}

impl ApprovalSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::McpClient => "mcp_client",
            Self::DaemonDistill => "daemon_distill",
            Self::BulkCleanup => "bulk_cleanup",
            Self::UserWorkflow => "user_workflow",
        }
    }

    pub fn from_db(value: &str) -> Option<Self> {
        match value {
            "mcp_client" => Some(Self::McpClient),
            "daemon_distill" => Some(Self::DaemonDistill),
            "bulk_cleanup" => Some(Self::BulkCleanup),
            "user_workflow" => Some(Self::UserWorkflow),
            _ => None,
        }
    }
}

/// Lifecycle state of an entry in `approval_queue`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ApprovalStatus {
    PendingBatchReview,
    Approved,
    Executed,
    Rejected,
    Expired,
}

impl ApprovalStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PendingBatchReview => "pending_batch_review",
            Self::Approved => "approved",
            Self::Executed => "executed",
            Self::Rejected => "rejected",
            Self::Expired => "expired",
        }
    }

    pub fn from_db(value: &str) -> Option<Self> {
        match value {
            "pending_batch_review" => Some(Self::PendingBatchReview),
            "approved" => Some(Self::Approved),
            "executed" => Some(Self::Executed),
            "rejected" => Some(Self::Rejected),
            "expired" => Some(Self::Expired),
            _ => None,
        }
    }
}

/// Runtime access mode for `tuulik mcp [--read-only]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum McpAccessMode {
    ReadOnly,
    ReadWrite,
}

/// Three-tier MCP tool permission taxonomy defined in ADR-002.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum McpToolTier {
    /// Always allowed, zero write side effects.
    L1ReadOnly,
    /// Classification and reversible organization; disabled under `--read-only`,
    /// always audited.
    L2ReversibleWrite,
    /// High-risk irreversible action; queued in `approval_queue` for batched
    /// review and Fail-Closed OS authentication.
    L3HighRiskApproval,
}

/// Category of an encrypted credential managed via the Day-2 Credentials
/// Contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CredentialKind {
    MailPassword,
    MailOauthToken,
    AiApiKey,
    Custom,
}

impl CredentialKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MailPassword => "mail_password",
            Self::MailOauthToken => "mail_oauth_token",
            Self::AiApiKey => "ai_api_key",
            Self::Custom => "custom",
        }
    }

    pub fn from_db(value: &str) -> Option<Self> {
        match value {
            "mail_password" => Some(Self::MailPassword),
            "mail_oauth_token" => Some(Self::MailOauthToken),
            "ai_api_key" => Some(Self::AiApiKey),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }

    /// Logical namespace inside [`crate::credentials::LazyCredentialStore`].
    pub const fn service_namespace(self) -> &'static str {
        match self {
            Self::MailPassword | Self::MailOauthToken => {
                crate::credentials::MAIL_CREDENTIAL_SERVICE
            }
            Self::AiApiKey => crate::credentials::AI_CREDENTIAL_SERVICE,
            Self::Custom => crate::credentials::CUSTOM_CREDENTIAL_SERVICE,
        }
    }
}

/// Canonical mailbox folder role shared across storage, sync, and IPC DTOs.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum FolderRole {
    #[default]
    Inbox,
    Sent,
    Drafts,
    Trash,
    Spam,
    Archive,
}

impl FolderRole {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Inbox => "inbox",
            Self::Sent => "sent",
            Self::Drafts => "drafts",
            Self::Trash => "trash",
            Self::Spam => "spam",
            Self::Archive => "archive",
        }
    }

    pub fn from_db(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "inbox" => Some(Self::Inbox),
            "sent" => Some(Self::Sent),
            "drafts" => Some(Self::Drafts),
            "trash" => Some(Self::Trash),
            "spam" => Some(Self::Spam),
            "archive" => Some(Self::Archive),
            _ => None,
        }
    }
}

/// Classified synchronization error category for notification cooldowns and
/// user-facing error sanitization (ADR-001).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum SyncErrorKind {
    Timeout,
    AuthExpired,
    TlsOrNetwork,
    ProtocolOrServer,
    #[default]
    Unknown,
}

impl SyncErrorKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Timeout => "timeout",
            Self::AuthExpired => "auth_expired",
            Self::TlsOrNetwork => "tls_or_network",
            Self::ProtocolOrServer => "protocol_or_server",
            Self::Unknown => "unknown",
        }
    }
}
