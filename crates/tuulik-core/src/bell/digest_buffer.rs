//! Persistent `SQLite` digest buffer (`digest_buffer`) and Wind Chime summary
//! aggregation so daemon restarts never lose pending `Digest` notifications.

use std::collections::BTreeMap;

use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::adapters::{
    NotificationPayload, NotificationTarget, NotificationTargetKind,
};
use crate::domain::Urgency;
use crate::error::CoreError;
use crate::storage::Storage;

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
        if ids.is_empty() {
            return Ok(0);
        }
        let tx = self.conn.transaction()?;
        let mut updated = 0_usize;
        for id in ids {
            updated += tx.execute(
                "UPDATE digest_buffer
                 SET flushed_at = ?2
                 WHERE id = ?1 AND flushed_at IS NULL",
                params![id, flushed_at],
            )?;
        }
        tx.commit()?;
        Ok(updated)
    }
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

    let first_account_id = items[0].account_id.as_str();
    let single_account = items
        .iter()
        .all(|item| item.account_id == first_account_id)
        .then(|| first_account_id.to_owned());
    let first_category_id = items[0].category_id.as_str();
    let single_category = items
        .iter()
        .all(|item| item.category_id == first_category_id)
        .then(|| first_category_id.to_owned());
    let single_message =
        (items.len() == 1).then(|| items[0].message_id.clone());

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
