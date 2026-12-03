//! Error types for `tuulik-mail`.

use thiserror::Error;

/// Errors returned by provider detection, transport operations, or sync
/// engines.
#[derive(Debug, Error)]
pub enum MailError {
    #[error("invalid email address `{0}`")]
    InvalidEmail(String),

    #[error("authentication expired for account `{0}`")]
    AuthExpired(String),

    #[error("transport error: {0}")]
    Transport(String),

    #[error("protocol feature unsupported: {0}")]
    UnsupportedProtocol(String),

    #[error("core error: {0}")]
    Core(#[from] tuulik_core::CoreError),
}
