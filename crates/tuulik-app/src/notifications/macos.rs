//! macOS native `UNUserNotificationCenter` notification delivery, delegate
//! registration, foreground presentation, and click activation.
//!
//! Strictly guards all `UNUserNotificationCenter::currentNotificationCenter()`
//! calls behind `NSBundle::mainBundle().bundleIdentifier().is_some()` so bare
//! `cargo run` / `cargo test` binaries never abort with
//! `NSInternalInconsistencyException`.

#![allow(
    unsafe_code,
    reason = "objc2 define_class!, UNUserNotificationCenterDelegate, and NSApplication foreground APIs require FFI"
)]

use std::collections::VecDeque;
use std::ptr::NonNull;
use std::sync::{Arc, LazyLock, Mutex, Weak, mpsc};
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, ProtocolObject};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, define_class, msg_send,
};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use objc2_foundation::{
    NSArray, NSBundle, NSDictionary, NSError, NSObject, NSObjectProtocol,
    NSSet, NSString, ns_string,
};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus,
    UNMutableNotificationContent, UNNotification, UNNotificationAction,
    UNNotificationActionOptions, UNNotificationCategory,
    UNNotificationCategoryOptions, UNNotificationDismissActionIdentifier,
    UNNotificationPresentationOptions, UNNotificationRequest,
    UNNotificationResponse, UNNotificationSettings, UNNotificationSound,
    UNTextInputNotificationAction, UNTextInputNotificationResponse,
    UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};
use tuulik_core::{
    NotificationActionIntent, NotificationPayload, NotificationTarget,
    NotificationTargetKind,
};
use tuulik_daemon::sanitize_notification_text;

use super::quick_reply::{
    TUULIK_ACT_QUICK_REPLY, TUULIK_CAT_REPLY, supports_inline_quick_reply,
};
use super::{
    GuiNotificationSink, OsNotificationPermissionStatus, target_kind_str,
};

const NOTIFICATION_SETTINGS_TIMEOUT: Duration = Duration::from_secs(2);
const NOTIFICATION_AUTH_TIMEOUT: Duration = Duration::from_secs(30);
pub(super) const MAX_PENDING_AUTH_REQUESTS: usize = 8;

#[derive(Debug, Default)]
pub(super) struct PendingAuthQueue {
    in_flight: bool,
    entries: VecDeque<(String, NotificationPayload)>,
}

impl PendingAuthQueue {
    pub(super) fn enqueue_and_claim(
        &mut self,
        notification_id: String,
        payload: NotificationPayload,
    ) -> bool {
        while self.entries.len() >= MAX_PENDING_AUTH_REQUESTS {
            let _ = self.entries.pop_front();
        }
        self.entries.push_back((notification_id, payload));
        if self.in_flight {
            false
        } else {
            self.in_flight = true;
            true
        }
    }

    pub(super) fn finish_auth(
        &mut self,
        granted: bool,
    ) -> Vec<(String, NotificationPayload)> {
        self.in_flight = false;
        if granted {
            self.entries.drain(..).collect()
        } else {
            self.entries.clear();
            Vec::new()
        }
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }
}

static PENDING_AUTH_REQUESTS: LazyLock<Mutex<PendingAuthQueue>> =
    LazyLock::new(|| Mutex::new(PendingAuthQueue::default()));

pub(super) struct MacOsNotificationHost {
    _delegate: Retained<TuulikNotificationDelegate>,
}

impl std::fmt::Debug for MacOsNotificationHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MacOsNotificationHost")
            .finish_non_exhaustive()
    }
}

