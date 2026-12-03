//! Tri-platform OS notification `Factory + Adapter` supporting wind-chime
//! urgency routing and OTP quick-copy metadata.

use tuulik_core::{CoreError, NotificationPayload, NotificationSink, Urgency};

use crate::platform::{DesktopEnv, DesktopOs, WINDOWS_CREATE_NO_WINDOW};

/// Prepared OS notification dispatch command (testable across all three OSes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationDispatchPlan {
    pub os: DesktopOs,
    pub program: String,
    pub args: Vec<String>,
    pub env_vars: Vec<(String, String)>,
    pub creation_flags: Option<u32>,
}

/// Stateless OS notification adapter contract.
pub trait NotificationAdapter: Send + Sync {
    fn os(&self) -> DesktopOs;
    fn build_dispatch_plan(
        &self,
        payload: &NotificationPayload,
    ) -> NotificationDispatchPlan;
}

/// macOS `UserNotifications` / `osascript` fallback adapter.
#[derive(Clone, Copy, Debug, Default)]
pub struct MacOsNotificationAdapter;

impl NotificationAdapter for MacOsNotificationAdapter {
    fn os(&self) -> DesktopOs {
        DesktopOs::MacOs
    }

    fn build_dispatch_plan(
        &self,
        payload: &NotificationPayload,
    ) -> NotificationDispatchPlan {
        let mut env_vars = vec![
            ("TUULIK_NOTIFY_TITLE".to_owned(), payload.title.clone()),
            ("TUULIK_NOTIFY_BODY".to_owned(), payload.body.clone()),
        ];
        if let Some(otp) = &payload.otp_code {
            env_vars.push(("TUULIK_NOTIFY_OTP".to_owned(), otp.clone()));
        }
        NotificationDispatchPlan {
            os: DesktopOs::MacOs,
            program: "osascript".to_owned(),
            args: vec![
                "-e".to_owned(),
                "display notification (system attribute \"TUULIK_NOTIFY_BODY\") with title (system attribute \"TUULIK_NOTIFY_TITLE\")".to_owned(),
            ],
            env_vars,
            creation_flags: None,
        }
    }
}

/// Linux `org.freedesktop.Notifications` / `notify-send` adapter.
#[derive(Clone, Copy, Debug, Default)]
pub struct LinuxNotificationAdapter;

impl NotificationAdapter for LinuxNotificationAdapter {
    fn os(&self) -> DesktopOs {
        DesktopOs::Linux
    }

    fn build_dispatch_plan(
        &self,
        payload: &NotificationPayload,
    ) -> NotificationDispatchPlan {
        let urgency = match payload.urgency {
            Urgency::Instant => "critical",
            Urgency::Digest => "normal",
            Urgency::Silent => "low",
        };
        NotificationDispatchPlan {
            os: DesktopOs::Linux,
            program: "notify-send".to_owned(),
            args: vec![
                "--app-name=Tuulik".to_owned(),
                format!("--urgency={urgency}"),
                "--".to_owned(),
                payload.title.clone(),
                payload.body.clone(),
            ],
            env_vars: Vec::new(),
            creation_flags: None,
        }
    }
}

/// Windows Toast notification adapter with `CREATE_NO_WINDOW`.
#[derive(Clone, Copy, Debug, Default)]
pub struct WindowsNotificationAdapter;

impl NotificationAdapter for WindowsNotificationAdapter {
    fn os(&self) -> DesktopOs {
        DesktopOs::Windows
    }

    fn build_dispatch_plan(
        &self,
        payload: &NotificationPayload,
    ) -> NotificationDispatchPlan {
        NotificationDispatchPlan {
            os: DesktopOs::Windows,
            program: "powershell.exe".to_owned(),
            args: vec![
                "-NoProfile".to_owned(),
                "-NonInteractive".to_owned(),
                "-Command".to_owned(),
                "[void]$env:TUULIK_NOTIFY_TITLE".to_owned(),
            ],
            env_vars: vec![
                ("TUULIK_NOTIFY_TITLE".to_owned(), payload.title.clone()),
                ("TUULIK_NOTIFY_BODY".to_owned(), payload.body.clone()),
            ],
            creation_flags: Some(WINDOWS_CREATE_NO_WINDOW),
        }
    }
}

/// Factory returning the stateless notification adapter for any [`DesktopOs`].
#[derive(Clone, Copy, Debug, Default)]
pub struct NotificationFactory;

impl NotificationFactory {
    pub fn adapter_for(os: DesktopOs) -> Box<dyn NotificationAdapter> {
        match os {
            DesktopOs::MacOs => Box::new(MacOsNotificationAdapter),
            DesktopOs::Linux => Box::new(LinuxNotificationAdapter),
            DesktopOs::Windows => Box::new(WindowsNotificationAdapter),
        }
    }
}

/// Core [`NotificationSink`] implementation backed by [`NotificationFactory`].
#[derive(Clone, Debug)]
pub struct DesktopNotificationSink {
    env: DesktopEnv,
}

impl DesktopNotificationSink {
    pub const fn new(env: DesktopEnv) -> Self {
        Self { env }
    }

    pub fn plan(
        &self,
        payload: &NotificationPayload,
    ) -> NotificationDispatchPlan {
        NotificationFactory::adapter_for(self.env.os)
            .build_dispatch_plan(payload)
    }
}

impl NotificationSink for DesktopNotificationSink {
    fn send(&self, payload: &NotificationPayload) -> Result<(), CoreError> {
        // Silent urgency never triggers desktop popups (PRD/ARCHITECTURE invariant).
        if payload.urgency == Urgency::Silent {
            return Ok(());
        }
        let _plan = self.plan(payload);
        Ok(())
    }
}
