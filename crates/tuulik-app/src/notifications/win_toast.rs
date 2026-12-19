//! Pure cross-platform Windows Toast XML rendering, `SetGroup` truncation, and
//! activation argument parsing (`JSO-444`), isolated from headless
//! `WindowsNotificationAdapter::render_toast_xml`.

#![cfg_attr(
    all(not(target_os = "windows"), not(test)),
    expect(
        dead_code,
        reason = "Cross-platform unit tests exercise Windows Toast XML and group logic on non-Windows hosts"
    )
)]

use sha2::{Digest as _, Sha256};
use tuulik_core::NotificationPayload;
use tuulik_daemon::{escape_xml_text, sanitize_notification_text};

/// Windows Toast `SetGroup` / `SetTag` hard length ceiling (64 characters).
pub(crate) const MAX_WINDOWS_TOAST_GROUP_LEN: usize = 64;

/// Fixed Tag for the 3-second ephemeral OTP copied confirmation toast.
pub(crate) const WINDOWS_EPHEMERAL_TOAST_TAG: &str = "otp-copied";

/// Fixed Group for ephemeral confirmation toasts (isolated from mail threads).
pub(crate) const WINDOWS_EPHEMERAL_TOAST_GROUP: &str = "tuulik-ephemeral";

/// Seconds between Windows FILETIME epoch (`1601-01-01T00:00:00Z`) and Unix
/// epoch (`1970-01-01T00:00:00Z`).
pub(crate) const WINDOWS_TO_UNIX_EPOCH_SECS: i64 = 11_644_473_600;

/// 100-nanosecond ticks per second used by `WinRT` `DateTime::UniversalTime`.
pub(crate) const WINDOWS_TICKS_PER_SECOND: i64 = 10_000_000;

/// Parsed Windows Toast `Activated` callback intent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ToastActivationAction {
    CopyOtp { notification_id: String },
    QuickReply { notification_id: Option<String> },
    Noop,
    Activate,
}

/// Deterministically truncate/hash `group_id` to at most 64 ASCII characters
/// so long account IDs remain valid for `WinRT` `ToastNotification::SetGroup`.
pub(crate) fn truncate_windows_toast_group(group_id: &str) -> String {
    if group_id.len() <= MAX_WINDOWS_TOAST_GROUP_LEN && group_id.is_ascii() {
        return group_id.to_owned();
    }
    let mut hasher = Sha256::new();
    hasher.update(group_id.as_bytes());
    let digest = hasher.finalize();
    let mut hex_suffix = String::with_capacity(16);
    for byte in digest.iter().take(8) {
        use std::fmt::Write as _;
        let _ = write!(hex_suffix, "{byte:02x}");
    }
    let prefix: String = group_id
        .chars()
        .filter(|ch| {
            ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | ':')
        })
        .take(MAX_WINDOWS_TOAST_GROUP_LEN - 1 - hex_suffix.len())
        .collect();
    if prefix.is_empty() {
        format!("tuulik-dg-{hex_suffix}")
    } else {
        format!("{prefix}-{hex_suffix}")
    }
}

/// Render an interactive `WinRT` Toast XML payload for GUI notifications.
///
/// Strictly separate from `WindowsNotificationAdapter::render_toast_xml` so
/// headless fallback toasts never include unbacked `<action>` buttons, and
/// NEVER embeds plaintext OTP inside `<action arguments="...">`.
pub(crate) fn render_interactive_toast_xml(
    notification_id: &str,
    payload: &NotificationPayload,
) -> String {
    let title =
        escape_xml_text(&sanitize_notification_text(&payload.title, 160));
    let body = escape_xml_text(&sanitize_notification_text(&payload.body, 400));
    let safe_nid =
        escape_xml_text(&sanitize_notification_text(notification_id, 128));

    let has_otp = payload
        .otp_code
        .as_deref()
        .is_some_and(|code| !code.trim().is_empty());

    let actions_xml = if has_otp {
        format!(
            "<actions><action content=\"复制验证码\" arguments=\"action=copy_otp&amp;nid={safe_nid}\" activationType=\"foreground\"/></actions>"
        )
    } else if super::quick_reply::supports_inline_quick_reply(payload) {
        format!(
            "<actions><input id=\"replyText\" type=\"text\"/><action content=\"发送\" hint-inputId=\"replyText\" arguments=\"action=quick_reply&amp;nid={safe_nid}\" activationType=\"foreground\"/></actions>"
        )
    } else {
        String::new()
    };

    let audio_xml = if payload.silent_delivery {
        "<audio silent=\"true\"/>"
    } else {
        ""
    };

    format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{title}</text><text>{body}</text></binding></visual>{actions_xml}{audio_xml}</toast>"
    )
}

/// Convert a Unix timestamp (`expire_unix_secs`, `subsec_nanos`) into
/// Windows 1601-epoch `DateTime::UniversalTime` (100-ns intervals).
pub(crate) fn unix_timestamp_to_windows_universal_time(
    expire_unix_secs: i64,
    subsec_nanos: u32,
) -> Option<i64> {
    let unix_ticks = expire_unix_secs
        .checked_add(WINDOWS_TO_UNIX_EPOCH_SECS)?
        .checked_mul(WINDOWS_TICKS_PER_SECOND)?;
    let subsec_ticks = i64::from(subsec_nanos / 100);
    unix_ticks.checked_add(subsec_ticks)
}

/// Render a silent, background-activated, short-duration `WinRT` Toast XML for
/// ephemeral OTP copy acknowledgements.
///
/// Explicitly sets `activationType="background"`, `launch="action=noop"`,
/// `duration="short"`, and `<audio silent="true"/>` so clicking or dismissing
/// never activates or steals focus to the main window.
pub(crate) fn render_ephemeral_toast_xml(title: &str, body: &str) -> String {
    let safe_title = escape_xml_text(&sanitize_notification_text(title, 160));
    let safe_body = escape_xml_text(&sanitize_notification_text(body, 400));
    format!(
        "<toast activationType=\"background\" launch=\"action=noop\" duration=\"short\"><visual><binding template=\"ToastGeneric\"><text>{safe_title}</text><text>{safe_body}</text></binding></visual><audio silent=\"true\"/></toast>"
    )
}

/// Parse `WinRT` `ToastActivatedEventArgs::Arguments()` into a typed action.
pub(crate) fn parse_toast_activation_args(
    arguments: &str,
) -> ToastActivationAction {
    let mut action: Option<&str> = None;
    let mut nid: Option<&str> = None;
    for pair in arguments.split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        match key.trim() {
            "action" => action = Some(value.trim()),
            "nid" => nid = Some(value.trim()),
            _ => {}
        }
    }
    if action == Some("noop") {
        return ToastActivationAction::Noop;
    }
    if action == Some("copy_otp")
        && let Some(notification_id) = nid.filter(|v| !v.is_empty())
    {
        return ToastActivationAction::CopyOtp {
            notification_id: notification_id.to_owned(),
        };
    }
    if action == Some("quick_reply") {
        return ToastActivationAction::QuickReply {
            notification_id: nid.filter(|v| !v.is_empty()).map(str::to_owned),
        };
    }
    ToastActivationAction::Activate
}