struct DelegateIvars {
    sink: Weak<GuiNotificationSink>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "TuulikNotificationDelegate"]
    #[ivars = DelegateIvars]
    struct TuulikNotificationDelegate;

    unsafe impl NSObjectProtocol for TuulikNotificationDelegate {}

    unsafe impl UNUserNotificationCenterDelegate for TuulikNotificationDelegate {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present_notification(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            completion_handler: &block2::DynBlock<
                dyn Fn(UNNotificationPresentationOptions),
            >,
        ) {
            let options = UNNotificationPresentationOptions::Banner
                | UNNotificationPresentationOptions::List
                | UNNotificationPresentationOptions::Sound;
            completion_handler.call((options,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive_notification_response(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            completion_handler: &block2::DynBlock<dyn Fn()>,
        ) {
            let action_id = response.actionIdentifier();
            // SAFETY: `UNNotificationDismissActionIdentifier` is an immutable
            // Apple framework static NSString constant valid for the process
            // lifetime.
            let is_dismiss =
                &*action_id == unsafe { UNNotificationDismissActionIdentifier };
            if is_dismiss {
                completion_handler.call(());
                return;
            }

            let request = response.notification().request();
            let notification_id = extract_notification_id(&request);
            let fallback_target = extract_notification_target(&request);

            if &*action_id == ns_string!(TUULIK_ACT_QUICK_REPLY) {
                let user_text = response
                    .downcast_ref::<UNTextInputNotificationResponse>()
                    .map(|text_resp| text_resp.userText().to_string());
                if let (Some(sink), Some(reply_text)) =
                    (self.ivars().sink.upgrade(), user_text)
                {
                    sink.spawn_inline_quick_reply(
                        &notification_id,
                        fallback_target,
                        reply_text,
                    );
                }
                completion_handler.call(());
                return;
            }

            if let Some(sink) = self.ivars().sink.upgrade() {
                let _ = sink.handle_notification_activated_with_target(
                    &notification_id,
                    fallback_target,
                );
            }
            completion_handler.call(());
        }
    }
);

// SAFETY: `DelegateIvars` stores only `Weak<GuiNotificationSink>`, which is
// `Send + Sync`, and `UNUserNotificationCenter` retains/dispatches cleanly.
unsafe impl Send for TuulikNotificationDelegate {}
// SAFETY: `DelegateIvars` is immutable after init and `Weak<GuiNotificationSink>`
// is `Sync`.
unsafe impl Sync for TuulikNotificationDelegate {}

impl TuulikNotificationDelegate {
    fn new(sink: Weak<GuiNotificationSink>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(DelegateIvars { sink });
        // SAFETY: `TuulikNotificationDelegate` inherits directly from `NSObject`
        // and its ivars have been initialized above.
        unsafe { msg_send![super(this), init] }
    }
}

pub(super) fn current_bundle_identifier() -> Option<String> {
    NSBundle::mainBundle()
        .bundleIdentifier()
        .map(|id| id.to_string())
        .filter(|id| !id.trim().is_empty())
}

pub(super) fn has_bundle_identifier() -> bool {
    current_bundle_identifier().is_some()
}

pub(super) fn register_delegate(
    sink: &Arc<GuiNotificationSink>,
) -> Option<MacOsNotificationHost> {
    let bundle_id = current_bundle_identifier()?;
    if MainThreadMarker::new().is_none() {
        tracing::warn!(
            bundle_id = %bundle_id,
            "skipping UNUserNotificationCenter delegate registration off main thread"
        );
        return None;
    }

    let delegate = TuulikNotificationDelegate::new(Arc::downgrade(sink));
    let proto: &ProtocolObject<dyn UNUserNotificationCenterDelegate> =
        ProtocolObject::from_ref(&*delegate);
    let center = UNUserNotificationCenter::currentNotificationCenter();
    register_quick_reply_categories(&center);
    center.setDelegate(Some(proto));
    tracing::debug!(
        bundle_id = %bundle_id,
        "registered UNUserNotificationCenter delegate"
    );

    Some(MacOsNotificationHost {
        _delegate: delegate,
    })
}

pub(super) fn activate_ns_application() {
    if let Some(mtm) = MainThreadMarker::new() {
        let app = NSApplication::sharedApplication(mtm);
        let _ = app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        #[allow(
            deprecated,
            reason = "activateIgnoringOtherApps guarantees bringing Tuulik above other apps on click across macOS versions"
        )]
        app.activateIgnoringOtherApps(true);
    }
}

fn guard_sync_wait_off_main_thread(
    on_main_thread: bool,
    has_bundle: bool,
) -> Option<OsNotificationPermissionStatus> {
    if !has_bundle {
        return Some(OsNotificationPermissionStatus::Unsupported);
    }
    if on_main_thread {
        tracing::warn!(
            "refusing synchronous macOS notification permission wait on main thread"
        );
        return Some(OsNotificationPermissionStatus::NotDetermined);
    }
    None
}

