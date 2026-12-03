//! Mail account persistence operations.

use rusqlite::params;

use super::{Storage, parse_db_enum};
use crate::domain::SyncStatus;
use crate::dto::{AccountSummaryDto, NewAccount};
use crate::error::CoreError;

impl Storage {
    /// Insert a mail account record.
    pub fn insert_account(
        &self,
        account: &NewAccount,
    ) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO accounts (
                id, email, display_name, provider_id, auth_mode,
                credential_ref, imap_host, imap_port, smtp_host, smtp_port,
                sync_status, last_sync_at, created_at, updated_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13
            )",
            params![
                account.id,
                account.email,
                account.display_name,
                account.provider_id,
                account.auth_mode.as_str(),
                account.credential_ref,
                account.imap_host,
                i64::from(account.imap_port),
                account.smtp_host,
                i64::from(account.smtp_port),
                account.sync_status.as_str(),
                account.last_sync_at,
                account.created_at,
            ],
        )?;
        Ok(())
    }

    /// List account summaries with derived unread counts and zero credential
    /// fields.
    pub fn list_accounts(&self) -> Result<Vec<AccountSummaryDto>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT
                a.id,
                a.email,
                a.display_name,
                a.provider_id,
                a.sync_status,
                COALESCE(SUM(CASE
                    WHEN m.id IS NOT NULL
                         AND m.is_read = 0
                         AND m.is_deleted_local = 0
                    THEN 1 ELSE 0 END), 0) AS unread_count,
                a.last_sync_at
             FROM accounts a
             LEFT JOIN messages m ON m.account_id = a.id
             GROUP BY a.id
             ORDER BY a.created_at ASC, a.email ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let sync_raw: String = row.get(4)?;
            let unread_i64: i64 = row.get(5)?;
            Ok(AccountSummaryDto {
                id: row.get(0)?,
                email: row.get(1)?,
                display_name: row.get(2)?,
                provider_id: row.get(3)?,
                sync_status: parse_db_enum(4, &sync_raw, SyncStatus::from_db)?,
                unread_count: unread_i64.max(0) as u32,
                last_sync_at: row.get(6)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Count active configured accounts.
    pub fn count_accounts(&self) -> Result<u32, CoreError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM accounts",
            [],
            |row| row.get(0),
        )?;
        Ok(count.max(0) as u32)
    }
}
