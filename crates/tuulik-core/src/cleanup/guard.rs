//! Read-only `CleanupGuard` (`plan_cleanup`), whitelist management, and
//! defense-in-depth starred/whitelist protection checks.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use rusqlite::{OptionalExtension, ToSql, params, params_from_iter};
use uuid::Uuid;

use crate::dto_phase3b_4a::{
    CleanupAction, CleanupPlanDto, CleanupScope, CleanupSenderCountDto,
    NewWhitelistEntry, PlanCleanupRequest, WhitelistEntryDto,
    WhitelistMatchType,
};
use crate::error::CoreError;
use crate::service::validate_message_id;
use crate::storage::{Storage, parse_db_enum};

const SECONDS_PER_DAY: i64 = 86_400;
const MAX_TOP_SENDERS: usize = 10;

/// Result of checking a single requested `message_id` against `CleanupGuard`
/// invariants before executing or queueing any cleanup mutation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MessageProtectionCheck {
    Eligible {
        message_id: String,
        account_id: String,
        remote_folder: String,
        remote_uid: u32,
        remote_uid_valid: bool,
        from_email: String,
        from_domain: String,
        folder_role: String,
    },
    AlreadyInTargetRole {
        message_id: String,
        folder_role: String,
    },
    ProtectedStarred {
        message_id: String,
    },
    ProtectedWhitelist {
        message_id: String,
        from_email: String,
    },
    NotFoundOrExpunged {
        message_id: String,
    },
}

/// Evaluate whether `(from_email, from_domain)` matches any entry in
/// `whitelist`.
pub fn is_sender_whitelisted(
    whitelist: &[WhitelistEntryDto],
    from_email: &str,
    from_domain: &str,
) -> bool {
    let email_lc = from_email.trim().to_ascii_lowercase();
    let domain_lc = from_domain.trim().to_ascii_lowercase();

    whitelist.iter().any(|entry| {
        let val = entry.match_value.trim().to_ascii_lowercase();
        if val.is_empty() {
            return false;
        }
        match entry.match_type {
            WhitelistMatchType::Sender => {
                !email_lc.is_empty() && email_lc == val
            }
            WhitelistMatchType::Vip => {
                if val.contains('@') {
                    !email_lc.is_empty() && email_lc == val
                } else {
                    !domain_lc.is_empty()
                        && (domain_lc == val
                            || domain_lc.ends_with(&format!(".{val}")))
                }
            }
            WhitelistMatchType::Domain => {
                !domain_lc.is_empty()
                    && (domain_lc == val
                        || domain_lc.ends_with(&format!(".{val}")))
            }
        }
    })
}

impl Storage {
    /// Insert or update a cleanup protection whitelist entry (`sender` /
    /// `domain` / `vip`).
    pub fn upsert_whitelist_entry(
        &self,
        entry: &NewWhitelistEntry,
    ) -> Result<(), CoreError> {
        let normalized_val = entry.match_value.trim().to_ascii_lowercase();
        if normalized_val.is_empty()
            || normalized_val.chars().any(char::is_control)
        {
            return Err(CoreError::InvalidInput(
                "whitelist matchValue must be non-empty without control characters"
                    .to_owned(),
            ));
        }
        self.conn.execute(
            "INSERT INTO whitelist_entries (
                id, match_type, match_value, note, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(match_type, match_value) DO UPDATE SET
                note = excluded.note",
            params![
                entry.id,
                entry.match_type.as_str(),
                normalized_val,
                entry.note,
                entry.created_at,
            ],
        )?;
        Ok(())
    }

    /// List all persisted cleanup whitelist protection entries.
    pub fn list_whitelist_entries(
        &self,
    ) -> Result<Vec<WhitelistEntryDto>, CoreError> {
        Self::load_whitelist_entries_on_conn(&self.conn)
    }

    /// Delete a cleanup whitelist entry by `id`.
    pub fn delete_whitelist_entry(&self, id: &str) -> Result<bool, CoreError> {
        let affected = self.conn.execute(
            "DELETE FROM whitelist_entries WHERE id = ?1",
            params![id.trim()],
        )?;
        Ok(affected > 0)
    }

