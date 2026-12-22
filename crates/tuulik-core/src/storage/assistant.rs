//! `SQLite` DAO for `assistant_threads` and `assistant_messages`.

use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use super::{Storage, parse_db_enum};
use crate::dto::{
    AssistantBlockDto, AssistantContextSnapshotDto, AssistantMessageDto,
    AssistantMessageRole, AssistantThreadDetailDto, AssistantThreadSummaryDto,
    AssistantTurnStatus, CreateAssistantThreadRequest,
};
use crate::error::CoreError;

const DEFAULT_THREAD_LIST_LIMIT: u32 = 50;
const MAX_THREAD_LIST_LIMIT: u32 = 200;

impl Storage {
    /// List persisted assistant threads ordered by most recently updated first.
    pub fn list_assistant_threads(
        &self,
        limit: Option<u32>,
    ) -> Result<Vec<AssistantThreadSummaryDto>, CoreError> {
        let cap = limit
            .unwrap_or(DEFAULT_THREAD_LIST_LIMIT)
            .clamp(1, MAX_THREAD_LIST_LIMIT);
        let mut stmt = self.conn.prepare(
            "SELECT id, title, bound_message_id, bound_thread_id, created_at, updated_at
             FROM assistant_threads
             ORDER BY updated_at DESC, id ASC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![i64::from(cap)], |r| {
            Ok(AssistantThreadSummaryDto {
                id: r.get(0)?,
                title: r.get(1)?,
                bound_message_id: r.get(2)?,
                bound_thread_id: r.get(3)?,
                created_at: r.get(4)?,
                updated_at: r.get(5)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Fetch a single assistant thread along with its ordered messages and
    /// structured trace blocks.
    pub fn get_assistant_thread(
        &self,
        thread_id: &str,
    ) -> Result<Option<AssistantThreadDetailDto>, CoreError> {
        let thread = self
            .conn
            .query_row(
                "SELECT id, title, bound_message_id, bound_thread_id, created_at, updated_at
                 FROM assistant_threads
                 WHERE id = ?1",
                params![thread_id],
                |r| {
                    Ok(AssistantThreadSummaryDto {
                        id: r.get(0)?,
                        title: r.get(1)?,
                        bound_message_id: r.get(2)?,
                        bound_thread_id: r.get(3)?,
                        created_at: r.get(4)?,
                        updated_at: r.get(5)?,
                    })
                },
            )
            .optional()?;
        let Some(thread) = thread else {
            return Ok(None);
        };
        let mut stmt = self.conn.prepare(
            "SELECT
                id, thread_id, role, content_text, blocks_json, status,
                context_json, error_message, created_at
             FROM assistant_messages
             WHERE thread_id = ?1 AND reverted_at IS NULL
             ORDER BY rowid ASC",
        )?;
        let rows = stmt.query_map(params![thread_id], |r| {
            let role_raw: String = r.get(2)?;
            let blocks_raw: String = r.get(4)?;
            let status_raw: String = r.get(5)?;
            let ctx_raw: Option<String> = r.get(6)?;
            let blocks: Vec<AssistantBlockDto> =
                serde_json::from_str(&blocks_raw).unwrap_or_default();
            let context_snapshot: Option<AssistantContextSnapshotDto> =
                ctx_raw.and_then(|s| serde_json::from_str(&s).ok());
            Ok(AssistantMessageDto {
                id: r.get(0)?,
                thread_id: r.get(1)?,
                role: parse_db_enum(
                    2,
                    &role_raw,
                    AssistantMessageRole::from_db,
                )?,
                content_text: r.get(3)?,
                blocks,
                status: parse_db_enum(
                    5,
                    &status_raw,
                    AssistantTurnStatus::from_db,
                )?,
                context_snapshot,
                error_message: r.get(7)?,
                created_at: r.get(8)?,
            })
        })?;
        let messages = rows.collect::<Result<Vec<_>, _>>()?;
        Ok(Some(AssistantThreadDetailDto { thread, messages }))
    }

    /// Create a new assistant conversation thread.
    pub fn create_assistant_thread(
        &self,
        req: &CreateAssistantThreadRequest,
        now_secs: i64,
    ) -> Result<AssistantThreadSummaryDto, CoreError> {
        let id = format!("ast-{}", Uuid::new_v4());
        let title = req
            .title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("新对话")
            .chars()
            .take(80)
            .collect::<String>();
        self.conn.execute(
            "INSERT INTO assistant_threads (
                id, title, bound_message_id, bound_thread_id, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
            params![
                id,
                title,
                req.bound_message_id,
                req.bound_thread_id,
                now_secs,
            ],
        )?;
        Ok(AssistantThreadSummaryDto {
            id,
            title,
            bound_message_id: req.bound_message_id.clone(),
            bound_thread_id: req.bound_thread_id.clone(),
            created_at: now_secs,
            updated_at: now_secs,
        })
    }

    /// Delete an assistant thread (`ON DELETE CASCADE` removes messages).
    pub fn delete_assistant_thread(
        &self,
        thread_id: &str,
    ) -> Result<bool, CoreError> {
        let deleted = self.conn.execute(
            "DELETE FROM assistant_threads WHERE id = ?1",
            params![thread_id],
        )?;
        Ok(deleted > 0)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "assistant message persistence carries explicit columns matching schema v21"
    )]
    pub fn insert_assistant_message(
        &self,
        id: &str,
        thread_id: &str,
        role: AssistantMessageRole,
        content_text: &str,
        blocks: &[AssistantBlockDto],
        status: AssistantTurnStatus,
        context_snapshot: Option<&AssistantContextSnapshotDto>,
        error_message: Option<&str>,
        now_secs: i64,
    ) -> Result<AssistantMessageDto, CoreError> {
        let blocks_json = serde_json::to_string(blocks)?;
        let context_json =
            context_snapshot.map(serde_json::to_string).transpose()?;
        self.conn.execute(
            "INSERT INTO assistant_messages (
                id, thread_id, role, content_text, blocks_json, status,
                context_json, error_message, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                thread_id,
                role.as_str(),
                content_text,
                blocks_json,
                status.as_str(),
                context_json,
                error_message,
                now_secs,
            ],
        )?;
        self.conn.execute(
            "UPDATE assistant_threads SET updated_at = ?2 WHERE id = ?1",
            params![thread_id, now_secs],
        )?;
        Ok(AssistantMessageDto {
            id: id.to_owned(),
            thread_id: thread_id.to_owned(),
            role,
            content_text: content_text.to_owned(),
            blocks: blocks.to_vec(),
            status,
            context_snapshot: context_snapshot.cloned(),
            error_message: error_message.map(str::to_owned),
            created_at: now_secs,
        })
    }

    /// Update an assistant message with finalized content, ordered trace blocks,
    /// turn status, and optional error message.
    pub fn update_assistant_message_result(
        &self,
        message_id: &str,
        content_text: &str,
        blocks: &[AssistantBlockDto],
        status: AssistantTurnStatus,
        error_message: Option<&str>,
        now_secs: i64,
    ) -> Result<(), CoreError> {
        let blocks_json = serde_json::to_string(blocks)?;
        self.conn.execute(
            "UPDATE assistant_messages
             SET content_text = ?2,
                 blocks_json = ?3,
                 status = ?4,
                 error_message = ?5
             WHERE id = ?1 AND reverted_at IS NULL",
            params![
                message_id,
                content_text,
                blocks_json,
                status.as_str(),
                error_message,
            ],
        )?;
        self.conn.execute(
            "UPDATE assistant_threads
             SET updated_at = ?2
             WHERE id = (
                 SELECT thread_id FROM assistant_messages
                 WHERE id = ?1 AND reverted_at IS NULL
             )",
            params![message_id, now_secs],
        )?;
        Ok(())
    }

    /// Soft-revert a user message and all subsequent messages in `thread_id`.
    ///
    /// Marks matching active rows with `reverted_at = now_secs` so they remain
    /// in `SQLite` for auditability while disappearing from active thread reads
    /// and future model context.
    pub fn revert_assistant_thread_to_message(
        &mut self,
        thread_id: &str,
        message_id: &str,
        now_secs: i64,
    ) -> Result<(usize, String, Vec<AssistantMessageDto>), CoreError> {
        let tid = thread_id.trim();
        let mid = message_id.trim();
        if tid.is_empty() {
            return Err(CoreError::InvalidInput(
                "assistant thread_id must not be empty".to_owned(),
            ));
        }
        if mid.is_empty() {
            return Err(CoreError::InvalidInput(
                "assistant message_id must not be empty".to_owned(),
            ));
        }

        let tx = self.conn.transaction()?;
        let thread_exists: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM assistant_threads WHERE id = ?1",
                params![tid],
                |r| r.get(0),
            )
            .optional()?;
        if thread_exists.is_none() {
            return Err(CoreError::NotFound(format!(
                "assistant thread `{tid}`"
            )));
        }

        let target: Option<(i64, String, String)> = tx
            .query_row(
                "SELECT rowid, role, content_text
                 FROM assistant_messages
                 WHERE id = ?1 AND thread_id = ?2 AND reverted_at IS NULL",
                params![mid, tid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((target_rowid, role_raw, content_text)) = target else {
            return Err(CoreError::NotFound(format!(
                "assistant message `{mid}` in thread `{tid}`"
            )));
        };
        if role_raw != AssistantMessageRole::User.as_str() {
            return Err(CoreError::InvalidInput(
                "only user messages can be reverted".to_owned(),
            ));
        }

        let reverted_count = tx.execute(
            "UPDATE assistant_messages
             SET reverted_at = ?3
             WHERE thread_id = ?1
               AND reverted_at IS NULL
               AND rowid >= ?2",
            params![tid, target_rowid, now_secs],
        )?;
        tx.execute(
            "UPDATE assistant_threads SET updated_at = ?2 WHERE id = ?1",
            params![tid, now_secs],
        )?;
        tx.commit()?;

        let messages = self
            .get_assistant_thread(tid)?
            .map(|detail| detail.messages)
            .unwrap_or_default();
        Ok((reverted_count, content_text, messages))
    }
}
