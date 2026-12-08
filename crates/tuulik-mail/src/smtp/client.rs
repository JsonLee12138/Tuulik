//! Pure-Rust async SMTP client over `tokio-rustls` (`AUTH XOAUTH2`,
//! `AUTH PLAIN`, `AUTH LOGIN`, `334` SASL abort, scope-vs-expiry isolation,
//! and post-`DATA` `.` `uncertain` outcome protection).

use std::collections::BTreeSet;
use std::fmt;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::time::{Instant, timeout_at};
use tuulik_core::SecretString;
use zeroize::Zeroizing;

use crate::error::MailError;
use crate::net::{
    ConnectedSmtpStream, NetworkStage, ProxyMode,
    connect_smtp_stream_with_deadline, read_smtp_reply,
};
use crate::oauth::build_xoauth2_sasl_response;
use crate::smtp::mime::{dot_stuff_smtp_data, validate_single_email_address};

/// Default overall timeout for an outbound quick-reply SMTP send (`25s`).
pub const DEFAULT_SMTP_SEND_TIMEOUT: Duration = Duration::from_secs(25);

/// SMTP authentication credentials (`Password` or `XOAuth2`) with redacted
/// `Debug` output.
#[derive(Clone, PartialEq, Eq)]
pub enum SmtpCredentials {
    Password {
        username: String,
        password: SecretString,
    },
    XOAuth2 {
        email: String,
        access_token: SecretString,
    },
}

impl fmt::Debug for SmtpCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Password { username, .. } => f
                .debug_struct("SmtpCredentials::Password")
                .field("username", username)
                .field("password", &"[REDACTED]")
                .finish(),
            Self::XOAuth2 { email, .. } => f
                .debug_struct("SmtpCredentials::XOAuth2")
                .field("email", email)
                .field("access_token", &"[REDACTED]")
                .finish(),
        }
    }
}

/// Request parameters for sending a single RFC 5322 message over SMTP.
#[derive(Clone)]
pub struct SmtpSendRequest {
    pub host: String,
    pub port: u16,
    pub provider_id: String,
    pub credentials: SmtpCredentials,
    pub mail_from: String,
    pub rcpt_to: String,
    pub raw_rfc5322: String,
}

impl fmt::Debug for SmtpSendRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SmtpSendRequest")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("provider_id", &self.provider_id)
            .field("credentials", &self.credentials)
            .field("mail_from", &self.mail_from)
            .field("rcpt_to", &self.rcpt_to)
            .field("raw_rfc5322_bytes", &self.raw_rfc5322.len())
            .finish()
    }
}

/// Sanitized SMTP delivery confirmation returned on `250` `DATA` ACK.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SmtpSendOutcome {
    pub smtp_response: String,
}

/// Connect via [`connect_smtp_stream_with_deadline`] and transmit one message
/// over TLS/STARTTLS SMTP to one recipient (`req.rcpt_to`).
pub async fn send_smtp_message_with_deadline(
    req: &SmtpSendRequest,
    deadline: Instant,
) -> Result<SmtpSendOutcome, MailError> {
    send_smtp_message_many_with_deadline(req, &[], deadline).await
}

/// Connect via [`connect_smtp_stream_with_deadline`] and transmit one message
/// over TLS/STARTTLS SMTP to `req.rcpt_to` plus any `extra_rcpt_to` recipients.
pub async fn send_smtp_message_many_with_deadline(
    req: &SmtpSendRequest,
    extra_rcpt_to: &[String],
    deadline: Instant,
) -> Result<SmtpSendOutcome, MailError> {
    if is_oauth_readonly_provider(&req.provider_id)
        && matches!(req.credentials, SmtpCredentials::XOAuth2 { .. })
    {
        return Err(MailError::SmtpScopeInsufficient(format!(
            "provider `{}` OAuth2 authorization does not include SMTP send scope",
            req.provider_id
        )));
    }
    let connected =
        connect_smtp_stream_with_deadline(&req.host, req.port, deadline)
            .await?;
    send_smtp_on_connected_stream_many(connected, req, extra_rcpt_to, deadline)
        .await
}

