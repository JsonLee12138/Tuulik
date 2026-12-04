//! Wind Chime (风铃) 3-tier notification scheduler (`Instant` / `Digest` /
//! `Silent`) with DND quiet hours (overnight + same-day) and OTP anti-mute
//! safety valve (`JSO-385`).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::digest_buffer::{
    DigestBufferItem, PendingDigestRow, build_digest_batch_payload,
    build_digest_summary_payload,
};
use crate::adapters::{
    DigestBatchPayload, NotificationPayload, NotificationSink,
    NotificationTarget, NotificationTargetKind,
};
use crate::domain::Urgency;
use crate::dto_phase3::{NotificationPolicyDto, parse_hhmm_minutes};
use crate::error::CoreError;
use crate::storage::Storage;
use crate::triage::HIGH_CONFIDENCE_OTP_THRESHOLD;

/// Incoming triaged mail event evaluated by the Wind Chime bell scheduler.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BellMailEvent {
    pub message_id: String,
    pub account_id: String,
    pub from_email: String,
    pub subject: String,
    pub category_id: String,
    pub category_name: String,
    pub urgency: Urgency,
    pub ai_summary: Option<String>,
    pub extracted_otp: Option<String>,
    pub otp_confidence: f32,
    pub otp_action_hint: Option<String>,
    pub matched_pinned_silent_rule: bool,
    pub received_at: i64,
    #[serde(default)]
    pub reply_capable: bool,
}

/// Pure classifier determining whether a triaged message should expose inline
/// quick-reply actions on desktop notifications (`JSO-442` / `JSO-445`).
///
/// Rejects OTP notifications, mailing-list / bulk messages (`has_list_headers`),
/// self-sent messages (anti-loop), malformed addresses, and automated `no-reply`
/// senders.
pub fn compute_reply_capable(
    from_email: &str,
    reply_to_email: Option<&str>,
    account_email: Option<&str>,
    has_list_headers: bool,
    has_otp: bool,
) -> bool {
    if has_otp || has_list_headers {
        return false;
    }
    let candidate = reply_to_email
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| from_email.trim());

    let Some((local, domain)) = parse_plain_email_parts(candidate) else {
        return false;
    };

    if let Some(account) =
        account_email.map(str::trim).filter(|s| !s.is_empty())
        && candidate.eq_ignore_ascii_case(account)
    {
        return false;
    }

    let local_lower = local.to_ascii_lowercase();
    let automated_local = matches!(
        local_lower.as_str(),
        "noreply"
            | "no-reply"
            | "no_reply"
            | "donotreply"
            | "do-not-reply"
            | "do_not_reply"
            | "mailer-daemon"
            | "postmaster"
    ) || local_lower.starts_with("noreply+")
        || local_lower.starts_with("no-reply+");

    !automated_local && domain.contains('.')
}

fn parse_plain_email_parts(raw: &str) -> Option<(&str, &str)> {
    if raw.is_empty()
        || raw.chars().any(|c| {
            c.is_whitespace() || c.is_control() || matches!(c, '<' | '>')
        })
    {
        return None;
    }
    let (local, domain) = raw.split_once('@')?;
    if local.is_empty()
        || domain.is_empty()
        || domain.contains('@')
        || domain.contains("..")
        || domain.starts_with('.')
        || domain.ends_with('.')
    {
        return None;
    }
    Some((local, domain))
}

/// Decision recorded when routing a [`BellMailEvent`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(
    clippy::large_enum_variant,
    reason = "Keep unboxed NotificationPayload in public PR 0 routing outcome contract"
)]
pub enum BellRouteOutcome {
    SentInstant {
        payload: NotificationPayload,
        bypassed_silent: bool,
        bypassed_quiet_hours: bool,
    },
    QueuedDigest {
        buffer_id: String,
        deferred_by_quiet_hours: bool,
    },
    SuppressedSilent,
}

/// Outcome of a scheduled digest flush evaluation.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(
    clippy::large_enum_variant,
    reason = "Keep unboxed NotificationPayload in public PR 0 digest outcome contract"
)]
pub enum DigestFlushOutcome {
    Empty,
    DeferredQuietHours {
        pending_count: usize,
    },
    NotDueYet {
        pending_count: usize,
    },
    Flushed {
        item_count: usize,
        payload: NotificationPayload,
    },
}

