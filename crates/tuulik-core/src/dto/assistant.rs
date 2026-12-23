//! Bottom-right AI assistant threads, structured Orca trace blocks,
//! streaming event payloads, and A2UI v1.0 surface action DTOs.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Role for a persisted assistant conversation message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AssistantMessageRole {
    User,
    Assistant,
}

impl AssistantMessageRole {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Assistant => "assistant",
        }
    }

    pub fn from_db(raw: &str) -> Option<Self> {
        match raw.trim() {
            "user" => Some(Self::User),
            "assistant" => Some(Self::Assistant),
            _ => None,
        }
    }
}

/// Turn lifecycle status for an assistant message.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum AssistantTurnStatus {
    Running,
    #[default]
    Completed,
    Cancelled,
    Error,
}

impl AssistantTurnStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Cancelled => "cancelled",
            Self::Error => "error",
        }
    }

    pub fn from_db(raw: &str) -> Option<Self> {
        match raw.trim() {
            "running" => Some(Self::Running),
            "completed" => Some(Self::Completed),
            "cancelled" => Some(Self::Cancelled),
            "error" => Some(Self::Error),
            _ => None,
        }
    }
}

/// Tool call lifecycle state inside an assistant trace block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AssistantToolStatus {
    Running,
    Completed,
    Error,
}

/// Persisted execution state for an interactive A2UI v1.0 surface embedded in
/// an assistant message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct A2uiSurfaceActionStateDto {
    pub action_name: String,
    pub status: String,
    pub message: String,
    #[serde(default)]
    pub undo_token: Option<String>,
    #[serde(default)]
    pub approval_id: Option<String>,
    #[serde(default)]
    pub undone: bool,
    #[serde(with = "crate::dto::rfc3339_unix_secs")]
    pub executed_at: i64,
}

/// Structured ordered block rendered inside an assistant turn (Orca model).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AssistantBlockDto {
    Thinking {
        id: String,
        text: String,
        #[serde(default)]
        running: bool,
    },
    ToolCall {
        #[serde(rename = "toolCallId")]
        tool_call_id: String,
        name: String,
        title: String,
        status: AssistantToolStatus,
        #[serde(default)]
        summary: Option<String>,
        #[serde(default, rename = "undoToken")]
        undo_token: Option<String>,
    },
    Text {
        id: String,
        text: String,
    },
    A2uiSurface {
        #[serde(rename = "surfaceId")]
        surface_id: String,
        messages: Vec<Value>,
        #[serde(
            default,
            rename = "actionState",
            skip_serializing_if = "Option::is_none"
        )]
        action_state: Option<A2uiSurfaceActionStateDto>,
    },
}

/// Dynamic workspace context snapshot optionally attached to a user turn.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantContextSnapshotDto {
    #[serde(default)]
    pub active_folder: Option<String>,
    #[serde(default)]
    pub active_category_id: Option<String>,
    #[serde(default)]
    pub search_query: Option<String>,
    #[serde(default)]
    pub message_id: Option<String>,
    #[serde(default)]
    pub thread_id: Option<String>,
    #[serde(default)]
    pub subject: Option<String>,
}

/// Summary row for `list_assistant_threads`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantThreadSummaryDto {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub bound_message_id: Option<String>,
    #[serde(default)]
    pub bound_thread_id: Option<String>,
    #[serde(with = "crate::dto::rfc3339_unix_secs")]
    pub created_at: i64,
    #[serde(with = "crate::dto::rfc3339_unix_secs")]
    pub updated_at: i64,
}

/// Persisted message inside an assistant thread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantMessageDto {
    pub id: String,
    pub thread_id: String,
    pub role: AssistantMessageRole,
    pub content_text: String,
    #[serde(default)]
    pub blocks: Vec<AssistantBlockDto>,
    pub status: AssistantTurnStatus,
    #[serde(default)]
    pub context_snapshot: Option<AssistantContextSnapshotDto>,
    #[serde(default)]
    pub error_message: Option<String>,
    #[serde(with = "crate::dto::rfc3339_unix_secs")]
    pub created_at: i64,
}

/// Full assistant thread detail returned by `get_assistant_thread`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantThreadDetailDto {
    pub thread: AssistantThreadSummaryDto,
    pub messages: Vec<AssistantMessageDto>,
}

