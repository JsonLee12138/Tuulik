//! Mail account and sync-checkpoint persistence operations.

use rusqlite::{OptionalExtension, params};

use super::credentials::CredentialMetadataRecord;
use super::{Storage, parse_db_enum};
use crate::domain::{AuthMode, FolderRole, SyncStatus};
use crate::dto::{
    AccountSummaryDto, FolderSyncStateDto, NewAccount, NewAuditLog,
};
use crate::error::CoreError;

/// Internal account record including server connection metadata (never
/// plaintext secrets).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountSyncRecord {
    pub id: String,
    pub email: String,
    pub display_name: String,
    pub provider_id: String,
    pub auth_mode: AuthMode,
    pub credential_ref: String,
    pub imap_host: String,
    pub imap_port: u16,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub max_concurrency: u8,
    pub sync_status: SyncStatus,
    pub last_sync_at: Option<String>,
}

/// Persisted incremental sync checkpoint for `(account_id, folder)`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncCheckpointRecord {
    pub account_id: String,
    pub folder: String,
    pub uid_validity: Option<u32>,
    pub highest_modseq: Option<u64>,
    pub last_seen_uid: u32,
    pub updated_at: i64,
    pub initial_sync_completed: bool,
    pub backfill_oldest_uid: Option<u32>,
    pub backfill_target_uid: Option<u32>,
}

/// Persisted mail arrival / sync notification event for Phase 3 notification
/// engine consumption.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailEventRecord {
    pub id: String,
    pub account_id: String,
    pub folder: String,
    pub event_type: String,
    pub new_count: u32,
    pub expunged_count: u32,
    pub payload_json: String,
    pub created_at: i64,
    pub consumed_at: Option<i64>,
}

