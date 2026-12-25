//! Approval queue and audit log persistence operations (ADR-002).

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use uuid::Uuid;

use super::{Storage, parse_db_enum};
use crate::approval::{
    ApprovalPolicyDto, ApprovalReviewTrigger, ApprovalSchedulerWake,
    BatchedApprovalPolicy, DEFAULT_PROPOSAL_TTL_SECS,
    DEFAULT_THRESHOLD_COOLDOWN_SECS, SaveApprovalPolicyRequest, parse_hhmm,
    validate_save_approval_policy,
};
use crate::domain::{
    ApprovalKind, ApprovalSource, ApprovalStatus, RuleMatchType,
};
use crate::dto::{
    ApprovalProposalSummaryDto, NewApprovalProposal, NewAuditLog,
};
use crate::error::CoreError;
use crate::service::format_unix_rfc3339;

/// Detailed approval queue row fetched from `SQLite`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovalRecord {
    pub summary: ApprovalProposalSummaryDto,
    pub payload_json: String,
    pub status: ApprovalStatus,
    pub urgent_interactive: bool,
}

impl Storage {
    /// Enqueue a high-risk proposal into `approval_queue` with status
    /// `pending_batch_review`.
    pub fn enqueue_approval(
        &self,
        proposal: &NewApprovalProposal,
    ) -> Result<ApprovalProposalSummaryDto, CoreError> {
        self.conn.execute(
            "INSERT INTO approval_queue (
                id, kind, title, affected_count, source, payload_json, status,
                urgent_interactive, created_at, scheduled_window
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                proposal.id,
                proposal.kind.as_str(),
                proposal.title,
                i64::from(proposal.affected_count),
                proposal.source.as_str(),
                proposal.payload_json,
                ApprovalStatus::PendingBatchReview.as_str(),
                i32::from(proposal.urgent_interactive),
                proposal.created_at,
                proposal.scheduled_window,
            ],
        )?;

