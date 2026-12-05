//! Three-phase quick-reply persistence, idempotency reservation, `LOCAL_SENT`
//! isolation, and failed-draft retrieval (`JSO-445`).

use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use super::accounts::AccountSyncRecord;
use super::{Storage, parse_db_enum};
use crate::domain::{AuthMode, SyncStatus};
use crate::dto_phase3::{
    FailedReplyDraftDto, SendQuickReplyRequest, SendQuickReplyResponseDto,
};
use crate::error::CoreError;
use crate::service::validate_message_id;
use crate::triage::compute_subject_fingerprint;

/// Reserved `remote_folder` marker isolating locally sent quick replies from
/// remote IMAP `UIDVALIDITY` folder resets.
pub const LOCAL_SENT_REMOTE_FOLDER: &str = "LOCAL_SENT";

/// Hard character cap for quick-reply bodies.
pub const MAX_QUICK_REPLY_CHARS: usize = 4_000;

/// Maximum length for caller-provided `idempotency_key`.
const MAX_IDEMPOTENCY_KEY_CHARS: usize = 128;

/// Prepared quick-reply context returned after Phase 1 short-lock reservation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedQuickReply {
    pub reply_id: String,
    pub idempotency_key: String,
    pub account: AccountSyncRecord,
    pub parent_message_id: String,
    pub recipient_email: String,
    pub subject: String,
    pub body_text: String,
    pub rfc_message_id: String,
    pub parent_rfc_message_id: Option<String>,
    pub parent_references_header: Option<String>,
    pub parent_thread_id: String,
    pub parent_category_id: String,
}

/// Phase 1 quick-reply reservation outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrepareQuickReplyOutcome {
    Ready(Box<PreparedQuickReply>),
    IdempotentExisting(SendQuickReplyResponseDto),
}

/// Phase 3 quick-reply persistence outcome after lock-free SMTP I/O.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FinalizeQuickReplyInput {
    Sent {
        smtp_response: String,
        sent_at: i64,
        snippet: String,
        final_references_header: Option<String>,
    },
    Uncertain {
        sanitized_error: String,
        recorded_at: i64,
    },
    Failed {
        sanitized_error: String,
        recorded_at: i64,
    },
}

impl Storage {
    /// Phase 1 (short lock): validate inputs, enforce idempotency and
    /// single-recipient anti-loop, and atomically reserve `outbound_replies`
    /// with `status = 'sending'`.
    pub fn prepare_quick_reply_send(
        &mut self,
        req: &SendQuickReplyRequest,
        now_secs: i64,
    ) -> Result<PrepareQuickReplyOutcome, CoreError> {
        let parent_message_id = validate_message_id(&req.parent_message_id)?;
        if req.body_text.trim().is_empty() {
            return Err(CoreError::InvalidInput("回复内容不能为空".to_owned()));
        }
        if req.body_text.chars().count() > MAX_QUICK_REPLY_CHARS {
            return Err(CoreError::InvalidInput(format!(
                "回复内容不能超过 {MAX_QUICK_REPLY_CHARS} 个字符"
            )));
        }
        let idempotency_key = match req
            .idempotency_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(key) => {
                if key.chars().count() > MAX_IDEMPOTENCY_KEY_CHARS
                    || key.chars().any(char::is_control)
                {
                    return Err(CoreError::InvalidInput(
                        "invalid idempotencyKey".to_owned(),
                    ));
                }
                key.to_owned()
            }
            None => format!("qr-{}", Uuid::new_v4()),
        };

        let tx = self.conn.transaction()?;

