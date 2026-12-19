//! macOS native `UNUserNotificationCenter` notification delivery, delegate
//! registration, foreground presentation, and click activation.
//!
//! Strictly guards all `UNUserNotificationCenter::currentNotificationCenter()`
//! calls behind `NSBundle::mainBundle().bundleIdentifier().is_some()` so bare
//! `cargo run` / `cargo test` binaries never abort with
//! `NSInternalInconsistencyException`.

#![expect(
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
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSPasteboard,
    NSPasteboardItem, NSPasteboardTypeString, NSPasteboardWriting,
};
use objc2_foundation::{
    NSArray, NSBundle, NSData, NSDictionary, NSError, NSObject,
    NSObjectProtocol, NSSet, NSString, ns_string,
};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus,
    UNMutableNotificationContent, UNNotification, UNNotificationAction,
    UNNotificationActionOptions, UNNotificationCategory,
    UNNotificationCategoryOptions, UNNotificationDismissActionIdentifier,
    UNNotificationInterruptionLevel, UNNotificationPresentationOptions,
    UNNotificationRequest, UNNotificationResponse, UNNotificationSettings,
    UNNotificationSound, UNTextInputNotificationAction,
    UNTextInputNotificationResponse, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};
use tuulik_core::{
    NotificationActionIntent, NotificationPayload, NotificationTarget,
    NotificationTargetKind,
};
use tuulik_daemon::sanitize_notification_text;
use zeroize::Zeroizing;

use super::ephemeral::{EphemeralDismissTracker, EphemeralNoticeSpec};
use super::quick_reply::{
    TUULIK_ACT_QUICK_REPLY, TUULIK_CAT_REPLY, supports_inline_quick_reply,
};
use super::{
    GuiNotificationSink, OsNotificationPermissionStatus, target_kind_str,
};

const NOTIFICATION_SETTINGS_TIMEOUT: Duration = Duration::from_secs(2);
const NOTIFICATION_AUTH_TIMEOUT: Duration = Duration::from_secs(30);
const CLIPBOARD_WRITE_TIMEOUT: Duration = Duration::from_secs(2);
pub(super) const MAX_PENDING_AUTH_REQUESTS: usize = 8;
pub(super) const TUULIK_CAT_OTP: &str = "TUULIK_CAT_OTP";
pub(super) const TUULIK_ACT_COPY_OTP: &str = "TUULIK_ACT_COPY_OTP";
pub(super) const MACOS_EPHEMERAL_OTP_COPIED_ID: &str =
    "tuulik-ephemeral-otp-copied-ack";