        Ok(ApprovalProposalSummaryDto {
            id: proposal.id.clone(),
            kind: proposal.kind,
            title: proposal.title.clone(),
            affected_count: proposal.affected_count,
            source: proposal.source,
            created_at: proposal.created_at.clone(),
            scheduled_window: proposal.scheduled_window.clone(),
            payload_preview: self.build_approval_payload_preview(
                Some(&proposal.id),
                proposal.kind,
                &proposal.payload_json,
            ),
        })
    }

    /// List all proposals awaiting batched review.
    pub fn list_pending_approvals(
        &self,
    ) -> Result<Vec<ApprovalProposalSummaryDto>, CoreError> {
        let raw_rows: Vec<(ApprovalProposalSummaryDto, String)> = {
            let mut stmt = self.conn.prepare(
                "SELECT id, kind, title, affected_count, source, created_at,
                        scheduled_window, payload_json
                 FROM approval_queue
                 WHERE status = ?1
                 ORDER BY created_at ASC, id ASC",
            )?;
            let rows = stmt.query_map(
                params![ApprovalStatus::PendingBatchReview.as_str()],
                |row| {
                    let kind_raw: String = row.get(1)?;
                    let kind =
                        parse_db_enum(1, &kind_raw, ApprovalKind::from_db)?;
                    let affected_i64: i64 = row.get(3)?;
                    let source_raw: String = row.get(4)?;
                    let payload_json: String = row.get(7)?;
                    Ok((
                        ApprovalProposalSummaryDto {
                            id: row.get(0)?,
                            kind,
                            title: row.get(2)?,
                            affected_count: affected_i64.max(0) as u32,
                            source: parse_db_enum(
                                4,
                                &source_raw,
                                ApprovalSource::from_db,
                            )?,
                            created_at: row.get(5)?,
                            scheduled_window: row.get(6)?,
                            payload_preview: None,
                        },
                        payload_json,
                    ))
                },
            )?;
            rows.collect::<Result<Vec<_>, _>>()?
        };

        let summaries = raw_rows
            .into_iter()
            .map(|(mut summary, payload_json)| {
                summary.payload_preview = self.build_approval_payload_preview(
                    Some(&summary.id),
                    summary.kind,
                    &payload_json,
                );
                summary
            })
            .collect();
        Ok(summaries)
    }

    /// Count proposals currently in `pending_batch_review`.
    pub fn count_pending_approvals(&self) -> Result<u32, CoreError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM approval_queue WHERE status = ?1",
            params![ApprovalStatus::PendingBatchReview.as_str()],
            |row| row.get(0),
        )?;
        Ok(count.max(0) as u32)
    }

    /// Fetch a single approval queue entry by ID.
    pub fn get_approval(
        &self,
        proposal_id: &str,
    ) -> Result<Option<ApprovalRecord>, CoreError> {
        let mut record = self
            .conn
            .query_row(
                "SELECT id, kind, title, affected_count, source, payload_json,
                        status, urgent_interactive, created_at, scheduled_window
                 FROM approval_queue
                 WHERE id = ?1",
                params![proposal_id],
                |row| {
                    let kind_raw: String = row.get(1)?;
                    let affected_i64: i64 = row.get(3)?;
                    let source_raw: String = row.get(4)?;
                    let status_raw: String = row.get(6)?;
                    let urgent_int: i64 = row.get(7)?;
                    let kind =
                        parse_db_enum(1, &kind_raw, ApprovalKind::from_db)?;
                    let payload_json: String = row.get(5)?;
                    Ok(ApprovalRecord {
                        summary: ApprovalProposalSummaryDto {
                            id: row.get(0)?,
                            kind,
                            title: row.get(2)?,
                            affected_count: affected_i64.max(0) as u32,
                            source: parse_db_enum(
                                4,
                                &source_raw,
                                ApprovalSource::from_db,
                            )?,
                            created_at: row.get(8)?,
                            scheduled_window: row.get(9)?,
                            payload_preview: None,
                        },
                        payload_json,
                        status: parse_db_enum(
                            6,
                            &status_raw,
                            ApprovalStatus::from_db,
                        )?,
                        urgent_interactive: urgent_int != 0,
                    })
                },
            )
            .optional()?;
        if let Some(ref mut rec) = record {
            rec.summary.payload_preview = self.build_approval_payload_preview(
                Some(&rec.summary.id),
                rec.summary.kind,
                &rec.payload_json,
            );
        }
        Ok(record)
    }

    /// Atomically transition a `pending_batch_review` approval proposal and
    /// append its corresponding audit log inside a single `SQLite` transaction.
    ///
    /// Rejects duplicate or concurrent resolutions via a guarded `WHERE status
    /// = 'pending_batch_review'` clause so TOCTOU double-approval is
    /// impossible.
    pub fn resolve_approval_atomic(
        &mut self,
        proposal_id: &str,
        status: ApprovalStatus,
        resolved_at: &str,
        reviewer_note: Option<&str>,
        audit: &NewAuditLog,
    ) -> Result<(), CoreError> {
        let tx = self.conn.transaction()?;
        let affected = tx.execute(
            "UPDATE approval_queue
             SET status = ?2, resolved_at = ?3, reviewer_note = ?4
             WHERE id = ?1 AND status = ?5",
            params![
                proposal_id,
                status.as_str(),
                resolved_at,
                reviewer_note,
                ApprovalStatus::PendingBatchReview.as_str(),
            ],
        )?;
        if affected == 0 {
            let exists: Option<i64> = tx
                .query_row(
                    "SELECT 1 FROM approval_queue WHERE id = ?1",
                    params![proposal_id],
                    |row| row.get(0),
                )
                .optional()?;
            return if exists.is_some() {
                Err(CoreError::InvalidInput(format!(
                    "approval proposal `{proposal_id}` is already resolved"
                )))
            } else {
                Err(CoreError::NotFound(format!(
                    "approval proposal `{proposal_id}`"
                )))
            };
        }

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
        tx.commit()?;
        Ok(())
    }

    /// Append an audit log record.
    pub fn insert_audit_log(&self, log: &NewAuditLog) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                log.id,
                log.actor,
                log.action,
                i64::from(log.affected_count),
                i32::from(log.os_auth_verified),
                log.detail_json,
                log.created_at,
            ],
        )?;
        Ok(())
    }

    /// Count rows in `audit_logs`.
    pub fn count_audit_logs(&self) -> Result<u64, CoreError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM audit_logs",
            [],
            |row| row.get(0),
        )?;
        Ok(count.max(0) as u64)
    }

    #[cfg(test)]
    pub(crate) fn list_audit_log_details(
        &self,
    ) -> Result<Vec<(String, u32, String)>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT action, affected_count, detail_json
             FROM audit_logs
             ORDER BY rowid ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let affected: i64 = row.get(1)?;
            Ok((row.get(0)?, affected.max(0) as u32, row.get(2)?))
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Load the singleton `approval_policy` row from `SQLite`.
    pub fn get_approval_policy(&self) -> Result<ApprovalPolicyDto, CoreError> {
        get_approval_policy_on_conn(&self.conn)
    }

    /// Persist [`BatchedApprovalPolicy`] fields into the singleton
    /// `approval_policy` row while preserving runtime cooldown/window markers.
    pub fn save_batched_approval_policy(
        &self,
        policy: &BatchedApprovalPolicy,
        updated_at: i64,
    ) -> Result<ApprovalPolicyDto, CoreError> {
        let current = self.get_approval_policy()?;
        let req = SaveApprovalPolicyRequest {
            review_windows: policy.review_windows.clone(),
            batch_threshold: policy.batch_threshold,
            allow_urgent_interactive: policy.allow_urgent_interactive,
            urgent_cooldown_secs: policy.urgent_cooldown_secs,
            threshold_cooldown_secs: current.threshold_cooldown_secs,
            proposal_ttl_secs: current.proposal_ttl_secs,
        };
        self.save_approval_policy(&req, updated_at)
    }

    /// Validate and persist user-configurable [`SaveApprovalPolicyRequest`]
    /// fields into the singleton `approval_policy` row while preserving runtime
    /// deduplication/cooldown markers.
    pub fn save_approval_policy(
        &self,
        req: &SaveApprovalPolicyRequest,
        updated_at: i64,
    ) -> Result<ApprovalPolicyDto, CoreError> {
        let validated = validate_save_approval_policy(req)?;
        let windows_json = serde_json::to_string(&validated.review_windows)?;
        self.conn.execute(
            "INSERT INTO approval_policy (
                id, review_windows_json, batch_threshold,
                allow_urgent_interactive, urgent_cooldown_secs,
                threshold_cooldown_secs, proposal_ttl_secs, updated_at
            ) VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(id) DO UPDATE SET
                review_windows_json = excluded.review_windows_json,
                batch_threshold = excluded.batch_threshold,
                allow_urgent_interactive = excluded.allow_urgent_interactive,
                urgent_cooldown_secs = excluded.urgent_cooldown_secs,
                threshold_cooldown_secs = excluded.threshold_cooldown_secs,
                proposal_ttl_secs = excluded.proposal_ttl_secs,
                updated_at = excluded.updated_at",
            params![
                windows_json,
                i64::from(validated.batch_threshold),
                i32::from(validated.allow_urgent_interactive),
                i64::try_from(validated.urgent_cooldown_secs)
                    .unwrap_or(i64::MAX),
                i64::try_from(validated.threshold_cooldown_secs)
                    .unwrap_or(i64::MAX),
                i64::try_from(validated.proposal_ttl_secs).unwrap_or(i64::MAX),
                updated_at,
            ],
        )?;
        self.get_approval_policy()
    }

    /// List IDs of all proposals currently in `pending_batch_review` ordered
    /// deterministically by creation time and ID.
    pub fn list_pending_approval_ids(&self) -> Result<Vec<String>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id
             FROM approval_queue
             WHERE status = ?1
             ORDER BY created_at ASC, id ASC",
        )?;
        let rows = stmt.query_map(
            params![ApprovalStatus::PendingBatchReview.as_str()],
            |row| row.get(0),
        )?;
        rows.collect::<Result<Vec<String>, _>>()
            .map_err(CoreError::from)
    }

    /// Atomically transition stale `pending_batch_review` proposals whose
    /// `expires_at <= now_secs` to `expired` and write
    /// `audit_logs (actor = 'daemon_scheduler', action = 'approval.expired')`.
    pub fn expire_stale_approvals(
        &mut self,
        now_secs: i64,
    ) -> Result<Vec<String>, CoreError> {
        let tx = self.immediate_tx()?;
        let expired_ids = expire_stale_approvals_tx(&tx, now_secs)?;
        tx.commit()?;
        Ok(expired_ids)
    }

    /// Atomically expire stale proposals and evaluate whether `approval_scheduler`
    /// should wake the desktop Review Center for either a local `HH:MM`
    /// scheduled review window or the queue `batch_threshold` with cooldown.
    ///
    /// Persists `last_triggered_window_key` or `last_threshold_prompt_epoch`
    /// inside the same transaction BEFORE returning the wake decision so
    /// duplicate ticks in the same minute or daemon restarts never re-fire.
    pub fn evaluate_approval_scheduler_tick(
        &mut self,
        local_date: &str,
        local_hhmm: &str,
        now_secs: i64,
    ) -> Result<Option<ApprovalSchedulerWake>, CoreError> {
        let tx = self.immediate_tx()?;
        let expired_ids = expire_stale_approvals_tx(&tx, now_secs)?;
        let expired_count =
            u32::try_from(expired_ids.len()).unwrap_or(u32::MAX);

        let pending_ids = {
            let mut stmt = tx.prepare(
                "SELECT id
                 FROM approval_queue
                 WHERE status = ?1
                 ORDER BY created_at ASC, id ASC",
            )?;
            let rows = stmt.query_map(
                params![ApprovalStatus::PendingBatchReview.as_str()],
                |row| row.get(0),
            )?;
            rows.collect::<Result<Vec<String>, _>>()?
        };

        if pending_ids.is_empty() {
            tx.commit()?;
            return Ok(None);
        }

        let policy = get_approval_policy_on_conn(&tx)?;
        let pending_count =
            u32::try_from(pending_ids.len()).unwrap_or(u32::MAX);
        let window_key = format!("{local_date} {local_hhmm}");

        let now_hm = parse_hhmm(local_hhmm);
        let matches_window =
            policy.review_windows.iter().any(|window| {
                match (now_hm, parse_hhmm(window)) {
                    (Some(a), Some(b)) => a == b,
                    _ => window == local_hhmm,
                }
            });

        if matches_window
            && policy.last_triggered_window_key.as_deref()
                != Some(window_key.as_str())
        {
            tx.execute(
                "INSERT INTO approval_policy (
                    id, last_triggered_window_key, updated_at
                 ) VALUES (1, ?1, ?2)
                 ON CONFLICT(id) DO UPDATE SET
                    last_triggered_window_key = excluded.last_triggered_window_key,
                    updated_at = excluded.updated_at",
                params![window_key, now_secs],
            )?;
            tx.commit()?;
            return Ok(Some(ApprovalSchedulerWake {
                trigger: ApprovalReviewTrigger::ScheduledWindow,
                proposal_ids: pending_ids,
                pending_count,
                urgent: false,
                expired_count,
            }));
        }

        if policy.batch_threshold > 0 && pending_count >= policy.batch_threshold
        {
            let now_u64 = u64::try_from(now_secs.max(0)).unwrap_or(0);
            let cooldown_elapsed =
                policy.last_threshold_prompt_epoch.is_none_or(|last| {
                    now_u64.saturating_sub(last)
                        >= policy.threshold_cooldown_secs
                });
            if cooldown_elapsed {
                tx.execute(
                    "INSERT INTO approval_policy (
                        id, last_threshold_prompt_epoch, updated_at
                     ) VALUES (1, ?1, ?2)
                     ON CONFLICT(id) DO UPDATE SET
                        last_threshold_prompt_epoch = excluded.last_threshold_prompt_epoch,
                        updated_at = excluded.updated_at",
                    params![now_secs.max(0), now_secs],
                )?;
                tx.commit()?;
                return Ok(Some(ApprovalSchedulerWake {
                    trigger: ApprovalReviewTrigger::ThresholdReached,
                    proposal_ids: pending_ids,
                    pending_count,
                    urgent: false,
                    expired_count,
                }));
            }
        }

        tx.commit()?;
        Ok(None)
    }
}

