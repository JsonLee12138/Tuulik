//! Sanitized 3-second auto-dismiss confirmation notices for OTP copies.
//!
//! [`EphemeralNoticeSpec`] intentionally holds only static sanitized copy with
//! zero plaintext OTP fields and zero navigation targets so OS notification
//! payloads never leak secrets or focus-steal the main window.

use std::collections::HashMap;
use std::time::Duration;

use tokio::task::AbortHandle;

/// Default auto-dismiss duration (3 seconds) for ephemeral OTP confirmation
/// notices across macOS, Windows, Linux, and in-app fallback toasts.
pub const DEFAULT_EPHEMERAL_DISMISS_MS: u64 = 3_000;

/// Default [`Duration`] corresponding to [`DEFAULT_EPHEMERAL_DISMISS_MS`].
pub const DEFAULT_EPHEMERAL_DISMISS_DURATION: Duration =
    Duration::from_millis(DEFAULT_EPHEMERAL_DISMISS_MS);

/// Fixed slot key shared by rapid consecutive OTP copy confirmations.
pub const OTP_COPIED_SLOT_KEY: &str = "otp-copied";

/// Sanitized constant specification for an auto-dismissing confirmation notice.
///
/// Structurally omits any plaintext OTP field or window navigation `target`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EphemeralNoticeSpec {
    pub slot_key: &'static str,
    pub title: &'static str,
    pub body: &'static str,
    pub dismiss_after: Duration,
}

impl EphemeralNoticeSpec {
    /// Static sanitized spec emitted after an OTP code has been written to
    /// the concealed system clipboard and its `Zeroizing<String>` dropped.
    pub const fn otp_copied() -> Self {
        Self {
            slot_key: OTP_COPIED_SLOT_KEY,
            title: "已复制验证码",
            body: "验证码已复制到剪贴板，可直接粘贴",
            dismiss_after: DEFAULT_EPHEMERAL_DISMISS_DURATION,
        }
    }
}

#[derive(Debug, Default)]
struct DismissSlotEntry {
    generation: u64,
    abort_handle: Option<AbortHandle>,
}

/// Per-slot generation guard and timer cancellation tracker for ephemeral
/// notices.
///
/// Rapid consecutive copies increment `generation` and abort any prior pending
/// 3-second removal task so stale timers can never dismiss a newer banner.
#[derive(Debug, Default)]
pub struct EphemeralDismissTracker {
    slots: HashMap<String, DismissSlotEntry>,
}

impl EphemeralDismissTracker {
    /// Advance `slot_key` to a fresh monotonically increasing generation and
    /// abort any previously scheduled dismiss task for that slot.
    pub fn begin_generation(&mut self, slot_key: &str) -> u64 {
        let entry = self.slots.entry(slot_key.to_owned()).or_default();
        if let Some(previous) = entry.abort_handle.take() {
            previous.abort();
        }
        entry.generation = entry.generation.saturating_add(1);
        entry.generation
    }

    /// Attach `abort_handle` only if `generation` is still the active
    /// generation for `slot_key`; otherwise immediately aborts `abort_handle`.
    pub fn register_dismiss_task(
        &mut self,
        slot_key: &str,
        generation: u64,
        abort_handle: AbortHandle,
    ) -> bool {
        let Some(entry) = self.slots.get_mut(slot_key) else {
            abort_handle.abort();
            return false;
        };
        if entry.generation != generation {
            abort_handle.abort();
            return false;
        }
        if let Some(previous) = entry.abort_handle.take() {
            previous.abort();
        }
        entry.abort_handle = Some(abort_handle);
        true
    }

    /// Returns `true` iff `generation` is still the active generation for
    /// `slot_key`.
    pub fn is_current(&self, slot_key: &str, generation: u64) -> bool {
        self.slots
            .get(slot_key)
            .is_some_and(|entry| entry.generation == generation)
    }

    /// Complete a 3-second dismiss timer only if `generation` is still current.
    ///
    /// Clears the stored `AbortHandle` and returns `true` when the caller may
    /// safely remove the OS notification; returns `false` if superseded by a
    /// newer generation.
    pub fn complete_generation(
        &mut self,
        slot_key: &str,
        generation: u64,
    ) -> bool {
        let Some(entry) = self.slots.get_mut(slot_key) else {
            return false;
        };
        if entry.generation != generation {
            return false;
        }
        entry.abort_handle = None;
        true
    }

