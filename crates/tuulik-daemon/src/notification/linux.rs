//! Linux notification adapter using `notify-send` with `--` positional
//! argument separation and control-character sanitization.

use tuulik_core::{NotificationPayload, Urgency};

use super::{
    NotificationAdapter, NotificationDispatchPlan, escape_xml_text,
    sanitize_notification_text,
};
use crate::platform::DesktopOs;

/// Linux `org.freedesktop.Notifications` / `notify-send` adapter.
#[derive(Clone, Copy, Debug, Default)]
pub struct LinuxNotificationAdapter;

impl NotificationAdapter for LinuxNotificationAdapter {
    fn os(&self) -> DesktopOs {
        DesktopOs::Linux
    }

    fn build_dispatch_plan(
        &self,
        payload: &NotificationPayload,
    ) -> NotificationDispatchPlan {
        let urgency = match payload.urgency {
            Urgency::Instant => "critical",
            Urgency::Digest => "normal",
            Urgency::Silent => "low",
        };
        let title = sanitize_notification_text(&payload.title, 160);
        let raw_body = if let Some(otp) = &payload.otp_code {
            let safe_otp = sanitize_notification_text(otp, 32);
            let safe_body = sanitize_notification_text(&payload.body, 360);
            if safe_body.contains(&safe_otp) {
                safe_body
            } else {
                format!("{safe_body} (一键复制验证码: {safe_otp})")
            }
        } else {
            sanitize_notification_text(&payload.body, 400)
        };
        // Escape XML/Pango markup (`<a href>`, `<b>`, `&`) so notification
        // daemons like GNOME Shell / dunst cannot interpret untrusted email
        // text as clickable links or markup.
        let body = escape_xml_text(&raw_body);

        NotificationDispatchPlan {
            os: DesktopOs::Linux,
            program: "notify-send".to_owned(),
            args: vec![
                "--app-name=Tuulik".to_owned(),
                format!("--urgency={urgency}"),
                "--".to_owned(),
                title,
                body,
            ],
            env_vars: Vec::new(),
            creation_flags: None,
        }
    }
}
