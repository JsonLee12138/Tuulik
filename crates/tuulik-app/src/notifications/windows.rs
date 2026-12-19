//! Windows `WinRT` `ToastNotification` clickable notification backend.
//!
//! Uses `windows` crate `ToastNotificationManager` + `ToastNotification::Activated`
//! typed event callback and strict XML entity escaping. Degrades cleanly without
//! panicking when COM/AUMID/Toast services are unavailable.

#![expect(
    unsafe_code,
    reason = "Win32 COM initialization and AUMID process association require unsafe FFI"
)]

use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex, Weak};
use std::time::{SystemTime, UNIX_EPOCH};

use tuulik_core::NotificationPayload;
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::{
    DateTime, IPropertyValue, IReference, PropertyValue, TypedEventHandler,
};
use windows::UI::Notifications::{
    ToastActivatedEventArgs, ToastNotification, ToastNotificationManager,
};
use windows::Win32::Foundation::{
    GlobalFree, HANDLE, HGLOBAL, RPC_E_CHANGED_MODE,
};
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::core::{HSTRING, IInspectable, Interface as _, w};
use zeroize::Zeroizing;

use super::ephemeral::{EphemeralDismissTracker, EphemeralNoticeSpec};
use super::win_toast::{
    ToastActivationAction, WINDOWS_EPHEMERAL_TOAST_GROUP,
    WINDOWS_EPHEMERAL_TOAST_TAG, parse_toast_activation_args,
    render_ephemeral_toast_xml, render_interactive_toast_xml,
    truncate_windows_toast_group, unix_timestamp_to_windows_universal_time,
};
use super::{GuiNotificationSink, MAX_BOUNDED_ROUTE_ENTRIES, TUULIK_APP_ID};

const MAX_EPHEMERAL_TOASTS: usize = 8;

#[derive(Default)]
pub(super) struct WindowsNotificationHost {
    pub(super) ready: bool,
    active_toasts: VecDeque<ToastNotification>,
    pub(super) ephemeral_toasts: VecDeque<ToastNotification>,
}

impl fmt::Debug for WindowsNotificationHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WindowsNotificationHost")
            .field("ready", &self.ready)
            .field("active_toasts", &self.active_toasts.len())
            .field("ephemeral_toasts", &self.ephemeral_toasts.len())
            .finish()
    }
}

impl WindowsNotificationHost {
    pub(super) fn retain_toast(&mut self, toast: ToastNotification) {
        while self.active_toasts.len() >= MAX_BOUNDED_ROUTE_ENTRIES {
            let _ = self.active_toasts.pop_front();
        }
        self.active_toasts.push_back(toast);
    }

    pub(super) fn retain_ephemeral_toast(&mut self, toast: ToastNotification) {
        while self.ephemeral_toasts.len() >= MAX_EPHEMERAL_TOASTS {
            let _ = self.ephemeral_toasts.pop_front();
        }
        self.ephemeral_toasts.push_back(toast);
    }
}

struct ComApartmentGuard {
    should_uninit: bool,
}

impl Drop for ComApartmentGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            // SAFETY: balanced cleanup matching a successful `CoInitializeEx`
            // on the same thread (`RPC_E_CHANGED_MODE` leaves `should_uninit`
            // false).
            unsafe {
                CoUninitialize();
            }
        }
    }
}

pub(super) fn ensure_aumid_registered() {
    let aumid = HSTRING::from(TUULIK_APP_ID);
    // SAFETY: `aumid` is a valid NUL-terminated UTF-16 `HSTRING`.
    if let Err(err) = unsafe { SetCurrentProcessExplicitAppUserModelID(&aumid) }
    {
        tracing::debug!(
            error = %err,
            "failed setting process explicit AUMID; continuing gracefully"
        );
    }
}

