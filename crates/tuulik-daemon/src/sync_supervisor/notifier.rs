//! Sync failure classification, Chinese sanitization, and dual-channel cooldown
//! dispatching (`NotificationToast` + OS `send_system_notification`).

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tuulik_core::{
    NotificationPayload, SyncErrorKind, TuulikService, Urgency,
    sanitize_account_sync_error_for_display,
};
use tuulik_mail::MailError;

use super::{DaemonEvent, DaemonEventBus};

/// Background OS error notification cooldown per `(account_id, SyncErrorKind)` (`15m`).
pub const BACKGROUND_ERROR_COOLDOWN: Duration = Duration::from_mins(15);

/// Manual sync OS error notification debounce per `account_id` (`60s`).
pub const MANUAL_OS_DEBOUNCE: Duration = Duration::from_mins(1);

/// Translate any [`MailError`] into `(SyncErrorKind, concise Chinese user message)`
/// free of raw protocol/socket/DB jargon.
pub fn classify_mail_error_zh(err: &MailError) -> (SyncErrorKind, String) {
    match err {
        MailError::AuthExpired(_) => (
            SyncErrorKind::AuthExpired,
            "账号授权已过期或凭据无效，请重新登录后继续同步".to_owned(),
        ),
        MailError::OAuth(msg) => {
            let lower = msg.to_ascii_lowercase();
            if lower.contains("invalid_grant")
                || lower.contains("expired")
                || lower.contains("revoked")
                || lower.contains("unauthorized")
            {
                (
                    SyncErrorKind::AuthExpired,
                    "邮箱授权已失效，请重新登录后继续同步".to_owned(),
                )
            } else {
                sanitize_raw_error_zh(msg)
            }
        }
        MailError::Transport(msg) | MailError::Protocol(msg) => {
            sanitize_raw_error_zh(msg)
        }
        MailError::Io(io_err) => {
            if io_err.kind() == std::io::ErrorKind::TimedOut {
                (
                    SyncErrorKind::Timeout,
                    "连接邮箱服务器超时，请检查网络或代理设置后重试".to_owned(),
                )
            } else {
                (
                    SyncErrorKind::TlsOrNetwork,
                    "邮箱服务器连接中断，系统将稍后自动重试".to_owned(),
                )
            }
        }
        MailError::Core(_) => (
            SyncErrorKind::Unknown,
            "本地邮件数据读写异常，请稍后重试".to_owned(),
        ),
        _ => sanitize_raw_error_zh(&err.to_string()),
    }
}

/// Classify and sanitize a string error into `(SyncErrorKind, concise Chinese)`.
pub fn sanitize_raw_error_zh(raw: &str) -> (SyncErrorKind, String) {
    let lower = raw.to_ascii_lowercase();
    let kind = if lower.contains("auth")
        || lower.contains("login")
        || lower.contains("xoauth2")
        || lower.contains("invalid_grant")
        || lower.contains("expired")
        || lower.contains("revoked")
        || lower.contains("unauthorized")
        || lower.contains("认证")
        || lower.contains("授权")
    {
        SyncErrorKind::AuthExpired
    } else if lower.contains("timedout")
        || lower.contains("timed out")
        || lower.contains("timeout")
        || lower.contains("超时")
    {
        SyncErrorKind::Timeout
    } else if lower.contains("tls")
        || lower.contains("ssl")
        || lower.contains("cert")
        || lower.contains("handshake")
        || lower.contains("proxy")
        || lower.contains("socks")
        || lower.contains("connection")
        || lower.contains("eof")
        || lower.contains("network")
        || lower.contains("dns")
        || lower.contains("unreachable")
        || lower.contains("连接")
        || lower.contains("网络")
    {
        SyncErrorKind::TlsOrNetwork
    } else if lower.contains("protocol")
        || lower.contains("rate limit")
        || lower.contains("too many")
        || lower.contains("busy")
        || lower.contains("server")
        || lower.contains("频繁")
    {
        SyncErrorKind::ProtocolOrServer
    } else {
        SyncErrorKind::Unknown
    };

    let msg =
        sanitize_account_sync_error_for_display(raw).unwrap_or_else(|| {
            "邮箱同步遇到临时异常，请检查网络设置后重试".to_owned()
        });
    (kind, msg)
}

#[derive(Default)]
struct SyncErrorNotifierState {
    background_cooldowns: HashMap<(String, SyncErrorKind), Instant>,
    auth_expired_os_notified: HashSet<String>,
    manual_os_debounce: HashMap<String, Instant>,
}

/// Coordinates background error cooldowns (`15m`), one-shot `AuthExpired` OS
/// alerts, and immediate manual-sync failure toasts (`60s` OS debounce).
#[derive(Default)]
pub struct SyncErrorNotifier {
    state: Mutex<SyncErrorNotifierState>,
}