pub(super) fn query_permission_status() -> OsNotificationPermissionStatus {
    if let Some(early) = guard_sync_wait_off_main_thread(
        MainThreadMarker::new().is_some(),
        has_bundle_identifier(),
    ) {
        return early;
    }
    let center = UNUserNotificationCenter::currentNotificationCenter();
    let (tx, rx) = mpsc::sync_channel(1);
    let handler =
        RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
            // SAFETY: `UNUserNotificationCenter` passes a valid non-null
            // `UNNotificationSettings` object for the duration of this handler.
            let status = unsafe { settings.as_ref().authorizationStatus() };
            let _ = tx.send(map_auth_status(status));
        });
    center.getNotificationSettingsWithCompletionHandler(&handler);
    rx.recv_timeout(NOTIFICATION_SETTINGS_TIMEOUT)
        .unwrap_or(OsNotificationPermissionStatus::NotDetermined)
}

pub(super) fn request_permission_once() -> OsNotificationPermissionStatus {
    if let Some(early) = guard_sync_wait_off_main_thread(
        MainThreadMarker::new().is_some(),
        has_bundle_identifier(),
    ) {
        return early;
    }
    let current = query_permission_status();
    if current != OsNotificationPermissionStatus::NotDetermined {
        return current;
    }
    let center = UNUserNotificationCenter::currentNotificationCenter();
    let (tx, rx) = mpsc::sync_channel(1);
    let handler = RcBlock::new(move |granted: Bool, _err: *mut NSError| {
        let _ = tx.send(if granted.as_bool() {
            OsNotificationPermissionStatus::Granted
        } else {
            OsNotificationPermissionStatus::Denied
        });
    });
    let options = UNAuthorizationOptions::Alert
        | UNAuthorizationOptions::Sound
        | UNAuthorizationOptions::Badge;
    center.requestAuthorizationWithOptions_completionHandler(options, &handler);
    rx.recv_timeout(NOTIFICATION_AUTH_TIMEOUT)
        .unwrap_or_else(|_| query_permission_status())
}

fn build_notification_request(
    notification_id: &str,
    payload: &NotificationPayload,
) -> Retained<UNNotificationRequest> {
    let content = UNMutableNotificationContent::new();
    let title = sanitize_notification_text(&payload.title, 160);
    let body = sanitize_notification_text(&payload.body, 400);
    content.setTitle(&NSString::from_str(&title));
    content.setBody(&NSString::from_str(&body));

    if let Some(otp) = &payload.otp_code {
        let safe_otp = sanitize_notification_text(otp, 32);
        content.setSubtitle(&NSString::from_str(&format!(
            "一键复制验证码: {safe_otp}"
        )));
    } else if supports_inline_quick_reply(payload) {
        content.setCategoryIdentifier(ns_string!(TUULIK_CAT_REPLY));
    }
    content.setSound(Some(&UNNotificationSound::defaultSound()));

    // Carry strictly short identifiers in userInfo; never put message bodies or
    // OTP codes inside userInfo.
    let notif_id_ns = NSString::from_str(notification_id);
    let mut keys: Vec<&NSString> = vec![ns_string!("notificationId")];
    let mut values: Vec<Retained<NSString>> = vec![notif_id_ns.clone()];

    if let Some(target) = &payload.target {
        keys.push(ns_string!("kind"));
        values.push(NSString::from_str(target_kind_str(target.kind)));
        if let Some(account_id) = &target.account_id {
            keys.push(ns_string!("accountId"));
            values.push(NSString::from_str(account_id));
        }
        if let Some(folder_role) = &target.folder_role {
            keys.push(ns_string!("folderRole"));
            values.push(NSString::from_str(folder_role));
        }
        if let Some(category_id) = &target.category_id {
            keys.push(ns_string!("categoryId"));
            values.push(NSString::from_str(category_id));
        }
        if let Some(message_id) = &target.message_id {
            keys.push(ns_string!("messageId"));
            values.push(NSString::from_str(message_id));
        }
        if let Some(intent) = target.action_intent {
            keys.push(ns_string!("actionIntent"));
            values.push(NSString::from_str(action_intent_str(intent)));
        }
        if let Some(failed_reply_id) = &target.failed_reply_id {
            keys.push(ns_string!("failedReplyId"));
            values.push(NSString::from_str(failed_reply_id));
        }
    }

    let val_refs: Vec<&AnyObject> =
        values.iter().map(|v| -> &AnyObject { v }).collect();
    let user_info = NSDictionary::from_slices(&keys, &val_refs);
    // SAFETY: keys and values are valid `NSString` instances, and `userInfo`
    // accepts an untyped `NSDictionary`.
    unsafe {
        let untyped_user_info =
            Retained::cast_unchecked::<NSDictionary>(user_info);
        content.setUserInfo(&untyped_user_info);
    }

    UNNotificationRequest::requestWithIdentifier_content_trigger(
        &notif_id_ns,
        &content,
        None,
    )
}

