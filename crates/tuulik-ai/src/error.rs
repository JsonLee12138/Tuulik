//! Error types for `tuulik-ai`.

use thiserror::Error;

/// Errors raised by `DecisionSlot`, `GenerativeSlot`, or `AiRouter`.
#[derive(Debug, Error)]
pub enum AiError {
    #[error("provider `{provider}` unavailable: {reason}")]
    Unavailable { provider: String, reason: String },

    #[error("invalid configuration: {0}")]
    InvalidConfig(String),

    #[error("invalid model response: {0}")]
    InvalidResponse(String),

    #[error("execution cancelled")]
    Cancelled,
}
