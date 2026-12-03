//! Multi-window cost and hit-rate aggregation (`get_analysis_stats`) backed by
//! `idx_analysis_distill`.

use rusqlite::params;

use crate::dto_phase3b_4a::AnalysisStatsDto;
use crate::error::CoreError;
use crate::storage::Storage;

/// Default lookback window in days when `windowDays` is omitted.
pub const DEFAULT_STATS_WINDOW_DAYS: u32 = 30;

/// Minimum allowed lookback window in days.
pub const MIN_STATS_WINDOW_DAYS: u32 = 1;

/// Maximum allowed lookback window in days.
pub const MAX_STATS_WINDOW_DAYS: u32 = 365;

/// Deterministic fallback per-message L2 token baseline when no historical L2
/// records with token counts exist in `analysis_records`.
pub const DEFAULT_FALLBACK_L2_TOKENS_PER_MESSAGE: u64 = 1_200;

const SECONDS_PER_DAY: i64 = 86_400;

impl Storage {
    /// Compute window-scoped triage volume, L0 hit rate, latency, and
    /// estimated token savings (`get_analysis_stats`).
    pub fn get_analysis_stats(
        &self,
        window_days: u32,
        now_secs: i64,
    ) -> Result<AnalysisStatsDto, CoreError> {
        if !(MIN_STATS_WINDOW_DAYS..=MAX_STATS_WINDOW_DAYS)
            .contains(&window_days)
        {
            return Err(CoreError::InvalidInput(format!(
                "windowDays must be between {MIN_STATS_WINDOW_DAYS} and {MAX_STATS_WINDOW_DAYS}"
            )));
        }

        let since_epoch = now_secs.saturating_sub(
            i64::from(window_days).saturating_mul(SECONDS_PER_DAY),
        );

        let row = self.conn.query_row(
            "SELECT
                COUNT(*),
                COALESCE(SUM(CASE WHEN source = 'l0_rule' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN source = 'l1_decision' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN source = 'l2_llm' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN source = 'user_mark' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN was_corrected != 0 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN prompt_tokens > 0 THEN prompt_tokens ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN completion_tokens > 0 THEN completion_tokens ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN latency_ms > 0 THEN latency_ms ELSE 0 END), 0),
                COALESCE(SUM(CASE
                    WHEN source = 'l2_llm' AND (prompt_tokens + completion_tokens) > 0
                    THEN (prompt_tokens + completion_tokens)
                    ELSE 0
                END), 0),
                COALESCE(SUM(CASE
                    WHEN source = 'l2_llm' AND (prompt_tokens + completion_tokens) > 0
                    THEN 1
                    ELSE 0
                END), 0)
             FROM analysis_records
             WHERE created_at >= ?1",
            params![since_epoch],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, i64>(6)?,
                    r.get::<_, i64>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, i64>(9)?,
                    r.get::<_, i64>(10)?,
                ))
            },
        )?;

        let total_analyzed = row.0.max(0) as u64;
        let l0_rule_hits = row.1.max(0) as u64;
        let l1_decision_calls = row.2.max(0) as u64;
        let l2_llm_calls = row.3.max(0) as u64;
        let user_marks = row.4.max(0) as u64;
        let corrected_count = row.5.max(0) as u64;
        let total_prompt_tokens = row.6.max(0) as u64;
        let total_completion_tokens = row.7.max(0) as u64;
        let total_latency_ms = row.8.max(0) as u64;
        let window_l2_tokens = row.9.max(0) as u64;
        let window_l2_with_tokens = row.10.max(0) as u64;

        let l0_hit_rate = if total_analyzed > 0 {
            ((l0_rule_hits as f64) / (total_analyzed as f64)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let avg_latency_ms = if total_analyzed > 0 {
            (total_latency_ms as f64) / (total_analyzed as f64)
        } else {
            0.0
        };

        let estimated_tokens_saved = if l0_rule_hits == 0 {
            0
        } else if window_l2_with_tokens > 0 {
            scale_tokens_saved(
                l0_rule_hits,
                window_l2_tokens,
                window_l2_with_tokens,
            )
        } else {
            // Fall back to all-time historical L2 token average before using the
            // deterministic baseline constant so short windows with only L0 hits
            // still reflect actual historical L2 usage.
            let (hist_tokens, hist_count): (i64, i64) = self.conn.query_row(
                "SELECT
                    COALESCE(SUM(prompt_tokens + completion_tokens), 0),
                    COUNT(*)
                 FROM analysis_records
                 WHERE source = 'l2_llm'
                   AND (prompt_tokens + completion_tokens) > 0",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let hist_tokens_u64 = hist_tokens.max(0) as u64;
            let hist_count_u64 = hist_count.max(0) as u64;
            if hist_count_u64 > 0 {
                scale_tokens_saved(
                    l0_rule_hits,
                    hist_tokens_u64,
                    hist_count_u64,
                )
            } else {
                l0_rule_hits
                    .saturating_mul(DEFAULT_FALLBACK_L2_TOKENS_PER_MESSAGE)
            }
        };

        Ok(AnalysisStatsDto {
            window_days,
            total_analyzed,
            l0_rule_hits,
            l1_decision_calls,
            l2_llm_calls,
            user_marks,
            corrected_count,
            l0_hit_rate,
            estimated_tokens_saved,
            total_prompt_tokens,
            total_completion_tokens,
            avg_latency_ms,
        })
    }

    /// Return `SQLite` `EXPLAIN QUERY PLAN` output for `get_analysis_stats`
    /// so tests verify index usage (`idx_analysis_distill`).
    pub fn explain_analysis_stats_plan(
        &self,
        since_epoch: i64,
    ) -> Result<Vec<String>, CoreError> {
        let mut stmt = self.conn.prepare(
            "EXPLAIN QUERY PLAN
             SELECT COUNT(*), SUM(CASE WHEN source = 'l0_rule' THEN 1 ELSE 0 END)
             FROM analysis_records
             WHERE created_at >= ?1",
        )?;
        let rows =
            stmt.query_map(params![since_epoch], |r| r.get::<_, String>(3))?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Return `SQLite` `EXPLAIN QUERY PLAN` output for distillation sender/domain
    /// grouping queries so tests verify `idx_analysis_distill` is hit.
    pub fn explain_distill_aggregation_plan(
        &self,
        since_epoch: i64,
    ) -> Result<Vec<String>, CoreError> {
        let mut stmt = self.conn.prepare(
            "EXPLAIN QUERY PLAN
             SELECT from_domain, from_email, source, COUNT(*)
             FROM analysis_records
             WHERE created_at >= ?1
             GROUP BY from_domain, from_email, source",
        )?;
        let rows =
            stmt.query_map(params![since_epoch], |r| r.get::<_, String>(3))?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }
}

/// Overflow-safe computation of `(l0_rule_hits * total_l2_tokens) / l2_count`.
const fn scale_tokens_saved(
    l0_rule_hits: u64,
    total_l2_tokens: u64,
    l2_count: u64,
) -> u64 {
    if l2_count == 0 {
        return 0;
    }
    let numerator =
        (l0_rule_hits as u128).saturating_mul(total_l2_tokens as u128);
    let scaled = numerator / (l2_count as u128);
    if scaled > u64::MAX as u128 {
        u64::MAX
    } else {
        scaled as u64
    }
}