        if let Some(existing) = tx
            .query_row(
                "SELECT id, account_id, recipient_email, rfc_message_id, status, error_message
                 FROM outbound_replies
                 WHERE idempotency_key = ?1",
                params![idempotency_key],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, Option<String>>(5)?,
                    ))
                },
            )
            .optional()?
        {
            let (
                reply_id,
                account_id,
                recipient_email,
                rfc_message_id,
                status,
                error_message,
            ) = existing;
            let sent_message_id = if status == "sent" {
                tx.query_row(
                    "SELECT id FROM messages
                     WHERE account_id = ?1
                       AND rfc_message_id = ?2
                       AND folder_role = 'sent'
                     ORDER BY created_at DESC
                     LIMIT 1",
                    params![account_id, rfc_message_id],
                    |row| row.get::<_, String>(0),
                )
                .optional()?
            } else {
                None
            };
            return Ok(PrepareQuickReplyOutcome::IdempotentExisting(
                SendQuickReplyResponseDto {
                    reply_id,
                    status,
                    recipient_email,
                    sent_message_id,
                    rfc_message_id: Some(rfc_message_id),
                    error_message,
                },
            ));
        }

        let parent_row = tx
            .query_row(
                "SELECT
                    m.thread_id, m.from_email, m.reply_to_email, m.subject,
                    m.rfc_message_id, m.references_header, m.category_id,
                    a.id, a.email, a.display_name, a.provider_id, a.auth_mode,
                    a.credential_ref, a.imap_host, a.imap_port, a.smtp_host,
                    a.smtp_port, a.max_concurrency, a.sync_status, a.last_sync_at
                 FROM messages m
                 JOIN accounts a ON a.id = m.account_id
                 WHERE m.id = ?1
                   AND m.is_deleted_local = 0
                   AND m.folder_role != 'expunged'",
                params![parent_message_id],
                |row| {
                    let auth_raw: String = row.get(11)?;
                    let imap_port_i64: i64 = row.get(14)?;
                    let smtp_port_i64: i64 = row.get(16)?;
                    let conc_i64: i64 = row.get(17)?;
                    let sync_raw: String = row.get(18)?;
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, Option<String>>(4)?,
                        row.get::<_, Option<String>>(5)?,
                        row.get::<_, String>(6)?,
                        AccountSyncRecord {
                            id: row.get(7)?,
                            email: row.get(8)?,
                            display_name: row.get(9)?,
                            provider_id: row.get(10)?,
                            auth_mode: parse_db_enum(
                                11,
                                &auth_raw,
                                AuthMode::from_db,
                            )?,
                            credential_ref: row.get(12)?,
                            imap_host: row.get(13)?,
                            imap_port: u16::try_from(imap_port_i64)
                                .unwrap_or(993),
                            smtp_host: row.get(15)?,
                            smtp_port: u16::try_from(smtp_port_i64)
                                .unwrap_or(465),
                            max_concurrency: u8::try_from(conc_i64.max(1))
                                .unwrap_or(2),
                            sync_status: parse_db_enum(
                                18,
                                &sync_raw,
                                SyncStatus::from_db,
                            )?,
                            last_sync_at: row.get(19)?,
                        },
                    ))
                },
            )
            .optional()?
            .ok_or_else(|| {
                CoreError::NotFound(format!(
                    "parent message `{parent_message_id}` not found"
                ))
            })?;

        let (
            parent_thread_id,
            from_email,
            reply_to_email,
            parent_subject,
            parent_rfc_message_id,
            parent_references_header,
            parent_category_id,
            account,
        ) = parent_row;

        let recipient_email = resolve_single_recipient(
            &account.email,
            &from_email,
            reply_to_email.as_deref(),
        )?;
        let subject = build_deduped_reply_subject(&parent_subject)?;
        let rfc_message_id = generate_message_id_for_account(&account.email)?;
        let reply_id = format!("rep-{}", Uuid::new_v4());

        tx.execute(
            "INSERT INTO outbound_replies (
                id, idempotency_key, account_id, parent_message_id,
                recipient_email, subject, body_text, rfc_message_id,
                status, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'sending', ?9)",
            params![
                reply_id,
                idempotency_key,
                account.id,
                parent_message_id,
                recipient_email,
                subject,
                req.body_text,
                rfc_message_id,
                now_secs,
            ],
        )?;
        tx.commit()?;

        Ok(PrepareQuickReplyOutcome::Ready(Box::new(
            PreparedQuickReply {
                reply_id,
                idempotency_key,
                account,
                parent_message_id: parent_message_id.to_owned(),
                recipient_email,
                subject,
                body_text: req.body_text.clone(),
                rfc_message_id,
                parent_rfc_message_id,
                parent_references_header,
                parent_thread_id,
                parent_category_id,
            },
        )))
    }

    /// Phase 3 (short lock): atomically persist SMTP delivery outcome, insert
    /// isolated `LOCAL_SENT` message row on success, and write a sanitized
    /// audit log entry.
    pub fn finalize_quick_reply_send(
        &mut self,
        prepared: &PreparedQuickReply,
        outcome: &FinalizeQuickReplyInput,
    ) -> Result<SendQuickReplyResponseDto, CoreError> {
        let tx = self.conn.transaction()?;
        let response = match outcome {
            FinalizeQuickReplyInput::Sent {
                smtp_response,
                sent_at,
                snippet,
                final_references_header,
            } => {
                tx.execute(
                    "UPDATE outbound_replies
                     SET status = 'sent',
                         smtp_response = ?2,
                         error_message = NULL,
                         sent_at = ?3
                     WHERE id = ?1",
                    params![prepared.reply_id, smtp_response, sent_at],
                )?;

                let next_neg_uid: i64 = tx.query_row(
                    "SELECT MIN(0, COALESCE(MIN(remote_uid), 0)) - 1
                     FROM messages
                     WHERE account_id = ?1
                       AND remote_folder = 'LOCAL_SENT'",
                    params![prepared.account.id],
                    |row| row.get(0),
                )?;

                let sent_msg_id = format!("msg-{}", Uuid::new_v4());
                let from_domain = prepared
                    .account
                    .email
                    .split_once('@')
                    .map_or("unknown", |(_, d)| d)
                    .to_ascii_lowercase();
                let to_json =
                    serde_json::to_string(&[&prepared.recipient_email])?;
                let subject_fingerprint =
                    compute_subject_fingerprint(&prepared.subject);
                let valid_category = tx
                    .query_row(
                        "SELECT id FROM categories WHERE id = ?1",
                        params![prepared.parent_category_id],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()?
                    .unwrap_or_else(|| "work".to_owned());

                tx.execute(
                    "INSERT INTO messages (
                        id, account_id, remote_folder, remote_uid,
                        remote_uid_valid, thread_id, rfc_message_id,
                        in_reply_to, references_header, from_name, from_email,
                        from_domain, to_json, cc_json, subject,
                        subject_fingerprint, snippet, body_text,
                        attachments_json, folder_role, is_read, is_starred,
                        category_id, urgency, triage_source, received_at,
                        created_at
                     ) VALUES (
                        ?1, ?2, ?3, ?4, 0, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12,
                        '[]', ?13, ?14, ?15, ?16, '[]', 'sent', 1, 0, ?17,
                        'silent', 'fallback', ?18, ?18
                     )",
                    params![
                        sent_msg_id,
                        prepared.account.id,
                        LOCAL_SENT_REMOTE_FOLDER,
                        next_neg_uid,
                        prepared.parent_thread_id,
                        prepared.rfc_message_id,
                        prepared.parent_rfc_message_id,
                        final_references_header,
                        prepared.account.display_name,
                        prepared.account.email,
                        from_domain,
                        to_json,
                        prepared.subject,
                        subject_fingerprint,
                        snippet,
                        prepared.body_text,
                        valid_category,
                        sent_at,
                    ],
                )?;

                let audit_id = format!("aud-{}", Uuid::new_v4());
                let detail_json = serde_json::json!({
                    "replyId": prepared.reply_id,
                    "accountId": prepared.account.id,
                    "parentMessageId": prepared.parent_message_id,
                    "sentMessageId": sent_msg_id,
                    "status": "sent",
                })
                .to_string();
                tx.execute(
                    "INSERT INTO audit_logs (
                        id, actor, action, affected_count, os_auth_verified,
                        detail_json, created_at
                     ) VALUES (?1, 'user', 'quick_reply.send', 1, 0, ?2, ?3)",
                    params![audit_id, detail_json, sent_at],
                )?;

                SendQuickReplyResponseDto {
                    reply_id: prepared.reply_id.clone(),
                    status: "sent".to_owned(),
                    recipient_email: prepared.recipient_email.clone(),
                    sent_message_id: Some(sent_msg_id),
                    rfc_message_id: Some(prepared.rfc_message_id.clone()),
                    error_message: None,
                }
            }
            FinalizeQuickReplyInput::Uncertain {
                sanitized_error,
                recorded_at,
            } => {
                tx.execute(
                    "UPDATE outbound_replies
                     SET status = 'uncertain',
                         error_message = ?2
                     WHERE id = ?1",
                    params![prepared.reply_id, sanitized_error],
                )?;
                let audit_id = format!("aud-{}", Uuid::new_v4());
                let detail_json = serde_json::json!({
                    "replyId": prepared.reply_id,
                    "accountId": prepared.account.id,
                    "parentMessageId": prepared.parent_message_id,
                    "status": "uncertain",
                })
                .to_string();
                tx.execute(
                    "INSERT INTO audit_logs (
                        id, actor, action, affected_count, os_auth_verified,
                        detail_json, created_at
                     ) VALUES (?1, 'user', 'quick_reply.send', 0, 0, ?2, ?3)",
                    params![audit_id, detail_json, recorded_at],
                )?;

                SendQuickReplyResponseDto {
                    reply_id: prepared.reply_id.clone(),
                    status: "uncertain".to_owned(),
                    recipient_email: prepared.recipient_email.clone(),
                    sent_message_id: None,
                    rfc_message_id: Some(prepared.rfc_message_id.clone()),
                    error_message: Some(sanitized_error.clone()),
                }
            }
            FinalizeQuickReplyInput::Failed {
                sanitized_error,
                recorded_at,
            } => {
                tx.execute(
                    "UPDATE outbound_replies
                     SET status = 'failed',
                         error_message = ?2
                     WHERE id = ?1",
                    params![prepared.reply_id, sanitized_error],
                )?;
                let audit_id = format!("aud-{}", Uuid::new_v4());
                let detail_json = serde_json::json!({
                    "replyId": prepared.reply_id,
                    "accountId": prepared.account.id,
                    "parentMessageId": prepared.parent_message_id,
                    "status": "failed",
                })
                .to_string();
                tx.execute(
                    "INSERT INTO audit_logs (
                        id, actor, action, affected_count, os_auth_verified,
                        detail_json, created_at
                     ) VALUES (?1, 'user', 'quick_reply.send', 0, 0, ?2, ?3)",
                    params![audit_id, detail_json, recorded_at],
                )?;

                SendQuickReplyResponseDto {
                    reply_id: prepared.reply_id.clone(),
                    status: "failed".to_owned(),
                    recipient_email: prepared.recipient_email.clone(),
                    sent_message_id: None,
                    rfc_message_id: Some(prepared.rfc_message_id.clone()),
                    error_message: Some(sanitized_error.clone()),
                }
            }
        };

        tx.commit()?;
        Ok(response)
    }

    /// Fetch a stored outbound reply draft by `reply_id` (used when opening a
    /// failed/uncertain quick-reply receipt notification).
    pub fn get_outbound_reply(
        &self,
        reply_id: &str,
    ) -> Result<Option<FailedReplyDraftDto>, CoreError> {
        let trimmed = reply_id.trim();
        if trimmed.is_empty()
            || trimmed.len() > 256
            || trimmed.chars().any(char::is_control)
        {
            return Err(CoreError::InvalidInput("invalid replyId".to_owned()));
        }

        self.conn
            .query_row(
                "SELECT
                    id, account_id, parent_message_id, recipient_email,
                    subject, body_text, status, error_message, created_at
                 FROM outbound_replies
                 WHERE id = ?1",
                params![trimmed],
                |row| {
                    Ok(FailedReplyDraftDto {
                        reply_id: row.get(0)?,
                        account_id: row.get(1)?,
                        parent_message_id: row.get(2)?,
                        recipient_email: row.get(3)?,
                        subject: row.get(4)?,
                        body_text: row.get(5)?,
                        status: row.get(6)?,
                        error_message: row.get(7)?,
                        created_at: row.get(8)?,
                    })
                },
            )
            .optional()
            .map_err(CoreError::from)
    }
}

