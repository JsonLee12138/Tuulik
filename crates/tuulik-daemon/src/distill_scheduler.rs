//! Periodic idle-window background distillation scheduler (`JSO-389`).
//!
//! Coordinates Daily (24h), Weekly (7d), and Monthly (30d) distillation passes
//! without overlapping runs, while also exposing synchronous `run_now_blocking`
//! for manual `run_distillation` IPC calls and graceful shutdown via
//! `tokio::sync::watch`.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::sync::watch;
use tracing::{debug, warn};
use tuulik_core::{
    CoreError, DistillationRunSummaryDto, DistillationStatus, DistillationTier,
    TuulikService,
};

/// Default background poll cadence for checking overdue distillation tiers.
pub const DEFAULT_DISTILL_POLL_INTERVAL: Duration = Duration::from_mins(1);

const SECONDS_PER_DAY: i64 = 86_400;

/// Injectable wall-clock abstraction enabling deterministic scheduler tests.
pub trait DistillationClock: Send + Sync + fmt::Debug {
    fn now_unix_secs(&self) -> i64;
}

/// System clock implementation backed by [`chrono::Utc::now`].
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemDistillationClock;

impl DistillationClock for SystemDistillationClock {
    fn now_unix_secs(&self) -> i64 {
        Utc::now().timestamp()
    }
}

/// Idle-window gate preventing heavy distillation during active foreground UI
/// interaction.
pub trait IdleWindowProbe: Send + Sync + fmt::Debug {
    fn is_idle(&self) -> bool;
}

/// Default probe used when the desktop shell has not signaled user busyness.
#[derive(Clone, Copy, Debug, Default)]
pub struct AlwaysIdleProbe;

impl IdleWindowProbe for AlwaysIdleProbe {
    fn is_idle(&self) -> bool {
        true
    }
}

/// Period configuration for Daily / Weekly / Monthly automatic distillation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DistillSchedulerConfig {
    pub daily_interval_secs: i64,
    pub weekly_interval_secs: i64,
    pub monthly_interval_secs: i64,
}

impl Default for DistillSchedulerConfig {
    fn default() -> Self {
        Self {
            daily_interval_secs: SECONDS_PER_DAY,
            weekly_interval_secs: 7 * SECONDS_PER_DAY,
            monthly_interval_secs: 30 * SECONDS_PER_DAY,
        }
    }
}

struct OverlapGuard<'a> {
    flag: &'a AtomicBool,
}

impl Drop for OverlapGuard<'_> {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::Release);
    }
}

/// Cloneable coordinator shared between the background timer loop and IPC
/// `run_distillation` requests to serialize distillation runs safely.
#[derive(Clone)]
pub struct DistillSchedulerHandle {
    service: Arc<TuulikService>,
    clock: Arc<dyn DistillationClock>,
    idle_probe: Arc<dyn IdleWindowProbe>,
    config: DistillSchedulerConfig,
    in_flight: Arc<AtomicBool>,
}

impl fmt::Debug for DistillSchedulerHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DistillSchedulerHandle")
            .field("config", &self.config)
            .field("in_flight", &self.in_flight.load(Ordering::Acquire))
            .finish_non_exhaustive()
    }
}

