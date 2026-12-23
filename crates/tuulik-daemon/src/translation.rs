//! Layout-preserving AI email translation orchestrator backed by Settings
//! **AI Engine (`GenerativeSlot`)** and `message_translations` `SQLite` cache.

use tuulik_ai::{AiRouter, CancelToken, translate_batch_with_generative_slot};
use tuulik_core::{
    CoreError, MessageTranslationDto, SaveMessageTranslationRecord,
    TranslateMessageRequest, TuulikService, apply_translated_html_segments,
    chunk_translation_segments, compute_translation_source_hash,
    extract_translatable_html_segments, sanitize_email_html,
};

use crate::sync_runner::unix_now_secs;

const DEFAULT_TARGET_LANG: &str = "zh-CN";
const MAX_TRANSLATION_CHUNK_CHARS: usize = 3_000;

/// Validate a BCP-47 language tag (ASCII alphanumeric + hyphen only, 2..=32 bytes).
#[must_use]
pub fn is_valid_bcp47_lang(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.len() < 2 || trimmed.len() > 32 {
        return false;
    }
    trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !trimmed.starts_with('-')
        && !trimmed.ends_with('-')
        && !trimmed.contains("--")
}

/// Normalize optional target language, defaulting to `zh-CN`.
pub fn normalize_target_lang(raw: Option<&str>) -> Result<String, CoreError> {
    let candidate = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_TARGET_LANG);
    if !is_valid_bcp47_lang(candidate) {
        return Err(CoreError::InvalidInput(format!(
            "invalid BCP-47 target language `{candidate}`"
        )));
    }
    Ok(candidate.to_owned())
}

