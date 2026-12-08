//! `SQLite` (`rusqlite` bundled + FTS5) schema migrations and repository layer.
//!
//! Covers all 10 Tuulik core tables plus `credential_metadata`,
//! `sync_checkpoints`, and the `messages_fts` trigram virtual table for fast
//! Chinese/English substring search.

mod accounts;
mod analytics;
mod approvals;
mod categories;
mod config;
mod credentials;
mod drafts;
mod messages;
mod outbound_replies;
mod schema;
pub mod search;
mod triage;

use std::path::Path;

use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};

pub use self::accounts::{
    AccountSyncRecord, MailEventRecord, SyncCheckpointRecord,
    sanitize_account_error_message, sanitize_account_sync_error_for_display,
};
pub use self::analytics::AiWindowStats;
pub use self::approvals::ApprovalRecord;
pub(crate) use self::approvals::get_approval_policy_on_conn;
pub(crate) use self::categories::{
    apply_category_delete_tx, apply_category_update_tx,
    resolve_fallback_category_tx,
};
pub use self::credentials::CredentialMetadataRecord;
#[cfg(test)]
pub(crate) use self::messages::build_list_messages_query_sql;
pub use self::messages::{
    AttachmentFetchContext, StoredMessageHtml, build_sanitized_html_url,
};
pub use self::outbound_replies::{
    FinalizeQuickReplyInput, LOCAL_SENT_REMOTE_FOLDER, MAX_QUICK_REPLY_CHARS,
    PrepareQuickReplyOutcome, PreparedQuickReply,
};
pub use self::search::{build_safe_fts5_match_query, escape_sql_like};
use crate::error::CoreError;

/// Cross-platform `SQLite` + FTS5 repository for Tuulik.
pub struct Storage {
    pub(crate) conn: Connection,
}

impl std::fmt::Debug for Storage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Storage").finish_non_exhaustive()
    }
}

impl Storage {
    /// Open or create a file-backed `SQLite` database and run idempotent
    /// migrations.
    pub fn open(path: &Path) -> Result<Self, CoreError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    /// Open an existing file-backed `SQLite` database strictly read-only
    /// (`SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`) without creating
    /// directories, creating a database file, or running schema migrations.
    pub fn open_read_only(path: &Path) -> Result<Self, CoreError> {
        if !path.is_file() {
            return Err(CoreError::StorageNotInitialized(format!(
                "database `{}` does not exist",
                path.display()
            )));
        }
        let flags =
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(path, flags)?;
        conn.execute_batch(
            "PRAGMA query_only = ON;
             PRAGMA busy_timeout = 5000;
             PRAGMA temp_store = MEMORY;",
        )?;
        let has_migrations: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE type = 'table' AND name = 'schema_migrations'",
            [],
            |r| r.get(0),
        )?;
        if has_migrations == 0 {
            return Err(CoreError::StorageNotInitialized(format!(
                "database `{}` has no initialized schema",
                path.display()
            )));
        }
        Ok(Self { conn })
    }

    /// Open an existing file-backed `SQLite` database for read-write access
    /// without creating missing directories or database files, running
    /// idempotent schema migrations if needed.
    pub fn open_existing(path: &Path) -> Result<Self, CoreError> {
        if !path.is_file() {
            return Err(CoreError::StorageNotInitialized(format!(
                "database `{}` does not exist",
                path.display()
            )));
        }
        let flags =
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(path, flags)?;
        Self::init(conn)
    }

    /// Open an isolated in-memory `SQLite` database with full schema and seeds.
    pub fn open_in_memory() -> Result<Self, CoreError> {
        let conn = Connection::open_in_memory()?;
        Self::init(conn)
    }

    /// Begin a `BEGIN IMMEDIATE` write transaction so concurrent multi-process
    /// writers serialize cleanly at transaction start under `busy_timeout`.
    pub(crate) fn immediate_tx(
        &mut self,
    ) -> Result<Transaction<'_>, CoreError> {
        self.conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(CoreError::from)
    }

    fn init(conn: Connection) -> Result<Self, CoreError> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;
             PRAGMA temp_store = MEMORY;",
        )?;

        let mut storage = Self { conn };
        storage.migrate()?;
        Ok(storage)
    }

    #[cfg(test)]
    pub(crate) fn execute_raw_sql(&self, sql: &str) -> Result<(), CoreError> {
        self.conn.execute_batch(sql)?;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn query_analysis_urgencies(
        &self,
        message_id: &str,
    ) -> Result<(String, Option<String>), CoreError> {
        let row = self.conn.query_row(
            "SELECT predicted_urgency, corrected_urgency
             FROM analysis_records
             WHERE message_id = ?1
             ORDER BY created_at DESC
             LIMIT 1",
            rusqlite::params![message_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(row)
    }
}

pub(crate) fn parse_db_enum<T>(
    col_idx: usize,
    raw: &str,
    parser: fn(&str) -> Option<T>,
) -> rusqlite::Result<T> {
    parser(raw).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            col_idx,
            rusqlite::types::Type::Text,
            format!("unrecognized database enum value `{raw}`").into(),
        )
    })
}

/// Lossy RFC 3501 §5.1.3 Modified UTF-7 decoder for IMAP folder name matching
/// inside `tuulik-core` without introducing a crate dependency on `tuulik-mail`.
pub(super) fn decode_imap_mutf7_lossy(raw: &str) -> String {
    fn decode_mod_b64(slice: &[u8]) -> Option<Vec<u16>> {
        let mut out_bytes = Vec::new();
        let mut acc = 0_u32;
        let mut bits = 0_u8;
        for &b in slice {
            let val = match b {
                b'A'..=b'Z' => u32::from(b - b'A'),
                b'a'..=b'z' => u32::from(b - b'a') + 26,
                b'0'..=b'9' => u32::from(b - b'0') + 52,
                b'+' => 62,
                b',' => 63,
                _ => return None,
            };
            acc = (acc << 6) | val;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out_bytes.push(((acc >> bits) & 0xFF) as u8);
            }
        }
        if out_bytes.is_empty() || out_bytes.len() % 2 != 0 {
            return None;
        }
        Some(
            out_bytes
                .chunks_exact(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect(),
        )
    }

    if !raw.contains('&') {
        return raw.to_owned();
    }
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0_usize;
    while i < bytes.len() {
        if bytes[i] != b'&' {
            let start = i;
            while i < bytes.len() && bytes[i] != b'&' {
                i += 1;
            }
            out.push_str(&String::from_utf8_lossy(&bytes[start..i]));
            continue;
        }
        let Some(rel_end) = bytes[i + 1..].iter().position(|&b| b == b'-')
        else {
            out.push_str(&String::from_utf8_lossy(&bytes[i..]));
            break;
        };
        let end = i + 1 + rel_end;
        if end == i + 1 {
            out.push('&');
        } else if let Some(units) = decode_mod_b64(&bytes[i + 1..end]) {
            out.push_str(&String::from_utf16_lossy(&units));
        } else {
            out.push_str(&String::from_utf8_lossy(&bytes[i..=end]));
        }
        i = end + 1;
    }
    out
}
