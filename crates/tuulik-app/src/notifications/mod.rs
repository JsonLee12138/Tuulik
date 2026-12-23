//! Tri-platform GUI system notification sink with bounded route tracking,
//! zero-`WebView` safe activation/reconstruction, and graceful headless fallback.

mod ephemeral;
mod icon_sync;
#[cfg(target_os = "linux")]
mod linux;
mod linux_plan;
#[cfg(target_os = "macos")]
mod macos;
mod otp_cache;
mod quick_reply;
mod win_toast;
#[cfg(target_os = "windows")]
mod windows;

pub(crate) use self::otp_cache::ClipboardWriter;
pub use ephemeral::{
    DEFAULT_EPHEMERAL_DISMISS_DURATION, DEFAULT_EPHEMERAL_DISMISS_MS,
    EphemeralDismissTracker, EphemeralNoticeSpec, OTP_COPIED_SLOT_KEY,
};
pub use icon_sync::sync_notification_icon;

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager};
use tuulik_core::{
    CopyMessageOtpResponseDto, CoreError, DigestBatchPayload,
    DigestDeliveryMode, NotificationActionIntent, NotificationPayload,
    NotificationSink, NotificationTarget, NotificationTargetKind, Urgency,
};
use tuulik_daemon::platform::{AppChannel, DesktopEnv};
use tuulik_daemon::{DaemonEvent, DesktopNotificationSink};
use zeroize::Zeroizing;

use self::otp_cache::{BoundedOtpCache, OtpCopyLookup, SystemClipboardWriter};

use crate::ipc_client::DaemonBridge;
use crate::lifecycle::MAIN_WINDOW_LABEL;

/// Environment variable disabling OS notification delivery when set to `"1"`.
pub const ENV_DISABLE_OS_NOTIFICATIONS: &str =
    "TUULIK_DISABLE_OS_NOTIFICATIONS";

/// Canonical application / bundle / AUMID identifier for Tuulik on the
/// compiled release channel (`dev`, `beta`, or `stable`).
pub const TUULIK_APP_ID: &str = AppChannel::compiled().bundle_id();

/// Tauri event emitted when `tuulik-daemon` publishes a [`tuulik_daemon::DaemonEvent`].
pub const EVENT_DAEMON_EVENT: &str = "tuulik://daemon-event";

/// Tauri event emitted when the user clicks a system notification on an open window.
pub const EVENT_NOTIFICATION_NAVIGATE: &str = "tuulik://notification-navigate";

/// Upper bound on retained `(notification_id -> NotificationTarget)` route mappings.
pub const MAX_BOUNDED_ROUTE_ENTRIES: usize = 256;

/// OS notification authorization state reported to the frontend permission guide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OsNotificationPermissionStatus {
    Granted,
    Denied,
    NotDetermined,
    Unsupported,
}

/// Deep-link navigation event delivered to the frontend via
/// `consume_pending_notification_target` or `tuulik://notification-navigate`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationNavigationEvent {
    pub notification_id: String,
    pub target: NotificationTarget,
}

#[derive(Debug, Default)]
struct BoundedRouteMap {
    order: VecDeque<String>,
    entries: HashMap<String, NotificationTarget>,
}

impl BoundedRouteMap {
    fn insert(&mut self, notification_id: String, target: NotificationTarget) {
        if let std::collections::hash_map::Entry::Occupied(mut entry) =
            self.entries.entry(notification_id.clone())
        {
            entry.insert(target);
            return;
        }
        while self.entries.len() >= MAX_BOUNDED_ROUTE_ENTRIES {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            } else {
                break;
            }
        }
        self.order.push_back(notification_id.clone());
        self.entries.insert(notification_id, target);
    }

    fn get(&self, notification_id: &str) -> Option<NotificationTarget> {
        self.entries.get(notification_id).cloned()
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

#[derive(Default)]
struct PlatformHostSlot {
    #[cfg(target_os = "macos")]
    macos: Option<macos::MacOsNotificationHost>,
    #[cfg(target_os = "linux")]
    linux: Option<linux::LinuxNotificationHost>,
    #[cfg(target_os = "windows")]
    windows: windows::WindowsNotificationHost,
}

impl fmt::Debug for PlatformHostSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PlatformHostSlot").finish_non_exhaustive()
    }
}

/// Returns whether the current process has native notification identity.
///
/// On macOS this requires running inside a `.app` bundle with a
/// `CFBundleIdentifier` so `UNUserNotificationCenter` never throws
/// `NSInternalInconsistencyException`.
#[cfg_attr(
    not(target_os = "macos"),
    expect(
        clippy::missing_const_for_fn,
        reason = "macOS checks NSBundle::mainBundle at runtime"
    )
)]
pub fn has_native_notification_identity() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::has_bundle_identifier()
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

/// Returns `true` when `TUULIK_DISABLE_OS_NOTIFICATIONS=1`.
pub fn os_notifications_disabled() -> bool {
    std::env::var(ENV_DISABLE_OS_NOTIFICATIONS)
        .is_ok_and(|value| value.trim() == "1")
}

trait NativeDeliverer: Send + Sync + fmt::Debug {
    fn can_deliver_native(&self, sink: &GuiNotificationSink) -> bool;

    fn can_deliver_ephemeral(&self, sink: &GuiNotificationSink) -> bool {
        self.can_deliver_native(sink)
    }

    fn deliver(
        &self,
        sink: &GuiNotificationSink,
        notification_id: &str,
        payload: &NotificationPayload,
    ) -> Result<(), String>;

    fn deliver_ephemeral(
        &self,
        _sink: &GuiNotificationSink,
        _spec: &EphemeralNoticeSpec,
    ) -> Result<(), String> {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct OsNativeDeliverer;

impl NativeDeliverer for OsNativeDeliverer {
    fn can_deliver_native(&self, sink: &GuiNotificationSink) -> bool {
        sink.app_handle.get().is_some() && has_native_notification_identity()
    }

    fn can_deliver_ephemeral(&self, sink: &GuiNotificationSink) -> bool {
        if !self.can_deliver_native(sink) {
            return false;
        }
        #[cfg(target_os = "macos")]
        {
            macos::has_ephemeral_permission_sync()
        }
        #[cfg(not(target_os = "macos"))]
        {
            true
        }
    }

    fn deliver(
        &self,
        sink: &GuiNotificationSink,
        notification_id: &str,
        payload: &NotificationPayload,
    ) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        {
            let _ = sink;
            macos::deliver_native_notification(notification_id, payload)
        }
        #[cfg(target_os = "linux")]
        {
            let host = sink
                .platform_host
                .lock()
                .ok()
                .and_then(|guard| guard.linux.clone());
            linux::deliver_native_notification(
                host.as_ref(),
                notification_id,
                payload,
            )
        }
        #[cfg(target_os = "windows")]
        {
            let weak_sink = sink.self_weak.get().cloned().unwrap_or_default();
            windows::deliver_native_notification(
                weak_sink,
                notification_id,
                payload,
            )
            .map(|toast| {
                if let Ok(mut slot) = sink.platform_host.lock() {
                    slot.windows.retain_toast(toast);
                }
            })
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "linux",
            target_os = "windows"
        )))]
        {
            let _ = (sink, notification_id, payload);
            Err("unsupported desktop platform".to_owned())
        }
    }

    fn deliver_ephemeral(
        &self,
        sink: &GuiNotificationSink,
        spec: &EphemeralNoticeSpec,
    ) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        {
            macos::deliver_ephemeral_notice(spec, &sink.ephemeral_tracker)
        }
        #[cfg(target_os = "linux")]
        {
            let host = sink
                .platform_host
                .lock()
                .ok()
                .and_then(|guard| guard.linux.clone());
            linux::deliver_ephemeral_notice(
                host.as_ref(),
                spec,
                &sink.ephemeral_tracker,
            )
        }
        #[cfg(target_os = "windows")]
        {
            let weak_sink = sink.self_weak.get().cloned().unwrap_or_default();
            windows::deliver_ephemeral_notice(
                weak_sink,
                spec,
                &sink.ephemeral_tracker,
            )
            .map(|toast| {
                if let Ok(mut slot) = sink.platform_host.lock() {
                    slot.windows.retain_ephemeral_toast(toast);
                }
            })
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "linux",
            target_os = "windows"
        )))]
        {
            let _ = (sink, spec);
            Err("unsupported desktop platform".to_owned())
        }
    }
}

/// Outcome returned by [`GuiNotificationSink::handle_copy_otp`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OtpCopyOutcome {
    CopiedSilently,
    FallbackActivated(NotificationNavigationEvent),
}

/// GUI-hosted [`NotificationSink`] shared between the embedded daemon runtime
/// and Tauri's `AppState`.
///
/// Constructed before [`crate::embedded_runtime::EmbeddedDaemonBridge`] starts
/// to break the startup dependency cycle; `attach_app_handle` completes binding
/// once `tauri::Builder::setup` runs on the main thread.
pub struct GuiNotificationSink {
    self_weak: OnceLock<Weak<Self>>,
    app_handle: OnceLock<tauri::AppHandle>,
    bridge: OnceLock<Weak<dyn DaemonBridge>>,
    pending_target: Mutex<Option<NotificationNavigationEvent>>,
    routes: Mutex<BoundedRouteMap>,
    otp_cache: Mutex<BoundedOtpCache>,
    ephemeral_tracker: Arc<Mutex<EphemeralDismissTracker>>,
    clipboard: Arc<dyn ClipboardWriter>,
    native_deliverer: Arc<dyn NativeDeliverer>,
    fallback: Arc<dyn NotificationSink>,
    platform_host: Mutex<PlatformHostSlot>,
}

impl fmt::Debug for GuiNotificationSink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let has_bridge = self
            .bridge
            .get()
            .is_some_and(|weak| weak.strong_count() > 0);
        f.debug_struct("GuiNotificationSink")
            .field("has_app_handle", &self.app_handle.get().is_some())
            .field("has_bridge", &has_bridge)
            .finish_non_exhaustive()
    }
}

impl GuiNotificationSink {
    /// Construct a GUI notification sink backed by [`DesktopNotificationSink`]
    /// as its headless/non-bundle fallback.
    pub fn new() -> Arc<Self> {
        Self::with_fallback(Arc::new(DesktopNotificationSink::new(
            DesktopEnv::current(),
        )))
    }

    /// Construct a GUI notification sink with an explicit fallback
    /// [`NotificationSink`] (used in unit tests).
    pub fn with_fallback(fallback: Arc<dyn NotificationSink>) -> Arc<Self> {
        Self::with_components(
            fallback,
            Arc::new(SystemClipboardWriter),
            Arc::new(OsNativeDeliverer),
        )
    }

    #[cfg(test)]
    pub(crate) fn with_test_clipboard(
        clipboard: Arc<dyn ClipboardWriter>,
    ) -> Arc<Self> {
        Self::with_components(
            Arc::new(DesktopNotificationSink::new(DesktopEnv::current())),
            clipboard,
            Arc::new(OsNativeDeliverer),
        )
    }

    fn with_components(
        fallback: Arc<dyn NotificationSink>,
        clipboard: Arc<dyn ClipboardWriter>,
        native_deliverer: Arc<dyn NativeDeliverer>,
    ) -> Arc<Self> {
        let sink = Arc::new(Self {
            self_weak: OnceLock::new(),
            app_handle: OnceLock::new(),
            bridge: OnceLock::new(),
            pending_target: Mutex::new(None),
            routes: Mutex::new(BoundedRouteMap::default()),
            otp_cache: Mutex::new(BoundedOtpCache::default()),
            ephemeral_tracker: Arc::new(Mutex::new(
                EphemeralDismissTracker::default(),
            )),
            clipboard,
            native_deliverer,
            fallback,
            platform_host: Mutex::new(PlatformHostSlot::default()),
        });
        let _ = sink.self_weak.set(Arc::downgrade(&sink));
        sink
    }

