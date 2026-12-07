//! ADR-002 batched approval scheduler (`tuulik-daemon`).
//!
//! Periodically (every 15s) expires stale `approval_queue` entries, matches
//! `chrono::Local` `"YYYY-MM-DD HH:MM"` scheduled review windows without UTC drift
//! or same-minute duplicate wakes, enforces `batch_threshold` +
//! `threshold_cooldown_secs` anti-spam, and wakes the desktop Review Center via
//! `DaemonEvent::ApprovalReviewRequested` (with sibling `tuulik-app
//! --confirm-cleanup` fallback when standalone `tuulik-daemon` has no active
//! GUI subscriber).
//!
//! Deliberately avoids any in-memory `prompt_in_flight` flag that could deadlock
//! if the user dismisses or ignores a review window; all deduplication relies
//! strictly on Schema v12 persisted `approval_policy` timestamps plus a
//! short-lived single-tick non-reentrant guard.

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tokio::sync::watch;
use tokio::task::JoinHandle;
use tuulik_core::{ApprovalSchedulerWake, CoreError, TuulikService};

use crate::platform::{DesktopEnv, DesktopOs, WINDOWS_CREATE_NO_WINDOW};
use crate::sync_supervisor::{DaemonEvent, DaemonEventBus};

/// Default background poll interval for checking due batched approval windows
/// and queue thresholds (`15s`).
pub const DEFAULT_APPROVAL_POLL_INTERVAL: Duration = Duration::from_secs(15);

/// Snapshot of wall-clock and host-local date/time used by [`ApprovalClock`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovalClockSnapshot {
    pub unix_secs: i64,
    pub local_date: String,
    pub local_hhmm: String,
}

/// Injectable wall-clock abstraction for deterministic local-timezone scheduler
/// testing.
pub trait ApprovalClock: Send + Sync + fmt::Debug {
    fn now(&self) -> ApprovalClockSnapshot;
}

/// Production [`ApprovalClock`] backed by [`chrono::Local::now`].
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemApprovalClock;

impl ApprovalClock for SystemApprovalClock {
    fn now(&self) -> ApprovalClockSnapshot {
        let local = chrono::Local::now();
        ApprovalClockSnapshot {
            unix_secs: local.timestamp(),
            local_date: local.format("%Y-%m-%d").to_string(),
            local_hhmm: local.format("%H:%M").to_string(),
        }
    }
}

/// Prepared detached launch plan for waking sibling `tuulik-app --confirm-cleanup`
/// when standalone `tuulik-daemon` has no active GUI subscriber.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmCleanupLaunchPlan {
    pub os: DesktopOs,
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub data_dir: PathBuf,
    pub creation_flags: Option<u32>,
}

/// Build the cross-platform detached launch specification for sibling
/// `tuulik-app --confirm-cleanup` (testable across all three desktop OSes).
pub fn build_confirm_cleanup_launch_plan(
    os: DesktopOs,
    current_exe: &Path,
    data_dir: &Path,
) -> ConfirmCleanupLaunchPlan {
    let bin_name = match os {
        DesktopOs::Windows => "tuulik-app.exe",
        DesktopOs::MacOs | DesktopOs::Linux => "tuulik-app",
    };
    let program = if os == DesktopOs::Windows
        && let Some(raw) = current_exe.to_str()
        && let Some((dir, _)) = raw.rsplit_once(['\\', '/'])
        && !dir.is_empty()
    {
        PathBuf::from(format!(r"{dir}\{bin_name}"))
    } else {
        current_exe
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from(bin_name), |dir| dir.join(bin_name))
    };

    ConfirmCleanupLaunchPlan {
        os,
        program,
        args: vec![OsString::from("--confirm-cleanup")],
        data_dir: data_dir.to_path_buf(),
        creation_flags: match os {
            DesktopOs::Windows => Some(WINDOWS_CREATE_NO_WINDOW),
            DesktopOs::MacOs | DesktopOs::Linux => None,
        },
    }
}

/// Fallback GUI launcher invoked only when `tuulik-daemon` is running without
/// an active `tuulik-app` `DaemonEventBus` subscriber in a live GUI session.
pub trait ApprovalGuiLauncher: Send + Sync + fmt::Debug {
    fn launch_confirm_cleanup(&self) -> Result<(), String>;
}

/// Production [`ApprovalGuiLauncher`] spawning sibling `tuulik-app
/// --confirm-cleanup` detached (`CREATE_NO_WINDOW` on Windows,
/// `process_group(0)` on Unix).
#[derive(Clone, Debug)]
pub struct SiblingAppConfirmCleanupLauncher {
    os: DesktopOs,
    current_exe: PathBuf,
    data_dir: PathBuf,
}

impl SiblingAppConfirmCleanupLauncher {
    pub const fn new(
        os: DesktopOs,
        current_exe: PathBuf,
        data_dir: PathBuf,
    ) -> Self {
        Self {
            os,
            current_exe,
            data_dir,
        }
    }

    pub fn plan(&self) -> ConfirmCleanupLaunchPlan {
        build_confirm_cleanup_launch_plan(
            self.os,
            &self.current_exe,
            &self.data_dir,
        )
    }
}