/// Execute SMTP authentication and `MAIL FROM` -> `RCPT TO` -> `DATA` on an
/// already-established TLS [`ConnectedSmtpStream`].
pub async fn send_smtp_on_connected_stream<S>(
    connected: ConnectedSmtpStream<S>,
    req: &SmtpSendRequest,
    deadline: Instant,
) -> Result<SmtpSendOutcome, MailError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    send_smtp_on_connected_stream_many(connected, req, &[], deadline).await
}

/// Execute SMTP authentication and `MAIL FROM` -> multiple `RCPT TO` -> `DATA`
/// on an already-established TLS [`ConnectedSmtpStream`].
pub async fn send_smtp_on_connected_stream_many<S>(
    connected: ConnectedSmtpStream<S>,
    req: &SmtpSendRequest,
    extra_rcpt_to: &[String],
    deadline: Instant,
) -> Result<SmtpSendOutcome, MailError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    if is_oauth_readonly_provider(&req.provider_id)
        && matches!(req.credentials, SmtpCredentials::XOAuth2 { .. })
    {
        return Err(MailError::SmtpScopeInsufficient(format!(
            "provider `{}` OAuth2 authorization does not include SMTP send scope",
            req.provider_id
        )));
    }

    let mail_from = validate_single_email_address("mail_from", &req.mail_from)?;
    let mut recipients = Vec::with_capacity(1 + extra_rcpt_to.len());
    let mut seen_rcpt = BTreeSet::new();
    for raw in std::iter::once(&req.rcpt_to).chain(extra_rcpt_to.iter()) {
        let addr = validate_single_email_address("rcpt_to", raw)?;
        if seen_rcpt.insert(addr.to_ascii_lowercase()) {
            recipients.push(addr);
        }
    }

    let auth_mechs = connected.auth_mechanisms;
    let mut reader = BufReader::new(connected.stream);

    authenticate_smtp(
        &mut reader,
        &auth_mechs,
        &req.provider_id,
        &req.credentials,
        &req.host,
        req.port,
        deadline,
    )
    .await?;

    // Once MAIL FROM begins, retries are strictly forbidden.
    send_cmd_expect(
        &mut reader,
        &format!("MAIL FROM:<{mail_from}>"),
        &[250],
        &req.host,
        req.port,
        deadline,
        "MAIL FROM",
    )
    .await?;

    for rcpt_to in &recipients {
        send_cmd_expect(
            &mut reader,
            &format!("RCPT TO:<{rcpt_to}>"),
            &[250, 251],
            &req.host,
            req.port,
            deadline,
            "RCPT TO",
        )
        .await?;
    }

    send_cmd_expect(
        &mut reader,
        "DATA",
        &[354],
        &req.host,
        req.port,
        deadline,
        "DATA",
    )
    .await?;

    let wire_payload = dot_stuff_smtp_data(&req.raw_rfc5322);
    debug_assert!(wire_payload.ends_with(b"\r\n.\r\n"));
    let body_len = wire_payload.len().saturating_sub(5);
    let (body_part, terminator_part) = wire_payload.split_at(body_len);

    write_raw_bytes(
        reader.get_mut(),
        body_part,
        &req.host,
        req.port,
        deadline,
        false,
    )
    .await?;

    // Sending `\r\n.\r\n` commits the transaction on the wire; any timeout or
    // EOF from here onward leaves delivery uncertain and MUST NOT retry.
    write_raw_bytes(
        reader.get_mut(),
        terminator_part,
        &req.host,
        req.port,
        deadline,
        true,
    )
    .await?;

    let final_reply = read_smtp_reply(
        &mut reader,
        &req.host,
        req.port,
        ProxyMode::Direct,
        NetworkStage::TlsHandshake,
        deadline,
    )
    .await
    .map_err(|err| {
        MailError::SmtpUncertain(format!(
            "connection lost or timed out after SMTP DATA terminator: {}",
            sanitize_smtp_error_text(&err.mail_error.to_string())
        ))
    })?;

    if final_reply.code != 250 {
        return Err(MailError::Protocol(format!(
            "SMTP DATA rejected ({}): {}",
            final_reply.code,
            sanitize_smtp_error_text(&final_reply.joined_text())
        )));
    }

    let response_summary =
        sanitize_smtp_error_text(&format!("250 {}", final_reply.joined_text()));

    // Best-effort QUIT after 250 queued confirmation.
    let _ = timeout_at(
        deadline.min(Instant::now() + Duration::from_secs(2)),
        reader.get_mut().write_all(b"QUIT\r\n"),
    )
    .await;
    let _ = timeout_at(
        deadline.min(Instant::now() + Duration::from_secs(2)),
        reader.get_mut().flush(),
    )
    .await;

    Ok(SmtpSendOutcome {
        smtp_response: response_summary,
    })
}

