//! Category and message DAO operations (`list_messages`, `get_message_detail`,
//! `mark_message_read`, rich upsert with HTML sanitization).

use std::collections::{BTreeMap, BTreeSet};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rusqlite::{OptionalExtension, params, params_from_iter};
use zeroize::Zeroizing;

use super::accounts::{AccountSyncRecord, SyncCheckpointRecord};
use super::{Storage, parse_db_enum};
use crate::cleanup::MessageUnsubscribeInfo;
use crate::domain::{FolderRole, Urgency};
use crate::dto::{
    AccountFolderCountsDto, BatchItemErrorDto, CategorySummaryDto,
    FolderCountsDto, GetThreadMessagesRequest, ListMessagesRequest,
    MessageAttachmentDto, MessageBatchActionStatus, MessageDetailDto,
    MessageFolderActionResponseDto, MessageListResponseDto, MessageSummaryDto,
    NewAuditLog, NewCategory, NewMessage, NewMessageRecord,
    SetMessageStarredResponseDto, ThreadMessageDirection, ThreadMessageItemDto,
    ThreadMessagesResponseDto,
};
use crate::error::CoreError;
use crate::sanitizer::sanitize_email_html;
use crate::service::validate_message_id;
use crate::triage::{
    CURRENT_TRIAGE_CLEAN_VERSION, clean_message_body_for_triage,
    compute_subject_fingerprint,
};

/// Context needed to locate and decode a single email attachment over IMAP.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachmentFetchContext {
    pub account: AccountSyncRecord,
    pub remote_folder: String,
    pub remote_uid: u32,
    pub attachments: Vec<MessageAttachmentDto>,
}
const MAX_LIST_LIMIT: u32 = 200;
const MESSAGE_CURSOR_PREFIX: &str = "v1";

/// Normalize an optional `account_id` filter so `None`, `""`, whitespace-only,
/// and case-insensitive `"all"` all map consistently to `None` (unified scope).
pub(crate) fn normalize_optional_account_id(
    account_id: Option<&str>,
) -> Option<&str> {
    account_id
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"))
}

/// Stored HTML/text source loaded for `tuulik-mail://` sandboxed rendering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredMessageHtml {
    pub id: String,
    pub subject: String,
    pub body_text: String,
    pub body_html_sanitized: Option<String>,
    pub extracted_otp: Option<String>,
}

/// Canonical `tuulik-mail://` URL for viewing message `message_id` inside the
/// sandboxed iframe reader.
pub fn build_sanitized_html_url(
    message_id: &str,
    allow_remote_images: bool,
) -> String {
    let flag = u8::from(allow_remote_images);
    format!("tuulik-mail://localhost/message/{message_id}?remoteImages={flag}")
}

const DEFAULT_LIST_LIMIT: u32 = 40;