pub(super) const USER_INFO_KEY_EPHEMERAL: &str = "tuulik_ephemeral";
pub(super) const USER_INFO_KEY_NO_ACTIVATE: &str = "tuulik_no_activate";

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
            notification: &UNNotification,
            completion_handler: &block2::DynBlock<
                dyn Fn(UNNotificationPresentationOptions),
            >,
        ) {
            let content = notification.request().content();
            let level = content.interruptionLevel();
            let user_info = content.userInfo();
            let is_ephemeral = user_info_flag_is_one(
                &user_info,
                ns_string!(USER_INFO_KEY_EPHEMERAL),
            );
            let options =
                presentation_options_for_notification(level, is_ephemeral);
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
            let request_identifier = request.identifier().to_string();
            let user_info = request.content().userInfo();
            let is_ephemeral = user_info_flag_is_one(
                &user_info,
                ns_string!(USER_INFO_KEY_EPHEMERAL),
            );
            let no_activate = user_info_flag_is_one(
                &user_info,
                ns_string!(USER_INFO_KEY_NO_ACTIVATE),
            );
            if should_ignore_activation_for_flags(
                is_ephemeral,
                no_activate,
                request_identifier == MACOS_EPHEMERAL_OTP_COPIED_ID,
            ) {
                let center =
                    UNUserNotificationCenter::currentNotificationCenter();
                remove_notification_by_identifier(&center, &request_identifier);
                completion_handler.call(());
                return;
            }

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
                if &*action_id == ns_string!(TUULIK_ACT_COPY_OTP) {
                    sink.handle_copy_otp(&notification_id, fallback_target);
                } else {
                    let _ = sink.handle_notification_activated_with_target(
                        &notification_id,
                        fallback_target,
                    );
                }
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

pub(super) const fn presentation_options_for_interruption_level(
    level: UNNotificationInterruptionLevel,
) -> UNNotificationPresentationOptions {
    if matches!(level, UNNotificationInterruptionLevel::Passive) {
        UNNotificationPresentationOptions::List
    } else {
        UNNotificationPresentationOptions::from_bits_retain(
            UNNotificationPresentationOptions::Banner.bits()
                | UNNotificationPresentationOptions::List.bits()
                | UNNotificationPresentationOptions::Sound.bits(),
        )
    }
}

pub(super) const fn presentation_options_for_notification(
    level: UNNotificationInterruptionLevel,
    is_ephemeral: bool,
) -> UNNotificationPresentationOptions {
    if is_ephemeral {
        UNNotificationPresentationOptions::Banner
    } else {
        presentation_options_for_interruption_level(level)
    }
}

pub(super) const fn should_deliver_ephemeral_for_auth_status(
    status: UNAuthorizationStatus,
) -> bool {
    matches!(
        status,
        UNAuthorizationStatus::Authorized | UNAuthorizationStatus::Provisional
    )
}

pub(super) const fn should_ignore_activation_for_flags(
    is_ephemeral: bool,
    no_activate: bool,
    is_ephemeral_id: bool,
) -> bool {
    is_ephemeral || no_activate || is_ephemeral_id
}

pub(super) const fn ephemeral_user_info_pairs()
-> [(&'static str, &'static str); 2] {
    [
        (USER_INFO_KEY_EPHEMERAL, "1"),
        (USER_INFO_KEY_NO_ACTIVATE, "1"),
    ]
}

fn build_notification_categories() -> Retained<NSSet<UNNotificationCategory>> {
    let empty_intents: Retained<NSArray<NSString>> = NSArray::new();

    let copy_otp_action =
        UNNotificationAction::actionWithIdentifier_title_options(
            ns_string!(TUULIK_ACT_COPY_OTP),
            ns_string!("复制验证码"),
            UNNotificationActionOptions::empty(),
        );
    let otp_actions = NSArray::from_slice(&[&*copy_otp_action]);
    let otp_category =
        UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
            ns_string!(TUULIK_CAT_OTP),
            &otp_actions,
            &empty_intents,
            UNNotificationCategoryOptions::empty(),
        );

    let quick_reply_action = UNTextInputNotificationAction::actionWithIdentifier_title_options_textInputButtonTitle_textInputPlaceholder(
        ns_string!(TUULIK_ACT_QUICK_REPLY),
        ns_string!("快速回复"),
        UNNotificationActionOptions::empty(),
        ns_string!("发送"),
        ns_string!("输入快速回复..."),
    );
    let quick_reply_super: Retained<UNNotificationAction> =
        Retained::into_super(quick_reply_action);
    let reply_actions = NSArray::from_retained_slice(&[quick_reply_super]);
    let reply_category =
        UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
            ns_string!(TUULIK_CAT_REPLY),
            &reply_actions,
            &empty_intents,
            UNNotificationCategoryOptions::empty(),
        );

    NSSet::from_retained_slice(&[otp_category, reply_category])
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
    let categories = build_notification_categories();
    center.setNotificationCategories(&categories);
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
        #[expect(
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

