//! Pure cross-platform diagnostics contracts, PII scrubber, and sliding-window
//! rate limiter (`tuulik-core::diagnostics`).
//!
//! Intentionally zero network / Sentry SDK dependencies so `tuulik-core` stays
//! 100% cross-platform reusable.

use std::collections::{BTreeMap, HashMap, VecDeque};

use serde::{Deserialize, Serialize};

const MAX_MESSAGE_CHARS: usize = 512;
const MAX_TAG_VALUE_CHARS: usize = 160;
const MAX_TAGS: usize = 8;
const MAX_FINGERPRINT_CHARS: usize = 160;
const DEDUP_WINDOW_SECS: i64 = 300;
const GLOBAL_WINDOW_SECS: i64 = 60;
const GLOBAL_MAX_PER_WINDOW: usize = 10;

const ALLOWED_TAG_KEYS: &[&str] = &[
    "component",
    "catalogId",
    "issuePaths",
    "issueCodes",
    "providerKind",
    "surfaceStage",
    "route",
    "source",
];

/// Closed allowlist of structured diagnostic event codes eligible for remote
/// reporting (when user privacy setting allows and a DSN is configured).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DiagnosticEventCode {
    #[serde(rename = "a2ui.zod_validation_failed")]
    A2uiZodValidationFailed,
    #[serde(rename = "a2ui.validation_rejected")]
    A2uiValidationRejected,
    #[serde(rename = "a2ui.action_execution_failed")]
    A2uiActionExecutionFailed,
    #[serde(rename = "ui.react_error_boundary")]
    UiReactErrorBoundary,
    #[serde(rename = "ui.unhandled_rejection")]
    UiUnhandledRejection,
    #[serde(rename = "ipc.deserialization_failed")]
    IpcDeserializationFailed,
    #[serde(rename = "storage.migration_anomaly")]
    StorageMigrationAnomaly,
    #[serde(rename = "translation.parse_failed")]
    TranslationParseFailed,
    #[serde(rename = "diagnostics.smoke_test")]
    DiagnosticsSmokeTest,
}

impl DiagnosticEventCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::A2uiZodValidationFailed => "a2ui.zod_validation_failed",
            Self::A2uiValidationRejected => "a2ui.validation_rejected",
            Self::A2uiActionExecutionFailed => "a2ui.action_execution_failed",
            Self::UiReactErrorBoundary => "ui.react_error_boundary",
            Self::UiUnhandledRejection => "ui.unhandled_rejection",
            Self::IpcDeserializationFailed => "ipc.deserialization_failed",
            Self::StorageMigrationAnomaly => "storage.migration_anomaly",
            Self::TranslationParseFailed => "translation.parse_failed",
            Self::DiagnosticsSmokeTest => "diagnostics.smoke_test",
        }
    }
}

/// Severity level for diagnostic events.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum DiagnosticLevel {
    #[default]
    Warning,
    Error,
    Fatal,
}

/// Inbound request payload from frontend or desktop runtime.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportDiagnosticEventRequest {
    pub code: DiagnosticEventCode,
    #[serde(default)]
    pub level: DiagnosticLevel,
    pub message: String,
    #[serde(default)]
    pub fingerprint: Option<String>,
    #[serde(default)]
    pub tags: BTreeMap<String, String>,
}

/// Outcome returned by `report_diagnostic_event`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportDiagnosticEventResponseDto {
    pub accepted: bool,
    #[serde(default)]
    pub dropped_reason: Option<String>,
}

/// Sanitized event safe for emission to external crash reporting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScrubbedDiagnosticEvent {
    pub code: DiagnosticEventCode,
    pub level: DiagnosticLevel,
    pub message: String,
    pub fingerprint: String,
    pub tags: BTreeMap<String, String>,
}

/// Truncate UTF-8 safely to at most `max_chars` Unicode scalar values.
fn truncate_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

const fn is_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')
}