async fn authenticate_smtp<S: AsyncRead + AsyncWrite + Unpin>(
    reader: &mut BufReader<S>,
    auth_mechs: &BTreeSet<String>,
    provider_id: &str,
    credentials: &SmtpCredentials,
    host: &str,
    port: u16,
    deadline: Instant,
) -> Result<(), MailError> {
    match credentials {
        SmtpCredentials::XOAuth2 {
            email,
            access_token,
        } => {
            if !auth_mechs.is_empty() && !auth_mechs.contains("XOAUTH2") {
                return Err(MailError::SmtpScopeInsufficient(format!(
                    "SMTP server `{host}:{port}` does not advertise AUTH XOAUTH2"
                )));
            }
            let sasl =
                build_xoauth2_sasl_response(email, access_token.expose())?;
            let cmd = Zeroizing::new(format!("AUTH XOAUTH2 {}\r\n", *sasl));
            write_raw_bytes(
                reader.get_mut(),
                cmd.as_bytes(),
                host,
                port,
                deadline,
                false,
            )
            .await?;

            let reply = read_smtp_reply(
                reader,
                host,
                port,
                ProxyMode::Direct,
                NetworkStage::TlsHandshake,
                deadline,
            )
            .await
            .map_err(|d| d.mail_error)?;

            if reply.code == 235 {
                return Ok(());
            }

            if reply.code == 334 {
                let decoded_challenge =
                    decode_xoauth2_challenge(&reply.joined_text());
                // RFC / Google XOAUTH2 spec: on 334 error challenge, send
                // empty `\r\n` to abort SASL and read the trailing 535.
                write_raw_bytes(
                    reader.get_mut(),
                    b"\r\n",
                    host,
                    port,
                    deadline,
                    false,
                )
                .await?;
                let follow_up = read_smtp_reply(
                    reader,
                    host,
                    port,
                    ProxyMode::Direct,
                    NetworkStage::TlsHandshake,
                    deadline,
                )
                .await
                .map_err(|d| d.mail_error)?;
                return Err(classify_smtp_oauth_rejection(
                    provider_id,
                    email,
                    decoded_challenge.as_deref(),
                    follow_up.code,
                    &follow_up.joined_text(),
                ));
            }

            Err(classify_smtp_oauth_rejection(
                provider_id,
                email,
                None,
                reply.code,
                &reply.joined_text(),
            ))
        }
        SmtpCredentials::Password { username, password } => {
            if auth_mechs.contains("PLAIN") {
                let mut raw_sasl = Zeroizing::new(Vec::with_capacity(
                    username.len() + password.expose().len() + 2,
                ));
                raw_sasl.push(0);
                raw_sasl.extend_from_slice(username.as_bytes());
                raw_sasl.push(0);
                raw_sasl.extend_from_slice(password.expose().as_bytes());
                let b64 = Zeroizing::new(STANDARD.encode(&*raw_sasl));
                let cmd = Zeroizing::new(format!("AUTH PLAIN {}\r\n", *b64));
                write_raw_bytes(
                    reader.get_mut(),
                    cmd.as_bytes(),
                    host,
                    port,
                    deadline,
                    false,
                )
                .await?;
                let reply = read_smtp_reply(
                    reader,
                    host,
                    port,
                    ProxyMode::Direct,
                    NetworkStage::TlsHandshake,
                    deadline,
                )
                .await
                .map_err(|d| d.mail_error)?;
                if reply.code == 235 {
                    return Ok(());
                }
                return Err(MailError::Protocol(format!(
                    "SMTP AUTH PLAIN rejected ({}): {}",
                    reply.code,
                    sanitize_smtp_error_text(&reply.joined_text())
                )));
            }

            if auth_mechs.contains("LOGIN") {
                send_cmd_expect(
                    reader,
                    "AUTH LOGIN",
                    &[334],
                    host,
                    port,
                    deadline,
                    "AUTH LOGIN",
                )
                .await?;
                let user_b64 = Zeroizing::new(STANDARD.encode(username));
                let user_cmd = Zeroizing::new(format!("{}\r\n", *user_b64));
                write_raw_bytes(
                    reader.get_mut(),
                    user_cmd.as_bytes(),
                    host,
                    port,
                    deadline,
                    false,
                )
                .await?;
                let user_reply = read_smtp_reply(
                    reader,
                    host,
                    port,
                    ProxyMode::Direct,
                    NetworkStage::TlsHandshake,
                    deadline,
                )
                .await
                .map_err(|d| d.mail_error)?;
                if user_reply.code != 334 {
                    return Err(MailError::Protocol(format!(
                        "SMTP AUTH LOGIN username rejected ({}): {}",
                        user_reply.code,
                        sanitize_smtp_error_text(&user_reply.joined_text())
                    )));
                }

                let pass_b64 =
                    Zeroizing::new(STANDARD.encode(password.expose()));
                let pass_cmd = Zeroizing::new(format!("{}\r\n", *pass_b64));
                write_raw_bytes(
                    reader.get_mut(),
                    pass_cmd.as_bytes(),
                    host,
                    port,
                    deadline,
                    false,
                )
                .await?;
                let pass_reply = read_smtp_reply(
                    reader,
                    host,
                    port,
                    ProxyMode::Direct,
                    NetworkStage::TlsHandshake,
                    deadline,
                )
                .await
                .map_err(|d| d.mail_error)?;
                if pass_reply.code == 235 {
                    return Ok(());
                }
                return Err(MailError::Protocol(format!(
                    "SMTP AUTH LOGIN rejected ({}): {}",
                    pass_reply.code,
                    sanitize_smtp_error_text(&pass_reply.joined_text())
                )));
            }

            Err(MailError::Protocol(format!(
                "SMTP server `{host}:{port}` does not advertise supported AUTH PLAIN or AUTH LOGIN mechanism"
            )))
        }
    }
}

