//! Pure deterministic state machine for per-account `IMAP IDLE` keepalive,
//! exponential backoff with jitter, sleep/wake recovery, and `AuthExpired`
//! circuit breaking.
//!
//! Aligns with `docs/ARCHITECTURE.md` §5.2. Zero I/O or global timers live in
//! this module so every transition can be exhaustively unit-tested.

use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

/// Default base exponential backoff delay (`2s`).
pub const DEFAULT_BACKOFF_BASE: Duration = Duration::from_secs(2);

/// Default maximum exponential backoff cap (`2m = 120s`).
pub const DEFAULT_BACKOFF_MAX: Duration = Duration::from_mins(2);

/// Default jitter percentage (`±20%`).
pub const DEFAULT_BACKOFF_JITTER_PCT: u8 = 20;

/// Default wall-clock vs monotonic-clock jump threshold (`15s`) indicating the
/// host OS resumed from sleep/hibernation.
pub const DEFAULT_WAKE_JUMP_THRESHOLD: Duration = Duration::from_secs(15);

/// High-level lifecycle state for one supervised email account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IdleFsmState {
    Disconnected,
    Connecting,
    Authenticating,
    IncrementalSync,
    Idling,
    HeartbeatRenew,
    Suspended,
    BackoffWait,
    /// Terminal circuit-breaker state: stops all automatic retries until the
    /// user explicitly completes re-authorization.
    AuthExpired,
    /// Terminal graceful-shutdown state.
    Stopped,
}

/// Input event driving [`IdleStateMachine::apply`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdleFsmEvent {
    Start,
    Connected,
    Authenticated,
    SyncCompleted { new_messages: u32 },
    MailboxPush,
    IdleUnsupported,
    HeartbeatDue,
    HeartbeatRenewed,
    ManualSyncRequested,
    SystemSleep,
    SystemWake,
    NetworkDown,
    NetworkUp,
    TransientFailure { reason: String },
    AuthExpired { reason: String },
    BackoffElapsed,
    Reauthorized,
    Shutdown,
}

/// Action returned by [`IdleStateMachine::apply`] for the supervisor runtime
/// to execute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdleFsmAction {
    None,
    ConnectAndAuthenticate,
    RunIncrementalSync,
    EnterIdle,
    RenewHeartbeat,
    WaitPollInterval,
    WaitBackoff(Duration),
    WaitSuspended,
    MarkAuthExpired { reason: String },
    Stop,
}

/// Exponential backoff policy with bounded jitter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackoffPolicy {
    pub base: Duration,
    pub max: Duration,
    pub jitter_pct: u8,
}

impl Default for BackoffPolicy {
    fn default() -> Self {
        Self {
            base: DEFAULT_BACKOFF_BASE,
            max: DEFAULT_BACKOFF_MAX,
            jitter_pct: DEFAULT_BACKOFF_JITTER_PCT,
        }
    }
}

impl BackoffPolicy {
    /// Compute the backoff duration for 1-based `attempt` using an injectable
    /// `jitter_seed` (for deterministic tests and runtime pseudo-randomness).
    ///
    /// - Grows exponentially `base * 2^(attempt - 1)` clamped to `max`.
    /// - Applies symmetric jitter within `[-jitter_pct%, +jitter_pct%]` while
    ///   staying strictly within `[1ms, max]`.
    pub fn compute_delay(&self, attempt: u32, jitter_seed: u64) -> Duration {
        let base_ms = u64::try_from(self.base.as_millis())
            .unwrap_or(u64::MAX)
            .max(1);
        let max_ms = u64::try_from(self.max.as_millis())
            .unwrap_or(u64::MAX)
            .max(base_ms);
        let shift = attempt.saturating_sub(1).min(30);
        let raw_ms = base_ms.saturating_mul(1_u64 << shift).min(max_ms);

        let pct = u64::from(self.jitter_pct.min(50));
        if pct == 0 {
            return Duration::from_millis(raw_ms.max(1));
        }

        let span = raw_ms.saturating_mul(pct) / 100;
        if span == 0 {
            return Duration::from_millis(raw_ms.max(1));
        }

        // Map `jitter_seed` uniformly onto `[-span, +span]`.
        let width = span.saturating_mul(2).saturating_add(1);
        let offset = jitter_seed % width;
        let jittered_ms = if offset >= span {
            raw_ms.saturating_add(offset - span).min(max_ms)
        } else {
            raw_ms.saturating_sub(span - offset)
        };
        Duration::from_millis(jittered_ms.max(1))
    }
}