/// Determine whether `current_hhmm` (`"HH:MM"`) falls inside quiet hours.
///
/// Correctly handles both overnight windows (e.g. `22:00`..`08:00`) and
/// same-day windows (e.g. `12:00`..`14:00`).
pub fn is_in_quiet_hours(
    policy: &NotificationPolicyDto,
    current_hhmm: &str,
) -> bool {
    if !policy.quiet_hours_enabled {
        return false;
    }
    let Some(now) = parse_hhmm_minutes(current_hhmm) else {
        return false;
    };
    let Some(start) = parse_hhmm_minutes(&policy.quiet_hours_start) else {
        return false;
    };
    let Some(end) = parse_hhmm_minutes(&policy.quiet_hours_end) else {
        return false;
    };
    if start == end {
        return false;
    }
    if start < end {
        now >= start && now < end
    } else {
        // Overnight window (e.g. 22:00 .. 08:00).
        now >= start || now < end
    }
}

/// Format an `Instant` notification payload, attaching copyable OTP metadata
/// and `"一键复制验证码"` action hint whenever an OTP code was extracted.
pub fn build_instant_payload(event: &BellMailEvent) -> NotificationPayload {
    let target = Some(NotificationTarget {
        kind: NotificationTargetKind::Message,
        account_id: Some(event.account_id.clone()),
        folder_role: Some("inbox".to_owned()),
        category_id: Some(event.category_id.clone()),
        message_id: Some(event.message_id.clone()),
        action_intent: None,
        digest_batch_id: None,
        failed_reply_id: None,
    });
    if let Some(code) = &event.extracted_otp {
        let hint = event
            .otp_action_hint
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map_or_else(|| format!("一键复制验证码：{code}"), str::to_owned);
        NotificationPayload {
            title: format!("验证码 {} · {}", code, event.subject),
            body: format!("{} · {}", hint, event.from_email),
            urgency: Urgency::Instant,
            otp_code: Some(code.clone()),
            target,
            thread_group_id: None,
            silent_delivery: false,
            reply_capable: false,
            digest_batch_id: None,
        }
    } else {
        let body = event
            .ai_summary
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map_or_else(
                || format!("{} · {}", event.from_email, event.category_name),
                |sum| format!("{sum} ({})", event.from_email),
            );
        NotificationPayload {
            title: event.subject.clone(),
            body,
            urgency: Urgency::Instant,
            otp_code: None,
            target,
            thread_group_id: None,
            silent_delivery: false,
            reply_capable: event.reply_capable,
            digest_batch_id: None,
        }
    }
}

/// Two-phase dispatch plan produced under the `Storage` lock so callers can
/// invoke [`NotificationSink::send`] outside any database lock.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(
    clippy::large_enum_variant,
    reason = "Keep unboxed NotificationPayload in internal two-phase bell plan"
)]
pub enum PreparedBellAction {
    SendInstant {
        payload: NotificationPayload,
        bypassed_silent: bool,
        bypassed_quiet_hours: bool,
    },
    QueuedDigest {
        buffer_id: String,
        deferred_by_quiet_hours: bool,
    },
    SuppressedSilent,
}

/// Two-phase digest flush plan produced under the `Storage` lock so callers
/// can invoke [`NotificationSink::send`] outside any database lock and mark
/// flushed IDs in a brief follow-up transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(
    clippy::large_enum_variant,
    reason = "Keep unboxed NotificationPayload in internal two-phase digest plan"
)]
pub enum PreparedDigestFlush {
    Empty,
    DeferredQuietHours {
        pending_count: usize,
    },
    NotDueYet {
        pending_count: usize,
    },
    Due {
        ids: Vec<String>,
        payload: NotificationPayload,
    },
}

/// Phase 1 of bell routing: evaluate policy & quiet hours, persist any
/// `digest_buffer` entry in `SQLite`, and return the action to execute outside
/// the `Storage` lock.
pub fn prepare_bell_dispatch(
    storage: &Storage,
    policy: &NotificationPolicyDto,
    event: &BellMailEvent,
    current_hhmm: &str,
    now_secs: i64,
) -> Result<PreparedBellAction, CoreError> {
    let is_high_conf_otp = event.extracted_otp.is_some()
        && event.otp_confidence >= HIGH_CONFIDENCE_OTP_THRESHOLD;
    let in_quiet = is_in_quiet_hours(policy, current_hhmm);

    let (effective_urgency, bypassed_silent) = match event.urgency {
        Urgency::Silent => {
            if is_high_conf_otp
                && policy.otp_bypass_silent
                && !event.matched_pinned_silent_rule
            {
                (Urgency::Instant, true)
            } else {
                return Ok(PreparedBellAction::SuppressedSilent);
            }
        }
        other => (other, false),
    };

    match effective_urgency {
        Urgency::Instant => {
            let bypassed_quiet_hours =
                in_quiet && is_high_conf_otp && policy.otp_bypass_quiet_hours;
            if in_quiet && !bypassed_quiet_hours {
                let buffer_id =
                    enqueue_event_into_digest(storage, event, now_secs)?;
                return Ok(PreparedBellAction::QueuedDigest {
                    buffer_id,
                    deferred_by_quiet_hours: true,
                });
            }
            let payload = build_instant_payload(event);
            Ok(PreparedBellAction::SendInstant {
                payload,
                bypassed_silent,
                bypassed_quiet_hours,
            })
        }
        Urgency::Digest => {
            let buffer_id =
                enqueue_event_into_digest(storage, event, now_secs)?;
            Ok(PreparedBellAction::QueuedDigest {
                buffer_id,
                deferred_by_quiet_hours: in_quiet,
            })
        }
        Urgency::Silent => Ok(PreparedBellAction::SuppressedSilent),
    }
}

