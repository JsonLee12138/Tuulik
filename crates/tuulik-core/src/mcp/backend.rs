//! Platform-agnostic [`McpBackend`] trait and shared tool dispatch helpers.

use std::sync::Arc;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::types::{
    McpAnalysisStatsRequest, McpArchiveMessagesRequest,
    McpBulkCrossCategoryDeleteRequest, McpClassifyMessagesRequest,
    McpCreateCategoryRequest, McpDeleteCategoryRequest,
    McpDigestSummaryRequest, McpExpungeMessagesRequest, McpGetMessageRequest,
    McpHighRiskUnsubscribeRequest, McpListAccountsResponseDto,
    McpListCategoriesResponseDto, McpListPendingApprovalsRequest,
    McpListRulesRequest, McpMarkRuleRequest, McpSearchMessagesRequest,
    McpSendEmailRequest, McpToolError, McpTrashMessagesRequest,
    McpUpdateCategoryRequest,
};
use crate::approval::lookup_mcp_tool;
use crate::cleanup::PlanCleanupRequest;
use crate::domain::{McpAccessMode, McpToolTier};
use crate::service::{TuulikService, unix_now_secs};
use crate::storage::Storage;

/// Abstract backend invoked by [`super::server::McpServer`] for all 18 MCP
/// tools.
///
/// Desktop binaries plug in `HybridMcpBackend` (IPC-First with zero-sticky
/// offline `SQLite` fallback); unit/integration tests and daemon IPC handlers plug
/// in [`ServiceMcpBackend`].
pub trait McpBackend {
    /// Configured access mode (`ReadOnly` vs `ReadWrite`).
    fn access_mode(&self) -> McpAccessMode;

    /// Execute one cataloged MCP tool by name with JSON object arguments.
    fn call_tool(
        &self,
        name: &str,
        arguments: Value,
    ) -> Result<Value, McpToolError>;
}

/// In-process [`McpBackend`] backed directly by [`TuulikService`].
#[derive(Clone, Debug)]
pub struct ServiceMcpBackend {
    service: Arc<TuulikService>,
    access_mode: McpAccessMode,
    daemon_connected: bool,
}

impl ServiceMcpBackend {
    /// Create a backend wrapping `service`.
    pub const fn new(
        service: Arc<TuulikService>,
        access_mode: McpAccessMode,
        daemon_connected: bool,
    ) -> Self {
        Self {
            service,
            access_mode,
            daemon_connected,
        }
    }
}

impl McpBackend for ServiceMcpBackend {
    fn access_mode(&self) -> McpAccessMode {
        self.access_mode
    }

    fn call_tool(
        &self,
        name: &str,
        arguments: Value,
    ) -> Result<Value, McpToolError> {
        self.service.call_mcp_tool(
            self.access_mode,
            name,
            arguments,
            self.daemon_connected,
        )
    }
}

