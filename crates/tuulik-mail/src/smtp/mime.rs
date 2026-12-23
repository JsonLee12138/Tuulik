//! Strict RFC 5322 quick-reply MIME builder, single-recipient validation,
//! header-injection rejection, and SMTP `DATA` wire-level dot-stuffing.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use uuid::Uuid;

use crate::error::MailError;

/// Maximum `References` message-id count preserved in outbound quick replies.
pub const MAX_REFERENCES_IDS: usize = 20;

/// Maximum characters allowed in a quick-reply body.
pub const MAX_QUICK_REPLY_CHARS: usize = 4_000;

/// Maximum aggregate attachment bytes allowed when composing outbound mail (`25 MiB`).
pub const MAX_COMPOSE_ATTACHMENTS_BYTES: usize = 25 * 1024 * 1024;

/// Binary attachment included in a composed RFC 5322 email.
#[derive(Clone, PartialEq, Eq)]
pub struct ComposeAttachmentPart {
    pub filename: String,
    pub mime_type: String,
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for ComposeAttachmentPart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ComposeAttachmentPart")
            .field("filename", &self.filename)
            .field("mime_type", &self.mime_type)
            .field("bytes_len", &self.bytes.len())
            .finish()
    }
}

/// Input parameters for building a composed rich-text RFC 5322 email.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComposeMimeInput {
    pub account_email: String,
    pub from_display_name: Option<String>,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub subject: String,
    pub body_html: String,
    pub body_text: String,
    pub attachments: Vec<ComposeAttachmentPart>,
    pub rfc_message_id: Option<String>,
    pub sent_at_unix: Option<i64>,
}

/// Constructed RFC 5322 composed message ready for multi-recipient SMTP delivery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltComposeMessage {
    pub mail_from: String,
    pub rcpt_to_list: Vec<String>,
    pub rfc_message_id: String,
    pub subject: String,
    pub raw_rfc5322: String,
}

/// Input parameters for building a quick-reply RFC 5322 message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickReplyMimeInput {
    pub account_email: String,
    pub from_display_name: Option<String>,
    pub recipient_email: String,
    pub subject: String,
    pub body_text: String,
    pub parent_rfc_message_id: Option<String>,
    pub parent_references_header: Option<String>,
    pub rfc_message_id: Option<String>,
    pub sent_at_unix: Option<i64>,
}

/// Constructed RFC 5322 message ready for SMTP `MAIL FROM` / `RCPT TO` / `DATA`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltQuickReplyMessage {
    pub mail_from: String,
    pub rcpt_to: String,
    pub rfc_message_id: String,
    pub subject: String,
    pub references_header: Option<String>,
    pub raw_rfc5322: String,
}

/// Reject `\r`, `\n`, `\0`, and non-HTAB ASCII control characters in header values.
pub fn reject_header_injection(
    field: &str,
    value: &str,
) -> Result<(), MailError> {
    if value.chars().any(|c| {
        matches!(c, '\r' | '\n' | '\0') || (c.is_control() && c != '\t')
    }) {
        return Err(MailError::Protocol(format!(
            "header `{field}` contains forbidden control or newline characters"
        )));
    }
    Ok(())
}

/// Validate a single bare email address (`local@domain`) with no angle brackets,
/// commas, semicolons, whitespace, or header-injection characters.
pub fn validate_single_email_address(
    field: &str,
    raw: &str,
) -> Result<String, MailError> {
    reject_header_injection(field, raw)?;
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(|c| {
            c.is_whitespace() || matches!(c, '<' | '>' | ',' | ';' | '"' | '\\')
        })
    {
        return Err(MailError::InvalidEmail(format!(
            "{field} must be a single valid email address"
        )));
    }
    let Some((local, domain)) = trimmed.split_once('@') else {
        return Err(MailError::InvalidEmail(format!("{field} is missing `@`")));
    };
    if local.is_empty()
        || domain.is_empty()
        || domain.contains('@')
        || !domain.contains('.')
        || domain.contains("..")
        || domain.starts_with('.')
        || domain.ends_with('.')
    {
        return Err(MailError::InvalidEmail(format!(
            "{field} has invalid domain or local part"
        )));
    }
    Ok(trimmed.to_owned())
}