/// Translate one message (subject + layout-preserving HTML + plaintext) using
/// the configured `GenerativeSlot`, caching results keyed by
/// `(message_id, target_lang)` and `source_hash`.
pub fn translate_message_blocking(
    service: &TuulikService,
    req: &TranslateMessageRequest,
) -> Result<MessageTranslationDto, CoreError> {
    let target_lang = normalize_target_lang(req.target_lang.as_deref())?;
    let detail = service.get_message_detail(&req.message_id)?;
    let html_source = service.get_message_html_source(&req.message_id)?;
    let original_html = html_source
        .as_ref()
        .and_then(|s| s.body_html_sanitized.as_deref())
        .filter(|h| tuulik_core::html_has_visible_content(h));
    let original_text = detail.body_text.as_str();
    let source_hash = compute_translation_source_hash(
        &detail.subject,
        original_text,
        original_html,
    );

    if !req.force
        && let Some(cached) = service.get_message_translation_with_hash(
            &req.message_id,
            &target_lang,
            &source_hash,
        )?
    {
        return Ok(cached);
    }

    let ai_cfg = service.get_ai_config()?;
    let gen_secret = ai_cfg
        .generative_slot
        .credential_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|cid| service.get_ai_credential_secret(cid).ok().flatten());
    let router = AiRouter::from_engine_config_with_secrets(
        &ai_cfg,
        None,
        gen_secret.as_ref(),
    )
    .map_err(|err| {
        CoreError::Adapter(format!("AI engine unavailable: {err}"))
    })?;
    let slot = router.generative_slot().as_ref();
    let cancel = CancelToken::new();

    let model_override = (!ai_cfg.generative_slot.model.trim().is_empty())
        .then_some(ai_cfg.generative_slot.model.as_str());

    // Translate subject as segment 0.
    let subject_seg = vec![tuulik_core::TranslatableSegment {
        id: 0,
        text: detail.subject.clone(),
        byte_start: 0,
        byte_end: 0,
    }];
    let subject_out = translate_batch_with_generative_slot(
        slot,
        &target_lang,
        &subject_seg,
        model_override,
        &cancel,
    )
    .map_err(|err| CoreError::Adapter(format!("translation failed: {err}")))?;
    let translated_subject = subject_out
        .translated_texts
        .into_iter()
        .next()
        .unwrap_or_else(|| detail.subject.clone());
    let provider = subject_out.provider;
    let model = subject_out.model;

    // Extract & translate HTML text nodes (or fallback to plaintext body).
    let (translated_body_text, translated_html_sanitized) =
        if let Some(raw_html) = original_html
            && !raw_html.trim().is_empty()
        {
            let extracted = extract_translatable_html_segments(raw_html);
            if extracted.is_empty() {
                let text_out = translate_plaintext_chunks(
                    slot,
                    &target_lang,
                    original_text,
                    model_override,
                    &cancel,
                )?;
                (text_out, Some(sanitize_email_html(raw_html, false).html))
            } else {
                let chunks = chunk_translation_segments(
                    &extracted,
                    MAX_TRANSLATION_CHUNK_CHARS,
                );
                let mut replacements = std::collections::BTreeMap::new();
                for chunk in chunks {
                    let res = translate_batch_with_generative_slot(
                        slot,
                        &target_lang,
                        &chunk,
                        model_override,
                        &cancel,
                    )
                    .map_err(|err| {
                        CoreError::Adapter(format!("translation failed: {err}"))
                    })?;
                    for (seg, text) in chunk.iter().zip(res.translated_texts) {
                        replacements.insert(seg.id, text);
                    }
                }
                let double_clean = apply_translated_html_segments(
                    raw_html,
                    &extracted,
                    &replacements,
                );
                let text_fallback = extracted
                    .iter()
                    .map(|seg| {
                        replacements
                            .get(&seg.id)
                            .map_or(seg.text.as_str(), String::as_str)
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                (text_fallback, Some(double_clean))
            }
        } else {
            let text_out = translate_plaintext_chunks(
                slot,
                &target_lang,
                original_text,
                model_override,
                &cancel,
            )?;
            (text_out, None)
        };

    let now_secs = unix_now_secs();
    let mut saved =
        service.save_message_translation(&SaveMessageTranslationRecord {
            message_id: &req.message_id,
            target_lang: &target_lang,
            source_hash: &source_hash,
            translated_subject: &translated_subject,
            translated_body_text: &translated_body_text,
            translated_html_sanitized: translated_html_sanitized.as_deref(),
            provider: &provider,
            model: &model,
            now_secs,
        })?;
    saved.cached = false;
    Ok(saved)
}

fn translate_plaintext_chunks(
    slot: &dyn tuulik_ai::GenerativeSlot,
    target_lang: &str,
    body_text: &str,
    model_override: Option<&str>,
    cancel: &CancelToken,
) -> Result<String, CoreError> {
    if body_text.trim().is_empty() {
        return Ok(String::new());
    }
    let paragraphs: Vec<&str> = body_text.split("\n\n").collect();
    let segments: Vec<tuulik_core::TranslatableSegment> = paragraphs
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.trim().is_empty())
        .map(|(i, p)| tuulik_core::TranslatableSegment {
            id: i,
            text: (*p).to_owned(),
            byte_start: 0,
            byte_end: 0,
        })
        .collect();
    if segments.is_empty() {
        return Ok(body_text.to_owned());
    }
    let chunks =
        chunk_translation_segments(&segments, MAX_TRANSLATION_CHUNK_CHARS);
    let mut map = std::collections::BTreeMap::new();
    for chunk in chunks {
        let res = translate_batch_with_generative_slot(
            slot,
            target_lang,
            &chunk,
            model_override,
            cancel,
        )
        .map_err(|err| {
            CoreError::Adapter(format!("translation failed: {err}"))
        })?;
        for (seg, text) in chunk.iter().zip(res.translated_texts) {
            map.insert(seg.id, text);
        }
    }
    let out: Vec<String> = paragraphs
        .iter()
        .enumerate()
        .map(|(i, p)| map.remove(&i).unwrap_or_else(|| (*p).to_owned()))
        .collect();
    Ok(out.join("\n\n"))
}
