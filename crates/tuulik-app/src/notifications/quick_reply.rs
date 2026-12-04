//! Cross-platform inline quick-reply notification helpers (`JSO-445`),
//! cleanly isolated from `JSO-444` OTP/digest features for mergeability.

use std::sync::Weak;

use tuulik_core::{
    NotificationActionIntent, NotificationPayload, NotificationSink,
    NotificationTarget, NotificationTargetKind, SendQuickReplyRequest,
    SendQuickReplyResponseDto, Urgency,
};
use tuulik_daemon::build_quick_reply_receipt_payload;
#[cfg(any(target_os = "windows", test))]
use tuulik_daemon::{escape_xml_text, sanitize_notification_text};

use super::GuiNotificationSink;

/// macOS `UNNotificationCategory` identifier for reply-capable notifications.
#[cfg(any(target_os = "macos", test))]
pub const TUULIK_CAT_REPLY: &str = "TUULIK_CAT_REPLY";

/// macOS `UNTextInputNotificationAction` identifier for inline quick reply.
#[cfg(any(target_os = "macos", test))]
pub const TUULIK_ACT_QUICK_REPLY: &str = "TUULIK_ACT_QUICK_REPLY";

/// Linux D-Bus `org.freedesktop.Notifications` action key for quick reply.
#[cfg(any(target_os = "linux", test))]
pub const LINUX_ACT_QUICK_REPLY: &str = "quick_reply";

/// Whether a notification payload should attach inline quick-reply controls.
pub const fn supports_inline_quick_reply(
    payload: &NotificationPayload,
) -> bool {
    payload.reply_capable && payload.otp_code.is_none()
}

/// Render Windows interactive Toast XML (`<input id="replyText"/>` + `<action>`
/// when `supports_inline_quick_reply(payload)` is true).
///
/// Intentionally separate from `tuulik_daemon::WindowsNotificationAdapter::render_toast_xml`
/// so headless daemon notification tests remain untouched.
#[cfg(any(target_os = "windows", test))]
pub fn render_interactive_toast_xml(
    notification_id: &str,
    payload: &NotificationPayload,
) -> String {
    let title =
        escape_xml_text(&sanitize_notification_text(&payload.title, 160));
    let body = escape_xml_text(&sanitize_notification_text(&payload.body, 400));
    let otp_line =
        payload
            .otp_code
            .as_deref()
            .map_or_else(String::new, |code| {
                let safe =
                    escape_xml_text(&sanitize_notification_text(code, 32));
                format!("<text>一键复制验证码: {safe}</text>")
            });
    let actions = if supports_inline_quick_reply(payload) {
        let safe_nid = escape_xml_text(notification_id);
        format!(
            "<actions><input id=\"replyText\" type=\"text\"/><action content=\"发送\" hint-inputId=\"replyText\" arguments=\"action=quick_reply&amp;nid={safe_nid}\" activationType=\"foreground\"/></actions>"
        )
    } else {
        String::new()
    };

    format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{title}</text><text>{body}</text>{otp_line}</binding></visual>{actions}</toast>"
    )
}

/// Parse `"action=quick_reply&nid=..."` arguments from Windows Toast
/// activation callbacks.
#[cfg(any(target_os = "windows", test))]
pub fn parse_windows_toast_activation(
    args: &str,
) -> (Option<&str>, Option<&str>) {
    let mut action = None;
    let mut nid = None;
    for pair in args.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            match k.trim() {
                "action" => action = Some(v.trim()),
                "nid" => nid = Some(v.trim()),
                _ => {}
            }
        }
    }
    (action, nid)
}

/// Execute an inline notification quick reply on a background thread so OS
/// notification delegates (`completionHandler` / `WinRT` `Activated`) return
/// immediately without stealing focus, and emit a failure/uncertain receipt
/// notification if delivery does not settle cleanly to `"sent"`.
pub fn dispatch_inline_quick_reply_bg(
    sink_weak: Weak<GuiNotificationSink>,
    notification_id: String,
    fallback_target: Option<NotificationTarget>,
    reply_text: String,
) {
    let spawned = std::thread::Builder::new()
        .name("tuulik-inline-quick-reply".to_owned())
        .spawn(move || {
            execute_inline_quick_reply_sync(
                &sink_weak,
                &notification_id,
                fallback_target,
                reply_text,
            );
        });
    if let Err(err) = spawned {
        tracing::warn!(
            error = %err,
            "failed spawning background inline quick-reply thread"
        );
    }
}

pub(super) fn execute_inline_quick_reply_sync(
    sink_weak: &Weak<GuiNotificationSink>,
    notification_id: &str,
    fallback_target: Option<NotificationTarget>,
    reply_text: String,
) {
    let Some(sink) = sink_weak.upgrade() else {
        return;
    };
    if reply_text.trim().is_empty() {
        return;
    }
    let target =
        sink.resolve_route_or_fallback(notification_id, fallback_target);
    let Some(parent_message_id) = target.message_id.clone() else {
        return;
    };
    let Some(bridge) = sink.bridge() else {
        tracing::warn!(
            notification_id = %notification_id,
            "DaemonBridge unavailable for inline quick reply"
        );
        let fallback_receipt = build_transport_failure_receipt(&target, None);
        let _ = sink.send(&fallback_receipt);
        return;
    };

    let req = SendQuickReplyRequest {
        parent_message_id,
        body_text: reply_text,
        idempotency_key: Some(format!(
            "notif-{notification_id}-{}",
            uuid::Uuid::new_v4()
        )),
    };

    match bridge.send_quick_reply(&req) {
        Ok(resp) => {
            if let Some(receipt) =
                build_quick_reply_receipt_payload(&target, &resp)
            {
                let _ = sink.send(&receipt);
            }
        }
        Err(err) => {
            tracing::warn!(
                notification_id = %notification_id,
                error = %err,
                "inline quick-reply RPC failed"
            );
            let receipt = build_transport_failure_receipt(&target, None);
            let _ = sink.send(&receipt);
        }
    }
}

fn build_transport_failure_receipt(
    original_target: &NotificationTarget,
    failed_reply_id: Option<String>,
) -> NotificationPayload {
    let resp = SendQuickReplyResponseDto {
        reply_id: failed_reply_id.unwrap_or_default(),
        status: "failed".to_owned(),
        recipient_email: String::new(),
        sent_message_id: None,
        rfc_message_id: None,
        error_message: Some("回复发送失败，点击打开草稿重试".to_owned()),
    };
    let mut payload = build_quick_reply_receipt_payload(original_target, &resp)
        .unwrap_or_else(|| NotificationPayload {
            title: "回复发送失败".to_owned(),
            body: "回复发送失败，点击打开草稿重试".to_owned(),
            urgency: Urgency::Instant,
            otp_code: None,
            target: Some(NotificationTarget {
                kind: NotificationTargetKind::Message,
                account_id: original_target.account_id.clone(),
                folder_role: original_target.folder_role.clone(),
                category_id: original_target.category_id.clone(),
                message_id: original_target.message_id.clone(),
                action_intent: Some(NotificationActionIntent::RetryFailedReply),
                digest_batch_id: None,
                failed_reply_id: None,
            }),
            thread_group_id: original_target.message_id.clone(),
            silent_delivery: false,
            reply_capable: false,
            digest_batch_id: None,
        });
    if let Some(target) = &mut payload.target
        && target.failed_reply_id.as_deref().is_some_and(str::is_empty)
    {
        target.failed_reply_id = None;
    }
    payload
}