/// Route a triaged [`BellMailEvent`] through the 3-tier Wind Chime policy
/// (`Instant` / `Digest` / `Silent`), honoring quiet hours and the OTP
/// anti-mute safety valve.
pub fn dispatch_bell_event(
    storage: &Storage,
    sink: &dyn NotificationSink,
    policy: &NotificationPolicyDto,
    event: &BellMailEvent,
    current_hhmm: &str,
    now_secs: i64,
) -> Result<BellRouteOutcome, CoreError> {
    match prepare_bell_dispatch(storage, policy, event, current_hhmm, now_secs)?
    {
        PreparedBellAction::SendInstant {
            payload,
            bypassed_silent,
            bypassed_quiet_hours,
        } => {
            sink.send(&payload)?;
            Ok(BellRouteOutcome::SentInstant {
                payload,
                bypassed_silent,
                bypassed_quiet_hours,
            })
        }
        PreparedBellAction::QueuedDigest {
            buffer_id,
            deferred_by_quiet_hours,
        } => Ok(BellRouteOutcome::QueuedDigest {
            buffer_id,
            deferred_by_quiet_hours,
        }),
        PreparedBellAction::SuppressedSilent => {
            Ok(BellRouteOutcome::SuppressedSilent)
        }
    }
}

/// Two-phase digest batch flush plan produced under the `Storage` lock.
///
/// Callers can invoke [`NotificationSink::send_digest_batch`] outside any
/// database lock and mark flushed IDs (alongside stale rows) in a brief
/// follow-up transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(
    clippy::large_enum_variant,
    reason = "Keep unboxed DigestBatchPayload in internal two-phase digest batch plan"
)]
pub enum PreparedDigestBatch {
    Empty,
    StaleOnly {
        stale_ids: Vec<String>,
    },
    DeferredQuietHours {
        pending_count: usize,
    },
    NotDueYet {
        pending_count: usize,
    },
    Due {
        live_ids: Vec<String>,
        stale_ids: Vec<String>,
        batch: DigestBatchPayload,
    },
}

/// Phase 1 of digest batch flushing without I/O.
///
/// Loads pending `digest_buffer` rows joined with `messages`/`accounts`,
/// filters stale entries, evaluates quiet hours & schedule due checks, and
/// constructs a [`DigestBatchPayload`].
pub fn prepare_due_digest_batch(
    storage: &Storage,
    policy: &NotificationPolicyDto,
    current_hhmm: &str,
    current_slot_key: &str,
    now_secs: i64,
    last_fixed_flush_key: Option<&str>,
    force: bool,
) -> Result<PreparedDigestBatch, CoreError> {
    let rows = storage.load_pending_digest_rows()?;
    if rows.is_empty() {
        return Ok(PreparedDigestBatch::Empty);
    }

    let mut live_rows: Vec<PendingDigestRow> = Vec::new();
    let mut stale_ids: Vec<String> = Vec::new();
    for row in rows {
        if row.is_live {
            live_rows.push(row);
        } else {
            stale_ids.push(row.item.id);
        }
    }

    if live_rows.is_empty() {
        return Ok(PreparedDigestBatch::StaleOnly { stale_ids });
    }

    if !force && is_in_quiet_hours(policy, current_hhmm) {
        return Ok(PreparedDigestBatch::DeferredQuietHours {
            pending_count: live_rows.len(),
        });
    }

    let oldest_enqueued = live_rows
        .iter()
        .map(|row| row.item.enqueued_at)
        .min()
        .unwrap_or(now_secs);
    let interval_secs = i64::from(policy.digest_interval_minutes.max(1)) * 60;
    let interval_due =
        now_secs.saturating_sub(oldest_enqueued) >= interval_secs;

    let fixed_time_due = last_fixed_flush_key != Some(current_slot_key)
        && policy
            .digest_fixed_times
            .iter()
            .any(|slot| slot.trim() == current_hhmm.trim());

    if !force && !interval_due && !fixed_time_due {
        return Ok(PreparedDigestBatch::NotDueYet {
            pending_count: live_rows.len(),
        });
    }

    let batch_id = format!("digbatch-{}", Uuid::new_v4());
    let Some(batch) = build_digest_batch_payload(
        &batch_id,
        policy.digest_delivery_mode,
        &live_rows,
    ) else {
        return Ok(PreparedDigestBatch::Empty);
    };
    let live_ids = live_rows.into_iter().map(|row| row.item.id).collect();
    Ok(PreparedDigestBatch::Due {
        live_ids,
        stale_ids,
        batch,
    })
}

