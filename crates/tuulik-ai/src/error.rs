//! Error types for `tuulik-ai`.

use thiserror::Error;

/// Errors raised by `DecisionSlot`, `GenerativeSlot`, `AiRouter`, or slot probes.
#[derive(Debug, Error)]
pub enum AiError {
    #[error("provider `{provider}` unavailable: {reason}")]
    Unavailable { provider: String, reason: String },

    #[error("provider `{provider}` HTTP {status}: {reason}")]
    HttpStatus {
        provider: String,
        status: u16,
        reason: String,
        retryable: bool,
    },

    #[error("provider `{provider}` rate limited: {reason}")]
    RateLimited {
        provider: String,
        retry_after_ms: Option<u64>,
        reason: String,
    },

    #[error(
        "provider `{provider}` stream disconnected before completion: {reason}"
    )]
    StreamDisconnected { provider: String, reason: String },

    #[error(
        "provider `{provider}` output truncated ({finish_reason}, reasoning_only={reasoning_only})"
    )]
    ResponseTruncated {
        provider: String,
        finish_reason: String,
        reasoning_only: bool,
    },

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

impl AiError {
    /// Whether this error represents a transient transport/capacity fault
    /// safe to retry with backoff (excludes auth/4xx, truncation, cancel,
    /// and long dead-socket timeouts).
    pub const fn is_retryable(&self) -> bool {
        match self {
            Self::RateLimited { .. }
            | Self::StreamDisconnected { .. }
            | Self::Unavailable { .. } => true,
            Self::HttpStatus { retryable, .. } => *retryable,
            Self::InvalidConfig(_)
            | Self::InvalidResponse(_)
            | Self::ResponseTruncated { .. }
            | Self::Timeout { .. }
            | Self::SecurityRejected(_)
            | Self::Cancelled => false,
        }
    }

    /// Optional server-supplied retry delay in milliseconds.
    pub const fn retry_after_ms(&self) -> Option<u64> {
        match self {
            Self::RateLimited { retry_after_ms, .. } => *retry_after_ms,
            _ => None,
        }
    }
}