pub(super) fn deliver_native_notification(
    weak_sink: Weak<GuiNotificationSink>,
    notification_id: &str,
    payload: &NotificationPayload,
) -> Result<ToastNotification, String> {
    // SAFETY: initializes COM on the calling thread as MTA; `RPC_E_CHANGED_MODE`
    // indicates COM is already initialized on the thread under another apartment
    // model and must not be paired with `CoUninitialize`.
    let com_hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if com_hr.is_err() && com_hr != RPC_E_CHANGED_MODE {
        return Err(format!("CoInitializeEx failed: {com_hr:?}"));
    }
    let _com_guard = ComApartmentGuard {
        should_uninit: com_hr.is_ok(),
    };

    let xml = render_interactive_toast_xml(notification_id, payload);
    let doc = XmlDocument::new().map_err(|err| err.to_string())?;
    doc.LoadXml(&HSTRING::from(xml))
        .map_err(|err| err.to_string())?;

    let toast = ToastNotification::CreateToastNotification(&doc)
        .map_err(|err| err.to_string())?;

    if let Some(group_id) = &payload.thread_group_id {
        let safe_group = truncate_windows_toast_group(group_id);
        let _ = toast.SetGroup(&HSTRING::from(safe_group));
    }
    let safe_tag = truncate_windows_toast_group(notification_id);
    let _ = toast.SetTag(&HSTRING::from(safe_tag));
    if payload.silent_delivery {
        let _ = toast.SetSuppressPopup(true);
    }

    let notif_id_owned = notification_id.to_owned();
    let handler = TypedEventHandler::<ToastNotification, IInspectable>::new(
        move |_sender, args| {
            if let Some(sink_arc) = weak_sink.upgrade() {
                let toast_args = args.as_ref().and_then(|insp| {
                    insp.cast::<ToastActivatedEventArgs>().ok()
                });
                let raw_args = toast_args
                    .as_ref()
                    .and_then(|evt| evt.Arguments().ok())
                    .map(|h| h.to_string())
                    .unwrap_or_default();
                match parse_toast_activation_args(&raw_args) {
                    ToastActivationAction::CopyOtp { notification_id } => {
                        sink_arc.handle_copy_otp(&notification_id, None);
                    }
                    ToastActivationAction::QuickReply { notification_id } => {
                        let target_nid = notification_id
                            .as_deref()
                            .unwrap_or(&notif_id_owned);
                        if let Some(evt) = toast_args.as_ref()
                            && let Ok(user_input) = evt.UserInput()
                            && let Ok(val) =
                                user_input.Lookup(&HSTRING::from("replyText"))
                            && let Ok(prop) = val.cast::<IPropertyValue>()
                            && let Ok(text_hs) = prop.GetString()
                        {
                            sink_arc.spawn_inline_quick_reply(
                                target_nid,
                                None,
                                text_hs.to_string_lossy(),
                            );
                        }
                    }
                    ToastActivationAction::Noop => {}
                    ToastActivationAction::Activate => {
                        let _ = sink_arc
                            .handle_notification_activated(&notif_id_owned);
                    }
                }
            }
            Ok(())
        },
    );
    toast.Activated(&handler).map_err(|err| err.to_string())?;

    let notifier = ToastNotificationManager::CreateToastNotifierWithId(
        &HSTRING::from(TUULIK_APP_ID),
    )
    .map_err(|err| err.to_string())?;
    notifier.Show(&toast).map_err(|err| err.to_string())?;
    Ok(toast)
}

pub(super) fn deliver_ephemeral_notice(
    weak_sink: Weak<GuiNotificationSink>,
    spec: &EphemeralNoticeSpec,
    tracker: &Arc<Mutex<EphemeralDismissTracker>>,
) -> Result<ToastNotification, String> {
    // SAFETY: initializes COM on the calling thread as MTA; `RPC_E_CHANGED_MODE`
    // indicates COM is already initialized under another apartment model and
    // must not be paired with `CoUninitialize`.
    let com_hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if com_hr.is_err() && com_hr != RPC_E_CHANGED_MODE {
        return Err(format!("CoInitializeEx failed: {com_hr:?}"));
    }
    let _com_guard = ComApartmentGuard {
        should_uninit: com_hr.is_ok(),
    };

    let generation = tracker
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .begin_generation(spec.slot_key);

    let xml = render_ephemeral_toast_xml(spec.title, spec.body);
    let doc = XmlDocument::new().map_err(|err| err.to_string())?;
    doc.LoadXml(&HSTRING::from(xml))
        .map_err(|err| err.to_string())?;

    let toast = ToastNotification::CreateToastNotification(&doc)
        .map_err(|err| err.to_string())?;
    let _ = toast.SetTag(&HSTRING::from(WINDOWS_EPHEMERAL_TOAST_TAG));
    let _ = toast.SetGroup(&HSTRING::from(WINDOWS_EPHEMERAL_TOAST_GROUP));

    if let Ok(elapsed) =
        (SystemTime::now() + spec.dismiss_after).duration_since(UNIX_EPOCH)
        && let Ok(expire_secs) = i64::try_from(elapsed.as_secs())
        && let Some(universal_time) = unix_timestamp_to_windows_universal_time(
            expire_secs,
            elapsed.subsec_nanos(),
        )
        && let Ok(prop) = PropertyValue::CreateDateTime(DateTime {
            UniversalTime: universal_time,
        })
        && let Ok(exp_ref) = prop.cast::<IReference<DateTime>>()
    {
        let _ = toast.SetExpirationTime(&exp_ref);
    }

    // Explicitly do NOT call `SetSuppressPopup(true)` so the ephemeral banner
    // renders silently without activating or stealing focus.
    let handler = TypedEventHandler::<ToastNotification, IInspectable>::new(
        move |_sender, args| {
            let _ = (&weak_sink, &args);
            Ok(())
        },
    );
    let _ = toast.Activated(&handler);

    let notifier = ToastNotificationManager::CreateToastNotifierWithId(
        &HSTRING::from(TUULIK_APP_ID),
    )
    .map_err(|err| err.to_string())?;
    notifier.Show(&toast).map_err(|err| err.to_string())?;

    let tracker_for_timer = Arc::clone(tracker);
    let slot_key = spec.slot_key;
    let dismiss_after = spec.dismiss_after;
    let join_handle = tauri::async_runtime::spawn(async move {
        tokio::time::sleep(dismiss_after).await;
        let should_remove = tracker_for_timer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .complete_generation(slot_key, generation);
        if should_remove {
            let _ = tauri::async_runtime::spawn_blocking(
                remove_ephemeral_toast_from_history,
            )
            .await;
        }
    });
    let abort_handle = join_handle.inner().abort_handle();
    let _ = tracker
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .register_dismiss_task(slot_key, generation, abort_handle);

    Ok(toast)
}