fn dispatch_notification_request(
    center: &UNUserNotificationCenter,
    bundle_id: &str,
    notification_id: &str,
    payload: &NotificationPayload,
) {
    let request = build_notification_request(notification_id, payload);
    let bundle_id_owned = bundle_id.to_owned();
    let notif_id_owned = notification_id.to_owned();
    let handler = RcBlock::new(move |err: *mut NSError| {
        if !err.is_null() {
            // SAFETY: non-null NSError pointer provided by UserNotifications.
            let desc = unsafe { (&*err).localizedDescription() };
            tracing::warn!(
                bundle_id = %bundle_id_owned,
                notification_id = %notif_id_owned,
                error = %desc,
                "UNUserNotificationCenter delivery failed"
            );
        }
    });
    center
        .addNotificationRequest_withCompletionHandler(&request, Some(&handler));
}

fn enqueue_and_maybe_request_authorization(
    bundle_id: String,
    notification_id: String,
    payload: NotificationPayload,
) {
    let should_request = PENDING_AUTH_REQUESTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .enqueue_and_claim(notification_id, payload);
    if !should_request {
        return;
    }

    let auth_handler = RcBlock::new(move |granted: Bool, err: *mut NSError| {
        if !err.is_null() {
            // SAFETY: non-null NSError pointer provided by UserNotifications.
            let desc = unsafe { (&*err).localizedDescription() };
            tracing::warn!(
                bundle_id = %bundle_id,
                error = %desc,
                "macOS notification authorization request failed"
            );
        }
        let pending = PENDING_AUTH_REQUESTS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .finish_auth(granted.as_bool());
        if !pending.is_empty() {
            let cb_center =
                UNUserNotificationCenter::currentNotificationCenter();
            for (pending_id, pending_payload) in pending {
                dispatch_notification_request(
                    &cb_center,
                    &bundle_id,
                    &pending_id,
                    &pending_payload,
                );
            }
        }
    });

    let options = UNAuthorizationOptions::Alert
        | UNAuthorizationOptions::Sound
        | UNAuthorizationOptions::Badge;
    UNUserNotificationCenter::currentNotificationCenter()
        .requestAuthorizationWithOptions_completionHandler(
            options,
            &auth_handler,
        );
}

