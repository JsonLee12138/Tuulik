//! Pure-Rust layout-preserving HTML email translation pipeline and tolerant
//! LLM batch response parser (`tuulik-core::translation`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::sanitizer::sanitize_email_html;

/// Default maximum character budget per LLM translation batch.
pub const DEFAULT_TRANSLATION_BATCH_MAX_CHARS: usize = 3_500;

/// Single visible text segment extracted from a sanitized HTML email body.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranslatableSegment {
    pub id: usize,
    pub text: String,
    pub byte_start: usize,
    pub byte_end: usize,
}

/// Parsed output of a single LLM translation batch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedTranslationBatch {
    pub subject: Option<String>,
    pub segments: BTreeMap<usize, String>,
}

/// Extract visible translatable text segments from HTML.
///
/// Uses a pure-Rust quote-aware scanner that skips `<style>`, `<script>`,
/// `<code>`, `<pre>`, `<head>`, `<title>`, tag attributes, HTML comments,
/// bare URLs, pure numbers, and whitespace/punctuation-only nodes.
#[must_use]
pub fn extract_translatable_html_segments(
    html: &str,
) -> Vec<TranslatableSegment> {
    let bytes = html.as_bytes();
    let mut i = 0_usize;
    let mut skip_depth: usize = 0;
    let mut skip_tag: Option<&str> = None;
    let mut segments = Vec::new();
    let mut next_id = 0_usize;

    while i < bytes.len() {
        if bytes.get(i) == Some(&b'<') {
            if html.get(i..).is_some_and(|s| s.starts_with("<!--")) {
                if let Some(rel_end) =
                    html.get(i + 4..).and_then(|s| s.find("-->"))
                {
                    i += 4 + rel_end + 3;
                } else {
                    break;
                }
                continue;
            }
            let Some(tag_end) = find_tag_end(bytes, i) else {
                break;
            };
            if let Some(inner) = html.get(i + 1..tag_end) {
                let (is_closing, tag_name, is_self_closing) =
                    parse_tag_meta(inner);
                if is_skip_tag(tag_name) {
                    if is_closing {
                        if skip_tag == Some(tag_name) && skip_depth > 0 {
                            skip_depth -= 1;
                            if skip_depth == 0 {
                                skip_tag = None;
                            }
                        }
                    } else if !is_self_closing {
                        if skip_tag.is_none() {
                            skip_tag = Some(tag_name);
                            skip_depth = 1;
                        } else if skip_tag == Some(tag_name) {
                            skip_depth += 1;
                        }
                    }
                }
            }
            i = tag_end + 1;
            continue;
        }

        let start = i;
        while i < bytes.len() && bytes.get(i) != Some(&b'<') {
            i += 1;
        }
        if skip_depth > 0 {
            continue;
        }
        if let Some(raw) = html.get(start..i) {
            let trimmed = raw.trim();
            if is_translatable_text(trimmed) {
                // Trim leading/trailing whitespace spans precisely so surrounding
                // spacing stays intact after reinsertion.
                let lead_ws = raw.len() - raw.trim_start().len();
                let trail_ws = raw.len() - raw.trim_end().len();
                let seg_start = start + lead_ws;
                let seg_end = i - trail_ws;
                if seg_start < seg_end
                    && let Some(slice) = html.get(seg_start..seg_end)
                {
                    segments.push(TranslatableSegment {
                        id: next_id,
                        text: decode_basic_entities(slice),
                        byte_start: seg_start,
                        byte_end: seg_end,
                    });
                    next_id += 1;
                }
            }
        }
    }

    segments
}

/// Split extracted segments into ordered batches respecting `max_chars`.
#[must_use]
pub fn chunk_translation_segments(
    segments: &[TranslatableSegment],
    max_chars: usize,
) -> Vec<Vec<TranslatableSegment>> {
    if segments.is_empty() {
        return Vec::new();
    }
    let budget = max_chars.max(64);
    let mut batches = Vec::new();
    let mut current = Vec::new();
    let mut current_chars = 0_usize;

    for seg in segments {
        let len = seg.text.chars().count().saturating_add(16);
        if !current.is_empty() && current_chars.saturating_add(len) > budget {
            batches.push(std::mem::take(&mut current));
            current_chars = 0;
        }
        current_chars = current_chars.saturating_add(len);
        current.push(seg.clone());
    }
    if !current.is_empty() {
        batches.push(current);
    }
    batches
}