pub(crate) fn get_approval_policy_on_conn(
    conn: &Connection,
) -> Result<ApprovalPolicyDto, CoreError> {
    let row = conn
        .query_row(
            "SELECT
                review_windows_json, batch_threshold,
                allow_urgent_interactive, urgent_cooldown_secs,
                threshold_cooldown_secs, proposal_ttl_secs,
                last_urgent_prompt_epoch, last_triggered_window_key,
                last_threshold_prompt_epoch, updated_at
             FROM approval_policy
             WHERE id = 1",
            [],
            |r| {
                let windows_json: String = r.get(0)?;
                let batch_threshold: i64 = r.get(1)?;
                let allow_urgent: i64 = r.get(2)?;
                let urgent_cd: i64 = r.get(3)?;
                let threshold_cd: i64 = r.get(4)?;
                let ttl: i64 = r.get(5)?;
                let last_urgent: Option<i64> = r.get(6)?;
                let last_window: Option<String> = r.get(7)?;
                let last_threshold: Option<i64> = r.get(8)?;
                let updated_at: i64 = r.get(9)?;
                let review_windows: Vec<String> =
                    serde_json::from_str(&windows_json).unwrap_or_else(|_| {
                        BatchedApprovalPolicy::default().review_windows
                    });
                Ok(ApprovalPolicyDto {
                    review_windows,
                    batch_threshold: batch_threshold.max(0) as u32,
                    allow_urgent_interactive: allow_urgent != 0,
                    urgent_cooldown_secs: urgent_cd.max(0) as u64,
                    threshold_cooldown_secs: if threshold_cd >= 0 {
                        threshold_cd as u64
                    } else {
                        DEFAULT_THRESHOLD_COOLDOWN_SECS
                    },
                    proposal_ttl_secs: if ttl > 0 {
                        ttl as u64
                    } else {
                        DEFAULT_PROPOSAL_TTL_SECS
                    },
                    last_urgent_prompt_epoch: last_urgent
                        .filter(|&v| v >= 0)
                        .map(|v| v as u64),
                    last_triggered_window_key: last_window,
                    last_threshold_prompt_epoch: last_threshold
                        .filter(|&v| v >= 0)
                        .map(|v| v as u64),
                    updated_at,
                })
            },
        )
        .optional()?;
    Ok(row.unwrap_or_default())
}