/// Request payload for `list_assistant_threads`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListAssistantThreadsRequest {
    #[serde(default)]
    pub limit: Option<u32>,
}

/// Request payload for `get_assistant_thread`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetAssistantThreadRequest {
    pub thread_id: String,
}

/// Request payload for `create_assistant_thread`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateAssistantThreadRequest {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub bound_message_id: Option<String>,
    #[serde(default)]
    pub bound_thread_id: Option<String>,
}

/// Request payload for `delete_assistant_thread`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteAssistantThreadRequest {
    pub thread_id: String,
}

/// Response payload for `delete_assistant_thread`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteAssistantThreadResponseDto {
    pub deleted: bool,
}

/// Request payload for `revert_assistant_message`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RevertAssistantMessageRequest {
    pub thread_id: String,
    pub message_id: String,
}

/// Response payload for `revert_assistant_message`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RevertAssistantMessageResponseDto {
    pub thread_id: String,
    pub reverted_count: usize,
    pub restored_prompt: String,
    pub messages: Vec<AssistantMessageDto>,
}

/// Request payload for `send_assistant_message`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendAssistantMessageRequest {
    #[serde(default)]
    pub thread_id: Option<String>,
    pub prompt: String,
    #[serde(default = "default_true")]
    pub attach_current_context: bool,
    #[serde(default)]
    pub context_snapshot: Option<AssistantContextSnapshotDto>,
}

const fn default_true() -> bool {
    true
}

/// Response payload for `send_assistant_message`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendAssistantMessageResponseDto {
    pub run_id: String,
    pub thread_id: String,
    pub user_message_id: String,
    pub assistant_message_id: String,
}

/// Request payload for `cancel_assistant_run`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelAssistantRunRequest {
    pub run_id: String,
}

/// Response payload for `cancel_assistant_run`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelAssistantRunResponseDto {
    pub cancelled: bool,
}

/// Streaming event payload emitted on `tuulik://assistant-stream` /
/// `DaemonEvent::AssistantStream`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AssistantStreamEventKind {
    StageChanged {
        stage: String,
    },
    ThinkingDelta {
        delta: String,
    },
    TextDelta {
        delta: String,
    },
    ToolCall {
        #[serde(rename = "toolCallId")]
        tool_call_id: String,
        name: String,
        title: String,
        status: AssistantToolStatus,
        #[serde(default)]
        summary: Option<String>,
        #[serde(default, rename = "undoToken")]
        undo_token: Option<String>,
    },
    Surface {
        #[serde(rename = "surfaceId")]
        surface_id: String,
        messages: Vec<Value>,
    },
    Done {
        status: AssistantTurnStatus,
    },
    Error {
        message: String,
        #[serde(default)]
        code: Option<String>,
    },
}

/// Envelope for a single streaming assistant event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantStreamEventDto {
    pub run_id: String,
    pub thread_id: String,
    pub message_id: String,
    pub event: AssistantStreamEventKind,
}

/// Controlled interactive action triggered from a rendered A2UI v1.0 surface.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecuteAssistantA2uiActionRequest {
    #[serde(default)]
    pub assistant_message_id: Option<String>,
    pub surface_id: String,
    pub action_name: String,
    #[serde(default)]
    pub context: Value,
    #[serde(default)]
    pub confirmed_in_ui: bool,
}

/// Outcome returned after executing a controlled A2UI v1.0 action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecuteAssistantA2uiActionResponseDto {
    pub status: String,
    pub message: String,
    #[serde(default)]
    pub undo_token: Option<String>,
    #[serde(default)]
    pub approval_id: Option<String>,
    #[serde(default)]
    pub already_executed: bool,
}

/// Request to persist a scrubbed A2UI repair lesson for future assistant turns
/// and monthly distillation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordAssistantRepairLessonRequest {
    pub kind: String,
    pub target: String,
    #[serde(default)]
    pub error_code: Option<String>,
    pub lesson: String,
}

/// Outcome of persisting a scrubbed A2UI repair lesson.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordAssistantRepairLessonResponseDto {
    pub audit_id: String,
    pub stored: bool,
}
