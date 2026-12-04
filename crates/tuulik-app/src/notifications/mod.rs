//! Tri-platform GUI system notification sink with bounded route tracking,
//! zero-`WebView` safe activation/reconstruction, and graceful headless fallback.

mod icon_sync;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod quick_reply;
#[cfg(target_os = "windows")]
mod windows;

pub use icon_sync::sync_notification_icon;

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex, OnceLock, Weak};

use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager};
use tuulik_core::{
    CoreError, NotificationActionIntent, NotificationPayload, NotificationSink,
    NotificationTarget, NotificationTargetKind, Urgency,
};
use tuulik_daemon::DesktopNotificationSink;
use tuulik_daemon::platform::DesktopEnv;

use crate::ipc_client::DaemonBridge;
use crate::lifecycle::MAIN_WINDOW_LABEL;

/// Environment variable disabling OS notification delivery when set to `"1"`.
pub const ENV_DISABLE_OS_NOTIFICATIONS: &str =
    "TUULIK_DISABLE_OS_NOTIFICATIONS";

/// Canonical application / bundle / AUMID identifier for Tuulik.
pub const TUULIK_APP_ID: &str = "io.github.jsonlee12138.tuulik";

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
#[allow(
    clippy::missing_const_for_fn,
    reason = "macOS checks NSBundle::mainBundle at runtime"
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
        let sink = Arc::new(Self {
            self_weak: OnceLock::new(),
            app_handle: OnceLock::new(),
            bridge: OnceLock::new(),
            pending_target: Mutex::new(None),
            routes: Mutex::new(BoundedRouteMap::default()),
            fallback,
            platform_host: Mutex::new(PlatformHostSlot::default()),
        });
        let _ = sink.self_weak.set(Arc::downgrade(&sink));
        sink
    }

    /// Register native OS notification delegates/identities on the GUI main
    /// thread before [`Self::attach_app_handle`] or any notification dispatch.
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
    #[allow(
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
}

impl NotificationSink for GuiNotificationSink {
    fn send(&self, payload: &NotificationPayload) -> Result<(), CoreError> {
        if payload.urgency == Urgency::Silent {
            return Ok(());
        }
        if os_notifications_disabled() {
            return Ok(());
        }
        if self.app_handle.get().is_none() {
            return self.fallback.send(payload);
        }
        if !has_native_notification_identity() {
            return self.fallback.send(payload);
        }

        let notification_id = format!("tuulik-notif-{}", uuid::Uuid::new_v4());
        self.record_route(notification_id.clone(), payload.target.clone());

        let native_res: Result<(), String> = {
            #[cfg(target_os = "macos")]
            {
                macos::deliver_native_notification(&notification_id, payload)
            }
            #[cfg(target_os = "linux")]
            {
                let host = self
                    .platform_host
                    .lock()
                    .ok()
                    .and_then(|guard| guard.linux.clone());
                linux::deliver_native_notification(
                    host.as_ref(),
                    &notification_id,
                    payload,
                )
            }
            #[cfg(target_os = "windows")]
            {
                let weak_sink =
                    self.self_weak.get().cloned().unwrap_or_default();
                windows::deliver_native_notification(
                    weak_sink,
                    &notification_id,
                    payload,
                )
                .map(|toast| {
                    if let Ok(mut slot) = self.platform_host.lock() {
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
                Err("unsupported desktop platform".to_owned())
            }
        };

        if let Err(reason) = native_res {
            tracing::warn!(
                error = %reason,
                "native OS notification delivery unavailable; falling back cleanly"
            );
            return self.fallback.send(payload);
        }

        Ok(())
    }
}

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

fn run_activation_sequence<W, Ensure, Activate, Focus, Emit>(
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

fn bring_app_to_foreground() {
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
    #[allow(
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
        use super::quick_reply::{
            LINUX_ACT_QUICK_REPLY, parse_windows_toast_activation,
            render_interactive_toast_xml, supports_inline_quick_reply,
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
            parse_windows_toast_activation("action=quick_reply&nid=notif-101"),
            (Some("quick_reply"), Some("notif-101"))
        );

        // OTP payload must NEVER expose quick reply even if reply_capable is set.
        let mut otp_payload = replyable.clone();
        otp_payload.otp_code = Some("849216".to_owned());
        assert!(!supports_inline_quick_reply(&otp_payload));
        let otp_xml = render_interactive_toast_xml("notif-otp", &otp_payload);
        assert!(!otp_xml.contains("<input"));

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
}
