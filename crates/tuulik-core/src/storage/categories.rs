//! Transactional category CRUD operations shared by the UI management API
//! and ADR-002 MCP L3 approval execution.

use rusqlite::{OptionalExtension, Transaction, params};
use uuid::Uuid;

use super::{Storage, parse_db_enum};
use crate::domain::Urgency;
use crate::dto::{
    CategorySummaryDto, CreateCategoryRequest, DeleteCategoryRequest,
    DeleteCategoryResponseDto, UpdateCategoryRequest,
};
use crate::error::CoreError;

const MAX_CATEGORY_NAME_CHARS: usize = 64;
const MAX_CATEGORY_PROMPT_CHARS: usize = 500;
const MAX_COLOR_TOKEN_CHARS: usize = 32;

impl Storage {
    /// Create a category directly (UI action or L2 MCP `create_category`).
    pub fn create_category_direct(
        &mut self,
        req: &CreateCategoryRequest,
        actor: &str,
        now_secs: i64,
    ) -> Result<CategorySummaryDto, CoreError> {
        let name =
            validate_category_text("name", &req.name, MAX_CATEGORY_NAME_CHARS)?;
        let prompt = validate_category_text(
            "descriptionPrompt",
            &req.description_prompt,
            MAX_CATEGORY_PROMPT_CHARS,
        )?;
        let color_token = match req
            .color_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(v) => {
                validate_category_text("colorToken", v, MAX_COLOR_TOKEN_CHARS)?
            }
            None => "blue".to_owned(),
        };
        let explicit_id = req
            .id
            .as_deref()
            .map(validate_category_id)
            .transpose()?
            .map(str::to_owned);

        let tx = self.immediate_tx()?;
        let category_id = match explicit_id {
            Some(id) => {
                let exists: Option<i64> = tx
                    .query_row(
                        "SELECT 1 FROM categories WHERE id = ?1",
                        params![id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if exists.is_some() {
                    return Err(CoreError::Conflict(format!(
                        "category `{id}` already exists; refusing to overwrite"
                    )));
                }
                id
            }
            None => format!("cat-{}", Uuid::new_v4().simple()),
        };

        let sort_order = if let Some(v) = req.sort_order {
            v
        } else {
            let max_sort: Option<i32> = tx.query_row(
                "SELECT MAX(sort_order) FROM categories",
                [],
                |r| r.get(0),
            )?;
            max_sort.unwrap_or(100).saturating_add(10)
        };
        let default_merge = req.default_merge.unwrap_or(true);

        tx.execute(
            "INSERT INTO categories (
                id, name, description_prompt, default_urgency, default_merge,
                color_token, is_builtin, sort_order
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7)",
            params![
                category_id,
                name,
                prompt,
                req.default_urgency.as_str(),
                i32::from(default_merge),
                color_token,
                sort_order,
            ],
        )?;

        tx.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
             ) VALUES (?1, ?2, 'category.create', 1, 0, ?3, ?4)",
            params![
                format!("aud-{}", Uuid::new_v4()),
                actor,
                serde_json::json!({
                    "categoryId": category_id,
                    "name": name,
                    "defaultUrgency": req.default_urgency,
                    "defaultMerge": default_merge,
                })
                .to_string(),
                now_secs,
            ],
        )?;

        let summary = load_category_summary_tx(&tx, &category_id)?;
        tx.commit()?;
        Ok(summary)
    }

    /// Update any category directly inside an immediate transaction (used by UI
    /// after user confirmation).
    pub fn update_category_direct(
        &mut self,
        req: &UpdateCategoryRequest,
        actor: &str,
        now_secs: i64,
    ) -> Result<CategorySummaryDto, CoreError> {
        let tx = self.immediate_tx()?;
        let updated = apply_category_update_tx(&tx, req, actor, now_secs)?;
        tx.commit()?;
        Ok(updated)
    }

    /// Delete any category inside an immediate transaction, migrating messages,
    /// rules, correction memories, and digest buffer rows to a valid fallback
    /// category while preserving at least one category in the database.
    pub fn delete_category_direct(
        &mut self,
        req: &DeleteCategoryRequest,
        actor: &str,
        now_secs: i64,
    ) -> Result<DeleteCategoryResponseDto, CoreError> {
        let tx = self.immediate_tx()?;
        let res = apply_category_delete_tx(&tx, req, actor, now_secs)?;
        tx.commit()?;
        Ok(res)
    }
}

