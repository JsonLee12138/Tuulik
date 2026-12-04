//! Error types for `tuulik-mail`.

use thiserror::Error;

/// Errors returned by provider detection, `OAuth2`, MIME decoding, transport
/// operations, or sync engines.
#[derive(Debug, Error)]
pub enum MailError {
    #[error("invalid email address `{0}`")]
    InvalidEmail(String),

    #[error("authentication expired for account `{0}`")]
    AuthExpired(String),

    #[error("smtp send permission insufficient: {0}")]
    SmtpScopeInsufficient(String),

    #[error("smtp delivery outcome uncertain after DATA terminator: {0}")]
    SmtpUncertain(String),

    #[error("oauth error: {0}")]
    OAuth(String),

    #[error("protocol error: {0}")]
    Protocol(String),

    #[error("encoding error: {0}")]
    Encoding(String),

    #[error("transport error: {0}")]
    Transport(String),

    #[error("protocol feature unsupported: {0}")]
    UnsupportedProtocol(String),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("core error: {0}")]
    Core(#[from] tuulik_core::CoreError),
}
