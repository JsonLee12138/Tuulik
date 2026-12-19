//! Pure cross-platform Linux D-Bus action & stdin-only clipboard command
//! planners (`JSO-444`), testable on any host OS.

#![cfg_attr(
    all(not(target_os = "linux"), not(test)),
    expect(
        dead_code,
        reason = "Cross-platform unit tests exercise Linux D-Bus action and clipboard plans on non-Linux hosts"
    )
)]

/// Linux D-Bus `org.freedesktop.Notifications` action key for quick reply.
pub(crate) const LINUX_ACT_QUICK_REPLY: &str = "quick_reply";

/// Default auto-dismiss timeout (ms) for Linux D-Bus ephemeral notifications.
pub(crate) const LINUX_EPHEMERAL_EXPIRE_TIMEOUT_MS: i32 = 3_000;

/// Empty action slice used by ephemeral OTP copied D-Bus notifications so no
/// interactive buttons or window activation triggers appear.
pub(crate) const fn build_linux_ephemeral_actions() -> Vec<&'static str> {
    Vec::new()
}

/// Resolve `replaces_id` for Linux D-Bus `Notify` from the local ephemeral
/// slot (returns `0` when no prior ephemeral notification ID is active).
pub(crate) const fn next_ephemeral_replaces_id(current_id: Option<u32>) -> u32 {
    match current_id {
        Some(id) => id,
        None => 0,
    }
}

/// D-Bus boolean hints attached to Linux ephemeral OTP copied notices.
pub(crate) const fn linux_ephemeral_bool_hints() -> [(&'static str, bool); 2] {
    [("transient", true), ("suppress-sound", true)]
}

/// Construct `org.freedesktop.Notifications.Notify` action pairs based on
/// `GetCapabilities` `"actions"` support and whether the notification carries
/// an OTP code.
#[cfg(test)]
pub(crate) fn build_linux_notify_actions(
    supports_actions: bool,
    has_otp: bool,
) -> Vec<&'static str> {
    build_linux_notify_actions_with_reply(supports_actions, has_otp, false)
}

/// Construct `org.freedesktop.Notifications.Notify` action pairs supporting both
/// OTP quick copy (`copy_otp`) and inline quick reply (`quick_reply`).
pub(crate) fn build_linux_notify_actions_with_reply(
    supports_actions: bool,
    has_otp: bool,
    reply_capable: bool,
) -> Vec<&'static str> {
    if !supports_actions {
        return Vec::new();
    }
    if has_otp {
        vec!["default", "查看", "copy_otp", "复制验证码"]
    } else if reply_capable {
        vec!["default", "查看", LINUX_ACT_QUICK_REPLY, "快速回复"]
    } else {
        vec!["default", "查看"]
    }
}

/// Ordered clipboard helper command candidates (`(program, args)`).
///
/// Plaintext secrets are strictly delivered over `stdin` pipes and NEVER via
/// command-line arguments (preventing `/proc/<pid>/cmdline` leaks).
pub(crate) fn linux_clipboard_command_candidates(
    wayland_display: Option<&str>,
) -> Vec<(&'static str, &'static [&'static str])> {
    let is_wayland = wayland_display.is_some_and(|v| !v.trim().is_empty());
    if is_wayland {
        vec![
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ]
    } else {
        vec![
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ]
    }
}