/// Resolve the single outbound quick-reply recipient (`Reply-To` > `From`),
/// rejecting malformed/multi-recipient inputs and self-send loops
/// (`recipient == account_email`).
pub fn resolve_quick_reply_recipient(
    account_email: &str,
    from_email: &str,
    reply_to_email: Option<&str>,
) -> Result<String, MailError> {
    let account =
        validate_single_email_address("account_email", account_email)?;
    let chosen = reply_to_email
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| from_email.trim());
    let recipient = validate_single_email_address("recipient", chosen)?;
    if recipient.eq_ignore_ascii_case(&account) {
        return Err(MailError::InvalidEmail(
            "refusing quick-reply self-send loop to own account address"
                .to_owned(),
        ));
    }
    Ok(recipient)
}

/// Normalize a single RFC 5322 Message-ID into `<id>` form, rejecting injection.
pub fn normalize_message_id(
    field: &str,
    raw: &str,
) -> Result<String, MailError> {
    reject_header_injection(field, raw)?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(MailError::Protocol(format!("{field} must not be empty")));
    }
    let inner = trimmed
        .strip_prefix('<')
        .and_then(|s| s.strip_suffix('>'))
        .unwrap_or(trimmed)
        .trim();
    if inner.is_empty()
        || inner
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '<' | '>'))
    {
        return Err(MailError::Protocol(format!(
            "invalid {field} message-id syntax"
        )));
    }
    Ok(format!("<{inner}>"))
}

/// Generate a globally unique `<tuulik-{uuid}@{domain}>` Message-ID bound to
/// `account_email`.
pub fn generate_tuulik_message_id(
    account_email: &str,
) -> Result<String, MailError> {
    let valid = validate_single_email_address("account_email", account_email)?;
    let (_, domain) = valid
        .split_once('@')
        .ok_or_else(|| MailError::InvalidEmail("missing domain".to_owned()))?;
    Ok(format!("<tuulik-{}@{domain}>", Uuid::new_v4()))
}

/// Deduplicate leading `"Re:"` prefixes and prepend a single `"Re: "`.
pub fn format_reply_subject(raw_subject: &str) -> Result<String, MailError> {
    reject_header_injection("Subject", raw_subject)?;
    let unfolded = raw_subject.replace('\t', " ");
    let mut rest = unfolded.trim();
    loop {
        let trimmed = rest.trim_start();
        if let Some(after) = strip_ascii_prefix_ci(trimmed, "re:") {
            rest = after;
        } else if let Some(after) = trimmed.strip_prefix("回复:") {
            rest = after;
        } else if let Some(after) = trimmed.strip_prefix("回复：") {
            rest = after;
        } else {
            break;
        }
    }
    let core = rest.trim();
    if core.is_empty() {
        Ok("Re: (无主题)".to_owned())
    } else {
        Ok(format!("Re: {core}"))
    }
}

fn strip_ascii_prefix_ci<'a>(input: &'a str, prefix: &str) -> Option<&'a str> {
    let head = input.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &input[prefix.len()..])
}

/// Encode header text as RFC 2047 UTF-8 Base64 encoded-words (`<= 75` chars per
/// word, folded with `\r\n `) when non-ASCII characters are present.
pub fn encode_rfc2047_utf8_base64(input: &str) -> String {
    // `=?UTF-8?B?` (10) + `?=` (2) = 12 bytes overhead; 45 raw bytes -> 60 b64 chars -> 72 total <= 75.
    const MAX_CHUNK_BYTES: usize = 45;
    if input.is_ascii() {
        return input.to_owned();
    }
    let mut words = Vec::new();
    let mut start = 0_usize;
    while start < input.len() {
        let mut end = (start + MAX_CHUNK_BYTES).min(input.len());
        while end > start && !input.is_char_boundary(end) {
            end -= 1;
        }
        if end == start {
            if let Some(ch) = input[start..].chars().next() {
                end = start + ch.len_utf8();
            } else {
                break;
            }
        }
        if let Some(chunk) = input.as_bytes().get(start..end) {
            let encoded = STANDARD.encode(chunk);
            words.push(format!("=?UTF-8?B?{encoded}?="));
        }
        start = end;
    }
    words.join("\r\n ")
}

