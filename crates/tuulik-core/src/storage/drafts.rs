//! `SQLite` DAO methods for compose drafts (`compose_drafts` table, v14).

use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use super::Storage;
use crate::dto_compose::{
    ComposeAttachmentDto, ComposeDraftDto, SaveComposeDraftRequest,
};
use crate::error::CoreError;

/// Maximum aggregate decoded attachment bytes stored per compose draft or email (`25 MiB`).
pub const MAX_COMPOSE_DRAFT_ATTACHMENTS_BYTES: u64 = 25 * 1024 * 1024;

impl Storage {
    /// List persisted compose drafts newest-first, optionally filtered by `account_id`.
    pub fn list_compose_drafts(
        &self,
        account_id: Option<&str>,
    ) -> Result<Vec<ComposeDraftDto>, CoreError> {
        let normalized_account = account_id
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"));
        let mut stmt = self.conn.prepare(
            "SELECT
                id, account_id, to_json, cc_json, bcc_json, subject,
                body_html, body_text, attachments_json, updated_at, created_at
             FROM compose_drafts
             WHERE (?1 IS NULL OR account_id = ?1)
             ORDER BY updated_at DESC, id ASC",
        )?;
        let rows = stmt.query_map(params![normalized_account], |row| {
            let to_raw: String = row.get(2)?;
            let cc_raw: String = row.get(3)?;
            let bcc_raw: String = row.get(4)?;
            let att_raw: String = row.get(8)?;
            Ok(ComposeDraftDto {
                id: row.get(0)?,
                account_id: row.get(1)?,
                to: serde_json::from_str(&to_raw).unwrap_or_default(),
                cc: serde_json::from_str(&cc_raw).unwrap_or_default(),
                bcc: serde_json::from_str(&bcc_raw).unwrap_or_default(),
                subject: row.get(5)?,
                body_html: row.get(6)?,
                body_text: row.get(7)?,
                attachments: serde_json::from_str(&att_raw).unwrap_or_default(),
                updated_at: row.get(9)?,
                created_at: row.get(10)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Create or update a compose draft in `compose_drafts`.
    pub fn save_compose_draft(
        &mut self,
        req: &SaveComposeDraftRequest,
        now_secs: i64,
    ) -> Result<ComposeDraftDto, CoreError> {
        let account_id = req.account_id.trim();
        if account_id.is_empty() {
            return Err(CoreError::InvalidInput(
                "compose draft `accountId` must not be empty".to_owned(),
            ));
        }
        let account_exists: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1 FROM accounts WHERE id = ?1",
                params![account_id],
                |r| r.get(0),
            )
            .optional()?;
        if account_exists.is_none() {
            return Err(CoreError::NotFound(format!("account `{account_id}`")));
        }

        let total_att_bytes: u64 = req
            .attachments
            .iter()
            .fold(0_u64, |acc, a| acc.saturating_add(a.size_bytes));
        if total_att_bytes > MAX_COMPOSE_DRAFT_ATTACHMENTS_BYTES {
            return Err(CoreError::InvalidInput(
                "total compose attachment size exceeds 25 MiB limit".to_owned(),
            ));
        }

        let draft_id = req
            .id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or_else(
                || format!("draft-{}", Uuid::new_v4()),
                ToOwned::to_owned,
            );
        if draft_id.len() > 128 {
            return Err(CoreError::InvalidInput(
                "draft id exceeds 128 characters".to_owned(),
            ));
        }

        let existing_created_at: Option<i64> = self
            .conn
            .query_row(
                "SELECT created_at FROM compose_drafts WHERE id = ?1",
                params![&draft_id],
                |r| r.get(0),
            )
            .optional()?;
        let created_at = existing_created_at.unwrap_or(now_secs);

        let to_json = serde_json::to_string(&req.to)?;
        let cc_json = serde_json::to_string(&req.cc)?;
        let bcc_json = serde_json::to_string(&req.bcc)?;
        let sanitized_attachments: Vec<ComposeAttachmentDto> = req
            .attachments
            .iter()
            .map(|a| ComposeAttachmentDto {
                id: a.id.clone(),
                filename: a.filename.clone(),
                mime_type: a.mime_type.clone(),
                size_bytes: a.size_bytes,
                data_base64: a.data_base64.clone(),
            })
            .collect();
        let attachments_json = serde_json::to_string(&sanitized_attachments)?;

        self.conn.execute(
            "INSERT INTO compose_drafts (
                id, account_id, to_json, cc_json, bcc_json, subject,
                body_html, body_text, attachments_json, updated_at, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(id) DO UPDATE SET
                account_id = excluded.account_id,
                to_json = excluded.to_json,
                cc_json = excluded.cc_json,
                bcc_json = excluded.bcc_json,
                subject = excluded.subject,
                body_html = excluded.body_html,
                body_text = excluded.body_text,
                attachments_json = excluded.attachments_json,
                updated_at = excluded.updated_at",
            params![
                &draft_id,
                account_id,
                to_json,
                cc_json,
                bcc_json,
                &req.subject,
                &req.body_html,
                &req.body_text,
                attachments_json,
                now_secs,
                created_at,
            ],
        )?;

        Ok(ComposeDraftDto {
            id: draft_id,
            account_id: account_id.to_owned(),
            to: req.to.clone(),
            cc: req.cc.clone(),
            bcc: req.bcc.clone(),
            subject: req.subject.clone(),
            body_html: req.body_html.clone(),
            body_text: req.body_text.clone(),
            attachments: sanitized_attachments,
            updated_at: now_secs,
            created_at,
        })
    }

    /// Delete a compose draft by `draft_id`.
    pub fn delete_compose_draft(
        &self,
        draft_id: &str,
    ) -> Result<bool, CoreError> {
        let trimmed = draft_id.trim();
        if trimmed.is_empty() {
            return Ok(false);
        }
        let affected = self.conn.execute(
            "DELETE FROM compose_drafts WHERE id = ?1",
            params![trimmed],
        )?;
        Ok(affected > 0)
    }
}