pub(super) fn deliver_native_notification(
    notification_id: &str,
    payload: &NotificationPayload,
) -> Result<(), String> {
    let Some(bundle_id) = current_bundle_identifier() else {
        return Err("macOS bundle identifier missing".to_owned());
    };

    let notification_id_owned = notification_id.to_owned();
    let payload_owned = payload.clone();
    let center = UNUserNotificationCenter::currentNotificationCenter();

    let settings_handler = RcBlock::new(
        move |settings: NonNull<UNNotificationSettings>| {
            // SAFETY: `UNUserNotificationCenter` passes a valid non-null
            // `UNNotificationSettings` object for the duration of this handler.
            let status = unsafe { settings.as_ref().authorizationStatus() };
            match status {
                UNAuthorizationStatus::Authorized
                | UNAuthorizationStatus::Provisional
                | UNAuthorizationStatus::Ephemeral => {
                    let cb_center =
                        UNUserNotificationCenter::currentNotificationCenter();
                    dispatch_notification_request(
                        &cb_center,
                        &bundle_id,
                        &notification_id_owned,
                        &payload_owned,
                    );
                }
                UNAuthorizationStatus::NotDetermined => {
                    enqueue_and_maybe_request_authorization(
                        bundle_id.clone(),
                        notification_id_owned.clone(),
                        payload_owned.clone(),
                    );
                }
                UNAuthorizationStatus::Denied => {
                    tracing::debug!(
                        bundle_id = %bundle_id,
                        "skipping macOS notification because authorization is denied"
                    );
                }
                _ => {
                    tracing::debug!(
                        bundle_id = %bundle_id,
                        "skipping macOS notification for unhandled authorization status"
                    );
                }
            }
        },
    );

    center.getNotificationSettingsWithCompletionHandler(&settings_handler);
    Ok(())
}

fn user_info_str(user_info: &NSDictionary, key: &NSString) -> Option<String> {
    // SAFETY: `objectForKey_unchecked` is a standard Objective-C lookup with
    // an `NSString` key on a valid immutable `NSDictionary`.
    let obj = unsafe { user_info.objectForKey_unchecked(key) }?;
    obj.downcast_ref::<NSString>().map(ToString::to_string)
}

fn extract_notification_id(request: &UNNotificationRequest) -> String {
    let user_info = request.content().userInfo();
    if let Some(id) = user_info_str(&user_info, ns_string!("notificationId")) {
        return id;
    }
    request.identifier().to_string()
}

fn extract_notification_target(
    request: &UNNotificationRequest,
) -> Option<NotificationTarget> {
    let user_info = request.content().userInfo();
    let kind_str = user_info_str(&user_info, ns_string!("kind"));
    let account_id = user_info_str(&user_info, ns_string!("accountId"));
    let folder_role = user_info_str(&user_info, ns_string!("folderRole"));
    let category_id = user_info_str(&user_info, ns_string!("categoryId"));
    let message_id = user_info_str(&user_info, ns_string!("messageId"));
    let action_intent = user_info_str(&user_info, ns_string!("actionIntent"))
        .as_deref()
        .and_then(parse_action_intent_str);
    let failed_reply_id =
        user_info_str(&user_info, ns_string!("failedReplyId"));

    if kind_str.is_none()
        && account_id.is_none()
        && folder_role.is_none()
        && category_id.is_none()
        && message_id.is_none()
        && action_intent.is_none()
        && failed_reply_id.is_none()
    {
        return None;
    }

    let kind = match kind_str.as_deref() {
        Some("message") => NotificationTargetKind::Message,
        Some("digest") => NotificationTargetKind::Digest,
        Some("account") => NotificationTargetKind::Account,
        _ if message_id.is_some() => NotificationTargetKind::Message,
        _ if category_id.is_some() => NotificationTargetKind::Digest,
        _ => NotificationTargetKind::Account,
    };

    Some(NotificationTarget {
        kind,
        account_id,
        folder_role,
        category_id,
        message_id,
        action_intent,
        digest_batch_id: None,
        failed_reply_id,
    })
}

fn register_quick_reply_categories(center: &UNUserNotificationCenter) {
    let quick_reply_action = UNTextInputNotificationAction::actionWithIdentifier_title_options_textInputButtonTitle_textInputPlaceholder(
        ns_string!(TUULIK_ACT_QUICK_REPLY),
        ns_string!("快速回复"),
        UNNotificationActionOptions::empty(),
        ns_string!("发送"),
        ns_string!("输入快速回复..."),
    );
    let action_super: Retained<UNNotificationAction> =
        Retained::into_super(quick_reply_action);
    let actions = NSArray::from_retained_slice(&[action_super]);
    let intents: Retained<NSArray<NSString>> = NSArray::new();
    let category =
        UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
            ns_string!(TUULIK_CAT_REPLY),
            &actions,
            &intents,
            UNNotificationCategoryOptions::empty(),
        );
    let categories = NSSet::from_retained_slice(&[category]);
    center.setNotificationCategories(&categories);
}

