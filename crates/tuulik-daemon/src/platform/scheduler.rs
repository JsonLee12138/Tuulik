//! Desktop [`BackgroundScheduler`] adapter tracking registered daemon timers.

use std::collections::BTreeMap;
use std::sync::Mutex;

use tuulik_core::{BackgroundScheduler, CoreError, ScheduledTask};

/// Thread-safe in-process task registry backing [`BackgroundScheduler`].
#[derive(Debug, Default)]
pub struct DesktopBackgroundScheduler {
    tasks: Mutex<BTreeMap<String, ScheduledTask>>,
}

impl DesktopBackgroundScheduler {
    pub fn list_tasks(&self) -> Result<Vec<ScheduledTask>, CoreError> {
        let guard = self.tasks.lock().map_err(|_| CoreError::LockPoisoned)?;
        Ok(guard.values().cloned().collect())
    }
}

impl BackgroundScheduler for DesktopBackgroundScheduler {
    fn schedule(&self, task: &ScheduledTask) -> Result<(), CoreError> {
        self.tasks
            .lock()
            .map_err(|_| CoreError::LockPoisoned)?
            .insert(task.task_id.clone(), task.clone());
        Ok(())
    }

    fn cancel(&self, task_id: &str) -> Result<(), CoreError> {
        self.tasks
            .lock()
            .map_err(|_| CoreError::LockPoisoned)?
            .remove(task_id);
        Ok(())
    }
}
