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

    #[error("internal lock poisoned")]
    LockPoisoned,
}