fn build_user_info_entries(
    notification_id: &str,
    payload: &NotificationPayload,
) -> Vec<(&'static NSString, String)> {
    // Carry strictly short identifiers in userInfo; never put message bodies or
    // plaintext OTP codes inside userInfo.
    let mut entries =
        vec![(ns_string!("notificationId"), notification_id.to_owned())];
    if let Some(target) = &payload.target {
        entries.push((
            ns_string!("kind"),
            target_kind_str(target.kind).to_owned(),
        ));
        if let Some(account_id) = &target.account_id {
            entries.push((ns_string!("accountId"), account_id.clone()));
        }
        if let Some(folder_role) = &target.folder_role {
            entries.push((ns_string!("folderRole"), folder_role.clone()));
        }
        if let Some(category_id) = &target.category_id {
            entries.push((ns_string!("categoryId"), category_id.clone()));
        }
        if let Some(message_id) = &target.message_id {
            entries.push((ns_string!("messageId"), message_id.clone()));
        }
        if let Some(intent) = target.action_intent {
            entries.push((
                ns_string!("actionIntent"),
                action_intent_str(intent).to_owned(),
            ));
        }
        if let Some(batch_id) = &target.digest_batch_id {
            entries.push((ns_string!("digestBatchId"), batch_id.clone()));
        }
        if let Some(failed_reply_id) = &target.failed_reply_id {
            entries
                .push((ns_string!("failedReplyId"), failed_reply_id.clone()));
        }
    } else if let Some(batch_id) = &payload.digest_batch_id {
        entries.push((ns_string!("digestBatchId"), batch_id.clone()));
    }
    entries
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

    if payload
        .otp_code
        .as_deref()
        .is_some_and(|code| !code.trim().is_empty())
    {
        content.setSubtitle(ns_string!("点击「复制验证码」可静默复制"));
        content.setCategoryIdentifier(ns_string!(TUULIK_CAT_OTP));
    } else if supports_inline_quick_reply(payload) {
        content.setCategoryIdentifier(ns_string!(TUULIK_CAT_REPLY));
    }
    if let Some(group_id) = &payload.thread_group_id {
        content.setThreadIdentifier(&NSString::from_str(group_id));
    }
    if payload.silent_delivery {
        content.setInterruptionLevel(UNNotificationInterruptionLevel::Passive);
        content.setSound(None);
    } else {
        content.setSound(Some(&UNNotificationSound::defaultSound()));
    }

    let raw_entries = build_user_info_entries(notification_id, payload);
    let mut keys: Vec<&NSString> = Vec::with_capacity(raw_entries.len());
    let mut values: Vec<Retained<NSString>> =
        Vec::with_capacity(raw_entries.len());
    for (k, v) in raw_entries {
        keys.push(k);
        values.push(NSString::from_str(&v));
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

    let notif_id_ns = NSString::from_str(notification_id);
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

pub(super) fn has_ephemeral_permission_sync() -> bool {
    if guard_sync_wait_off_main_thread(
        MainThreadMarker::new().is_some(),
        has_bundle_identifier(),
    )
    .is_some()
    {
        return false;
    }
    let center = UNUserNotificationCenter::currentNotificationCenter();
    let (tx, rx) = mpsc::sync_channel(1);
    let handler =
        RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
            // SAFETY: `UNUserNotificationCenter` passes a valid non-null
            // `UNNotificationSettings` object for the duration of this handler.
            let status = unsafe { settings.as_ref().authorizationStatus() };
            let _ = tx.send(should_deliver_ephemeral_for_auth_status(status));
        });
    center.getNotificationSettingsWithCompletionHandler(&handler);
    rx.recv_timeout(NOTIFICATION_SETTINGS_TIMEOUT)
        .unwrap_or(false)
}

fn build_ephemeral_notification_request(
    spec: &EphemeralNoticeSpec,
) -> Retained<UNNotificationRequest> {
    let content = UNMutableNotificationContent::new();
    let title = sanitize_notification_text(spec.title, 160);
    let body = sanitize_notification_text(spec.body, 400);
    content.setTitle(&NSString::from_str(&title));
    content.setBody(&NSString::from_str(&body));
    content.setSound(None);
    content.setInterruptionLevel(UNNotificationInterruptionLevel::Active);

    let pairs = ephemeral_user_info_pairs();
    let keys: Vec<Retained<NSString>> =
        pairs.iter().map(|(k, _)| NSString::from_str(k)).collect();
    let key_refs: Vec<&NSString> = keys.iter().map(|k| &**k).collect();
    let values: Vec<Retained<NSString>> =
        pairs.iter().map(|(_, v)| NSString::from_str(v)).collect();
    let val_refs: Vec<&AnyObject> =
        values.iter().map(|v| -> &AnyObject { v }).collect();
    let user_info = NSDictionary::from_slices(&key_refs, &val_refs);
    // SAFETY: keys and values are valid `NSString` instances, and `userInfo`
    // accepts an untyped `NSDictionary`.
    unsafe {
        let untyped_user_info =
            Retained::cast_unchecked::<NSDictionary>(user_info);
        content.setUserInfo(&untyped_user_info);
    }

    UNNotificationRequest::requestWithIdentifier_content_trigger(
        ns_string!(MACOS_EPHEMERAL_OTP_COPIED_ID),
        &content,
        None,
    )
}

fn remove_notification_by_identifier(
    center: &UNUserNotificationCenter,
    identifier: &str,
) {
    let id_ns = NSString::from_str(identifier);
    let ids = NSArray::from_slice(&[&*id_ns]);
    center.removeDeliveredNotificationsWithIdentifiers(&ids);
    center.removePendingNotificationRequestsWithIdentifiers(&ids);
}

