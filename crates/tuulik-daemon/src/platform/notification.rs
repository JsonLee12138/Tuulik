//! Re-exports the tri-platform unconditionally-compiled Wind Chime
//! `NotificationAdapter` (`Factory + Adapter`) from [`crate::notification`].

pub use crate::notification::{
    DesktopNotificationSink, LinuxNotificationAdapter,
    MACOS_OSASCRIPT_ARGV_BODY, MacOsNotificationAdapter, NotificationAdapter,
    NotificationCommandRunner, NotificationDispatchPlan,
    NotificationExecutionOutcome, NotificationFactory,
    OsNotificationCommandRunner, WINDOWS_TOAST_PS_SCRIPT,
    WindowsNotificationAdapter, escape_xml_text, sanitize_notification_text,
};
