//! Linux D-Bus `org.freedesktop.Notifications` clickable notification backend.
//!
//! Uses `zbus` to emit notifications with the `"default"` action and listens
//! for `ActionInvoked(u32, String)` signals on the session D-Bus. Degrades
//! cleanly without panicking when no D-Bus session is available.

use std::collections::{HashMap, VecDeque};
use std::io::Write as _;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::StreamExt as _;
use tuulik_core::{NotificationActionIntent, NotificationPayload, Urgency};
use tuulik_daemon::{escape_xml_text, sanitize_notification_text};
use zbus::zvariant::Value;
use zbus::{Connection, MatchRule, MessageStream};

use super::ephemeral::{EphemeralDismissTracker, EphemeralNoticeSpec};
use super::linux_plan::{
    LINUX_ACT_QUICK_REPLY, LINUX_EPHEMERAL_EXPIRE_TIMEOUT_MS,
    build_linux_ephemeral_actions, build_linux_notify_actions_with_reply,
    linux_clipboard_command_candidates, linux_ephemeral_bool_hints,
    next_ephemeral_replaces_id,
};
use super::quick_reply::supports_inline_quick_reply;
use super::{GuiNotificationSink, MAX_BOUNDED_ROUTE_ENTRIES};

const DBUS_DEST: &str = "org.freedesktop.Notifications";
const DBUS_PATH: &str = "/org/freedesktop/Notifications";
const DBUS_IFACE: &str = "org.freedesktop.Notifications";
const DBUS_CALL_TIMEOUT: Duration = Duration::from_secs(3);
const CLIPBOARD_CMD_TIMEOUT: Duration = Duration::from_secs(2);
const CLIPBOARD_POLL_INTERVAL: Duration = Duration::from_millis(20);

#[derive(Debug, Default)]
struct BoundedDbusIdMap {
    order: VecDeque<u32>,
    entries: HashMap<u32, String>,
}

impl BoundedDbusIdMap {
    fn insert(&mut self, dbus_id: u32, notification_id: String) {
        if let Some(slot) = self.entries.get_mut(&dbus_id) {
            *slot = notification_id;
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
    ephemeral_dbus_id: Arc<tokio::sync::Mutex<Option<u32>>>,
    supports_actions: bool,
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

    let supports_actions = probe_actions_capability(&conn);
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
                    tauri::async_runtime::spawn_blocking(move || {
                        if action_key == "copy_otp" {
                            let _ = sink_arc.handle_copy_otp(&notif_id, None);
                        } else if action_key == LINUX_ACT_QUICK_REPLY {
                            let _ = sink_arc
                                .handle_notification_activated_with_intent(
                                &notif_id,
                                Some(NotificationActionIntent::OpenQuickReply),
                            );
                        } else {
                            let _ = sink_arc
                                .handle_notification_activated(&notif_id);
                        }
                    });
                }
            }
        }
    });

    Some(LinuxNotificationHost {
        connection: conn,
        dbus_id_map,
        ephemeral_dbus_id: Arc::new(tokio::sync::Mutex::new(None)),
        supports_actions,
    })
}