/// Dispatch an L1 read-only MCP tool against a read-only or shared [`Storage`]
/// handle (guaranteed zero database writes).
pub fn dispatch_storage_l1_tool(
    storage: &Storage,
    name: &str,
    arguments: Value,
    now_secs: i64,
) -> Result<Value, McpToolError> {
    let spec = lookup_mcp_tool(name).ok_or_else(|| {
        McpToolError::invalid_params(format!("unknown MCP tool `{name}`"))
    })?;
    if spec.tier != McpToolTier::L1ReadOnly {
        return Err(McpToolError::read_only(name));
    }
    match name {
        "list_accounts" => {
            let accounts = storage
                .list_accounts()
                .map_err(|e| McpToolError::from_core(&e))?;
            to_json_value(&McpListAccountsResponseDto { accounts })
        }
        "list_categories" => {
            let categories = storage
                .mcp_list_categories()
                .map_err(|e| McpToolError::from_core(&e))?;
            to_json_value(&McpListCategoriesResponseDto { categories })
        }
        "search_messages" => {
            let req: McpSearchMessagesRequest = parse_args(arguments)?;
            let res = storage
                .mcp_search_messages(&req)
                .map_err(|e| McpToolError::from_core(&e))?;
            to_json_value(&res)
        }
        "get_message" => {
            let req: McpGetMessageRequest = parse_args(arguments)?;
            let detail = storage
                .mcp_get_message(&req)
                .map_err(|e| McpToolError::from_core(&e))?;
            to_json_value(&detail)
        }
        "get_digest_summary" => {
            let req: McpDigestSummaryRequest = parse_optional_args(arguments)?;
            let res = storage
                .mcp_get_digest_summary(&req, now_secs)
                .map_err(|e| McpToolError::from_core(&e))?;
            to_json_value(&res)
        }
        "list_rules" => {
            let req: McpListRulesRequest = parse_optional_args(arguments)?;
            let res = storage
                .mcp_list_rules(&req)
                .map_err(|e| McpToolError::from_core(&e))?;
            to_json_value(&res)
        }
        "get_analysis_stats" => {
            let req: McpAnalysisStatsRequest = parse_optional_args(arguments)?;
            let window_days = req.window_days.unwrap_or(30).clamp(1, 365);
            let res = storage
                .get_analysis_stats(window_days, now_secs)
                .map_err(|e| McpToolError::from_core(&e))?;
            to_json_value(&res)
        }
        "plan_cleanup" => {
            let req: PlanCleanupRequest = parse_args(arguments)?;
            let res = storage
                .plan_cleanup(&req, now_secs)
                .map_err(|e| McpToolError::from_core(&e))?;
            to_json_value(&res)
        }
        "list_pending_approvals" => {
            let req: McpListPendingApprovalsRequest =
                parse_optional_args(arguments)?;
            let res = storage
                .mcp_list_pending_approvals(&req, now_secs)
                .map_err(|e| McpToolError::from_core(&e))?;
            to_json_value(&res)
        }
        _ => Err(McpToolError::invalid_params(format!(
            "unsupported L1 tool `{name}`"
        ))),
    }
}

/// Dispatch any L1, L2, or L3 MCP tool against a read-write [`Storage`] handle,
/// enforcing `--read-only` fail-closed guards.
pub fn dispatch_storage_mcp_tool(
    storage: &mut Storage,
    access_mode: McpAccessMode,
    name: &str,
    arguments: Value,
    daemon_connected: bool,
    now_secs: Option<i64>,
) -> Result<Value, McpToolError> {
    dispatch_storage_mcp_tool_with_gui(
        storage,
        access_mode,
        name,
        arguments,
        daemon_connected,
        false,
        now_secs,
    )
}