pub(crate) fn apply_category_update_tx(
    tx: &Transaction<'_>,
    req: &UpdateCategoryRequest,
    actor: &str,
    now_secs: i64,
) -> Result<CategorySummaryDto, CoreError> {
    let cat_id = validate_category_id(&req.category_id)?;
    if req.name.is_none()
        && req.description_prompt.is_none()
        && req.default_urgency.is_none()
        && req.default_merge.is_none()
        && req.color_token.is_none()
        && req.sort_order.is_none()
    {
        return Err(CoreError::InvalidInput(
            "update_category requires at least one updated field".to_owned(),
        ));
    }
    let next_name = req
        .name
        .as_deref()
        .map(|v| validate_category_text("name", v, MAX_CATEGORY_NAME_CHARS))
        .transpose()?;
    let next_prompt = req
        .description_prompt
        .as_deref()
        .map(|v| {
            validate_category_text(
                "descriptionPrompt",
                v,
                MAX_CATEGORY_PROMPT_CHARS,
            )
        })
        .transpose()?;
    let next_color = req
        .color_token
        .as_deref()
        .map(|v| validate_category_text("colorToken", v, MAX_COLOR_TOKEN_CHARS))
        .transpose()?;

    let prev = load_category_summary_tx_opt(tx, cat_id)?
        .ok_or_else(|| CoreError::NotFound(format!("category `{cat_id}`")))?;

    let final_name = next_name.unwrap_or_else(|| prev.name.clone());
    let final_prompt =
        next_prompt.unwrap_or_else(|| prev.description_prompt.clone());
    let final_urgency = req.default_urgency.unwrap_or(prev.default_urgency);
    let final_merge = req.default_merge.unwrap_or(prev.default_merge);
    let final_color = next_color.unwrap_or_else(|| prev.color_token.clone());
    let final_sort = req.sort_order.unwrap_or(prev.sort_order);

    tx.execute(
        "UPDATE categories
         SET name = ?2,
             description_prompt = ?3,
             default_urgency = ?4,
             default_merge = ?5,
             color_token = ?6,
             sort_order = ?7
         WHERE id = ?1",
        params![
            cat_id,
            final_name,
            final_prompt,
            final_urgency.as_str(),
            i32::from(final_merge),
            final_color,
            final_sort,
        ],
    )?;

    tx.execute(
        "INSERT INTO audit_logs (
            id, actor, action, affected_count, os_auth_verified,
            detail_json, created_at
         ) VALUES (?1, ?2, 'category.update', 1, 0, ?3, ?4)",
        params![
            format!("aud-{}", Uuid::new_v4()),
            actor,
            serde_json::json!({
                "categoryId": cat_id,
                "name": final_name,
                "defaultUrgency": final_urgency,
                "defaultMerge": final_merge,
            })
            .to_string(),
            now_secs,
        ],
    )?;

    load_category_summary_tx(tx, cat_id)
}

pub(crate) fn apply_category_delete_tx(
    tx: &Transaction<'_>,
    req: &DeleteCategoryRequest,
    actor: &str,
    now_secs: i64,
) -> Result<DeleteCategoryResponseDto, CoreError> {
    let cat_id = validate_category_id(&req.category_id)?;
    let exists: Option<i64> = tx
        .query_row(
            "SELECT 1 FROM categories WHERE id = ?1",
            params![cat_id],
            |r| r.get(0),
        )
        .optional()?;
    if exists.is_none() {
        return Err(CoreError::NotFound(format!("category `{cat_id}`")));
    }

    let fallback_id = resolve_fallback_category_tx(
        tx,
        cat_id,
        req.fallback_category_id.as_deref(),
    )?;

    let reassigned = tx.execute(
        "UPDATE messages SET category_id = ?2 WHERE category_id = ?1",
        params![cat_id, fallback_id],
    )?;
    tx.execute(
        "UPDATE rules
         SET target_category_id = ?2, enabled = 0, updated_at = ?3
         WHERE target_category_id = ?1",
        params![cat_id, fallback_id, now_secs],
    )?;
    tx.execute(
        "UPDATE correction_memory
         SET target_category_id = ?2, active = 0
         WHERE target_category_id = ?1",
        params![cat_id, fallback_id],
    )?;
    tx.execute(
        "UPDATE digest_buffer
         SET category_id = ?2
         WHERE category_id = ?1",
        params![cat_id, fallback_id],
    )?;
    tx.execute("DELETE FROM categories WHERE id = ?1", params![cat_id])?;

    let reassigned_u64 = u64::try_from(reassigned).unwrap_or(0);
    tx.execute(
        "INSERT INTO audit_logs (
            id, actor, action, affected_count, os_auth_verified,
            detail_json, created_at
         ) VALUES (?1, ?2, 'category.delete', ?3, 0, ?4, ?5)",
        params![
            format!("aud-{}", Uuid::new_v4()),
            actor,
            i64::try_from(reassigned_u64).unwrap_or(i64::MAX),
            serde_json::json!({
                "categoryId": cat_id,
                "fallbackCategoryId": fallback_id,
                "reassignedMessageCount": reassigned_u64,
            })
            .to_string(),
            now_secs,
        ],
    )?;

    Ok(DeleteCategoryResponseDto {
        deleted: true,
        category_id: cat_id.to_owned(),
        fallback_category_id: fallback_id,
        reassigned_message_count: reassigned_u64,
    })
}