fn redact_prefixed_secrets(input: &str) -> String {
    let mut out = input.to_owned();
    for prefix in ["sk-", "ghp_", "gho_", "ghu_", "github_pat_", "xoxb-"] {
        let mut cursor = 0usize;
        while let Some(rel) = out.get(cursor..).and_then(|s| s.find(prefix)) {
            let start = cursor + rel;
            let after_prefix = start + prefix.len();
            let rest = out.get(after_prefix..).unwrap_or("");
            let len = rest.bytes().take_while(|&b| is_token_char(b)).count();
            if len >= 8 {
                let end = after_prefix + len;
                out.replace_range(start..end, "[SECRET]");
                cursor = start + "[SECRET]".len();
            } else {
                cursor = after_prefix;
            }
        }
    }

    // Redact `Bearer <token>` case-insensitively.
    let lower = out.to_ascii_lowercase();
    let mut replacements: Vec<(usize, usize)> = Vec::new();
    let mut search_from = 0usize;
    while let Some(rel) =
        lower.get(search_from..).and_then(|s| s.find("bearer "))
    {
        let start = search_from + rel;
        let tok_start = start + "bearer ".len();
        let tok_len = lower
            .get(tok_start..)
            .unwrap_or("")
            .bytes()
            .take_while(|&b| is_token_char(b) || b == b'+')
            .count();
        if tok_len >= 6 {
            replacements.push((tok_start, tok_start + tok_len));
            search_from = tok_start + tok_len;
        } else {
            search_from = tok_start;
        }
    }
    for (s, e) in replacements.into_iter().rev() {
        out.replace_range(s..e, "[SECRET]");
    }
    out
}

fn redact_home_paths(input: &str) -> String {
    let mut out = input.to_owned();
    for marker in ["/Users/", "/home/"] {
        let mut cursor = 0usize;
        while let Some(rel) = out.get(cursor..).and_then(|s| s.find(marker)) {
            let start = cursor + rel;
            let user_start = start + marker.len();
            let user_len = out
                .get(user_start..)
                .unwrap_or("")
                .bytes()
                .take_while(|&b| {
                    b != b'/'
                        && b != b' '
                        && b != b'\''
                        && b != b'"'
                        && b != b':'
                })
                .count();
            if user_len > 0 {
                let end = user_start + user_len;
                out.replace_range(start..end, "[HOME]");
                cursor = start + "[HOME]".len();
            } else {
                cursor = user_start;
            }
        }
    }
    // Windows C:\Users\<user>\
    let marker = "\\Users\\";
    let mut cursor = 0usize;
    while let Some(rel) = out.get(cursor..).and_then(|s| s.find(marker)) {
        let start = cursor + rel;
        let user_start = start + marker.len();
        let user_len = out
            .get(user_start..)
            .unwrap_or("")
            .bytes()
            .take_while(|&b| b != b'\\' && b != b' ' && b != b'\'' && b != b'"')
            .count();
        if user_len > 0 {
            let end = user_start + user_len;
            out.replace_range(start..end, "\\[HOME]");
            cursor = start + "\\[HOME]".len();
        } else {
            cursor = user_start;
        }
    }
    out
}

fn redact_emails(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut result = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let Some(token_end_rel) = input.get(i..).and_then(|s| {
            s.find(|c: char| {
                c.is_whitespace()
                    || matches!(
                        c,
                        '<' | '>' | ',' | ';' | '"' | '\'' | '(' | ')'
                    )
            })
        }) else {
            let chunk = input.get(i..).unwrap_or("");
            if looks_like_email(chunk) {
                result.push_str("[EMAIL]");
            } else {
                result.push_str(chunk);
            }
            break;
        };
        let token_end = i + token_end_rel;
        let token = input.get(i..token_end).unwrap_or("");
        if looks_like_email(token) {
            result.push_str("[EMAIL]");
        } else {
            result.push_str(token);
        }
        if let Some(delim) =
            input.get(token_end..).and_then(|s| s.chars().next())
        {
            result.push(delim);
            i = token_end + delim.len_utf8();
        } else {
            break;
        }
    }
    result
}

fn looks_like_email(token: &str) -> bool {
    let Some((local, domain)) = token.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.is_empty()
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
}