/// Deduplicate and bound `References` to at most [`MAX_REFERENCES_IDS`] IDs,
/// preserving the root ID plus the most recent parent chain.
pub fn build_references_header(
    existing_references: Option<&str>,
    parent_rfc_message_id: Option<&str>,
) -> Result<Option<String>, MailError> {
    let mut seen = HashSet::new();
    let mut ordered = Vec::new();

    if let Some(existing) = existing_references {
        reject_header_injection("References", existing)?;
        for token in extract_message_id_tokens(existing) {
            if let Ok(norm) = normalize_message_id("References", &token)
                && seen.insert(norm.to_ascii_lowercase())
            {
                ordered.push(norm);
            }
        }
    }

    if let Some(parent_id) = parent_rfc_message_id
        && !parent_id.trim().is_empty()
    {
        let norm = normalize_message_id("In-Reply-To", parent_id)?;
        if seen.insert(norm.to_ascii_lowercase()) {
            ordered.push(norm);
        }
    }

    if ordered.is_empty() {
        return Ok(None);
    }

    if ordered.len() > MAX_REFERENCES_IDS
        && let Some(first) = ordered.first()
    {
        // Preserve root thread anchor + most recent (MAX_REFERENCES_IDS - 1) IDs.
        let mut truncated = Vec::with_capacity(MAX_REFERENCES_IDS);
        truncated.push(first.clone());
        let tail_start = ordered.len() - (MAX_REFERENCES_IDS - 1);
        if let Some(tail) = ordered.get(tail_start..) {
            truncated.extend(tail.iter().cloned());
        }
        ordered = truncated;
    }

    Ok(Some(ordered.join(" ")))
}

fn extract_message_id_tokens(raw: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut rest = raw.trim();
    while !rest.is_empty() {
        if let Some(open) = rest.find('<')
            && let Some(close_rel) = rest[open + 1..].find('>')
        {
            let before = rest[..open].trim();
            for bare in before.split_whitespace() {
                tokens.push(bare.to_owned());
            }
            let id = &rest[open..=open + 1 + close_rel];
            tokens.push(id.to_owned());
            rest = rest[open + 1 + close_rel + 1..].trim_start();
        } else {
            for bare in rest.split_whitespace() {
                tokens.push(bare.to_owned());
            }
            break;
        }
    }
    tokens
}

/// Format a UNIX timestamp (seconds) into an RFC 5322 UTC `Date` header value.
pub fn format_rfc5322_date_utc(unix_secs: i64) -> String {
    const WEEKDAYS: [&str; 7] =
        ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct",
        "Nov", "Dec",
    ];
    let secs = unix_secs.max(0);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    let (year, month, day) = civil_from_days(days);
    // 1970-01-01 was Thursday (index 4).
    let weekday_idx = (days + 4).rem_euclid(7) as usize;
    let weekday = WEEKDAYS.get(weekday_idx).copied().unwrap_or("Thu");
    let month_name = MONTHS
        .get((month.saturating_sub(1)) as usize)
        .copied()
        .unwrap_or("Jan");
    format!(
        "{weekday}, {day:02} {month_name} {year:04} {hour:02}:{minute:02}:{second:02} +0000"
    )
}

const fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe.cast_signed() + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m as u32, d as u32)
}

/// Base64-encode arbitrary bytes and wrap at 76 columns per RFC 2045 §6.8.
pub fn encode_bytes_base64_wrapped(bytes: &[u8]) -> String {
    let encoded = STANDARD.encode(bytes);
    let mut wrapped = String::with_capacity(encoded.len() + encoded.len() / 38);
    for (idx, chunk) in encoded.as_bytes().chunks(76).enumerate() {
        if idx > 0 {
            wrapped.push_str("\r\n");
        }
        wrapped.push_str(std::str::from_utf8(chunk).unwrap_or_default());
    }
    wrapped
}

/// Normalize line endings to CRLF, Base64-encode UTF-8 body, and wrap at 76
/// columns per RFC 2045 §6.8.
pub fn encode_utf8_base64_body(body_text: &str) -> String {
    let mut normalized = String::with_capacity(body_text.len() + 16);
    let mut chars = body_text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    let _ = chars.next();
                }
                normalized.push_str("\r\n");
            }
            '\n' => normalized.push_str("\r\n"),
            other => normalized.push(other),
        }
    }
    encode_bytes_base64_wrapped(normalized.as_bytes())
}