const fn action_intent_str(intent: NotificationActionIntent) -> &'static str {
    match intent {
        NotificationActionIntent::OpenMessage => "openMessage",
        NotificationActionIntent::OpenQuickReply => "openQuickReply",
        NotificationActionIntent::OpenDigestBatch => "openDigestBatch",
        NotificationActionIntent::RetryFailedReply => "retryFailedReply",
    }
}

fn parse_action_intent_str(raw: &str) -> Option<NotificationActionIntent> {
    match raw {
        "openMessage" => Some(NotificationActionIntent::OpenMessage),
        "openQuickReply" => Some(NotificationActionIntent::OpenQuickReply),
        "openDigestBatch" => Some(NotificationActionIntent::OpenDigestBatch),
        "retryFailedReply" => Some(NotificationActionIntent::RetryFailedReply),
        _ => None,
    }
}

const fn map_auth_status(
    status: UNAuthorizationStatus,
) -> OsNotificationPermissionStatus {
    match status {
        UNAuthorizationStatus::Authorized
        | UNAuthorizationStatus::Provisional
        | UNAuthorizationStatus::Ephemeral => {
            OsNotificationPermissionStatus::Granted
        }
        UNAuthorizationStatus::Denied => OsNotificationPermissionStatus::Denied,
        _ => OsNotificationPermissionStatus::NotDetermined,
    }
}

#[cfg(test)]
mod tests {
    use tuulik_core::{NotificationPayload, Urgency};

    use super::*;

    fn assert_send_sync<T: Send + Sync>() {}

    fn sample_payload(title: &str) -> NotificationPayload {
        NotificationPayload {
            title: title.to_owned(),
            body: "body".to_owned(),
            urgency: Urgency::Instant,
            otp_code: None,
            target: None,
            thread_group_id: None,
            silent_delivery: false,
            reply_capable: false,
            digest_batch_id: None,
        }
    }

    #[test]
    fn pending_auth_queue_is_send_sync_claims_once_and_enforces_fifo_cap_8() {
        assert_send_sync::<(String, NotificationPayload)>();
        assert_send_sync::<PendingAuthQueue>();

        let mut queue = PendingAuthQueue::default();
        assert!(
            queue.enqueue_and_claim(
                "notif-0".to_owned(),
                sample_payload("Mail 0")
            )
        );
        for idx in 1..12 {
            assert!(
                !queue.enqueue_and_claim(
                    format!("notif-{idx}"),
                    sample_payload(&format!("Mail {idx}")),
                ),
                "concurrent enqueue while in_flight must not trigger duplicate auth prompt"
            );
        }
        assert_eq!(queue.len(), MAX_PENDING_AUTH_REQUESTS);

        let drained = queue.finish_auth(true);
        assert_eq!(drained.len(), MAX_PENDING_AUTH_REQUESTS);
        assert_eq!(drained.first().map(|(id, _)| id.as_str()), Some("notif-4"));
        assert_eq!(drained.last().map(|(id, _)| id.as_str()), Some("notif-11"));
        assert_eq!(queue.len(), 0);

        // After finish_auth(true), a subsequent enqueue atomically re-claims in_flight.
        assert!(queue.enqueue_and_claim(
            "notif-next".to_owned(),
            sample_payload("Mail Next")
        ));
        assert_eq!(queue.len(), 1);

        // finish_auth(false) clears pending entries and resets in_flight.
        assert!(queue.finish_auth(false).is_empty());
        assert_eq!(queue.len(), 0);
        assert!(queue.enqueue_and_claim(
            "notif-after-deny".to_owned(),
            sample_payload("Mail After Deny")
        ));
    }

    #[test]
    fn main_thread_guard_returns_defensively_without_blocking() {
        assert_eq!(
            guard_sync_wait_off_main_thread(true, false),
            Some(OsNotificationPermissionStatus::Unsupported)
        );
        assert_eq!(
            guard_sync_wait_off_main_thread(true, true),
            Some(OsNotificationPermissionStatus::NotDetermined)
        );
        assert_eq!(guard_sync_wait_off_main_thread(false, true), None);
    }
}