impl ApprovalGuiLauncher for SiblingAppConfirmCleanupLauncher {
    fn launch_confirm_cleanup(&self) -> Result<(), String> {
        let plan = self.plan();
        let mut cmd = Command::new(&plan.program);
        cmd.args(&plan.args)
            .env("TUULIK_DATA_DIR", &plan.data_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt as _;
            cmd.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            if let Some(flags) = plan.creation_flags {
                cmd.creation_flags(flags);
            }
        }

        let mut child = cmd.spawn().map_err(|err| {
            format!(
                "failed to launch `{}` --confirm-cleanup: {err}",
                plan.program.display()
            )
        })?;
        // Reap exited child status in the background to prevent Unix zombies.
        let _ = std::thread::Builder::new()
            .name("tuulik-confirm-reaper".to_owned())
            .spawn(move || {
                let _ = child.wait();
            });
        Ok(())
    }
}

struct TickOverlapGuard<'a> {
    flag: &'a AtomicBool,
}

impl Drop for TickOverlapGuard<'_> {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::Release);
    }
}

/// Cloneable coordinator evaluating `approval_queue` expiration, scheduled
/// local `HH:MM` review windows, and queue thresholds.
#[derive(Clone)]
pub struct ApprovalSchedulerHandle {
    service: Arc<TuulikService>,
    event_bus: DaemonEventBus,
    env: DesktopEnv,
    clock: Arc<dyn ApprovalClock>,
    gui_launcher: Arc<dyn ApprovalGuiLauncher>,
    tick_in_flight: Arc<AtomicBool>,
}

impl fmt::Debug for ApprovalSchedulerHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApprovalSchedulerHandle")
            .field(
                "tick_in_flight",
                &self.tick_in_flight.load(Ordering::Acquire),
            )
            .finish_non_exhaustive()
    }
}

impl ApprovalSchedulerHandle {
    pub fn new(
        service: Arc<TuulikService>,
        event_bus: DaemonEventBus,
        env: DesktopEnv,
        daemon_executable: PathBuf,
        data_dir: PathBuf,
    ) -> Self {
        let gui_launcher = Arc::new(SiblingAppConfirmCleanupLauncher::new(
            env.os,
            daemon_executable,
            data_dir,
        ));
        Self::with_dependencies(
            service,
            event_bus,
            env,
            Arc::new(SystemApprovalClock),
            gui_launcher,
        )
    }

    pub fn with_dependencies(
        service: Arc<TuulikService>,
        event_bus: DaemonEventBus,
        env: DesktopEnv,
        clock: Arc<dyn ApprovalClock>,
        gui_launcher: Arc<dyn ApprovalGuiLauncher>,
    ) -> Self {
        Self {
            service,
            event_bus,
            env,
            clock,
            gui_launcher,
            tick_in_flight: Arc::new(AtomicBool::new(false)),
        }
    }

    pub const fn event_bus(&self) -> &DaemonEventBus {
        &self.event_bus
    }

    /// Execute one non-reentrant scheduler evaluation tick:
    /// 1. Expire stale proposals (`expires_at <= now`),
    /// 2. Atomically evaluate window/threshold & persist deduplication marker,
    /// 3. Broadcast `DaemonEvent::ApprovalReviewRequested` (and spawn sibling
    ///    `tuulik-app --confirm-cleanup` only if no GUI subscriber is connected
    ///    and a desktop GUI session is available).
    pub fn tick_once(
        &self,
    ) -> Result<Option<ApprovalSchedulerWake>, CoreError> {
        if self
            .tick_in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Ok(None);
        }
        let _guard = TickOverlapGuard {
            flag: &self.tick_in_flight,
        };

        let snap = self.clock.now();
        let wake = self.service.evaluate_approval_scheduler_tick(
            &snap.local_date,
            &snap.local_hhmm,
            snap.unix_secs,
        )?;

        if let Some(ref wake_info) = wake {
            self.event_bus
                .publish(DaemonEvent::ApprovalReviewRequested {
                    trigger: wake_info.trigger,
                    proposal_ids: wake_info.proposal_ids.clone(),
                    pending_count: wake_info.pending_count,
                    urgent: wake_info.urgent,
                });

            if self.event_bus.subscriber_count() == 0
                && self.env.has_gui_session()
                && let Err(err) = self.gui_launcher.launch_confirm_cleanup()
            {
                tracing::warn!(
                    error = %err,
                    "fallback launch of tuulik-app --confirm-cleanup failed"
                );
            }
        }

        Ok(wake)
    }
}

/// Spawn the background batched-approval scheduler loop (`15s` default poll).
pub fn spawn_approval_scheduler_loop(
    scheduler: ApprovalSchedulerHandle,
    poll_interval: Duration,
    mut shutdown_rx: watch::Receiver<bool>,
) -> JoinHandle<()> {
    let interval = poll_interval.max(Duration::from_millis(50));
    tokio::spawn(async move {
        loop {
            if *shutdown_rx.borrow() {
                break;
            }
            tokio::select! {
                biased;
                res = shutdown_rx.changed() => {
                    if res.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                }
                () = tokio::time::sleep(interval) => {
                    let sched = scheduler.clone();
                    match tokio::task::spawn_blocking(move || sched.tick_once()).await {
                        Ok(Ok(_)) => {}
                        Ok(Err(err)) => {
                            tracing::warn!(
                                error = %err,
                                "approval scheduler tick failed"
                            );
                        }
                        Err(err) => {
                            tracing::warn!(
                                error = %err,
                                "approval scheduler task panicked"
                            );
                        }
                    }
                }
            }
        }
    })
}