    /// Register native OS notification delegates/identities on the GUI main
    /// thread before [`Self::attach_app_handle`] or any notification dispatch.
    #[cfg_attr(
        target_os = "linux",
        expect(
            clippy::missing_const_for_fn,
            reason = "macOS and Windows register native delegates at runtime"
        )
    )]
    pub fn register_native_delegate_on_main_thread(self: &Arc<Self>) {
        #[cfg(target_os = "macos")]
        if let Some(host) = macos::register_delegate(self)
            && let Ok(mut slot) = self.platform_host.lock()
        {
            slot.macos = Some(host);
        }

        #[cfg(target_os = "windows")]
        if let Ok(mut slot) = self.platform_host.lock()
            && !slot.windows.ready
        {
            windows::ensure_aumid_registered();
            slot.windows.ready = true;
        }
    }

    /// Attach the live Tauri [`tauri::AppHandle`] and [`DaemonBridge`] after
    /// `setup` registers platform delegates.
    ///
    /// Stores only a [`Weak`] reference to `bridge` so `GuiNotificationSink`
    /// (held by `EmbeddedDaemonBridge` -> `TuulikService`) never forms a strong
    /// `Arc` cycle preventing `EmbeddedDaemonBridge::drop`.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "PR 0 attach_runtime contract accepts owned Arc<dyn DaemonBridge> before downgrading to Weak"
    )]
    pub fn attach_runtime(
        self: &Arc<Self>,
        app_handle: tauri::AppHandle,
        bridge: Arc<dyn DaemonBridge>,
    ) {
        self.attach_bridge(&bridge);
        self.attach_app_handle(app_handle);
    }

    pub(crate) fn attach_bridge(&self, bridge: &Arc<dyn DaemonBridge>) {
        let _ = self.bridge.set(Arc::downgrade(bridge));
    }

    /// Return the attached [`DaemonBridge`] while the runtime bridge is alive.
    pub fn bridge(&self) -> Option<Arc<dyn DaemonBridge>> {
        self.bridge.get().and_then(Weak::upgrade)
    }

    /// Backward-compatible wrapper attaching only [`tauri::AppHandle`].
    pub fn attach_app_handle(self: &Arc<Self>, app_handle: tauri::AppHandle) {
        let _ = self.app_handle.set(app_handle);

        #[cfg(target_os = "linux")]
        if let Ok(mut slot) = self.platform_host.lock()
            && slot.linux.is_none()
        {
            slot.linux = linux::start_dbus_host(self);
        }
    }

    /// Atomically consume any pending deep-link target queued by a system
    /// notification click (e.g. during cold-start / Zero-WebView rebuild).
    pub fn consume_pending_target(
        &self,
    ) -> Option<NotificationNavigationEvent> {
        self.pending_target.lock().ok()?.take()
    }

    /// Resolve the stored or fallback [`NotificationTarget`] for
    /// `notification_id` without activating the main window.
    pub fn resolve_route_or_fallback(
        &self,
        notification_id: &str,
        fallback_target: Option<NotificationTarget>,
    ) -> NotificationTarget {
        self.routes
            .lock()
            .ok()
            .and_then(|map| map.get(notification_id))
            .or(fallback_target)
            .unwrap_or_else(default_fallback_target)
    }

    /// Trigger an inline notification quick reply asynchronously without
    /// activating or stealing focus to the main window.
    pub fn spawn_inline_quick_reply(
        self: &Arc<Self>,
        notification_id: &str,
        fallback_target: Option<NotificationTarget>,
        reply_text: String,
    ) {
        quick_reply::dispatch_inline_quick_reply_bg(
            Arc::downgrade(self),
            notification_id.to_owned(),
            fallback_target,
            reply_text,
        );
    }

    /// Handle a native OS notification activation with an explicit action
    /// intent override (used by Linux D-Bus `"quick_reply"` -> `OpenQuickReply`).
    pub fn handle_notification_activated_with_intent(
        &self,
        notification_id: &str,
        action_intent: Option<NotificationActionIntent>,
    ) -> NotificationNavigationEvent {
        let mut target = self.resolve_route_or_fallback(notification_id, None);
        if let Some(intent) = action_intent {
            target.action_intent = Some(intent);
        }
        self.dispatch_activation_event(notification_id, target)
    }

    /// Handle a native OS notification activation for `notification_id`,
    /// preferring the in-memory bounded route map and falling back to any
    /// platform-supplied `fallback_target` (e.g., macOS `userInfo` after cold
    /// restart or route eviction) before degrading to the unified inbox.
    pub fn handle_notification_activated_with_target(
        &self,
        notification_id: &str,
        fallback_target: Option<NotificationTarget>,
    ) -> NotificationNavigationEvent {
        let target =
            self.resolve_route_or_fallback(notification_id, fallback_target);
        self.dispatch_activation_event(notification_id, target)
    }

    fn dispatch_activation_event(
        &self,
        notification_id: &str,
        target: NotificationTarget,
    ) -> NotificationNavigationEvent {
        let event = NotificationNavigationEvent {
            notification_id: notification_id.to_owned(),
            target,
        };

        if let Ok(mut pending) = self.pending_target.lock() {
            *pending = Some(event.clone());
        }

        if let Some(app) = self.app_handle.get() {
            let app_for_ui = app.clone();
            let event_for_emit = event.clone();
            let _ = app.run_on_main_thread(move || {
                let had_window =
                    app_for_ui.get_webview_window(MAIN_WINDOW_LABEL).is_some();
                run_activation_sequence(
                    || crate::open_or_recreate_main_window(&app_for_ui),
                    bring_app_to_foreground,
                    |window| {
                        let _ = window.show();
                        let _ = window.set_focus();
                    },
                    || {
                        if had_window {
                            let _ = app_for_ui.emit(
                                EVENT_NOTIFICATION_NAVIGATE,
                                &event_for_emit,
                            );
                        }
                    },
                );
            });
        }

        event
    }

    /// Handle a native OS notification activation for `notification_id`.
    ///
    /// Resolves the target from the bounded route map (falling back to the
    /// unified inbox), writes `pending_target`, brings the app to foreground /
    /// recreates the main `WebView` if needed, and emits
    /// `tuulik://notification-navigate` if a window is already open.
    pub fn handle_notification_activated(
        &self,
        notification_id: &str,
    ) -> NotificationNavigationEvent {
        self.handle_notification_activated_with_target(notification_id, None)
    }

    /// Query the current host OS notification permission status.
    pub fn permission_status(&self) -> OsNotificationPermissionStatus {
        if os_notifications_disabled() || !has_native_notification_identity() {
            return OsNotificationPermissionStatus::Unsupported;
        }
        #[cfg(target_os = "macos")]
        {
            macos::query_permission_status()
        }
        #[cfg(not(target_os = "macos"))]
        {
            OsNotificationPermissionStatus::Granted
        }
    }

    /// Request OS notification permission once when `NotDetermined` (never
    /// nags if already `Denied`).
    pub fn request_permission(&self) -> OsNotificationPermissionStatus {
        if os_notifications_disabled() || !has_native_notification_identity() {
            return OsNotificationPermissionStatus::Unsupported;
        }
        #[cfg(target_os = "macos")]
        {
            macos::request_permission_once()
        }
        #[cfg(not(target_os = "macos"))]
        {
            OsNotificationPermissionStatus::Granted
        }
    }

    /// Open host OS notification settings pane for Tuulik when supported.
    pub fn open_os_notification_settings(&self) -> Result<bool, String> {
        if cfg!(test) || os_notifications_disabled() {
            return Ok(false);
        }
        #[cfg(target_os = "macos")]
        {
            macos::open_notification_settings()
        }
        #[cfg(target_os = "linux")]
        {
            linux::open_notification_settings()
        }
        #[cfg(target_os = "windows")]
        {
            windows::open_notification_settings()
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "linux",
            target_os = "windows"
        )))]
        {
            Ok(false)
        }
    }

    /// Handle a native OS notification `"复制验证码"` action button click
    /// without activating or stealing focus from the user's active app.
    ///
    /// Falls back to opening/focusing the original email + emitting an in-app
    /// toast when the OTP entry is missing, expired, or clipboard write fails.
    pub fn handle_copy_otp(
        &self,
        notification_id: &str,
        fallback_target: Option<NotificationTarget>,
    ) -> OtpCopyOutcome {
        let lookup = self
            .otp_cache
            .lock()
            .map_or(OtpCopyLookup::Miss, |mut cache| {
                cache.take_for_copy(notification_id, Instant::now())
            });

        match lookup {
            OtpCopyLookup::Hit { code, target } => {
                let write_res = self
                    .clipboard
                    .write_concealed_text(self.app_handle.get(), code.as_str());
                drop(code);
                match write_res {
                    Ok(()) => {
                        let _ = self.send_ephemeral_otp_copied_notice();
                        if let Some(msg_id) = target
                            .or(fallback_target)
                            .and_then(|t| t.message_id)
                            && let Some(bridge) = self.bridge()
                        {
                            let app_handle = self.app_handle.get().cloned();
                            let spawned = std::thread::Builder::new()
                                .name("tuulik-otp-mark-read".to_owned())
                                .spawn(move || {
                                    if let Err(err) = bridge
                                        .mark_message_read(&msg_id, true)
                                    {
                                        tracing::warn!(
                                            message_id = %msg_id,
                                            error = %err,
                                            "failed marking message read after OTP copy"
                                        );
                                    } else if let Some(app) = app_handle {
                                        let _ = app.emit(
                                            EVENT_DAEMON_EVENT,
                                            &DaemonEvent::ResyncRequired {
                                                lagged: 0,
                                            },
                                        );
                                    }
                                });
                            if let Err(err) = spawned {
                                tracing::warn!(
                                    error = %err,
                                    "failed spawning OTP mark-read task"
                                );
                            }
                        }
                        OtpCopyOutcome::CopiedSilently
                    }
                    Err(err) => {
                        tracing::warn!(
                            notification_id = %notification_id,
                            error = %err,
                            "concealed clipboard write failed; opening original message"
                        );
                        self.activate_otp_fallback(
                            notification_id,
                            target.or(fallback_target),
                            "验证码快捷复制失败",
                            "无法写入系统剪贴板，已为你打开原邮件",
                        )
                    }
                }
            }
            OtpCopyLookup::Expired { target } => self.activate_otp_fallback(
                notification_id,
                target.or(fallback_target),
                "验证码快捷复制已失效",
                "验证码快捷复制已过期，已为你打开原邮件",
            ),
            OtpCopyLookup::Miss => self.activate_otp_fallback(
                notification_id,
                fallback_target,
                "验证码快捷复制已失效",
                "验证码快捷复制已过期，已为你打开原邮件",
            ),
        }
    }

    /// Dispatch a sanitized 3-second auto-dismiss confirmation notice after
    /// an OTP code is copied to the system clipboard.
    ///
    /// Returns `true` when native OS notification delivery succeeded or was
    /// scheduled; returns `false` when OS notifications are disabled, lack
    /// native bundle/host identity, or delivery fails.
    pub fn send_ephemeral_otp_copied_notice(&self) -> bool {
        if os_notifications_disabled()
            || !self.native_deliverer.can_deliver_native(self)
        {
            return false;
        }
        let spec = EphemeralNoticeSpec::otp_copied();
        if let Err(reason) =
            self.native_deliverer.deliver_ephemeral(self, &spec)
        {
            tracing::warn!(
                error = %reason,
                "ephemeral OTP copied notification unavailable"
            );
            return false;
        }
        true
    }

    /// Write an in-process `Zeroizing<String>` OTP secret to the concealed OS
    /// clipboard, immediately drop the plaintext buffer, and dispatch the
    /// sanitized 3-second native confirmation notice when available.
    ///
    /// Returns [`CopyMessageOtpResponseDto`] carrying only boolean status flags
    /// (zero plaintext OTP ever leaves this boundary).
    pub fn copy_otp_secret_to_clipboard_and_notify(
        &self,
        secret: Zeroizing<String>,
    ) -> Result<CopyMessageOtpResponseDto, String> {
        let write_res = self
            .clipboard
            .write_concealed_text(self.app_handle.get(), secret.as_str());
        drop(secret);
        write_res?;

        let native_notice_sent = !os_notifications_disabled()
            && self.native_deliverer.can_deliver_ephemeral(self)
            && self.send_ephemeral_otp_copied_notice();

        Ok(CopyMessageOtpResponseDto {
            copied: true,
            native_notice_sent,
            fallback_toast_required: !native_notice_sent,
        })
    }

    /// Write a generic in-process secret (e.g. saved AI API key or credential)
    /// to the concealed OS clipboard and immediately drop the plaintext buffer.
    pub fn copy_secret_to_clipboard_concealed(
        &self,
        secret: Zeroizing<String>,
    ) -> Result<(), String> {
        let write_res = self
            .clipboard
            .write_concealed_text(self.app_handle.get(), secret.as_str());
        drop(secret);
        write_res
    }

    fn activate_otp_fallback(
        &self,
        notification_id: &str,
        target: Option<NotificationTarget>,
        title: &str,
        description: &str,
    ) -> OtpCopyOutcome {
        let nav_event = self
            .handle_notification_activated_with_target(notification_id, target);
        if let Some(app) = self.app_handle.get() {
            let toast_event = DaemonEvent::NotificationToast {
                kind: "info".to_owned(),
                title: title.to_owned(),
                description: description.to_owned(),
            };
            let _ = app.emit(EVENT_DAEMON_EVENT, &toast_event);
        }
        OtpCopyOutcome::FallbackActivated(nav_event)
    }

    fn record_route(
        &self,
        notification_id: String,
        target: Option<NotificationTarget>,
    ) {
        let resolved = target.unwrap_or_else(default_fallback_target);
        if let Ok(mut routes) = self.routes.lock() {
            routes.insert(notification_id, resolved);
        }
    }

    fn deliver_single_native_or_err(
        &self,
        payload: &NotificationPayload,
    ) -> Result<(), String> {
        let notification_id = format!("tuulik-notif-{}", uuid::Uuid::new_v4());
        self.record_route(notification_id.clone(), payload.target.clone());

        let cached_otp = if let Some(otp) =
            payload.otp_code.as_deref().filter(|s| !s.trim().is_empty())
        {
            if let Ok(mut cache) = self.otp_cache.lock() {
                cache.insert(
                    notification_id.clone(),
                    otp.to_owned(),
                    payload.target.clone(),
                    Instant::now(),
                );
            }
            true
        } else {
            false
        };

        let native_res =
            self.native_deliverer
                .deliver(self, &notification_id, payload);
        if native_res.is_err()
            && cached_otp
            && let Ok(mut cache) = self.otp_cache.lock()
        {
            cache.remove(&notification_id);
        }
        native_res
    }
}

