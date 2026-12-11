//! Atomic transactional rollback for distillation runs (`rollback_distillation_run`).

use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use super::DistillationRollbackSnapshot;
use super::dto::RollbackDistillationRunResponseDto;
use crate::domain::ApprovalStatus;
use crate::error::CoreError;
use crate::service::format_unix_rfc3339;
use crate::storage::Storage;

impl Storage {
    /// Atomically roll back a completed distillation run using its stored
    /// `rollback_json` snapshot (`rules`, `correction_memory`,
    /// `user_profile_prompts`, and pending proposals), guarding against
    /// duplicate rollbacks via `WHERE rolled_back_at IS NULL`.
    pub fn rollback_distillation_run(
        &mut self,
        run_id: &str,
        now_secs: i64,
    ) -> Result<RollbackDistillationRunResponseDto, CoreError> {
        let trimmed = run_id.trim();
        if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
            return Err(CoreError::InvalidInput(
                "runId must be non-empty without control characters".to_owned(),
            ));
        }

        let tx = self.conn.transaction()?;
        let row: Option<(Option<String>, Option<String>)> = tx
            .query_row(
                "SELECT rollback_json, rolled_back_at
                 FROM distillation_runs
                 WHERE id = ?1",
                params![trimmed],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;

        let (rollback_json_opt, rolled_back_at) = row.ok_or_else(|| {
            CoreError::NotFound(format!("distillation run `{trimmed}`"))
        })?;

        if rolled_back_at.is_some() {
            return Err(CoreError::InvalidInput(format!(
                "distillation run `{trimmed}` has already been rolled back"
            )));
        }
        let rollback_raw = rollback_json_opt
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
            CoreError::InvalidInput(format!(
                "distillation run `{trimmed}` has no rollback snapshot"
            ))
        })?;
        let snapshot: DistillationRollbackSnapshot =
            serde_json::from_str(&rollback_raw)?;

        let mut restored_rules_count = 0_u32;

        // 1. Delete rules created by this run.
        for created_id in &snapshot.created_rule_ids {
            let deleted = tx.execute(
                "DELETE FROM rules WHERE id = ?1",
                params![created_id],
            )?;
            restored_rules_count =
                restored_rules_count.saturating_add(deleted as u32);
        }

        // 2. Restore rules modified or disabled by this run.
        for prev in &snapshot.modified_rules {
            let updated = tx.execute(
                "UPDATE rules
                 SET enabled = ?2,
                     priority = ?3,
                     target_category_id = ?4,
                     urgency_override = ?5,
                     pinned = ?6,
                     updated_at = ?7
                 WHERE id = ?1",
                params![
                    prev.id,
                    i32::from(prev.enabled),
                    prev.priority,
                    prev.target_category_id,
                    prev.urgency_override,
                    i32::from(prev.pinned),
                    prev.updated_at,
                ],
            )?;
            restored_rules_count =
                restored_rules_count.saturating_add(updated as u32);
        }

        // 3. Re-activate compacted correction_memory rows and weights.
        for mem_id in &snapshot.compacted_memory_ids {
            tx.execute(
                "UPDATE correction_memory
                 SET active = 1, compacted_into_id = NULL
                 WHERE id = ?1",
                params![mem_id],
            )?;
        }
        for (mem_id, old_weight) in &snapshot.modified_memory_weights {
            tx.execute(
                "UPDATE correction_memory SET weight = ?2 WHERE id = ?1",
                params![mem_id, old_weight],
            )?;
        }

        // 4. Restore previous active `user_profile_prompts` version only when
        //    this run's version is currently active (never disturb newer
        //    versions or leave multiple rows active), and sync
        //    `ai_config.global_preference_prompt` only when deactivated > 0.
        let mut restored_profile_version = None;
        if let Some(created_ver) = snapshot.created_profile_version {
            let deactivated = tx.execute(
                "UPDATE user_profile_prompts
                 SET is_active = 0
                 WHERE version = ?1 AND is_active = 1",
                params![i64::from(created_ver)],
            )?;
            if deactivated > 0 {
                let mut restored_prompt = String::new();
                if let Some(prev_ver) = snapshot.previous_active_profile_version
                {
                    let reactivated = tx.execute(
                        "UPDATE user_profile_prompts
                         SET is_active = 1
                         WHERE version = ?1",
                        params![i64::from(prev_ver)],
                    )?;
                    if reactivated > 0 {
                        restored_profile_version = Some(prev_ver);
                        restored_prompt = tx
                            .query_row(
                                "SELECT prompt_text
                                 FROM user_profile_prompts
                                 WHERE version = ?1",
                                params![i64::from(prev_ver)],
                                |r| r.get::<_, String>(0),
                            )
                            .optional()?
                            .unwrap_or_default();
                    }
                }
                tx.execute(
                    "UPDATE ai_config
                     SET global_preference_prompt = ?1, updated_at = ?2
                     WHERE id = 1",
                    params![restored_prompt, now_secs],
                )?;
            }
        }

        // 5. Mark pending proposals/approvals from this run as reverted/expired.
        let rolled_back_ts = format_unix_rfc3339(now_secs);
        for app_id in &snapshot.queued_approval_ids {
            tx.execute(
                "UPDATE approval_queue
                 SET status = ?2,
                     resolved_at = ?3,
                     reviewer_note = 'reverted by distillation rollback'
                 WHERE id = ?1 AND status = ?4",
                params![
                    app_id,
                    ApprovalStatus::Expired.as_str(),
                    rolled_back_ts,
                    ApprovalStatus::PendingBatchReview.as_str(),
                ],
            )?;
        }
        tx.execute(
            "UPDATE distillation_proposals
             SET status = 'reverted', resolved_at = ?2
             WHERE run_id = ?1 AND status IN ('pending', 'auto_applied', 'applied')",
            params![trimmed, now_secs],
        )?;

        // 6. Guarded mark of `rolled_back_at` + audit trail.
        let marked = tx.execute(
            "UPDATE distillation_runs
             SET rolled_back_at = ?2
             WHERE id = ?1 AND rolled_back_at IS NULL",
            params![trimmed, rolled_back_ts],
        )?;
        if marked == 0 {
            return Err(CoreError::InvalidInput(format!(
                "distillation run `{trimmed}` has already been rolled back"
            )));
        }

        let audit_id = Uuid::new_v4().to_string();
        tx.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
             ) VALUES (?1, 'gui_user', 'distill.rollback', ?2, 0, ?3, ?4)",
            params![
                audit_id,
                i64::from(restored_rules_count),
                serde_json::json!({
                    "runId": trimmed,
                    "restoredRulesCount": restored_rules_count,
                    "restoredProfileVersion": restored_profile_version,
                })
                .to_string(),
                now_secs,
            ],
        )?;

        tx.commit()?;
        Ok(RollbackDistillationRunResponseDto {
            rolled_back: true,
            restored_rules_count,
            restored_profile_version,
        })
    }

    /// Count rows in `user_profile_prompts` currently marked `is_active = 1`.
    pub fn count_active_user_profiles(&self) -> Result<u32, CoreError> {
        let count_i64: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM user_profile_prompts WHERE is_active = 1",
            [],
            |r| r.get(0),
        )?;
        Ok(u32::try_from(count_i64.max(0)).unwrap_or(u32::MAX))
    }
}