pub(super) fn deliver_ephemeral_notice(
    spec: &EphemeralNoticeSpec,
    tracker: &Arc<Mutex<EphemeralDismissTracker>>,
) -> Result<(), String> {
    let Some(bundle_id) = current_bundle_identifier() else {
        return Err("macOS bundle identifier missing".to_owned());
    };

    let generation = tracker
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .begin_generation(spec.slot_key);
    let spec_owned = *spec;
    let tracker_for_settings = Arc::clone(tracker);
    let center = UNUserNotificationCenter::currentNotificationCenter();

    let settings_handler = RcBlock::new(
        move |settings: NonNull<UNNotificationSettings>| {
            // SAFETY: `UNUserNotificationCenter` passes a valid non-null
            // `UNNotificationSettings` object for the duration of this handler.
            let status = unsafe { settings.as_ref().authorizationStatus() };
            if !should_deliver_ephemeral_for_auth_status(status) {
                tracing::debug!(
                    bundle_id = %bundle_id,
                    status = ?status,
                    "skipping macOS ephemeral notice because authorization is not Authorized/Provisional"
                );
                return;
            }
            if !tracker_for_settings
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_current(spec_owned.slot_key, generation)
            {
                return;
            }

            let cb_center =
                UNUserNotificationCenter::currentNotificationCenter();
            let request = build_ephemeral_notification_request(&spec_owned);
            let bundle_id_for_add = bundle_id.clone();
            let tracker_for_add = Arc::clone(&tracker_for_settings);

            let add_handler = RcBlock::new(move |err: *mut NSError| {
                if !err.is_null() {
                    // SAFETY: non-null NSError pointer provided by UserNotifications.
                    let desc = unsafe { (&*err).localizedDescription() };
                    tracing::warn!(
                        bundle_id = %bundle_id_for_add,
                        error = %desc,
                        "macOS ephemeral notification delivery failed"
                    );
                    return;
                }
                let is_still_current = tracker_for_add
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .is_current(spec_owned.slot_key, generation);
                if !is_still_current {
                    return;
                }

                let tracker_for_timer = Arc::clone(&tracker_for_add);
                let slot_key = spec_owned.slot_key;
                let dismiss_after = spec_owned.dismiss_after;
                let join_handle = tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(dismiss_after).await;
                    let should_remove = tracker_for_timer
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .complete_generation(slot_key, generation);
                    if should_remove && has_bundle_identifier() {
                        let rm_center =
                            UNUserNotificationCenter::currentNotificationCenter(
                            );
                        remove_notification_by_identifier(
                            &rm_center,
                            MACOS_EPHEMERAL_OTP_COPIED_ID,
                        );
                    }
                });
                let abort_handle = join_handle.inner().abort_handle();
                let _ = tracker_for_add
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .register_dismiss_task(slot_key, generation, abort_handle);
            });

            cb_center.addNotificationRequest_withCompletionHandler(
                &request,
                Some(&add_handler),
            );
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

fn user_info_flag_is_one(user_info: &NSDictionary, key: &NSString) -> bool {
    user_info_str(user_info, key).as_deref() == Some("1")
}

fn extract_notification_id(request: &UNNotificationRequest) -> String {
    let user_info = request.content().userInfo();
    if let Some(id) = user_info_str(&user_info, ns_string!("notificationId")) {
        return id;
    }
    request.identifier().to_string()
}

const fn action_intent_str(intent: NotificationActionIntent) -> &'static str {
    match intent {
        NotificationActionIntent::OpenMessage => "openMessage",
        NotificationActionIntent::OpenQuickReply => "openQuickReply",
        NotificationActionIntent::OpenDigestBatch => "openDigestBatch",
        NotificationActionIntent::RetryFailedReply => "retryFailedReply",
        NotificationActionIntent::ReauthorizeAccount => "reauthorizeAccount",
    }
}

fn parse_action_intent(raw: &str) -> Option<NotificationActionIntent> {
    match raw {
        "openMessage" => Some(NotificationActionIntent::OpenMessage),
        "openQuickReply" => Some(NotificationActionIntent::OpenQuickReply),
        "openDigestBatch" => Some(NotificationActionIntent::OpenDigestBatch),
        "retryFailedReply" => Some(NotificationActionIntent::RetryFailedReply),
        "reauthorizeAccount" => {
            Some(NotificationActionIntent::ReauthorizeAccount)
        }
        _ => None,
    }
}