async fn send_cmd_expect<S: AsyncRead + AsyncWrite + Unpin>(
    reader: &mut BufReader<S>,
    command: &str,
    expected_codes: &[u16],
    host: &str,
    port: u16,
    deadline: Instant,
    stage_label: &str,
) -> Result<String, MailError> {
    let wire = format!("{command}\r\n");
    write_raw_bytes(
        reader.get_mut(),
        wire.as_bytes(),
        host,
        port,
        deadline,
        false,
    )
    .await?;
    let reply = read_smtp_reply(
        reader,
        host,
        port,
        ProxyMode::Direct,
        NetworkStage::TlsHandshake,
        deadline,
    )
    .await
    .map_err(|d| d.mail_error)?;
    if !expected_codes.contains(&reply.code) {
        return Err(MailError::Protocol(format!(
            "SMTP {stage_label} rejected ({}): {}",
            reply.code,
            sanitize_smtp_error_text(&reply.joined_text())
        )));
    }
    Ok(reply.joined_text())
}

async fn write_raw_bytes<S: AsyncWrite + Unpin>(
    writer: &mut S,
    bytes: &[u8],
    host: &str,
    port: u16,
    deadline: Instant,
    mark_uncertain_on_error: bool,
) -> Result<(), MailError> {
    let write_res = timeout_at(deadline, writer.write_all(bytes)).await;
    match write_res {
        Ok(Ok(())) => {}
        Ok(Err(err)) => {
            if mark_uncertain_on_error {
                return Err(MailError::SmtpUncertain(format!(
                    "I/O failure while sending SMTP DATA terminator to {host}:{port}: {}",
                    err.kind()
                )));
            }
            return Err(MailError::Io(err));
        }
        Err(_) => {
            if mark_uncertain_on_error {
                return Err(MailError::SmtpUncertain(format!(
                    "timed out sending SMTP DATA terminator to {host}:{port}"
                )));
            }
            return Err(MailError::Transport(format!(
                "SMTP write timed out ({host}:{port})"
            )));
        }
    }

    let flush_res = timeout_at(deadline, writer.flush()).await;
    match flush_res {
        Ok(Ok(())) => Ok(()),
        Ok(Err(err)) => {
            if mark_uncertain_on_error {
                Err(MailError::SmtpUncertain(format!(
                    "I/O failure flushing SMTP DATA terminator to {host}:{port}: {}",
                    err.kind()
                )))
            } else {
                Err(MailError::Io(err))
            }
        }
        Err(_) => {
            if mark_uncertain_on_error {
                Err(MailError::SmtpUncertain(format!(
                    "timed out flushing SMTP DATA terminator to {host}:{port}"
                )))
            } else {
                Err(MailError::Transport(format!(
                    "SMTP flush timed out ({host}:{port})"
                )))
            }
        }
    }
}