fn format_from_header(
    mail_from: &str,
    display_name: Option<&str>,
) -> Result<String, MailError> {
    let Some(name) = display_name.map(str::trim).filter(|s| !s.is_empty())
    else {
        return Ok(format!("<{mail_from}>"));
    };
    reject_header_injection("From", name)?;
    let unfolded_name = name.replace('\t', " ");
    let clean_name = unfolded_name.trim();
    if clean_name.is_empty() {
        Ok(format!("<{mail_from}>"))
    } else if clean_name.is_ascii() {
        let safe_name = clean_name.replace(['"', '\\'], "");
        Ok(format!("\"{safe_name}\" <{mail_from}>"))
    } else {
        Ok(format!(
            "{} <{mail_from}>",
            encode_rfc2047_utf8_base64(clean_name)
        ))
    }
}

/// Apply RFC 5321 §4.5.2 wire-level dot-stuffing to an entire RFC 5322
/// message and append the SMTP `DATA` terminator `\r\n.\r\n`.
pub fn dot_stuff_smtp_data(raw_rfc5322: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw_rfc5322.len() + 32);
    let mut normalized = raw_rfc5322.replace("\r\n", "\n");
    while normalized.ends_with('\n') {
        normalized.pop();
    }
    for (idx, line) in normalized.split('\n').enumerate() {
        if idx > 0 {
            out.extend_from_slice(b"\r\n");
        }
        if line.starts_with('.') {
            out.push(b'.');
        }
        out.extend_from_slice(line.as_bytes());
    }
    out.extend_from_slice(b"\r\n.\r\n");
    out
}

/// Validate inputs and construct a complete RFC 5322 quick-reply message.
///
/// Strictly enforces:
/// - Non-empty body within [`MAX_QUICK_REPLY_CHARS`],
/// - Header-injection rejection (`\r`, `\n`, `\0`) across all headers,
/// - `From` & SMTP `MAIL FROM` strictly bound to `account_email`,
/// - Single recipient (`Cc` and `Bcc` always omitted) and self-send anti-loop,
/// - RFC 2047 UTF-8 Base64 encoding for non-ASCII `Subject` and display name,
/// - Deduplicated `References` (max 20) + `In-Reply-To`,
/// - Base64 UTF-8 76-column CRLF body encoding.
pub fn build_quick_reply_rfc5322(
    input: &QuickReplyMimeInput,
) -> Result<BuiltQuickReplyMessage, MailError> {
    if input.body_text.trim().is_empty() {
        return Err(MailError::Encoding(
            "quick reply body must not be empty".to_owned(),
        ));
    }
    if input.body_text.chars().count() > MAX_QUICK_REPLY_CHARS {
        return Err(MailError::Encoding(format!(
            "quick reply body exceeds {MAX_QUICK_REPLY_CHARS} character limit"
        )));
    }

    let mail_from =
        validate_single_email_address("account_email", &input.account_email)?;
    let rcpt_to = validate_single_email_address(
        "recipient_email",
        &input.recipient_email,
    )?;
    if rcpt_to.eq_ignore_ascii_case(&mail_from) {
        return Err(MailError::InvalidEmail(
            "refusing quick-reply self-send loop to own account address"
                .to_owned(),
        ));
    }

    let rfc_message_id = match input.rfc_message_id.as_deref() {
        Some(raw) if !raw.trim().is_empty() => {
            normalize_message_id("Message-ID", raw)?
        }
        _ => generate_tuulik_message_id(&mail_from)?,
    };

    let subject = format_reply_subject(&input.subject)?;
    let encoded_subject = encode_rfc2047_utf8_base64(&subject);

    let from_header =
        format_from_header(&mail_from, input.from_display_name.as_deref())?;

    let in_reply_to = input
        .parent_rfc_message_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|parent| normalize_message_id("In-Reply-To", parent).ok());

    let references_header = build_references_header(
        input.parent_references_header.as_deref(),
        in_reply_to.as_deref(),
    )?;

    let sent_at = input.sent_at_unix.unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
    });
    let date_header = format_rfc5322_date_utc(sent_at);
    let body_b64 = encode_utf8_base64_body(&input.body_text);

    let mut raw = String::new();
    let _ = write!(raw, "From: {from_header}\r\n");
    let _ = write!(raw, "To: <{rcpt_to}>\r\n");
    let _ = write!(raw, "Subject: {encoded_subject}\r\n");
    let _ = write!(raw, "Date: {date_header}\r\n");
    let _ = write!(raw, "Message-ID: {rfc_message_id}\r\n");
    if let Some(irt) = &in_reply_to {
        let _ = write!(raw, "In-Reply-To: {irt}\r\n");
    }
    if let Some(refs) = &references_header {
        let _ = write!(raw, "References: {refs}\r\n");
    }
    raw.push_str("MIME-Version: 1.0\r\n");
    raw.push_str("Content-Type: text/plain; charset=UTF-8\r\n");
    raw.push_str("Content-Transfer-Encoding: base64\r\n");
    raw.push_str("X-Mailer: Tuulik\r\n");
    raw.push_str("\r\n");
    raw.push_str(&body_b64);
    raw.push_str("\r\n");

    Ok(BuiltQuickReplyMessage {
        mail_from,
        rcpt_to,
        rfc_message_id,
        subject,
        references_header,
        raw_rfc5322: raw,
    })
}

