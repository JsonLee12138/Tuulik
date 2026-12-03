//! macOS notification adapter using `osascript` with strictly argv-isolated
//! `AppleScript` (`on run argv ... end run`) — zero string interpolation of
//! untrusted email titles, senders, or bodies.

use tuulik_core::NotificationPayload;

use super::{
    NotificationAdapter, NotificationDispatchPlan, sanitize_notification_text,
};
use crate::platform::DesktopOs;

/// Static `AppleScript` receiving `(title, body, subtitle)` strictly via `argv`.
///
/// Never embeds user-controlled email content inside script source code.
pub const MACOS_OSASCRIPT_ARGV_BODY: &str = r#"on run argv
    set notifTitle to item 1 of argv
    set notifBody to item 2 of argv
    set notifSubtitle to item 3 of argv
    if notifSubtitle is not "" then
        display notification notifBody with title notifTitle subtitle notifSubtitle
    else
        display notification notifBody with title notifTitle
    end if
end run"#;

/// macOS `UserNotifications` / argv-safe `osascript` adapter.
#[derive(Clone, Copy, Debug, Default)]
pub struct MacOsNotificationAdapter;

impl NotificationAdapter for MacOsNotificationAdapter {
    fn os(&self) -> DesktopOs {
        DesktopOs::MacOs
    }

    fn build_dispatch_plan(
        &self,
        payload: &NotificationPayload,
    ) -> NotificationDispatchPlan {
        let title = sanitize_notification_text(&payload.title, 160);
        let body = sanitize_notification_text(&payload.body, 400);
        let subtitle =
            payload.otp_code.as_deref().map_or_else(String::new, |c| {
                let safe_code = sanitize_notification_text(c, 32);
                format!("一键复制验证码: {safe_code}")
            });

        let mut env_vars = vec![
            ("TUULIK_NOTIFY_TITLE".to_owned(), title.clone()),
            ("TUULIK_NOTIFY_BODY".to_owned(), body.clone()),
        ];
        if let Some(otp) = &payload.otp_code {
            env_vars.push((
                "TUULIK_NOTIFY_OTP".to_owned(),
                sanitize_notification_text(otp, 32),
            ));
        }

        NotificationDispatchPlan {
            os: DesktopOs::MacOs,
            program: "osascript".to_owned(),
            args: vec![
                "-e".to_owned(),
                MACOS_OSASCRIPT_ARGV_BODY.to_owned(),
                "--".to_owned(),
                title,
                body,
                subtitle,
            ],
            env_vars,
            creation_flags: None,
        }
    }
}