pub(crate) fn expire_stale_approvals_tx(
    tx: &Transaction<'_>,
    now_secs: i64,
) -> Result<Vec<String>, CoreError> {
    let stale: Vec<(String, String, i64, i64)> = {
        let mut stmt = tx.prepare(
            "SELECT id, kind, affected_count, expires_at
             FROM approval_queue
             WHERE status = ?1
               AND expires_at IS NOT NULL
               AND expires_at <= ?2
             ORDER BY created_at ASC, id ASC",
        )?;
        let rows = stmt.query_map(
            params![ApprovalStatus::PendingBatchReview.as_str(), now_secs],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        rows.collect::<Result<Vec<_>, _>>()?
    };

    if stale.is_empty() {
        return Ok(Vec::new());
    }

    let resolved_at = format_unix_rfc3339(now_secs);
    let mut expired_ids = Vec::with_capacity(stale.len());
    for (id, kind, affected_count, expires_at) in stale {
        let updated = tx.execute(
            "UPDATE approval_queue
             SET status = ?2, resolved_at = ?3
             WHERE id = ?1 AND status = ?4",
            params![
                id,
                ApprovalStatus::Expired.as_str(),
                resolved_at,
                ApprovalStatus::PendingBatchReview.as_str(),
            ],
        )?;
        if updated == 0 {
            continue;
        }
        tx.execute(
            "UPDATE distillation_proposals
             SET status = 'expired', resolved_at = ?2
             WHERE approval_id = ?1 AND status = 'pending'",
            params![id, now_secs],
        )?;
        tx.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
             ) VALUES (?1, 'daemon_scheduler', 'approval.expired', ?2, 0, ?3, ?4)",
            params![
                Uuid::new_v4().to_string(),
                affected_count.max(0),
                serde_json::json!({
                    "proposalId": id,
                    "kind": kind,
                    "expiresAt": expires_at,
                    "expiredAt": now_secs,
                })
                .to_string(),
                now_secs,
            ],
        )?;
        expired_ids.push(id);
    }

    Ok(expired_ids)
}

