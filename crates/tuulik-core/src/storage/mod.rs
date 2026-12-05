//! `SQLite` (`rusqlite` bundled + FTS5) schema migrations and repository layer.
//!
//! Covers all 10 Tuulik core tables plus `credential_metadata`,
//! `sync_checkpoints`, and the `messages_fts` trigram virtual table for fast
//! Chinese/English substring search.

mod accounts;
mod analytics;
mod approvals;
mod config;
mod credentials;
mod messages;
mod outbound_replies;
mod schema;
pub mod search;
mod triage;

use std::path::Path;

use rusqlite::Connection;

pub use self::accounts::{
    AccountSyncRecord, MailEventRecord, SyncCheckpointRecord,
    sanitize_account_error_message, sanitize_account_sync_error_for_display,
};
pub use self::analytics::AiWindowStats;
pub use self::approvals::ApprovalRecord;
pub use self::credentials::CredentialMetadataRecord;
#[cfg(test)]
pub(crate) use self::messages::build_list_messages_query_sql;
pub use self::messages::{StoredMessageHtml, build_sanitized_html_url};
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

    /// Open an isolated in-memory `SQLite` database with full schema and seeds.
    pub fn open_in_memory() -> Result<Self, CoreError> {
        let conn = Connection::open_in_memory()?;
        Self::init(conn)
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

pub(super) fn parse_db_enum<T>(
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