impl Storage {
    /// Check whether an account with the same normalized `(email, provider_id,
    /// imap_host)` identity already exists, optionally excluding
    /// `exclude_account_id`.
    pub fn account_identity_exists(
        &self,
        email: &str,
        provider_id: &str,
        imap_host: &str,
        exclude_account_id: Option<&str>,
    ) -> Result<bool, CoreError> {
        let found: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1
                 FROM accounts
                 WHERE LOWER(email) = LOWER(?1)
                   AND LOWER(provider_id) = LOWER(?2)
                   AND LOWER(imap_host) = LOWER(?3)
                   AND (?4 IS NULL OR id != ?4)
                 LIMIT 1",
                params![email, provider_id, imap_host, exclude_account_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    /// Insert a mail account record.
    pub fn insert_account(
        &self,
        account: &NewAccount,
    ) -> Result<(), CoreError> {
        self.conn
            .execute(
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
            )
            .map_err(|err| {
                map_account_write_error(
                    err,
                    &account.email,
                    &account.provider_id,
                    &account.imap_host,
                )
            })?;
        Ok(())
    }

    /// Atomically insert a mail account, upsert its sanitized credential
    /// metadata, and record both audit log entries inside one `SQLite`
    /// transaction.
    pub fn create_account_with_credential_and_audits(
        &mut self,
        account: &NewAccount,
        max_concurrency: u8,
        account_audit: &NewAuditLog,
        cred_meta: &CredentialMetadataRecord,
        cred_audit: &NewAuditLog,
    ) -> Result<(), CoreError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO accounts (
                id, email, display_name, provider_id, auth_mode,
                credential_ref, imap_host, imap_port, smtp_host, smtp_port,
                max_concurrency, sync_status, last_sync_at, created_at,
                updated_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                ?14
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
                i64::from(max_concurrency.max(1)),
                account.sync_status.as_str(),
                account.last_sync_at,
                account.created_at,
            ],
        )
        .map_err(|err| {
            map_account_write_error(
                err,
                &account.email,
                &account.provider_id,
                &account.imap_host,
            )
        })?;
        tx.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                account_audit.id,
                account_audit.actor,
                account_audit.action,
                i64::from(account_audit.affected_count),
                i32::from(account_audit.os_auth_verified),
                account_audit.detail_json,
                account_audit.created_at,
            ],
        )?;
        tx.execute(
            "INSERT INTO credential_metadata (
                id, label, kind, account_or_provider, service_namespace,
                credential_ref, updated_at, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
            ON CONFLICT(id) DO UPDATE SET
                label = excluded.label,
                kind = excluded.kind,
                account_or_provider = excluded.account_or_provider,
                service_namespace = excluded.service_namespace,
                credential_ref = excluded.credential_ref,
                updated_at = excluded.updated_at",
            params![
                cred_meta.id,
                cred_meta.label,
                cred_meta.kind.as_str(),
                cred_meta.account_or_provider,
                cred_meta.service_namespace,
                cred_meta.credential_ref,
                cred_meta.updated_at,
                cred_meta.created_at,
            ],
        )?;
        tx.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                cred_audit.id,
                cred_audit.actor,
                cred_audit.action,
                i64::from(cred_audit.affected_count),
                i32::from(cred_audit.os_auth_verified),
                cred_audit.detail_json,
                cred_audit.created_at,
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Atomically insert a mail account record alongside its audit log entry.
    pub fn insert_account_with_audit(
        &mut self,
        account: &NewAccount,
        max_concurrency: u8,
        audit: &NewAuditLog,
    ) -> Result<(), CoreError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO accounts (
                id, email, display_name, provider_id, auth_mode,
                credential_ref, imap_host, imap_port, smtp_host, smtp_port,
                max_concurrency, sync_status, last_sync_at, created_at,
                updated_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                ?14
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
                i64::from(max_concurrency.max(1)),
                account.sync_status.as_str(),
                account.last_sync_at,
                account.created_at,
            ],
        )
        .map_err(|err| {
            map_account_write_error(
                err,
                &account.email,
                &account.provider_id,
                &account.imap_host,
            )
        })?;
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

    /// Fetch a single sanitized [`AccountSummaryDto`] by `account_id`.
    pub fn get_account_summary(
        &self,
        account_id: &str,
    ) -> Result<Option<AccountSummaryDto>, CoreError> {
        self.conn
            .query_row(
                "SELECT
                    a.id,
                    a.email,
                    a.display_name,
                    a.provider_id,
                    a.sync_status,
                    COALESCE(SUM(CASE
                        WHEN m.id IS NOT NULL
                             AND m.folder_role = 'inbox'
                             AND m.is_read = 0
                             AND m.is_deleted_local = 0
                        THEN 1 ELSE 0 END), 0) AS unread_count,
                    a.last_sync_at,
                    a.last_error,
                    a.auth_mode,
                    a.imap_host,
                    a.imap_port,
                    a.smtp_host,
                    a.smtp_port
                 FROM accounts a
                 LEFT JOIN messages m ON m.account_id = a.id
                 WHERE a.id = ?1
                 GROUP BY a.id",
                params![account_id],
                map_account_summary_row,
            )
            .optional()
            .map_err(CoreError::from)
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
                         AND m.folder_role = 'inbox'
                         AND m.is_read = 0
                         AND m.is_deleted_local = 0
                    THEN 1 ELSE 0 END), 0) AS unread_count,
                a.last_sync_at,
                a.last_error,
                a.auth_mode,
                a.imap_host,
                a.imap_port,
                a.smtp_host,
                a.smtp_port
             FROM accounts a
             LEFT JOIN messages m ON m.account_id = a.id
             GROUP BY a.id
             ORDER BY a.created_at ASC, a.email ASC, a.provider_id ASC, a.id ASC",
        )?;
        let rows = stmt.query_map([], map_account_summary_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// List internal sync records for all accounts or a single `account_id`.
    pub fn list_account_sync_records(
        &self,
        account_id: Option<&str>,
    ) -> Result<Vec<AccountSyncRecord>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT
                id, email, display_name, provider_id, auth_mode,
                credential_ref, imap_host, imap_port, smtp_host, smtp_port,
                max_concurrency, sync_status, last_sync_at
             FROM accounts
             WHERE (?1 IS NULL OR id = ?1)
             ORDER BY created_at ASC, email ASC",
        )?;
        let rows = stmt.query_map(params![account_id], |row| {
            let auth_raw: String = row.get(4)?;
            let imap_port_i64: i64 = row.get(7)?;
            let smtp_port_i64: i64 = row.get(9)?;
            let max_conc_i64: i64 = row.get(10)?;
            let sync_raw: String = row.get(11)?;
            Ok(AccountSyncRecord {
                id: row.get(0)?,
                email: row.get(1)?,
                display_name: row.get(2)?,
                provider_id: row.get(3)?,
                auth_mode: parse_db_enum(4, &auth_raw, AuthMode::from_db)?,
                credential_ref: row.get(5)?,
                imap_host: row.get(6)?,
                imap_port: imap_port_i64.clamp(0, i64::from(u16::MAX)) as u16,
                smtp_host: row.get(8)?,
                smtp_port: smtp_port_i64.clamp(0, i64::from(u16::MAX)) as u16,
                max_concurrency: max_conc_i64.clamp(1, i64::from(u8::MAX))
                    as u8,
                sync_status: parse_db_enum(11, &sync_raw, SyncStatus::from_db)?,
                last_sync_at: row.get(12)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Update an account's sync status, timestamp, and optional error message
    /// (sanitized before persistence).
    pub fn update_account_sync_status(
        &self,
        account_id: &str,
        status: SyncStatus,
        last_sync_at: Option<&str>,
        last_error: Option<&str>,
        updated_at: i64,
    ) -> Result<bool, CoreError> {
        let sanitized_error =
            last_error.and_then(sanitize_account_sync_error_for_display);
        let affected = self.conn.execute(
            "UPDATE accounts
             SET sync_status = ?2,
                 last_sync_at = COALESCE(?3, last_sync_at),
                 last_error = ?4,
                 updated_at = ?5
             WHERE id = ?1",
            params![
                account_id,
                status.as_str(),
                last_sync_at,
                sanitized_error.as_deref(),
                updated_at,
            ],
        )?;
        Ok(affected > 0)
    }

    /// Update an account's auth mode, optional server settings, clear prior
    /// sync errors, refresh credential metadata, and append audit records
    /// atomically when reauthorizing an expired account.
    #[expect(
        clippy::too_many_arguments,
        reason = "atomic account update keeps endpoint, credential, and audit args explicit"
    )]
    pub fn reauthorize_account_and_audit(
        &mut self,
        account_id: &str,
        auth_mode: AuthMode,
        imap_host: &str,
        imap_port: u16,
        smtp_host: &str,
        smtp_port: u16,
        cred_meta: &CredentialMetadataRecord,
        account_audit: &NewAuditLog,
        cred_audit: &NewAuditLog,
        updated_at: i64,
    ) -> Result<bool, CoreError> {
        let tx = self.conn.transaction()?;
        let affected = tx
            .execute(
                "UPDATE accounts
                 SET auth_mode = ?2,
                     imap_host = ?3,
                     imap_port = ?4,
                     smtp_host = ?5,
                     smtp_port = ?6,
                     sync_status = 'idle',
                     last_error = NULL,
                     updated_at = ?7
                 WHERE id = ?1",
                params![
                    account_id,
                    auth_mode.as_str(),
                    imap_host,
                    i64::from(imap_port),
                    smtp_host,
                    i64::from(smtp_port),
                    updated_at,
                ],
            )
            .map_err(|err| map_account_update_error(err, imap_host))?;
        if affected == 0 {
            return Ok(false);
        }
        tx.execute(
            "INSERT INTO credential_metadata (
                id, label, kind, account_or_provider, service_namespace,
                credential_ref, updated_at, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
                label = excluded.label,
                kind = excluded.kind,
                account_or_provider = excluded.account_or_provider,
                service_namespace = excluded.service_namespace,
                credential_ref = excluded.credential_ref,
                updated_at = excluded.updated_at",
            params![
                cred_meta.id,
                cred_meta.label,
                cred_meta.kind.as_str(),
                cred_meta.account_or_provider,
                cred_meta.service_namespace,
                cred_meta.credential_ref,
                cred_meta.updated_at,
                cred_meta.created_at,
            ],
        )?;
        for audit in [account_audit, cred_audit] {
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
        }
        tx.commit()?;
        Ok(true)
    }

    /// Atomically update account display name, auth mode, server endpoints,
    /// optional credential metadata, and audit logs.
    #[expect(
        clippy::too_many_arguments,
        reason = "atomic account update keeps endpoint, credential, and audit args explicit"
    )]
    pub fn update_account_and_audit(
        &mut self,
        account_id: &str,
        display_name: &str,
        auth_mode: AuthMode,
        imap_host: &str,
        imap_port: u16,
        smtp_host: &str,
        smtp_port: u16,
        cred_meta: Option<&CredentialMetadataRecord>,
        audits: &[&NewAuditLog],
        updated_at: i64,
    ) -> Result<bool, CoreError> {
        let tx = self.conn.transaction()?;
        let affected = tx
            .execute(
                "UPDATE accounts
                 SET display_name = ?2,
                     auth_mode = ?3,
                     imap_host = ?4,
                     imap_port = ?5,
                     smtp_host = ?6,
                     smtp_port = ?7,
                     sync_status = 'idle',
                     last_error = NULL,
                     updated_at = ?8
                 WHERE id = ?1",
                params![
                    account_id,
                    display_name,
                    auth_mode.as_str(),
                    imap_host,
                    i64::from(imap_port),
                    smtp_host,
                    i64::from(smtp_port),
                    updated_at,
                ],
            )
            .map_err(|err| map_account_update_error(err, imap_host))?;
        if affected == 0 {
            return Ok(false);
        }
        if let Some(meta) = cred_meta {
            tx.execute(
                "INSERT INTO credential_metadata (
                    id, label, kind, account_or_provider, service_namespace,
                    credential_ref, updated_at, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(id) DO UPDATE SET
                    label = excluded.label,
                    kind = excluded.kind,
                    account_or_provider = excluded.account_or_provider,
                    service_namespace = excluded.service_namespace,
                    credential_ref = excluded.credential_ref,
                    updated_at = excluded.updated_at",
                params![
                    meta.id,
                    meta.label,
                    meta.kind.as_str(),
                    meta.account_or_provider,
                    meta.service_namespace,
                    meta.credential_ref,
                    meta.updated_at,
                    meta.created_at,
                ],
            )?;
        }
        for audit in audits {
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
        }
        tx.commit()?;
        Ok(true)
    }

    /// Clear crash-leftover `syncing` status to `idle` on daemon startup so
    /// restarting after an unclean exit never leaves ghosts in the UI.
    pub fn recover_stale_syncing_accounts(
        &self,
        updated_at: i64,
    ) -> Result<usize, CoreError> {
        let affected = self.conn.execute(
            "UPDATE accounts
             SET sync_status = 'idle',
                 updated_at = ?1
             WHERE sync_status = 'syncing'",
            params![updated_at],
        )?;
        Ok(affected)
    }

    /// Fetch persisted sync checkpoint for `(account_id, folder)`.
    pub fn get_sync_checkpoint(
        &self,
        account_id: &str,
        folder: &str,
    ) -> Result<Option<SyncCheckpointRecord>, CoreError> {
        self.conn
            .query_row(
                "SELECT account_id, folder, uid_validity, highest_modseq,
                        last_seen_uid, updated_at, initial_sync_completed,
                        backfill_oldest_uid, backfill_target_uid
                 FROM sync_checkpoints
                 WHERE account_id = ?1 AND folder = ?2",
                params![account_id, folder],
                |row| {
                    let uid_val: Option<i64> = row.get(2)?;
                    let modseq: Option<i64> = row.get(3)?;
                    let last_uid: i64 = row.get(4)?;
                    let initial_sync_completed_int: i64 = row.get(6)?;
                    let backfill_oldest: Option<i64> = row.get(7)?;
                    let backfill_target: Option<i64> = row.get(8)?;
                    Ok(SyncCheckpointRecord {
                        account_id: row.get(0)?,
                        folder: row.get(1)?,
                        uid_validity: uid_val
                            .and_then(|v| u32::try_from(v).ok()),
                        highest_modseq: modseq
                            .and_then(|v| u64::try_from(v).ok()),
                        last_seen_uid: last_uid.max(0) as u32,
                        updated_at: row.get(5)?,
                        initial_sync_completed: initial_sync_completed_int != 0,
                        backfill_oldest_uid: backfill_oldest
                            .and_then(|v| u32::try_from(v).ok()),
                        backfill_target_uid: backfill_target
                            .and_then(|v| u32::try_from(v).ok()),
                    })
                },
            )
            .optional()
            .map_err(CoreError::from)
    }

    /// Persist or update a sync checkpoint for `(account_id, folder)`.
    pub fn upsert_sync_checkpoint(
        &self,
        checkpoint: &SyncCheckpointRecord,
    ) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO sync_checkpoints (
                account_id, folder, uid_validity, highest_modseq,
                last_seen_uid, updated_at, initial_sync_completed,
                backfill_oldest_uid, backfill_target_uid
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(account_id, folder) DO UPDATE SET
                uid_validity = excluded.uid_validity,
                highest_modseq = excluded.highest_modseq,
                last_seen_uid = excluded.last_seen_uid,
                updated_at = excluded.updated_at,
                initial_sync_completed = excluded.initial_sync_completed,
                backfill_oldest_uid = excluded.backfill_oldest_uid,
                backfill_target_uid = excluded.backfill_target_uid",
            params![
                checkpoint.account_id,
                checkpoint.folder,
                checkpoint.uid_validity.map(i64::from),
                checkpoint
                    .highest_modseq
                    .map(|v| i64::try_from(v).unwrap_or(i64::MAX)),
                i64::from(checkpoint.last_seen_uid),
                checkpoint.updated_at,
                i32::from(checkpoint.initial_sync_completed),
                checkpoint.backfill_oldest_uid.map(i64::from),
                checkpoint.backfill_target_uid.map(i64::from),
            ],
        )?;
        Ok(())
    }

    /// Delete persisted real-folder sync checkpoints (preserving
    /// `__absent__:<role>` folder sentinels) so the next sync re-fetches and
    /// re-sanitizes cached email bodies without touching messages or triage.
    pub fn clear_sync_checkpoints(
        &self,
        account_id: Option<&str>,
    ) -> Result<u64, CoreError> {
        let deleted =
            match super::messages::normalize_optional_account_id(account_id) {
                Some(acc_id) => self.conn.execute(
                    "DELETE FROM sync_checkpoints
                     WHERE account_id = ?1
                       AND folder NOT LIKE '__absent__:%'",
                    params![acc_id],
                )?,
                None => self.conn.execute(
                    "DELETE FROM sync_checkpoints
                     WHERE folder NOT LIKE '__absent__:%'",
                    [],
                )?,
            };
        Ok(u64::try_from(deleted).unwrap_or(u64::MAX))
    }

    /// Query persisted folder sync/backfill states, optionally scoped to
    /// `account_id`.
    ///
    /// Deduplicates by `(account_id, folder_role)` via `BTreeMap`, giving real
    /// remote folders strict precedence over `__absent__:<role>` sentinel rows.
    pub fn list_folder_sync_states(
        &self,
        account_id: Option<&str>,
    ) -> Result<Vec<FolderSyncStateDto>, CoreError> {
        let scoped = super::messages::normalize_optional_account_id(account_id);
        let mut stmt = self.conn.prepare(
            "SELECT account_id, folder, initial_sync_completed,
                    backfill_oldest_uid, backfill_target_uid
             FROM sync_checkpoints
             WHERE (?1 IS NULL OR account_id = ?1)
             ORDER BY account_id ASC, folder ASC",
        )?;
        let rows = stmt.query_map(params![scoped], |row| {
            let account_id: String = row.get(0)?;
            let folder: String = row.get(1)?;
            let initial_sync_completed_int: i64 = row.get(2)?;
            let backfill_oldest: Option<i64> = row.get(3)?;
            let backfill_target: Option<i64> = row.get(4)?;
            Ok((
                account_id,
                folder,
                initial_sync_completed_int != 0,
                backfill_oldest.and_then(|v| u32::try_from(v).ok()),
                backfill_target.and_then(|v| u32::try_from(v).ok()),
            ))
        })?;

        let mut merged: std::collections::BTreeMap<
            (String, &'static str),
            (bool, FolderSyncStateDto),
        > = std::collections::BTreeMap::new();
        for row in rows {
            let (
                acc_id,
                folder,
                initial_sync_completed,
                backfill_oldest_uid,
                backfill_target_uid,
            ) = row?;
            let Some(folder_role) = map_checkpoint_folder_to_role(&folder)
                .or_else(|| {
                    lookup_folder_role_in_messages(&self.conn, &acc_id, &folder)
                })
            else {
                continue;
            };
            let is_real = !folder.trim().starts_with("__absent__:");
            let has_more_remote = if is_real {
                match (backfill_oldest_uid, backfill_target_uid) {
                    (Some(oldest), Some(0)) => {
                        let _ = oldest;
                        false
                    }
                    (Some(oldest), Some(target)) => oldest > target,
                    (Some(oldest), None) => oldest > 1,
                    (None, _) => false,
                }
            } else {
                false
            };
            let key = (acc_id.clone(), folder_role.as_str());
            let dto = FolderSyncStateDto {
                account_id: acc_id,
                folder_role,
                initial_sync_completed,
                has_more_remote,
                backfill_oldest_uid,
            };
            match merged.entry(key) {
                std::collections::btree_map::Entry::Vacant(slot) => {
                    slot.insert((is_real, dto));
                }
                std::collections::btree_map::Entry::Occupied(mut slot) => {
                    let (existing_real, existing_dto) = slot.get();
                    let should_replace = (!*existing_real && is_real)
                        || (*existing_real == is_real
                            && !existing_dto.initial_sync_completed
                            && dto.initial_sync_completed);
                    if should_replace {
                        slot.insert((is_real, dto));
                    }
                }
            }
        }
        Ok(merged.into_values().map(|(_, state)| state).collect())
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

    /// Persist a structured mail arrival or sync event into `mail_events`.
    pub fn insert_mail_event(
        &self,
        event: &MailEventRecord,
    ) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO mail_events (
                id, account_id, folder, event_type, new_count,
                expunged_count, payload_json, created_at, consumed_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                event.id,
                event.account_id,
                event.folder,
                event.event_type,
                i64::from(event.new_count),
                i64::from(event.expunged_count),
                event.payload_json,
                event.created_at,
                event.consumed_at,
            ],
        )?;
        Ok(())
    }

    /// List unconsumed mail arrival events in chronological order (bounded by
    /// `limit`) for Phase 3 notification subscribers.
    pub fn list_unconsumed_mail_events(
        &self,
        limit: u32,
    ) -> Result<Vec<MailEventRecord>, CoreError> {
        let bounded = i64::from(limit.clamp(1, 500));
        let mut stmt = self.conn.prepare(
            "SELECT id, account_id, folder, event_type, new_count,
                    expunged_count, payload_json, created_at, consumed_at
             FROM mail_events
             WHERE consumed_at IS NULL
             ORDER BY created_at ASC, id ASC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![bounded], |row| {
            let new_cnt: i64 = row.get(4)?;
            let exp_cnt: i64 = row.get(5)?;
            Ok(MailEventRecord {
                id: row.get(0)?,
                account_id: row.get(1)?,
                folder: row.get(2)?,
                event_type: row.get(3)?,
                new_count: new_cnt.max(0) as u32,
                expunged_count: exp_cnt.max(0) as u32,
                payload_json: row.get(6)?,
                created_at: row.get(7)?,
                consumed_at: row.get(8)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Mark a persisted mail event as consumed by downstream notification logic.
    pub fn mark_mail_event_consumed(
        &self,
        event_id: &str,
        consumed_at: i64,
    ) -> Result<bool, CoreError> {
        let affected = self.conn.execute(
            "UPDATE mail_events SET consumed_at = ?2 WHERE id = ?1",
            params![event_id, consumed_at],
        )?;
        Ok(affected > 0)
    }

    /// Atomically delete an account, its scoped rules, archived analysis
    /// records, credential metadata, cascading messages (plus FTS5 index via
    /// trigger), sync checkpoints, mail events, outbox mutations, and write an
    /// audit log entry.
    ///
    /// Returns `Ok(Some(credential_ref))` if the account existed and was
    /// removed, or `Ok(None)` when no matching account existed.
    pub fn delete_account_with_audit(
        &mut self,
        account_id: &str,
        audit_id: &str,
        actor: &str,
        now_secs: i64,
    ) -> Result<Option<String>, CoreError> {
        let tx = self.conn.transaction()?;
        let row: Option<(String, String)> = tx
            .query_row(
                "SELECT email, credential_ref FROM accounts WHERE id = ?1",
                params![account_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((email, credential_ref)) = row else {
            return Ok(None);
        };

        tx.execute(
            "DELETE FROM rules WHERE account_scope = ?1",
            params![account_id],
        )?;
        tx.execute(
            "DELETE FROM analysis_records_archive WHERE account_id = ?1",
            params![account_id],
        )?;
        tx.execute(
            "DELETE FROM credential_metadata
             WHERE (id = ?1 AND service_namespace = ?2) OR credential_ref = ?3",
            params![
                account_id,
                crate::credentials::MAIL_CREDENTIAL_SERVICE,
                credential_ref
            ],
        )?;
        tx.execute("DELETE FROM accounts WHERE id = ?1", params![account_id])?;
        tx.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
             ) VALUES (?1, ?2, 'account.delete', 1, 0, ?3, ?4)",
            params![
                audit_id,
                actor,
                serde_json::json!({
                    "accountId": account_id,
                    "email": email,
                    "credentialRef": credential_ref,
                    "deleted": true,
                })
                .to_string(),
                now_secs,
            ],
        )?;
        tx.commit()?;
        Ok(Some(credential_ref))
    }
}

const MAX_ACCOUNT_ERROR_CHARS: usize = 512;

/// Sanitize and truncate an account sync error before persisting or surfacing
/// it through [`AccountSummaryDto`].
pub fn sanitize_account_error_message(raw: &str) -> Option<String> {
    let mut collapsed =
        String::with_capacity(raw.len().min(MAX_ACCOUNT_ERROR_CHARS));
    let mut prev_space = true;
    for ch in raw.chars() {
        if ch.is_control() || ch.is_whitespace() {
            if !prev_space {
                collapsed.push(' ');
                prev_space = true;
            }
        } else {
            collapsed.push(ch);
            prev_space = false;
        }
    }
    let trimmed = collapsed.trim();
    if trimmed.is_empty() {
        return None;
    }

    let redacted = redact_url_userinfo(&redact_sensitive_kv(trimmed));
    let final_str = truncate_chars(&redacted, MAX_ACCOUNT_ERROR_CHARS);
    (!final_str.is_empty()).then_some(final_str)
}

/// Sanitize and translate legacy or protocol-heavy account sync errors into
/// concise, user-safe Chinese for persistence and UI read paths.
///
/// Never exposes `IPC`, `TimedOut`, `io_kind`, `IMAP`, `SQLite`, `Daemon`,
/// `stage=`, or `[REDACTED]` markers.
pub fn sanitize_account_sync_error_for_display(raw: &str) -> Option<String> {
    let sanitized = sanitize_account_error_message(raw)?;
    let lower = sanitized.to_ascii_lowercase();
    let has_forbidden_marker = [
        "ipc",
        "timedout",
        "io_kind",
        "imap",
        "sqlite",
        "daemon",
        "stage=",
        "[redacted]",
    ]
    .iter()
    .any(|needle| lower.contains(needle));

    let has_cjk = sanitized
        .chars()
        .any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));

    if has_cjk && !has_forbidden_marker {
        return Some(sanitized);
    }

    let translated = if contains_any(
        &lower,
        &[
            "authentication",
            "auth expired",
            "authexpired",
            "xoauth2",
            "oauth",
            "unauthorized",
            "invalid credentials",
            "401",
            "过期",
            "失效",
            "认证",
            "授权",
        ],
    ) {
        "账号登录凭据已失效，请重新授权或更新密码"
    } else if contains_any(
        &lower,
        &["timedout", "timed out", "timeout", "超时"],
    ) {
        "连接邮箱服务器超时，请检查网络或代理设置后重试"
    } else if contains_any(
        &lower,
        &["tls", "ssl", "cert", "handshake", "证书", "加密"],
    ) {
        "安全加密连接失败，请检查网络环境或代理配置后重试"
    } else if contains_any(&lower, &["proxy", "socks", "代理"]) {
        "代理服务器连接失败，请检查代理配置后重试"
    } else if contains_any(&lower, &["sqlite", "database", "db ", "存储"]) {
        "本地邮件数据读写异常，请稍后重试"
    } else if contains_any(&lower, &["ipc", "daemon", "pipe", "socket", "服务"])
    {
        "本地同步引擎通信异常，请稍后重试"
    } else if contains_any(
        &lower,
        &[
            "rate limit",
            "too many",
            "throttle",
            "busy",
            "try again",
            "频繁",
            "限流",
        ],
    ) {
        "邮箱服务器当前繁忙或请求过多，系统将稍后自动重试"
    } else if contains_any(
        &lower,
        &[
            "connection",
            "eof",
            "refused",
            "reset",
            "unreachable",
            "dns",
            "network",
            "连接",
            "网络",
        ],
    ) {
        "邮箱服务器连接中断，请检查网络状态后重试"
    } else if contains_any(
        &lower,
        &["auth", "login", "credential", "password", "token"],
    ) {
        "账号登录凭据已失效，请重新授权或更新密码"
    } else {
        "邮箱同步遇到临时异常，请检查网络设置后重试"
    };

    Some(translated.to_owned())
}

fn contains_any(haystack_lower: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| haystack_lower.contains(needle))
}

fn redact_url_userinfo(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(scheme_pos) = rest.find("://") {
        let after_scheme = &rest[scheme_pos + 3..];
        let authority_end = after_scheme
            .find(['/', '?', '#', ' '])
            .unwrap_or(after_scheme.len());
        let authority = &after_scheme[..authority_end];
        if let Some(at_pos) = authority.rfind('@') {
            out.push_str(&rest[..scheme_pos + 3]);
            out.push_str("[REDACTED]@");
            out.push_str(&authority[at_pos + 1..]);
        } else {
            out.push_str(&rest[..scheme_pos + 3 + authority_end]);
        }
        rest = &after_scheme[authority_end..];
    }
    out.push_str(rest);
    out
}

fn redact_sensitive_kv(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let bytes = input.as_bytes();
    let lower_bytes = lower.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < bytes.len() {
        let prev_boundary = i == 0
            || bytes.get(i - 1).is_none_or(|&b| {
                !(b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            });
        if prev_boundary && let Some(lower_rest) = lower_bytes.get(i..) {
            if lower_rest.starts_with(b"bearer ") {
                out.push_str("Bearer [REDACTED]");
                i += 7;
                while bytes.get(i) == Some(&b' ') {
                    i += 1;
                }
                while let Some(&b) = bytes.get(i) {
                    if b.is_ascii_whitespace()
                        || matches!(b, b',' | b';' | b'"' | b'\'')
                    {
                        break;
                    }
                    i += 1;
                }
                continue;
            }
            if let Some(hdr) = [
                "proxy-authorization:",
                "authorization:",
                "authenticate xoauth2 ",
            ]
            .into_iter()
            .find(|p| lower_rest.starts_with(p.as_bytes()))
            {
                if let Some(slice) = input.get(i..i + hdr.len()) {
                    out.push_str(slice);
                }
                out.push_str(" [REDACTED]");
                i += hdr.len();
                while bytes.get(i) == Some(&b' ') {
                    i += 1;
                }
                while let Some(&b) = bytes.get(i) {
                    if matches!(b, b',' | b';' | b'\r' | b'\n')
                        || (hdr == "authenticate xoauth2 " && b == b' ')
                    {
                        break;
                    }
                    i += 1;
                }
                continue;
            }
            if let Some((key_end_idx, sep_idx)) = [
                "client_secret",
                "refresh_token",
                "access_token",
                "password",
                "secret",
                "token",
                "pass",
            ]
            .into_iter()
            .find_map(|k| {
                if !lower_rest.starts_with(k.as_bytes()) {
                    return None;
                }
                let mut sep_pos = i + k.len();
                if bytes
                    .get(sep_pos)
                    .is_some_and(|b| matches!(b, b'"' | b'\''))
                {
                    sep_pos += 1;
                }
                bytes
                    .get(sep_pos)
                    .is_some_and(|b| matches!(b, b'=' | b':'))
                    .then_some((i + k.len(), sep_pos))
            }) {
                let _ = key_end_idx;
                if let Some(slice) = input.get(i..=sep_idx) {
                    out.push_str(slice);
                }
                i = sep_idx + 1;
                while bytes.get(i) == Some(&b' ') {
                    out.push(' ');
                    i += 1;
                }
                if let Some(&quote @ (b'"' | b'\'')) = bytes.get(i) {
                    out.push(char::from(quote));
                    i += 1;
                    out.push_str("[REDACTED]");
                    while let Some(&b) = bytes.get(i) {
                        if b == quote {
                            out.push(char::from(quote));
                            i += 1;
                            break;
                        }
                        i += 1;
                    }
                } else {
                    out.push_str("[REDACTED]");
                    while let Some(&b) = bytes.get(i) {
                        if b.is_ascii_whitespace()
                            || matches!(
                                b,
                                b'&' | b',' | b';' | b')' | b']' | b'}'
                            )
                        {
                            break;
                        }
                        i += 1;
                    }
                }
                continue;
            }
        }
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    for (count, (idx, _)) in input.char_indices().enumerate() {
        if count == max_chars {
            let prefix = input[..idx].trim_end();
            return format!("{prefix}...");
        }
    }
    input.to_owned()
}

fn lookup_folder_role_in_messages(
    conn: &rusqlite::Connection,
    account_id: &str,
    remote_folder: &str,
) -> Option<FolderRole> {
    let role_str: Option<String> = conn
        .query_row(
            "SELECT folder_role
             FROM messages
             WHERE account_id = ?1
               AND remote_folder = ?2
               AND folder_role != 'expunged'
             ORDER BY created_at DESC
             LIMIT 1",
            params![account_id, remote_folder],
            |row| row.get(0),
        )
        .optional()
        .ok()
        .flatten();
    role_str.as_deref().and_then(FolderRole::from_db)
}

pub(crate) fn map_checkpoint_folder_to_role(
    folder: &str,
) -> Option<FolderRole> {
    let trimmed = folder.trim();
    if let Some(role_suffix) = trimmed.strip_prefix("__absent__:") {
        return FolderRole::from_db(role_suffix);
    }
    if let Some(role) = FolderRole::from_db(trimmed) {
        return Some(role);
    }
    let decoded = super::decode_imap_mutf7_lossy(trimmed);
    let decoded_trimmed = decoded.trim();
    if let Some(role) = FolderRole::from_db(decoded_trimmed) {
        return Some(role);
    }
    let leaf_raw = trimmed.rsplit(['/', '.']).next().map_or(trimmed, str::trim);
    let leaf_dec = decoded_trimmed
        .rsplit(['/', '.'])
        .next()
        .map_or(decoded_trimmed, str::trim);
    for candidate in [trimmed, leaf_raw, decoded_trimmed, leaf_dec] {
        let lower = candidate.to_ascii_lowercase();
        match lower.as_str() {
            "inbox" | "收件箱" => return Some(FolderRole::Inbox),
            "sent" | "sent items" | "sent messages" | "sent mail"
            | "[gmail]/sent mail" | "已发送" | "已发送邮件" | "发件箱" =>
            {
                return Some(FolderRole::Sent);
            }
            "draft" | "drafts" | "[gmail]/drafts" | "草稿箱" | "草稿" => {
                return Some(FolderRole::Drafts);
            }
            "trash" | "deleted" | "deleted items" | "deleted messages"
            | "bin" | "[gmail]/trash" | "papierkorb" | "corbeille"
            | "cestino" | "papelera" | "已删除" | "已删除邮件" | "垃圾箱"
            | "回收站" | "废纸篓" => {
                return Some(FolderRole::Trash);
            }
            "spam" | "junk" | "junk email" | "junk e-mail" | "bulk"
            | "bulk mail" | "[gmail]/spam" | "垃圾邮件" | "垃圾信箱"
            | "广告邮件" => return Some(FolderRole::Spam),
            "archive"
            | "all mail"
            | "[gmail]/all mail"
            | "[google mail]/all mail"
            | "alle nachrichten"
            | "tous les messages"
            | "tutti i messaggi"
            | "todos"
            | "归档"
            | "所有邮件"
            | "所有郵件" => {
                return Some(FolderRole::Archive);
            }
            _ => {}
        }
    }
    None
}

fn map_account_summary_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<AccountSummaryDto> {
    let sync_raw: String = row.get(4)?;
    let unread_i64: i64 = row.get(5)?;
    let raw_error: Option<String> = row.get(7)?;
    let auth_raw: String = row.get(8)?;
    let imap_port_i64: i64 = row.get(10)?;
    let smtp_port_i64: i64 = row.get(12)?;
    Ok(AccountSummaryDto {
        id: row.get(0)?,
        email: row.get(1)?,
        display_name: row.get(2)?,
        provider_id: row.get(3)?,
        sync_status: parse_db_enum(4, &sync_raw, SyncStatus::from_db)?,
        unread_count: unread_i64.max(0) as u32,
        last_sync_at: row.get(6)?,
        last_error: raw_error
            .as_deref()
            .and_then(sanitize_account_sync_error_for_display),
        auth_mode: AuthMode::from_db(&auth_raw),
        imap_host: Some(row.get(9)?),
        imap_port: u16::try_from(imap_port_i64).ok(),
        smtp_host: Some(row.get(11)?),
        smtp_port: u16::try_from(smtp_port_i64).ok(),
    })
}

fn is_account_identity_constraint(err: &rusqlite::Error) -> bool {
    if let rusqlite::Error::SqliteFailure(sqlite_err, Some(msg)) = err
        && sqlite_err.code == rusqlite::ErrorCode::ConstraintViolation
    {
        return msg.contains("accounts.email")
            || msg.contains("accounts.provider_id")
            || msg.contains("accounts.imap_host");
    }
    false
}

fn map_account_write_error(
    err: rusqlite::Error,
    email: &str,
    provider_id: &str,
    imap_host: &str,
) -> CoreError {
    if is_account_identity_constraint(&err) {
        return CoreError::Conflict(format!(
            "mail account `{email}` ({provider_id} / {imap_host}) already exists"
        ));
    }
    CoreError::from(err)
}

fn map_account_update_error(
    err: rusqlite::Error,
    imap_host: &str,
) -> CoreError {
    if is_account_identity_constraint(&err) {
        return CoreError::Conflict(format!(
            "another mail account already uses IMAP host `{imap_host}` for this address and provider"
        ));
    }
    CoreError::from(err)
}
