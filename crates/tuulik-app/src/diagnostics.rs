//! Desktop Sentry diagnostics adapter (`tuulik-app::diagnostics`).
//!
//! Single outbound egress for scrubbed, allowlisted diagnostic events and
//! desktop Rust panics. Keeps `WebView` CSP strictly `default-src 'self'`.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tuulik_core::{
    DiagnosticEventCode, DiagnosticLevel, DiagnosticRateLimiter,
    ReportDiagnosticEventRequest, ReportDiagnosticEventResponseDto,
    scrub_diagnostic_event, scrub_diagnostic_text,
};

const MAX_SCRUBBED_EVENT_TEXT: usize = 512;

static DIAGNOSTICS_ENABLED: AtomicBool = AtomicBool::new(true);
static RATE_LIMITER: LazyLock<Mutex<DiagnosticRateLimiter>> =
    LazyLock::new(|| Mutex::new(DiagnosticRateLimiter::new()));

/// Update whether anonymous diagnostic/crash events may leave this device.
pub fn set_diagnostics_enabled(enabled: bool) {
    DIAGNOSTICS_ENABLED.store(enabled, Ordering::Relaxed);
}

/// Return whether anonymous diagnostic/crash reporting is currently enabled.
pub fn is_diagnostics_enabled() -> bool {
    DIAGNOSTICS_ENABLED.load(Ordering::Relaxed)
}

/// Resolve Sentry DSN: runtime `TUULIK_SENTRY_DSN` overrides compile-time
/// `TUULIK_SENTRY_BUILTIN_DSN` (injected from local `.env` or Release CI).
fn resolve_sentry_dsn() -> Option<String> {
    if let Ok(runtime) = std::env::var("TUULIK_SENTRY_DSN") {
        let trimmed = runtime.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    option_env!("TUULIK_SENTRY_BUILTIN_DSN")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn unix_now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

const fn map_level(level: DiagnosticLevel) -> sentry::Level {
    match level {
        DiagnosticLevel::Warning => sentry::Level::Warning,
        DiagnosticLevel::Error => sentry::Level::Error,
        DiagnosticLevel::Fatal => sentry::Level::Fatal,
    }
}

/// Initialize the Sentry Rust client if a DSN is configured.
///
/// Returns `None` cleanly when no DSN is present (zero network activity).
pub fn init_sentry() -> Option<sentry::ClientInitGuard> {
    let dsn_str = resolve_sentry_dsn()?;
    let release = format!("tuulik@{}", env!("CARGO_PKG_VERSION"));
    let environment = if cfg!(debug_assertions) {
        "development"
    } else {
        "production"
    };

    let Ok(parsed_dsn) = dsn_str.parse() else {
        return None;
    };

    let mut options = sentry::ClientOptions::new();
    options.dsn = Some(parsed_dsn);
    options.release = Some(Cow::Owned(release));
    options.environment = Some(Cow::Borrowed(environment));
    options.send_default_pii = false;
    options.before_send = Some(Arc::new(|mut event| {
        if !is_diagnostics_enabled() {
            return None;
        }
        if let Some(msg) = event.message.as_deref() {
            event.message =
                Some(scrub_diagnostic_text(msg, MAX_SCRUBBED_EVENT_TEXT));
        }
        for exc in &mut event.exception.values {
            if let Some(val) = exc.value.as_deref() {
                exc.value =
                    Some(scrub_diagnostic_text(val, MAX_SCRUBBED_EVENT_TEXT));
            }
        }
        event.user = None;
        event.request = None;
        Some(event)
    }));

    Some(sentry::init(options))
}

/// Validate, scrub, rate-limit, locally log, and (if enabled & configured)
/// forward an allowlisted diagnostic event to Sentry.
pub fn report_diagnostic_event(
    req: &ReportDiagnosticEventRequest,
) -> ReportDiagnosticEventResponseDto {
    let scrubbed = scrub_diagnostic_event(req);
    tracing::warn!(
        diagnostic_code = scrubbed.code.as_str(),
        fingerprint = %scrubbed.fingerprint,
        tags = ?scrubbed.tags,
        "{}",
        scrubbed.message
    );

    if !is_diagnostics_enabled() {
        return ReportDiagnosticEventResponseDto {
            accepted: false,
            dropped_reason: Some("disabled_by_user".to_owned()),
        };
    }

    let now = unix_now_secs();
    let allowed = req.code == DiagnosticEventCode::DiagnosticsSmokeTest
        || RATE_LIMITER
            .lock()
            .is_ok_and(|mut limiter| limiter.allow(now, &scrubbed.fingerprint));
    if !allowed {
        return ReportDiagnosticEventResponseDto {
            accepted: false,
            dropped_reason: Some("rate_limited".to_owned()),
        };
    }

    let mut tags: BTreeMap<String, String> = scrubbed.tags;
    tags.insert(
        "diagnostic.code".to_owned(),
        scrubbed.code.as_str().to_owned(),
    );

    let mut event = sentry::protocol::Event {
        message: Some(scrubbed.message),
        level: map_level(scrubbed.level),
        fingerprint: Cow::Owned(vec![Cow::Owned(scrubbed.fingerprint)]),
        tags,
        ..Default::default()
    };
    event.extra.clear();

    let _ = sentry::capture_event(event);
    if req.code == DiagnosticEventCode::DiagnosticsSmokeTest {
        sentry::Hub::current()
            .client()
            .map(|c| c.flush(Some(Duration::from_secs(2))));
    }

    ReportDiagnosticEventResponseDto {
        accepted: true,
        dropped_reason: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "live network smoke test against local .env Sentry DSN"]
    fn sentry_live_smoke_event() {
        set_diagnostics_enabled(true);
        let guard = init_sentry()
            .expect("TUULIK_SENTRY_BUILTIN_DSN should be injected from .env");

        let resp = report_diagnostic_event(&ReportDiagnosticEventRequest {
            code: DiagnosticEventCode::DiagnosticsSmokeTest,
            level: DiagnosticLevel::Warning,
            message: "Tuulik Sentry live smoke test \
                      user@example.com code 123456"
                .to_owned(),
            fingerprint: Some("tuulik-sentry-smoke-test".to_owned()),
            tags: BTreeMap::from([(
                "component".to_owned(),
                "diagnostics_smoke".to_owned(),
            )]),
        });

        assert!(resp.accepted);
        assert!(resp.dropped_reason.is_none());
        drop(guard);
    }
}