/// Phase 1 of digest flushing: inspect pending `digest_buffer` rows and
/// compute the aggregated payload (if due) without performing any I/O.
pub fn prepare_due_digest_flush(
    storage: &Storage,
    policy: &NotificationPolicyDto,
    current_hhmm: &str,
    current_slot_key: &str,
    now_secs: i64,
    last_fixed_flush_key: Option<&str>,
    force: bool,
) -> Result<PreparedDigestFlush, CoreError> {
    let pending = storage.list_pending_digest_items()?;
    if pending.is_empty() {
        return Ok(PreparedDigestFlush::Empty);
    }

    if !force && is_in_quiet_hours(policy, current_hhmm) {
        return Ok(PreparedDigestFlush::DeferredQuietHours {
            pending_count: pending.len(),
        });
    }

    let oldest_enqueued = pending
        .iter()
        .map(|i| i.enqueued_at)
        .min()
        .unwrap_or(now_secs);
    let interval_secs = i64::from(policy.digest_interval_minutes.max(1)) * 60;
    let interval_due =
        now_secs.saturating_sub(oldest_enqueued) >= interval_secs;

    let fixed_time_due = last_fixed_flush_key != Some(current_slot_key)
        && policy
            .digest_fixed_times
            .iter()
            .any(|slot| slot.trim() == current_hhmm.trim());

    if !force && !interval_due && !fixed_time_due {
        return Ok(PreparedDigestFlush::NotDueYet {
            pending_count: pending.len(),
        });
    }

    let Some(payload) = build_digest_summary_payload(&pending) else {
        return Ok(PreparedDigestFlush::Empty);
    };
    let ids: Vec<String> = pending.iter().map(|i| i.id.clone()).collect();
    Ok(PreparedDigestFlush::Due { ids, payload })
}

/// Evaluate whether pending items in `digest_buffer` are due for flush at
/// `(current_hhmm, now_secs)` and, if so, dispatch the batch via
/// `sink.send_digest_batch` and mark all live/stale rows in `SQLite`.
pub fn flush_digest_buffer_if_due(
    storage: &mut Storage,
    sink: &dyn NotificationSink,
    policy: &NotificationPolicyDto,
    current_hhmm: &str,
    now_secs: i64,
    last_fixed_flush_hhmm: Option<&str>,
    force: bool,
) -> Result<DigestFlushOutcome, CoreError> {
    match prepare_due_digest_batch(
        storage,
        policy,
        current_hhmm,
        current_hhmm,
        now_secs,
        last_fixed_flush_hhmm,
        force,
    )? {
        PreparedDigestBatch::Empty => Ok(DigestFlushOutcome::Empty),
        PreparedDigestBatch::StaleOnly { stale_ids } => {
            let _ = storage.mark_digest_items_flushed_with_batch(
                &stale_ids, now_secs, None,
            )?;
            Ok(DigestFlushOutcome::Empty)
        }
        PreparedDigestBatch::DeferredQuietHours { pending_count } => {
            Ok(DigestFlushOutcome::DeferredQuietHours { pending_count })
        }
        PreparedDigestBatch::NotDueYet { pending_count } => {
            Ok(DigestFlushOutcome::NotDueYet { pending_count })
        }
        PreparedDigestBatch::Due {
            live_ids,
            stale_ids,
            batch,
        } => {
            sink.send_digest_batch(&batch)?;
            let item_count = live_ids.len();
            let mut all_ids = live_ids;
            all_ids.extend(stale_ids);
            let _ = storage.mark_digest_items_flushed_with_batch(
                &all_ids,
                now_secs,
                Some(&batch.batch_id),
            )?;
            Ok(DigestFlushOutcome::Flushed {
                item_count,
                payload: batch.summary,
            })
        }
    }
}

fn enqueue_event_into_digest(
    storage: &Storage,
    event: &BellMailEvent,
    now_secs: i64,
) -> Result<String, CoreError> {
    let id = format!("dig-{}", Uuid::new_v4());
    let item = DigestBufferItem {
        id: id.clone(),
        message_id: event.message_id.clone(),
        account_id: event.account_id.clone(),
        category_id: event.category_id.clone(),
        category_name: event.category_name.clone(),
        from_email: event.from_email.clone(),
        subject: event.subject.clone(),
        ai_summary: event.ai_summary.clone(),
        enqueued_at: now_secs,
    };
    storage.enqueue_digest_item(&item)?;
    Ok(id)
}
