//! `SQLite` (`rusqlite` bundled + FTS5) schema migrations and repository layer.
//!
//! Covers all 10 Tuulik core tables plus `credential_metadata`,
//! `sync_checkpoints`, and the `messages_fts` trigram virtual table for fast
//! Chinese/English substring search.

mod accounts;
mod analytics;
mod approvals;
mod assistant;
mod categories;
mod config;
mod credentials;
mod drafts;
mod messages;
mod outbound_replies;
mod schema;
pub mod search;
mod translations;
mod triage;
mod update_settings;

use std::path::Path;

use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};

pub use self::accounts::{
    AccountSyncRecord, MailEventRecord, SyncCheckpointRecord,
    sanitize_account_error_message, sanitize_account_sync_error_for_display,
};
pub use self::analytics::AiWindowStats;
pub use self::approvals::ApprovalRecord;
pub(crate) use self::approvals::get_approval_policy_on_conn;
pub(crate) use self::assistant::mark_assistant_surface_undone_by_token_tx;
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
pub use self::translations::SaveMessageTranslationRecord;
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

    #[cfg(test)]
    pub(crate) fn open_up_to_version(
        path: &Path,
        max_version: i64,
    ) -> Result<Self, CoreError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        Self::init_with_max_version(conn, max_version)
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
        Self::init_with_max_version(conn, i64::MAX)
    }

    fn init_with_max_version(
        conn: Connection,
        max_version: i64,
    ) -> Result<Self, CoreError> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;
             PRAGMA temp_store = MEMORY;",
        )?;

        let mut storage = Self { conn };
        storage.migrate_up_to(max_version)?;
        Ok(storage)
    }

    /// Inspect an existing `SQLite` database file (including pending WAL frames)
    /// without running migrations, returning `true` when any user-owned core
    /// table contains at least one row.
    pub fn has_user_data(path: &Path) -> Result<bool, CoreError> {
        const USER_TABLES: &[&str] = &[
            "accounts",
            "messages",
            "credential_metadata",
            "rules",
            "compose_drafts",
        ];

        let meta = match std::fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(false);
            }
            Err(err) => return Err(CoreError::Io(err)),
        };
        if meta.file_type().is_symlink() {
            return Err(CoreError::InvalidInput(format!(
                "refusing symlink database path `{}`",
                path.display()
            )));
        }
        if !meta.file_type().is_file() {
            return Ok(false);
        }

        let conn = open_existing_for_inspection(path)?;
        conn.execute_batch("PRAGMA busy_timeout = 5000;")?;

        for table in USER_TABLES {
            let table_exists: i64 = conn.query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM sqlite_master
                    WHERE type = 'table' AND name = ?1
                )",
                [table],
                |r| r.get(0),
            )?;
            if table_exists == 0 {
                continue;
            }
            let sql = format!("SELECT EXISTS(SELECT 1 FROM {table} LIMIT 1)");
            let has_rows: i64 = conn.query_row(&sql, [], |r| r.get(0))?;
            if has_rows != 0 {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Export a self-contained, WAL-consistent copy of `src` to `dst` using
    /// `SQLite` `VACUUM INTO` without mutating `src`.
    pub fn export_consistent_copy(
        src: &Path,
        dst: &Path,
    ) -> Result<(), CoreError> {
        let src_meta = std::fs::symlink_metadata(src)?;
        if src_meta.file_type().is_symlink() || !src_meta.file_type().is_file()
        {
            return Err(CoreError::InvalidInput(format!(
                "refusing non-regular or symlink source database `{}`",
                src.display()
            )));
        }
        if let Ok(dst_meta) = std::fs::symlink_metadata(dst) {
            if dst_meta.file_type().is_symlink() {
                return Err(CoreError::InvalidInput(format!(
                    "refusing symlink destination database `{}`",
                    dst.display()
                )));
            }
            if dst_meta.file_type().is_file() {
                std::fs::remove_file(dst)?;
            }
        }
        if let Some(parent) = dst.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }

        let dst_str = dst.to_str().ok_or_else(|| {
            CoreError::InvalidInput(
                "non-UTF-8 SQLite backup destination path".to_owned(),
            )
        })?;
        let conn = open_existing_for_inspection(src)?;
        conn.execute_batch("PRAGMA busy_timeout = 5000;")?;
        conn.execute("VACUUM INTO ?1", [dst_str])?;
        drop(conn);
        Ok(())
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

pub(crate) fn open_existing_for_inspection(
    path: &Path,
) -> Result<Connection, CoreError> {
    let rw_flags =
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    if let Ok(conn) = Connection::open_with_flags(path, rw_flags) {
        Ok(conn)
    } else {
        let ro_flags =
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        Connection::open_with_flags(path, ro_flags).map_err(CoreError::from)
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
                .filter_map(|c| match c {
                    &[hi, lo] => Some(u16::from_be_bytes([hi, lo])),
                    _ => None,
                })
                .collect(),
        )
    }

    if !raw.contains('&') {
        return raw.to_owned();
    }
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0_usize;
    while let Some(&b) = bytes.get(i) {
        if b != b'&' {
            let start = i;
            while let Some(&cur) = bytes.get(i) {
                if cur == b'&' {
                    break;
                }
                i += 1;
            }
            if let Some(chunk) = bytes.get(start..i) {
                out.push_str(&String::from_utf8_lossy(chunk));
            }
            continue;
        }
        let Some(after_amp) = bytes.get(i + 1..) else {
            break;
        };
        let Some(rel_end) = after_amp.iter().position(|&ch| ch == b'-') else {
            if let Some(tail) = bytes.get(i..) {
                out.push_str(&String::from_utf8_lossy(tail));
            }
            break;
        };
        let end = i + 1 + rel_end;
        if end == i + 1 {
            out.push('&');
        } else if let Some(encoded) = bytes.get(i + 1..end)
            && let Some(units) = decode_mod_b64(encoded)
        {
            out.push_str(&String::from_utf16_lossy(&units));
        } else if let Some(raw_seq) = bytes.get(i..=end) {
            out.push_str(&String::from_utf8_lossy(raw_seq));
        }
        i = end + 1;
    }
    out
}
