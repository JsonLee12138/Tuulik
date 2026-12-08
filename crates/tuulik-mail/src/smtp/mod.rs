//! Pure-Rust SMTP quick-reply client and strict RFC 5322 MIME builder.

pub mod client;
pub mod mime;
#[cfg(test)]
mod tests;

pub use client::{
    DEFAULT_SMTP_SEND_TIMEOUT, SmtpCredentials, SmtpSendOutcome,
    SmtpSendRequest, classify_smtp_oauth_rejection, sanitize_smtp_error_text,
    send_smtp_message_many_with_deadline, send_smtp_message_with_deadline,
    send_smtp_on_connected_stream, send_smtp_on_connected_stream_many,
};
pub use mime::{
    BuiltComposeMessage, BuiltQuickReplyMessage, ComposeAttachmentPart,
    ComposeMimeInput, MAX_COMPOSE_ATTACHMENTS_BYTES, MAX_QUICK_REPLY_CHARS,
    MAX_REFERENCES_IDS, QuickReplyMimeInput, build_compose_rfc5322,
    build_quick_reply_rfc5322, build_references_header, dot_stuff_smtp_data,
    encode_bytes_base64_wrapped, encode_rfc2047_utf8_base64,
    encode_utf8_base64_body, format_reply_subject, format_rfc5322_date_utc,
    generate_tuulik_message_id, normalize_message_id, reject_header_injection,
    resolve_quick_reply_recipient, validate_single_email_address,
};