/// Reinsert translated segments by ID, HTML-escaping each replacement and
/// unconditionally re-running [`sanitize_email_html`] for zero-trust safety.
#[must_use]
pub fn apply_translated_html_segments(
    original_html: &str,
    segments: &[TranslatableSegment],
    translations: &BTreeMap<usize, String>,
) -> String {
    let mut rebuilt = String::with_capacity(original_html.len());
    let mut cursor = 0_usize;

    for seg in segments {
        if seg.byte_start < cursor
            || seg.byte_end > original_html.len()
            || seg.byte_start > seg.byte_end
        {
            continue;
        }
        if let Some(prefix) = original_html.get(cursor..seg.byte_start) {
            rebuilt.push_str(prefix);
        }
        if let Some(translated) = translations.get(&seg.id) {
            // Strip all HTML tags (including <script>/<style> contents and
            // event-handler attributes) from untrusted LLM text segments.
            let stripped =
                ammonia::Builder::empty().clean(translated).to_string();
            rebuilt.push_str(&stripped);
        } else if let Some(orig) =
            original_html.get(seg.byte_start..seg.byte_end)
        {
            rebuilt.push_str(orig);
        }
        cursor = seg.byte_end;
    }
    if let Some(tail) = original_html.get(cursor..) {
        rebuilt.push_str(tail);
    }

    // Mandatory second zero-trust pass through ammonia + CSS sanitizer.
    sanitize_email_html(&rebuilt, false).html
}

/// Compute a deterministic SHA-256 hex source hash for cache invalidation.
#[must_use]
pub fn compute_translation_source_hash(
    subject: &str,
    body_text: &str,
    body_html_sanitized: Option<&str>,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(subject.as_bytes());
    hasher.update(b"\0");
    hasher.update(body_text.as_bytes());
    hasher.update(b"\0");
    if let Some(html) = body_html_sanitized {
        hasher.update(html.as_bytes());
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// Tolerantly parse LLM JSON / fenced-JSON / numbered-line translation output
/// without leaking prompt instructions or raw JSON wrappers.
pub fn parse_translation_batch_output(
    raw_output: &str,
    expected_ids: &[usize],
) -> Result<ParsedTranslationBatch, String> {
    let trimmed = raw_output.trim();
    if trimmed.is_empty() {
        return Err("empty translation response".to_owned());
    }

    // 1a. Try structured JSON array (`[{"i": 0, "t": "..."}]`).
    let stripped = strip_markdown_code_fence(trimmed);
    if let Some(arr_slice) = extract_json_array(stripped)
        && let Ok(serde_json::Value::Array(items)) =
            serde_json::from_str::<serde_json::Value>(arr_slice)
    {
        let mut segments = BTreeMap::new();
        for item in items {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let id_opt = obj.get("i").or_else(|| obj.get("id")).and_then(|v| {
                v.as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
            });
            let text_opt = obj
                .get("t")
                .or_else(|| obj.get("text"))
                .and_then(serde_json::Value::as_str);
            if let (Some(id), Some(text)) = (id_opt, text_opt)
                && (expected_ids.is_empty() || expected_ids.contains(&id))
            {
                segments.insert(id, text.to_owned());
            }
        }
        if !segments.is_empty() {
            return Ok(ParsedTranslationBatch {
                subject: None,
                segments,
            });
        }
    }

    // 1b. Try structured JSON object (`{"subject": "...", "segments": {"0": "..."}}`).
    if let Some(json_slice) = extract_json_object(stripped)
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(json_slice)
        && let Some(obj) = val.as_object()
    {
        let subject = obj
            .get("subject")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        let mut segments = BTreeMap::new();
        if let Some(seg_obj) =
            obj.get("segments").and_then(serde_json::Value::as_object)
        {
            for (k, v) in seg_obj {
                if let (Ok(id), Some(text)) =
                    (k.trim().parse::<usize>(), v.as_str())
                    && (expected_ids.is_empty() || expected_ids.contains(&id))
                {
                    segments.insert(id, text.to_owned());
                }
            }
        }
        if subject.is_some() || !segments.is_empty() {
            return Ok(ParsedTranslationBatch { subject, segments });
        }
    }

    // 2. Fallback: parse numbered lines (`0: ...`, `[0] ...`, `0. ...`).
    let mut subject = None;
    let mut segments = BTreeMap::new();
    for line in stripped.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with("```") {
            continue;
        }
        if let Some(rest) = t
            .strip_prefix("SUBJECT:")
            .or_else(|| t.strip_prefix("subject:"))
        {
            let val = rest.trim();
            if !val.is_empty() {
                subject = Some(val.to_owned());
            }
            continue;
        }
        if let Some((id, text)) = parse_numbered_line(t)
            && (expected_ids.is_empty() || expected_ids.contains(&id))
        {
            segments.insert(id, text.to_owned());
        }
    }

    if subject.is_some() || !segments.is_empty() {
        return Ok(ParsedTranslationBatch { subject, segments });
    }

    Err("failed to parse structured translation response".to_owned())
}

fn find_tag_end(bytes: &[u8], open_idx: usize) -> Option<usize> {
    let mut i = open_idx + 1;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = *bytes.get(i)?;
        match quote {
            Some(q) => {
                if b == q {
                    quote = None;
                }
            }
            None => match b {
                b'"' | b'\'' => quote = Some(b),
                b'>' => return Some(i),
                _ => {}
            },
        }
        i += 1;
    }
    None
}

