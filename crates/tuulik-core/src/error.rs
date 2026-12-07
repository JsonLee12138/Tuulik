//! Unified error types for `tuulik-core`.

use thiserror::Error;

/// Errors produced by `tuulik-core` domain logic, storage, credentials, and
/// platform adapters.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("storage error: {0}")]
    Storage(#[from] rusqlite::Error),

    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("credential store error: {0}")]
    Credential(String),

    #[error("platform adapter error: {0}")]
    Adapter(String),

    #[error("permission denied: {0}")]
    PermissionDenied(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("invalid input: {0}")]
    InvalidInput(String),

    #[error("storage not initialized: {0}")]
    StorageNotInitialized(String),

    #[error("conflict: {0}")]
    Conflict(String),

    #[error("[ALREADY_UNDONE] {0}")]
    AlreadyUndone(String),

    #[error("[UNDO_CONFLICT_IN_FLIGHT] {0}")]
    UndoConflictInFlight(String),

    #[error("[UNDO_REQUIRES_SYNC] {0}")]
    UndoRequiresSync(String),

    #[error("internal lock poisoned")]
    LockPoisoned,
}

impl CoreError {
    /// Machine-readable uppercase error code for structured RPC/MCP replies.
    pub const fn error_code(&self) -> &'static str {
        match self {
            Self::Storage(_) => "STORAGE_ERROR",
            Self::Serialization(_) => "SERIALIZATION_ERROR",
            Self::Io(_) => "IO_ERROR",
            Self::Credential(_) => "CREDENTIAL_ERROR",
            Self::Adapter(_) => "ADAPTER_ERROR",
            Self::PermissionDenied(_) => "PERMISSION_DENIED",
            Self::NotFound(_) => "NOT_FOUND",
            Self::InvalidInput(_) => "INVALID_PARAMS",
            Self::StorageNotInitialized(_) => "STORAGE_NOT_INITIALIZED",
            Self::Conflict(_) => "CONFLICT",
            Self::AlreadyUndone(_) => "ALREADY_UNDONE",
            Self::UndoConflictInFlight(_) => "UNDO_CONFLICT_IN_FLIGHT",
            Self::UndoRequiresSync(_) => "UNDO_REQUIRES_SYNC",
            Self::LockPoisoned => "LOCK_POISONED",
        }
    }
}