impl NotificationSink for GuiNotificationSink {
    fn send(&self, payload: &NotificationPayload) -> Result<(), CoreError> {
        if payload.urgency == Urgency::Silent {
            return Ok(());
        }
        if os_notifications_disabled() {
            return Ok(());
        }
        if !self.native_deliverer.can_deliver_native(self) {
            return self.fallback.send(payload);
        }

        if let Err(reason) = self.deliver_single_native_or_err(payload) {
            tracing::warn!(
                error = %reason,
                "native OS notification delivery unavailable; falling back cleanly"
            );
            return self.fallback.send(payload);
        }

        Ok(())
    }

    fn send_digest_batch(
        &self,
        batch: &DigestBatchPayload,
    ) -> Result<(), CoreError> {
        if batch.items.is_empty() || os_notifications_disabled() {
            return Ok(());
        }
        if !self.native_deliverer.can_deliver_native(self) {
            return self.fallback.send(&batch.summary);
        }
        if cfg!(target_os = "linux")
            || batch.delivery_mode == DigestDeliveryMode::SingleSummaryCard
        {
            return self.send(&batch.summary);
        }

        let cap = batch.max_native_stack.max(1);
        let stack_count = batch.items.len().min(cap);
        let mut delivered_count = 0_usize;

        for (idx, item) in batch.items.iter().take(stack_count).enumerate() {
            let mut item_payload = item.clone();
            item_payload.silent_delivery = idx > 0;
            match self.deliver_single_native_or_err(&item_payload) {
                Ok(()) => delivered_count += 1,
                Err(reason) => {
                    tracing::warn!(
                        error = %reason,
                        index = idx,
                        batch_id = %batch.batch_id,
                        "digest item native delivery failed; continuing batch"
                    );
                }
            }
        }

        if batch.items.len() > cap {
            let mut overflow = batch.summary.clone();
            overflow.silent_delivery = true;
            overflow.digest_batch_id = Some(batch.batch_id.clone());
            if let Some(target) = overflow.target.as_mut() {
                target.action_intent =
                    Some(NotificationActionIntent::OpenDigestBatch);
                target.digest_batch_id = Some(batch.batch_id.clone());
            }
            match self.deliver_single_native_or_err(&overflow) {
                Ok(()) => delivered_count += 1,
                Err(reason) => {
                    tracing::warn!(
                        error = %reason,
                        batch_id = %batch.batch_id,
                        "digest overflow card native delivery failed"
                    );
                }
            }
        }

        if delivered_count >= 1 {
            Ok(())
        } else {
            self.fallback.send(&batch.summary)
        }
    }
}

#[cfg(target_os = "macos")]
const fn target_kind_str(kind: NotificationTargetKind) -> &'static str {
    match kind {
        NotificationTargetKind::Message => "message",
        NotificationTargetKind::Digest => "digest",
        NotificationTargetKind::Account => "account",
    }
}

fn default_fallback_target() -> NotificationTarget {
    NotificationTarget {
        kind: NotificationTargetKind::Account,
        account_id: None,
        folder_role: Some("inbox".to_owned()),
        category_id: None,
        message_id: None,
        action_intent: None,
        digest_batch_id: None,
        failed_reply_id: None,
    }
}

pub(crate) fn run_activation_sequence<W, Ensure, Activate, Focus, Emit>(
    ensure_window: Ensure,
    activate_app: Activate,
    focus_window: Focus,
    emit_navigate: Emit,
) where
    Ensure: FnOnce() -> Option<W>,
    Activate: FnOnce(),
    Focus: FnOnce(&W),
    Emit: FnOnce(),
{
    let window = ensure_window();
    activate_app();
    if let Some(ref win) = window {
        focus_window(win);
    }
    emit_navigate();
}

