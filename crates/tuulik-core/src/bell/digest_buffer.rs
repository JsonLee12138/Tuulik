//! Persistent `SQLite` digest buffer (`digest_buffer`) and Wind Chime summary
//! aggregation so daemon restarts never lose pending `Digest` notifications.

use std::collections::BTreeMap;

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::dto::{DigestBatchMessageDto, ListDigestBatchResponseDto};
use super::scheduler::compute_reply_capable;
use crate::adapters::{
    DigestBatchPayload, DigestDeliveryMode, NotificationActionIntent,
    NotificationPayload, NotificationTarget, NotificationTargetKind,
};
use crate::domain::Urgency;
use crate::error::CoreError;
use crate::storage::Storage;

/// Maximum number of individual native notifications stacked in a single
/// `NativeThreadStack` digest flush before emitting an overflow summary card.
pub const MAX_NATIVE_DIGEST_STACK: usize = 5;

/// Deterministic per-account native notification group identifier.
pub fn account_digest_thread_group_id(account_id: &str) -> String {
    format!("tuulik-digest:{account_id}")
}

/// Pending `digest_buffer` row enriched with live-message validity and
/// reply-capability metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingDigestRow {
    pub item: DigestBufferItem,
    pub received_at: i64,
    pub is_live: bool,
    pub reply_capable: bool,
}

/// Single queued notification entry persisted in `digest_buffer`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DigestBufferItem {
    pub id: String,
    pub message_id: String,
    pub account_id: String,
    pub category_id: String,
    pub category_name: String,
    pub from_email: String,
    pub subject: String,
    pub ai_summary: Option<String>,
    pub enqueued_at: i64,
}

