//! `SQLite` DAO for `message_translations` cache.

use rusqlite::{OptionalExtension, params};

use super::Storage;
use crate::dto::MessageTranslationDto;
use crate::error::CoreError;

/// Row input for persisting a translated email into `message_translations`.
#[derive(Clone, Debug)]
pub struct SaveMessageTranslationRecord<'a> {
    pub message_id: &'a str,
    pub target_lang: &'a str,
    pub source_hash: &'a str,
    pub translated_subject: &'a str,
    pub translated_body_text: &'a str,
    pub translated_html_sanitized: Option<&'a str>,
    pub provider: &'a str,
    pub model: &'a str,
    pub now_secs: i64,
}

impl Storage {
    /// Lookup a cached translation for `(message_id, target_lang)`. When
    /// `expected_source_hash` is provided, stale cache rows whose
    /// `source_hash` differs are treated as cache misses (`Ok(None)`).
    pub fn get_message_translation(
        &self,
        message_id: &str,
        target_lang: &str,
        expected_source_hash: Option<&str>,
    ) -> Result<Option<MessageTranslationDto>, CoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT
                    message_id, target_lang, source_hash, translated_subject,
                    translated_body_text,
                    (translated_html_sanitized IS NOT NULL AND TRIM(translated_html_sanitized) != '') AS has_html,
                    provider, model, updated_at
                 FROM message_translations
                 WHERE message_id = ?1 AND target_lang = ?2",
                params![message_id, target_lang],
                |r| {
                    Ok((
                        r.get::<_, String>(2)?,
                        MessageTranslationDto {
                            message_id: r.get(0)?,
                            target_lang: r.get(1)?,
                            translated_subject: r.get(3)?,
                            translated_body_text: r.get(4)?,
                            has_translated_html: r.get::<_, i64>(5)? != 0,
                            cached: true,
                            provider: r.get(6)?,
                            model: r.get(7)?,
                            updated_at: r.get(8)?,
                        },
                    ))
                },
            )
            .optional()?;
        let matched = match (row, expected_source_hash) {
            (Some((stored_hash, dto)), Some(expected))
                if stored_hash == expected =>
            {
                Some(dto)
            }
            (Some(_), Some(_)) | (None, _) => None,
            (Some((_, dto)), None) => Some(dto),
        };
        let Some(mut dto) = matched else {
            return Ok(None);
        };
        if self.get_privacy_settings()?.mask_otp_in_display {
            let msg_ctx: Option<(String, String, Option<String>)> = self
                .conn
                .query_row(
                    "SELECT subject, body_text, extracted_otp
                     FROM messages WHERE id = ?1",
                    params![message_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let (subj_hint, body_hint, otp_opt) =
                msg_ctx.as_ref().map_or(("", "", None), |(s, b, o)| {
                    (s.as_str(), b.as_str(), o.as_deref())
                });
            let (masked_subj, _) = crate::triage::redact_otp_in_text(
                &dto.translated_subject,
                otp_opt,
                crate::triage::OTP_DISPLAY_MASK,
                subj_hint,
                body_hint,
            );
            let (masked_body, _) = crate::triage::redact_otp_in_text(
                &dto.translated_body_text,
                otp_opt,
                crate::triage::OTP_DISPLAY_MASK,
                subj_hint,
                body_hint,
            );
            dto.translated_subject = masked_subj;
            dto.translated_body_text = masked_body;
        }
        Ok(Some(dto))
    }

    /// Fetch sanitized translated HTML for `tuulik-mail://?lang=<target_lang>`.
    pub fn get_message_translated_html(
        &self,
        message_id: &str,
        target_lang: &str,
    ) -> Result<Option<String>, CoreError> {
        self.get_message_translated_html_checked(message_id, target_lang, None)
    }

    /// Fetch sanitized translated HTML for `tuulik-mail://?lang=<target_lang>`,
    /// treating rows whose `source_hash` differs from `expected_source_hash`
    /// as cache misses (`Ok(None)`).
    pub fn get_message_translated_html_checked(
        &self,
        message_id: &str,
        target_lang: &str,
        expected_source_hash: Option<&str>,
    ) -> Result<Option<String>, CoreError> {
        let row: Option<(String, Option<String>)> = self
            .conn
            .query_row(
                "SELECT source_hash, translated_html_sanitized
                 FROM message_translations
                 WHERE message_id = ?1 AND target_lang = ?2",
                params![message_id, target_lang],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(match (row, expected_source_hash) {
            (Some((stored_hash, html)), Some(expected))
                if stored_hash == expected =>
            {
                html.filter(|s| !s.trim().is_empty())
            }
            (Some(_), Some(_)) | (None, _) => None,
            (Some((_, html)), None) => html.filter(|s| !s.trim().is_empty()),
        })
    }

    /// List cached target languages for a message (for thread UI badges).
    pub fn list_message_translation_langs(
        &self,
        message_id: &str,
    ) -> Result<Vec<String>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT target_lang
             FROM message_translations
             WHERE message_id = ?1
             ORDER BY target_lang ASC",
        )?;
        let rows = stmt.query_map(params![message_id], |r| r.get(0))?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Upsert a translated message row into `message_translations`.
    pub fn save_message_translation(
        &self,
        rec: &SaveMessageTranslationRecord<'_>,
    ) -> Result<MessageTranslationDto, CoreError> {
        self.conn.execute(
            "INSERT INTO message_translations (
                message_id, target_lang, source_hash, translated_subject,
                translated_body_text, translated_html_sanitized, provider,
                model, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)
             ON CONFLICT(message_id, target_lang) DO UPDATE SET
                source_hash = excluded.source_hash,
                translated_subject = excluded.translated_subject,
                translated_body_text = excluded.translated_body_text,
                translated_html_sanitized = excluded.translated_html_sanitized,
                provider = excluded.provider,
                model = excluded.model,
                updated_at = excluded.updated_at",
            params![
                rec.message_id,
                rec.target_lang,
                rec.source_hash,
                rec.translated_subject,
                rec.translated_body_text,
                rec.translated_html_sanitized,
                rec.provider,
                rec.model,
                rec.now_secs,
            ],
        )?;
        Ok(MessageTranslationDto {
            message_id: rec.message_id.to_owned(),
            target_lang: rec.target_lang.to_owned(),
            translated_subject: rec.translated_subject.to_owned(),
            translated_body_text: rec.translated_body_text.to_owned(),
            has_translated_html: rec
                .translated_html_sanitized
                .is_some_and(|s| !s.trim().is_empty()),
            cached: false,
            provider: rec.provider.to_owned(),
            model: rec.model.to_owned(),
            updated_at: rec.now_secs,
        })
    }
}
