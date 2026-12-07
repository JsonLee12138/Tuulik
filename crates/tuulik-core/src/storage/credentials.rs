//! Sanitized credential metadata persistence operations.

use rusqlite::{OptionalExtension, params};

use super::{Storage, parse_db_enum};
use crate::domain::CredentialKind;
use crate::dto::NewAuditLog;
use crate::error::CoreError;

/// Persisted non-secret credential metadata row in `SQLite`.
///
/// Plaintext secrets are strictly stored in [`crate::LazyCredentialStore`];
/// this record holds only sanitized display metadata and the encrypted ref.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CredentialMetadataRecord {
    pub id: String,
    pub label: String,
    pub kind: CredentialKind,
    pub account_or_provider: String,
    pub service_namespace: String,
    pub credential_ref: String,
    pub masked_preview: Option<String>,
    pub updated_at: String,
    pub created_at: String,
}

impl Storage {
    /// Fetch a single sanitized credential metadata record by `id`.
    pub fn get_credential_metadata(
        &self,
        id: &str,
    ) -> Result<Option<CredentialMetadataRecord>, CoreError> {
        self.conn
            .query_row(
                "SELECT id, label, kind, account_or_provider,
                        service_namespace, credential_ref, masked_preview,
                        updated_at, created_at
                 FROM credential_metadata
                 WHERE id = ?1",
                params![id],
                |row| {
                    let kind_raw: String = row.get(2)?;
                    Ok(CredentialMetadataRecord {
                        id: row.get(0)?,
                        label: row.get(1)?,
                        kind: parse_db_enum(
                            2,
                            &kind_raw,
                            CredentialKind::from_db,
                        )?,
                        account_or_provider: row.get(3)?,
                        service_namespace: row.get(4)?,
                        credential_ref: row.get(5)?,
                        masked_preview: row.get(6)?,
                        updated_at: row.get(7)?,
                        created_at: row.get(8)?,
                    })
                },
            )
            .optional()
            .map_err(CoreError::from)
    }

    /// List all sanitized credential metadata rows ordered by most recently
    /// updated.
    pub fn list_credential_metadata(
        &self,
    ) -> Result<Vec<CredentialMetadataRecord>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, label, kind, account_or_provider, service_namespace,
                    credential_ref, masked_preview, updated_at, created_at
             FROM credential_metadata
             ORDER BY updated_at DESC, id ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let kind_raw: String = row.get(2)?;
            Ok(CredentialMetadataRecord {
                id: row.get(0)?,
                label: row.get(1)?,
                kind: parse_db_enum(2, &kind_raw, CredentialKind::from_db)?,
                account_or_provider: row.get(3)?,
                service_namespace: row.get(4)?,
                credential_ref: row.get(5)?,
                masked_preview: row.get(6)?,
                updated_at: row.get(7)?,
                created_at: row.get(8)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Atomically upsert sanitized credential metadata and write its audit log
    /// inside a single `SQLite` transaction.
    pub fn upsert_credential_metadata_with_audit(
        &mut self,
        record: &CredentialMetadataRecord,
        audit: &NewAuditLog,
    ) -> Result<(), CoreError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO credential_metadata (
                id, label, kind, account_or_provider, service_namespace,
                credential_ref, masked_preview, updated_at, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
            ON CONFLICT(id) DO UPDATE SET
                label = excluded.label,
                kind = excluded.kind,
                account_or_provider = excluded.account_or_provider,
                service_namespace = excluded.service_namespace,
                credential_ref = excluded.credential_ref,
                masked_preview = excluded.masked_preview,
                updated_at = excluded.updated_at",
            params![
                record.id,
                record.label,
                record.kind.as_str(),
                record.account_or_provider,
                record.service_namespace,
                record.credential_ref,
                record.masked_preview,
                record.updated_at,
                record.created_at,
            ],
        )?;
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

    /// Atomically delete credential metadata (if present) and append an audit
    /// log entry whose `affected_count` and `deleted` fields reflect the exact
    /// outcome of both `LazyCredentialStore` (`removed_secret`) and `SQLite`.
    pub fn delete_credential_metadata_with_audit(
        &mut self,
        id: &str,
        removed_secret: bool,
        audit_id: &str,
        actor: &str,
        created_at: i64,
    ) -> Result<bool, CoreError> {
        let tx = self.conn.transaction()?;
        let affected = tx.execute(
            "DELETE FROM credential_metadata WHERE id = ?1",
            params![id],
        )?;
        let deleted = affected > 0 || removed_secret;
        let detail_json = serde_json::json!({
            "credentialId": id,
            "deleted": deleted,
        })
        .to_string();
        tx.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
            ) VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6)",
            params![
                audit_id,
                actor,
                "credential.delete",
                i64::from(u32::from(deleted)),
                detail_json,
                created_at,
            ],
        )?;
        tx.commit()?;
        Ok(deleted)
    }
}
