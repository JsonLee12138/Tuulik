//! L0 rules, triage telemetry, correction memory, and distillation records.

use rusqlite::{OptionalExtension, params};

use super::Storage;
use crate::domain::Urgency;
use crate::dto::{
    NewAnalysisRecord, NewCorrectionMemory, NewDistillationRun, NewRule,
    NewUserProfilePrompt,
};
use crate::error::CoreError;
use crate::triage::compute_subject_fingerprint;

/// 30-day AI routing telemetry aggregated from `analysis_records`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AiWindowStats {
    pub l0_hit_rate_30d: f64,
    pub ai_calls_30d: u64,
    pub prompt_tokens_30d: u64,
    pub completion_tokens_30d: u64,
    pub total_tokens_30d: u64,
}

impl Storage {
    /// Insert an L0 deterministic rule into `rules`.
    pub fn insert_rule(&self, rule: &NewRule) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO rules (
                id, match_type, match_value, account_scope, target_category_id,
                urgency_override, source, pinned, priority, created_at,
                updated_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10
            )",
            params![
                rule.id,
                rule.match_type.as_str(),
                rule.match_value,
                rule.account_scope,
                rule.target_category_id,
                rule.urgency_override.map(Urgency::as_str),
                rule.source.as_str(),
                i32::from(rule.pinned),
                rule.priority,
                rule.created_at,
            ],
        )?;
        Ok(())
    }

    /// Insert a triage analysis record into `analysis_records`.
    pub fn insert_analysis_record(
        &self,
        record: &NewAnalysisRecord,
    ) -> Result<(), CoreError> {
        let msg_meta: Option<(Option<String>, String)> = self
            .conn
            .query_row(
                "SELECT list_id, subject FROM messages WHERE id = ?1",
                params![record.message_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let list_id = msg_meta.as_ref().and_then(|(lid, _)| lid.clone());
        let subject_fp = if record.subject_fingerprint.trim().is_empty() {
            msg_meta
                .as_ref()
                .map(|(_, subj)| compute_subject_fingerprint(subj))
                .unwrap_or_default()
        } else {
            record.subject_fingerprint.clone()
        };

        self.conn.execute(
            "INSERT INTO analysis_records (
                id, message_id, account_id, from_email, from_domain, list_id,
                subject_fingerprint, source, predicted_category,
                predicted_urgency, confidence, latency_ms, prompt_tokens,
                completion_tokens, created_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                ?15
            )",
            params![
                record.id,
                record.message_id,
                record.account_id,
                record.from_email,
                record.from_domain,
                list_id,
                subject_fp,
                record.source.as_str(),
                record.predicted_category,
                record.predicted_urgency.as_str(),
                record.confidence,
                i64::from(record.latency_ms),
                i64::from(record.prompt_tokens),
                i64::from(record.completion_tokens),
                record.created_at,
            ],
        )?;
        Ok(())
    }

    /// Compute 30-day L0 hit rate, AI call count, and token consumption since
    /// `since_epoch_secs`.
    pub fn compute_ai_stats_since(
        &self,
        since_epoch_secs: i64,
    ) -> Result<AiWindowStats, CoreError> {
        let (total, l0_hits, ai_calls, prompt_tokens, completion_tokens): (
            i64,
            i64,
            i64,
            i64,
            i64,
        ) = self.conn.query_row(
            "SELECT
                COUNT(*) AS total,
                COALESCE(SUM(CASE WHEN source = 'l0_rule' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE
                    WHEN source IN ('l1_decision', 'l2_llm') THEN 1 ELSE 0
                END), 0),
                COALESCE(SUM(CASE
                    WHEN source IN ('l1_decision', 'l2_llm')
                    THEN MAX(prompt_tokens, 0)
                    ELSE 0
                END), 0),
                COALESCE(SUM(CASE
                    WHEN source IN ('l1_decision', 'l2_llm')
                    THEN MAX(completion_tokens, 0)
                    ELSE 0
                END), 0)
             FROM analysis_records
             WHERE created_at >= ?1",
            params![since_epoch_secs],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )?;

        let l0_hit_rate_30d = if total > 0 {
            (l0_hits as f64) / (total as f64)
        } else {
            0.0
        };
        let prompt_u64 = prompt_tokens.max(0) as u64;
        let completion_u64 = completion_tokens.max(0) as u64;
        Ok(AiWindowStats {
            l0_hit_rate_30d,
            ai_calls_30d: ai_calls.max(0) as u64,
            prompt_tokens_30d: prompt_u64,
            completion_tokens_30d: completion_u64,
            total_tokens_30d: prompt_u64.saturating_add(completion_u64),
        })
    }

    /// Insert a semantic correction into `correction_memory`.
    pub fn insert_correction_memory(
        &self,
        memory: &NewCorrectionMemory,
    ) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO correction_memory (
                id, from_email, from_domain, subject_fingerprint, user_reason,
                target_category_id, target_urgency, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                memory.id,
                memory.from_email,
                memory.from_domain,
                memory.subject_fingerprint,
                memory.user_reason,
                memory.target_category_id,
                memory.target_urgency.map(Urgency::as_str),
                memory.created_at,
            ],
        )?;
        Ok(())
    }

    /// Insert a versioned monthly preference prompt into
    /// `user_profile_prompts`.
    pub fn insert_user_profile_prompt(
        &self,
        prompt: &NewUserProfilePrompt,
    ) -> Result<i64, CoreError> {
        self.conn.execute(
            "INSERT INTO user_profile_prompts (
                prompt_text, distill_run_id, is_active, created_at
            ) VALUES (?1, ?2, ?3, ?4)",
            params![
                prompt.prompt_text,
                prompt.distill_run_id,
                i32::from(prompt.is_active),
                prompt.created_at,
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Insert a distillation execution record into `distillation_runs`.
    pub fn insert_distillation_run(
        &self,
        run: &NewDistillationRun,
    ) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO distillation_runs (
                id, tier, window_start, window_end, status, stats_json,
                started_at, finished_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                run.id,
                run.tier.as_str(),
                run.window_start,
                run.window_end,
                run.status.as_str(),
                run.stats_json,
                run.started_at,
                run.finished_at,
            ],
        )?;
        Ok(())
    }
}
