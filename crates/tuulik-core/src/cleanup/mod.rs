//! Safe cleanup guard (dry-run planning + starred/whitelist protection),
//! idempotent remote `mutation_queue` outbox, batched approval execution, and
//! full `audit_logs` recording (`JSO-390`).

pub mod approval_exec;
pub mod audit;
pub mod dto;
pub mod guard;
pub mod outbox;

pub use self::approval_exec::{PreparedMcpSendEmail, PreparedMcpUnsubscribe};
pub use self::dto::{
    BatchApprovalItemResultDto, BatchApprovalResultStatus, CleanupAction,
    CleanupExecutionStatus, CleanupMessageErrorDto, CleanupPlanDto,
    CleanupScope, CleanupSenderCountDto, ExecuteCleanupRequest,
    ExecuteCleanupResponseDto, MessageUnsubscribeInfo, MutationAction,
    MutationQueueItem, MutationStatus, NewWhitelistEntry, PlanCleanupRequest,
    ResolveApprovalBatchRequest, ResolveApprovalBatchResponseDto,
    UnsubscribeMethod, UnsubscribeSenderRequest, UnsubscribeSenderResponseDto,
    UnsubscribeStatus, WhitelistEntryDto, WhitelistMatchType,
};
pub use self::guard::{MessageProtectionCheck, is_sender_whitelisted};
pub use self::outbox::{
    DEFAULT_MUTATION_MAX_RETRIES, McpHighRiskUnsubscribePayload,
    McpSendEmailApprovalPayload, NewMutationBatch,
    compute_mutation_backoff_secs, compute_mutation_idempotency_key,
};
