//! Unified transport-level retry policy for AI HTTP requests.
//!
//! Honors `Retry-After`, applies exponential backoff with jitter, and aborts
//! immediately on [`CancelToken`] cancellation (aligned with `codex-client`).

use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::error::AiError;
use crate::http::CancelToken;

static JITTER_SEQ: AtomicU64 = AtomicU64::new(1);

/// Default maximum retry attempts for transient AI API failures.
pub const DEFAULT_AI_MAX_RETRIES: u32 = 3;

/// Base exponential backoff delay for attempt 1 (`500ms`).
pub const DEFAULT_AI_RETRY_BASE_DELAY: Duration = Duration::from_millis(500);

/// Hard upper bound on retry backoff / `Retry-After` sleep (`15s`).
pub const DEFAULT_AI_RETRY_MAX_DELAY: Duration = Duration::from_secs(15);

/// Configuration governing retries for transient AI API failures (`429`, `5xx`,
/// connection drops, premature stream EOF).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetryPolicy {
    pub max_retries: u32,
    pub base_delay: Duration,
    pub max_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: DEFAULT_AI_MAX_RETRIES,
            base_delay: DEFAULT_AI_RETRY_BASE_DELAY,
            max_delay: DEFAULT_AI_RETRY_MAX_DELAY,
        }
    }
}

impl RetryPolicy {
    #[must_use]
    pub const fn disabled() -> Self {
        Self {
            max_retries: 0,
            base_delay: DEFAULT_AI_RETRY_BASE_DELAY,
            max_delay: DEFAULT_AI_RETRY_MAX_DELAY,
        }
    }
}

/// Compute exponential backoff (`base * 2^(retry_num - 1)`) clamped to
/// `max_delay` with `0.9..1.1` pseudo-random jitter (zero external deps).
pub fn backoff_with_jitter(
    base: Duration,
    retry_num: u32,
    max_delay: Duration,
) -> Duration {
    let shift = retry_num.saturating_sub(1).min(10);
    let mult = 1_u128 << shift;
    let max_ms = max_delay.as_millis().max(1);
    let raw_ms = base.as_millis().saturating_mul(mult).min(max_ms);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0_u64, |d| u64::try_from(d.as_nanos()).unwrap_or(0));
    let seq = JITTER_SEQ.fetch_add(1, Ordering::Relaxed);
    let mix = nanos.wrapping_add(seq.wrapping_mul(6_364_136_223_846_793_005));
    // Map to [900, 1100] permille (0.9x..1.1x).
    let permille = 900 + u128::from(mix % 201);
    let jittered_ms = raw_ms.saturating_mul(permille) / 1_000;
    let clamped = u64::try_from(jittered_ms.min(max_ms)).unwrap_or(15_000);
    Duration::from_millis(clamped.max(10))
}

/// Execute `op` with retries on [`AiError::is_retryable`] faults while honoring
/// `Retry-After` and immediate [`CancelToken`] abort.
pub async fn run_with_retry<T, F, Fut>(
    policy: RetryPolicy,
    cancel: &CancelToken,
    mut op: F,
) -> Result<T, AiError>
where
    F: FnMut(u32) -> Fut,
    Fut: Future<Output = Result<T, AiError>>,
{
    let mut attempt = 0_u32;
    loop {
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }
        match op(attempt).await {
            Ok(val) => return Ok(val),
            Err(AiError::Cancelled) => return Err(AiError::Cancelled),
            Err(err) if attempt < policy.max_retries && err.is_retryable() => {
                let next_retry = attempt.saturating_add(1);
                let delay = err.retry_after_ms().map_or_else(
                    || {
                        backoff_with_jitter(
                            policy.base_delay,
                            next_retry,
                            policy.max_delay,
                        )
                    },
                    |ms| {
                        Duration::from_millis(ms)
                            .clamp(Duration::from_millis(250), policy.max_delay)
                    },
                );
                tracing::debug!(
                    attempt = next_retry,
                    delay_ms = u64::try_from(delay.as_millis()).unwrap_or(0),
                    error = %err,
                    "retrying transient AI error"
                );
                tokio::select! {
                    biased;
                    () = cancel.cancelled() => return Err(AiError::Cancelled),
                    () = tokio::time::sleep(delay) => {}
                }
                attempt = next_retry;
            }
            Err(err) => return Err(err),
        }
    }
}