fn truncate_chars(raw: &str, max_chars: usize) -> String {
    let trimmed = raw.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_owned();
    }
    let mut out: String = trimmed.chars().take(max_chars).collect();
    out.push('…');
    out
}

struct RulePreviewRow {
    match_type: String,
    match_value: String,
    account_scope: Option<String>,
    target_category_id: String,
    urgency_override: Option<String>,
    hit_count: i64,
    correction_count: i64,
}

struct SampleMessageRow {
    id: String,
    account_id: String,
    folder_role: String,
    subject: String,
    from_name: Option<String>,
    from_email: String,
    received_at: i64,
}

fn json_non_empty_str<'a>(
    obj: &'a serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Option<&'a str> {
    obj.get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn collect_sample_message_ids(
    obj: &serde_json::Map<String, serde_json::Value>,
) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    if let Some(arr) = obj
        .get("sampleMessageIds")
        .and_then(serde_json::Value::as_array)
    {
        for item in arr {
            if let Some(id) = item.as_str().map(str::trim)
                && !id.is_empty()
                && seen.insert(id.to_owned())
            {
                out.push(id.to_owned());
            }
        }
    }
    if out.is_empty()
        && let Some(id) = json_non_empty_str(obj, "messageId")
    {
        out.push(id.to_owned());
    }
    out
}

fn normalize_match_type_str(raw: &str) -> String {
    let trimmed = raw.trim();
    RuleMatchType::from_db(trimmed)
        .map_or_else(|| trimmed.to_owned(), |mt| mt.as_str().to_owned())
}

fn compute_rule_risk_reason_code(
    proposal_type: &str,
    match_type: Option<&str>,
    target_category_id: Option<&str>,
    target_urgency: Option<&str>,
    target_category_default_urgency: Option<&str>,
    existing_rule_urgency: Option<&str>,
) -> &'static str {
    if proposal_type == "demote_l0" {
        return "demoteFailingRule";
    }
    if proposal_type == "suggest_silent" {
        return "dormantSilence";
    }
    if target_urgency == Some("instant") {
        return "urgencyInstant";
    }
    if target_category_id == Some("verification")
        && target_urgency != Some("instant")
    {
        return "downgradeVerification";
    }
    if existing_rule_urgency == Some("instant")
        && target_urgency != Some("instant")
    {
        return "downgradeFromInstant";
    }
    if target_urgency == Some("silent")
        && target_category_default_urgency
            .is_some_and(|default_urg| default_urg != "silent")
    {
        return "silenceNonSilentCategory";
    }
    if matches!(match_type, Some("sender" | "domain")) {
        return "senderOrDomainRule";
    }
    "ruleReview"
}