pub(crate) fn is_oauth_readonly_provider(provider_id: &str) -> bool {
    matches!(
        provider_id.trim().to_ascii_lowercase().as_str(),
        "feishu" | "lark"
    )
}

fn decode_xoauth2_challenge(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    STANDARD
        .decode(trimmed)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
}

/// Classify `334` / `535` / `530` `XOAUTH2` failures.
///
/// Separates [`MailError::SmtpScopeInsufficient`] (must NOT mark IMAP `AuthExpired`)
/// from [`MailError::AuthExpired`] (eligible for one single-flight `force_refresh`).
pub fn classify_smtp_oauth_rejection(
    provider_id: &str,
    account_id_or_email: &str,
    decoded_challenge: Option<&str>,
    reply_code: u16,
    reply_text: &str,
) -> MailError {
    if is_oauth_readonly_provider(provider_id) {
        return MailError::SmtpScopeInsufficient(format!(
            "provider `{provider_id}` OAuth2 authorization lacks SMTP send permission"
        ));
    }
    let combined =
        format!("{} {}", decoded_challenge.unwrap_or_default(), reply_text)
            .to_ascii_lowercase();

    let scope_markers = [
        "smtpclientauthentication is disabled",
        "smtp client authentication is disabled",
        "5.7.139",
        "5.7.57",
        "insufficient_scope",
        "insufficient scope",
        "insufficient permission",
        "permission denied",
        "not authorized to send",
        "smtp auth is disabled",
        "client not permitted",
        "\"status\":\"403\"",
    ];

    if scope_markers.iter().any(|marker| combined.contains(marker)) {
        return MailError::SmtpScopeInsufficient(format!(
            "SMTP server rejected send permission ({reply_code}): {}",
            sanitize_smtp_error_text(reply_text)
        ));
    }

    if matches!(reply_code, 530 | 535) {
        return MailError::AuthExpired(account_id_or_email.to_owned());
    }

    MailError::Protocol(format!(
        "SMTP XOAUTH2 rejected ({reply_code}): {}",
        sanitize_smtp_error_text(reply_text)
    ))
}

/// Strip any embedded SASL / Bearer tokens / passwords from SMTP diagnostics.
pub fn sanitize_smtp_error_text(raw: &str) -> String {
    tuulik_core::sanitize_account_error_message(raw)
        .unwrap_or_else(|| "SMTP error".to_owned())
}