/// Pure per-account `IMAP IDLE` keepalive state machine.
#[derive(Clone, Debug)]
pub struct IdleStateMachine {
    state: IdleFsmState,
    backoff: BackoffPolicy,
    consecutive_failures: u32,
    last_backoff_delay: Option<Duration>,
    last_error: Option<String>,
}

impl Default for IdleStateMachine {
    fn default() -> Self {
        Self::new(BackoffPolicy::default())
    }
}

impl IdleStateMachine {
    pub const fn new(backoff: BackoffPolicy) -> Self {
        Self {
            state: IdleFsmState::Disconnected,
            backoff,
            consecutive_failures: 0,
            last_backoff_delay: None,
            last_error: None,
        }
    }

    pub const fn state(&self) -> IdleFsmState {
        self.state
    }

    pub const fn consecutive_failures(&self) -> u32 {
        self.consecutive_failures
    }

    pub const fn last_backoff_delay(&self) -> Option<Duration> {
        self.last_backoff_delay
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// Apply one [`IdleFsmEvent`] and return the resulting [`IdleFsmAction`].
    pub fn apply(
        &mut self,
        event: IdleFsmEvent,
        jitter_seed: u64,
    ) -> IdleFsmAction {
        // Shutdown always transitions cleanly to terminal `Stopped`.
        if matches!(event, IdleFsmEvent::Shutdown) {
            self.state = IdleFsmState::Stopped;
            return IdleFsmAction::Stop;
        }

        // Terminal `Stopped` ignores all further events.
        if self.state == IdleFsmState::Stopped {
            return IdleFsmAction::None;
        }

        // Circuit-breaker `AuthExpired` refuses all automatic retries until
        // explicit `Reauthorized`.
        if self.state == IdleFsmState::AuthExpired {
            if matches!(event, IdleFsmEvent::Reauthorized) {
                self.consecutive_failures = 0;
                self.last_backoff_delay = None;
                self.last_error = None;
                self.state = IdleFsmState::Connecting;
                return IdleFsmAction::ConnectAndAuthenticate;
            }
            return IdleFsmAction::None;
        }

        // `AuthExpired` event from any active state immediately trips the
        // circuit breaker.
        if let IdleFsmEvent::AuthExpired { reason } = event {
            self.state = IdleFsmState::AuthExpired;
            self.last_backoff_delay = None;
            self.last_error = Some(reason.clone());
            return IdleFsmAction::MarkAuthExpired { reason };
        }

        // OS sleep or network down immediately parks the account in
        // `Suspended` without burning backoff attempts.
        if matches!(
            event,
            IdleFsmEvent::SystemSleep | IdleFsmEvent::NetworkDown
        ) {
            self.state = IdleFsmState::Suspended;
            return IdleFsmAction::WaitSuspended;
        }

        // OS wake or network recovery immediately interrupts `Suspended`,
        // `BackoffWait`, `Idling`, `HeartbeatRenew`, or `Disconnected` to
        // establish a fresh connection and catch up missed mail.
        if matches!(event, IdleFsmEvent::SystemWake | IdleFsmEvent::NetworkUp) {
            self.consecutive_failures = 0;
            self.last_backoff_delay = None;
            self.state = IdleFsmState::Connecting;
            return IdleFsmAction::ConnectAndAuthenticate;
        }

        match (self.state, event) {
            (
                IdleFsmState::Disconnected,
                IdleFsmEvent::Start | IdleFsmEvent::ManualSyncRequested,
            )
            | (
                IdleFsmState::BackoffWait,
                IdleFsmEvent::BackoffElapsed
                | IdleFsmEvent::ManualSyncRequested,
            )
            | (IdleFsmState::Suspended, IdleFsmEvent::ManualSyncRequested) => {
                self.state = IdleFsmState::Connecting;
                IdleFsmAction::ConnectAndAuthenticate
            }

            (IdleFsmState::Connecting, IdleFsmEvent::Connected) => {
                self.state = IdleFsmState::Authenticating;
                IdleFsmAction::None
            }

            (
                IdleFsmState::Connecting | IdleFsmState::Authenticating,
                IdleFsmEvent::Authenticated,
            )
            | (
                IdleFsmState::Idling | IdleFsmState::HeartbeatRenew,
                IdleFsmEvent::MailboxPush | IdleFsmEvent::ManualSyncRequested,
            ) => {
                self.state = IdleFsmState::IncrementalSync;
                IdleFsmAction::RunIncrementalSync
            }

            (
                IdleFsmState::IncrementalSync,
                IdleFsmEvent::SyncCompleted { .. },
            ) => {
                // Successful sync resets exponential backoff counter.
                self.consecutive_failures = 0;
                self.last_backoff_delay = None;
                self.last_error = None;
                self.state = IdleFsmState::Idling;
                IdleFsmAction::EnterIdle
            }

            (IdleFsmState::Idling, IdleFsmEvent::HeartbeatDue) => {
                self.state = IdleFsmState::HeartbeatRenew;
                IdleFsmAction::RenewHeartbeat
            }

            (IdleFsmState::Idling, IdleFsmEvent::IdleUnsupported) => {
                self.consecutive_failures = 0;
                self.last_backoff_delay = None;
                self.state = IdleFsmState::Idling;
                IdleFsmAction::WaitPollInterval
            }

            (IdleFsmState::HeartbeatRenew, IdleFsmEvent::HeartbeatRenewed) => {
                self.consecutive_failures = 0;
                self.last_backoff_delay = None;
                self.last_error = None;
                self.state = IdleFsmState::Idling;
                IdleFsmAction::EnterIdle
            }

            (_, IdleFsmEvent::TransientFailure { reason }) => {
                self.consecutive_failures =
                    self.consecutive_failures.saturating_add(1);
                let delay = self
                    .backoff
                    .compute_delay(self.consecutive_failures, jitter_seed);
                self.last_backoff_delay = Some(delay);
                self.last_error = Some(reason);
                self.state = IdleFsmState::BackoffWait;
                IdleFsmAction::WaitBackoff(delay)
            }

            _ => IdleFsmAction::None,
        }
    }
}

/// Cross-platform OS sleep/wake detector comparing monotonic [`Instant`]
/// progression against wall-clock [`SystemTime`] progression.
///
/// When a laptop sleeps for minutes or hours, monotonic `Instant` stops (or
/// lags significantly behind wall-clock `SystemTime` on macOS/Linux/Windows).
/// Detecting `wall_delta > mono_delta + threshold` lets the daemon trigger
/// immediate reconnection and catch-up sync within `<= 10s` of wake without
/// platform-specific sleep hooks.
#[derive(Clone, Debug)]
pub struct WallClockJumpDetector {
    last_instant: Instant,
    last_system_time: SystemTime,
    threshold: Duration,
}

impl WallClockJumpDetector {
    pub fn new(threshold: Duration) -> Self {
        Self::from_anchor(Instant::now(), SystemTime::now(), threshold)
    }