impl Storage {
    fn lookup_category_preview(
        &self,
        category_id: &str,
    ) -> Option<(String, String, String)> {
        self.conn
            .query_row(
                "SELECT name, color_token, default_urgency
                 FROM categories
                 WHERE id = ?1",
                params![category_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .ok()
            .flatten()
    }

    fn lookup_account_email(&self, account_id: &str) -> Option<String> {
        self.conn
            .query_row(
                "SELECT email FROM accounts WHERE id = ?1",
                params![account_id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    fn lookup_sample_messages(
        &self,
        ids: &[String],
        limit: usize,
    ) -> Vec<serde_json::Value> {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for raw_id in ids {
            let id = raw_id.trim();
            if id.is_empty() || !seen.insert(id.to_owned()) {
                continue;
            }
            let row: Option<SampleMessageRow> = self
                .conn
                .query_row(
                    "SELECT id, account_id, folder_role, subject, from_name,
                            from_email, received_at
                     FROM messages
                     WHERE id = ?1",
                    params![id],
                    |r| {
                        Ok(SampleMessageRow {
                            id: r.get(0)?,
                            account_id: r.get(1)?,
                            folder_role: r.get(2)?,
                            subject: r.get(3)?,
                            from_name: r.get(4)?,
                            from_email: r.get(5)?,
                            received_at: r.get(6)?,
                        })
                    },
                )
                .optional()
                .ok()
                .flatten();
            if let Some(msg) = row {
                out.push(serde_json::json!({
                    "id": msg.id,
                    "accountId": msg.account_id,
                    "folderRole": msg.folder_role,
                    "subject": truncate_chars(&msg.subject, 120),
                    "fromName": msg.from_name.and_then(|n| {
                        let trimmed = n.trim();
                        if trimmed.is_empty() {
                            None
                        } else {
                            Some(trimmed.to_owned())
                        }
                    }),
                    "fromEmail": msg.from_email,
                    "receivedAt": format_unix_rfc3339(msg.received_at),
                }));
                if out.len() >= limit {
                    break;
                }
            }
        }
        out
    }

    fn lookup_distillation_proposal_meta(
        &self,
        proposal_id: Option<&str>,
        distill_prop_id: Option<&str>,
    ) -> Option<(String, String)> {
        if let Some(app_id) = proposal_id
            && let Some(row) = self
                .conn
                .query_row(
                    "SELECT tier, summary
                     FROM distillation_proposals
                     WHERE approval_id = ?1
                     LIMIT 1",
                    params![app_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .ok()
                .flatten()
        {
            return Some(row);
        }
        if let Some(dp_id) = distill_prop_id {
            return self
                .conn
                .query_row(
                    "SELECT tier, summary
                     FROM distillation_proposals
                     WHERE id = ?1
                     LIMIT 1",
                    params![dp_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .ok()
                .flatten();
        }
        None
    }

    fn lookup_rule_preview(&self, rule_id: &str) -> Option<RulePreviewRow> {
        self.conn
            .query_row(
                "SELECT match_type, match_value, account_scope,
                        target_category_id, urgency_override, hit_count,
                        correction_count
                 FROM rules
                 WHERE id = ?1",
                params![rule_id],
                |r| {
                    Ok(RulePreviewRow {
                        match_type: r.get(0)?,
                        match_value: r.get(1)?,
                        account_scope: r.get(2)?,
                        target_category_id: r.get(3)?,
                        urgency_override: r.get(4)?,
                        hit_count: r.get(5)?,
                        correction_count: r.get(6)?,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
    }

    fn lookup_superseded_rule_preview(
        &self,
        match_type: &str,
        match_value: &str,
        account_scope: Option<&str>,
    ) -> Option<(String, Option<String>)> {
        let normalized_val = match_value.trim().to_ascii_lowercase();
        self.conn
            .query_row(
                "SELECT target_category_id, urgency_override
                 FROM rules
                 WHERE match_type = ?1
                   AND LOWER(match_value) = ?2
                   AND account_scope IS ?3
                   AND pinned = 0
                   AND enabled = 1
                 LIMIT 1",
                params![match_type, normalized_val, account_scope],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .ok()
            .flatten()
    }

    fn count_category_messages(&self, category_id: &str) -> u64 {
        self.conn
            .query_row(
                "SELECT COUNT(*)
                 FROM messages
                 WHERE category_id = ?1 AND is_deleted_local = 0",
                params![category_id],
                |r| r.get::<_, i64>(0),
            )
            .ok()
            .map_or(0, |count| count.max(0) as u64)
    }

    fn build_approval_payload_preview(
        &self,
        proposal_id: Option<&str>,
        kind: ApprovalKind,
        payload_json: &str,
    ) -> Option<serde_json::Value> {
        let raw: serde_json::Value = serde_json::from_str(payload_json).ok()?;
        let obj = raw.as_object()?;
        let preview = match kind {
            ApprovalKind::SendEmail => {
                let body_src = obj
                    .get("bodyText")
                    .and_then(serde_json::Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| {
                        obj.get("bodyHtml").and_then(serde_json::Value::as_str)
                    })
                    .unwrap_or("");
                let account_id = json_non_empty_str(obj, "accountId");
                let account_email = json_non_empty_str(obj, "accountEmail")
                    .map(str::to_owned)
                    .or_else(|| {
                        account_id.and_then(|id| self.lookup_account_email(id))
                    });
                serde_json::json!({
                    "kind": "send_email",
                    "accountId": obj.get("accountId").cloned().unwrap_or(serde_json::Value::Null),
                    "accountEmail": account_email,
                    "to": obj.get("to").cloned().unwrap_or_else(|| serde_json::json!([])),
                    "cc": obj.get("cc").cloned().unwrap_or_else(|| serde_json::json!([])),
                    "bcc": obj.get("bcc").cloned().unwrap_or_else(|| serde_json::json!([])),
                    "subject": obj.get("subject").cloned().unwrap_or_else(|| serde_json::json!("")),
                    "bodyPreview": truncate_chars(body_src, 300),
                    "reason": obj.get("reason").cloned().unwrap_or(serde_json::Value::Null),
                })
            }
            ApprovalKind::ExpungeMessages
            | ApprovalKind::BulkCrossCategoryDelete => {
                let all_ids: Vec<String> = obj
                    .get("messageIds")
                    .and_then(serde_json::Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(serde_json::Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                let ids: Vec<serde_json::Value> = all_ids
                    .iter()
                    .take(10)
                    .cloned()
                    .map(serde_json::Value::String)
                    .collect();
                let total_count = all_ids.len();
                let sample_messages = self.lookup_sample_messages(&all_ids, 3);
                serde_json::json!({
                    "kind": kind.as_str(),
                    "action": obj.get("action").cloned().unwrap_or_else(|| serde_json::json!(kind.as_str())),
                    "messageIds": ids,
                    "totalCount": total_count,
                    "reason": obj.get("reason").cloned().unwrap_or(serde_json::Value::Null),
                    "sampleMessages": sample_messages,
                })
            }
            ApprovalKind::HighRiskUnsubscribe => {
                let from_email = json_non_empty_str(obj, "fromEmail")
                    .or_else(|| json_non_empty_str(obj, "senderEmail"))
                    .or_else(|| json_non_empty_str(obj, "matchValue"))
                    .map(str::to_owned);
                let proposal_type = json_non_empty_str(obj, "proposalType");
                let distill_prop_id =
                    json_non_empty_str(obj, "distillationProposalId");
                let distill_meta = self.lookup_distillation_proposal_meta(
                    proposal_id,
                    distill_prop_id,
                );
                let (tier, summary) = match distill_meta {
                    Some((t, s)) => (Some(t), Some(s)),
                    None => (None, None),
                };
                let target_cat_id = json_non_empty_str(obj, "targetCategoryId");
                let (target_cat_name, target_cat_color) = target_cat_id
                    .and_then(|id| self.lookup_category_preview(id))
                    .map_or((None, None), |(name, color, _)| {
                        (Some(name), Some(color))
                    });
                let sample_ids = collect_sample_message_ids(obj);
                let sample_total_count = sample_ids.len();
                let sample_messages =
                    self.lookup_sample_messages(&sample_ids, 3);
                serde_json::json!({
                    "kind": "high_risk_unsubscribe",
                    "proposalType": proposal_type,
                    "tier": tier,
                    "summary": summary,
                    "messageId": obj.get("messageId").cloned().unwrap_or(serde_json::Value::Null),
                    "fromEmail": from_email,
                    "targetCategoryId": target_cat_id,
                    "targetCategoryName": target_cat_name,
                    "targetCategoryColor": target_cat_color,
                    "reason": obj.get("reason").cloned().unwrap_or(serde_json::Value::Null),
                    "sampleTotalCount": sample_total_count,
                    "sampleMessages": sample_messages,
                })
            }
            ApprovalKind::UpdateCategory | ApprovalKind::DeleteCategory => {
                let category_id = json_non_empty_str(obj, "categoryId");
                let fallback_id = json_non_empty_str(obj, "fallbackCategoryId");
                let (current_name, current_color, current_default_urgency) =
                    category_id
                        .and_then(|id| self.lookup_category_preview(id))
                        .map_or((None, None, None), |(n, c, u)| {
                            (Some(n), Some(c), Some(u))
                        });
                let (fallback_name, fallback_color) = fallback_id
                    .and_then(|id| self.lookup_category_preview(id))
                    .map_or((None, None), |(n, c, _)| (Some(n), Some(c)));
                let new_default_urgency =
                    json_non_empty_str(obj, "defaultUrgency");
                let new_description_prompt =
                    json_non_empty_str(obj, "descriptionPrompt")
                        .map(|s| truncate_chars(s, 160));
                let affected_message_count =
                    category_id.map(|id| self.count_category_messages(id));
                serde_json::json!({
                    "kind": kind.as_str(),
                    "categoryId": obj.get("categoryId").cloned().unwrap_or(serde_json::Value::Null),
                    "name": obj.get("name").cloned().unwrap_or(serde_json::Value::Null),
                    "currentCategoryName": current_name,
                    "currentCategoryColor": current_color,
                    "currentDefaultUrgency": current_default_urgency,
                    "fallbackCategoryId": obj.get("fallbackCategoryId").cloned().unwrap_or(serde_json::Value::Null),
                    "fallbackCategoryName": fallback_name,
                    "fallbackCategoryColor": fallback_color,
                    "newDefaultUrgency": new_default_urgency,
                    "newDescriptionPrompt": new_description_prompt,
                    "affectedMessageCount": affected_message_count,
                    "reason": obj.get("reason").cloned().unwrap_or(serde_json::Value::Null),
                })
            }
            ApprovalKind::HighRiskRuleChange => {
                let proposal_type =
                    json_non_empty_str(obj, "proposalType").unwrap_or("add_l0");
                let rule_id = json_non_empty_str(obj, "ruleId");
                let rule_row =
                    rule_id.and_then(|id| self.lookup_rule_preview(id));

                let match_type = json_non_empty_str(obj, "matchType")
                    .map(normalize_match_type_str)
                    .or_else(|| {
                        rule_row
                            .as_ref()
                            .map(|r| normalize_match_type_str(&r.match_type))
                    });
                let match_value = json_non_empty_str(obj, "matchValue")
                    .map(str::to_owned)
                    .or_else(|| {
                        rule_row.as_ref().map(|r| r.match_value.clone())
                    });
                let account_scope = json_non_empty_str(obj, "accountScope")
                    .map(str::to_owned)
                    .or_else(|| {
                        rule_row.as_ref().and_then(|r| r.account_scope.clone())
                    });
                let account_scope_email = account_scope
                    .as_deref()
                    .and_then(|id| self.lookup_account_email(id));

                let target_cat_id = json_non_empty_str(obj, "targetCategoryId")
                    .map(str::to_owned)
                    .or_else(|| {
                        rule_row.as_ref().map(|r| r.target_category_id.clone())
                    });
                let target_urgency = json_non_empty_str(obj, "targetUrgency")
                    .map(str::to_owned)
                    .or_else(|| {
                        rule_row
                            .as_ref()
                            .and_then(|r| r.urgency_override.clone())
                    });

                let (
                    target_cat_name,
                    target_cat_color,
                    target_cat_default_urgency,
                ) = target_cat_id
                    .as_deref()
                    .and_then(|id| self.lookup_category_preview(id))
                    .map_or((None, None, None), |(n, c, u)| {
                        (Some(n), Some(c), Some(u))
                    });

                let distill_prop_id =
                    json_non_empty_str(obj, "distillationProposalId");
                let (tier, summary) = self
                    .lookup_distillation_proposal_meta(
                        proposal_id,
                        distill_prop_id,
                    )
                    .map_or((None, None), |(t, s)| (Some(t), Some(s)));

                let superseded =
                    if matches!(proposal_type, "add_l0" | "suggest_silent")
                        && let (Some(mt), Some(mv)) =
                            (match_type.as_deref(), match_value.as_deref())
                    {
                        self.lookup_superseded_rule_preview(
                            mt,
                            mv,
                            account_scope.as_deref(),
                        )
                    } else {
                        None
                    };

                let (
                    replaces_existing_rule,
                    existing_rule_category_name,
                    existing_rule_urgency,
                ) = match superseded {
                    Some((cat_id, urg)) => {
                        let cat_name = self
                            .lookup_category_preview(&cat_id)
                            .map(|(n, _, _)| n);
                        (true, cat_name, urg)
                    }
                    None => (false, None, None),
                };

                let risk_reason_code = compute_rule_risk_reason_code(
                    proposal_type,
                    match_type.as_deref(),
                    target_cat_id.as_deref(),
                    target_urgency.as_deref(),
                    target_cat_default_urgency.as_deref(),
                    existing_rule_urgency.as_deref(),
                );

                let sample_ids = collect_sample_message_ids(obj);
                let sample_total_count = sample_ids.len();
                let sample_messages =
                    self.lookup_sample_messages(&sample_ids, 3);

                let (rule_hit_count, rule_correction_count) =
                    rule_row.as_ref().map_or((None, None), |r| {
                        (
                            Some(r.hit_count.max(0) as u64),
                            Some(r.correction_count.max(0) as u64),
                        )
                    });

                serde_json::json!({
                    "kind": "high_risk_rule_change",
                    "proposalType": proposal_type,
                    "tier": tier,
                    "summary": summary,
                    "matchType": match_type,
                    "matchValue": match_value,
                    "accountScope": account_scope,
                    "accountScopeEmail": account_scope_email,
                    "targetCategoryId": target_cat_id,
                    "targetCategoryName": target_cat_name,
                    "targetCategoryColor": target_cat_color,
                    "targetCategoryDefaultUrgency": target_cat_default_urgency,
                    "targetUrgency": target_urgency,
                    "ruleId": rule_id,
                    "ruleHitCount": rule_hit_count,
                    "ruleCorrectionCount": rule_correction_count,
                    "replacesExistingRule": replaces_existing_rule,
                    "existingRuleCategoryName": existing_rule_category_name,
                    "existingRuleUrgency": existing_rule_urgency,
                    "riskReasonCode": risk_reason_code,
                    "sampleTotalCount": sample_total_count,
                    "sampleMessages": sample_messages,
                })
            }
        };
        Some(preview)
    }
}

fn sanitize_repair_lesson_field(raw: &str, max_chars: usize) -> String {
    let without_ctl: String = raw
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    let scrubbed =
        crate::diagnostics::scrub_diagnostic_text(&without_ctl, max_chars);
    truncate_chars(&scrubbed, max_chars)
}

impl Storage {
    /// Persist a PII-scrubbed assistant A2UI repair lesson inside `audit_logs`.
    pub fn record_assistant_repair_lesson(
        &self,
        req: &crate::RecordAssistantRepairLessonRequest,
        now_secs: i64,
    ) -> Result<crate::RecordAssistantRepairLessonResponseDto, CoreError> {
        let kind = sanitize_repair_lesson_field(&req.kind, 48);
        let target = sanitize_repair_lesson_field(&req.target, 80);
        let lesson = sanitize_repair_lesson_field(&req.lesson, 240);
        let error_code = req
            .error_code
            .as_deref()
            .map(|c| sanitize_repair_lesson_field(c, 80))
            .filter(|s| !s.is_empty());

        if target.is_empty() || lesson.is_empty() {
            return Err(CoreError::InvalidInput(
                "repair lesson `target` and `lesson` must not be empty"
                    .to_owned(),
            ));
        }

        let audit_id = format!("aud-{}", Uuid::new_v4());
        let detail_json = serde_json::json!({
            "kind": if kind.is_empty() { "a2ui_error" } else { &kind },
            "target": target,
            "errorCode": error_code,
            "lesson": lesson,
        })
        .to_string();

        self.conn.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
             ) VALUES (?1, 'user_assistant_repair', 'assistant.a2ui_repair_lesson', 1, 0, ?2, ?3)",
            params![audit_id, detail_json, now_secs],
        )?;

        Ok(crate::RecordAssistantRepairLessonResponseDto {
            audit_id,
            stored: true,
        })
    }

    /// Fetch the most recent deduplicated A2UI repair lessons for prompt
    /// injection and monthly distillation.
    pub fn list_recent_assistant_repair_lessons(
        &self,
        limit: usize,
    ) -> Result<Vec<String>, CoreError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT detail_json
             FROM audit_logs
             WHERE action = 'assistant.a2ui_repair_lesson'
             ORDER BY created_at DESC, rowid DESC
             LIMIT 25",
        )?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::with_capacity(limit.min(rows.len()));
        for raw in rows {
            let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
            else {
                continue;
            };
            let target = val
                .get("target")
                .and_then(serde_json::Value::as_str)
                .map_or("", str::trim);
            let lesson = val
                .get("lesson")
                .and_then(serde_json::Value::as_str)
                .map_or("", str::trim);
            if target.is_empty() || lesson.is_empty() {
                continue;
            }
            let entry = format!("[{target}] {lesson}");
            let dedup_key = entry.to_ascii_lowercase();
            if seen.insert(dedup_key) {
                out.push(entry);
                if out.len() >= limit {
                    break;
                }
            }
        }
        Ok(out)
    }
}