/// Build an RFC 5322 composed message supporting `To`/`Cc`/`Bcc`,
/// `multipart/alternative` (`text/plain` + `text/html`), and optional
/// `multipart/mixed` Base64 attachments (`<= 25 MiB` total).
pub fn build_compose_rfc5322(
    input: &ComposeMimeInput,
) -> Result<BuiltComposeMessage, MailError> {
    let mail_from =
        validate_single_email_address("account_email", &input.account_email)?;
    let from_header =
        format_from_header(&mail_from, input.from_display_name.as_deref())?;

    let mut seen_rcpt = HashSet::new();
    let mut rcpt_to_list = Vec::new();
    let to_addrs = validate_recipient_list(
        "to",
        &input.to,
        &mut seen_rcpt,
        &mut rcpt_to_list,
    )?;
    let cc_addrs = validate_recipient_list(
        "cc",
        &input.cc,
        &mut seen_rcpt,
        &mut rcpt_to_list,
    )?;
    let _bcc_addrs = validate_recipient_list(
        "bcc",
        &input.bcc,
        &mut seen_rcpt,
        &mut rcpt_to_list,
    )?;
    if rcpt_to_list.is_empty() {
        return Err(MailError::InvalidEmail(
            "at least one valid recipient is required".to_owned(),
        ));
    }

    reject_header_injection("Subject", &input.subject)?;
    let subject_trimmed = input.subject.trim().to_owned();
    let subject = if subject_trimmed.is_empty() {
        "(无主题)".to_owned()
    } else {
        subject_trimmed
    };
    let encoded_subject = encode_rfc2047_utf8_base64(&subject);

    let has_visible_html =
        tuulik_core::html_has_visible_content(&input.body_html);
    if input.body_text.trim().is_empty()
        && !has_visible_html
        && input.attachments.is_empty()
    {
        return Err(MailError::Encoding(
            "compose body or attachments must not be empty".to_owned(),
        ));
    }

    let total_att_bytes: usize = input
        .attachments
        .iter()
        .try_fold(0_usize, |acc, p| acc.checked_add(p.bytes.len()))
        .ok_or_else(|| {
            MailError::Encoding("attachment byte total overflow".to_owned())
        })?;
    if total_att_bytes > MAX_COMPOSE_ATTACHMENTS_BYTES {
        return Err(MailError::Encoding(
            "total attachment size exceeds 25 MiB limit".to_owned(),
        ));
    }

    let rfc_message_id = match input.rfc_message_id.as_deref() {
        Some(raw) if !raw.trim().is_empty() => {
            normalize_message_id("Message-ID", raw)?
        }
        _ => generate_tuulik_message_id(&mail_from)?,
    };

    let sent_at = input.sent_at_unix.unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
    });
    let date_header = format_rfc5322_date_utc(sent_at);

    let plain_effective = if input.body_text.trim().is_empty() {
        " "
    } else {
        input.body_text.as_str()
    };
    let plain_b64 = encode_utf8_base64_body(plain_effective);

    let mut raw = String::new();
    let _ = write!(raw, "From: {from_header}\r\n");
    if !to_addrs.is_empty() {
        let to_header: Vec<String> =
            to_addrs.iter().map(|a| format!("<{a}>")).collect();
        let _ = write!(raw, "To: {}\r\n", to_header.join(", "));
    }
    if !cc_addrs.is_empty() {
        let cc_header: Vec<String> =
            cc_addrs.iter().map(|a| format!("<{a}>")).collect();
        let _ = write!(raw, "Cc: {}\r\n", cc_header.join(", "));
    }
    // RFC 5322: `Bcc` is intentionally omitted from message headers.
    let _ = write!(raw, "Subject: {encoded_subject}\r\n");
    let _ = write!(raw, "Date: {date_header}\r\n");
    let _ = write!(raw, "Message-ID: {rfc_message_id}\r\n");
    raw.push_str("MIME-Version: 1.0\r\n");
    raw.push_str("X-Mailer: Tuulik\r\n");

    let (body_content_type, body_payload) = if has_visible_html {
        let html_b64 = encode_utf8_base64_body(&input.body_html);
        let alt_boundary = format!("=_tuulik_alt_{}", Uuid::new_v4().simple());
        let mut alt_block = String::new();
        let _ = write!(alt_block, "--{alt_boundary}\r\n");
        alt_block.push_str("Content-Type: text/plain; charset=UTF-8\r\n");
        alt_block.push_str("Content-Transfer-Encoding: base64\r\n\r\n");
        alt_block.push_str(&plain_b64);
        alt_block.push_str("\r\n");
        let _ = write!(alt_block, "--{alt_boundary}\r\n");
        alt_block.push_str("Content-Type: text/html; charset=UTF-8\r\n");
        alt_block.push_str("Content-Transfer-Encoding: base64\r\n\r\n");
        alt_block.push_str(&html_b64);
        alt_block.push_str("\r\n");
        let _ = write!(alt_block, "--{alt_boundary}--\r\n");
        (
            format!("multipart/alternative; boundary=\"{alt_boundary}\""),
            alt_block,
        )
    } else {
        (
            "text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: base64"
                .to_owned(),
            format!("{plain_b64}\r\n"),
        )
    };

    if input.attachments.is_empty() {
        let _ = write!(raw, "Content-Type: {body_content_type}\r\n\r\n");
        raw.push_str(&body_payload);
    } else {
        let mixed_boundary =
            format!("=_tuulik_mix_{}", Uuid::new_v4().simple());
        let _ = write!(
            raw,
            "Content-Type: multipart/mixed; boundary=\"{mixed_boundary}\"\r\n\r\n"
        );
        let _ = write!(raw, "--{mixed_boundary}\r\n");
        let _ = write!(raw, "Content-Type: {body_content_type}\r\n\r\n");
        raw.push_str(&body_payload);

        for (idx, part) in input.attachments.iter().enumerate() {
            let clean_name = sanitize_attachment_filename(&part.filename, idx);
            let encoded_name = if clean_name.is_ascii() {
                clean_name.replace(['"', '\\'], "")
            } else {
                encode_rfc2047_utf8_base64(&clean_name)
            };
            let clean_mime = sanitize_mime_type(&part.mime_type);
            let att_b64 = encode_bytes_base64_wrapped(&part.bytes);
            let _ = write!(raw, "--{mixed_boundary}\r\n");
            let _ = write!(
                raw,
                "Content-Type: {clean_mime}; name=\"{encoded_name}\"\r\n"
            );
            raw.push_str("Content-Transfer-Encoding: base64\r\n");
            let _ = write!(
                raw,
                "Content-Disposition: attachment; filename=\"{encoded_name}\"\r\n\r\n"
            );
            raw.push_str(&att_b64);
            raw.push_str("\r\n");
        }
        let _ = write!(raw, "--{mixed_boundary}--\r\n");
    }

    Ok(BuiltComposeMessage {
        mail_from,
        rcpt_to_list,
        rfc_message_id,
        subject,
        raw_rfc5322: raw,
    })
}

fn validate_recipient_list(
    field: &str,
    raw_list: &[String],
    seen: &mut HashSet<String>,
    rcpt_out: &mut Vec<String>,
) -> Result<Vec<String>, MailError> {
    let mut field_addrs = Vec::new();
    for raw in raw_list {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let valid = validate_single_email_address(field, trimmed)?;
        field_addrs.push(valid.clone());
        if seen.insert(valid.to_ascii_lowercase()) {
            rcpt_out.push(valid);
        }
    }
    Ok(field_addrs)
}

fn sanitize_attachment_filename(raw: &str, idx: usize) -> String {
    let clean: String = raw
        .chars()
        .filter(|&c| !c.is_control() && !matches!(c, '\0' | '/' | '\\'))
        .collect();
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        format!("attachment-{}", idx + 1)
    } else {
        trimmed.to_owned()
    }
}

fn sanitize_mime_type(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || reject_header_injection("Content-Type", trimmed).is_err()
        || !trimmed.contains('/')
        || trimmed.chars().any(|c| c.is_whitespace() || c == ';')
    {
        "application/octet-stream".to_owned()
    } else {
        trimmed.to_owned()
    }
}