impl Storage {
    /// Persist a pending digest notification into `digest_buffer`.
    pub fn enqueue_digest_item(
        &self,
        item: &DigestBufferItem,
    ) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO digest_buffer (
                id, message_id, account_id, category_id, category_name,
                from_email, subject, ai_summary, enqueued_at, flushed_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, NULL)",
            params![
                item.id,
                item.message_id,
                item.account_id,
                item.category_id,
                item.category_name,
                item.from_email,
                item.subject,
                item.ai_summary,
                item.enqueued_at,
            ],
        )?;
        Ok(())
    }

    /// Load all unflushed digest items in chronological order.
    pub fn list_pending_digest_items(
        &self,
    ) -> Result<Vec<DigestBufferItem>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT
                id, message_id, account_id, category_id, category_name,
                from_email, subject, ai_summary, enqueued_at
             FROM digest_buffer
             WHERE flushed_at IS NULL
             ORDER BY enqueued_at ASC, id ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(DigestBufferItem {
                id: row.get(0)?,
                message_id: row.get(1)?,
                account_id: row.get(2)?,
                category_id: row.get(3)?,
                category_name: row.get(4)?,
                from_email: row.get(5)?,
                subject: row.get(6)?,
                ai_summary: row.get(7)?,
                enqueued_at: row.get(8)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Load all unflushed `digest_buffer` rows joined with `messages` and
    /// `accounts` to filter out deleted/trash/spam/expunged messages and
    /// compute accurate `reply_capable` metadata.
    pub fn load_pending_digest_rows(
        &self,
    ) -> Result<Vec<PendingDigestRow>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT
                d.id, d.message_id, d.account_id, d.category_id, d.category_name,
                d.from_email, d.subject, d.ai_summary, d.enqueued_at,
                m.id, m.is_deleted_local, m.folder_role,
                m.reply_to_email, m.list_id, m.list_unsubscribe,
                m.list_unsub_post, m.extracted_otp,
                a.email, m.received_at
             FROM digest_buffer d
             LEFT JOIN messages m ON m.id = d.message_id
             LEFT JOIN accounts a ON a.id = d.account_id
             WHERE d.flushed_at IS NULL
             ORDER BY d.enqueued_at ASC, COALESCE(m.received_at, d.enqueued_at) ASC, d.id ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let item = DigestBufferItem {
                id: row.get(0)?,
                message_id: row.get(1)?,
                account_id: row.get(2)?,
                category_id: row.get(3)?,
                category_name: row.get(4)?,
                from_email: row.get(5)?,
                subject: row.get(6)?,
                ai_summary: row.get(7)?,
                enqueued_at: row.get(8)?,
            };
            let msg_exists: Option<String> = row.get(9)?;
            let is_deleted_local: Option<i64> = row.get(10)?;
            let folder_role: Option<String> = row.get(11)?;
            let reply_to_email: Option<String> = row.get(12)?;
            let list_id: Option<String> = row.get(13)?;
            let list_unsubscribe: Option<String> = row.get(14)?;
            let list_unsub_post: Option<String> = row.get(15)?;
            let extracted_otp: Option<String> = row.get(16)?;
            let account_email: Option<String> = row.get(17)?;
            let received_at: i64 =
                row.get::<_, Option<i64>>(18)?.unwrap_or(item.enqueued_at);

            let is_live = msg_exists.is_some()
                && is_deleted_local.unwrap_or(1) == 0
                && !matches!(
                    folder_role.as_deref(),
                    Some("trash" | "spam" | "expunged")
                );
            let has_list_headers = has_non_empty(list_id.as_deref())
                || has_non_empty(list_unsubscribe.as_deref())
                || has_non_empty(list_unsub_post.as_deref());
            let has_otp = has_non_empty(extracted_otp.as_deref());
            let reply_capable = is_live
                && compute_reply_capable(
                    &item.from_email,
                    reply_to_email.as_deref(),
                    account_email.as_deref(),
                    has_list_headers,
                    has_otp,
                );
            Ok(PendingDigestRow {
                item,
                received_at,
                is_live,
                reply_capable,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Count unflushed digest entries currently persisted in `digest_buffer`.
    pub fn count_pending_digest_items(&self) -> Result<u64, CoreError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM digest_buffer WHERE flushed_at IS NULL",
            [],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as u64)
    }

    /// Atomically mark a batch of digest entries as flushed.
    pub fn mark_digest_items_flushed(
        &mut self,
        ids: &[String],
        flushed_at: i64,
    ) -> Result<usize, CoreError> {
        self.mark_digest_items_flushed_with_batch(ids, flushed_at, None)
    }

    /// Atomically mark a batch of digest entries as flushed and optionally
    /// associate them with `flush_batch_id`.
    pub fn mark_digest_items_flushed_with_batch(
        &mut self,
        ids: &[String],
        flushed_at: i64,
        flush_batch_id: Option<&str>,
    ) -> Result<usize, CoreError> {
        if ids.is_empty() {
            return Ok(0);
        }
        let tx = self.conn.transaction()?;
        let mut updated = 0_usize;
        for id in ids {
            updated += tx.execute(
                "UPDATE digest_buffer
                 SET flushed_at = ?2,
                     flush_batch_id = ?3
                 WHERE id = ?1 AND flushed_at IS NULL",
                params![id, flushed_at, flush_batch_id],
            )?;
        }
        tx.commit()?;
        Ok(updated)
    }

    /// Compute `reply_capable` for `message_id` from persisted message/account
    /// metadata (falling back to pure address checks if the message row is
    /// absent).
    pub fn load_message_reply_capable(
        &self,
        message_id: &str,
        from_email: &str,
        has_otp: bool,
    ) -> Result<bool, CoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT
                    m.from_email, m.reply_to_email,
                    m.list_id, m.list_unsubscribe, m.list_unsub_post,
                    m.extracted_otp, a.email
                 FROM messages m
                 LEFT JOIN accounts a ON a.id = m.account_id
                 WHERE m.id = ?1",
                params![message_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, Option<String>>(5)?,
                        r.get::<_, Option<String>>(6)?,
                    ))
                },
            )
            .optional()?;

        if let Some((
            stored_from,
            reply_to_email,
            list_id,
            list_unsubscribe,
            list_unsub_post,
            stored_otp,
            account_email,
        )) = row
        {
            let has_list_headers = has_non_empty(list_id.as_deref())
                || has_non_empty(list_unsubscribe.as_deref())
                || has_non_empty(list_unsub_post.as_deref());
            let effective_otp = has_otp || has_non_empty(stored_otp.as_deref());
            let effective_from = if stored_from.trim().is_empty() {
                from_email
            } else {
                stored_from.as_str()
            };
            Ok(compute_reply_capable(
                effective_from,
                reply_to_email.as_deref(),
                account_email.as_deref(),
                has_list_headers,
                effective_otp,
            ))
        } else {
            Ok(compute_reply_capable(
                from_email, None, None, false, has_otp,
            ))
        }
    }

    /// List live messages belonging to a flushed digest batch, newest first.
    pub fn list_digest_batch_messages(
        &self,
        batch_id: &str,
    ) -> Result<ListDigestBatchResponseDto, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT
                d.id, d.message_id, d.account_id, d.category_id, d.category_name,
                d.from_email, d.subject,
                COALESCE(NULLIF(d.ai_summary, ''), NULLIF(m.ai_summary, ''), NULLIF(m.snippet, '')),
                d.enqueued_at,
                m.reply_to_email, m.list_id, m.list_unsubscribe,
                m.list_unsub_post, m.extracted_otp, a.email
             FROM digest_buffer d
             INNER JOIN messages m ON m.id = d.message_id
             LEFT JOIN accounts a ON a.id = d.account_id
             WHERE d.flush_batch_id = ?1
               AND m.is_deleted_local = 0
               AND m.folder_role NOT IN ('trash', 'spam', 'expunged')
             ORDER BY d.enqueued_at DESC, m.received_at DESC, d.id DESC",
        )?;
        let rows = stmt.query_map(params![batch_id], |row| {
            let from_email: String = row.get(5)?;
            let reply_to_email: Option<String> = row.get(9)?;
            let list_id: Option<String> = row.get(10)?;
            let list_unsubscribe: Option<String> = row.get(11)?;
            let list_unsub_post: Option<String> = row.get(12)?;
            let extracted_otp: Option<String> = row.get(13)?;
            let account_email: Option<String> = row.get(14)?;

            let has_list_headers = has_non_empty(list_id.as_deref())
                || has_non_empty(list_unsubscribe.as_deref())
                || has_non_empty(list_unsub_post.as_deref());
            let has_otp = has_non_empty(extracted_otp.as_deref());
            let reply_capable = compute_reply_capable(
                &from_email,
                reply_to_email.as_deref(),
                account_email.as_deref(),
                has_list_headers,
                has_otp,
            );

            Ok(DigestBatchMessageDto {
                id: row.get(0)?,
                message_id: row.get(1)?,
                account_id: row.get(2)?,
                category_id: row.get(3)?,
                category_name: row.get(4)?,
                from_email,
                subject: row.get(6)?,
                ai_summary: row.get(7)?,
                enqueued_at: row.get(8)?,
                reply_capable,
            })
        })?;
        let items = rows.collect::<Result<Vec<_>, _>>()?;
        Ok(ListDigestBatchResponseDto {
            batch_id: batch_id.to_owned(),
            items,
        })
    }
}