fn probe_actions_capability(conn: &Connection) -> bool {
    let conn_clone = conn.clone();
    let caps = tauri::async_runtime::block_on(async move {
        let msg = tokio::time::timeout(
            DBUS_CALL_TIMEOUT,
            conn_clone.call_method(
                Some(DBUS_DEST),
                DBUS_PATH,
                Some(DBUS_IFACE),
                "GetCapabilities",
                &(),
            ),
        )
        .await
        .ok()?
        .ok()?;
        msg.body().deserialize::<Vec<String>>().ok()
    });
    caps.is_some_and(|list| list.iter().any(|cap| cap == "actions"))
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

    let actions = build_linux_notify_actions_with_reply(
        host.supports_actions,
        payload
            .otp_code
            .as_deref()
            .is_some_and(|code| !code.trim().is_empty()),
        supports_inline_quick_reply(payload),
    );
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

pub(super) fn deliver_ephemeral_notice(
    host: Option<&LinuxNotificationHost>,
    spec: &EphemeralNoticeSpec,
    tracker: &Arc<Mutex<EphemeralDismissTracker>>,
) -> Result<(), String> {
    let Some(host) = host else {
        return Err("D-Bus notification host not initialized".to_owned());
    };

    let generation = tracker
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .begin_generation(spec.slot_key);

    let title = sanitize_notification_text(spec.title, 160);
    let body = escape_xml_text(&sanitize_notification_text(spec.body, 400));
    let conn = host.connection.clone();
    let ephemeral_dbus_id = host.ephemeral_dbus_id.clone();
    let tracker_for_task = Arc::clone(tracker);
    let slot_key = spec.slot_key;
    let dismiss_after = spec.dismiss_after;

    // Run Notify + 3s sleep + CloseNotification inside a single async task
    // with zero `block_on` calls so calling from an async context never panics,
    // and NEVER insert ephemeral IDs into `dbus_id_map`.
    let join_handle = tauri::async_runtime::spawn(async move {
        let mut id_guard = ephemeral_dbus_id.lock().await;
        let replaces_id = next_ephemeral_replaces_id(*id_guard);

        let mut hints: HashMap<&str, Value<'_>> = HashMap::new();
        hints.insert("urgency", Value::U8(1));
        hints.insert("desktop-entry", Value::from("tuulik"));
        for (hint_key, hint_val) in linux_ephemeral_bool_hints() {
            hints.insert(hint_key, Value::Bool(hint_val));
        }
        let actions = build_linux_ephemeral_actions();

        let notify_res = tokio::time::timeout(
            DBUS_CALL_TIMEOUT,
            conn.call_method(
                Some(DBUS_DEST),
                DBUS_PATH,
                Some(DBUS_IFACE),
                "Notify",
                &(
                    "Tuulik",
                    replaces_id,
                    "tuulik",
                    title,
                    body,
                    actions,
                    hints,
                    LINUX_EPHEMERAL_EXPIRE_TIMEOUT_MS,
                ),
            ),
        )
        .await;

        let Ok(Ok(msg)) = notify_res else {
            return;
        };
        let Ok(dbus_id) = msg.body().deserialize::<u32>() else {
            return;
        };
        *id_guard = Some(dbus_id);
        drop(id_guard);

        let is_still_current = tracker_for_task
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_current(slot_key, generation);
        if !is_still_current {
            return;
        }

        tokio::time::sleep(dismiss_after).await;

        let should_close = tracker_for_task
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .complete_generation(slot_key, generation);
        if !should_close {
            return;
        }

        {
            let mut id_guard = ephemeral_dbus_id.lock().await;
            if *id_guard == Some(dbus_id) {
                *id_guard = None;
            }
        }

        let _ = tokio::time::timeout(
            DBUS_CALL_TIMEOUT,
            conn.call_method(
                Some(DBUS_DEST),
                DBUS_PATH,
                Some(DBUS_IFACE),
                "CloseNotification",
                &(dbus_id,),
            ),
        )
        .await;
    });

    let abort_handle = join_handle.inner().abort_handle();
    let _ = tracker
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .register_dismiss_task(slot_key, generation, abort_handle);

    Ok(())
}

pub(super) fn write_concealed_clipboard(text: &str) -> Result<(), String> {
    let wayland_display = std::env::var("WAYLAND_DISPLAY").ok();
    let candidates =
        linux_clipboard_command_candidates(wayland_display.as_deref());
    let mut last_err = "no Linux clipboard utility available".to_owned();

    for (program, args) in candidates {
        match Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(mut child) => {
                if let Some(mut stdin) = child.stdin.take() {
                    if let Err(err) = stdin.write_all(text.as_bytes()) {
                        last_err =
                            format!("{program} stdin write failed: {err}");
                        let _ = child.kill();
                        let _ = child.wait();
                        continue;
                    }
                    drop(stdin);
                }
                match wait_child_with_timeout(&mut child, CLIPBOARD_CMD_TIMEOUT)
                {
                    Ok(true) => return Ok(()),
                    Ok(false) => {
                        last_err =
                            format!("{program} exited with non-zero status");
                    }
                    Err(err) => {
                        last_err = format!("{program} {err}");
                    }
                }
            }
            Err(err) => {
                last_err = format!("{program} spawn failed: {err}");
            }
        }
    }

    Err(last_err)
}

fn wait_child_with_timeout(
    child: &mut Child,
    timeout: Duration,
) -> Result<bool, String> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status.success()),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(
                        "timed out waiting for clipboard helper".to_owned()
                    );
                }
                std::thread::sleep(CLIPBOARD_POLL_INTERVAL);
            }
            Err(err) => return Err(format!("wait failed: {err}")),
        }
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "matches tri-platform open_notification_settings Result signature"
)]
pub(super) fn open_notification_settings() -> Result<bool, String> {
    for (bin, args) in [
        ("gnome-control-center", ["notifications"].as_slice()),
        ("kcmshell6", ["kcm_notifications"].as_slice()),
        ("kcmshell5", ["kcm_notifications"].as_slice()),
    ] {
        if let Ok(mut child) = Command::new(bin)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            let _ = child.try_wait();
            return Ok(true);
        }
    }
    Ok(false)
}