    #[cfg(test)]
    pub(crate) fn current_generation(&self, slot_key: &str) -> Option<u64> {
        self.slots.get(slot_key).map(|entry| entry.generation)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn ephemeral_notice_spec_has_3s_default_and_static_sanitized_copy() {
        assert_eq!(DEFAULT_EPHEMERAL_DISMISS_MS, 3_000);
        let spec = EphemeralNoticeSpec::otp_copied();
        assert_eq!(spec.slot_key, OTP_COPIED_SLOT_KEY);
        assert_eq!(spec.title, "已复制验证码");
        assert_eq!(spec.body, "验证码已复制到剪贴板，可直接粘贴");
        assert_eq!(spec.dismiss_after, Duration::from_secs(3));
    }

    #[test]
    fn tracker_aborts_stale_timer_on_rapid_retrigger_and_guards_generation() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("tokio rt");

        rt.block_on(async {
            let tracker = Arc::new(std::sync::Mutex::new(
                EphemeralDismissTracker::default(),
            ));
            let dismissed = Arc::new(AtomicUsize::new(0));

            let gen1 = tracker
                .lock()
                .expect("lock")
                .begin_generation(OTP_COPIED_SLOT_KEY);
            assert_eq!(gen1, 1);

            let tracker_1 = tracker.clone();
            let dismissed_1 = dismissed.clone();
            let task1 = tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(40)).await;
                if tracker_1
                    .lock()
                    .expect("lock")
                    .complete_generation(OTP_COPIED_SLOT_KEY, gen1)
                {
                    dismissed_1.fetch_add(1, Ordering::SeqCst);
                }
            });
            assert!(tracker.lock().expect("lock").register_dismiss_task(
                OTP_COPIED_SLOT_KEY,
                gen1,
                task1.abort_handle(),
            ));

            // Rapid second click supersedes generation 1 before 40ms elapses.
            let gen2 = tracker
                .lock()
                .expect("lock")
                .begin_generation(OTP_COPIED_SLOT_KEY);
            assert_eq!(gen2, 2);
            assert!(
                !tracker
                    .lock()
                    .expect("lock")
                    .is_current(OTP_COPIED_SLOT_KEY, gen1)
            );
            assert!(
                tracker
                    .lock()
                    .expect("lock")
                    .is_current(OTP_COPIED_SLOT_KEY, gen2)
            );

            // Attempting to register a stale generation task immediately aborts it.
            let stale_task = tokio::spawn(async {
                tokio::time::sleep(Duration::from_secs(10)).await;
            });
            let stale_handle = stale_task.abort_handle();
            assert!(!tracker.lock().expect("lock").register_dismiss_task(
                OTP_COPIED_SLOT_KEY,
                gen1,
                stale_handle,
            ));
            let stale_res = stale_task.await;
            assert!(
                stale_res
                    .expect_err("stale task must be aborted")
                    .is_cancelled()
            );

            let tracker_2 = tracker.clone();
            let dismissed_2 = dismissed.clone();
            let task2 = tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(80)).await;
                if tracker_2
                    .lock()
                    .expect("lock")
                    .complete_generation(OTP_COPIED_SLOT_KEY, gen2)
                {
                    dismissed_2.fetch_add(1, Ordering::SeqCst);
                }
            });
            assert!(tracker.lock().expect("lock").register_dismiss_task(
                OTP_COPIED_SLOT_KEY,
                gen2,
                task2.abort_handle(),
            ));

            let res1 = task1.await;
            assert!(
                res1.expect_err("gen1 timer must be aborted").is_cancelled()
            );
            assert_eq!(dismissed.load(Ordering::SeqCst), 0);

            task2.await.expect("gen2 timer completes cleanly");
            assert_eq!(dismissed.load(Ordering::SeqCst), 1);
            assert_eq!(
                tracker
                    .lock()
                    .expect("lock")
                    .current_generation(OTP_COPIED_SLOT_KEY),
                Some(2)
            );
        });
    }
}