fn has_non_empty(raw: Option<&str>) -> bool {
    raw.is_some_and(|value| !value.trim().is_empty())
}

/// Build a complete [`DigestBatchPayload`] for live queued digest entries.
///
/// Orders individual item notifications newest-first grouped per account
/// (`tuulik-digest:{account_id}`), and equips the summary fallback card with
/// `OpenDigestBatch`.
pub fn build_digest_batch_payload(
    batch_id: &str,
    delivery_mode: DigestDeliveryMode,
    live_rows: &[PendingDigestRow],
) -> Option<DigestBatchPayload> {
    if live_rows.is_empty() {
        return None;
    }

    let raw_items: Vec<DigestBufferItem> =
        live_rows.iter().map(|row| row.item.clone()).collect();
    let mut summary = build_digest_summary_payload(&raw_items)?;
    summary.digest_batch_id = Some(batch_id.to_owned());
    let single_account_group = summary
        .target
        .as_ref()
        .and_then(|target| target.account_id.as_deref())
        .map(account_digest_thread_group_id);
    summary.thread_group_id = Some(
        single_account_group.unwrap_or_else(|| "tuulik-digest".to_owned()),
    );
    if let Some(target) = summary.target.as_mut() {
        target.action_intent = Some(NotificationActionIntent::OpenDigestBatch);
        target.digest_batch_id = Some(batch_id.to_owned());
    }

    let mut newest_first: Vec<&PendingDigestRow> = live_rows.iter().collect();
    newest_first.sort_by(|a, b| {
        b.item
            .enqueued_at
            .cmp(&a.item.enqueued_at)
            .then_with(|| b.received_at.cmp(&a.received_at))
            .then_with(|| b.item.id.cmp(&a.item.id))
    });

    let items = newest_first
        .into_iter()
        .enumerate()
        .map(|(idx, row)| {
            let item = &row.item;
            let title = if item.subject.trim().is_empty() {
                item.from_email.clone()
            } else {
                item.subject.clone()
            };
            let body = item
                .ai_summary
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map_or_else(
                    || format!("{} · {}", item.from_email, item.category_name),
                    |sum| format!("{sum} ({})", item.from_email),
                );
            NotificationPayload {
                title,
                body,
                urgency: Urgency::Digest,
                otp_code: None,
                target: Some(NotificationTarget {
                    kind: NotificationTargetKind::Message,
                    account_id: Some(item.account_id.clone()),
                    folder_role: Some("inbox".to_owned()),
                    category_id: Some(item.category_id.clone()),
                    message_id: Some(item.message_id.clone()),
                    action_intent: Some(NotificationActionIntent::OpenMessage),
                    digest_batch_id: Some(batch_id.to_owned()),
                    failed_reply_id: None,
                }),
                thread_group_id: Some(account_digest_thread_group_id(
                    &item.account_id,
                )),
                silent_delivery: idx > 0,
                reply_capable: row.reply_capable,
                digest_batch_id: Some(batch_id.to_owned()),
            }
        })
        .collect();

    Some(DigestBatchPayload {
        batch_id: batch_id.to_owned(),
        delivery_mode,
        max_native_stack: MAX_NATIVE_DIGEST_STACK,
        summary,
        items,
    })
}

