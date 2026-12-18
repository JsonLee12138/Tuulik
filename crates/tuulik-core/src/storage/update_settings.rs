//! Singleton `SQLite` persistence for desktop self-update preferences.

use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use super::Storage;
use crate::dto::{SaveUpdateSettingsRequest, UpdateSettingsDto};
use crate::error::CoreError;

const DEFAULT_AUTO_CHECK: bool = true;
const DEFAULT_INCLUDE_BETA: bool = false;

impl Storage {
    /// Load persisted [`UpdateSettingsDto`], lazily seeding row 1 with a
    /// persistent random `client_id` on first access.
    pub fn get_update_settings(
        &mut self,
        now_secs: i64,
    ) -> Result<UpdateSettingsDto, CoreError> {
        if let Some(existing) = self.read_update_settings_row()? {
            return Ok(existing);
        }

        let client_id = Uuid::new_v4().to_string();
        self.conn.execute(
            "INSERT OR IGNORE INTO update_settings (
                id, auto_check, include_beta, skipped_version,
                last_checked_at_secs, client_id, updated_at
            ) VALUES (1, ?1, ?2, NULL, NULL, ?3, ?4)",
            params![
                i64::from(DEFAULT_AUTO_CHECK),
                i64::from(DEFAULT_INCLUDE_BETA),
                client_id,
                now_secs,
            ],
        )?;

        self.read_update_settings_row()?.ok_or_else(|| {
            CoreError::Adapter("update_settings seed missing".into())
        })
    }

    /// Partially update [`UpdateSettingsDto`], preserving `client_id` and
    /// any omitted preference fields.
    pub fn save_update_settings(
        &mut self,
        req: &SaveUpdateSettingsRequest,
        now_secs: i64,
    ) -> Result<UpdateSettingsDto, CoreError> {
        let current = self.get_update_settings(now_secs)?;
        let auto_check = req.auto_check.unwrap_or(current.auto_check);
        let include_beta = req.include_beta.unwrap_or(current.include_beta);
        let skipped_version = if req.clear_skipped_version.unwrap_or(false) {
            None
        } else if let Some(ref version) = req.skipped_version {
            let trimmed = version.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            }
        } else {
            current.skipped_version
        };
        let last_checked_at_secs =
            req.last_checked_at_secs.or(current.last_checked_at_secs);
        let last_checked_i64 =
            last_checked_at_secs.map(|v| i64::try_from(v).unwrap_or(i64::MAX));

        self.conn.execute(
            "UPDATE update_settings
             SET auto_check = ?1,
                 include_beta = ?2,
                 skipped_version = ?3,
                 last_checked_at_secs = ?4,
                 updated_at = ?5
             WHERE id = 1",
            params![
                i64::from(auto_check),
                i64::from(include_beta),
                skipped_version,
                last_checked_i64,
                now_secs,
            ],
        )?;

        Ok(UpdateSettingsDto {
            auto_check,
            include_beta,
            skipped_version,
            last_checked_at_secs,
            client_id: current.client_id,
        })
    }

    fn read_update_settings_row(
        &self,
    ) -> Result<Option<UpdateSettingsDto>, CoreError> {
        self.conn
            .query_row(
                "SELECT auto_check, include_beta, skipped_version,
                        last_checked_at_secs, client_id
                 FROM update_settings
                 WHERE id = 1",
                [],
                |row| {
                    let auto_check_i64: i64 = row.get(0)?;
                    let include_beta_i64: i64 = row.get(1)?;
                    let skipped_version: Option<String> = row.get(2)?;
                    let last_checked_raw: Option<i64> = row.get(3)?;
                    let client_id: String = row.get(4)?;
                    let last_checked_at_secs =
                        last_checked_raw.and_then(|v| u64::try_from(v).ok());
                    Ok(UpdateSettingsDto {
                        auto_check: auto_check_i64 != 0,
                        include_beta: include_beta_i64 != 0,
                        skipped_version,
                        last_checked_at_secs,
                        client_id,
                    })
                },
            )
            .optional()
            .map_err(CoreError::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_v20_migrates_from_v19_and_persists_update_settings() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db_path = dir.path().join("tuulik.db");

        {
            let v19 =
                Storage::open_up_to_version(&db_path, 19).expect("open v19");
            assert_eq!(v19.schema_version().expect("version"), 19);
        }

        let mut storage = Storage::open(&db_path).expect("migrate to v20");
        assert_eq!(storage.schema_version().expect("version"), 20);
        assert!(
            storage
                .list_table_names()
                .expect("tables")
                .contains(&"update_settings".to_owned())
        );

        let initial = storage.get_update_settings(1_700_000_000).expect("seed");
        assert!(initial.auto_check);
        assert!(!initial.include_beta);
        assert_eq!(initial.skipped_version, None);
        assert_eq!(initial.last_checked_at_secs, None);
        assert!(!initial.client_id.is_empty());

        let saved = storage
            .save_update_settings(
                &SaveUpdateSettingsRequest {
                    auto_check: Some(false),
                    include_beta: Some(true),
                    skipped_version: Some("1.3.0-beta.1".to_owned()),
                    clear_skipped_version: None,
                    last_checked_at_secs: Some(1_700_000_123),
                },
                1_700_000_123,
            )
            .expect("save");
        assert!(!saved.auto_check);
        assert!(saved.include_beta);
        assert_eq!(saved.skipped_version.as_deref(), Some("1.3.0-beta.1"));
        assert_eq!(saved.last_checked_at_secs, Some(1_700_000_123));
        assert_eq!(saved.client_id, initial.client_id);

        let cleared = storage
            .save_update_settings(
                &SaveUpdateSettingsRequest {
                    clear_skipped_version: Some(true),
                    ..SaveUpdateSettingsRequest::default()
                },
                1_700_000_200,
            )
            .expect("clear skipped");
        assert_eq!(cleared.skipped_version, None);
        assert!(cleared.include_beta);
        assert!(!cleared.auto_check);
    }
}