#[cfg_attr(
    not(target_os = "macos"),
    expect(
        clippy::missing_const_for_fn,
        reason = "macOS activates NSApplication at runtime"
    )
)]
pub(crate) fn bring_app_to_foreground() {
    #[cfg(target_os = "macos")]
    {
        macos::activate_ns_application();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use tuulik_core::{
        CoreError, NotificationPayload, NotificationSink, NotificationTarget,
        NotificationTargetKind, Urgency,
    };

    use super::{
        BoundedRouteMap, ENV_DISABLE_OS_NOTIFICATIONS, GuiNotificationSink,
        MAX_BOUNDED_ROUTE_ENTRIES, has_native_notification_identity,
    };

    #[derive(Debug, Default)]
    struct CaptureSink {
        sent: Mutex<Vec<NotificationPayload>>,
    }

    impl NotificationSink for CaptureSink {
        fn send(&self, payload: &NotificationPayload) -> Result<(), CoreError> {
            self.sent.lock().expect("lock").push(payload.clone());
            Ok(())
        }
    }

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn unattached_sink_routes_to_fallback_and_respects_silent() {
        let _guard = ENV_LOCK.lock().expect("env lock");
        let fallback = Arc::new(CaptureSink::default());
        let sink = GuiNotificationSink::with_fallback(fallback.clone());

        let silent = NotificationPayload {
            title: "Quiet".to_owned(),
            body: "Hidden".to_owned(),
            urgency: Urgency::Silent,
            otp_code: None,
            target: None,
            thread_group_id: None,
            silent_delivery: false,
            reply_capable: false,
            digest_batch_id: None,
        };
        sink.send(&silent).expect("silent ok");
        assert!(fallback.sent.lock().expect("lock").is_empty());

        let instant = NotificationPayload {
            title: "New Mail".to_owned(),
            body: "Body".to_owned(),
            urgency: Urgency::Instant,
            otp_code: None,
            target: Some(NotificationTarget {
                kind: NotificationTargetKind::Message,
                account_id: Some("acc-1".to_owned()),
                folder_role: Some("inbox".to_owned()),
                category_id: Some("work".to_owned()),
                message_id: Some("msg-1".to_owned()),
                action_intent: None,
                digest_batch_id: None,
                failed_reply_id: None,
            }),
            thread_group_id: None,
            silent_delivery: false,
            reply_capable: false,
            digest_batch_id: None,
        };
        sink.send(&instant).expect("fallback ok");
        assert_eq!(fallback.sent.lock().expect("lock").len(), 1);
    }

    #[test]
    fn non_bundle_binary_on_macos_reports_false_identity_without_crashing() {
        let has_id = has_native_notification_identity();
        if cfg!(target_os = "macos") {
            assert!(!has_id);
        } else {
            assert!(has_id);
        }
    }

    #[test]
    fn pending_target_is_consumed_atomically_once_and_route_map_is_bounded() {
        let fallback = Arc::new(CaptureSink::default());
        let sink = GuiNotificationSink::with_fallback(fallback);

        let target = NotificationTarget {
            kind: NotificationTargetKind::Message,
            account_id: Some("acc-42".to_owned()),
            folder_role: Some("inbox".to_owned()),
            category_id: Some("finance".to_owned()),
            message_id: Some("msg-42".to_owned()),
            action_intent: None,
            digest_batch_id: None,
            failed_reply_id: None,
        };
        sink.record_route("notif-42".to_owned(), Some(target.clone()));

        let activated = sink.handle_notification_activated("notif-42");
        assert_eq!(activated.notification_id, "notif-42");
        assert_eq!(activated.target, target);

        let first = sink.consume_pending_target();
        assert_eq!(first, Some(activated));
        assert!(
            sink.consume_pending_target().is_none(),
            "second consume_pending_target must return None"
        );

        let mut map = BoundedRouteMap::default();
        for idx in 0..(MAX_BOUNDED_ROUTE_ENTRIES + 20) {
            map.insert(
                format!("n-{idx}"),
                NotificationTarget {
                    kind: NotificationTargetKind::Message,
                    account_id: None,
                    folder_role: Some("inbox".to_owned()),
                    category_id: None,
                    message_id: Some(format!("m-{idx}")),
                    action_intent: None,
                    digest_batch_id: None,
                    failed_reply_id: None,
                },
            );
        }
        assert_eq!(map.len(), MAX_BOUNDED_ROUTE_ENTRIES);
        assert!(map.get("n-0").is_none());
        assert!(map.get("n-275").is_some());
    }

    #[test]
    fn fallback_target_preserves_deep_link_after_cold_restart_or_eviction() {
        let sink = GuiNotificationSink::with_fallback(Arc::new(
            CaptureSink::default(),
        ));
        let persisted_target = NotificationTarget {
            kind: NotificationTargetKind::Message,
            account_id: Some("acc-cold".to_owned()),
            folder_role: Some("inbox".to_owned()),
            category_id: Some("finance".to_owned()),
            message_id: Some("msg-cold-1".to_owned()),
            action_intent: None,
            digest_batch_id: None,
            failed_reply_id: None,
        };

        // Simulate app restart or route eviction where `routes` no longer holds the ID,
        // yet native payload metadata (`userInfo`) supplied `persisted_target`.
        let recovered = sink.handle_notification_activated_with_target(
            "evicted-or-cold-notif",
            Some(persisted_target.clone()),
        );
        assert_eq!(recovered.target, persisted_target);
        assert_eq!(sink.consume_pending_target(), Some(recovered));

        // Missing both route map entry and native fallback degrades safely to inbox.
        let degraded =
            sink.handle_notification_activated_with_target("unknown-id", None);
        assert_eq!(degraded.target.kind, NotificationTargetKind::Account);
        assert_eq!(degraded.target.folder_role.as_deref(), Some("inbox"));
        assert!(degraded.target.message_id.is_none());
    }

    #[test]
    #[expect(
        unsafe_code,
        reason = "scoped env var toggle in single-threaded test lock"
    )]
    fn disable_os_notifications_env_skips_delivery() {
        let _guard = ENV_LOCK.lock().expect("env lock");
        let fallback = Arc::new(CaptureSink::default());
        let sink = GuiNotificationSink::with_fallback(fallback.clone());

        // SAFETY: serialized under ENV_LOCK for this unit test only.
        unsafe {
            std::env::set_var(ENV_DISABLE_OS_NOTIFICATIONS, "1");
        }
        let payload = NotificationPayload {
            title: "Should skip".to_owned(),
            body: "Skipped".to_owned(),
            urgency: Urgency::Instant,
            otp_code: None,
            target: None,
            thread_group_id: None,
            silent_delivery: false,
            reply_capable: false,
            digest_batch_id: None,
        };
        sink.send(&payload).expect("skip ok");
        // SAFETY: serialized under ENV_LOCK for this unit test only.
        unsafe {
            std::env::remove_var(ENV_DISABLE_OS_NOTIFICATIONS);
        }

        assert!(fallback.sent.lock().expect("lock").is_empty());
    }

    #[test]
    fn attach_bridge_holds_weak_ref_and_allows_drop() {
        use std::sync::atomic::{AtomicBool, Ordering};

        #[derive(Debug)]
        struct DropWatchBridge {
            dropped: Arc<AtomicBool>,
        }

        impl Drop for DropWatchBridge {
            fn drop(&mut self) {
                self.dropped.store(true, Ordering::SeqCst);
            }
        }

        impl crate::ipc_client::DaemonBridge for DropWatchBridge {
            fn get_daemon_status(
                &self,
            ) -> Result<tuulik_core::DaemonStatusDto, String> {
                Err("unused".to_owned())
            }
            fn list_accounts(
                &self,
            ) -> Result<Vec<tuulik_core::AccountSummaryDto>, String>
            {
                Err("unused".to_owned())
            }
            fn list_categories(
                &self,
            ) -> Result<Vec<tuulik_core::CategorySummaryDto>, String>
            {
                Err("unused".to_owned())
            }
            fn list_pending_approvals(
                &self,
            ) -> Result<Vec<tuulik_core::ApprovalProposalSummaryDto>, String>
            {
                Err("unused".to_owned())
            }
            fn get_ai_routing_status(
                &self,
            ) -> Result<tuulik_core::AiRoutingStatusDto, String> {
                Err("unused".to_owned())
            }
            fn list_credentials(
                &self,
            ) -> Result<Vec<tuulik_core::CredentialSummaryDto>, String>
            {
                Err("unused".to_owned())
            }
            fn save_credential(
                &self,
                _req: &tuulik_core::SaveCredentialRequest,
            ) -> Result<tuulik_core::CredentialSummaryDto, String> {
                Err("unused".to_owned())
            }
            fn delete_credential(
                &self,
                _id: &str,
            ) -> Result<tuulik_core::DeleteCredentialResponse, String>
            {
                Err("unused".to_owned())
            }
            fn detect_mail_provider(
                &self,
                _email: &str,
                _provider_id: Option<&str>,
            ) -> Result<tuulik_core::ProviderDetectionDto, String> {
                Err("unused".to_owned())
            }
            fn create_account(
                &self,
                _req: &tuulik_core::CreateAccountRequest,
            ) -> Result<tuulik_core::AccountSummaryDto, String> {
                Err("unused".to_owned())
            }
            fn trigger_account_sync(
                &self,
                _account_id: Option<&str>,
            ) -> Result<tuulik_core::TriggerSyncResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn list_messages(
                &self,
                _req: &tuulik_core::ListMessagesRequest,
            ) -> Result<tuulik_core::MessageListResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn search_messages(
                &self,
                _req: &tuulik_core::SearchMessagesRequest,
            ) -> Result<Vec<tuulik_core::MessageSearchHitDto>, String>
            {
                Err("unused".to_owned())
            }
            fn get_message_detail(
                &self,
                _message_id: &str,
            ) -> Result<tuulik_core::MessageDetailDto, String> {
                Err("unused".to_owned())
            }
            fn mark_message_read(
                &self,
                _message_id: &str,
                _is_read: bool,
            ) -> Result<tuulik_core::MarkMessageReadResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn render_message_html(
                &self,
                _message_id: &str,
                _allow_remote_images: bool,
            ) -> Result<tuulik_core::RenderedMessageHtmlDto, String>
            {
                Err("unused".to_owned())
            }
            fn get_autostart_status(
                &self,
            ) -> Result<tuulik_core::AutostartStatusDto, String> {
                Err("unused".to_owned())
            }
            fn set_autostart_enabled(
                &self,
                _enabled: bool,
            ) -> Result<tuulik_core::AutostartStatusDto, String> {
                Err("unused".to_owned())
            }
            fn get_tray_summary(
                &self,
            ) -> Result<tuulik_core::TraySyncSummaryDto, String> {
                Err("unused".to_owned())
            }
            fn get_ai_config(
                &self,
            ) -> Result<tuulik_core::AiEngineConfigDto, String> {
                Err("unused".to_owned())
            }
            fn save_ai_config(
                &self,
                _config: &tuulik_core::AiEngineConfigDto,
            ) -> Result<tuulik_core::AiEngineConfigDto, String> {
                Err("unused".to_owned())
            }
            fn probe_ai_slot(
                &self,
                _req: &tuulik_core::ProbeAiSlotRequest,
            ) -> Result<tuulik_core::ProbeAiSlotResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn list_rules(
                &self,
            ) -> Result<tuulik_core::RulesListResponseDto, String> {
                Err("unused".to_owned())
            }
            fn mark_message_triage(
                &self,
                _req: &tuulik_core::MarkMessageTriageRequest,
            ) -> Result<tuulik_core::MarkMessageTriageResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn delete_rule(
                &self,
                _rule_id: &str,
            ) -> Result<tuulik_core::DeleteRuleResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn get_notification_policy(
                &self,
            ) -> Result<tuulik_core::NotificationPolicyDto, String>
            {
                Err("unused".to_owned())
            }
            fn save_notification_policy(
                &self,
                _policy: &tuulik_core::NotificationPolicyDto,
            ) -> Result<tuulik_core::NotificationPolicyDto, String>
            {
                Err("unused".to_owned())
            }
            fn record_message_behavior(
                &self,
                _req: &tuulik_core::RecordMessageBehaviorRequest,
            ) -> Result<tuulik_core::RecordMessageBehaviorResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn get_analysis_stats(
                &self,
                _window_days: Option<u32>,
            ) -> Result<tuulik_core::AnalysisStatsDto, String> {
                Err("unused".to_owned())
            }
            fn list_distillation_runs(
                &self,
                _limit: Option<u32>,
            ) -> Result<tuulik_core::ListDistillationRunsResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn run_distillation(
                &self,
                _req: &tuulik_core::RunDistillationRequest,
            ) -> Result<tuulik_core::DistillationRunSummaryDto, String>
            {
                Err("unused".to_owned())
            }
            fn rollback_distillation_run(
                &self,
                _run_id: &str,
            ) -> Result<tuulik_core::RollbackDistillationRunResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn update_user_profile_prompt(
                &self,
                _req: &tuulik_core::UpdateUserProfilePromptRequest,
            ) -> Result<tuulik_core::UpdateUserProfilePromptResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn plan_cleanup(
                &self,
                _req: &tuulik_core::PlanCleanupRequest,
            ) -> Result<tuulik_core::CleanupPlanDto, String> {
                Err("unused".to_owned())
            }
            fn execute_cleanup(
                &self,
                _req: &tuulik_core::ExecuteCleanupRequest,
            ) -> Result<tuulik_core::ExecuteCleanupResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn resolve_approval_batch(
                &self,
                _req: &tuulik_core::ResolveApprovalBatchRequest,
            ) -> Result<tuulik_core::ResolveApprovalBatchResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn unsubscribe_sender(
                &self,
                _message_id: &str,
            ) -> Result<tuulik_core::UnsubscribeSenderResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn get_folder_counts(
                &self,
                _account_id: Option<&str>,
            ) -> Result<tuulik_core::FolderCountsDto, String> {
                Err("unused".to_owned())
            }
            fn set_message_starred(
                &self,
                _req: &tuulik_core::SetMessageStarredRequest,
            ) -> Result<tuulik_core::SetMessageStarredResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn restore_messages(
                &self,
                _req: &tuulik_core::RestoreMessagesRequest,
            ) -> Result<tuulik_core::MessageFolderActionResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn report_spam(
                &self,
                _req: &tuulik_core::ReportSpamRequest,
            ) -> Result<tuulik_core::MessageFolderActionResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn mark_not_spam(
                &self,
                _req: &tuulik_core::MarkNotSpamRequest,
            ) -> Result<tuulik_core::MessageFolderActionResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn test_account_connection(
                &self,
                _req: &tuulik_core::TestAccountConnectionRequest,
            ) -> Result<tuulik_core::TestAccountConnectionResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn start_oauth_login(
                &self,
                _req: &tuulik_core::StartOAuthLoginRequest,
            ) -> Result<tuulik_core::StartOAuthLoginResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn delete_account(
                &self,
                _account_id: &str,
            ) -> Result<tuulik_core::DeleteAccountResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn send_quick_reply(
                &self,
                _req: &tuulik_core::SendQuickReplyRequest,
            ) -> Result<tuulik_core::SendQuickReplyResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn list_digest_batch_messages(
                &self,
                _batch_id: &str,
            ) -> Result<tuulik_core::ListDigestBatchResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn get_outbound_reply(
                &self,
                _reply_id: &str,
            ) -> Result<Option<tuulik_core::FailedReplyDraftDto>, String>
            {
                Err("unused".to_owned())
            }
            fn list_audit_logs(
                &self,
                _req: &tuulik_core::ListAuditLogsRequest,
            ) -> Result<tuulik_core::ListAuditLogsResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn undo_audit_action(
                &self,
                _undo_token: &str,
            ) -> Result<tuulik_core::UndoAuditActionResponseDto, String>
            {
                Err("unused".to_owned())
            }
            fn shutdown_daemon(&self) -> Result<(), String> {
                Ok(())
            }
        }

        let sink = GuiNotificationSink::with_fallback(Arc::new(
            CaptureSink::default(),
        ));
        assert!(sink.bridge().is_none());

        let dropped = Arc::new(AtomicBool::new(false));
        let bridge: Arc<dyn crate::ipc_client::DaemonBridge> =
            Arc::new(DropWatchBridge {
                dropped: Arc::clone(&dropped),
            });
        sink.attach_bridge(&bridge);
        assert!(sink.bridge().is_some());
        assert!(!dropped.load(Ordering::SeqCst));

        drop(bridge);
        assert!(
            dropped.load(Ordering::SeqCst),
            "sink must hold Weak<dyn DaemonBridge> so bridge drops cleanly"
        );
        assert!(
            sink.bridge().is_none(),
            "sink.bridge() must return None after runtime bridge is dropped"
        );
    }

    #[test]
    fn notification_activation_creates_window_before_foreground_and_focus() {
        let trace = Mutex::new(Vec::<&'static str>::new());
        super::run_activation_sequence(
            || {
                trace.lock().expect("lock").push("ensure_window");
                Some("main-window")
            },
            || {
                trace.lock().expect("lock").push("activate_app");
            },
            |win| {
                assert_eq!(*win, "main-window");
                trace.lock().expect("lock").push("focus_window");
            },
            || {
                trace.lock().expect("lock").push("emit_navigate");
            },
        );
        assert_eq!(
            *trace.lock().expect("lock"),
            vec![
                "ensure_window",
                "activate_app",
                "focus_window",
                "emit_navigate"
            ]
        );
    }

    #[test]
    fn interactive_toast_xml_and_inline_quick_reply_failure_receipt() {
        use super::linux_plan::build_linux_notify_actions_with_reply;
        use super::quick_reply::{
            LINUX_ACT_QUICK_REPLY, supports_inline_quick_reply,
        };
        use super::win_toast::{
            ToastActivationAction, parse_toast_activation_args,
            render_interactive_toast_xml,
        };
        use tuulik_core::NotificationActionIntent;

        assert_eq!(LINUX_ACT_QUICK_REPLY, "quick_reply");

        let replyable = NotificationPayload {
            title: "Alice".to_owned(),
            body: "Are you free at 3pm?".to_owned(),
            urgency: Urgency::Instant,
            otp_code: None,
            target: Some(NotificationTarget {
                kind: NotificationTargetKind::Message,
                account_id: Some("acc-1".to_owned()),
                folder_role: Some("inbox".to_owned()),
                category_id: Some("work".to_owned()),
                message_id: Some("msg-101".to_owned()),
                action_intent: None,
                digest_batch_id: None,
                failed_reply_id: None,
            }),
            thread_group_id: Some("msg-101".to_owned()),
            silent_delivery: false,
            reply_capable: true,
            digest_batch_id: None,
        };
        assert!(supports_inline_quick_reply(&replyable));
        let xml = render_interactive_toast_xml("notif-101", &replyable);
        assert!(xml.contains("<input id=\"replyText\" type=\"text\"/>"));
        assert!(xml.contains(
            "<action content=\"发送\" hint-inputId=\"replyText\" arguments=\"action=quick_reply&amp;nid=notif-101\" activationType=\"foreground\"/>"
        ));
        assert_eq!(
            parse_toast_activation_args("action=quick_reply&nid=notif-101"),
            ToastActivationAction::QuickReply {
                notification_id: Some("notif-101".to_owned()),
            }
        );
        assert_eq!(
            build_linux_notify_actions_with_reply(true, false, true),
            vec!["default", "查看", "quick_reply", "快速回复"]
        );

        // OTP payload must NEVER expose quick reply even if reply_capable is set.
        let mut otp_payload = replyable.clone();
        otp_payload.otp_code = Some("849216".to_owned());
        assert!(!supports_inline_quick_reply(&otp_payload));
        let otp_xml = render_interactive_toast_xml("notif-otp", &otp_payload);
        assert!(!otp_xml.contains("<input"));
        assert!(otp_xml.contains("action=copy_otp"));

        // Linux OpenQuickReply intent propagation
        let fallback = Arc::new(CaptureSink::default());
        let sink = GuiNotificationSink::with_fallback(fallback);
        sink.record_route("notif-linux".to_owned(), replyable.target);
        let activated = sink.handle_notification_activated_with_intent(
            "notif-linux",
            Some(NotificationActionIntent::OpenQuickReply),
        );
        assert_eq!(
            activated.target.action_intent,
            Some(NotificationActionIntent::OpenQuickReply)
        );
        assert_eq!(sink.consume_pending_target(), Some(activated));
    }

    #[test]
    fn inline_quick_reply_failure_emits_retry_receipt_notification() {
        use super::quick_reply::execute_inline_quick_reply_sync;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tuulik_core::NotificationActionIntent;

        #[derive(Debug)]
        struct MockReplyBridge {
            calls: AtomicUsize,
        }

        impl crate::ipc_client::DaemonBridge for MockReplyBridge {
            fn get_daemon_status(
                &self,
            ) -> Result<tuulik_core::DaemonStatusDto, String> {
                Err("unused".into())
            }
            fn list_accounts(
                &self,
            ) -> Result<Vec<tuulik_core::AccountSummaryDto>, String>
            {
                Err("unused".into())
            }
            fn list_categories(
                &self,
            ) -> Result<Vec<tuulik_core::CategorySummaryDto>, String>
            {
                Err("unused".into())
            }
            fn list_pending_approvals(
                &self,
            ) -> Result<Vec<tuulik_core::ApprovalProposalSummaryDto>, String>
            {
                Err("unused".into())
            }
            fn get_ai_routing_status(
                &self,
            ) -> Result<tuulik_core::AiRoutingStatusDto, String> {
                Err("unused".into())
            }
            fn list_credentials(
                &self,
            ) -> Result<Vec<tuulik_core::CredentialSummaryDto>, String>
            {
                Err("unused".into())
            }
            fn save_credential(
                &self,
                _req: &tuulik_core::SaveCredentialRequest,
            ) -> Result<tuulik_core::CredentialSummaryDto, String> {
                Err("unused".into())
            }
            fn delete_credential(
                &self,
                _id: &str,
            ) -> Result<tuulik_core::DeleteCredentialResponse, String>
            {
                Err("unused".into())
            }
            fn detect_mail_provider(
                &self,
                _email: &str,
                _provider_id: Option<&str>,
            ) -> Result<tuulik_core::ProviderDetectionDto, String> {
                Err("unused".into())
            }
            fn create_account(
                &self,
                _req: &tuulik_core::CreateAccountRequest,
            ) -> Result<tuulik_core::AccountSummaryDto, String> {
                Err("unused".into())
            }
            fn trigger_account_sync(
                &self,
                _account_id: Option<&str>,
            ) -> Result<tuulik_core::TriggerSyncResponseDto, String>
            {
                Err("unused".into())
            }
            fn list_messages(
                &self,
                _req: &tuulik_core::ListMessagesRequest,
            ) -> Result<tuulik_core::MessageListResponseDto, String>
            {
                Err("unused".into())
            }
            fn search_messages(
                &self,
                _req: &tuulik_core::SearchMessagesRequest,
            ) -> Result<Vec<tuulik_core::MessageSearchHitDto>, String>
            {
                Err("unused".into())
            }
            fn get_message_detail(
                &self,
                _message_id: &str,
            ) -> Result<tuulik_core::MessageDetailDto, String> {
                Err("unused".into())
            }
            fn mark_message_read(
                &self,
                _message_id: &str,
                _is_read: bool,
            ) -> Result<tuulik_core::MarkMessageReadResponseDto, String>
            {
                Err("unused".into())
            }
            fn render_message_html(
                &self,
                _message_id: &str,
                _allow_remote_images: bool,
            ) -> Result<tuulik_core::RenderedMessageHtmlDto, String>
            {
                Err("unused".into())
            }
            fn get_autostart_status(
                &self,
            ) -> Result<tuulik_core::AutostartStatusDto, String> {
                Err("unused".into())
            }
            fn set_autostart_enabled(
                &self,
                _enabled: bool,
            ) -> Result<tuulik_core::AutostartStatusDto, String> {
                Err("unused".into())
            }
            fn get_tray_summary(
                &self,
            ) -> Result<tuulik_core::TraySyncSummaryDto, String> {
                Err("unused".into())
            }
            fn get_ai_config(
                &self,
            ) -> Result<tuulik_core::AiEngineConfigDto, String> {
                Err("unused".into())
            }
            fn save_ai_config(
                &self,
                _config: &tuulik_core::AiEngineConfigDto,
            ) -> Result<tuulik_core::AiEngineConfigDto, String> {
                Err("unused".into())
            }
            fn probe_ai_slot(
                &self,
                _req: &tuulik_core::ProbeAiSlotRequest,
            ) -> Result<tuulik_core::ProbeAiSlotResponseDto, String>
            {
                Err("unused".into())
            }
            fn list_rules(
                &self,
            ) -> Result<tuulik_core::RulesListResponseDto, String> {
                Err("unused".into())
            }
            fn mark_message_triage(
                &self,
                _req: &tuulik_core::MarkMessageTriageRequest,
            ) -> Result<tuulik_core::MarkMessageTriageResponseDto, String>
            {
                Err("unused".into())
            }
            fn delete_rule(
                &self,
                _rule_id: &str,
            ) -> Result<tuulik_core::DeleteRuleResponseDto, String>
            {
                Err("unused".into())
            }
            fn get_notification_policy(
                &self,
            ) -> Result<tuulik_core::NotificationPolicyDto, String>
            {
                Err("unused".into())
            }
            fn save_notification_policy(
                &self,
                _policy: &tuulik_core::NotificationPolicyDto,
            ) -> Result<tuulik_core::NotificationPolicyDto, String>
            {
                Err("unused".into())
            }
            fn record_message_behavior(
                &self,
                _req: &tuulik_core::RecordMessageBehaviorRequest,
            ) -> Result<tuulik_core::RecordMessageBehaviorResponseDto, String>
            {
                Err("unused".into())
            }
            fn get_analysis_stats(
                &self,
                _window_days: Option<u32>,
            ) -> Result<tuulik_core::AnalysisStatsDto, String> {
                Err("unused".into())
            }
            fn list_distillation_runs(
                &self,
                _limit: Option<u32>,
            ) -> Result<tuulik_core::ListDistillationRunsResponseDto, String>
            {
                Err("unused".into())
            }
            fn run_distillation(
                &self,
                _req: &tuulik_core::RunDistillationRequest,
            ) -> Result<tuulik_core::DistillationRunSummaryDto, String>
            {
                Err("unused".into())
            }
            fn rollback_distillation_run(
                &self,
                _run_id: &str,
            ) -> Result<tuulik_core::RollbackDistillationRunResponseDto, String>
            {
                Err("unused".into())
            }
            fn update_user_profile_prompt(
                &self,
                _req: &tuulik_core::UpdateUserProfilePromptRequest,
            ) -> Result<tuulik_core::UpdateUserProfilePromptResponseDto, String>
            {
                Err("unused".into())
            }
            fn plan_cleanup(
                &self,
                _req: &tuulik_core::PlanCleanupRequest,
            ) -> Result<tuulik_core::CleanupPlanDto, String> {
                Err("unused".into())
            }
            fn execute_cleanup(
                &self,
                _req: &tuulik_core::ExecuteCleanupRequest,
            ) -> Result<tuulik_core::ExecuteCleanupResponseDto, String>
            {
                Err("unused".into())
            }
            fn resolve_approval_batch(
                &self,
                _req: &tuulik_core::ResolveApprovalBatchRequest,
            ) -> Result<tuulik_core::ResolveApprovalBatchResponseDto, String>
            {
                Err("unused".into())
            }
            fn unsubscribe_sender(
                &self,
                _message_id: &str,
            ) -> Result<tuulik_core::UnsubscribeSenderResponseDto, String>
            {
                Err("unused".into())
            }
            fn get_folder_counts(
                &self,
                _account_id: Option<&str>,
            ) -> Result<tuulik_core::FolderCountsDto, String> {
                Err("unused".into())
            }
            fn set_message_starred(
                &self,
                _req: &tuulik_core::SetMessageStarredRequest,
            ) -> Result<tuulik_core::SetMessageStarredResponseDto, String>
            {
                Err("unused".into())
            }
            fn restore_messages(
                &self,
                _req: &tuulik_core::RestoreMessagesRequest,
            ) -> Result<tuulik_core::MessageFolderActionResponseDto, String>
            {
                Err("unused".into())
            }
            fn report_spam(
                &self,
                _req: &tuulik_core::ReportSpamRequest,
            ) -> Result<tuulik_core::MessageFolderActionResponseDto, String>
            {
                Err("unused".into())
            }
            fn mark_not_spam(
                &self,
                _req: &tuulik_core::MarkNotSpamRequest,
            ) -> Result<tuulik_core::MessageFolderActionResponseDto, String>
            {
                Err("unused".into())
            }
            fn test_account_connection(
                &self,
                _req: &tuulik_core::TestAccountConnectionRequest,
            ) -> Result<tuulik_core::TestAccountConnectionResponseDto, String>
            {
                Err("unused".into())
            }
            fn start_oauth_login(
                &self,
                _req: &tuulik_core::StartOAuthLoginRequest,
            ) -> Result<tuulik_core::StartOAuthLoginResponseDto, String>
            {
                Err("unused".into())
            }
            fn delete_account(
                &self,
                _account_id: &str,
            ) -> Result<tuulik_core::DeleteAccountResponseDto, String>
            {
                Err("unused".into())
            }
            fn send_quick_reply(
                &self,
                _req: &tuulik_core::SendQuickReplyRequest,
            ) -> Result<tuulik_core::SendQuickReplyResponseDto, String>
            {
                let n = self.calls.fetch_add(1, Ordering::SeqCst);
                if n == 0 {
                    Ok(tuulik_core::SendQuickReplyResponseDto {
                        reply_id: "rep-fail-1".to_owned(),
                        status: "failed".to_owned(),
                        recipient_email: "alice@example.com".to_owned(),
                        sent_message_id: None,
                        rfc_message_id: None,
                        error_message: Some(
                            "回复发送失败，点击打开草稿重试".to_owned(),
                        ),
                    })
                } else {
                    Ok(tuulik_core::SendQuickReplyResponseDto {
                        reply_id: "rep-ok-2".to_owned(),
                        status: "sent".to_owned(),
                        recipient_email: "alice@example.com".to_owned(),
                        sent_message_id: Some("msg-sent-2".to_owned()),
                        rfc_message_id: Some(
                            "<rep-ok-2@tuulik.local>".to_owned(),
                        ),
                        error_message: None,
                    })
                }
            }
            fn list_digest_batch_messages(
                &self,
                _batch_id: &str,
            ) -> Result<tuulik_core::ListDigestBatchResponseDto, String>
            {
                Err("unused".into())
            }
            fn get_outbound_reply(
                &self,
                _reply_id: &str,
            ) -> Result<Option<tuulik_core::FailedReplyDraftDto>, String>
            {
                Err("unused".into())
            }
            fn list_audit_logs(
                &self,
                _req: &tuulik_core::ListAuditLogsRequest,
            ) -> Result<tuulik_core::ListAuditLogsResponseDto, String>
            {
                Err("unused".into())
            }
            fn undo_audit_action(
                &self,
                _undo_token: &str,
            ) -> Result<tuulik_core::UndoAuditActionResponseDto, String>
            {
                Err("unused".into())
            }
            fn shutdown_daemon(&self) -> Result<(), String> {
                Ok(())
            }
        }

        let fallback = Arc::new(CaptureSink::default());
        let sink = GuiNotificationSink::with_fallback(fallback.clone());
        let bridge: Arc<dyn crate::ipc_client::DaemonBridge> =
            Arc::new(MockReplyBridge {
                calls: AtomicUsize::new(0),
            });
        sink.attach_bridge(&bridge);
        let route_target = Some(NotificationTarget {
            kind: NotificationTargetKind::Message,
            account_id: Some("acc-1".to_owned()),
            folder_role: Some("inbox".to_owned()),
            category_id: Some("work".to_owned()),
            message_id: Some("msg-101".to_owned()),
            action_intent: None,
            digest_batch_id: None,
            failed_reply_id: None,
        });
        sink.record_route("notif-reply-1".to_owned(), route_target);

        execute_inline_quick_reply_sync(
            &Arc::downgrade(&sink),
            "notif-reply-1",
            None,
            "Sure, 3pm works".to_owned(),
        );
        let receipts = fallback.sent.lock().expect("lock").clone();
        assert_eq!(receipts.len(), 1);
        assert_eq!(receipts[0].title, "回复发送失败");
        assert!(!receipts[0].reply_capable);
        let receipt_target = receipts[0].target.as_ref().expect("target");
        assert_eq!(
            receipt_target.action_intent,
            Some(NotificationActionIntent::RetryFailedReply)
        );
        assert_eq!(
            receipt_target.failed_reply_id.as_deref(),
            Some("rep-fail-1")
        );

        // Second call returns `sent` -> no extra failure receipt emitted.
        execute_inline_quick_reply_sync(
            &Arc::downgrade(&sink),
            "notif-reply-1",
            None,
            "Second try".to_owned(),
        );
        assert_eq!(fallback.sent.lock().expect("lock").len(), 1);
    }

    #[test]
    fn bounded_otp_cache_enforces_fifo_64_300s_ttl_single_use_and_zeroizing() {
        use std::time::{Duration, Instant};

        use super::otp_cache::{
            BoundedOtpCache, MAX_OTP_CACHE_ENTRIES, OTP_CACHE_TTL,
        };

        let mut cache = BoundedOtpCache::default();
        let t0 = Instant::now();

        // 65 inserts evict the oldest (`n-0`) via FIFO cap 64.
        for idx in 0..=MAX_OTP_CACHE_ENTRIES {
            cache.insert(format!("n-{idx}"), format!("100{idx:03}"), None, t0);
        }
        assert_eq!(cache.len(), MAX_OTP_CACHE_ENTRIES);
        assert!(cache.take("n-0", t0).is_none());

        // Single-use consumption: first take returns Zeroizing code, second returns None.
        let code = cache
            .take("n-1", t0 + Duration::from_secs(299))
            .expect("valid before 300s TTL");
        assert_eq!(code.as_str(), "100001");
        assert!(cache.take("n-1", t0 + Duration::from_secs(299)).is_none());

        // Expiration at 300s boundary and lazy pruning on next insert.
        assert!(cache.take("n-2", t0 + OTP_CACHE_TTL).is_none());
        cache.insert(
            "fresh".to_owned(),
            "999888".to_owned(),
            None,
            t0 + OTP_CACHE_TTL,
        );
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn handle_copy_otp_copies_silently_and_falls_back_on_miss_or_expiry() {
        use std::sync::atomic::{AtomicBool, Ordering};

        use super::OtpCopyOutcome;
        use super::otp_cache::ClipboardWriter;
        use tuulik_core::NotificationActionIntent;

        #[derive(Debug, Default)]
        struct MockClipboard {
            copied: Mutex<Vec<String>>,
            fail: AtomicBool,
        }

        impl ClipboardWriter for MockClipboard {
            fn write_concealed_text(
                &self,
                _app_handle: Option<&tauri::AppHandle>,
                text: &str,
            ) -> Result<(), String> {
                if self.fail.load(Ordering::SeqCst) {
                    return Err("clipboard locked".to_owned());
                }
                self.copied.lock().expect("lock").push(text.to_owned());
                Ok(())
            }
        }

        #[derive(Debug, Default)]
        struct RecordingDeliverer {
            delivered: Mutex<Vec<(String, NotificationPayload)>>,
            ephemeral: Mutex<Vec<super::EphemeralNoticeSpec>>,
        }

        impl super::NativeDeliverer for RecordingDeliverer {
            fn can_deliver_native(&self, _sink: &GuiNotificationSink) -> bool {
                true
            }

            fn deliver(
                &self,
                _sink: &GuiNotificationSink,
                notification_id: &str,
                payload: &NotificationPayload,
            ) -> Result<(), String> {
                self.delivered
                    .lock()
                    .expect("lock")
                    .push((notification_id.to_owned(), payload.clone()));
                Ok(())
            }

            fn deliver_ephemeral(
                &self,
                _sink: &GuiNotificationSink,
                spec: &super::EphemeralNoticeSpec,
            ) -> Result<(), String> {
                self.ephemeral.lock().expect("lock").push(*spec);
                Ok(())
            }
        }

        let clipboard = Arc::new(MockClipboard::default());
        let deliverer = Arc::new(RecordingDeliverer::default());
        let fallback = Arc::new(CaptureSink::default());
        let sink = GuiNotificationSink::with_components(
            fallback,
            clipboard.clone(),
            deliverer.clone(),
        );

        let target = NotificationTarget {
            kind: NotificationTargetKind::Message,
            account_id: Some("acc-otp".to_owned()),
            folder_role: Some("inbox".to_owned()),
            category_id: Some("verification".to_owned()),
            message_id: Some("msg-otp-9".to_owned()),
            action_intent: Some(NotificationActionIntent::OpenMessage),
            digest_batch_id: None,
            failed_reply_id: None,
        };
        sink.send(&NotificationPayload {
            title: "验证码 482910 · 登录".to_owned(),
            body: "一键复制验证码：482910".to_owned(),
            urgency: Urgency::Instant,
            otp_code: Some("482910".to_owned()),
            target: Some(target.clone()),
            thread_group_id: None,
            silent_delivery: false,
            reply_capable: false,
            digest_batch_id: None,
        })
        .expect("send otp");

        let notif_id = deliverer.delivered.lock().expect("lock")[0].0.clone();

        // First copy succeeds silently without queuing pending_target, and emits
        // one sanitized 3-second ephemeral confirmation notice.
        assert_eq!(
            sink.handle_copy_otp(&notif_id, None),
            OtpCopyOutcome::CopiedSilently
        );
        assert_eq!(*clipboard.copied.lock().expect("lock"), vec!["482910"]);
        assert!(sink.consume_pending_target().is_none());
        {
            let ephemeral = deliverer.ephemeral.lock().expect("lock").clone();
            assert_eq!(ephemeral.len(), 1);
            assert_eq!(ephemeral[0].title, "已复制验证码");
            assert!(!ephemeral[0].title.contains("482910"));
            assert!(!ephemeral[0].body.contains("482910"));
        }

        // Second copy (already consumed) degrades to opening original message and
        // does not emit another OTP copied confirmation notice.
        let second = sink.handle_copy_otp(&notif_id, Some(target));
        match second {
            OtpCopyOutcome::FallbackActivated(nav) => {
                assert_eq!(nav.target.message_id.as_deref(), Some("msg-otp-9"));
            }
            OtpCopyOutcome::CopiedSilently => {
                panic!("second copy must fall back");
            }
        }
        assert!(sink.consume_pending_target().is_some());
        assert_eq!(deliverer.ephemeral.lock().expect("lock").len(), 1);
    }

    #[test]
    fn handle_copy_otp_marks_message_read_only_when_clipboard_succeeds() {
        use std::sync::Condvar;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::Duration;

        use super::OtpCopyOutcome;
        use super::otp_cache::ClipboardWriter;
        use crate::ipc_client::DaemonBridge;
        use tuulik_core::NotificationActionIntent;

        #[derive(Debug, Default)]
        struct ConditionalClipboard {
            fail: AtomicBool,
            copied: Mutex<Vec<String>>,
        }

        impl ClipboardWriter for ConditionalClipboard {
            fn write_concealed_text(
                &self,
                _app_handle: Option<&tauri::AppHandle>,
                text: &str,
            ) -> Result<(), String> {
                if self.fail.load(Ordering::SeqCst) {
                    return Err("locked".to_owned());
                }
                self.copied.lock().expect("lock").push(text.to_owned());
                Ok(())
            }
        }

        #[derive(Debug, Default)]
        struct IdRecordingDeliverer {
            ids: Mutex<Vec<String>>,
        }

        impl super::NativeDeliverer for IdRecordingDeliverer {
            fn can_deliver_native(&self, _sink: &GuiNotificationSink) -> bool {
                true
            }
            fn deliver(
                &self,
                _sink: &GuiNotificationSink,
                notification_id: &str,
                _payload: &NotificationPayload,
            ) -> Result<(), String> {
                self.ids
                    .lock()
                    .expect("lock")
                    .push(notification_id.to_owned());
                Ok(())
            }
            fn deliver_ephemeral(
                &self,
                _sink: &GuiNotificationSink,
                _spec: &super::EphemeralNoticeSpec,
            ) -> Result<(), String> {
                Ok(())
            }
        }

        #[derive(Debug, Default)]
        struct ReadRecordingBridge {
            marked: Mutex<Vec<(String, bool)>>,
            notify: Condvar,
        }

        impl DaemonBridge for ReadRecordingBridge {
            fn get_daemon_status(
                &self,
            ) -> Result<tuulik_core::DaemonStatusDto, String> {
                Err("unused".into())
            }
            fn list_accounts(
                &self,
            ) -> Result<Vec<tuulik_core::AccountSummaryDto>, String>
            {
                Err("unused".into())
            }
            fn list_categories(
                &self,
            ) -> Result<Vec<tuulik_core::CategorySummaryDto>, String>
            {
                Err("unused".into())
            }
            fn list_pending_approvals(
                &self,
            ) -> Result<Vec<tuulik_core::ApprovalProposalSummaryDto>, String>
            {
                Err("unused".into())
            }
            fn get_ai_routing_status(
                &self,
            ) -> Result<tuulik_core::AiRoutingStatusDto, String> {
                Err("unused".into())
            }
            fn list_credentials(
                &self,
            ) -> Result<Vec<tuulik_core::CredentialSummaryDto>, String>
            {
                Err("unused".into())
            }
            fn save_credential(
                &self,
                _req: &tuulik_core::SaveCredentialRequest,
            ) -> Result<tuulik_core::CredentialSummaryDto, String> {
                Err("unused".into())
            }
            fn delete_credential(
                &self,
                _id: &str,
            ) -> Result<tuulik_core::DeleteCredentialResponse, String>
            {
                Err("unused".into())
            }
            fn detect_mail_provider(
                &self,
                _email: &str,
                _provider_id: Option<&str>,
            ) -> Result<tuulik_core::ProviderDetectionDto, String> {
                Err("unused".into())
            }
            fn create_account(
                &self,
                _req: &tuulik_core::CreateAccountRequest,
            ) -> Result<tuulik_core::AccountSummaryDto, String> {
                Err("unused".into())
            }
            fn trigger_account_sync(
                &self,
                _account_id: Option<&str>,
            ) -> Result<tuulik_core::TriggerSyncResponseDto, String>
            {
                Err("unused".into())
            }
            fn list_messages(
                &self,
                _req: &tuulik_core::ListMessagesRequest,
            ) -> Result<tuulik_core::MessageListResponseDto, String>
            {
                Err("unused".into())
            }
            fn search_messages(
                &self,
                _req: &tuulik_core::SearchMessagesRequest,
            ) -> Result<Vec<tuulik_core::MessageSearchHitDto>, String>
            {
                Err("unused".into())
            }
            fn get_message_detail(
                &self,
                _message_id: &str,
            ) -> Result<tuulik_core::MessageDetailDto, String> {
                Err("unused".into())
            }
            fn mark_message_read(
                &self,
                message_id: &str,
                is_read: bool,
            ) -> Result<tuulik_core::MarkMessageReadResponseDto, String>
            {
                self.marked
                    .lock()
                    .expect("lock")
                    .push((message_id.to_owned(), is_read));
                self.notify.notify_all();
                Ok(tuulik_core::MarkMessageReadResponseDto { updated: true })
            }
            fn render_message_html(
                &self,
                _message_id: &str,
                _allow_remote_images: bool,
            ) -> Result<tuulik_core::RenderedMessageHtmlDto, String>
            {
                Err("unused".into())
            }
            fn get_autostart_status(
                &self,
            ) -> Result<tuulik_core::AutostartStatusDto, String> {
                Err("unused".into())
            }
            fn set_autostart_enabled(
                &self,
                _enabled: bool,
            ) -> Result<tuulik_core::AutostartStatusDto, String> {
                Err("unused".into())
            }
            fn get_tray_summary(
                &self,
            ) -> Result<tuulik_core::TraySyncSummaryDto, String> {
                Err("unused".into())
            }
            fn get_ai_config(
                &self,
            ) -> Result<tuulik_core::AiEngineConfigDto, String> {
                Err("unused".into())
            }
            fn save_ai_config(
                &self,
                _config: &tuulik_core::AiEngineConfigDto,
            ) -> Result<tuulik_core::AiEngineConfigDto, String> {
                Err("unused".into())
            }
            fn probe_ai_slot(
                &self,
                _req: &tuulik_core::ProbeAiSlotRequest,
            ) -> Result<tuulik_core::ProbeAiSlotResponseDto, String>
            {
                Err("unused".into())
            }
            fn list_rules(
                &self,
            ) -> Result<tuulik_core::RulesListResponseDto, String> {
                Err("unused".into())
            }
            fn mark_message_triage(
                &self,
                _req: &tuulik_core::MarkMessageTriageRequest,
            ) -> Result<tuulik_core::MarkMessageTriageResponseDto, String>
            {
                Err("unused".into())
            }
            fn delete_rule(
                &self,
                _rule_id: &str,
            ) -> Result<tuulik_core::DeleteRuleResponseDto, String>
            {
                Err("unused".into())
            }
            fn get_notification_policy(
                &self,
            ) -> Result<tuulik_core::NotificationPolicyDto, String>
            {
                Err("unused".into())
            }
            fn save_notification_policy(
                &self,
                _policy: &tuulik_core::NotificationPolicyDto,
            ) -> Result<tuulik_core::NotificationPolicyDto, String>
            {
                Err("unused".into())
            }
            fn record_message_behavior(
                &self,
                _req: &tuulik_core::RecordMessageBehaviorRequest,
            ) -> Result<tuulik_core::RecordMessageBehaviorResponseDto, String>
            {
                Err("unused".into())
            }
            fn get_analysis_stats(
                &self,
                _window_days: Option<u32>,
            ) -> Result<tuulik_core::AnalysisStatsDto, String> {
                Err("unused".into())
            }
            fn list_distillation_runs(
                &self,
                _limit: Option<u32>,
            ) -> Result<tuulik_core::ListDistillationRunsResponseDto, String>
            {
                Err("unused".into())
            }
            fn run_distillation(
                &self,
                _req: &tuulik_core::RunDistillationRequest,
            ) -> Result<tuulik_core::DistillationRunSummaryDto, String>
            {
                Err("unused".into())
            }
            fn rollback_distillation_run(
                &self,
                _run_id: &str,
            ) -> Result<tuulik_core::RollbackDistillationRunResponseDto, String>
            {
                Err("unused".into())
            }
            fn update_user_profile_prompt(
                &self,
                _req: &tuulik_core::UpdateUserProfilePromptRequest,
            ) -> Result<tuulik_core::UpdateUserProfilePromptResponseDto, String>
            {
                Err("unused".into())
            }
            fn plan_cleanup(
                &self,
                _req: &tuulik_core::PlanCleanupRequest,
            ) -> Result<tuulik_core::CleanupPlanDto, String> {
                Err("unused".into())
            }
            fn execute_cleanup(
                &self,
                _req: &tuulik_core::ExecuteCleanupRequest,
            ) -> Result<tuulik_core::ExecuteCleanupResponseDto, String>
            {
                Err("unused".into())
            }
            fn resolve_approval_batch(
                &self,
                _req: &tuulik_core::ResolveApprovalBatchRequest,
            ) -> Result<tuulik_core::ResolveApprovalBatchResponseDto, String>
            {
                Err("unused".into())
            }
            fn unsubscribe_sender(
                &self,
                _message_id: &str,
            ) -> Result<tuulik_core::UnsubscribeSenderResponseDto, String>
            {
                Err("unused".into())
            }
            fn get_folder_counts(
                &self,
                _account_id: Option<&str>,
            ) -> Result<tuulik_core::FolderCountsDto, String> {
                Err("unused".into())
            }
            fn set_message_starred(
                &self,
                _req: &tuulik_core::SetMessageStarredRequest,
            ) -> Result<tuulik_core::SetMessageStarredResponseDto, String>
            {
                Err("unused".into())
            }
            fn restore_messages(
                &self,
                _req: &tuulik_core::RestoreMessagesRequest,
            ) -> Result<tuulik_core::MessageFolderActionResponseDto, String>
            {
                Err("unused".into())
            }
            fn report_spam(
                &self,
                _req: &tuulik_core::ReportSpamRequest,
            ) -> Result<tuulik_core::MessageFolderActionResponseDto, String>
            {
                Err("unused".into())
            }
            fn mark_not_spam(
                &self,
                _req: &tuulik_core::MarkNotSpamRequest,
            ) -> Result<tuulik_core::MessageFolderActionResponseDto, String>
            {
                Err("unused".into())
            }
            fn test_account_connection(
                &self,
                _req: &tuulik_core::TestAccountConnectionRequest,
            ) -> Result<tuulik_core::TestAccountConnectionResponseDto, String>
            {
                Err("unused".into())
            }
            fn start_oauth_login(
                &self,
                _req: &tuulik_core::StartOAuthLoginRequest,
            ) -> Result<tuulik_core::StartOAuthLoginResponseDto, String>
            {
                Err("unused".into())
            }
            fn delete_account(
                &self,
                _account_id: &str,
            ) -> Result<tuulik_core::DeleteAccountResponseDto, String>
            {
                Err("unused".into())
            }
            fn send_quick_reply(
                &self,
                _req: &tuulik_core::SendQuickReplyRequest,
            ) -> Result<tuulik_core::SendQuickReplyResponseDto, String>
            {
                Err("unused".into())
            }
            fn list_digest_batch_messages(
                &self,
                _batch_id: &str,
            ) -> Result<tuulik_core::ListDigestBatchResponseDto, String>
            {
                Err("unused".into())
            }
            fn get_outbound_reply(
                &self,
                _reply_id: &str,
            ) -> Result<Option<tuulik_core::FailedReplyDraftDto>, String>
            {
                Err("unused".into())
            }
            fn list_audit_logs(
                &self,
                _req: &tuulik_core::ListAuditLogsRequest,
            ) -> Result<tuulik_core::ListAuditLogsResponseDto, String>
            {
                Err("unused".into())
            }
            fn undo_audit_action(
                &self,
                _undo_token: &str,
            ) -> Result<tuulik_core::UndoAuditActionResponseDto, String>
            {
                Err("unused".into())
            }
            fn shutdown_daemon(&self) -> Result<(), String> {
                Ok(())
            }
        }

        let clipboard = Arc::new(ConditionalClipboard::default());
        let deliverer = Arc::new(IdRecordingDeliverer::default());
        let sink = GuiNotificationSink::with_components(
            Arc::new(CaptureSink::default()),
            clipboard.clone(),
            deliverer.clone(),
        );
        let rec_bridge = Arc::new(ReadRecordingBridge::default());
        let dyn_bridge: Arc<dyn DaemonBridge> = rec_bridge.clone();
        sink.attach_bridge(&dyn_bridge);

        let target = NotificationTarget {
            kind: NotificationTargetKind::Message,
            account_id: Some("acc-1".to_owned()),
            folder_role: Some("inbox".to_owned()),
            category_id: Some("verification".to_owned()),
            message_id: Some("msg-otp-read".to_owned()),
            action_intent: Some(NotificationActionIntent::OpenMessage),
            digest_batch_id: None,
            failed_reply_id: None,
        };

        // Failure case: clipboard fails -> must NOT mark read.
        clipboard.fail.store(true, Ordering::SeqCst);
        sink.send(&NotificationPayload {
            title: "验证码 111222".to_owned(),
            body: "验证码 111222".to_owned(),
            urgency: Urgency::Instant,
            otp_code: Some("111222".to_owned()),
            target: Some(target.clone()),
            thread_group_id: None,
            silent_delivery: false,
            reply_capable: false,
            digest_batch_id: None,
        })
        .expect("send fail otp");
        let id_fail = deliverer.ids.lock().expect("lock")[0].clone();
        assert!(matches!(
            sink.handle_copy_otp(&id_fail, Some(target.clone())),
            OtpCopyOutcome::FallbackActivated(_)
        ));
        std::thread::sleep(Duration::from_millis(50));
        assert!(rec_bridge.marked.lock().expect("lock").is_empty());

        // Success case: clipboard succeeds -> marks message read in background.
        clipboard.fail.store(false, Ordering::SeqCst);
        sink.send(&NotificationPayload {
            title: "验证码 333444".to_owned(),
            body: "验证码 333444".to_owned(),
            urgency: Urgency::Instant,
            otp_code: Some("333444".to_owned()),
            target: Some(target),
            thread_group_id: None,
            silent_delivery: false,
            reply_capable: false,
            digest_batch_id: None,
        })
        .expect("send ok otp");
        let id_ok = deliverer.ids.lock().expect("lock")[1].clone();
        assert_eq!(
            sink.handle_copy_otp(&id_ok, None),
            OtpCopyOutcome::CopiedSilently
        );
        let (guard, _) = rec_bridge
            .notify
            .wait_timeout_while(
                rec_bridge.marked.lock().expect("lock"),
                Duration::from_secs(2),
                |v| v.is_empty(),
            )
            .expect("condvar");
        assert_eq!(guard.as_slice(), &[("msg-otp-read".to_owned(), true)]);
        drop(guard);
    }

    #[test]
    fn gui_sink_send_digest_batch_stacks_up_to_5_adds_overflow_and_isolates_partial_errors()
     {
        use std::sync::atomic::{AtomicUsize, Ordering};

        use tuulik_core::{
            DigestBatchPayload, DigestDeliveryMode, NotificationActionIntent,
        };

        #[derive(Debug, Default)]
        struct FlakyNativeDeliverer {
            attempts: AtomicUsize,
            delivered: Mutex<Vec<NotificationPayload>>,
            fail_on_attempt: Option<usize>,
            fail_all: bool,
        }

        impl super::NativeDeliverer for FlakyNativeDeliverer {
            fn can_deliver_native(&self, _sink: &GuiNotificationSink) -> bool {
                true
            }

            fn deliver(
                &self,
                _sink: &GuiNotificationSink,
                _notification_id: &str,
                payload: &NotificationPayload,
            ) -> Result<(), String> {
                let attempt = self.attempts.fetch_add(1, Ordering::SeqCst);
                if self.fail_all || self.fail_on_attempt == Some(attempt) {
                    return Err("simulated native failure".to_owned());
                }
                let mut guard = self.delivered.lock().expect("lock");
                guard.push(payload.clone());
                drop(guard);
                Ok(())
            }
        }

        let make_batch = |mode: DigestDeliveryMode| -> DigestBatchPayload {
            let items: Vec<NotificationPayload> = (0..7)
                .map(|i| NotificationPayload {
                    title: format!("Mail {i}"),
                    body: format!("Summary {i}"),
                    urgency: Urgency::Digest,
                    otp_code: None,
                    target: Some(NotificationTarget {
                        kind: NotificationTargetKind::Message,
                        account_id: Some("acc-1".to_owned()),
                        folder_role: Some("inbox".to_owned()),
                        category_id: Some("collab".to_owned()),
                        message_id: Some(format!("m-{i}")),
                        action_intent: Some(
                            NotificationActionIntent::OpenMessage,
                        ),
                        digest_batch_id: Some("digbatch-k7".to_owned()),
                        failed_reply_id: None,
                    }),
                    thread_group_id: Some("tuulik-digest:acc-1".to_owned()),
                    silent_delivery: i > 0,
                    reply_capable: true,
                    digest_batch_id: Some("digbatch-k7".to_owned()),
                })
                .collect();
            DigestBatchPayload {
                batch_id: "digbatch-k7".to_owned(),
                delivery_mode: mode,
                max_native_stack: 5,
                summary: NotificationPayload {
                    title: "协作：新增 7 封邮件".to_owned(),
                    body: "协作：新增 7 封".to_owned(),
                    urgency: Urgency::Digest,
                    otp_code: None,
                    target: Some(NotificationTarget {
                        kind: NotificationTargetKind::Digest,
                        account_id: Some("acc-1".to_owned()),
                        folder_role: Some("inbox".to_owned()),
                        category_id: Some("collab".to_owned()),
                        message_id: None,
                        action_intent: Some(
                            NotificationActionIntent::OpenDigestBatch,
                        ),
                        digest_batch_id: Some("digbatch-k7".to_owned()),
                        failed_reply_id: None,
                    }),
                    thread_group_id: Some("tuulik-digest:acc-1".to_owned()),
                    silent_delivery: false,
                    reply_capable: false,
                    digest_batch_id: Some("digbatch-k7".to_owned()),
                },
                items,
            }
        };

        // Case 1: NativeThreadStack with K=7 and partial failure on 2nd item still succeeds with >=1 delivered.
        let deliverer = Arc::new(FlakyNativeDeliverer {
            attempts: AtomicUsize::new(0),
            delivered: Mutex::new(Vec::new()),
            fail_on_attempt: Some(1),
            fail_all: false,
        });
        let fallback = Arc::new(CaptureSink::default());
        let sink = GuiNotificationSink::with_components(
            fallback.clone(),
            Arc::new(super::otp_cache::SystemClipboardWriter),
            deliverer.clone(),
        );
        sink.send_digest_batch(&make_batch(
            DigestDeliveryMode::NativeThreadStack,
        ))
        .expect("partial failure must return Ok");
        {
            let sent = deliverer.delivered.lock().expect("lock").clone();
            // 5 items attempted (1 failed) + 1 overflow card = 5 delivered.
            if !cfg!(target_os = "linux") {
                assert_eq!(sent.len(), 5);
                assert!(!sent[0].silent_delivery);
                assert!(sent[1].silent_delivery);
                let overflow = sent.last().expect("overflow card");
                assert!(overflow.silent_delivery);
                assert_eq!(
                    overflow.target.as_ref().and_then(|t| t.action_intent),
                    Some(NotificationActionIntent::OpenDigestBatch)
                );
                assert!(fallback.sent.lock().expect("lock").is_empty());
            }
        }

        // Case 2: Total native failure falls back once to summary.
        let all_fail = Arc::new(FlakyNativeDeliverer {
            attempts: AtomicUsize::new(0),
            delivered: Mutex::new(Vec::new()),
            fail_on_attempt: None,
            fail_all: true,
        });
        let fallback2 = Arc::new(CaptureSink::default());
        let sink2 = GuiNotificationSink::with_components(
            fallback2.clone(),
            Arc::new(super::otp_cache::SystemClipboardWriter),
            all_fail,
        );
        sink2
            .send_digest_batch(&make_batch(
                DigestDeliveryMode::NativeThreadStack,
            ))
            .expect("fallback on total fail");
        assert_eq!(fallback2.sent.lock().expect("lock").len(), 1);

        // Case 3: SingleSummaryCard delivers only 1 summary card.
        let single_deliv = Arc::new(FlakyNativeDeliverer::default());
        let sink3 = GuiNotificationSink::with_components(
            Arc::new(CaptureSink::default()),
            Arc::new(super::otp_cache::SystemClipboardWriter),
            single_deliv.clone(),
        );
        sink3
            .send_digest_batch(&make_batch(
                DigestDeliveryMode::SingleSummaryCard,
            ))
            .expect("single summary card");
        assert_eq!(single_deliv.delivered.lock().expect("lock").len(), 1);
    }

    #[test]
    fn windows_interactive_toast_xml_and_linux_action_plans_never_leak_otp() {
        use super::linux_plan::{
            build_linux_notify_actions, linux_clipboard_command_candidates,
        };
        use super::win_toast::{
            MAX_WINDOWS_TOAST_GROUP_LEN, ToastActivationAction,
            parse_toast_activation_args, render_interactive_toast_xml,
            truncate_windows_toast_group,
        };

        let otp_payload = NotificationPayload {
            title: "验证码 654321 · 登录".to_owned(),
            body: "安全登录通知".to_owned(),
            urgency: Urgency::Instant,
            otp_code: Some("654321".to_owned()),
            target: None,
            thread_group_id: None,
            silent_delivery: false,
            reply_capable: false,
            digest_batch_id: None,
        };

        let interactive_xml =
            render_interactive_toast_xml("nid-123", &otp_payload);
        assert!(interactive_xml.contains(
            "<action content=\"复制验证码\" arguments=\"action=copy_otp&amp;nid=nid-123\" activationType=\"foreground\"/>"
        ));
        let actions_segment = interactive_xml
            .split("<actions>")
            .nth(1)
            .expect("actions segment");
        assert!(
            !actions_segment.contains("654321"),
            "WinRT <action arguments> must never contain plaintext OTP"
        );

        let headless_xml =
            tuulik_daemon::WindowsNotificationAdapter::render_toast_xml(
                &otp_payload,
            );
        assert!(
            !headless_xml.contains("<action "),
            "headless WindowsNotificationAdapter XML must remain free of interactive buttons"
        );

        let long_group = format!("tuulik-digest:{}", "a".repeat(96));
        let truncated_a = truncate_windows_toast_group(&long_group);
        let truncated_b = truncate_windows_toast_group(&long_group);
        assert_eq!(truncated_a, truncated_b);
        assert!(truncated_a.len() <= MAX_WINDOWS_TOAST_GROUP_LEN);

        assert_eq!(
            parse_toast_activation_args("action=copy_otp&nid=nid-123"),
            ToastActivationAction::CopyOtp {
                notification_id: "nid-123".to_owned()
            }
        );
        assert_eq!(
            parse_toast_activation_args(""),
            ToastActivationAction::Activate
        );

        assert_eq!(
            build_linux_notify_actions(true, true),
            vec!["default", "查看", "copy_otp", "复制验证码"]
        );
        assert!(build_linux_notify_actions(false, true).is_empty());

        let wayland = linux_clipboard_command_candidates(Some("wayland-0"));
        assert_eq!(wayland[0].0, "wl-copy");
        for (_, args) in wayland {
            assert!(!args.contains(&"654321"));
        }
    }

    #[test]
    fn windows_1601_epoch_ephemeral_toast_xml_and_linux_ephemeral_plan() {
        use super::EphemeralNoticeSpec;
        use super::linux_plan::{
            LINUX_EPHEMERAL_EXPIRE_TIMEOUT_MS, build_linux_ephemeral_actions,
            linux_ephemeral_bool_hints, next_ephemeral_replaces_id,
        };
        use super::win_toast::{
            ToastActivationAction, WINDOWS_EPHEMERAL_TOAST_GROUP,
            WINDOWS_EPHEMERAL_TOAST_TAG, parse_toast_activation_args,
            render_ephemeral_toast_xml,
            unix_timestamp_to_windows_universal_time,
        };

        assert_eq!(
            unix_timestamp_to_windows_universal_time(0, 0),
            Some(116_444_736_000_000_000)
        );
        assert_eq!(
            unix_timestamp_to_windows_universal_time(
                1_700_000_000,
                123_456_700
            ),
            Some((1_700_000_000 + 11_644_473_600) * 10_000_000 + 1_234_567)
        );

        let spec = EphemeralNoticeSpec::otp_copied();
        let xml = render_ephemeral_toast_xml(spec.title, spec.body);
        assert!(xml.contains("activationType=\"background\""));
        assert!(xml.contains("launch=\"action=noop\""));
        assert!(xml.contains("duration=\"short\""));
        assert!(xml.contains("<audio silent=\"true\"/>"));
        assert!(!xml.contains("<actions>"));
        assert!(xml.contains("已复制验证码"));

        assert_eq!(WINDOWS_EPHEMERAL_TOAST_TAG, "otp-copied");
        assert_eq!(WINDOWS_EPHEMERAL_TOAST_GROUP, "tuulik-ephemeral");
        assert_eq!(
            parse_toast_activation_args("action=noop"),
            ToastActivationAction::Noop
        );

        assert_eq!(LINUX_EPHEMERAL_EXPIRE_TIMEOUT_MS, 3_000);
        assert!(build_linux_ephemeral_actions().is_empty());
        assert_eq!(next_ephemeral_replaces_id(None), 0);
        assert_eq!(next_ephemeral_replaces_id(Some(77)), 77);
        assert_eq!(
            linux_ephemeral_bool_hints(),
            [("transient", true), ("suppress-sound", true)]
        );
    }

    #[test]
    fn gui_sink_testing_helpers_cover_copy_otp_secret_native_and_fallback() {
        use zeroize::Zeroizing;

        #[derive(Debug, Default)]
        struct TestClipboard {
            values: Mutex<Vec<String>>,
        }

        impl super::otp_cache::ClipboardWriter for TestClipboard {
            fn write_concealed_text(
                &self,
                _app_handle: Option<&tauri::AppHandle>,
                text: &str,
            ) -> Result<(), String> {
                self.values.lock().expect("lock").push(text.to_owned());
                Ok(())
            }
        }

        #[derive(Debug)]
        struct ConfigurableDeliverer {
            can_deliver: bool,
            ephemeral_specs: Mutex<Vec<super::EphemeralNoticeSpec>>,
        }

        impl super::NativeDeliverer for ConfigurableDeliverer {
            fn can_deliver_native(&self, _sink: &GuiNotificationSink) -> bool {
                self.can_deliver
            }

            fn deliver(
                &self,
                _sink: &GuiNotificationSink,
                _notification_id: &str,
                _payload: &NotificationPayload,
            ) -> Result<(), String> {
                Ok(())
            }

            fn deliver_ephemeral(
                &self,
                _sink: &GuiNotificationSink,
                spec: &super::EphemeralNoticeSpec,
            ) -> Result<(), String> {
                self.ephemeral_specs.lock().expect("lock").push(*spec);
                Ok(())
            }
        }

        let clipboard_native = Arc::new(TestClipboard::default());
        let deliverer_native = Arc::new(ConfigurableDeliverer {
            can_deliver: true,
            ephemeral_specs: Mutex::new(Vec::new()),
        });
        let sink_native = GuiNotificationSink::with_components(
            Arc::new(CaptureSink::default()),
            clipboard_native.clone(),
            deliverer_native.clone(),
        );
        let native_dto = sink_native
            .copy_otp_secret_to_clipboard_and_notify(Zeroizing::new(
                "314159".to_owned(),
            ))
            .expect("native copy");
        assert!(native_dto.copied);
        assert!(native_dto.native_notice_sent);
        assert!(!native_dto.fallback_toast_required);
        assert_eq!(
            *clipboard_native.values.lock().expect("lock"),
            vec!["314159"]
        );
        assert_eq!(
            deliverer_native.ephemeral_specs.lock().expect("lock").len(),
            1
        );
        let native_json = serde_json::to_string(&native_dto).expect("json");
        assert!(!native_json.contains("314159"));

        let clipboard_fallback = Arc::new(TestClipboard::default());
        let deliverer_fallback = Arc::new(ConfigurableDeliverer {
            can_deliver: false,
            ephemeral_specs: Mutex::new(Vec::new()),
        });
        let sink_fallback = GuiNotificationSink::with_components(
            Arc::new(CaptureSink::default()),
            clipboard_fallback.clone(),
            deliverer_fallback.clone(),
        );
        let fallback_dto = sink_fallback
            .copy_otp_secret_to_clipboard_and_notify(Zeroizing::new(
                "271828".to_owned(),
            ))
            .expect("fallback copy");
        assert!(fallback_dto.copied);
        assert!(!fallback_dto.native_notice_sent);
        assert!(fallback_dto.fallback_toast_required);
        assert_eq!(
            *clipboard_fallback.values.lock().expect("lock"),
            vec!["271828"]
        );
        assert!(
            deliverer_fallback
                .ephemeral_specs
                .lock()
                .expect("lock")
                .is_empty()
        );
        let fallback_json = serde_json::to_string(&fallback_dto).expect("json");
        assert!(!fallback_json.contains("271828"));
    }
}