pub(crate) fn resolve_fallback_category_tx(
    tx: &Transaction<'_>,
    deleting_category_id: &str,
    explicit_fallback: Option<&str>,
) -> Result<String, CoreError> {
    let remaining_count: i64 = tx.query_row(
        "SELECT COUNT(*) FROM categories WHERE id != ?1",
        params![deleting_category_id],
        |r| r.get(0),
    )?;
    if remaining_count <= 0 {
        return Err(CoreError::Conflict(
            "cannot delete the last remaining category".to_owned(),
        ));
    }

    if let Some(raw_fallback) =
        explicit_fallback.map(str::trim).filter(|s| !s.is_empty())
    {
        let fallback_id = validate_category_id(raw_fallback)?;
        if fallback_id == deleting_category_id {
            return Err(CoreError::InvalidInput(
                "fallbackCategoryId must differ from deleted categoryId"
                    .to_owned(),
            ));
        }
        let exists: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM categories WHERE id = ?1",
                params![fallback_id],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Err(CoreError::NotFound(format!(
                "fallback category `{fallback_id}`"
            )));
        }
        return Ok(fallback_id.to_owned());
    }

    if let Some(work_id) = tx
        .query_row(
            "SELECT id FROM categories WHERE id = 'work' AND id != ?1",
            params![deleting_category_id],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    {
        return Ok(work_id);
    }

    tx.query_row(
        "SELECT id FROM categories WHERE id != ?1
         ORDER BY sort_order ASC, id ASC LIMIT 1",
        params![deleting_category_id],
        |r| r.get::<_, String>(0),
    )
    .map_err(CoreError::from)
}

pub(crate) fn load_category_summary_tx(
    tx: &Transaction<'_>,
    category_id: &str,
) -> Result<CategorySummaryDto, CoreError> {
    load_category_summary_tx_opt(tx, category_id)?
        .ok_or_else(|| CoreError::NotFound(format!("category `{category_id}`")))
}

fn load_category_summary_tx_opt(
    tx: &Transaction<'_>,
    category_id: &str,
) -> Result<Option<CategorySummaryDto>, CoreError> {
    tx.query_row(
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
         WHERE c.id = ?1
         GROUP BY c.id",
        params![category_id],
        |row| {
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
        },
    )
    .optional()
    .map_err(CoreError::from)
}

pub(crate) fn validate_category_text(
    field: &str,
    raw: &str,
    max_chars: usize,
) -> Result<String, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidInput(format!(
            "`{field}` must not be empty"
        )));
    }
    if trimmed.chars().count() > max_chars {
        return Err(CoreError::InvalidInput(format!(
            "`{field}` exceeds {max_chars} characters"
        )));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(CoreError::InvalidInput(format!(
            "`{field}` must not contain control characters"
        )));
    }
    Ok(trimmed.to_owned())
}

pub(crate) fn validate_category_id(raw: &str) -> Result<&str, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err(CoreError::InvalidInput(
            "category id must be 1..=64 characters".to_owned(),
        ));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err(CoreError::InvalidInput(
            "category id may only contain ASCII alphanumeric, `-`, or `_`"
                .to_owned(),
        ));
    }
    Ok(trimmed)
}
