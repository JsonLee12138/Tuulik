//! Linux D-Bus `org.freedesktop.Notifications` clickable notification backend.
//!
//! Uses `zbus` to emit notifications with the `"default"` action and listens
//! for `ActionInvoked(u32, String)` signals on the session D-Bus. Degrades
//! cleanly without panicking when no D-Bus session is available.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tuulik_core::{NotificationActionIntent, NotificationPayload, Urgency};
use tuulik_daemon::{escape_xml_text, sanitize_notification_text};
use zbus::zvariant::Value;
use zbus::{Connection, MatchRule, MessageStream};

use super::quick_reply::{LINUX_ACT_QUICK_REPLY, supports_inline_quick_reply};
use super::{GuiNotificationSink, MAX_BOUNDED_ROUTE_ENTRIES};

const DBUS_DEST: &str = "org.freedesktop.Notifications";
const DBUS_PATH: &str = "/org/freedesktop/Notifications";
const DBUS_IFACE: &str = "org.freedesktop.Notifications";
const DBUS_CALL_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Default)]
struct BoundedDbusIdMap {
    order: VecDeque<u32>,
    entries: HashMap<u32, String>,
}

impl BoundedDbusIdMap {
    fn insert(&mut self, dbus_id: u32, notification_id: String) {
        if self.entries.contains_key(&dbus_id) {
            self.entries.insert(dbus_id, notification_id);
            return;
        }
        while self.entries.len() >= MAX_BOUNDED_ROUTE_ENTRIES {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            } else {
                break;
            }
        }
        self.order.push_back(dbus_id);
        self.entries.insert(dbus_id, notification_id);
    }

    fn get(&self, dbus_id: u32) -> Option<String> {
        self.entries.get(&dbus_id).cloned()
    }
}

#[derive(Clone, Debug)]
pub(super) struct LinuxNotificationHost {
    connection: Connection,
    dbus_id_map: Arc<Mutex<BoundedDbusIdMap>>,
}

pub(super) fn start_dbus_host(
    sink: &Arc<GuiNotificationSink>,
) -> Option<LinuxNotificationHost> {
    let conn = tauri::async_runtime::block_on(async {
        tokio::time::timeout(DBUS_CALL_TIMEOUT, Connection::session())
            .await
            .map_err(|_| "D-Bus session connection timed out".to_owned())?
            .map_err(|err| err.to_string())
    })
    .map_err(|err| {
        tracing::warn!(
            error = %err,
            "D-Bus session unavailable; Linux clickable notifications disabled"
        );
        err
    })
    .ok()?;

    let dbus_id_map = Arc::new(Mutex::new(BoundedDbusIdMap::default()));
    let listener_conn = conn.clone();
    let listener_map = dbus_id_map.clone();
    let listener_sink = Arc::downgrade(sink);

    tauri::async_runtime::spawn(async move {
        let Ok(rule_builder) = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface(DBUS_IFACE)
            .and_then(|b| b.path(DBUS_PATH))
        else {
            return;
        };
        let rule = rule_builder.build();
        let Ok(mut stream) =
            MessageStream::for_match_rule(rule, &listener_conn, None).await
        else {
            return;
        };

        use futures_util::StreamExt as _;
        while let Some(msg_res) = stream.next().await {
            let Ok(msg) = msg_res else {
                continue;
            };
            let header = msg.header();
            let member = header.member().map(zbus::names::MemberName::as_str);
            if member == Some("ActionInvoked")
                && let Ok((dbus_id, action_key)) =
                    msg.body().deserialize::<(u32, String)>()
            {
                let notification_id =
                    listener_map.lock().ok().and_then(|map| map.get(dbus_id));
                if let (Some(notif_id), Some(sink_arc)) =
                    (notification_id, listener_sink.upgrade())
                {
                    if action_key == LINUX_ACT_QUICK_REPLY {
                        let _ = sink_arc
                            .handle_notification_activated_with_intent(
                                &notif_id,
                                Some(NotificationActionIntent::OpenQuickReply),
                            );
                    } else {
                        let _ =
                            sink_arc.handle_notification_activated(&notif_id);
                    }
                }
            }
        }
    });

    Some(LinuxNotificationHost {
        connection: conn,
        dbus_id_map,
    })
}

pub(super) fn deliver_native_notification(
    host: Option<&LinuxNotificationHost>,
    notification_id: &str,
    payload: &NotificationPayload,
) -> Result<(), String> {
    let Some(host) = host else {
        return Err("D-Bus notification host not initialized".to_owned());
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
    let body = escape_xml_text(&raw_body);

    let urgency_byte: u8 = match payload.urgency {
        Urgency::Instant => 2,
        Urgency::Digest => 1,
        Urgency::Silent => 0,
    };
    let mut hints: HashMap<&str, Value<'_>> = HashMap::new();
    hints.insert("urgency", Value::U8(urgency_byte));
    hints.insert("desktop-entry", Value::from("tuulik"));

    let actions: Vec<&str> = if supports_inline_quick_reply(payload) {
        vec!["default", "查看", LINUX_ACT_QUICK_REPLY, "快速回复"]
    } else {
        vec!["default", "查看"]
    };
    let conn = host.connection.clone();
    let dbus_id_map = host.dbus_id_map.clone();
    let notif_id_owned = notification_id.to_owned();

    let reply = tauri::async_runtime::block_on(async move {
        let msg = tokio::time::timeout(
            DBUS_CALL_TIMEOUT,
            conn.call_method(
                Some(DBUS_DEST),
                DBUS_PATH,
                Some(DBUS_IFACE),
                "Notify",
                &(
                    "Tuulik", 0_u32, "tuulik", title, body, actions, hints,
                    5000_i32,
                ),
            ),
        )
        .await
        .map_err(|_| "D-Bus Notify call timed out".to_owned())?
        .map_err(|err| err.to_string())?;
        msg.body()
            .deserialize::<u32>()
            .map_err(|err| err.to_string())
    })?;

    if let Ok(mut map) = dbus_id_map.lock() {
        map.insert(reply, notif_id_owned);
    }

    Ok(())
}