impl DistillSchedulerHandle {
    /// Construct a scheduler coordinator using system clock and idle defaults.
    pub fn new(service: Arc<TuulikService>) -> Self {
        Self {
            service,
            clock: Arc::new(SystemDistillationClock),
            idle_probe: Arc::new(AlwaysIdleProbe),
            config: DistillSchedulerConfig::default(),
            in_flight: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Construct a scheduler coordinator with custom clock, idle probe, and
    /// interval configuration.
    pub fn with_dependencies(
        service: Arc<TuulikService>,
        clock: Arc<dyn DistillationClock>,
        idle_probe: Arc<dyn IdleWindowProbe>,
        config: DistillSchedulerConfig,
    ) -> Self {
        Self {
            service,
            clock,
            idle_probe,
            config,
            in_flight: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Return whether a distillation pass is currently executing.
    pub fn is_running(&self) -> bool {
        self.in_flight.load(Ordering::Acquire)
    }

    /// Execute one manual or scheduled distillation run synchronously under the
    /// non-overlapping mutex guard.
    pub fn run_now_blocking(
        &self,
        tier: DistillationTier,
    ) -> Result<DistillationRunSummaryDto, CoreError> {
        let _guard = self.try_acquire_overlap_guard()?;
        let now_secs = self.clock.now_unix_secs();
        let hhmm = format_hhmm_utc(now_secs);
        self.service.run_distillation_at(tier, &hhmm, now_secs)
    }

    /// Evaluate all three tiers (`daily`, `weekly`, `monthly`) and run any
    /// overdue tier when the daemon is currently in an idle window.
    pub fn tick_once(&self) -> Vec<DistillationRunSummaryDto> {
        if !self.idle_probe.is_idle() || self.is_running() {
            return Vec::new();
        }

        let recent = match self.service.list_distillation_runs(Some(100)) {
            Ok(res) => res.runs,
            Err(err) => {
                warn!("distill scheduler failed to list recent runs: {err}");
                return Vec::new();
            }
        };

        let now_secs = self.clock.now_unix_secs();
        let mut executed = Vec::new();

        for (tier, interval_secs) in [
            (DistillationTier::Daily, self.config.daily_interval_secs),
            (DistillationTier::Weekly, self.config.weekly_interval_secs),
            (DistillationTier::Monthly, self.config.monthly_interval_secs),
        ] {
            if is_tier_overdue(&recent, tier, interval_secs, now_secs) {
                match self.run_now_blocking(tier) {
                    Ok(summary) => executed.push(summary),
                    Err(err) => {
                        debug!(
                            tier = tier.as_str(),
                            "scheduled distillation skipped or failed: {err}"
                        );
                    }
                }
            }
        }

        executed
    }

    pub(crate) fn try_acquire_overlap_guard(
        &self,
    ) -> Result<impl Drop + '_, CoreError> {
        if self
            .in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(CoreError::Adapter(
                "distillation run already in progress".to_owned(),
            ));
        }
        Ok(OverlapGuard {
            flag: &self.in_flight,
        })
    }
}

/// Spawn the background distillation loop that wakes every `poll_interval` and
/// stops cleanly when `shutdown` flips to `true` or closes.
pub fn spawn_distill_scheduler_loop(
    handle: DistillSchedulerHandle,
    poll_interval: Duration,
    mut shutdown: watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let cadence = poll_interval.max(Duration::from_millis(25));
        loop {
            if *shutdown.borrow() {
                break;
            }
            tokio::select! {
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        break;
                    }
                }
                () = tokio::time::sleep(cadence) => {
                    if *shutdown.borrow() {
                        break;
                    }
                    let task_handle = handle.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        let _ = task_handle.tick_once();
                    })
                    .await;
                }
            }
        }
    })
}

fn is_tier_overdue(
    runs: &[DistillationRunSummaryDto],
    tier: DistillationTier,
    interval_secs: i64,
    now_secs: i64,
) -> bool {
    let last_completed_ts = runs
        .iter()
        .filter(|r| {
            r.tier == tier
                && r.status == DistillationStatus::Completed
                && r.rolled_back_at.is_none()
        })
        .filter_map(|r| parse_rfc3339_unix_secs(&r.created_at))
        .max();

    match last_completed_ts {
        None => true,
        Some(prev) => now_secs.saturating_sub(prev) >= interval_secs.max(1),
    }
}

fn parse_rfc3339_unix_secs(raw: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|dt| dt.timestamp())
}

fn format_hhmm_utc(epoch_secs: i64) -> String {
    DateTime::<Utc>::from_timestamp(epoch_secs, 0)
        .map_or_else(|| "00:00".to_owned(), |dt| dt.format("%H:%M").to_string())
}