/// Dispatch any L1, L2, or L3 MCP tool against a read-write [`Storage`] handle
/// with explicit GUI session availability for controlled
/// `urgentInteractive = true` evaluation (`JSO-393`).
pub fn dispatch_storage_mcp_tool_with_gui(
    storage: &mut Storage,
    access_mode: McpAccessMode,
    name: &str,
    arguments: Value,
    daemon_connected: bool,
    gui_session_available: bool,
    now_secs: Option<i64>,
) -> Result<Value, McpToolError> {
    let ts = now_secs.unwrap_or_else(unix_now_secs);
    let spec = lookup_mcp_tool(name).ok_or_else(|| {
        McpToolError::invalid_params(format!("unknown MCP tool `{name}`"))
    })?;

    if spec.tier == McpToolTier::L1ReadOnly {
        if access_mode == McpAccessMode::ReadWrite
            && name == "list_pending_approvals"
        {
            let _ = storage
                .expire_stale_approvals(ts)
                .map_err(|e| McpToolError::from_core(&e))?;
        }
        return dispatch_storage_l1_tool(storage, name, arguments, ts);
    }

    if access_mode == McpAccessMode::ReadOnly {
        return Err(McpToolError::read_only(name));
    }

    match name {
        // L2 Reversible Write Tools
        "create_category" => {
            let req: McpCreateCategoryRequest = parse_args(arguments)?;
            let res = storage
                .mcp_create_category(&req, ts)
                .map_err(|e| McpToolError::from_core(&e))?;
            to_json_value(&res)
        }
        "classify_messages" => {
            let req: McpClassifyMessagesRequest = parse_args(arguments)?;
            let res = storage
                .mcp_classify_messages(&req, ts)
                .map_err(|e| McpToolError::from_core(&e))?;
            to_json_value(&res)
        }
        "mark_rule" => {
            let req: McpMarkRuleRequest = parse_args(arguments)?;
            let res = storage
                .mcp_mark_rule(&req, ts)
                .map_err(|e| McpToolError::from_core(&e))?;
            to_json_value(&res)
        }
        "archive_messages" => {
            let req: McpArchiveMessagesRequest = parse_args(arguments)?;
            let res = storage
                .mcp_archive_messages(&req, daemon_connected, ts)
                .map_err(|e| McpToolError::from_core(&e))?;
            to_json_value(&res)
        }
        "trash_messages" => {
            let req: McpTrashMessagesRequest = parse_args(arguments)?;
            let res = storage
                .mcp_trash_messages_with_gui(
                    &req,
                    daemon_connected,
                    gui_session_available,
                    ts,
                )
                .map_err(|e| McpToolError::from_core(&e))?;
            to_json_value(&res)
        }
        // L3 High-Risk / Human-Confirmation Tools
        "update_category" => {
            let req: McpUpdateCategoryRequest = parse_args(arguments)?;
            let res = storage
                .mcp_queue_l3_update_category_with_gui(
                    &req,
                    gui_session_available,
                    ts,
                )
                .map_err(|e| McpToolError::from_core(&e))?;
            to_json_value(&res)
        }
        "delete_category" => {
            let req: McpDeleteCategoryRequest = parse_args(arguments)?;
            let res = storage
                .mcp_queue_l3_delete_category_with_gui(
                    &req,
                    gui_session_available,
                    ts,
                )
                .map_err(|e| McpToolError::from_core(&e))?;
            to_json_value(&res)
        }
        "expunge_messages" => {
            let req: McpExpungeMessagesRequest = parse_args(arguments)?;
            let res = storage
                .mcp_queue_l3_expunge_with_gui(&req, gui_session_available, ts)
                .map_err(|e| McpToolError::from_core(&e))?;
            to_json_value(&res)
        }
        "bulk_cross_category_delete" => {
            let req: McpBulkCrossCategoryDeleteRequest = parse_args(arguments)?;
            let res = storage
                .mcp_queue_l3_bulk_delete_with_gui(
                    &req,
                    gui_session_available,
                    ts,
                )
                .map_err(|e| McpToolError::from_core(&e))?;
            to_json_value(&res)
        }
        "high_risk_unsubscribe" => {
            let req: McpHighRiskUnsubscribeRequest = parse_args(arguments)?;
            let res = storage
                .mcp_queue_l3_unsubscribe_with_gui(
                    &req,
                    gui_session_available,
                    ts,
                )
                .map_err(|e| McpToolError::from_core(&e))?;
            to_json_value(&res)
        }
        "send_email" => {
            let req: McpSendEmailRequest = parse_args(arguments)?;
            let res = storage
                .mcp_queue_l3_send_email_with_gui(
                    &req,
                    gui_session_available,
                    ts,
                )
                .map_err(|e| McpToolError::from_core(&e))?;
            to_json_value(&res)
        }
        _ => Err(McpToolError::invalid_params(format!(
            "unsupported MCP tool `{name}`"
        ))),
    }
}

fn parse_args<T: DeserializeOwned>(value: Value) -> Result<T, McpToolError> {
    let normalized = if value.is_null() {
        Value::Object(serde_json::Map::new())
    } else {
        value
    };
    serde_json::from_value(normalized).map_err(|err| {
        McpToolError::invalid_params(format!("invalid tool arguments: {err}"))
    })
}

fn parse_optional_args<T: DeserializeOwned + Default>(
    value: Value,
) -> Result<T, McpToolError> {
    if value.is_null() {
        return Ok(T::default());
    }
    serde_json::from_value(value).map_err(|err| {
        McpToolError::invalid_params(format!("invalid tool arguments: {err}"))
    })
}

fn to_json_value<T: Serialize>(dto: &T) -> Result<Value, McpToolError> {
    serde_json::to_value(dto)
        .map_err(|err| McpToolError::internal(err.to_string()))
}