    pub(crate) fn load_whitelist_entries_on_conn(
        conn: &rusqlite::Connection,
    ) -> Result<Vec<WhitelistEntryDto>, CoreError> {
        let mut stmt = conn.prepare(
            "SELECT id, match_type, match_value, note, created_at
             FROM whitelist_entries
             ORDER BY created_at ASC, id ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let mt_raw: String = row.get(1)?;
            Ok(WhitelistEntryDto {
                id: row.get(0)?,
                match_type: parse_db_enum(
                    1,
                    &mt_raw,
                    WhitelistMatchType::from_db,
                )?,
                match_value: row.get(2)?,
                note: row.get(3)?,
                created_at: row.get(4)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Strictly read-only dry-run cleanup planner (`CleanupGuard`).
    ///
    /// Guarantees zero database mutations, automatic exclusion of starred
    /// messages first and whitelisted senders/domains/VIPs second (no
    /// double-counting), and explicit `requiresApprovalQueue` + `warning` for
    /// irreversible `expunge`.
    pub fn plan_cleanup(
        &self,
        req: &PlanCleanupRequest,
        now_secs: i64,
    ) -> Result<CleanupPlanDto, CoreError> {
        if req.unread_only == Some(true) && req.read_only == Some(true) {
            return Err(CoreError::InvalidInput(
                "unreadOnly and readOnly cannot both be true".to_owned(),
            ));
        }

        let mut sql = String::from(
            "SELECT id, from_email, from_domain, is_starred
             FROM messages
             WHERE folder_role != 'expunged'",
        );
        let mut bound: Vec<Box<dyn ToSql>> = Vec::new();

        match req.scope {
            CleanupScope::Trash => {
                sql.push_str(" AND folder_role = 'trash'");
            }
            CleanupScope::Category => {
                let category_id = req
                    .category_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        CoreError::InvalidInput(
                            "categoryId is required when scope is `category`"
                                .to_owned(),
                        )
                    })?;
                sql.push_str(
                    " AND is_deleted_local = 0
                      AND folder_role NOT IN ('trash', 'sent', 'drafts')
                      AND category_id = ?",
                );
                bound.push(Box::new(category_id.to_owned()));
            }
            CleanupScope::SelectedMessages => {
                let ids = req.message_ids.as_ref().ok_or_else(|| {
                    CoreError::InvalidInput(
                        "messageIds is required when scope is `selectedMessages`"
                            .to_owned(),
                    )
                })?;
                if ids.is_empty() {
                    return Err(CoreError::InvalidInput(
                        "messageIds must not be empty for `selectedMessages`"
                            .to_owned(),
                    ));
                }
                let mut deduped = BTreeSet::new();
                for raw_id in ids {
                    deduped.insert(validate_message_id(raw_id)?.to_owned());
                }
                let placeholders = vec!["?"; deduped.len()].join(", ");
                let _ = write!(sql, " AND id IN ({placeholders})");
                for id in deduped {
                    bound.push(Box::new(id));
                }
            }
        }

        match req.action {
            CleanupAction::Archive => {
                sql.push_str(" AND folder_role != 'archive'");
            }
            CleanupAction::Trash => {
                sql.push_str(" AND folder_role != 'trash'");
            }
            CleanupAction::Expunge => {}
        }

        if let Some(account_id) = req
            .account_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            sql.push_str(" AND account_id = ?");
            bound.push(Box::new(account_id.to_owned()));
        }

        if let Some(days) = req.older_than_days {
            let cutoff = now_secs.saturating_sub(
                i64::from(days).saturating_mul(SECONDS_PER_DAY),
            );
            sql.push_str(" AND received_at <= ?");
            bound.push(Box::new(cutoff));
        }

        if let Some(sender) = req
            .sender_email
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            sql.push_str(" AND LOWER(from_email) = ?");
            bound.push(Box::new(sender.to_ascii_lowercase()));
        }

        if req.unread_only == Some(true) {
            sql.push_str(" AND is_read = 0");
        } else if req.read_only == Some(true) {
            sql.push_str(" AND is_read = 1");
        }

        sql.push_str(" ORDER BY received_at ASC, id ASC");

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt
            .query_map(
                params_from_iter(bound.iter().map(AsRef::as_ref)),
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)? != 0,
                    ))
                },
            )?
            .collect::<Result<Vec<_>, _>>()?;

        let whitelist = Self::load_whitelist_entries_on_conn(&self.conn)?;

        let candidate_count = rows.len() as u32;
        let mut excluded_starred_count = 0_u32;
        let mut excluded_whitelist_count = 0_u32;
        let mut eligible_message_ids = Vec::new();
        let mut sender_counts: BTreeMap<String, u32> = BTreeMap::new();

        for (msg_id, from_email, from_domain, is_starred) in rows {
            // Priority 1: starred protection (counted before whitelist so
            // starred + whitelisted messages are never double-counted).
            if is_starred {
                excluded_starred_count =
                    excluded_starred_count.saturating_add(1);
                continue;
            }
            // Priority 2: whitelist protection.
            if is_sender_whitelisted(&whitelist, &from_email, &from_domain) {
                excluded_whitelist_count =
                    excluded_whitelist_count.saturating_add(1);
                continue;
            }
            eligible_message_ids.push(msg_id);
            let sender_key = from_email.trim().to_ascii_lowercase();
            let entry = sender_counts.entry(sender_key).or_insert(0);
            *entry = entry.saturating_add(1);
        }

        let mut top_senders: Vec<CleanupSenderCountDto> = sender_counts
            .into_iter()
            .map(|(sender_email, count)| CleanupSenderCountDto {
                sender_email,
                count,
            })
            .collect();
        top_senders.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then_with(|| a.sender_email.cmp(&b.sender_email))
        });
        top_senders.truncate(MAX_TOP_SENDERS);

        let eligible_count = eligible_message_ids.len() as u32;
        let requires_approval_queue = req.action == CleanupAction::Expunge;
        let warning = if requires_approval_queue {
            Some(
                "Permanent expunge is irreversible and requires batched approval plus OS authentication before execution."
                    .to_owned(),
            )
        } else {
            None
        };

        Ok(CleanupPlanDto {
            plan_id: format!("plan-{}", Uuid::new_v4()),
            action: req.action,
            candidate_count,
            eligible_count,
            excluded_starred_count,
            excluded_whitelist_count,
            eligible_message_ids,
            top_senders,
            requires_approval_queue,
            warning,
        })
    }
}

