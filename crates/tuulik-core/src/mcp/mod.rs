//! Platform-agnostic Model Context Protocol (`stdio` JSON-RPC 2.0) server,
//! shared DTOs, and atomic audit/undo primitives (`JSO-392`).

pub mod backend;
pub mod server;
pub mod storage_ops;
pub use storage_ops::AssistantDirectCleanupOutcome;
pub mod types;

pub use backend::{
    McpBackend, ServiceMcpBackend, dispatch_storage_l1_tool,
    dispatch_storage_mcp_tool, dispatch_storage_mcp_tool_with_gui,
};
pub use server::{MAX_LINE, McpServer, PROTOCOL_VERSION};
pub use types::{
    AuditLogSummaryDto, ListAuditLogsRequest, ListAuditLogsResponseDto,
    McpAnalysisStatsRequest, McpApprovalProposalDto, McpArchiveMessagesRequest,
    McpBulkCrossCategoryDeleteRequest, McpCategoryDto,
    McpCategoryWriteResponseDto, McpClassifyMessagesRequest,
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
    McpSearchMessagesResponseDto, McpToolError, McpTrashMessagesRequest,
    McpUpdateCategoryRequest, UndoAuditActionRequest,
    UndoAuditActionResponseDto, UndoAuditStatus,
};
