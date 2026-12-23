//! Window and system-tray lifecycle controller for `tuulik-app`.
//!
//! Enforces Tuulik's architectural invariant #1 (**Zero `WebView` Background
//! Footprint**):
//! - Clicking the main window close button (`CloseRequested`) **destroys** the
//!   `WebView` window instead of hiding it, releasing all `WebView` memory
//!   while `RunEvent::ExitRequested` keeps `tuulik-app` resident in the system
//!   tray and `tuulik-daemon` alive in the background.
//! - Clicking the tray icon or choosing **"打开主窗口"** focuses an existing
//!   window or recreates a fresh `WebView` window when previously destroyed.
//! - Choosing **"退出"** in the tray menu explicitly terminates the app and
//!   sends a best-effort graceful `system.shutdown` to `tuulik-daemon` so the
//!   user's explicit quit intent cleanly stops both the tray shell and daemon.

use std::sync::Mutex;

/// Label of the primary `WebView` window declared in `tauri.conf.json`.
pub const MAIN_WINDOW_LABEL: &str = "main";

/// Label of the dedicated secondary approval-review `WebView` window.
pub const APPROVAL_WINDOW_LABEL: &str = "approval-review";

/// Route path loaded inside the dedicated approval-review window.
pub const APPROVAL_WINDOW_ROUTE: &str = "approval-review";

/// Which window should open when `tuulik-app` starts up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupWindowPlan {
    MainWindow,
    ApprovalWindowOnly,
}

/// Resolve the startup window plan from CLI flags (`--confirm-cleanup` opens
/// ONLY the dedicated approval-review window, never the main inbox window).
pub const fn startup_window_plan(confirm_cleanup: bool) -> StartupWindowPlan {
    if confirm_cleanup {
        StartupWindowPlan::ApprovalWindowOnly
    } else {
        StartupWindowPlan::MainWindow
    }
}

/// Stable identifier of the system tray icon.
pub const TRAY_ID: &str = "tuulik-tray";

/// Tray menu item ID displaying live multi-account sync status summary.
pub const TRAY_MENU_STATUS: &str = "sync_status";

/// Tray menu item ID for opening/recreating the main window.
pub const TRAY_MENU_OPEN_MAIN: &str = "open_main";

/// Tray menu item ID for triggering immediate sync across all accounts.
pub const TRAY_MENU_SYNC_ALL: &str = "sync_all_now";

/// Tray menu item ID for checking desktop application updates.
pub const TRAY_MENU_CHECK_UPDATES: &str = "check_updates";

/// Tray menu item ID for explicitly quitting Tuulik.
pub const TRAY_MENU_QUIT: &str = "quit";

/// Decision returned when a window emits `CloseRequested`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseDecision {
    /// Prevent default close-induced exit and explicitly call `window.destroy()`
    /// so the `WebView` process is torn down while the tray stays resident.
    DestroyWebViewAndStayResident,
    /// Allow normal close (e.g., secondary window or explicit app quit).
    AllowClose,
}

/// Decision returned when Tauri emits `RunEvent::ExitRequested`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitDecision {
    /// Call `api.prevent_exit()` so the tray stays alive with zero `WebView`s.
    PreventExitStayInTray,
    /// Allow the process to exit cleanly.
    AllowExit,
}

/// Action returned when the user clicks the tray icon or "打开主窗口".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenWindowAction {
    /// Unminimize, show, and focus the existing `WebView` window.
    FocusExisting,
    /// Recreate a brand-new `WebView` window from `tauri.conf.json`.
    RecreateWebView,
}

/// Action returned when the user selects "退出" from the tray menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuitAction {
    pub shutdown_daemon: bool,
    pub exit_code: i32,
}

/// Observable snapshot of window/tray lifecycle state for diagnostics & tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LifecycleSnapshot {
    pub main_window_open: bool,
    pub tray_resident: bool,
    pub quit_requested: bool,
    pub shutdown_daemon_on_quit: bool,
}

/// Thread-safe state machine coordinating zero-`WebView` close-to-tray behavior.
#[derive(Debug)]
pub struct WindowLifecycleController {
    state: Mutex<LifecycleSnapshot>,
}