struct ProtectionRow {
    msg_id: String,
    account_id: String,
    remote_folder: String,
    remote_uid_i64: i64,
    remote_uid_valid: bool,
    from_email: String,
    from_domain: String,
    is_starred: bool,
    folder_role: String,
}

/// Defense-in-depth per-message `CleanupGuard` protection verification executed
/// inside transactions prior to local cleanup mutation or `approval_queue`
/// enqueueing/execution.
pub(crate) fn evaluate_message_protections_tx(
    tx: &rusqlite::Transaction<'_>,
    message_ids: &[String],
    action: CleanupAction,
) -> Result<Vec<MessageProtectionCheck>, CoreError> {
    let whitelist = Storage::load_whitelist_entries_on_conn(tx)?;
    let mut results = Vec::with_capacity(message_ids.len());

    let mut stmt = tx.prepare(
        "SELECT id, account_id, remote_folder, remote_uid, remote_uid_valid,
                from_email, from_domain, is_starred, folder_role
         FROM messages
         WHERE id = ?1",
    )?;

    for id in message_ids {
        let row: Option<ProtectionRow> = stmt
            .query_row(params![id], |r| {
                Ok(ProtectionRow {
                    msg_id: r.get(0)?,
                    account_id: r.get(1)?,
                    remote_folder: r.get(2)?,
                    remote_uid_i64: r.get(3)?,
                    remote_uid_valid: r.get::<_, i64>(4)? != 0,
                    from_email: r.get(5)?,
                    from_domain: r.get(6)?,
                    is_starred: r.get::<_, i64>(7)? != 0,
                    folder_role: r.get(8)?,
                })
            })
            .optional()?;

        let Some(ProtectionRow {
            msg_id,
            account_id,
            remote_folder,
            remote_uid_i64,
            remote_uid_valid,
            from_email,
            from_domain,
            is_starred,
            folder_role,
        }) = row
        else {
            results.push(MessageProtectionCheck::NotFoundOrExpunged {
                message_id: id.clone(),
            });
            continue;
        };

        if folder_role == "expunged" {
            results.push(MessageProtectionCheck::NotFoundOrExpunged {
                message_id: msg_id,
            });
            continue;
        }
        if (action == CleanupAction::Archive && folder_role == "archive")
            || (action == CleanupAction::Trash && folder_role == "trash")
        {
            results.push(MessageProtectionCheck::AlreadyInTargetRole {
                message_id: msg_id,
                folder_role,
            });
            continue;
        }
        if is_starred {
            results.push(MessageProtectionCheck::ProtectedStarred {
                message_id: msg_id,
            });
            continue;
        }
        if is_sender_whitelisted(&whitelist, &from_email, &from_domain) {
            results.push(MessageProtectionCheck::ProtectedWhitelist {
                message_id: msg_id,
                from_email,
            });
            continue;
        }
        let remote_uid = u32::try_from(remote_uid_i64).unwrap_or(0);
        results.push(MessageProtectionCheck::Eligible {
            message_id: msg_id,
            account_id,
            remote_folder,
            remote_uid,
            remote_uid_valid,
            from_email,
            from_domain,
            folder_role,
        });
    }

    Ok(results)
}
