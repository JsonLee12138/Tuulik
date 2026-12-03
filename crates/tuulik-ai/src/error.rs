//! Error types for `tuulik-ai`.

use thiserror::Error;

/// Errors raised by `DecisionSlot`, `GenerativeSlot`, `AiRouter`, or slot probes.
#[derive(Debug, Error)]
pub enum AiError {
    #[error("provider `{provider}` unavailable: {reason}")]
    Unavailable { provider: String, reason: String },

    #[error("invalid configuration: {0}")]
    InvalidConfig(String),

    #[error("invalid model response: {0}")]
    InvalidResponse(String),

    #[error("request timed out after {timeout_ms}ms")]
    Timeout { timeout_ms: u64 },

    #[error("security policy rejected request: {0}")]
    SecurityRejected(String),

    #[error("execution cancelled")]
    Cancelled,
}
