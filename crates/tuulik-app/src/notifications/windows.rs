//! Windows WinRT `ToastNotification` clickable notification backend.
//!
//! Uses `windows` crate `ToastNotificationManager` + `ToastNotification::Activated`
//! typed event callback and strict XML entity escaping. Degrades cleanly without
//! panicking when COM/AUMID/Toast services are unavailable.

#![allow(
    unsafe_code,
    reason = "Win32 COM initialization and AUMID process association require unsafe FFI"
)]

use std::sync::Weak;

use tuulik_core::NotificationPayload;
use tuulik_daemon::WindowsNotificationAdapter;
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::core::{HSTRING, IInspectable};

use super::{GuiNotificationSink, TUULIK_APP_ID};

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
) -> Result<(), String> {
    // SAFETY: initializes COM on the calling thread; `RPC_E_CHANGED_MODE` means
    // COM is already initialized with another apartment model and is valid.
    let com_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if com_hr.is_err() && com_hr != RPC_E_CHANGED_MODE {
        return Err(format!("CoInitializeEx failed: {com_hr:?}"));
    }

    let xml = WindowsNotificationAdapter::render_toast_xml(payload);
    let doc = XmlDocument::new().map_err(|err| err.to_string())?;
    doc.LoadXml(&HSTRING::from(xml))
        .map_err(|err| err.to_string())?;

    let toast = ToastNotification::CreateToastNotification(&doc)
        .map_err(|err| err.to_string())?;

    let notif_id_owned = notification_id.to_owned();
    let handler = TypedEventHandler::<ToastNotification, IInspectable>::new(
        move |_sender, _args| {
            if let Some(sink_arc) = weak_sink.upgrade() {
                let _ = sink_arc.handle_notification_activated(&notif_id_owned);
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
    Ok(())
}
