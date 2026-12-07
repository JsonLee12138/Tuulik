//! Windows Toast notification adapter with strict XML entity escaping,
//! `CREATE_NO_WINDOW` (`0x0800_0000`), and environment-variable-only PowerShell
//! invocation (zero untrusted string interpolation in script source).

use tuulik_core::NotificationPayload;

use super::{
    NotificationAdapter, NotificationDispatchPlan, escape_xml_text,
    sanitize_notification_text,
};
use crate::platform::{AppChannel, DesktopOs, WINDOWS_CREATE_NO_WINDOW};

/// Static PowerShell Toast bridge script reading pre-escaped XML strictly from
/// `$env:TUULIK_TOAST_XML` and channel AUMID from `$env:TUULIK_TOAST_AUMID`
/// (never interpolates untrusted email content).
pub const WINDOWS_TOAST_PS_SCRIPT: &str = concat!(
    "$xmlText = $env:TUULIK_TOAST_XML; ",
    "if ([string]::IsNullOrEmpty($xmlText)) { exit 0 }; ",
    "$aumid = $env:TUULIK_TOAST_AUMID; ",
    "if ([string]::IsNullOrEmpty($aumid)) { $aumid = 'io.github.jsonlee12138.tuulik.dev' }; ",
    "[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] > $null; ",
    "[Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] > $null; ",
    "$doc = New-Object Windows.Data.Xml.Dom.XmlDocument; ",
    "$doc.LoadXml($xmlText); ",
    "$toast = [Windows.UI.Notifications.ToastNotification]::new($doc); ",
    "[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($aumid).Show($toast)"
);

/// Windows Toast notification adapter enforcing XML escaping and
/// `CREATE_NO_WINDOW`.
#[derive(Clone, Copy, Debug, Default)]
pub struct WindowsNotificationAdapter;

impl WindowsNotificationAdapter {
    /// Render a strictly XML-escaped Windows Toast payload for `payload`.
    pub fn render_toast_xml(payload: &NotificationPayload) -> String {
        let title =
            escape_xml_text(&sanitize_notification_text(&payload.title, 160));
        let body =
            escape_xml_text(&sanitize_notification_text(&payload.body, 400));
        let otp_line =
            payload
                .otp_code
                .as_deref()
                .map_or_else(String::new, |code| {
                    let safe =
                        escape_xml_text(&sanitize_notification_text(code, 32));
                    format!("<text>一键复制验证码: {safe}</text>")
                });
        format!(
            "<toast><visual><binding template=\"ToastGeneric\"><text>{title}</text><text>{body}</text>{otp_line}</binding></visual></toast>"
        )
    }
}

impl NotificationAdapter for WindowsNotificationAdapter {
    fn os(&self) -> DesktopOs {
        DesktopOs::Windows
    }

    fn build_dispatch_plan(
        &self,
        payload: &NotificationPayload,
    ) -> NotificationDispatchPlan {
        let title = sanitize_notification_text(&payload.title, 160);
        let body = sanitize_notification_text(&payload.body, 400);
        let toast_xml = Self::render_toast_xml(payload);

        let env_vars = vec![
            ("TUULIK_NOTIFY_TITLE".to_owned(), title),
            ("TUULIK_NOTIFY_BODY".to_owned(), body),
            ("TUULIK_TOAST_XML".to_owned(), toast_xml),
            (
                "TUULIK_TOAST_AUMID".to_owned(),
                AppChannel::compiled().bundle_id().to_owned(),
            ),
        ];

        NotificationDispatchPlan {
            os: DesktopOs::Windows,
            program: "powershell.exe".to_owned(),
            args: vec![
                "-NoProfile".to_owned(),
                "-NonInteractive".to_owned(),
                "-WindowStyle".to_owned(),
                "Hidden".to_owned(),
                "-Command".to_owned(),
                WINDOWS_TOAST_PS_SCRIPT.to_owned(),
            ],
            env_vars,
            creation_flags: Some(WINDOWS_CREATE_NO_WINDOW),
        }
    }
}