fn remove_ephemeral_toast_from_history() {
    // SAFETY: initializes COM on the `spawn_blocking` worker thread as MTA;
    // `ComApartmentGuard` balances `CoUninitialize` when `com_hr.is_ok()`.
    let com_hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if com_hr.is_err() && com_hr != RPC_E_CHANGED_MODE {
        return;
    }
    let _com_guard = ComApartmentGuard {
        should_uninit: com_hr.is_ok(),
    };

    if let Ok(history) = ToastNotificationManager::History() {
        let _ = history.RemoveGroupedTagWithId(
            &HSTRING::from(WINDOWS_EPHEMERAL_TOAST_TAG),
            &HSTRING::from(WINDOWS_EPHEMERAL_TOAST_GROUP),
            &HSTRING::from(TUULIK_APP_ID),
        );
    }
}

struct ClipboardLockGuard;

impl Drop for ClipboardLockGuard {
    fn drop(&mut self) {
        // SAFETY: paired with a successful `OpenClipboard` call on this thread.
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

pub(super) fn write_concealed_clipboard(text: &str) -> Result<(), String> {
    // SAFETY: Win32 clipboard APIs require unsafe FFI; `ClipboardLockGuard`
    // ensures `CloseClipboard` always runs.
    unsafe { OpenClipboard(None) }.map_err(|err| err.to_string())?;
    let _guard = ClipboardLockGuard;
    // SAFETY: clipboard is locked on the current thread.
    unsafe { EmptyClipboard() }.map_err(|err| err.to_string())?;

    let utf16: Zeroizing<Vec<u16>> =
        Zeroizing::new(text.encode_utf16().chain(std::iter::once(0)).collect());
    let byte_len = utf16
        .len()
        .checked_mul(std::mem::size_of::<u16>())
        .ok_or_else(|| "clipboard text length overflow".to_owned())?;
    // SAFETY: copying UTF-16 bytes into newly allocated `GMEM_MOVEABLE` memory
    // before transferring ownership to `SetClipboardData`.
    unsafe {
        let bytes =
            std::slice::from_raw_parts(utf16.as_ptr().cast::<u8>(), byte_len);
        set_clipboard_bytes(u32::from(CF_UNICODETEXT.0), bytes)?;
    }

    let dword_zero = 0_u32.to_le_bytes();
    for format_name in [
        w!("CanIncludeInClipboardHistory"),
        w!("ExcludeClipboardContentFromMonitorProcessing"),
    ] {
        // SAFETY: static NUL-terminated UTF-16 clipboard format names.
        let fmt_id = unsafe { RegisterClipboardFormatW(format_name) };
        if fmt_id != 0 {
            let _ = set_clipboard_bytes(fmt_id, &dword_zero);
        }
    }

    Ok(())
}

fn set_clipboard_bytes(format_id: u32, bytes: &[u8]) -> Result<(), String> {
    // SAFETY: allocates `GMEM_MOVEABLE` global memory, copies `bytes` into the
    // locked slice, unlocks it, and hands ownership to `SetClipboardData` (or
    // frees it if `SetClipboardData` fails).
    unsafe {
        let hmem: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, bytes.len())
            .map_err(|err| err.to_string())?;
        let ptr = GlobalLock(hmem);
        if ptr.is_null() {
            let _ = GlobalFree(Some(hmem));
            return Err("GlobalLock returned null".to_owned());
        }
        std::ptr::copy_nonoverlapping(
            bytes.as_ptr(),
            ptr.cast::<u8>(),
            bytes.len(),
        );
        let _ = GlobalUnlock(hmem);
        if let Err(err) = SetClipboardData(format_id, Some(HANDLE(hmem.0))) {
            let _ = GlobalFree(Some(hmem));
            return Err(err.to_string());
        }
    }
    Ok(())
}

pub(super) fn open_notification_settings() -> Result<bool, String> {
    use std::os::windows::process::CommandExt;

    std::process::Command::new("cmd")
        .creation_flags(0x0800_0000)
        .args(["/C", "start", "", "ms-settings:notifications"])
        .status()
        .map(|s| s.success())
        .map_err(|err| {
            format!("failed launching Windows notification settings: {err}")
        })
}
