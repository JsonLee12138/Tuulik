//! Periodic distillation (Daily / Weekly / Monthly) and batched approval review
//! scheduler skeleton inside `tuulik-daemon`.

use serde::{Deserialize, Serialize};
use tuulik_core::{BatchedApprovalPolicy, DistillationTier};

/// Configurable UTC/local `HH:MM` slots for the three distillation tiers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DistillationScheduleConfig {
    pub daily_hhmm: String,
    pub weekly_hhmm: String,
    pub weekly_day_of_week: u8,
    pub monthly_hhmm: String,
    pub monthly_day_of_month: u8,
}

impl Default for DistillationScheduleConfig {
    fn default() -> Self {
        Self {
            daily_hhmm: "03:00".to_owned(),
            weekly_hhmm: "04:00".to_owned(),
            weekly_day_of_week: 0, // Sunday
            monthly_hhmm: "04:30".to_owned(),
            monthly_day_of_month: 1,
        }
    }
}

/// Snapshot of wall-clock fields evaluated by [`DaemonScheduler::tick`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchedulerClock {
    pub hhmm: String,
    pub day_of_week: u8,
    pub day_of_month: u8,
    pub pending_approval_count: u32,
}

/// Scheduled jobs due on a given scheduler tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchedulerTickPlan {
    pub due_distillations: Vec<DistillationTier>,
    pub trigger_batch_approval_review: bool,
}

/// Coordinates periodic rule distillation and ADR-002 batched approval windows.
#[derive(Clone, Debug, Default)]
pub struct DaemonScheduler {
    pub distillation: DistillationScheduleConfig,
    pub approval_policy: BatchedApprovalPolicy,
}

impl DaemonScheduler {
    pub const fn new(
        distillation: DistillationScheduleConfig,
        approval_policy: BatchedApprovalPolicy,
    ) -> Self {
        Self {
            distillation,
            approval_policy,
        }
    }

    /// Evaluate which distillation tiers and approval review prompts are due.
    pub fn evaluate_tick(&self, clock: &SchedulerClock) -> SchedulerTickPlan {
        let mut due_distillations = Vec::new();
        if clock.hhmm == self.distillation.daily_hhmm {
            due_distillations.push(DistillationTier::Daily);
        }
        if clock.day_of_week == self.distillation.weekly_day_of_week
            && clock.hhmm == self.distillation.weekly_hhmm
        {
            due_distillations.push(DistillationTier::Weekly);
        }
        if clock.day_of_month == self.distillation.monthly_day_of_month
            && clock.hhmm == self.distillation.monthly_hhmm
        {
            due_distillations.push(DistillationTier::Monthly);
        }

        let trigger_batch_approval_review =
            self.approval_policy.should_trigger_batch_review(
                clock.pending_approval_count,
                &clock.hhmm,
            );

        SchedulerTickPlan {
            due_distillations,
            trigger_batch_approval_review,
        }
    }
}