fn resolve_single_recipient(
    account_email: &str,
    from_email: &str,
    reply_to_email: Option<&str>,
) -> Result<String, CoreError> {
    let account = validate_single_plain_email("account_email", account_email)?;
    let chosen = reply_to_email
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| from_email.trim());
    let recipient = validate_single_plain_email("recipient", chosen)?;
    if recipient.eq_ignore_ascii_case(&account) {
        return Err(CoreError::InvalidInput(
            "不能向当前发信账号自身发送快速回复".to_owned(),
        ));
    }
    Ok(recipient)
}

fn validate_single_plain_email(
    field: &str,
    raw: &str,
) -> Result<String, CoreError> {
    if raw.chars().any(|c| {
        c.is_control()
            || c.is_whitespace()
            || matches!(c, '<' | '>' | ',' | ';' | '"' | '\\')
    }) {
        return Err(CoreError::InvalidInput(format!(
            "{field} must be a single valid email address"
        )));
    }
    let trimmed = raw.trim();
    let Some((local, domain)) = trimmed.split_once('@') else {
        return Err(CoreError::InvalidInput(format!("{field} is missing `@`")));
    };
    if local.is_empty()
        || domain.is_empty()
        || domain.contains('@')
        || !domain.contains('.')
        || domain.contains("..")
        || domain.starts_with('.')
        || domain.ends_with('.')
    {
        return Err(CoreError::InvalidInput(format!(
            "{field} has invalid email format"
        )));
    }
    Ok(trimmed.to_owned())
}

fn build_deduped_reply_subject(raw_subject: &str) -> Result<String, CoreError> {
    if raw_subject.chars().any(|c| {
        matches!(c, '\r' | '\n' | '\0') || (c.is_control() && c != '\t')
    }) {
        return Err(CoreError::InvalidInput(
            "subject contains forbidden control characters".to_owned(),
        ));
    }
    let unfolded = raw_subject.replace('\t', " ");
    let mut rest = unfolded.trim();
    loop {
        let trimmed = rest.trim_start();
        if trimmed
            .get(..3)
            .is_some_and(|p| p.eq_ignore_ascii_case("re:"))
        {
            rest = &trimmed[3..];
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

fn generate_message_id_for_account(
    account_email: &str,
) -> Result<String, CoreError> {
    let valid = validate_single_plain_email("account_email", account_email)?;
    let (_, domain) = valid.split_once('@').ok_or_else(|| {
        CoreError::InvalidInput("account email missing domain".to_owned())
    })?;
    Ok(format!("<tuulik-{}@{domain}>", Uuid::new_v4()))
}