impl Storage {
    /// Insert or update a category definition.
    pub fn upsert_category(
        &self,
        category: &NewCategory,
    ) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO categories (
                id, name, description_prompt, default_urgency,
                color_token, is_builtin, sort_order
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                description_prompt = excluded.description_prompt,
                default_urgency = excluded.default_urgency,
                color_token = excluded.color_token,
                sort_order = excluded.sort_order",
            params![
                category.id,
                category.name,
                category.description_prompt,
                category.default_urgency.as_str(),
                category.color_token,
                i32::from(category.is_builtin),
                category.sort_order,
            ],
        )?;
        Ok(())
    }

    /// List categories with live total and unread counts for inbox messages.
    pub fn list_categories(
        &self,
    ) -> Result<Vec<CategorySummaryDto>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT
                c.id,
                c.name,
                c.description_prompt,
                c.default_urgency,
                c.default_merge,
                COALESCE(SUM(CASE
                    WHEN m.id IS NOT NULL
                         AND m.folder_role = 'inbox'
                         AND m.is_read = 0
                         AND m.is_deleted_local = 0
                    THEN 1 ELSE 0 END), 0) AS unread_count,
                COALESCE(SUM(CASE
                    WHEN m.id IS NOT NULL
                         AND m.folder_role = 'inbox'
                         AND m.is_deleted_local = 0
                    THEN 1 ELSE 0 END), 0) AS total_count,
                c.color_token,
                c.is_builtin,
                c.sort_order
             FROM categories c
             LEFT JOIN messages m ON m.category_id = c.id
             GROUP BY c.id
             ORDER BY c.sort_order ASC, c.name ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let urgency_raw: String = row.get(3)?;
            let merge_int: i64 = row.get(4)?;
            let unread_i64: i64 = row.get(5)?;
            let total_i64: i64 = row.get(6)?;
            let builtin_int: i64 = row.get(8)?;
            Ok(CategorySummaryDto {
                id: row.get(0)?,
                name: row.get(1)?,
                description_prompt: row.get(2)?,
                default_urgency: parse_db_enum(
                    3,
                    &urgency_raw,
                    Urgency::from_db,
                )?,
                default_merge: merge_int != 0,
                unread_count: unread_i64.max(0) as u32,
                total_count: total_i64.max(0) as u32,
                color_token: row.get(7)?,
                is_builtin: builtin_int != 0,
                sort_order: row.get(9)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Insert a message (FTS5 index is updated automatically via trigger).
    pub fn insert_message(&self, msg: &NewMessage) -> Result<(), CoreError> {
        let subject_fingerprint = compute_subject_fingerprint(&msg.subject);
        let clean_body = clean_message_body_for_triage(&msg.body_text, None);
        self.conn.execute(
            "INSERT INTO messages (
                id, account_id, remote_uid, thread_id, from_name, from_email,
                from_domain, subject, subject_fingerprint, snippet, body_text,
                triage_body_clean, triage_clean_version, is_read, is_starred,
                category_id, urgency, triage_source, received_at, created_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                ?15, ?16, ?17, ?18, ?19, ?19
            )",
            params![
                msg.id,
                msg.account_id,
                msg.remote_uid,
                msg.thread_id,
                msg.from_name,
                msg.from_email,
                msg.from_domain,
                msg.subject,
                subject_fingerprint,
                msg.snippet,
                msg.body_text,
                clean_body,
                CURRENT_TRIAGE_CLEAN_VERSION,
                i32::from(msg.is_read),
                i32::from(msg.is_starred),
                msg.category_id,
                msg.urgency.as_str(),
                msg.triage_source.as_str(),
                msg.received_at,
            ],
        )?;
        Ok(())
    }

    /// Upsert a rich message record, sanitizing any HTML body with
    /// `allow_remote_images = false` so untrusted XSS/tracking pixels are
    /// stripped prior to persistence.
    ///
    /// On conflict for `(account_id, remote_folder, remote_uid)`, preserves
    /// existing local `category_id`, `urgency`, and `folder_role` so CONDSTORE
    /// re-syncs never clobber user or AI triage classifications.
    pub fn upsert_message_record(
        &self,
        msg: &NewMessageRecord,
    ) -> Result<(), CoreError> {
        upsert_message_on_conn(&self.conn, msg, "INBOX")
    }

    /// Upsert a single message record into an explicit `remote_folder` (such as
    /// `LOCAL_SENT`).
    pub fn upsert_message_record_in_folder(
        &self,
        msg: &NewMessageRecord,
        remote_folder: &str,
    ) -> Result<(), CoreError> {
        upsert_message_on_conn(&self.conn, msg, remote_folder)
    }

    /// Atomically apply a synced folder batch inside a single `SQLite`
    /// transaction: optional `UIDVALIDITY` folder message reset, bulk message
    /// upserts (preserving existing local `category_id`/`urgency`), and
    /// sync-checkpoint update.
    pub fn apply_synced_folder_batch(
        &mut self,
        account_id: &str,
        uid_validity_reset: bool,
        messages: &[NewMessageRecord],
        checkpoint: &SyncCheckpointRecord,
    ) -> Result<u32, CoreError> {
        self.apply_synced_folder_batch_with_role(
            account_id,
            uid_validity_reset,
            messages,
            checkpoint,
            None,
        )
    }

    /// Atomically apply a synced folder batch with an optional explicit
    /// [`FolderRole`], deleting any legacy `__absent__:<role>` sentinel row in
    /// the same transaction when persisting a real remote folder slice.
    pub fn apply_synced_folder_batch_with_role(
        &mut self,
        account_id: &str,
        uid_validity_reset: bool,
        messages: &[NewMessageRecord],
        checkpoint: &SyncCheckpointRecord,
        explicit_role: Option<FolderRole>,
    ) -> Result<u32, CoreError> {
        let remote_folder = if checkpoint.folder.trim().is_empty() {
            "INBOX"
        } else {
            checkpoint.folder.trim()
        };
        let tx = self.conn.transaction()?;
        if uid_validity_reset {
            tx.execute(
                "DELETE FROM messages
                 WHERE account_id = ?1
                   AND remote_folder = ?2
                   AND remote_folder != 'LOCAL_SENT'",
                params![account_id, remote_folder],
            )?;
        }
        let mut ingested = 0_u32;
        for msg in messages {
            upsert_message_on_conn(&tx, msg, remote_folder)?;
            ingested = ingested.saturating_add(1);
        }
        tx.execute(
            "INSERT INTO sync_checkpoints (
                account_id, folder, uid_validity, highest_modseq,
                last_seen_uid, updated_at, initial_sync_completed,
                backfill_oldest_uid, backfill_target_uid
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(account_id, folder) DO UPDATE SET
                uid_validity = excluded.uid_validity,
                highest_modseq = excluded.highest_modseq,
                last_seen_uid = excluded.last_seen_uid,
                updated_at = excluded.updated_at,
                initial_sync_completed = excluded.initial_sync_completed,
                backfill_oldest_uid = excluded.backfill_oldest_uid,
                backfill_target_uid = excluded.backfill_target_uid",
            params![
                checkpoint.account_id,
                checkpoint.folder,
                checkpoint.uid_validity.map(i64::from),
                checkpoint
                    .highest_modseq
                    .map(|v| i64::try_from(v).unwrap_or(i64::MAX)),
                i64::from(checkpoint.last_seen_uid),
                checkpoint.updated_at,
                i32::from(checkpoint.initial_sync_completed),
                checkpoint.backfill_oldest_uid.map(i64::from),
                checkpoint.backfill_target_uid.map(i64::from),
            ],
        )?;
        if !remote_folder.starts_with("__absent__:") {
            let resolved_role = explicit_role
                .or_else(|| messages.first().and_then(|m| m.folder_role))
                .or_else(|| {
                    super::accounts::map_checkpoint_folder_to_role(
                        remote_folder,
                    )
                });
            if let Some(role) = resolved_role {
                let sentinel_folder = format!("__absent__:{}", role.as_str());
                tx.execute(
                    "DELETE FROM sync_checkpoints WHERE account_id = ?1 AND folder = ?2",
                    params![checkpoint.account_id, sentinel_folder],
                )?;
            }
        }
        tx.commit()?;
        Ok(ingested)
    }

    /// Paginated message query supporting optional `account_id`,
    /// `category_id`, `folder_role` (defaults to `"inbox"`), `unread_only`,
    /// `limit`, `cursor` (Keyset `v1:<ts>:<base64url(id)>`), and legacy
    /// `offset` (mutually exclusive with `cursor`).
    pub fn list_messages(
        &self,
        req: &ListMessagesRequest,
    ) -> Result<MessageListResponseDto, CoreError> {
        let offset = req.offset.unwrap_or(0);
        if req.cursor.is_some() && offset > 0 {
            return Err(CoreError::InvalidInput(
                "cannot specify both cursor and non-zero offset".to_owned(),
            ));
        }
        let decoded_cursor = req
            .cursor
            .as_deref()
            .map(decode_message_cursor)
            .transpose()?;

        let limit = req
            .limit
            .unwrap_or(DEFAULT_LIST_LIMIT)
            .clamp(1, MAX_LIST_LIMIT);
        let limit_plus_one = i64::from(limit) + 1;

        let group_by_thread = req.group_by_thread.unwrap_or(false);
        let mask_otp = self.get_privacy_settings()?.mask_otp_in_display;

        let (total, mut items) = if group_by_thread {
            let (base_where, base_params) =
                build_list_messages_filter(req, None)?;
            let count_sql = format!(
                "SELECT COUNT(DISTINCT m.account_id || char(31) || m.thread_id)
                 FROM messages m
                 WHERE {base_where}"
            );
            let total_i64: i64 = self.conn.query_row(
                &count_sql,
                params_from_iter(base_params),
                |row| row.get(0),
            )?;

            let (rep_where, mut list_params) =
                build_list_messages_filter(req, None)?;
            let mut outer_where = String::from("r.rn = 1");
            if let Some((c_ts, c_id)) = decoded_cursor.as_ref() {
                outer_where.push_str(
                    " AND (r.received_at < ? OR (r.received_at = ? AND r.id < ?))",
                );
                list_params.push(rusqlite::types::Value::Integer(*c_ts));
                list_params.push(rusqlite::types::Value::Integer(*c_ts));
                list_params.push(rusqlite::types::Value::Text(c_id.clone()));
            }
            list_params.push(rusqlite::types::Value::Integer(limit_plus_one));
            let pagination_clause = if decoded_cursor.is_some() {
                "LIMIT ?"
            } else {
                list_params
                    .push(rusqlite::types::Value::Integer(i64::from(offset)));
                "LIMIT ? OFFSET ?"
            };
            let list_sql = format!(
                "WITH filtered AS (
                    SELECT
                        m.id, m.account_id, m.thread_id, m.from_name, m.from_email,
                        m.subject, m.snippet, m.category_id, m.urgency, m.is_read,
                        m.is_starred, m.attachments_json, m.received_at, m.folder_role,
                        m.subject_fingerprint, m.extracted_otp, m.merge_eligible,
                        ROW_NUMBER() OVER (
                            PARTITION BY m.account_id, m.thread_id
                            ORDER BY m.received_at DESC, m.id DESC
                        ) AS rn
                    FROM messages m
                    WHERE {rep_where}
                ),
                agg AS (
                    SELECT
                        account_id,
                        thread_id,
                        COUNT(*) AS thread_count,
                        SUM(CASE WHEN is_read = 0 THEN 1 ELSE 0 END) AS thread_unread_count,
                        MAX(CASE WHEN is_starred != 0 THEN 1 ELSE 0 END) AS thread_has_starred,
                        MAX(CASE WHEN attachments_json IS NOT NULL AND attachments_json != '[]' AND attachments_json != '' THEN 1 ELSE 0 END) AS thread_has_attachments
                    FROM filtered
                    GROUP BY account_id, thread_id
                )
                SELECT
                    r.id, r.account_id, r.thread_id, r.from_name, r.from_email,
                    r.subject, r.snippet, r.category_id, r.urgency, r.is_read,
                    r.is_starred, r.attachments_json, r.received_at, r.folder_role,
                    r.subject_fingerprint, r.extracted_otp, r.merge_eligible,
                    a.thread_count, a.thread_unread_count, a.thread_has_starred,
                    a.thread_has_attachments
                FROM filtered r
                JOIN agg a ON a.account_id = r.account_id AND a.thread_id = r.thread_id
                WHERE {outer_where}
                ORDER BY r.received_at DESC, r.id DESC
                {pagination_clause}"
            );
            let mut stmt = self.conn.prepare(&list_sql)?;
            let rows = stmt
                .query_map(params_from_iter(list_params), |row| {
                    map_grouped_message_summary_row(row, mask_otp)
                })?;
            let mut list = rows.collect::<Result<Vec<_>, _>>()?;
            for item in &mut list {
                if item.thread_count > 1 {
                    item.thread_participants = self.load_thread_participants(
                        &item.account_id,
                        &item.thread_id,
                    )?;
                } else {
                    let name = item
                        .from_name
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(&item.from_email);
                    item.thread_participants = vec![name.to_owned()];
                }
            }
            (total_i64.max(0) as u64, list)
        } else {
            let (count_where, count_params) =
                build_list_messages_filter(req, None)?;
            let count_sql = format!(
                "SELECT COUNT(*)
                 FROM messages m
                 WHERE {count_where}"
            );
            let total_i64: i64 = self.conn.query_row(
                &count_sql,
                params_from_iter(count_params),
                |row| row.get(0),
            )?;

            let (list_sql, list_params) = build_list_messages_query_sql(
                req,
                decoded_cursor.as_ref(),
                limit_plus_one,
                offset,
            )?;
            let mut stmt = self.conn.prepare(&list_sql)?;
            let rows = stmt
                .query_map(params_from_iter(list_params), |row| {
                    map_message_summary_row_with_mask(row, mask_otp)
                })?;
            let list = rows.collect::<Result<Vec<_>, _>>()?;
            (total_i64.max(0) as u64, list)
        };

        let has_more = items.len() > limit as usize;
        if has_more {
            items.truncate(limit as usize);
        }
        let next_cursor = if has_more {
            items
                .last()
                .map(|last| encode_message_cursor(last.received_at, &last.id))
        } else {
            None
        };
        Ok(MessageListResponseDto {
            items,
            total,
            has_more,
            next_cursor,
        })
    }

    /// Fetch full detail for a single message including recipients,
    /// attachments, remote image counts, and the `tuulik-mail://` sandbox URL.
    ///
    /// Projects only `has_otp` (`extracted_otp IS NOT NULL AND TRIM(extracted_otp) != ''`);
    /// never exposes plaintext OTP codes inside [`MessageDetailDto`].
    pub fn get_message_detail(
        &self,
        message_id: &str,
    ) -> Result<Option<MessageDetailDto>, CoreError> {
        let row_opt = self.conn
            .query_row(
                "SELECT
                    id, account_id, thread_id, from_name, from_email,
                    to_json, cc_json, subject, category_id, urgency,
                    is_read, is_starred, received_at, body_text,
                    has_remote_images, remote_image_count, attachments_json,
                    folder_role,
                    (extracted_otp IS NOT NULL AND TRIM(extracted_otp) != '') AS has_otp,
                    body_truncated,
                    extracted_otp
                 FROM messages
                 WHERE id = ?1 AND is_deleted_local = 0",
                params![message_id],
                |row| {
                    let id: String = row.get(0)?;
                    let to_raw: String = row.get(5)?;
                    let cc_raw: String = row.get(6)?;
                    let urgency_raw: String = row.get(9)?;
                    let is_read_int: i64 = row.get(10)?;
                    let is_starred_int: i64 = row.get(11)?;
                    let has_remote_int: i64 = row.get(14)?;
                    let remote_count_i64: i64 = row.get(15)?;
                    let att_raw: String = row.get(16)?;
                    let has_otp_int: i64 = row.get(18)?;
                    let body_truncated_int: i64 = row.get(19)?;
                    let extracted_otp: Option<String> = row.get(20)?;
                    let raw_subject: String = row.get(7)?;
                    let raw_body: String = row.get(13)?;

                    let to_emails: Vec<String> =
                        serde_json::from_str(&to_raw).unwrap_or_default();
                    let cc_emails: Vec<String> =
                        serde_json::from_str(&cc_raw).unwrap_or_default();
                    let attachments: Vec<MessageAttachmentDto> =
                        serde_json::from_str(&att_raw).unwrap_or_default();

                    Ok((
                        extracted_otp,
                        MessageDetailDto {
                            sanitized_html_url: build_sanitized_html_url(
                                &id, false,
                            ),
                            id,
                            account_id: row.get(1)?,
                            thread_id: row.get(2)?,
                            from_name: row.get(3)?,
                            from_email: row.get(4)?,
                            to_emails,
                            cc_emails,
                            subject: raw_subject,
                            category_id: row.get(8)?,
                            urgency: parse_db_enum(
                                9,
                                &urgency_raw,
                                Urgency::from_db,
                            )?,
                            is_read: is_read_int != 0,
                            is_starred: is_starred_int != 0,
                            folder_role: row.get(17)?,
                            received_at: row.get(12)?,
                            body_text: raw_body,
                            has_remote_images: has_remote_int != 0,
                            remote_image_count: remote_count_i64.max(0) as usize,
                            attachments,
                            has_otp: has_otp_int != 0,
                            body_truncated: body_truncated_int != 0,
                        },
                    ))
                },
            )
            .optional()?;
        let Some((extracted_otp, mut detail)) = row_opt else {
            return Ok(None);
        };
        if self.get_privacy_settings()?.mask_otp_in_display {
            let subj_hint = detail.subject.clone();
            let body_hint = detail.body_text.clone();
            detail.subject = crate::triage::redact_otp_in_text(
                &detail.subject,
                extracted_otp.as_deref(),
                crate::triage::OTP_DISPLAY_MASK,
                &subj_hint,
                &body_hint,
            )
            .0;
            detail.body_text = crate::triage::redact_otp_in_text(
                &detail.body_text,
                extracted_otp.as_deref(),
                crate::triage::OTP_DISPLAY_MASK,
                &subj_hint,
                &body_hint,
            )
            .0;
        }
        if is_generic_provider_sender_name(
            detail.from_name.as_deref(),
            &detail.from_email,
        ) && let Some(resolved) = self.resolve_canonical_sender_name(
            &detail.account_id,
            &detail.from_email,
        )? {
            detail.from_name = Some(resolved);
        }
        Ok(Some(detail))
    }

    /// Load the stored plaintext OTP secret for `message_id` inside a
    /// zeroizing buffer (strictly restricted to in-process desktop runtime).
    pub fn get_message_otp_secret(
        &self,
        message_id: &str,
    ) -> Result<Option<Zeroizing<String>>, CoreError> {
        let raw: Option<Option<String>> = self
            .conn
            .query_row(
                "SELECT extracted_otp
                 FROM messages
                 WHERE id = ?1 AND is_deleted_local = 0",
                params![message_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(raw
            .flatten()
            .filter(|code| !code.trim().is_empty())
            .map(Zeroizing::new))
    }

    /// Query chronological messages belonging to a conversation thread.
    pub fn get_thread_messages(
        &self,
        req: &GetThreadMessagesRequest,
    ) -> Result<Option<ThreadMessagesResponseDto>, CoreError> {
        let (account_id, thread_id): (String, String) = if let Some(mid) = req
            .message_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let valid = validate_message_id(mid)?;
            let found = self
                .conn
                .query_row(
                    "SELECT account_id, thread_id FROM messages
                         WHERE id = ?1 AND is_deleted_local = 0",
                    params![valid],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some(pair) = found else {
                return Ok(None);
            };
            pair
        } else if let Some(tid) = req
            .thread_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let found = self
                .conn
                .query_row(
                    "SELECT account_id, thread_id FROM messages
                         WHERE thread_id = ?1 AND is_deleted_local = 0
                         ORDER BY received_at DESC
                         LIMIT 1",
                    params![tid],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some(pair) = found else {
                return Ok(None);
            };
            pair
        } else {
            return Err(CoreError::InvalidInput(
                "messageId or threadId is required".to_owned(),
            ));
        };

        let account_email: String = self
            .conn
            .query_row(
                "SELECT email FROM accounts WHERE id = ?1",
                params![account_id],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or_default();
        let mask_otp = self.get_privacy_settings()?.mask_otp_in_display;

        let filter_clause = if req.include_trashed_or_spam {
            "m.folder_role != 'expunged'"
        } else {
            "m.folder_role NOT IN ('trash', 'spam', 'expunged')"
        };
        let sql = format!(
            "SELECT
                m.id, m.account_id, m.thread_id, m.from_name, m.from_email,
                m.to_json, m.cc_json, m.subject, m.snippet, m.category_id,
                m.urgency, m.is_read, m.is_starred, m.folder_role,
                m.received_at, m.body_text, m.has_remote_images,
                m.remote_image_count, m.attachments_json, m.extracted_otp,
                m.body_truncated
             FROM messages m
             WHERE m.account_id = ?1
               AND m.thread_id = ?2
               AND m.is_deleted_local = 0
               AND {filter_clause}
             ORDER BY m.received_at ASC, m.id ASC"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![account_id, thread_id], |row| {
            let id: String = row.get(0)?;
            let from_email: String = row.get(4)?;
            let to_raw: String = row.get(5)?;
            let cc_raw: String = row.get(6)?;
            let urgency_raw: String = row.get(10)?;
            let is_read_int: i64 = row.get(11)?;
            let is_starred_int: i64 = row.get(12)?;
            let folder_role: String = row.get(13)?;
            let has_remote_int: i64 = row.get(16)?;
            let remote_count_i64: i64 = row.get(17)?;
            let att_raw: String = row.get(18)?;
            let extracted_otp: Option<String> = row.get(19)?;
            let body_truncated_int: i64 = row.get(20)?;
            let raw_subject: String = row.get(7)?;
            let raw_snippet: String = row.get(8)?;
            let raw_body: String = row.get(15)?;
            let to_emails: Vec<String> =
                serde_json::from_str(&to_raw).unwrap_or_default();
            let cc_emails: Vec<String> =
                serde_json::from_str(&cc_raw).unwrap_or_default();
            let attachments: Vec<MessageAttachmentDto> =
                serde_json::from_str(&att_raw).unwrap_or_default();
            let has_otp = extracted_otp
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty());
            let direction = if folder_role == "sent"
                || (!account_email.is_empty()
                    && from_email.eq_ignore_ascii_case(&account_email))
            {
                ThreadMessageDirection::Outbound
            } else {
                ThreadMessageDirection::Inbound
            };

            let (subject, snippet, body_text) = if mask_otp {
                let s = crate::triage::redact_otp_in_text(
                    &raw_subject,
                    extracted_otp.as_deref(),
                    crate::triage::OTP_DISPLAY_MASK,
                    &raw_subject,
                    &raw_body,
                )
                .0;
                let sn = crate::triage::redact_otp_in_text(
                    &raw_snippet,
                    extracted_otp.as_deref(),
                    crate::triage::OTP_DISPLAY_MASK,
                    &raw_subject,
                    &raw_body,
                )
                .0;
                let b = crate::triage::redact_otp_in_text(
                    &raw_body,
                    extracted_otp.as_deref(),
                    crate::triage::OTP_DISPLAY_MASK,
                    &raw_subject,
                    &raw_body,
                )
                .0;
                (s, sn, b)
            } else {
                (raw_subject, raw_snippet, raw_body)
            };
            let (body_text_main, body_text_quoted) =
                crate::sanitizer::split_quoted_plaintext(&body_text);

            Ok(ThreadMessageItemDto {
                sanitized_html_url: build_sanitized_html_url(&id, false),
                id,
                account_id: row.get(1)?,
                thread_id: row.get(2)?,
                direction,
                from_name: row.get(3)?,
                from_email,
                to_emails,
                cc_emails,
                subject,
                snippet,
                category_id: row.get(9)?,
                urgency: parse_db_enum(10, &urgency_raw, Urgency::from_db)?,
                is_read: is_read_int != 0,
                is_starred: is_starred_int != 0,
                folder_role,
                received_at: row.get(14)?,
                body_text,
                body_text_main,
                body_text_quoted,
                has_remote_images: has_remote_int != 0,
                remote_image_count: remote_count_i64.max(0) as usize,
                attachments,
                has_otp,
                body_truncated: body_truncated_int != 0,
                cached_translation_langs: Vec::new(),
            })
        })?;
        let mut messages = rows.collect::<Result<Vec<_>, _>>()?;
        if messages.is_empty() {
            return Ok(None);
        }
        let mut canonical_by_email: std::collections::HashMap<
            String,
            Option<String>,
        > = std::collections::HashMap::new();
        for msg in &messages {
            let trimmed = msg.from_name.as_deref().map_or("", str::trim);
            if !is_generic_provider_sender_name(Some(trimmed), &msg.from_email)
            {
                let key = msg.from_email.to_ascii_lowercase();
                canonical_by_email
                    .entry(key)
                    .or_insert_with(|| Some(trimmed.to_owned()));
            }
        }
        let mut participants = std::collections::BTreeSet::new();
        for msg in &mut messages {
            let email_key = msg.from_email.to_ascii_lowercase();
            if is_generic_provider_sender_name(
                msg.from_name.as_deref(),
                &msg.from_email,
            ) {
                let resolved =
                    if let Some(cached) = canonical_by_email.get(&email_key) {
                        cached.clone()
                    } else {
                        let fetched = self.resolve_canonical_sender_name(
                            &account_id,
                            &msg.from_email,
                        )?;
                        canonical_by_email
                            .insert(email_key.clone(), fetched.clone());
                        fetched
                    };
                if let Some(real_name) = resolved {
                    msg.from_name = Some(real_name);
                }
            }
            participants.insert(email_key);
            for to in &msg.to_emails {
                participants.insert(to.to_ascii_lowercase());
            }
            msg.cached_translation_langs =
                self.list_message_translation_langs(&msg.id)?;
        }
        let subject = messages
            .first()
            .map(|m| m.subject.clone())
            .unwrap_or_default();
        let oldest_received_at = messages.first().map_or(0, |m| m.received_at);
        let message_count = messages.len();
        Ok(Some(ThreadMessagesResponseDto {
            thread_id,
            account_id,
            subject,
            message_count,
            participant_count: participants.len(),
            oldest_received_at,
            messages,
        }))
    }

    fn resolve_canonical_sender_name(
        &self,
        account_id: &str,
        from_email: &str,
    ) -> Result<Option<String>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT from_name FROM messages
             WHERE account_id = ?1
               AND LOWER(from_email) = LOWER(?2)
               AND from_name IS NOT NULL
               AND TRIM(from_name) != ''
             ORDER BY received_at DESC
             LIMIT 20",
        )?;
        let rows = stmt.query_map(params![account_id, from_email], |row| {
            row.get::<_, String>(0)
        })?;
        for row in rows {
            let candidate = row?;
            let trimmed = candidate.trim();
            if !is_generic_provider_sender_name(Some(trimmed), from_email) {
                return Ok(Some(trimmed.to_owned()));
            }
        }
        Ok(None)
    }

    fn load_thread_participants(
        &self,
        account_id: &str,
        thread_id: &str,
    ) -> Result<Vec<String>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT from_name, from_email
             FROM messages
             WHERE account_id = ?1
               AND thread_id = ?2
               AND is_deleted_local = 0
               AND folder_role NOT IN ('trash', 'spam', 'expunged')
             ORDER BY received_at DESC, id DESC
             LIMIT 10",
        )?;
        let rows = stmt.query_map(params![account_id, thread_id], |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut seen = std::collections::BTreeSet::new();
        let mut out = Vec::new();
        for pair in rows {
            let (name, email) = pair?;
            let key = email.to_ascii_lowercase();
            if seen.insert(key) {
                let display = name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&email);
                out.push(display.to_owned());
                if out.len() >= 3 {
                    break;
                }
            }
        }
        Ok(out)
    }

    /// Fetch persisted attachment metadata and remote IMAP locator for `message_id`.
    pub fn get_message_attachment_fetch_context(
        &self,
        message_id: &str,
    ) -> Result<Option<AttachmentFetchContext>, CoreError> {
        let valid_id = validate_message_id(message_id)?;
        let row = self
            .conn
            .query_row(
                "SELECT m.account_id, m.remote_folder, m.remote_uid, m.attachments_json
                 FROM messages m
                 WHERE m.id = ?1 AND m.is_deleted_local = 0",
                params![valid_id],
                |r| {
                    let acct_id: String = r.get(0)?;
                    let remote_folder: Option<String> = r.get(1)?;
                    let remote_uid: i64 = r.get(2)?;
                    let att_raw: String = r.get(3)?;
                    Ok((acct_id, remote_folder, remote_uid, att_raw))
                },
            )
            .optional()?;
        let Some((acct_id, remote_folder, remote_uid_i64, att_raw)) = row
        else {
            return Ok(None);
        };
        let Some(account) =
            self.list_account_sync_records(Some(&acct_id))?.pop()
        else {
            return Err(CoreError::NotFound(format!("account `{acct_id}`")));
        };
        let attachments: Vec<MessageAttachmentDto> =
            serde_json::from_str(&att_raw).unwrap_or_default();
        let remote_uid = u32::try_from(remote_uid_i64.max(0)).unwrap_or(0);
        Ok(Some(AttachmentFetchContext {
            account,
            remote_folder: remote_folder
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "INBOX".to_owned()),
            remote_uid,
            attachments,
        }))
    }

    /// Count active messages across system folder roles, optionally scoped to
    /// `account_id`, returning both aggregate totals and per-account buckets
    /// from a single `GROUP BY account_id` query.
    pub fn get_folder_counts(
        &self,
        account_id: Option<&str>,
    ) -> Result<FolderCountsDto, CoreError> {
        let scoped_account = normalize_optional_account_id(account_id);
        let mut stmt = self.conn.prepare(
            "SELECT
                account_id,
                COALESCE(SUM(CASE
                    WHEN folder_role = 'inbox' AND is_read = 0
                    THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE
                    WHEN folder_role = 'inbox'
                    THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE
                    WHEN is_starred = 1
                         AND is_read = 0
                         AND folder_role NOT IN ('trash', 'spam', 'expunged')
                    THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE
                    WHEN is_starred = 1
                         AND folder_role NOT IN ('trash', 'spam', 'expunged')
                    THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE
                    WHEN folder_role = 'archive' AND is_read = 0
                    THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE
                    WHEN folder_role = 'archive'
                    THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE
                    WHEN folder_role = 'spam' AND is_read = 0
                    THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE
                    WHEN folder_role = 'spam'
                    THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE
                    WHEN folder_role = 'trash' AND is_read = 0
                    THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE
                    WHEN folder_role = 'trash'
                    THEN 1 ELSE 0 END), 0)
             FROM messages
             WHERE is_deleted_local = 0
               AND folder_role != 'expunged'
               AND (?1 IS NULL OR account_id = ?1)
             GROUP BY account_id",
        )?;

        let rows = stmt.query_map(params![scoped_account], |row| {
            let acct_id: String = row.get(0)?;
            let counts = AccountFolderCountsDto {
                inbox_unread: row.get::<_, i64>(1)?.max(0) as u64,
                inbox_total: row.get::<_, i64>(2)?.max(0) as u64,
                starred_unread: row.get::<_, i64>(3)?.max(0) as u64,
                starred_total: row.get::<_, i64>(4)?.max(0) as u64,
                archive_unread: row.get::<_, i64>(5)?.max(0) as u64,
                archive_total: row.get::<_, i64>(6)?.max(0) as u64,
                spam_unread: row.get::<_, i64>(7)?.max(0) as u64,
                spam_total: row.get::<_, i64>(8)?.max(0) as u64,
                trash_unread: row.get::<_, i64>(9)?.max(0) as u64,
                trash_total: row.get::<_, i64>(10)?.max(0) as u64,
            };
            Ok((acct_id, counts))
        })?;

        let mut summary = FolderCountsDto::default();
        let mut by_account = BTreeMap::new();
        for row in rows {
            let (acct_id, counts) = row?;
            summary.inbox_unread =
                summary.inbox_unread.saturating_add(counts.inbox_unread);
            summary.inbox_total =
                summary.inbox_total.saturating_add(counts.inbox_total);
            summary.starred_unread =
                summary.starred_unread.saturating_add(counts.starred_unread);
            summary.starred_total =
                summary.starred_total.saturating_add(counts.starred_total);
            summary.archive_unread =
                summary.archive_unread.saturating_add(counts.archive_unread);
            summary.archive_total =
                summary.archive_total.saturating_add(counts.archive_total);
            summary.spam_unread =
                summary.spam_unread.saturating_add(counts.spam_unread);
            summary.spam_total =
                summary.spam_total.saturating_add(counts.spam_total);
            summary.trash_unread =
                summary.trash_unread.saturating_add(counts.trash_unread);
            summary.trash_total =
                summary.trash_total.saturating_add(counts.trash_total);
            by_account.insert(acct_id, counts);
        }
        summary.by_account = by_account;
        Ok(summary)
    }

    /// Batch-toggle `is_starred` on non-deleted messages and record an audit
    /// entry when at least one row changes.
    pub fn set_message_starred(
        &mut self,
        message_ids: &[String],
        is_starred: bool,
        now_secs: i64,
    ) -> Result<SetMessageStarredResponseDto, CoreError> {
        let deduped = validate_and_dedupe_ids(message_ids)?;
        if deduped.is_empty() {
            return Ok(SetMessageStarredResponseDto { updated_count: 0 });
        }

        let tx = self.conn.transaction()?;
        let mut updated_count = 0_usize;
        let star_val = i32::from(is_starred);
        for id in &deduped {
            let affected = tx.execute(
                "UPDATE messages
                 SET is_starred = ?2
                 WHERE id = ?1
                   AND is_deleted_local = 0
                   AND folder_role != 'expunged'",
                params![id, star_val],
            )?;
            updated_count = updated_count.saturating_add(affected);
        }

        if updated_count > 0 {
            let audit = NewAuditLog {
                id: uuid::Uuid::new_v4().to_string(),
                actor: "gui_user".to_owned(),
                action: if is_starred {
                    "message.star".to_owned()
                } else {
                    "message.unstar".to_owned()
                },
                affected_count: u32::try_from(updated_count)
                    .unwrap_or(u32::MAX),
                os_auth_verified: false,
                detail_json: serde_json::json!({
                    "messageIds": deduped,
                    "isStarred": is_starred,
                    "updatedCount": updated_count,
                })
                .to_string(),
                created_at: now_secs,
            };
            tx.execute(
                "INSERT INTO audit_logs (
                    id, actor, action, affected_count, os_auth_verified,
                    detail_json, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    audit.id,
                    audit.actor,
                    audit.action,
                    i64::from(audit.affected_count),
                    i32::from(audit.os_auth_verified),
                    audit.detail_json,
                    audit.created_at,
                ],
            )?;
        }

        tx.commit()?;
        Ok(SetMessageStarredResponseDto { updated_count })
    }

    /// Restore messages from `archive`, `trash`, or `spam` back to
    /// `target_folder` (defaults to `"inbox"`), recording an audit log entry.
    pub fn restore_messages(
        &mut self,
        message_ids: &[String],
        target_folder: Option<&str>,
        now_secs: i64,
    ) -> Result<MessageFolderActionResponseDto, CoreError> {
        let target = validate_restore_target_folder(target_folder)?;
        self.apply_folder_transition_batch(
            message_ids,
            target,
            false,
            false,
            "message.restore",
            now_secs,
        )
    }

    /// Move messages to `folder_role = 'spam'` and record an audit log entry.
    pub fn report_spam(
        &mut self,
        message_ids: &[String],
        now_secs: i64,
    ) -> Result<MessageFolderActionResponseDto, CoreError> {
        self.apply_folder_transition_batch(
            message_ids,
            "spam",
            true,
            true,
            "message.report_spam",
            now_secs,
        )
    }

    /// Move messages from `spam` (or other non-expunged folders) back to
    /// `folder_role = 'inbox'` and record an audit log entry.
    pub fn mark_not_spam(
        &mut self,
        message_ids: &[String],
        now_secs: i64,
    ) -> Result<MessageFolderActionResponseDto, CoreError> {
        self.apply_folder_transition_batch(
            message_ids,
            "inbox",
            true,
            false,
            "message.mark_not_spam",
            now_secs,
        )
    }

    fn apply_folder_transition_batch(
        &mut self,
        message_ids: &[String],
        target_role: &str,
        reject_deleted_local: bool,
        mark_cleaned_at: bool,
        audit_action: &str,
        now_secs: i64,
    ) -> Result<MessageFolderActionResponseDto, CoreError> {
        if message_ids.is_empty() {
            return Err(CoreError::InvalidInput(
                "messageIds must not be empty".to_owned(),
            ));
        }
        let deduped = validate_and_dedupe_ids(message_ids)?;
        let audit_id = uuid::Uuid::new_v4().to_string();

        let tx = self.conn.transaction()?;
        let mut affected_count = 0_usize;
        let mut errors = Vec::new();
        let mut updated_ids = Vec::new();

        for msg_id in &deduped {
            let state: Option<(String, i64)> = tx
                .query_row(
                    "SELECT folder_role, is_deleted_local
                     FROM messages
                     WHERE id = ?1",
                    params![msg_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;

            let Some((current_role, is_deleted_local)) = state else {
                errors.push(BatchItemErrorDto {
                    message_id: msg_id.clone(),
                    message: "message not found or already expunged".to_owned(),
                });
                continue;
            };

            if current_role == "expunged"
                || (reject_deleted_local && is_deleted_local != 0)
            {
                errors.push(BatchItemErrorDto {
                    message_id: msg_id.clone(),
                    message: "message not found or already expunged".to_owned(),
                });
                continue;
            }

            if current_role == target_role && is_deleted_local == 0 {
                continue;
            }

            let affected = if mark_cleaned_at {
                tx.execute(
                    "UPDATE messages
                     SET folder_role = ?2,
                         remote_uid_valid = 0,
                         is_deleted_local = 0,
                         cleaned_at = COALESCE(cleaned_at, ?3)
                     WHERE id = ?1",
                    params![msg_id, target_role, now_secs],
                )?
            } else {
                tx.execute(
                    "UPDATE messages
                     SET folder_role = ?2,
                         remote_uid_valid = 0,
                         is_deleted_local = 0,
                         cleaned_at = NULL
                     WHERE id = ?1",
                    params![msg_id, target_role],
                )?
            };
            if affected > 0 {
                affected_count = affected_count.saturating_add(affected);
                updated_ids.push(msg_id.clone());
            }
        }

        tx.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
             ) VALUES (?1, 'gui_user', ?2, ?3, 0, ?4, ?5)",
            params![
                audit_id,
                audit_action,
                i64::try_from(affected_count).unwrap_or(i64::MAX),
                serde_json::json!({
                    "targetFolder": target_role,
                    "affectedCount": affected_count,
                    "messageIds": updated_ids,
                    "errors": errors,
                })
                .to_string(),
                now_secs,
            ],
        )?;
        tx.commit()?;

        let status = if errors.is_empty() {
            MessageBatchActionStatus::Completed
        } else {
            MessageBatchActionStatus::Partial
        };
        Ok(MessageFolderActionResponseDto {
            status,
            affected_count,
            audit_id,
            errors,
        })
    }

    /// Fetch the stored HTML/text body source of a message for sandboxed
    /// rendering by `tuulik-mail://`.
    pub fn get_message_html_source(
        &self,
        message_id: &str,
    ) -> Result<Option<StoredMessageHtml>, CoreError> {
        self.conn
            .query_row(
                "SELECT id, subject, body_text, body_html_sanitized, extracted_otp
                 FROM messages
                 WHERE id = ?1 AND is_deleted_local = 0",
                params![message_id],
                |row| {
                    Ok(StoredMessageHtml {
                        id: row.get(0)?,
                        subject: row.get(1)?,
                        body_text: row.get(2)?,
                        body_html_sanitized: row.get(3)?,
                        extracted_otp: row.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(CoreError::from)
    }

    /// Toggle a message's read status. Returns `true` if a row was updated.
    pub fn mark_message_read(
        &self,
        message_id: &str,
        is_read: bool,
    ) -> Result<bool, CoreError> {
        let affected = self.conn.execute(
            "UPDATE messages
             SET is_read = ?2
             WHERE id = ?1 AND is_deleted_local = 0",
            params![message_id, i32::from(is_read)],
        )?;
        Ok(affected > 0)
    }

    /// Remove all locally cached messages for `account_id` (used when remote
    /// `UIDVALIDITY` changes and a full folder rebuild is required).
    pub fn delete_messages_for_account(
        &self,
        account_id: &str,
    ) -> Result<usize, CoreError> {
        let deleted = self.conn.execute(
            "DELETE FROM messages WHERE account_id = ?1",
            params![account_id],
        )?;
        Ok(deleted)
    }

    /// Return the subset of `uids` that already exist locally in
    /// `(account_id, remote_folder)` so re-sync refreshes skip duplicate
    /// arrival notifications and triage.
    pub fn list_existing_uids_in_folder(
        &self,
        account_id: &str,
        remote_folder: &str,
        uids: &[u32],
    ) -> Result<std::collections::HashSet<u32>, CoreError> {
        let mut existing = std::collections::HashSet::new();
        if uids.is_empty() {
            return Ok(existing);
        }
        let folder = if remote_folder.trim().is_empty() {
            "INBOX"
        } else {
            remote_folder.trim()
        };
        let mut stmt = self.conn.prepare(
            "SELECT 1
             FROM messages
             WHERE account_id = ?1
               AND remote_folder = ?2
               AND remote_uid = ?3
               AND is_deleted_local = 0
             LIMIT 1",
        )?;
        for &uid in uids {
            if uid == 0 {
                continue;
            }
            let found = stmt
                .query_row(params![account_id, folder, i64::from(uid)], |_| {
                    Ok(())
                })
                .optional()?
                .is_some();
            if found {
                existing.insert(uid);
            }
        }
        Ok(existing)
    }

    /// Update `list_id`, `list_unsubscribe`, and `list_unsub_post` headers on an
    /// existing message row.
    pub fn set_message_list_headers(
        &self,
        message_id: &str,
        list_id: Option<&str>,
        list_unsubscribe: Option<&str>,
        list_unsub_post: Option<&str>,
    ) -> Result<bool, CoreError> {
        let affected = self.conn.execute(
            "UPDATE messages
             SET list_id = ?2,
                 list_unsubscribe = ?3,
                 list_unsub_post = ?4
             WHERE id = ?1",
            params![message_id, list_id, list_unsubscribe, list_unsub_post],
        )?;
        Ok(affected > 0)
    }

    /// Update `folder_role` (e.g. `"inbox"`, `"archive"`, `"trash"`,
    /// `"expunged"`) on an existing message row.
    pub fn set_message_folder_role(
        &self,
        message_id: &str,
        role: &str,
    ) -> Result<bool, CoreError> {
        let affected = self.conn.execute(
            "UPDATE messages
             SET folder_role = ?2
             WHERE id = ?1",
            params![message_id, role],
        )?;
        Ok(affected > 0)
    }

    /// Explicitly update a message's IMAP `remote_folder`, optional `remote_uid`,
    /// and folder-scoped `remote_uid_valid` flag.
    pub fn set_message_remote_location(
        &self,
        message_id: &str,
        remote_folder: &str,
        remote_uid: Option<u32>,
        remote_uid_valid: bool,
    ) -> Result<bool, CoreError> {
        let affected = if let Some(uid) = remote_uid {
            self.conn.execute(
                "UPDATE messages
                 SET remote_folder = ?2,
                     remote_uid = ?3,
                     remote_uid_valid = ?4
                 WHERE id = ?1",
                params![
                    message_id,
                    remote_folder.trim(),
                    i64::from(uid),
                    i32::from(remote_uid_valid),
                ],
            )?
        } else {
            self.conn.execute(
                "UPDATE messages
                 SET remote_folder = ?2,
                     remote_uid_valid = ?3
                 WHERE id = ?1",
                params![
                    message_id,
                    remote_folder.trim(),
                    i32::from(remote_uid_valid),
                ],
            )?
        };
        Ok(affected > 0)
    }

    /// Inspect a message's persisted `(remote_folder, remote_uid, remote_uid_valid)`.
    pub fn get_message_remote_location(
        &self,
        message_id: &str,
    ) -> Result<Option<(String, u32, bool)>, CoreError> {
        self.conn
            .query_row(
                "SELECT remote_folder, remote_uid, remote_uid_valid
                 FROM messages
                 WHERE id = ?1",
                params![message_id],
                |row| {
                    let uid_i64: i64 = row.get(1)?;
                    let valid_i64: i64 = row.get(2)?;
                    Ok((
                        row.get(0)?,
                        u32::try_from(uid_i64).unwrap_or(0),
                        valid_i64 != 0,
                    ))
                },
            )
            .optional()
            .map_err(CoreError::from)
    }

    /// Update local `remote_folder` and destination UID after an IMAP `UID MOVE`
    /// / `UID COPY` completes.
    ///
    /// When RFC 4315 `COPYUID` yields a valid positive destination UID (with no
    /// `(account_id, remote_uid)` collision against another local row), updates
    /// `(remote_folder, remote_uid, remote_uid_valid = 1)`; otherwise keeps
    /// `remote_uid_valid = 0` so subsequent operations never issue stale source
    /// UIDs inside `dest_folder`.
    pub fn record_remote_folder_move(
        &mut self,
        account_id: &str,
        message_ids: &[String],
        old_uids: &[u32],
        dest_folder: &str,
        copied_uids: &BTreeMap<u32, u32>,
    ) -> Result<usize, CoreError> {
        let dest = dest_folder.trim();
        if dest.is_empty() {
            return Err(CoreError::InvalidInput(
                "destFolder must be non-empty".to_owned(),
            ));
        }
        let tx = self.conn.transaction()?;
        let mut updated = 0_usize;
        for (msg_id, &old_uid) in message_ids.iter().zip(old_uids.iter()) {
            let new_uid_opt =
                copied_uids.get(&old_uid).copied().filter(|&u| u > 0);
            if let Some(new_uid) = new_uid_opt {
                let collision: Option<i64> = tx
                    .query_row(
                        "SELECT 1
                         FROM messages
                         WHERE account_id = ?1
                           AND remote_folder = ?2
                           AND remote_uid = ?3
                           AND id != ?4
                         LIMIT 1",
                        params![account_id, dest, i64::from(new_uid), msg_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if collision.is_none() {
                    let affected = tx.execute(
                        "UPDATE messages
                         SET remote_folder = ?2,
                             remote_uid = ?3,
                             remote_uid_valid = 1
                         WHERE id = ?1 AND account_id = ?4",
                        params![msg_id, dest, i64::from(new_uid), account_id],
                    )?;
                    updated = updated.saturating_add(affected);
                    continue;
                }
            }
            let Some(current_uid) = tx
                .query_row(
                    "SELECT remote_uid
                     FROM messages
                     WHERE id = ?1 AND account_id = ?2",
                    params![msg_id, account_id],
                    |r| r.get::<_, i64>(0),
                )
                .optional()?
            else {
                continue;
            };
            let fallback_collision: Option<i64> = tx
                .query_row(
                    "SELECT 1
                     FROM messages
                     WHERE account_id = ?1
                       AND remote_folder = ?2
                       AND remote_uid = ?3
                       AND id != ?4
                     LIMIT 1",
                    params![account_id, dest, current_uid, msg_id],
                    |r| r.get(0),
                )
                .optional()?;
            let next_uid = if fallback_collision.is_some() {
                tx.query_row(
                    "SELECT MIN(0, COALESCE(MIN(remote_uid), 0)) - 1
                     FROM messages
                     WHERE account_id = ?1 AND remote_folder = ?2",
                    params![account_id, dest],
                    |r| r.get::<_, i64>(0),
                )?
            } else {
                current_uid
            };
            let affected = tx.execute(
                "UPDATE messages
                 SET remote_folder = ?2,
                     remote_uid = ?3,
                     remote_uid_valid = 0
                 WHERE id = ?1 AND account_id = ?4",
                params![msg_id, dest, next_uid, account_id],
            )?;
            updated = updated.saturating_add(affected);
        }
        tx.commit()?;
        Ok(updated)
    }

    /// Fetch stored unsubscribe headers for a message.
    pub fn get_message_unsubscribe_info(
        &self,
        message_id: &str,
    ) -> Result<Option<MessageUnsubscribeInfo>, CoreError> {
        self.conn
            .query_row(
                "SELECT id, account_id, from_email, list_unsubscribe,
                        list_unsub_post
                 FROM messages
                 WHERE id = ?1 AND folder_role != 'expunged'",
                params![message_id],
                |row| {
                    Ok(MessageUnsubscribeInfo {
                        message_id: row.get(0)?,
                        account_id: row.get(1)?,
                        from_email: row.get(2)?,
                        list_unsubscribe: row.get(3)?,
                        list_unsub_post: row.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(CoreError::from)
    }

    /// Batch-mark unconsumed `mail_events` for `(account_id, folder)` up to
    /// `max_created_at` as consumed (`consumed_at = consumed_at_secs`).
    pub fn mark_mail_events_consumed_up_to(
        &self,
        account_id: &str,
        folder: &str,
        max_created_at: i64,
        consumed_at_secs: i64,
    ) -> Result<usize, CoreError> {
        let affected = self.conn.execute(
            "UPDATE mail_events
             SET consumed_at = ?4
             WHERE account_id = ?1
               AND folder = ?2
               AND created_at <= ?3
               AND consumed_at IS NULL",
            params![account_id, folder, max_created_at, consumed_at_secs],
        )?;
        Ok(affected)
    }
}

fn build_list_messages_filter(
    req: &ListMessagesRequest,
    decoded_cursor: Option<&(i64, String)>,
) -> Result<(String, Vec<rusqlite::types::Value>), CoreError> {
    let folder_clause = folder_role_sql_clause(req.folder_role.as_deref())?;
    let scoped_account =
        normalize_optional_account_id(req.account_id.as_deref());
    let mut clauses = vec![
        "m.is_deleted_local = 0".to_owned(),
        "m.folder_role != 'expunged'".to_owned(),
        format!("({folder_clause})"),
    ];
    let mut values: Vec<rusqlite::types::Value> = Vec::new();
    if let Some(account_id) = scoped_account {
        clauses.push("m.account_id = ?".to_owned());
        values.push(rusqlite::types::Value::Text(account_id.to_owned()));
    }
    if let Some(category_id) = &req.category_id {
        clauses.push("m.category_id = ?".to_owned());
        values.push(rusqlite::types::Value::Text(category_id.clone()));
    }
    if req.unread_only.unwrap_or(false) {
        clauses.push("m.is_read = 0".to_owned());
    }
    if let Some((cursor_ts, cursor_id)) = decoded_cursor {
        clauses.push("(m.received_at, m.id) < (?, ?)".to_owned());
        values.push(rusqlite::types::Value::Integer(*cursor_ts));
        values.push(rusqlite::types::Value::Text(cursor_id.clone()));
    }
    Ok((clauses.join("\n               AND "), values))
}

pub(crate) fn build_list_messages_query_sql(
    req: &ListMessagesRequest,
    decoded_cursor: Option<&(i64, String)>,
    limit_plus_one: i64,
    offset: u32,
) -> Result<(String, Vec<rusqlite::types::Value>), CoreError> {
    let (where_clause, mut values) =
        build_list_messages_filter(req, decoded_cursor)?;
    values.push(rusqlite::types::Value::Integer(limit_plus_one));
    let pagination_clause = if decoded_cursor.is_some() {
        "LIMIT ?"
    } else {
        values.push(rusqlite::types::Value::Integer(i64::from(offset)));
        "LIMIT ? OFFSET ?"
    };
    let list_sql = format!(
        "SELECT
            m.id, m.account_id, m.thread_id, m.from_name, m.from_email,
            m.subject, m.snippet, m.category_id, m.urgency, m.is_read,
            m.is_starred, m.attachments_json, m.received_at, m.folder_role,
            m.subject_fingerprint, m.extracted_otp, m.merge_eligible
         FROM messages m
         WHERE {where_clause}
         ORDER BY m.received_at DESC, m.id DESC
         {pagination_clause}"
    );
    Ok((list_sql, values))
}

const GENERIC_PROVIDER_SENDER_NAMES: &[&str] = &[
    "gmail",
    "gmail / google workspace",
    "google mail",
    "outlook",
    "outlook / microsoft 365",
    "icloud",
    "apple icloud mail",
    "fastmail",
    "yahoo",
    "yahoo mail",
    "qq",
    "qq mail",
    "qq 邮箱",
    "qq邮箱",
    "netease 163 mail",
    "网易 163 邮箱",
    "netease 126 mail",
    "网易 126 邮箱",
    "netease yeah mail",
    "netease enterprise mail",
    "feishu",
    "feishu mail",
    "飞书邮箱",
    "lark",
    "lark mail",
    "alimail",
    "aliyun personal mail",
    "alibaba enterprise / dingtalk mail",
    "阿里邮箱",
    "exmail",
    "tencent exmail",
    "腾讯企业邮",
    "sina",
    "sina mail",
    "新浪邮箱",
    "sohu mail",
    "china mobile 139 mail",
];

fn is_generic_provider_sender_name(
    name: Option<&str>,
    from_email: &str,
) -> bool {
    let Some(trimmed) = name.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    if trimmed.eq_ignore_ascii_case(from_email.trim()) {
        return true;
    }
    let lowered = trimmed.to_ascii_lowercase();
    GENERIC_PROVIDER_SENDER_NAMES
        .iter()
        .any(|provider| lowered == *provider)
}

pub(super) fn parse_attachments_non_empty(att_json: &str) -> bool {
    serde_json::from_str::<Vec<MessageAttachmentDto>>(att_json)
        .is_ok_and(|list| !list.is_empty())
}

fn map_message_summary_row_with_mask(
    row: &rusqlite::Row<'_>,
    mask_otp: bool,
) -> rusqlite::Result<MessageSummaryDto> {
    let urgency_raw: String = row.get(8)?;
    let is_read_int: i64 = row.get(9)?;
    let is_starred_int: i64 = row.get(10)?;
    let att_json: String = row.get(11)?;
    let subject_fingerprint: String = row.get(14).unwrap_or_default();
    let extracted_otp: Option<String> = row.get(15).unwrap_or(None);
    let merge_eligible_int: i64 = row.get(16).unwrap_or(1);
    let has_attachments = parse_attachments_non_empty(&att_json);
    let raw_subject: String = row.get(5)?;
    let raw_snippet: String = row.get(6)?;
    let has_otp = extracted_otp
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    let (subject, snippet) = if mask_otp {
        let s = crate::triage::redact_otp_in_text(
            &raw_subject,
            extracted_otp.as_deref(),
            crate::triage::OTP_DISPLAY_MASK,
            &raw_subject,
            &raw_snippet,
        )
        .0;
        let sn = crate::triage::redact_otp_in_text(
            &raw_snippet,
            extracted_otp.as_deref(),
            crate::triage::OTP_DISPLAY_MASK,
            &raw_subject,
            &raw_snippet,
        )
        .0;
        (s, sn)
    } else {
        (raw_subject, raw_snippet)
    };
    Ok(MessageSummaryDto {
        id: row.get(0)?,
        account_id: row.get(1)?,
        thread_id: row.get(2)?,
        from_name: row.get(3)?,
        from_email: row.get(4)?,
        subject,
        snippet,
        category_id: row.get(7)?,
        urgency: parse_db_enum(8, &urgency_raw, Urgency::from_db)?,
        is_read: is_read_int != 0,
        is_starred: is_starred_int != 0,
        folder_role: row.get(13)?,
        has_attachments,
        received_at: row.get(12)?,
        thread_count: 1,
        thread_unread_count: u32::from(is_read_int == 0),
        thread_has_starred: is_starred_int != 0,
        thread_has_attachments: has_attachments,
        thread_participants: Vec::new(),
        subject_fingerprint,
        has_otp,
        merge_eligible: merge_eligible_int != 0,
    })
}

fn map_grouped_message_summary_row(
    row: &rusqlite::Row<'_>,
    mask_otp: bool,
) -> rusqlite::Result<MessageSummaryDto> {
    let mut item = map_message_summary_row_with_mask(row, mask_otp)?;
    let thread_count: i64 = row.get(17)?;
    let thread_unread_count: i64 = row.get(18)?;
    let thread_has_starred: i64 = row.get(19)?;
    let thread_has_attachments: i64 = row.get(20)?;
    item.thread_count = u32::try_from(thread_count.max(1)).unwrap_or(u32::MAX);
    item.thread_unread_count =
        u32::try_from(thread_unread_count.max(0)).unwrap_or(u32::MAX);
    item.thread_has_starred = thread_has_starred != 0;
    item.thread_has_attachments = thread_has_attachments != 0;
    Ok(item)
}

fn encode_message_cursor(received_at: i64, id: &str) -> String {
    let id_b64 = URL_SAFE_NO_PAD.encode(id.as_bytes());
    format!("{MESSAGE_CURSOR_PREFIX}:{received_at}:{id_b64}")
}

fn decode_message_cursor(raw: &str) -> Result<(i64, String), CoreError> {
    let mut parts = raw.split(':');
    let Some(version) = parts.next() else {
        return Err(CoreError::InvalidInput(
            "invalid message cursor".to_owned(),
        ));
    };
    let Some(ts_raw) = parts.next() else {
        return Err(CoreError::InvalidInput(
            "invalid message cursor".to_owned(),
        ));
    };
    let Some(id_b64) = parts.next() else {
        return Err(CoreError::InvalidInput(
            "invalid message cursor".to_owned(),
        ));
    };
    if parts.next().is_some()
        || version != MESSAGE_CURSOR_PREFIX
        || ts_raw.is_empty()
        || id_b64.is_empty()
    {
        return Err(CoreError::InvalidInput(
            "invalid message cursor".to_owned(),
        ));
    }
    let ts: i64 = ts_raw.parse().map_err(|_| {
        CoreError::InvalidInput("invalid message cursor".to_owned())
    })?;
    if ts.to_string() != ts_raw {
        return Err(CoreError::InvalidInput(
            "invalid message cursor".to_owned(),
        ));
    }
    let id_bytes = URL_SAFE_NO_PAD.decode(id_b64.as_bytes()).map_err(|_| {
        CoreError::InvalidInput("invalid message cursor".to_owned())
    })?;
    let id = String::from_utf8(id_bytes).map_err(|_| {
        CoreError::InvalidInput("invalid message cursor".to_owned())
    })?;
    if id.is_empty() || id.len() > 512 || id.chars().any(char::is_control) {
        return Err(CoreError::InvalidInput(
            "invalid message cursor".to_owned(),
        ));
    }
    Ok((ts, id))
}

fn folder_role_sql_clause(
    folder_role: Option<&str>,
) -> Result<&'static str, CoreError> {
    let normalized = folder_role.map(str::trim).filter(|s| !s.is_empty());
    match normalized {
        None | Some("inbox") => Ok("m.folder_role = 'inbox'"),
        Some("starred") => {
            Ok("m.is_starred = 1 AND m.folder_role NOT IN ('trash', 'spam')")
        }
        Some("archive") => Ok("m.folder_role = 'archive'"),
        Some("trash") => Ok("m.folder_role = 'trash'"),
        Some("spam") => Ok("m.folder_role = 'spam'"),
        Some("sent") => Ok("m.folder_role = 'sent'"),
        Some("drafts") => Ok("m.folder_role = 'drafts'"),
        Some("all") => Ok("m.folder_role NOT IN ('trash', 'spam', 'expunged')"),
        Some(other) => Err(CoreError::InvalidInput(format!(
            "unsupported folderRole `{other}`"
        ))),
    }
}

fn validate_restore_target_folder(
    target_folder: Option<&str>,
) -> Result<&'static str, CoreError> {
    let normalized = target_folder.map(str::trim).filter(|s| !s.is_empty());
    match normalized {
        None | Some("inbox") => Ok("inbox"),
        Some("archive") => Ok("archive"),
        Some("sent") => Ok("sent"),
        Some("drafts") => Ok("drafts"),
        Some(other) => Err(CoreError::InvalidInput(format!(
            "unsupported targetFolder `{other}`; expected one of inbox, archive, sent, drafts"
        ))),
    }
}

fn validate_and_dedupe_ids(
    raw_ids: &[String],
) -> Result<Vec<String>, CoreError> {
    let mut deduped = Vec::with_capacity(raw_ids.len());
    let mut seen = std::collections::BTreeSet::new();
    for raw in raw_ids {
        let valid = validate_message_id(raw)?.to_owned();
        if seen.insert(valid.clone()) {
            deduped.push(valid);
        }
    }
    Ok(deduped)
}

#[derive(Clone, Debug)]
struct ExistingMessageRow {
    id: String,
    remote_folder: String,
    remote_uid_valid: i64,
    folder_role: String,
    remote_msg_id: Option<String>,
}

fn is_all_mail_folder_name(folder: &str) -> bool {
    let decoded = super::decode_imap_mutf7_lossy(folder.trim());
    let decoded_lower = decoded.trim().to_ascii_lowercase();
    let leaf = decoded_lower
        .rsplit(['/', '.'])
        .next()
        .map_or(decoded_lower.as_str(), str::trim);
    matches!(
        decoded_lower.as_str(),
        "[gmail]/all mail"
            | "[google mail]/all mail"
            | "[gmail]/所有邮件"
            | "[google mail]/所有邮件"
            | "all mail"
            | "所有邮件"
            | "所有郵件"
    ) || matches!(
        leaf,
        "all mail"
            | "所有邮件"
            | "所有郵件"
            | "alle nachrichten"
            | "tous les messages"
            | "tutti i messaggi"
            | "todos"
    )
}

fn map_existing_message_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<ExistingMessageRow> {
    Ok(ExistingMessageRow {
        id: row.get(0)?,
        remote_folder: row.get(1)?,
        remote_uid_valid: row.get(2)?,
        folder_role: row.get(3)?,
        remote_msg_id: row.get(4)?,
    })
}

fn find_existing_at_coords(
    conn: &rusqlite::Connection,
    account_id: &str,
    remote_folder: &str,
    remote_uid: u32,
) -> Result<Option<ExistingMessageRow>, CoreError> {
    conn.query_row(
        "SELECT id, remote_folder, remote_uid_valid, folder_role, remote_msg_id
         FROM messages
         WHERE account_id = ?1
           AND remote_folder = ?2
           AND remote_uid = ?3
         LIMIT 1",
        params![account_id, remote_folder, i64::from(remote_uid)],
        map_existing_message_row,
    )
    .optional()
    .map_err(CoreError::from)
}

fn find_existing_by_dedup(
    conn: &rusqlite::Connection,
    account_id: &str,
    remote_folder: &str,
    incoming_role: &str,
    remote_msg_id: Option<&str>,
    rfc_message_id: Option<&str>,
) -> Result<Option<ExistingMessageRow>, CoreError> {
    if let Some(rmid) = remote_msg_id
        && let Some(found) = conn
            .query_row(
                "SELECT id, remote_folder, remote_uid_valid, folder_role, remote_msg_id
                 FROM messages
                 WHERE account_id = ?1
                   AND remote_msg_id = ?2
                   AND folder_role != 'expunged'
                 ORDER BY
                    (folder_role = 'archive' AND (
                        remote_msg_id IS NOT NULL
                        OR lower(remote_folder) IN (
                            '[gmail]/all mail', '[google mail]/all mail', 'all mail'
                        )
                        OR lower(remote_folder) LIKE '[gmail]/%'
                        OR lower(remote_folder) LIKE '[google mail]/%'
                        OR remote_folder = '所有邮件'
                    )) ASC,
                    (remote_folder = ?3) DESC,
                    created_at ASC,
                    id ASC
                 LIMIT 1",
                params![account_id, rmid, remote_folder],
                map_existing_message_row,
            )
            .optional()?
    {
        return Ok(Some(found));
    }

    if incoming_role == "sent"
        && let Some(rfc_id) = rfc_message_id
        && let Some(found) = conn
            .query_row(
                "SELECT id, remote_folder, remote_uid_valid, folder_role, remote_msg_id
                 FROM messages
                 WHERE account_id = ?1
                   AND remote_folder = 'LOCAL_SENT'
                   AND rfc_message_id = ?2
                 ORDER BY created_at ASC, id ASC
                 LIMIT 1",
                params![account_id, rfc_id],
                map_existing_message_row,
            )
            .optional()?
    {
        return Ok(Some(found));
    }

    Ok(None)
}

fn has_active_mutation_for_message(
    conn: &rusqlite::Connection,
    account_id: &str,
    message_id: &str,
) -> Result<bool, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT message_ids_json
         FROM mutation_queue
         WHERE account_id = ?1
           AND status IN ('pending', 'in_flight')",
    )?;
    let rows =
        stmt.query_map(params![account_id], |row| row.get::<_, String>(0))?;
    for json_res in rows {
        let json = json_res?;
        if let Ok(ids) = serde_json::from_str::<Vec<String>>(&json)
            && ids.iter().any(|id| id == message_id)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn vacate_colliding_coordinate_row(
    conn: &rusqlite::Connection,
    occupant: &ExistingMessageRow,
    incoming_remote_msg_id: Option<&str>,
) -> Result<(), CoreError> {
    // In-place UPDATE only (NEVER DELETE) so SQLite `ON DELETE CASCADE` never
    // removes child `analysis_records` or audit/reply rows.
    let parked_folder = format!("__UID_PARKED__:{}", occupant.id);
    let is_legacy_duplicate = occupant.remote_msg_id.is_none()
        || (incoming_remote_msg_id.is_some()
            && occupant.remote_msg_id.as_deref() == incoming_remote_msg_id);
    if is_legacy_duplicate {
        conn.execute(
            "UPDATE messages
             SET remote_folder = ?2,
                 remote_uid_valid = 0,
                 is_deleted_local = 1,
                 folder_role = 'expunged'
             WHERE id = ?1",
            params![occupant.id, parked_folder],
        )?;
    } else {
        conn.execute(
            "UPDATE messages
             SET remote_folder = ?2,
                 remote_uid_valid = 0
             WHERE id = ?1",
            params![occupant.id, parked_folder],
        )?;
    }
    Ok(())
}

fn upsert_message_on_conn(
    conn: &rusqlite::Connection,
    msg: &NewMessageRecord,
    remote_folder: &str,
) -> Result<(), CoreError> {
    let (sanitized_html, has_remote_images, remote_image_count) =
        if let Some(raw_html) = &msg.body_html {
            let res = sanitize_email_html(raw_html, false);
            (
                Some(res.html),
                res.has_remote_images,
                res.remote_image_count,
            )
        } else {
            (None, false, 0)
        };

    let to_json = serde_json::to_string(&msg.to_emails)?;
    let cc_json = serde_json::to_string(&msg.cc_emails)?;
    let attachments_json = serde_json::to_string(&msg.attachments)?;
    let subject_fingerprint = compute_subject_fingerprint(&msg.subject);
    let clean_body = clean_message_body_for_triage(
        &msg.body_text,
        sanitized_html.as_deref().or(msg.body_html.as_deref()),
    );
    let folder_role = msg.folder_role.unwrap_or(FolderRole::Inbox).as_str();
    let is_sent_folder = folder_role == "sent";
    let effective_is_read = if is_sent_folder { true } else { msg.is_read };
    let effective_urgency = if is_sent_folder {
        Urgency::Silent
    } else {
        msg.urgency
    };
    let incoming_remote_msg_id = msg
        .remote_msg_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let incoming_rfc_id = msg
        .rfc_message_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let row_by_coords = find_existing_at_coords(
        conn,
        &msg.account_id,
        remote_folder,
        u32::try_from(msg.remote_uid).unwrap_or(0),
    )?;
    let row_by_dedup = find_existing_by_dedup(
        conn,
        &msg.account_id,
        remote_folder,
        folder_role,
        incoming_remote_msg_id,
        incoming_rfc_id,
    )?;

    let (target_opt, occupant_opt) = match (row_by_dedup, row_by_coords) {
        (Some(dedup), Some(coords)) if dedup.id != coords.id => {
            (Some(dedup), Some(coords))
        }
        (Some(dedup), _) => (Some(dedup), None),
        (None, Some(coords)) => (Some(coords), None),
        (None, None) => (None, None),
    };

    let Some(target) = target_opt else {
        conn.execute(
            "INSERT INTO messages (
                id, account_id, remote_folder, remote_uid, remote_uid_valid,
                thread_id, rfc_message_id, reply_to_email, in_reply_to,
                references_header, from_name, from_email, from_domain, to_json,
                cc_json, subject, subject_fingerprint, snippet, body_text,
                triage_body_clean, triage_clean_version, body_html_sanitized,
                has_remote_images, remote_image_count, attachments_json,
                list_id, list_unsubscribe, list_unsub_post, folder_role,
                remote_msg_id, body_truncated, is_read, is_starred,
                category_id, urgency, triage_source, received_at, created_at
            ) VALUES (
                ?1, ?2, ?3, ?4, 1, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27,
                ?28, ?29, ?30, ?31, ?32, ?33, ?34, ?35, ?36, ?36
            )",
            params![
                msg.id,
                msg.account_id,
                remote_folder,
                msg.remote_uid,
                msg.thread_id,
                msg.rfc_message_id,
                msg.reply_to_email,
                msg.in_reply_to,
                msg.references_header,
                msg.from_name,
                msg.from_email,
                msg.from_domain,
                to_json,
                cc_json,
                msg.subject,
                subject_fingerprint,
                msg.snippet,
                msg.body_text,
                clean_body,
                CURRENT_TRIAGE_CLEAN_VERSION,
                sanitized_html,
                i32::from(has_remote_images),
                i64::try_from(remote_image_count).unwrap_or(i64::MAX),
                attachments_json,
                msg.list_id,
                msg.list_unsubscribe,
                msg.list_unsub_post,
                folder_role,
                incoming_remote_msg_id,
                i32::from(msg.body_truncated),
                i32::from(effective_is_read),
                i32::from(msg.is_starred),
                msg.category_id,
                effective_urgency.as_str(),
                msg.triage_source.as_str(),
                msg.received_at,
            ],
        )?;
        merge_threads_for_message_on_conn(
            conn,
            &msg.account_id,
            &msg.id,
            &msg.thread_id,
            incoming_rfc_id,
            msg.in_reply_to.as_deref(),
            msg.references_header.as_deref(),
            &msg.from_email,
            &msg.to_emails,
            &msg.subject,
            &msg.category_id,
            msg.received_at,
        )?;
        return Ok(());
    };

    let has_active_mutation =
        has_active_mutation_for_message(conn, &msg.account_id, &target.id)?;
    let incoming_is_all_mail = folder_role == "archive"
        && (is_all_mail_folder_name(remote_folder)
            || incoming_remote_msg_id.is_some());
    let existing_is_all_mail = target.folder_role == "archive"
        && (is_all_mail_folder_name(&target.remote_folder)
            || target.remote_msg_id.is_some());

    // Ownership priority:
    // 1. Local unplayed mutations (`pending`/`in_flight` or `remote_uid_valid == 0`)
    //    win over server state; if queue is empty AND sync source matches local
    //    `folder_role`, allow self-healing `remote_uid_valid = 1`.
    // 2. Named folders win over `[Gmail]/All Mail` pure archive.
    let can_self_heal = !has_active_mutation
        && target.remote_uid_valid == 0
        && target.folder_role == folder_role;
    let locked_by_local =
        has_active_mutation || (target.remote_uid_valid == 0 && !can_self_heal);
    let suppressed_by_named_folder =
        incoming_is_all_mail && !existing_is_all_mail;

    if locked_by_local || suppressed_by_named_folder {
        if let Some(occupant) = occupant_opt
            && !has_active_mutation_for_message(
                conn,
                &msg.account_id,
                &occupant.id,
            )?
            && suppressed_by_named_folder
        {
            vacate_colliding_coordinate_row(
                conn,
                &occupant,
                incoming_remote_msg_id,
            )?;
        }
        conn.execute(
            "UPDATE messages
             SET remote_msg_id = COALESCE(messages.remote_msg_id, ?2),
                 rfc_message_id = COALESCE(messages.rfc_message_id, ?3)
             WHERE id = ?1",
            params![target.id, incoming_remote_msg_id, msg.rfc_message_id],
        )?;
        return Ok(());
    }

    if let Some(occupant) = occupant_opt {
        vacate_colliding_coordinate_row(
            conn,
            &occupant,
            incoming_remote_msg_id,
        )?;
    }

    let preserve_existing_thread =
        target.remote_folder == "LOCAL_SENT" && remote_folder != "LOCAL_SENT";
    let resolved_thread_id: String = if preserve_existing_thread {
        conn.query_row(
            "SELECT thread_id FROM messages WHERE id = ?1",
            params![target.id],
            |r| r.get(0),
        )
        .unwrap_or_else(|_| msg.thread_id.clone())
    } else {
        msg.thread_id.clone()
    };

    conn.execute(
        "UPDATE messages
         SET remote_folder = ?2,
             remote_uid = ?3,
             remote_uid_valid = 1,
             folder_role = ?4,
             thread_id = ?5,
             rfc_message_id = COALESCE(?6, messages.rfc_message_id),
             reply_to_email = COALESCE(?7, messages.reply_to_email),
             in_reply_to = COALESCE(?8, messages.in_reply_to),
             references_header = COALESCE(?9, messages.references_header),
             from_name = ?10,
             from_email = ?11,
             from_domain = ?12,
             to_json = ?13,
             cc_json = ?14,
             subject = ?15,
             subject_fingerprint = ?16,
             snippet = ?17,
             body_text = ?18,
             triage_body_clean = ?19,
             triage_clean_version = ?20,
             body_html_sanitized = ?21,
             has_remote_images = ?22,
             remote_image_count = ?23,
             attachments_json = ?24,
             list_id = COALESCE(?25, messages.list_id),
             list_unsubscribe = COALESCE(?26, messages.list_unsubscribe),
             list_unsub_post = COALESCE(?27, messages.list_unsub_post),
             remote_msg_id = COALESCE(?28, messages.remote_msg_id),
             body_truncated = ?29,
             is_read = ?30,
             is_starred = ?31,
             received_at = ?32,
             urgency = CASE WHEN ?4 = 'sent' THEN 'silent' ELSE messages.urgency END
         WHERE id = ?1",
        params![
            target.id,
            remote_folder,
            msg.remote_uid,
            folder_role,
            resolved_thread_id,
            msg.rfc_message_id,
            msg.reply_to_email,
            msg.in_reply_to,
            msg.references_header,
            msg.from_name,
            msg.from_email,
            msg.from_domain,
            to_json,
            cc_json,
            msg.subject,
            subject_fingerprint,
            msg.snippet,
            msg.body_text,
            clean_body,
            CURRENT_TRIAGE_CLEAN_VERSION,
            sanitized_html,
            i32::from(has_remote_images),
            i64::try_from(remote_image_count).unwrap_or(i64::MAX),
            attachments_json,
            msg.list_id,
            msg.list_unsubscribe,
            msg.list_unsub_post,
            incoming_remote_msg_id,
            i32::from(msg.body_truncated),
            i32::from(effective_is_read),
            i32::from(msg.is_starred),
            msg.received_at,
        ],
    )?;
    merge_threads_for_message_on_conn(
        conn,
        &msg.account_id,
        &target.id,
        &resolved_thread_id,
        incoming_rfc_id,
        msg.in_reply_to.as_deref(),
        msg.references_header.as_deref(),
        &msg.from_email,
        &msg.to_emails,
        &msg.subject,
        &msg.category_id,
        msg.received_at,
    )?;
    Ok(())
}

const SUBJECT_THREAD_FALLBACK_WINDOW_SECS: i64 = 14 * 86_400;

fn normalize_message_id_token(raw: &str) -> Option<String> {
    let trimmed = raw
        .trim()
        .trim_matches(|c: char| matches!(c, '<' | '>' | '"' | ',' | ';'));
    let lower = trimmed.to_ascii_lowercase();
    if lower.len() < 3 || lower.len() > 256 || !lower.contains('@') {
        return None;
    }
    Some(lower)
}

fn parse_message_id_tokens(header: Option<&str>) -> BTreeSet<String> {
    let Some(raw) = header else {
        return BTreeSet::new();
    };
    let mut out = BTreeSet::new();
    let mut in_angle = false;
    let mut start = 0_usize;
    for (idx, ch) in raw.char_indices() {
        if ch == '<' {
            in_angle = true;
            start = idx + 1;
        } else if ch == '>' && in_angle {
            if let Some(slice) = raw.get(start..idx)
                && let Some(tok) = normalize_message_id_token(slice)
            {
                out.insert(tok);
            }
            in_angle = false;
        }
    }
    if out.is_empty() {
        for part in raw.split_whitespace() {
            if let Some(tok) = normalize_message_id_token(part) {
                out.insert(tok);
            }
        }
    }
    out
}

fn is_automated_sender(from_email: &str) -> bool {
    let lower = from_email.trim().to_ascii_lowercase();
    let local = lower.split_once('@').map_or(lower.as_str(), |(l, _)| l);
    [
        "noreply",
        "no-reply",
        "donotreply",
        "do-not-reply",
        "mailer-daemon",
        "notification",
        "notifications",
        "postmaster",
        "bounce",
    ]
    .iter()
    .any(|kw| local.contains(kw))
}

fn pick_canonical_thread_id(
    candidates: &[(String, i64, String)],
    fallback_thread_id: &str,
) -> String {
    if let Some(gm) = candidates
        .iter()
        .map(|(tid, _, _)| tid.as_str())
        .filter(|tid| tid.starts_with("gm-"))
        .min()
    {
        return gm.to_owned();
    }
    candidates
        .iter()
        .min_by(|a, b| a.1.cmp(&b.1).then_with(|| a.2.cmp(&b.2)))
        .map_or_else(
            || fallback_thread_id.to_owned(),
            |(tid, _, _)| tid.clone(),
        )
}

fn normalize_conversation_subject(raw: &str) -> String {
    let mut s = raw.trim();
    loop {
        let stripped = s
            .strip_prefix("回复:")
            .or_else(|| s.strip_prefix("回复："))
            .or_else(|| s.strip_prefix("转发:"))
            .or_else(|| s.strip_prefix("转发："))
            .or_else(|| s.strip_prefix("答复:"))
            .or_else(|| s.strip_prefix("答复："))
            .or_else(|| {
                ["re:", "fwd:", "fw:"].iter().find_map(|prefix| {
                    let head = s.get(..prefix.len())?;
                    head.eq_ignore_ascii_case(prefix)
                        .then(|| s.get(prefix.len()..))
                        .flatten()
                })
            });
        match stripped {
            Some(rest) => s = rest.trim_start(),
            None => break,
        }
    }
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn parse_email_set(from_email: &str, to_emails: &[String]) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    let f = from_email.trim().to_ascii_lowercase();
    if !f.is_empty() {
        set.insert(f);
    }
    for to in to_emails {
        let t = to.trim().to_ascii_lowercase();
        if !t.is_empty() {
            set.insert(t);
        }
    }
    set
}

#[expect(
    clippy::too_many_arguments,
    reason = "thread merge takes persisted message headers directly"
)]
fn merge_threads_for_message_on_conn(
    conn: &rusqlite::Connection,
    account_id: &str,
    message_id: &str,
    current_thread_id: &str,
    rfc_message_id: Option<&str>,
    in_reply_to: Option<&str>,
    references_header: Option<&str>,
    from_email: &str,
    to_emails: &[String],
    subject: &str,
    category_id: &str,
    received_at: i64,
) -> Result<(), CoreError> {
    let mut ref_tokens = BTreeSet::new();
    if let Some(tok) = rfc_message_id.and_then(normalize_message_id_token) {
        ref_tokens.insert(tok);
    }
    ref_tokens.extend(parse_message_id_tokens(in_reply_to));
    ref_tokens.extend(parse_message_id_tokens(references_header));
    let own_rfc_tok = rfc_message_id.and_then(normalize_message_id_token);

    let mut matched_threads: BTreeSet<String> = BTreeSet::new();
    matched_threads.insert(current_thread_id.to_owned());
    let mut candidates: Vec<(String, i64, String)> = vec![(
        current_thread_id.to_owned(),
        received_at,
        message_id.to_owned(),
    )];

    if !ref_tokens.is_empty() {
        let mut clauses: Vec<String> = Vec::new();
        let mut query_params: Vec<rusqlite::types::Value> = vec![
            rusqlite::types::Value::Text(account_id.to_owned()),
            rusqlite::types::Value::Text(message_id.to_owned()),
        ];
        // Indexed exact lookup on `rfc_message_id` (handles both angle-bracketed
        // and bare normalized tokens).
        let mut rfc_placeholders = Vec::new();
        for tok in &ref_tokens {
            rfc_placeholders.push("?");
            query_params.push(rusqlite::types::Value::Text(tok.clone()));
            rfc_placeholders.push("?");
            query_params.push(rusqlite::types::Value::Text(format!("<{tok}>")));
        }
        if !rfc_placeholders.is_empty() {
            clauses.push(format!(
                "rfc_message_id IN ({})",
                rfc_placeholders.join(", ")
            ));
        }
        // Reverse & sibling lookup via `in_reply_to` / `references_header` LIKE.
        for tok in ref_tokens.iter().take(12) {
            let pat = format!("%{tok}%");
            clauses.push(
                "(in_reply_to LIKE ? OR references_header LIKE ?)".to_owned(),
            );
            query_params.push(rusqlite::types::Value::Text(pat.clone()));
            query_params.push(rusqlite::types::Value::Text(pat));
        }
        let sql = format!(
            "SELECT id, thread_id, received_at, rfc_message_id, in_reply_to,
                    references_header
             FROM messages
             WHERE account_id = ?
               AND id != ?
               AND folder_role != 'expunged'
               AND ({})",
            clauses.join(" OR ")
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(query_params), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
            ))
        })?;
        for row_res in rows {
            let (oid, otid, ots, orfc, oirt, orefs) = row_res?;
            let other_rfc =
                orfc.as_deref().and_then(normalize_message_id_token);
            let other_irt = parse_message_id_tokens(oirt.as_deref());
            let other_refs = parse_message_id_tokens(orefs.as_deref());
            let mut matched =
                other_rfc.as_ref().is_some_and(|tr| ref_tokens.contains(tr));
            if !matched && let Some(ref my_rfc) = own_rfc_tok {
                matched =
                    other_irt.contains(my_rfc) || other_refs.contains(my_rfc);
            }
            if !matched {
                // Sibling replies sharing the same referenced root/parent ID.
                matched = other_irt.iter().any(|t| ref_tokens.contains(t))
                    || other_refs.iter().any(|t| ref_tokens.contains(t));
            }
            if matched {
                matched_threads.insert(otid.clone());
                candidates.push((otid, ots, oid));
            }
        }
    }

    // Safe 14-day subject + overlapping non-self participant fallback when not
    // OTP / verification / automated sender.
    let self_has_otp = conn
        .query_row(
            "SELECT extracted_otp FROM messages WHERE id = ?1",
            params![message_id],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten()
        .is_some_and(|s| !s.trim().is_empty());
    let norm_subject = normalize_conversation_subject(subject);
    if category_id != "verification"
        && !self_has_otp
        && !is_automated_sender(from_email)
        && norm_subject.chars().count() >= 3
        && matched_threads.len() == 1
    {
        let account_email: Option<String> = conn
            .query_row(
                "SELECT email FROM accounts WHERE id = ?1",
                params![account_id],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .map(|e| e.trim().to_ascii_lowercase());
        let mut my_participants = parse_email_set(from_email, to_emails);
        if let Some(ref own) = account_email {
            my_participants.remove(own);
        }
        let min_ts =
            received_at.saturating_sub(SUBJECT_THREAD_FALLBACK_WINDOW_SECS);
        let max_ts =
            received_at.saturating_add(SUBJECT_THREAD_FALLBACK_WINDOW_SECS);
        let mut stmt = conn.prepare(
            "SELECT id, thread_id, received_at, from_email, to_json,
                    category_id, extracted_otp, subject
             FROM messages
             WHERE account_id = ?1
               AND id != ?2
               AND folder_role != 'expunged'
               AND received_at BETWEEN ?3 AND ?4",
        )?;
        let rows = stmt.query_map(
            params![account_id, message_id, min_ts, max_ts],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, String>(7)?,
                ))
            },
        )?;
        for row_res in rows {
            let (oid, otid, ots, ofrom, oto_json, ocat, ootp, osubj) = row_res?;
            if ocat == "verification"
                || ootp.as_deref().is_some_and(|s| !s.trim().is_empty())
                || is_automated_sender(&ofrom)
                || normalize_conversation_subject(&osubj) != norm_subject
            {
                continue;
            }
            let oto: Vec<String> =
                serde_json::from_str(&oto_json).unwrap_or_default();
            let mut other_participants = parse_email_set(&ofrom, &oto);
            if let Some(ref own) = account_email {
                other_participants.remove(own);
            }
            if !my_participants.is_empty()
                && my_participants
                    .intersection(&other_participants)
                    .next()
                    .is_some()
            {
                matched_threads.insert(otid.clone());
                candidates.push((otid, ots, oid));
            }
        }
    }

    if matched_threads.len() <= 1 {
        return Ok(());
    }

    let canonical = pick_canonical_thread_id(&candidates, current_thread_id);
    for old_tid in matched_threads {
        if old_tid != canonical {
            conn.execute(
                "UPDATE messages
                 SET thread_id = ?1
                 WHERE account_id = ?2 AND thread_id = ?3",
                params![canonical, account_id, old_tid],
            )?;
        }
    }
    conn.execute(
        "UPDATE messages SET thread_id = ?1 WHERE id = ?2 AND thread_id != ?1",
        params![canonical, message_id],
    )?;
    Ok(())
}