fn parse_tag_meta(inner: &str) -> (bool, &'static str, bool) {
    let trimmed = inner.trim();
    let is_self_closing = trimmed.ends_with('/');
    let (is_closing, rest) = if let Some(after) = trimmed.strip_prefix('/') {
        (true, after.trim_start())
    } else {
        (false, trimmed)
    };
    let name_end = rest
        .find(|c: char| c.is_ascii_whitespace() || c == '/')
        .unwrap_or(rest.len());
    let name = rest.get(..name_end).unwrap_or("");
    let static_name = match name.to_ascii_lowercase().as_str() {
        "style" => "style",
        "script" => "script",
        "code" => "code",
        "pre" => "pre",
        "head" => "head",
        "title" => "title",
        "noscript" => "noscript",
        _ => "",
    };
    (is_closing, static_name, is_self_closing)
}

const fn is_skip_tag(tag_name: &str) -> bool {
    !tag_name.is_empty()
}

fn is_translatable_text(trimmed: &str) -> bool {
    if trimmed.is_empty() {
        return false;
    }
    // Skip bare URLs or emails.
    if (trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("mailto:")
        || trimmed.starts_with("www."))
        && !trimmed.contains(char::is_whitespace)
    {
        return false;
    }
    // Skip pure punctuation / digits / whitespace / symbols.
    trimmed.chars().any(char::is_alphabetic)
}

fn decode_basic_entities(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_owned();
    }
    raw.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn strip_markdown_code_fence(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(after_open) = trimmed.strip_prefix("```") {
        let body = after_open
            .find('\n')
            .and_then(|nl| after_open.get(nl + 1..))
            .unwrap_or(after_open);
        body.strip_suffix("```").map_or(body, str::trim)
    } else {
        trimmed
    }
}

fn extract_json_array(raw: &str) -> Option<&str> {
    let start = raw.find('[')?;
    let end = raw.rfind(']')?;
    if end > start {
        raw.get(start..=end)
    } else {
        None
    }
}

fn extract_json_object(raw: &str) -> Option<&str> {
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    if end > start {
        raw.get(start..=end)
    } else {
        None
    }
}

fn parse_numbered_line(line: &str) -> Option<(usize, &str)> {
    let rest = if let Some(after_bracket) = line.strip_prefix('[') {
        let close = after_bracket.find(']')?;
        let id: usize = after_bracket.get(..close)?.trim().parse().ok()?;
        let val = after_bracket
            .get(close + 1..)?
            .trim_start()
            .trim_start_matches([':', '-', '='])
            .trim();
        return (!val.is_empty()).then_some((id, val));
    } else {
        line
    };
    let digit_end = rest
        .find(|c: char| !c.is_ascii_digit())
        .filter(|&n| n > 0)?;
    let id: usize = rest.get(..digit_end)?.parse().ok()?;
    let after = rest.get(digit_end..)?;
    let sep_stripped = after
        .strip_prefix(':')
        .or_else(|| after.strip_prefix('：'))
        .or_else(|| after.strip_prefix('.'))
        .or_else(|| after.strip_prefix(')'))?;
    let val = sep_stripped.trim();
    (!val.is_empty()).then_some((id, val))
}
