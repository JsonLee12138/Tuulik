//! Bounded short-TTL in-memory OTP cache and concealed clipboard writer.
//!
//! Plaintext OTP codes never cross into OS notification metadata (`userInfo`,
//! `WinRT` toast XML arguments, D-Bus `hints`), disk files, or logs.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::time::{Duration, Instant};

use tuulik_core::NotificationTarget;
use zeroize::Zeroizing;

/// Upper bound on retained `(notification_id -> OTP)` entries in memory.
pub(crate) const MAX_OTP_CACHE_ENTRIES: usize = 64;

/// Maximum lifetime of an in-memory OTP quick-copy entry (5 minutes).
pub(crate) const OTP_CACHE_TTL: Duration = Duration::from_mins(5);

#[derive(Debug)]
struct OtpCacheEntry {
    code: Zeroizing<String>,
    expires_at: Instant,
    target: Option<NotificationTarget>,
}

/// Outcome of consuming an OTP entry from [`BoundedOtpCache`].
#[derive(Debug)]
pub(crate) enum OtpCopyLookup {
    Hit {
        code: Zeroizing<String>,
        target: Option<NotificationTarget>,
    },
    Expired {
        target: Option<NotificationTarget>,
    },
    Miss,
}

/// Bounded FIFO + short-TTL in-memory OTP table with single-use consumption
/// and automatic `Zeroizing` drop cleanup.
#[derive(Debug, Default)]
pub(crate) struct BoundedOtpCache {
    order: VecDeque<String>,
    entries: HashMap<String, OtpCacheEntry>,
}

impl BoundedOtpCache {
    /// Remove all entries whose `expires_at <= now`, zeroizing their secret
    /// code buffers on drop.
    pub(crate) fn prune_expired(&mut self, now: Instant) -> usize {
        let mut removed = 0_usize;
        self.entries.retain(|_, entry| {
            let keep = entry.expires_at > now;
            if !keep {
                removed += 1;
            }
            keep
        });
        if removed > 0 {
            self.order.retain(|id| self.entries.contains_key(id));
        }
        removed
    }

    /// Insert a new OTP code bound to `notification_id` with a 300s TTL.
    ///
    /// Lazily prunes expired entries first, then enforces the 64-entry FIFO cap.
    pub(crate) fn insert(
        &mut self,
        notification_id: String,
        code: String,
        target: Option<NotificationTarget>,
        now: Instant,
    ) {
        self.prune_expired(now);

        if self.entries.contains_key(&notification_id) {
            self.order.retain(|id| id != &notification_id);
        }
        while self.entries.len() >= MAX_OTP_CACHE_ENTRIES {
            if let Some(oldest) = self.order.pop_front() {
                let _ = self.entries.remove(&oldest);
            } else {
                break;
            }
        }
        self.order.push_back(notification_id.clone());
        self.entries.insert(
            notification_id,
            OtpCacheEntry {
                code: Zeroizing::new(code),
                expires_at: now + OTP_CACHE_TTL,
                target,
            },
        );
    }

    /// Single-use consumption of a cached OTP code at `now`.
    ///
    /// Always removes the entry immediately (even if expired) so secrets are
    /// zeroized on drop and cannot be replayed.
    #[cfg(test)]
    pub(crate) fn take(
        &mut self,
        notification_id: &str,
        now: Instant,
    ) -> Option<Zeroizing<String>> {
        match self.take_for_copy(notification_id, now) {
            OtpCopyLookup::Hit { code, .. } => Some(code),
            OtpCopyLookup::Expired { .. } | OtpCopyLookup::Miss => None,
        }
    }

    /// Single-use consumption returning either the active `Zeroizing<String>`
    /// code or any preserved navigation `target` on expiry.
    pub(crate) fn take_for_copy(
        &mut self,
        notification_id: &str,
        now: Instant,
    ) -> OtpCopyLookup {
        let removed = self.entries.remove(notification_id);
        self.order.retain(|id| id != notification_id);
        self.prune_expired(now);

        match removed {
            Some(entry) if entry.expires_at > now => OtpCopyLookup::Hit {
                code: entry.code,
                target: entry.target,
            },
            Some(entry) => OtpCopyLookup::Expired {
                target: entry.target,
            },
            None => OtpCopyLookup::Miss,
        }
    }

    /// Remove an entry without consuming it (e.g. if native delivery failed).
    pub(crate) fn remove(&mut self, notification_id: &str) {
        let _ = self.entries.remove(notification_id);
        self.order.retain(|id| id != notification_id);
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Platform clipboard writer enforcing transient/concealed history-opt-out
/// metadata so copied OTP codes are not archived by OS clipboard history.
pub(crate) trait ClipboardWriter: Send + Sync + fmt::Debug {
    fn write_concealed_text(
        &self,
        app_handle: Option<&tauri::AppHandle>,
        text: &str,
    ) -> Result<(), String>;
}

/// Default OS-native [`ClipboardWriter`] implementation.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SystemClipboardWriter;

impl ClipboardWriter for SystemClipboardWriter {
    fn write_concealed_text(
        &self,
        app_handle: Option<&tauri::AppHandle>,
        text: &str,
    ) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        {
            super::macos::write_concealed_clipboard(app_handle, text)
        }
        #[cfg(target_os = "windows")]
        {
            let _ = app_handle;
            super::windows::write_concealed_clipboard(text)
        }
        #[cfg(target_os = "linux")]
        {
            let _ = app_handle;
            super::linux::write_concealed_clipboard(text)
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "windows",
            target_os = "linux"
        )))]
        {
            let _ = (app_handle, text);
            Err("unsupported desktop platform for clipboard".to_owned())
        }
    }
}