    pub const fn from_anchor(
        instant: Instant,
        system_time: SystemTime,
        threshold: Duration,
    ) -> Self {
        Self {
            last_instant: instant,
            last_system_time: system_time,
            threshold,
        }
    }

    /// Observe the current `(now_instant, now_system_time)` pair and return
    /// `Some(skew)` whenever wall clock jumped ahead of monotonic elapsed time
    /// by more than `threshold`.
    pub fn check(
        &mut self,
        now_instant: Instant,
        now_system_time: SystemTime,
    ) -> Option<Duration> {
        let mono_delta =
            now_instant.saturating_duration_since(self.last_instant);
        let wall_delta = now_system_time
            .duration_since(self.last_system_time)
            .unwrap_or(Duration::ZERO);

        self.last_instant = now_instant;
        self.last_system_time = now_system_time;

        let skew = wall_delta.saturating_sub(mono_delta);
        if skew > self.threshold {
            Some(skew)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant, SystemTime};

    use super::{
        BackoffPolicy, IdleFsmAction, IdleFsmEvent, IdleFsmState,
        IdleStateMachine, WallClockJumpDetector,
    };

    #[test]
    fn happy_path_connect_sync_idle_heartbeat_and_push_transitions() {
        let mut fsm = IdleStateMachine::default();
        assert_eq!(fsm.state(), IdleFsmState::Disconnected);

        assert_eq!(
            fsm.apply(IdleFsmEvent::Start, 0),
            IdleFsmAction::ConnectAndAuthenticate
        );
        assert_eq!(fsm.state(), IdleFsmState::Connecting);

        assert_eq!(fsm.apply(IdleFsmEvent::Connected, 0), IdleFsmAction::None);
        assert_eq!(fsm.state(), IdleFsmState::Authenticating);

        assert_eq!(
            fsm.apply(IdleFsmEvent::Authenticated, 0),
            IdleFsmAction::RunIncrementalSync
        );
        assert_eq!(fsm.state(), IdleFsmState::IncrementalSync);

        assert_eq!(
            fsm.apply(IdleFsmEvent::SyncCompleted { new_messages: 3 }, 0),
            IdleFsmAction::EnterIdle
        );
        assert_eq!(fsm.state(), IdleFsmState::Idling);

        // Heartbeat renewal cycle: Idling -> HeartbeatRenew -> Idling
        assert_eq!(
            fsm.apply(IdleFsmEvent::HeartbeatDue, 0),
            IdleFsmAction::RenewHeartbeat
        );
        assert_eq!(fsm.state(), IdleFsmState::HeartbeatRenew);

        assert_eq!(
            fsm.apply(IdleFsmEvent::HeartbeatRenewed, 0),
            IdleFsmAction::EnterIdle
        );
        assert_eq!(fsm.state(), IdleFsmState::Idling);

        // Push triggers immediate incremental sync
        assert_eq!(
            fsm.apply(IdleFsmEvent::MailboxPush, 0),
            IdleFsmAction::RunIncrementalSync
        );
        assert_eq!(fsm.state(), IdleFsmState::IncrementalSync);

        assert_eq!(
            fsm.apply(IdleFsmEvent::SyncCompleted { new_messages: 1 }, 0),
            IdleFsmAction::EnterIdle
        );
        assert_eq!(fsm.state(), IdleFsmState::Idling);
    }

    #[test]
    fn exponential_backoff_applies_jitter_caps_at_max_and_resets_after_sync() {
        let policy = BackoffPolicy {
            base: Duration::from_secs(2),
            max: Duration::from_secs(16),
            jitter_pct: 20,
        };
        let mut fsm = IdleStateMachine::new(policy);

        // Attempt 1..=5 grow exponentially with jitter and clamp at <= 16s.
        let mut delays = Vec::new();
        for seed in [0_u64, 17, 42, 99, 123] {
            let act = fsm.apply(
                IdleFsmEvent::TransientFailure {
                    reason: "TCP reset".to_owned(),
                },
                seed,
            );
            assert_eq!(fsm.state(), IdleFsmState::BackoffWait);
            let IdleFsmAction::WaitBackoff(d) = act else {
                panic!("expected WaitBackoff, got {act:?}");
            };
            assert!(d >= Duration::from_millis(1));
            assert!(d <= Duration::from_secs(16));
            delays.push(d);
            assert_eq!(
                fsm.apply(IdleFsmEvent::BackoffElapsed, seed),
                IdleFsmAction::ConnectAndAuthenticate
            );
        }
        assert_eq!(fsm.consecutive_failures(), 5);
        // Attempt 1 is around 2s (±20% -> 1.6s..2.4s), attempt 4/5 around 16s cap.
        assert!(delays[0] <= Duration::from_millis(2400));
        assert!(delays[4] >= Duration::from_millis(12_800));

        // Deterministic jitter check: different seeds produce distinct values.
        let d_a = policy.compute_delay(2, 0);
        let d_b = policy.compute_delay(2, 800);
        assert_ne!(d_a, d_b);

        // Completing sync resets failure counter and backoff.
        assert_eq!(
            fsm.apply(IdleFsmEvent::Authenticated, 0),
            IdleFsmAction::RunIncrementalSync
        );
        assert_eq!(
            fsm.apply(IdleFsmEvent::SyncCompleted { new_messages: 0 }, 0),
            IdleFsmAction::EnterIdle
        );
        assert_eq!(fsm.consecutive_failures(), 0);
        assert_eq!(fsm.last_backoff_delay(), None);
    }

    #[test]
    fn sleep_wake_and_network_transitions_interrupt_backoff_and_suspend() {
        let mut fsm = IdleStateMachine::default();
        fsm.apply(IdleFsmEvent::Start, 0);
        fsm.apply(IdleFsmEvent::Authenticated, 0);
        fsm.apply(IdleFsmEvent::SyncCompleted { new_messages: 0 }, 0);
        assert_eq!(fsm.state(), IdleFsmState::Idling);

        // OS Sleep -> Suspended
        assert_eq!(
            fsm.apply(IdleFsmEvent::SystemSleep, 0),
            IdleFsmAction::WaitSuspended
        );
        assert_eq!(fsm.state(), IdleFsmState::Suspended);

        // OS Wake -> immediate Connecting (bypassing backoff)
        assert_eq!(
            fsm.apply(IdleFsmEvent::SystemWake, 0),
            IdleFsmAction::ConnectAndAuthenticate
        );
        assert_eq!(fsm.state(), IdleFsmState::Connecting);

        // Failure puts us in BackoffWait; NetworkUp immediately reconnects
        fsm.apply(
            IdleFsmEvent::TransientFailure {
                reason: "timeout".to_owned(),
            },
            5,
        );
        assert_eq!(fsm.state(), IdleFsmState::BackoffWait);
        assert_eq!(fsm.consecutive_failures(), 1);

        assert_eq!(
            fsm.apply(IdleFsmEvent::NetworkUp, 0),
            IdleFsmAction::ConnectAndAuthenticate
        );
        assert_eq!(fsm.state(), IdleFsmState::Connecting);
        assert_eq!(fsm.consecutive_failures(), 0);
    }

    #[test]
    fn auth_expired_circuit_breaker_stops_retries_until_reauthorized() {
        let mut fsm = IdleStateMachine::default();
        fsm.apply(IdleFsmEvent::Start, 0);
        assert_eq!(
            fsm.apply(
                IdleFsmEvent::AuthExpired {
                    reason: "refresh token revoked".to_owned(),
                },
                0,
            ),
            IdleFsmAction::MarkAuthExpired {
                reason: "refresh token revoked".to_owned(),
            }
        );
        assert_eq!(fsm.state(), IdleFsmState::AuthExpired);

        // All automatic triggers are ignored while in AuthExpired.
        for evt in [
            IdleFsmEvent::Start,
            IdleFsmEvent::BackoffElapsed,
            IdleFsmEvent::SystemWake,
            IdleFsmEvent::NetworkUp,
            IdleFsmEvent::ManualSyncRequested,
            IdleFsmEvent::TransientFailure {
                reason: "ignored".to_owned(),
            },
        ] {
            assert_eq!(fsm.apply(evt, 0), IdleFsmAction::None);
            assert_eq!(fsm.state(), IdleFsmState::AuthExpired);
        }

        // Explicit user re-authorization recovers out of circuit breaker.
        assert_eq!(
            fsm.apply(IdleFsmEvent::Reauthorized, 0),
            IdleFsmAction::ConnectAndAuthenticate
        );
        assert_eq!(fsm.state(), IdleFsmState::Connecting);

        // Shutdown transitions to terminal Stopped.
        assert_eq!(fsm.apply(IdleFsmEvent::Shutdown, 0), IdleFsmAction::Stop);
        assert_eq!(fsm.state(), IdleFsmState::Stopped);
        assert_eq!(
            fsm.apply(IdleFsmEvent::Reauthorized, 0),
            IdleFsmAction::None
        );
        assert_eq!(fsm.state(), IdleFsmState::Stopped);
    }

    #[test]
    fn wall_clock_jump_detector_flags_sleep_wake_skew_and_ignores_normal_ticks()
    {
        let t0_mono = Instant::now();
        let t0_wall =
            SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let mut detector = WallClockJumpDetector::from_anchor(
            t0_mono,
            t0_wall,
            Duration::from_secs(15),
        );

        // Normal 2s tick: mono +2s, wall +2s -> no jump.
        let t1_mono = t0_mono + Duration::from_secs(2);
        let t1_wall = t0_wall + Duration::from_secs(2);
        assert_eq!(detector.check(t1_mono, t1_wall), None);

        // Sleep/wake: mono +2s, wall +3m -> skew 178s > 15s -> detected!
        let t2_mono = t1_mono + Duration::from_secs(2);
        let t2_wall = t1_wall + Duration::from_mins(3);
        let skew = detector
            .check(t2_mono, t2_wall)
            .expect("must detect wall-clock sleep/wake jump");
        assert_eq!(skew, Duration::from_secs(178));

        // Backward NTP adjustment does not falsely trigger wake.
        let t3_mono = t2_mono + Duration::from_secs(2);
        let t3_wall = t2_wall - Duration::from_secs(30);
        assert_eq!(detector.check(t3_mono, t3_wall), None);
    }
}