fn redact_standalone_otp(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch.is_ascii_digit() {
            let prev_is_alnum = out
                .chars()
                .last()
                .is_some_and(|c| c.is_ascii_alphanumeric());
            let mut digits = String::new();
            digits.push(ch);
            while let Some(&next) = chars.peek() {
                if next.is_ascii_digit() {
                    digits.push(next);
                    let _ = chars.next();
                } else {
                    break;
                }
            }
            let next_is_alnum =
                chars.peek().is_some_and(char::is_ascii_alphanumeric);
            if digits.len() == 6 && !prev_is_alnum && !next_is_alnum {
                out.push_str("[OTP]");
            } else {
                out.push_str(&digits);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Pure PII scrubber safe for Sentry messages, exception values, and tags.
#[must_use]
pub fn scrub_diagnostic_text(raw: &str, max_chars: usize) -> String {
    let step1 = redact_prefixed_secrets(raw);
    let step2 = redact_home_paths(&step1);
    let step3 = redact_emails(&step2);
    let step4 = redact_standalone_otp(&step3);
    truncate_chars(step4.trim(), max_chars)
}

/// Scrub and allowlist-filter an inbound [`ReportDiagnosticEventRequest`].
#[must_use]
pub fn scrub_diagnostic_event(
    req: &ReportDiagnosticEventRequest,
) -> ScrubbedDiagnosticEvent {
    let message = scrub_diagnostic_text(&req.message, MAX_MESSAGE_CHARS);
    let mut tags = BTreeMap::new();
    for (k, v) in &req.tags {
        if tags.len() >= MAX_TAGS {
            break;
        }
        if ALLOWED_TAG_KEYS.contains(&k.as_str()) {
            let clean_val = scrub_diagnostic_text(v, MAX_TAG_VALUE_CHARS);
            if !clean_val.is_empty() {
                tags.insert(k.clone(), clean_val);
            }
        }
    }
    let raw_fp = req
        .fingerprint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| req.code.as_str());
    let fingerprint = scrub_diagnostic_text(raw_fp, MAX_FINGERPRINT_CHARS);

    ScrubbedDiagnosticEvent {
        code: req.code,
        level: req.level,
        message,
        fingerprint,
        tags,
    }
}

/// Deterministic in-memory rate limiter (5-minute per-fingerprint dedup +
/// 10 events/minute global cap).
#[derive(Debug, Default)]
pub struct DiagnosticRateLimiter {
    last_seen: HashMap<String, i64>,
    window_timestamps: VecDeque<i64>,
}

impl DiagnosticRateLimiter {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Return `true` if an event with `fingerprint` at `now_secs` is permitted.
    pub fn allow(&mut self, now_secs: i64, fingerprint: &str) -> bool {
        // Prune expired global timestamps.
        while let Some(&front) = self.window_timestamps.front() {
            if now_secs.saturating_sub(front) >= GLOBAL_WINDOW_SECS {
                let _ = self.window_timestamps.pop_front();
            } else {
                break;
            }
        }
        // Prune expired dedup entries lazily when map grows.
        if self.last_seen.len() > 128 {
            self.last_seen.retain(|_, ts| {
                now_secs.saturating_sub(*ts) < DEDUP_WINDOW_SECS
            });
        }

        if let Some(&prev) = self.last_seen.get(fingerprint)
            && now_secs.saturating_sub(prev) < DEDUP_WINDOW_SECS
        {
            return false;
        }
        if self.window_timestamps.len() >= GLOBAL_MAX_PER_WINDOW {
            return false;
        }
        self.last_seen.insert(fingerprint.to_owned(), now_secs);
        self.window_timestamps.push_back(now_secs);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrubber_redacts_email_secrets_otps_and_home_paths() {
        let raw = "Failed for alice@example.com with sk-proj1234567890, Bearer abcdefghij, otp 482910 at /Users/jason/mail.db and C:\\Users\\jason\\db";
        let clean = scrub_diagnostic_text(raw, 400);
        assert!(!clean.contains("alice@example.com"));
        assert!(!clean.contains("sk-proj1234567890"));
        assert!(!clean.contains("abcdefghij"));
        assert!(!clean.contains("482910"));
        assert!(!clean.contains("/Users/jason"));
        assert!(!clean.contains("\\Users\\jason"));
        assert!(clean.contains("[EMAIL]"));
        assert!(clean.contains("[SECRET]"));
        assert!(clean.contains("[OTP]"));
        assert!(clean.contains("[HOME]"));
    }

    #[test]
    fn scrub_event_drops_disallowed_tags_and_enforces_rate_limiter() {
        let mut tags = BTreeMap::new();
        tags.insert("component".to_owned(), "Column".to_owned());
        tags.insert("rawPrompt".to_owned(), "secret prompt".to_owned());
        tags.insert("emailBody".to_owned(), "private".to_owned());
        let req = ReportDiagnosticEventRequest {
            code: DiagnosticEventCode::A2uiZodValidationFailed,
            level: DiagnosticLevel::Warning,
            message: "Column children.0 invalid for user@test.io".to_owned(),
            fingerprint: Some("a2ui:Column:children.0".to_owned()),
            tags,
        };
        let scrubbed = scrub_diagnostic_event(&req);
        assert_eq!(
            scrubbed.tags.keys().map(String::as_str).collect::<Vec<_>>(),
            vec!["component"]
        );
        assert!(!scrubbed.message.contains("user@test.io"));

        let mut limiter = DiagnosticRateLimiter::new();
        assert!(limiter.allow(1_000, "fp-a"));
        assert!(!limiter.allow(1_100, "fp-a"));
        assert!(limiter.allow(1_301, "fp-a"));
        for i in 0..9 {
            assert!(limiter.allow(2_000, &format!("fp-{i}")));
        }
        assert!(limiter.allow(2_000, "fp-9"));
        assert!(!limiter.allow(2_000, "fp-10"));
        assert!(limiter.allow(2_061, "fp-10"));
    }
}
