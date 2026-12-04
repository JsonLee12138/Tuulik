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

use std::ptr::NonNull;
use std::sync::{Arc, Weak, mpsc};
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, ProtocolObject};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, define_class, msg_send,
};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use objc2_foundation::{
    NSBundle, NSDictionary, NSError, NSObject, NSObjectProtocol, NSString,
    ns_string,
};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus,
    UNMutableNotificationContent, UNNotification,
    UNNotificationDismissActionIdentifier, UNNotificationPresentationOptions,
    UNNotificationRequest, UNNotificationResponse, UNNotificationSettings,
    UNNotificationSound, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};
use tuulik_core::{
    NotificationPayload, NotificationTarget, NotificationTargetKind,
};
use tuulik_daemon::sanitize_notification_text;

use super::{
    GuiNotificationSink, OsNotificationPermissionStatus, target_kind_str,
};

const NOTIFICATION_SETTINGS_TIMEOUT: Duration = Duration::from_secs(2);
const NOTIFICATION_AUTH_TIMEOUT: Duration = Duration::from_secs(30);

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

pub(super) fn has_bundle_identifier() -> bool {
    NSBundle::mainBundle().bundleIdentifier().is_some()
}

pub(super) fn register_delegate(
    sink: &Arc<GuiNotificationSink>,
) -> Option<MacOsNotificationHost> {
    if !has_bundle_identifier() {
        return None;
    }
    if MainThreadMarker::new().is_none() {
        tracing::warn!(
            "skipping UNUserNotificationCenter delegate registration off main thread"
        );
        return None;
    }

    let delegate = TuulikNotificationDelegate::new(Arc::downgrade(sink));
    let proto: &ProtocolObject<dyn UNUserNotificationCenterDelegate> =
        ProtocolObject::from_ref(&*delegate);
    let center = UNUserNotificationCenter::currentNotificationCenter();
    center.setDelegate(Some(proto));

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

pub(super) fn query_permission_status() -> OsNotificationPermissionStatus {
    if !has_bundle_identifier() {
        return OsNotificationPermissionStatus::Unsupported;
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

pub(super) fn deliver_native_notification(
    notification_id: &str,
    payload: &NotificationPayload,
) -> Result<(), String> {
    if !has_bundle_identifier() {
        return Err("macOS bundle identifier missing".to_owned());
    }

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

    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &notif_id_ns,
        &content,
        None,
    );
    let center = UNUserNotificationCenter::currentNotificationCenter();
    let handler = RcBlock::new(move |err: *mut NSError| {
        if !err.is_null() {
            // SAFETY: non-null NSError pointer provided by UserNotifications.
            let desc = unsafe { (&*err).localizedDescription() };
            tracing::warn!(error = %desc, "UNUserNotificationCenter delivery error");
        }
    });
    center
        .addNotificationRequest_withCompletionHandler(&request, Some(&handler));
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

    if kind_str.is_none()
        && account_id.is_none()
        && folder_role.is_none()
        && category_id.is_none()
        && message_id.is_none()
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
        action_intent: None,
        digest_batch_id: None,
        failed_reply_id: None,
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