/// Aggregate a non-empty batch of queued [`DigestBufferItem`]s by category and
/// subject into a single concise Wind Chime summary [`NotificationPayload`].
pub fn build_digest_summary_payload(
    items: &[DigestBufferItem],
) -> Option<NotificationPayload> {
    if items.is_empty() {
        return None;
    }

    let mut by_category: BTreeMap<&str, Vec<&DigestBufferItem>> =
        BTreeMap::new();
    for item in items {
        let key = if item.category_name.trim().is_empty() {
            item.category_id.as_str()
        } else {
            item.category_name.as_str()
        };
        by_category.entry(key).or_default().push(item);
    }

    let total = items.len();
    let title = if by_category.len() == 1 {
        let (cat, list) = by_category.iter().next()?;
        format!("{cat}：新增 {} 封邮件", list.len())
    } else {
        format!("Tuulik 风铃摘要：新增 {total} 封邮件")
    };

    let mut lines = Vec::new();
    for (cat, list) in &by_category {
        let sample_subjects: Vec<String> = list
            .iter()
            .take(2)
            .map(|item| {
                let text = item
                    .ai_summary
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(item.subject.as_str());
                truncate_chars_safe(text.trim(), 48)
            })
            .collect();
        let suffix = if list.len() > 2 { " 等" } else { "" };
        lines.push(format!(
            "{cat}：新增 {} 封（{}{}）",
            list.len(),
            sample_subjects.join(" / "),
            suffix
        ));
    }

    let first_item = items.first()?;
    let first_account_id = first_item.account_id.as_str();
    let single_account = items
        .iter()
        .all(|item| item.account_id == first_account_id)
        .then(|| first_account_id.to_owned());
    let first_category_id = first_item.category_id.as_str();
    let single_category = items
        .iter()
        .all(|item| item.category_id == first_category_id)
        .then(|| first_category_id.to_owned());
    let single_message =
        (items.len() == 1).then(|| first_item.message_id.clone());

    Some(NotificationPayload {
        title,
        body: lines.join("；"),
        urgency: Urgency::Digest,
        otp_code: None,
        target: Some(NotificationTarget {
            kind: NotificationTargetKind::Digest,
            account_id: single_account,
            folder_role: Some("inbox".to_owned()),
            category_id: single_category,
            message_id: single_message,
            action_intent: None,
            digest_batch_id: None,
            failed_reply_id: None,
        }),
        thread_group_id: None,
        silent_delivery: false,
        reply_capable: false,
        digest_batch_id: None,
    })
}

fn truncate_chars_safe(input: &str, max_chars: usize) -> String {
    match input.char_indices().nth(max_chars) {
        Some((idx, _)) => format!("{}…", &input[..idx]),
        None => input.to_owned(),
    }
}