pub(super) fn write_concealed_clipboard(
    app_handle: Option<&tauri::AppHandle>,
    text: &str,
) -> Result<(), String> {
    if MainThreadMarker::new().is_some() {
        return write_concealed_pasteboard_on_main_thread(text);
    }
    let Some(app) = app_handle else {
        return Err(
            "AppHandle unavailable for main-thread macOS pasteboard write"
                .to_owned(),
        );
    };
    let secret = Zeroizing::new(text.to_owned());
    let (tx, rx) = mpsc::sync_channel(1);
    app.run_on_main_thread(move || {
        let res = write_concealed_pasteboard_on_main_thread(secret.as_str());
        let _ = tx.send(res);
    })
    .map_err(|err| err.to_string())?;
    rx.recv_timeout(CLIPBOARD_WRITE_TIMEOUT).map_err(|_| {
        "timed out waiting for main-thread pasteboard write".to_owned()
    })?
}

fn write_concealed_pasteboard_on_main_thread(text: &str) -> Result<(), String> {
    let pasteboard = NSPasteboard::generalPasteboard();
    let item = NSPasteboardItem::new();
    let ns_text = NSString::from_str(text);
    // SAFETY: `NSPasteboardTypeString` is an immutable Apple AppKit constant.
    let string_type = unsafe { NSPasteboardTypeString };
    if !item.setString_forType(&ns_text, string_type) {
        return Err("failed setting NSPasteboardTypeString".to_owned());
    }
    let empty_data = NSData::new();
    let _ = item.setData_forType(
        &empty_data,
        ns_string!("org.nspasteboard.TransientType"),
    );
    let _ = item.setData_forType(
        &empty_data,
        ns_string!("org.nspasteboard.ConcealedType"),
    );
    pasteboard.clearContents();
    let writable: &ProtocolObject<dyn NSPasteboardWriting> =
        ProtocolObject::from_ref(&*item);
    let objects = NSArray::from_slice(&[writable]);
    if !pasteboard.writeObjects(&objects) {
        return Err("NSPasteboard writeObjects returned false".to_owned());
    }
    Ok(())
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
        .and_then(parse_action_intent);
    let digest_batch_id =
        user_info_str(&user_info, ns_string!("digestBatchId"));
    let failed_reply_id =
        user_info_str(&user_info, ns_string!("failedReplyId"));

    if kind_str.is_none()
        && account_id.is_none()
        && folder_role.is_none()
        && category_id.is_none()
        && message_id.is_none()
        && action_intent.is_none()
        && digest_batch_id.is_none()
        && failed_reply_id.is_none()
    {
        return None;
    }

    let kind = match kind_str.as_deref() {
        Some("message") => NotificationTargetKind::Message,
        Some("digest") => NotificationTargetKind::Digest,
        Some("account") => NotificationTargetKind::Account,
        _ if message_id.is_some() => NotificationTargetKind::Message,
        _ if digest_batch_id.is_some() || category_id.is_some() => {
            NotificationTargetKind::Digest
        }
        _ => NotificationTargetKind::Account,
    };

    Some(NotificationTarget {
        kind,
        account_id,
        folder_role,
        category_id,
        message_id,
        action_intent,
        digest_batch_id,
        failed_reply_id,
    })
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

pub(super) fn open_notification_settings() -> Result<bool, String> {
    std::process::Command::new("open")
        .arg("x-apple.systempreferences:com.apple.Notifications-Settings.extension")
        .status()
        .map(|s| s.success())
        .map_err(|err| format!("failed launching macOS notification settings: {err}"))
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

    #[test]
    fn passive_interruption_level_presents_list_only_without_banner_or_sound() {
        let passive_opts = presentation_options_for_interruption_level(
            UNNotificationInterruptionLevel::Passive,
        );
        assert_eq!(passive_opts, UNNotificationPresentationOptions::List);
        assert!(
            !passive_opts.contains(UNNotificationPresentationOptions::Banner)
        );
        assert!(
            !passive_opts.contains(UNNotificationPresentationOptions::Sound)
        );

        let active_opts = presentation_options_for_interruption_level(
            UNNotificationInterruptionLevel::Active,
        );
        assert!(
            active_opts.contains(UNNotificationPresentationOptions::Banner)
        );
        assert!(active_opts.contains(UNNotificationPresentationOptions::List));
        assert!(active_opts.contains(UNNotificationPresentationOptions::Sound));
    }

    #[test]
    fn user_info_never_contains_plaintext_otp_and_preserves_batch_intent() {
        let payload = NotificationPayload {
            title: "验证码 839201 · 登录验证".to_owned(),
            body: "一键复制验证码：839201 · auth@example.com".to_owned(),
            urgency: Urgency::Instant,
            otp_code: Some("839201".to_owned()),
            target: Some(NotificationTarget {
                kind: NotificationTargetKind::Digest,
                account_id: Some("acc-1".to_owned()),
                folder_role: Some("inbox".to_owned()),
                category_id: Some("verification".to_owned()),
                message_id: Some("msg-otp-1".to_owned()),
                action_intent: Some(NotificationActionIntent::OpenDigestBatch),
                digest_batch_id: Some("digbatch-77".to_owned()),
                failed_reply_id: None,
            }),
            thread_group_id: Some("tuulik-digest:acc-1".to_owned()),
            silent_delivery: true,
            reply_capable: false,
            digest_batch_id: Some("digbatch-77".to_owned()),
        };

        let entries = build_user_info_entries("notif-otp-77", &payload);
        for (key, value) in &entries {
            assert_ne!(value, "839201");
            assert!(!value.contains("839201"));
            assert!(!key.to_string().to_ascii_lowercase().contains("otp"));
        }
        assert!(entries.iter().any(|(k, v)| {
            k.to_string() == "actionIntent" && v == "openDigestBatch"
        }));
        assert!(entries.iter().any(|(k, v)| {
            k.to_string() == "digestBatchId" && v == "digbatch-77"
        }));
    }

    #[test]
    fn ephemeral_notice_requires_authorized_or_provisional_and_presents_banner_only()
     {
        assert!(should_deliver_ephemeral_for_auth_status(
            UNAuthorizationStatus::Authorized
        ));
        assert!(should_deliver_ephemeral_for_auth_status(
            UNAuthorizationStatus::Provisional
        ));
        assert!(!should_deliver_ephemeral_for_auth_status(
            UNAuthorizationStatus::NotDetermined
        ));
        assert!(!should_deliver_ephemeral_for_auth_status(
            UNAuthorizationStatus::Denied
        ));
        assert!(!should_deliver_ephemeral_for_auth_status(
            UNAuthorizationStatus::Ephemeral
        ));

        let banner_only = presentation_options_for_notification(
            UNNotificationInterruptionLevel::Active,
            true,
        );
        assert_eq!(banner_only, UNNotificationPresentationOptions::Banner);
        assert!(!banner_only.contains(UNNotificationPresentationOptions::List));
        assert!(
            !banner_only.contains(UNNotificationPresentationOptions::Sound)
        );

        assert!(should_ignore_activation_for_flags(true, false, false));
        assert!(should_ignore_activation_for_flags(false, true, false));
        assert!(should_ignore_activation_for_flags(false, false, true));
        assert!(!should_ignore_activation_for_flags(false, false, false));

        assert_eq!(
            ephemeral_user_info_pairs(),
            [("tuulik_ephemeral", "1"), ("tuulik_no_activate", "1")]
        );

        let spec = EphemeralNoticeSpec::otp_copied();
        let req = build_ephemeral_notification_request(&spec);
        assert_eq!(req.identifier().to_string(), MACOS_EPHEMERAL_OTP_COPIED_ID);
        let content = req.content();
        assert_eq!(content.title().to_string(), "已复制验证码");
        assert_eq!(
            content.body().to_string(),
            "验证码已复制到剪贴板，可直接粘贴"
        );
        assert!(content.sound().is_none());
        assert_eq!(
            content.interruptionLevel(),
            UNNotificationInterruptionLevel::Active
        );
        let user_info = content.userInfo();
        assert_eq!(
            user_info_str(&user_info, ns_string!(USER_INFO_KEY_EPHEMERAL))
                .as_deref(),
            Some("1")
        );
        assert_eq!(
            user_info_str(&user_info, ns_string!(USER_INFO_KEY_NO_ACTIVATE))
                .as_deref(),
            Some("1")
        );
        assert!(
            user_info_str(&user_info, ns_string!("messageId")).is_none(),
            "ephemeral userInfo must carry no navigation target"
        );
    }
}