/// One-time migration backfill merging non-Gmail RFC 5322 threads per account
/// in a single O(N log N) union-find pass.
pub(super) fn backfill_rfc5322_threads_on_tx(
    tx: &rusqlite::Transaction<'_>,
) -> Result<(), CoreError> {
    struct BackfillRow {
        id: String,
        account_id: String,
        thread_id: String,
        rfc_id: Option<String>,
        in_reply_to: Option<String>,
        refs: Option<String>,
        from_email: String,
        to_emails: Vec<String>,
        subject: String,
        category_id: String,
        has_otp: bool,
        received_at: i64,
    }

    fn uf_find(parent: &mut [usize], mut x: usize) -> usize {
        while let Some(&p) = parent.get(x) {
            if p == x {
                break;
            }
            let gp = parent.get(p).copied().unwrap_or(p);
            if let Some(slot) = parent.get_mut(x) {
                *slot = gp;
            }
            x = p;
        }
        x
    }

    fn uf_union(parent: &mut [usize], a: usize, b: usize) {
        let ra = uf_find(parent, a);
        let rb = uf_find(parent, b);
        if ra != rb
            && let Some(slot) = parent.get_mut(rb)
        {
            *slot = ra;
        }
    }

    let account_emails: std::collections::HashMap<String, String> = {
        let mut stmt = tx.prepare("SELECT id, email FROM accounts")?;
        stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?.trim().to_ascii_lowercase(),
            ))
        })?
        .collect::<Result<_, _>>()?
    };

    let mut stmt = tx.prepare(
        "SELECT id, account_id, thread_id, rfc_message_id, in_reply_to,
                references_header, from_email, to_json, subject, category_id,
                extracted_otp, received_at
         FROM messages
         WHERE folder_role != 'expunged'
         ORDER BY account_id ASC, received_at ASC, id ASC",
    )?;
    let rows = stmt
        .query_map([], |row| {
            let to_json: String = row.get(7)?;
            let otp: Option<String> = row.get(10)?;
            Ok(BackfillRow {
                id: row.get(0)?,
                account_id: row.get(1)?,
                thread_id: row.get(2)?,
                rfc_id: row.get(3)?,
                in_reply_to: row.get(4)?,
                refs: row.get(5)?,
                from_email: row.get(6)?,
                to_emails: serde_json::from_str(&to_json).unwrap_or_default(),
                subject: row.get(8)?,
                category_id: row.get(9)?,
                has_otp: otp.as_deref().is_some_and(|s| !s.trim().is_empty()),
                received_at: row.get(11)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    drop(stmt);

    let mut by_account: BTreeMap<String, Vec<BackfillRow>> = BTreeMap::new();
    for r in rows {
        by_account.entry(r.account_id.clone()).or_default().push(r);
    }

    for (acc_id, acc_rows) in by_account {
        let n = acc_rows.len();
        if n <= 1 {
            continue;
        }
        let own_email = account_emails.get(&acc_id);
        let mut parent: Vec<usize> = (0..n).collect();
        let mut token_owner: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        let mut thread_owner: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        let mut by_subject: std::collections::HashMap<
            String,
            Vec<(usize, i64, BTreeSet<String>)>,
        > = std::collections::HashMap::new();

        for (idx, r) in acc_rows.iter().enumerate() {
            if let Some(&prev) = thread_owner.get(&r.thread_id) {
                uf_union(&mut parent, prev, idx);
            } else {
                thread_owner.insert(r.thread_id.clone(), idx);
            }
            let mut toks = BTreeSet::new();
            if let Some(t) =
                r.rfc_id.as_deref().and_then(normalize_message_id_token)
            {
                toks.insert(t);
            }
            toks.extend(parse_message_id_tokens(r.in_reply_to.as_deref()));
            toks.extend(parse_message_id_tokens(r.refs.as_deref()));
            for tok in toks {
                if let Some(&prev) = token_owner.get(&tok) {
                    uf_union(&mut parent, prev, idx);
                } else {
                    token_owner.insert(tok, idx);
                }
            }
        }

        // Safe 14-day subject + non-self participant fallback for non-OTP,
        // non-automated messages that did not already join a multi-message RFC
        // thread.
        for (idx, r) in acc_rows.iter().enumerate() {
            if r.category_id == "verification"
                || r.has_otp
                || is_automated_sender(&r.from_email)
            {
                continue;
            }
            let norm_subj = normalize_conversation_subject(&r.subject);
            if norm_subj.chars().count() < 3 {
                continue;
            }
            let mut parts = parse_email_set(&r.from_email, &r.to_emails);
            if let Some(own) = own_email {
                parts.remove(own);
            }
            if parts.is_empty() {
                continue;
            }
            let entry = by_subject.entry(norm_subj).or_default();
            for (prev_idx, prev_ts, prev_parts) in entry.iter().rev() {
                if r.received_at.saturating_sub(*prev_ts)
                    > SUBJECT_THREAD_FALLBACK_WINDOW_SECS
                {
                    break;
                }
                if parts.intersection(prev_parts).next().is_some() {
                    uf_union(&mut parent, *prev_idx, idx);
                }
            }
            entry.push((idx, r.received_at, parts));
        }

        let mut comps: BTreeMap<usize, Vec<(String, i64, String)>> =
            BTreeMap::new();
        let mut comp_members: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (idx, r) in acc_rows.iter().enumerate() {
            let root = uf_find(&mut parent, idx);
            comps.entry(root).or_default().push((
                r.thread_id.clone(),
                r.received_at,
                r.id.clone(),
            ));
            comp_members.entry(root).or_default().push(idx);
        }

        let mut update_stmt = tx.prepare(
            "UPDATE messages SET thread_id = ?1 WHERE id = ?2 AND thread_id != ?1",
        )?;
        for (root, candidates) in comps {
            if candidates.len() <= 1 {
                continue;
            }
            let canonical = pick_canonical_thread_id(&candidates, "");
            if let Some(members) = comp_members.get(&root) {
                for &idx in members {
                    if let Some(row) = acc_rows.get(idx)
                        && row.thread_id != canonical
                    {
                        update_stmt.execute(params![canonical, row.id])?;
                    }
                }
            }
        }
    }
    Ok(())
}