impl Default for WindowLifecycleController {
    fn default() -> Self {
        Self::new(true, true)
    }
}

impl WindowLifecycleController {
    /// Create a controller with configurable tray residency and daemon-quit
    /// policy (defaults: `tray_resident = true`, `shutdown_daemon_on_quit = true`).
    pub const fn new(
        tray_resident: bool,
        shutdown_daemon_on_quit: bool,
    ) -> Self {
        Self::new_with_main_open(tray_resident, shutdown_daemon_on_quit, true)
    }

    /// Create a controller with explicit initial `main_window_open` state (used
    /// when cold `--confirm-cleanup` launches only the approval window).
    pub const fn new_with_main_open(
        tray_resident: bool,
        shutdown_daemon_on_quit: bool,
        main_window_open: bool,
    ) -> Self {
        Self {
            state: Mutex::new(LifecycleSnapshot {
                main_window_open,
                tray_resident,
                quit_requested: false,
                shutdown_daemon_on_quit,
            }),
        }
    }

    pub fn snapshot(&self) -> LifecycleSnapshot {
        self.state.lock().map_or(
            LifecycleSnapshot {
                main_window_open: false,
                tray_resident: false,
                quit_requested: true,
                shutdown_daemon_on_quit: false,
            },
            |guard| *guard,
        )
    }

    /// Evaluate `WindowEvent::CloseRequested` for `window_label`.
    pub fn on_close_requested(&self, window_label: &str) -> CloseDecision {
        let Ok(mut state) = self.state.lock() else {
            return CloseDecision::AllowClose;
        };
        if window_label == MAIN_WINDOW_LABEL
            && state.tray_resident
            && !state.quit_requested
        {
            state.main_window_open = false;
            CloseDecision::DestroyWebViewAndStayResident
        } else {
            if window_label == MAIN_WINDOW_LABEL {
                state.main_window_open = false;
            }
            CloseDecision::AllowClose
        }
    }

    /// Evaluate `RunEvent::ExitRequested { code, .. }`.
    pub fn on_exit_requested(&self, code: Option<i32>) -> ExitDecision {
        let Ok(state) = self.state.lock() else {
            return ExitDecision::AllowExit;
        };
        if state.tray_resident && !state.quit_requested && code.is_none() {
            ExitDecision::PreventExitStayInTray
        } else {
            ExitDecision::AllowExit
        }
    }

    /// Evaluate a user request to open or focus the main window from the tray.
    ///
    /// When recreating a destroyed window, leaves `main_window_open` as `false`
    /// until [`Self::mark_main_window_opened`] is called after
    /// `WebviewWindowBuilder::build()` succeeds.
    pub fn on_open_main_window(
        &self,
        window_currently_exists: bool,
    ) -> OpenWindowAction {
        if window_currently_exists {
            if let Ok(mut state) = self.state.lock() {
                state.main_window_open = true;
            }
            OpenWindowAction::FocusExisting
        } else {
            OpenWindowAction::RecreateWebView
        }
    }

    /// Record that the main `WebView` window was successfully created.
    pub fn mark_main_window_opened(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.main_window_open = true;
        }
    }

    /// Record that the main `WebView` window is currently closed/not opened.
    pub fn mark_main_window_closed(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.main_window_open = false;
        }
    }

    /// Evaluate a request to open or focus the dedicated approval-review
    /// window without touching `main_window_open`.
    pub const fn on_open_approval_window(
        &self,
        window_currently_exists: bool,
    ) -> OpenWindowAction {
        if window_currently_exists {
            OpenWindowAction::FocusExisting
        } else {
            OpenWindowAction::RecreateWebView
        }
    }

    /// Evaluate an explicit user "退出" action from the system tray menu.
    pub fn on_tray_quit(&self) -> QuitAction {
        let shutdown_daemon = self.state.lock().map_or(true, |mut state| {
            state.quit_requested = true;
            state.main_window_open = false;
            state.shutdown_daemon_on_quit
        });
        QuitAction {
            shutdown_daemon,
            exit_code: 0,
        }
    }
}