impl std::fmt::Debug for SyncErrorNotifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncErrorNotifier").finish_non_exhaustive()
    }
}

impl SyncErrorNotifier {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on_sync_completed(&self, account_id: &str) {
        if let Ok(mut guard) = self.state.lock() {
            guard
                .background_cooldowns
                .retain(|(id, _), _| id != account_id);
            guard.auth_expired_os_notified.remove(account_id);
            guard.manual_os_debounce.remove(account_id);
        }
    }

    pub fn on_reauthorized(&self, account_id: &str) {
        if let Ok(mut guard) = self.state.lock() {
            guard.auth_expired_os_notified.remove(account_id);
            guard
                .background_cooldowns
                .retain(|(id, _), _| id != account_id);
        }
    }

    pub fn on_account_removed(&self, account_id: &str) {
        self.on_sync_completed(account_id);
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "failure notification API keeps account, error, and clock args explicit"
    )]
    pub fn notify_failure(
        &self,
        service: &TuulikService,
        event_bus: &DaemonEventBus,
        account_id: &str,
        email: &str,
        kind: SyncErrorKind,
        message_zh: &str,
        is_manual: bool,
    ) -> bool {
        self.notify_failure_at(
            service,
            event_bus,
            account_id,
            email,
            kind,
            message_zh,
            is_manual,
            Instant::now(),
        )
    }

    /// Evaluates cooldowns/debounces at `now`, unconditionally emitting an
    /// in-app `DaemonEvent::NotificationToast` for manual failures and
    /// conditionally dispatching an OS notification via
    /// [`TuulikService::send_system_notification`].
    ///
    /// Returns `true` if an OS notification dispatch was attempted.
    #[expect(
        clippy::too_many_arguments,
        reason = "failure notification API keeps account, error, and clock args explicit"
    )]
    pub fn notify_failure_at(
        &self,
        service: &TuulikService,
        event_bus: &DaemonEventBus,
        account_id: &str,
        email: &str,
        kind: SyncErrorKind,
        message_zh: &str,
        is_manual: bool,
        now: Instant,
    ) -> bool {
        let clean_msg = sanitize_account_sync_error_for_display(message_zh)
            .unwrap_or_else(|| {
                "邮箱同步遇到临时异常，请检查网络设置后重试".to_owned()
            });
        let title = if kind == SyncErrorKind::AuthExpired {
            format!("{email} 登录已过期")
        } else {
            format!("{email} 同步失败")
        };

        if is_manual {
            event_bus.publish(DaemonEvent::NotificationToast {
                kind: "error".to_owned(),
                title: title.clone(),
                description: clean_msg.clone(),
            });
        }

        let should_send_os = {
            let Ok(mut guard) = self.state.lock() else {
                return false;
            };
            if is_manual {
                let allowed = guard
                    .manual_os_debounce
                    .get(account_id)
                    .is_none_or(|prev| {
                        now.saturating_duration_since(*prev)
                            >= MANUAL_OS_DEBOUNCE
                    });
                if allowed {
                    guard.manual_os_debounce.insert(account_id.to_owned(), now);
                }
                allowed
            } else if kind == SyncErrorKind::AuthExpired {
                guard.auth_expired_os_notified.insert(account_id.to_owned())
            } else {
                let key = (account_id.to_owned(), kind);
                let allowed =
                    guard.background_cooldowns.get(&key).is_none_or(|prev| {
                        now.saturating_duration_since(*prev)
                            >= BACKGROUND_ERROR_COOLDOWN
                    });
                if allowed {
                    guard.background_cooldowns.insert(key, now);
                }
                allowed
            }
        };

        if !should_send_os {
            return false;
        }

        let target = (kind == SyncErrorKind::AuthExpired).then(|| {
            tuulik_core::NotificationTarget {
                kind: tuulik_core::NotificationTargetKind::Account,
                account_id: Some(account_id.to_owned()),
                folder_role: None,
                category_id: None,
                message_id: None,
                action_intent: Some(
                    tuulik_core::NotificationActionIntent::ReauthorizeAccount,
                ),
                digest_batch_id: None,
                failed_reply_id: None,
            }
        });

        let payload = NotificationPayload {
            title,
            body: clean_msg,
            urgency: Urgency::Instant,
            otp_code: None,
            target,
            thread_group_id: Some(format!("sync-error:{account_id}")),
            silent_delivery: false,
            reply_capable: false,
            digest_batch_id: None,
        };
        match service.send_system_notification(&payload, None) {
            Ok(sent) => sent,
            Err(err) => {
                tracing::warn!(
                    account_id = %account_id,
                    error = %err,
                    "failed to send sync error OS notification"
                );
                false
            }
        }
    }
}
