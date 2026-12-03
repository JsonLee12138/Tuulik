//! Category, message, and FTS5 message search persistence operations.

use rusqlite::params;

use super::{Storage, parse_db_enum};
use crate::domain::Urgency;
use crate::dto::{
    CategorySummaryDto, MessageSearchHitDto, NewCategory, NewMessage,
};
use crate::error::CoreError;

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

    /// List categories with live total and unread counts.
    pub fn list_categories(
        &self,
    ) -> Result<Vec<CategorySummaryDto>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT
                c.id,
                c.name,
                c.default_urgency,
                COALESCE(SUM(CASE
                    WHEN m.id IS NOT NULL
                         AND m.is_read = 0
                         AND m.is_deleted_local = 0
                    THEN 1 ELSE 0 END), 0) AS unread_count,
                COALESCE(SUM(CASE
                    WHEN m.id IS NOT NULL AND m.is_deleted_local = 0
                    THEN 1 ELSE 0 END), 0) AS total_count,
                c.color_token
             FROM categories c
             LEFT JOIN messages m ON m.category_id = c.id
             GROUP BY c.id
             ORDER BY c.sort_order ASC, c.name ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let urgency_raw: String = row.get(2)?;
            let unread_i64: i64 = row.get(3)?;
            let total_i64: i64 = row.get(4)?;
            Ok(CategorySummaryDto {
                id: row.get(0)?,
                name: row.get(1)?,
                default_urgency: parse_db_enum(
                    2,
                    &urgency_raw,
                    Urgency::from_db,
                )?,
                unread_count: unread_i64.max(0) as u32,
                total_count: total_i64.max(0) as u32,
                color_token: row.get(5)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Insert a message (FTS5 index is updated automatically via trigger).
    pub fn insert_message(&self, msg: &NewMessage) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO messages (
                id, account_id, remote_uid, thread_id, from_name, from_email,
                from_domain, subject, snippet, body_text, is_read, is_starred,
                category_id, urgency, triage_source, received_at, created_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                ?15, ?16, ?16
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
                msg.snippet,
                msg.body_text,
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

    /// Full-text substring search over `messages_fts` (trigram tokenizer).
    pub fn search_messages_fts(
        &self,
        query: &str,
        limit: u32,
    ) -> Result<Vec<MessageSearchHitDto>, CoreError> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        // Quote the search phrase so FTS5 treats punctuation safely.
        let escaped = format!("\"{}\"", trimmed.replace('"', "\"\""));
        let mut stmt = self.conn.prepare(
            "SELECT
                m.id, m.account_id, m.from_email, m.subject, m.snippet,
                m.category_id, m.urgency, m.is_read, m.received_at
             FROM messages_fts f
             JOIN messages m ON m.id = f.message_id
             WHERE messages_fts MATCH ?1 AND m.is_deleted_local = 0
             ORDER BY m.received_at DESC
             LIMIT ?2",
        )?;
        let rows =
            stmt.query_map(params![escaped, i64::from(limit)], |row| {
                let urgency_raw: String = row.get(6)?;
                let is_read_int: i64 = row.get(7)?;
                Ok(MessageSearchHitDto {
                    id: row.get(0)?,
                    account_id: row.get(1)?,
                    from_email: row.get(2)?,
                    subject: row.get(3)?,
                    snippet: row.get(4)?,
                    category_id: row.get(5)?,
                    urgency: parse_db_enum(6, &urgency_raw, Urgency::from_db)?,
                    is_read: is_read_int != 0,
                    received_at: row.get(8)?,
                })
            })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }
}
