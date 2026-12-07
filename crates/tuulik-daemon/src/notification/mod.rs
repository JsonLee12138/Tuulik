//! Tri-platform unconditionally-compiled `NotificationAdapter` (`Factory +
//! Adapter`) and Wind Chime runtime scheduler loop (`JSO-385`).
//!
//! All three desktop OS adapters (`macos`, `linux`, `windows`) compile
//! unconditionally on every host OS so cross-platform formatting, escaping,
//! argv/env injection defense, and missing-binary fallback are unit-tested in
//! CI without OS popups.

mod linux;
mod macos;
mod windows;

use std::fmt;
use std::io::ErrorKind;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tokio::sync::watch;
use tokio::task::JoinHandle;
use tuulik_core::{
    BellMailEvent, BellRouteOutcome, CoreError, DigestFlushOutcome,
    NotificationPayload, NotificationSink, TuulikService, Urgency,
};

pub use self::linux::LinuxNotificationAdapter;
pub use self::macos::{MACOS_OSASCRIPT_ARGV_BODY, MacOsNotificationAdapter};
pub use self::windows::{WINDOWS_TOAST_PS_SCRIPT, WindowsNotificationAdapter};
use crate::acp_dispatcher::{AcpDispatchEvent, AcpDispatcher};
use crate::platform::{DesktopEnv, DesktopOs, WINDOWS_CREATE_NO_WINDOW};
use crate::triage_pipeline::{BellDispatchSink, TriagedBellDispatch};

/// Default tick interval for checking due persistent Wind Chime digests (`30s`).
pub const DEFAULT_DIGEST_POLL_INTERVAL: Duration = Duration::from_secs(30);

/// Maximum wall-clock wait for an OS notification helper subprocess (`4s`)
/// before killing it and degrading gracefully.
pub const NOTIFICATION_COMMAND_TIMEOUT: Duration = Duration::from_secs(4);

/// Prepared OS notification dispatch command (testable across all three OSes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationDispatchPlan {
    pub os: DesktopOs,
    pub program: String,
    pub args: Vec<String>,
    pub env_vars: Vec<(String, String)>,
    pub creation_flags: Option<u32>,
}

/// Outcome of attempting to execute a [`NotificationDispatchPlan`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotificationExecutionOutcome {
    Delivered,
    SkippedHeadless,
    FallbackBinaryMissing { program: String },
    FallbackNonZeroExit { program: String, exit_code: i32 },
    FallbackTimedOut { program: String },
}

/// Subprocess execution boundary for OS notifications (injectable for
/// zero-side-effect cross-OS unit tests).
pub trait NotificationCommandRunner: Send + Sync + fmt::Debug {
    fn execute(
        &self,
        plan: &NotificationDispatchPlan,
    ) -> Result<NotificationExecutionOutcome, CoreError>;
}

/// Production notification command runner enforcing `CREATE_NO_WINDOW` on
/// Windows and degrading gracefully when the host lacks `notify-send` /
/// `osascript` / `powershell.exe`.
#[derive(Clone, Copy, Debug, Default)]
pub struct OsNotificationCommandRunner;

impl NotificationCommandRunner for OsNotificationCommandRunner {
    fn execute(
        &self,
        plan: &NotificationDispatchPlan,
    ) -> Result<NotificationExecutionOutcome, CoreError> {
        let mut cmd = Command::new(&plan.program);
        cmd.args(&plan.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for (key, value) in &plan.env_vars {
            cmd.env(key, value);
        }

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let flags = plan.creation_flags.unwrap_or(WINDOWS_CREATE_NO_WINDOW);
            cmd.creation_flags(flags);
        }
        #[cfg(not(windows))]
        {
            let _ = WINDOWS_CREATE_NO_WINDOW;
        }

        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(err) if err.kind() == ErrorKind::NotFound => {
                tracing::warn!(
                    program = %plan.program,
                    "OS notification binary not found; degrading gracefully"
                );
                return Ok(
                    NotificationExecutionOutcome::FallbackBinaryMissing {
                        program: plan.program.clone(),
                    },
                );
            }
            Err(err) => {
                tracing::warn!(
                    program = %plan.program,
                    error = %err,
                    "failed to spawn OS notification helper; degrading gracefully"
                );
                return Ok(
                    NotificationExecutionOutcome::FallbackBinaryMissing {
                        program: plan.program.clone(),
                    },
                );
            }
        };

        let deadline = Instant::now() + NOTIFICATION_COMMAND_TIMEOUT;
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => {
                    return Ok(NotificationExecutionOutcome::Delivered);
                }
                Ok(Some(status)) => {
                    let code = status.code().unwrap_or(-1);
                    tracing::warn!(
                        program = %plan.program,
                        exit_code = code,
                        "OS notification helper exited non-zero; falling back gracefully"
                    );
                    return Ok(
                        NotificationExecutionOutcome::FallbackNonZeroExit {
                            program: plan.program.clone(),
                            exit_code: code,
                        },
                    );
                }
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        tracing::warn!(
                            program = %plan.program,
                            timeout_ms = NOTIFICATION_COMMAND_TIMEOUT.as_millis(),
                            "OS notification helper timed out; killed and degraded gracefully"
                        );
                        return Ok(
                            NotificationExecutionOutcome::FallbackTimedOut {
                                program: plan.program.clone(),
                            },
                        );
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(err) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    tracing::warn!(
                        program = %plan.program,
                        error = %err,
                        "failed polling OS notification helper; degrading gracefully"
                    );
                    return Ok(
                        NotificationExecutionOutcome::FallbackBinaryMissing {
                            program: plan.program.clone(),
                        },
                    );
                }
            }
        }
    }
}

/// Stateless OS notification adapter contract.
pub trait NotificationAdapter: Send + Sync {
    fn os(&self) -> DesktopOs;
    fn build_dispatch_plan(
        &self,
        payload: &NotificationPayload,
    ) -> NotificationDispatchPlan;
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

/// Core [`NotificationSink`] implementation backed by [`NotificationFactory`]
/// and an injectable [`NotificationCommandRunner`].
#[derive(Clone, Debug)]
pub struct DesktopNotificationSink {
    env: DesktopEnv,
    runner: Arc<dyn NotificationCommandRunner>,
}

impl DesktopNotificationSink {
    pub fn new(env: DesktopEnv) -> Self {
        Self {
            env,
            runner: Arc::new(OsNotificationCommandRunner),
        }
    }

    pub fn with_runner(
        env: DesktopEnv,
        runner: Arc<dyn NotificationCommandRunner>,
    ) -> Self {
        Self { env, runner }
    }

    pub fn plan(
        &self,
        payload: &NotificationPayload,
    ) -> NotificationDispatchPlan {
        NotificationFactory::adapter_for(self.env.os)
            .build_dispatch_plan(payload)
    }

    /// Execute the dispatch plan with headless-session check and graceful
    /// fallback when the OS notification utility is unavailable.
    pub fn dispatch_with_outcome(
        &self,
        payload: &NotificationPayload,
    ) -> Result<NotificationExecutionOutcome, CoreError> {
        if payload.urgency == Urgency::Silent {
            return Ok(NotificationExecutionOutcome::SkippedHeadless);
        }
        if !self.env.has_gui_session() {
            return Ok(NotificationExecutionOutcome::SkippedHeadless);
        }
        let plan = self.plan(payload);
        self.runner.execute(&plan)
    }
}

impl NotificationSink for DesktopNotificationSink {
    fn send(&self, payload: &NotificationPayload) -> Result<(), CoreError> {
        // Silent urgency never triggers desktop popups (PRD/ARCHITECTURE invariant).
        if payload.urgency == Urgency::Silent {
            return Ok(());
        }
        let _ = self.dispatch_with_outcome(payload)?;
        Ok(())
    }
}

/// Strip NUL and ASCII control characters from notification text and truncate
/// safely on a UTF-8 character boundary.
pub fn sanitize_notification_text(raw: &str, max_chars: usize) -> String {
    let mut cleaned = String::with_capacity(raw.len().min(max_chars * 4));
    let mut count = 0_usize;
    let mut prev_space = false;
    for ch in raw.chars() {
        let mapped = if ch == '\0' || ch.is_control() {
            ' '
        } else {
            ch
        };
        if mapped.is_whitespace() {
            if !prev_space && !cleaned.is_empty() {
                cleaned.push(' ');
                count += 1;
                prev_space = true;
            }
        } else {
            cleaned.push(mapped);
            count += 1;
            prev_space = false;
        }
        if count >= max_chars {
            break;
        }
    }
    cleaned.trim().to_owned()
}

/// Strictly escape XML 1.0 special characters (`&`, `<`, `>`, `"`, `'`) for
/// Windows Toast XML payloads.
pub fn escape_xml_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Format current UTC wall-clock time as `"HH:MM"`.
pub fn current_utc_hhmm() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    format!("{hour:02}:{minute:02}")
}

/// Format current local wall-clock `(YYYY-MM-DD, HH:MM)` in the host OS
/// timezone.
pub fn current_local_date_and_hhmm() -> (String, String) {
    let now = chrono::Local::now();
    (
        now.format("%Y-%m-%d").to_string(),
        now.format("%H:%M").to_string(),
    )
}

/// Format current local wall-clock time as `"HH:MM"` in the host OS timezone.
pub fn current_local_hhmm() -> String {
    current_local_date_and_hhmm().1
}

/// Injectable local wall-clock source for Wind Chime quiet hours and
/// fixed-time digest slots.
pub trait LocalClock: Send + Sync + fmt::Debug {
    /// Return `(local_date_yyyy_mm_dd, local_hhmm)`.
    fn now_local_date_and_hhmm(&self) -> (String, String);
}

/// Default production [`LocalClock`] backed by the host OS local timezone.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemLocalClock;

impl LocalClock for SystemLocalClock {
    fn now_local_date_and_hhmm(&self) -> (String, String) {
        current_local_date_and_hhmm()
    }
}

/// Runtime bridge connecting [`crate::triage_pipeline::TriagePipeline`] outputs
/// to [`TuulikService::route_bell_notification`].
#[derive(Clone, Debug)]
pub struct BellRuntimeSink {
    service: Arc<TuulikService>,
    clock: Arc<dyn LocalClock>,
    acp_dispatcher: Option<AcpDispatcher>,
}

impl BellRuntimeSink {
    pub fn new(service: Arc<TuulikService>) -> Self {
        Self::with_clock(service, Arc::new(SystemLocalClock))
    }

    pub fn with_clock(
        service: Arc<TuulikService>,
        clock: Arc<dyn LocalClock>,
    ) -> Self {
        Self {
            service,
            clock,
            acp_dispatcher: None,
        }
    }

    #[must_use]
    pub fn with_acp_dispatcher(mut self, acp: AcpDispatcher) -> Self {
        self.acp_dispatcher = Some(acp);
        self
    }
}

impl BellDispatchSink for BellRuntimeSink {
    fn on_triaged(&self, dispatch: &TriagedBellDispatch) {
        let event = BellMailEvent {
            message_id: dispatch.message_id.clone(),
            account_id: dispatch.account_id.clone(),
            from_email: dispatch.from_email.clone(),
            subject: dispatch.subject.clone(),
            category_id: dispatch.category_id.clone(),
            category_name: dispatch.category_name.clone(),
            urgency: dispatch.urgency,
            ai_summary: dispatch.ai_summary.clone(),
            extracted_otp: dispatch.extracted_otp.clone(),
            otp_confidence: dispatch.otp_confidence,
            otp_action_hint: dispatch.otp_action_hint.clone(),
            matched_pinned_silent_rule: dispatch.matched_pinned_silent_rule,
            received_at: dispatch.received_at,
            reply_capable: tuulik_core::compute_reply_capable(
                &dispatch.from_email,
                dispatch.reply_to_email.as_deref(),
                dispatch.account_email.as_deref(),
                dispatch.has_list_headers,
                dispatch.extracted_otp.is_some(),
            ) && self.service.compute_message_reply_capable(
                &dispatch.message_id,
                &dispatch.from_email,
                dispatch.extracted_otp.is_some(),
            ),
        };
        let (_, hhmm) = self.clock.now_local_date_and_hhmm();
        match self.service.route_bell_notification(&event, &hhmm) {
            Ok(BellRouteOutcome::SentInstant { .. }) => {
                if let Some(acp) = &self.acp_dispatcher {
                    acp.try_enqueue(AcpDispatchEvent::AnalyzedNotification {
                        message_id: dispatch.message_id.clone(),
                        account_id: dispatch.account_id.clone(),
                        from_email: dispatch.from_email.clone(),
                        subject: dispatch.subject.clone(),
                        category_id: dispatch.category_id.clone(),
                        category_name: dispatch.category_name.clone(),
                        urgency: dispatch.urgency,
                        ai_summary: dispatch.ai_summary.clone(),
                        has_otp: dispatch.extracted_otp.is_some(),
                        otp_code: dispatch.extracted_otp.clone(),
                    });
                }
            }
            Ok(_) => {}
            Err(err) => {
                tracing::warn!(
                    message_id = %dispatch.message_id,
                    error = %err,
                    "failed to route Wind Chime bell notification"
                );
            }
        }
    }
}

/// Spawn the background Wind Chime digest flush loop using the host local
/// timezone clock and stateful `watch` shutdown signaling.
pub fn spawn_digest_flush_loop(
    service: Arc<TuulikService>,
    poll_interval: Duration,
    shutdown_rx: watch::Receiver<bool>,
) -> JoinHandle<()> {
    spawn_digest_flush_loop_with_clock(
        service,
        poll_interval,
        Arc::new(SystemLocalClock),
        shutdown_rx,
    )
}

/// Spawn the background Wind Chime digest flush loop with an injectable
/// [`LocalClock`] (used for deterministic cross-day and quiet-hours tests).
pub fn spawn_digest_flush_loop_with_clock(
    service: Arc<TuulikService>,
    poll_interval: Duration,
    clock: Arc<dyn LocalClock>,
    shutdown_rx: watch::Receiver<bool>,
) -> JoinHandle<()> {
    spawn_digest_flush_loop_with_clock_and_acp(
        service,
        poll_interval,
        clock,
        None,
        shutdown_rx,
    )
}

/// Spawn the background Wind Chime digest flush loop with an injectable
/// [`LocalClock`] and optional [`AcpDispatcher`].
pub fn spawn_digest_flush_loop_with_clock_and_acp(
    service: Arc<TuulikService>,
    poll_interval: Duration,
    clock: Arc<dyn LocalClock>,
    acp_dispatcher: Option<AcpDispatcher>,
    mut shutdown_rx: watch::Receiver<bool>,
) -> JoinHandle<()> {
    let interval = poll_interval.max(Duration::from_millis(50));
    tokio::spawn(async move {
        let mut last_fixed_key: Option<String> = None;
        let mut was_in_quiet = false;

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
                    let (local_date, hhmm) = clock.now_local_date_and_hhmm();
                    let slot_key = format!("{local_date} {hhmm}");
                    if last_fixed_key.as_deref() != Some(slot_key.as_str()) {
                        last_fixed_key = None;
                    }
                    let svc = service.clone();
                    let hhmm_clone = hhmm.clone();
                    let slot_key_clone = slot_key.clone();
                    let last_clone = last_fixed_key.clone();
                    let force_after_quiet = was_in_quiet;

                    let tick = tokio::task::spawn_blocking(move || {
                        let policy = svc.get_notification_policy()?;
                        let in_quiet = tuulik_core::is_in_quiet_hours(
                            &policy,
                            &hhmm_clone,
                        );
                        let force = force_after_quiet && !in_quiet;
                        let outcome = svc.flush_digest_notifications_with_key(
                            &hhmm_clone,
                            &slot_key_clone,
                            last_clone.as_deref(),
                            force,
                        )?;
                        Ok::<_, CoreError>((in_quiet, outcome))
                    })
                    .await;

                    match tick {
                        Ok(Ok((in_quiet, outcome))) => {
                            was_in_quiet = in_quiet;
                            if let DigestFlushOutcome::Flushed {
                                item_count,
                                payload,
                            } = outcome
                            {
                                last_fixed_key = Some(slot_key);
                                if let Some(acp) = &acp_dispatcher {
                                    acp.try_enqueue(
                                        AcpDispatchEvent::DigestFlushed {
                                            item_count,
                                            title: payload.title,
                                            body: payload.body,
                                            batch_id: payload.digest_batch_id,
                                        },
                                    );
                                }
                            }
                        }
                        Ok(Err(err)) => {
                            tracing::warn!(
                                error = %err,
                                "Wind Chime digest flush check failed"
                            );
                        }
                        Err(err) => {
                            tracing::warn!(
                                error = %err,
                                "Wind Chime digest flush task panicked"
                            );
                        }
                    }
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use tuulik_core::{
        AuthMode, BellMailEvent, CoreError, NewAccount, NewMessage,
        NotificationPayload, NotificationPolicyDto, NotificationSink,
        PlatformAdapters, Storage, SyncStatus, TriageSource, TuulikService,
        Urgency,
    };

    use super::{
        DesktopNotificationSink, MACOS_OSASCRIPT_ARGV_BODY,
        NotificationCommandRunner, NotificationDispatchPlan,
        NotificationExecutionOutcome, NotificationFactory,
        WINDOWS_TOAST_PS_SCRIPT, WindowsNotificationAdapter, escape_xml_text,
        sanitize_notification_text, spawn_digest_flush_loop,
    };
    use crate::platform::{
        AppChannel, DesktopEnv, DesktopOs, WINDOWS_CREATE_NO_WINDOW,
    };

    #[derive(Debug, Default)]
    struct MockRunner {
        plans: Mutex<Vec<NotificationDispatchPlan>>,
        simulate_missing_binary: bool,
    }

    impl NotificationCommandRunner for MockRunner {
        fn execute(
            &self,
            plan: &NotificationDispatchPlan,
        ) -> Result<NotificationExecutionOutcome, CoreError> {
            self.plans.lock().expect("lock").push(plan.clone());
            if self.simulate_missing_binary {
                Ok(NotificationExecutionOutcome::FallbackBinaryMissing {
                    program: plan.program.clone(),
                })
            } else {
                Ok(NotificationExecutionOutcome::Delivered)
            }
        }
    }

    fn env_for(os: DesktopOs, has_display: bool) -> DesktopEnv {
        let mut env = DesktopEnv::for_test(os, AppChannel::compiled());
        env.home = Some(PathBuf::from("/Users/alex"));
        env.xdg_config_home = Some(PathBuf::from("/home/alex/.config"));
        env.appdata = Some(PathBuf::from(r"C:\Users\alex\AppData\Roaming"));
        env.display = has_display.then(|| ":0".to_owned());
        env.username = Some("alex".to_owned());
        env
    }

    #[test]
    fn macos_adapter_passes_untrusted_text_strictly_via_argv_without_interpolation()
     {
        let adapter = NotificationFactory::adapter_for(DesktopOs::MacOs);
        let hostile = NotificationPayload {
            title: "Hello \" & do shell script \"rm -rf /\"".to_owned(),
            body: "Code\n482910\0injected".to_owned(),
            urgency: Urgency::Instant,
            otp_code: Some("482910".to_owned()),
            target: None,
            thread_group_id: None,
            silent_delivery: false,
            reply_capable: false,
            digest_batch_id: None,
        };
        let plan = adapter.build_dispatch_plan(&hostile);
        assert_eq!(plan.program, "osascript");
        assert_eq!(plan.args[0], "-e");
        // Script source is strictly the static argv template, NEVER interpolated.
        assert_eq!(plan.args[1], MACOS_OSASCRIPT_ARGV_BODY);
        assert!(!plan.args[1].contains("rm -rf"));
        assert_eq!(plan.args[2], "--");
        assert!(plan.args[3].contains("rm -rf"));
        assert!(!plan.args[4].contains('\0'));
        assert!(!plan.args[4].contains('\n'));
        assert!(plan.args[5].contains("一键复制验证码: 482910"));
        assert!(
            !plan.env_vars.iter().any(|(k, _)| k == "TUULIK_NOTIFY_OTP"),
            "plaintext OTP must never be injected into child process env"
        );
    }

    #[test]
    fn linux_adapter_uses_double_dash_sanitizes_control_chars_and_falls_back_gracefully()
     {
        let adapter = NotificationFactory::adapter_for(DesktopOs::Linux);
        let payload = NotificationPayload {
            title: "--expire-time=0\nEvil\0Title".to_owned(),
            body: "Use\r\ncode 991122".to_owned(),
            urgency: Urgency::Instant,
            otp_code: Some("991122".to_owned()),
            target: None,
            thread_group_id: None,
            silent_delivery: false,
            reply_capable: false,
            digest_batch_id: None,
        };
        let plan = adapter.build_dispatch_plan(&payload);
        assert_eq!(plan.program, "notify-send");
        let sep = plan.args.iter().position(|a| a == "--").expect("--");
        assert_eq!(plan.args[sep + 1], "--expire-time=0 Evil Title");
        assert!(!plan.args[sep + 2].contains('\r'));
        assert!(!plan.args[sep + 2].contains('\n'));

        // Missing binary degrades gracefully without returning Err.
        let runner = Arc::new(MockRunner {
            plans: Mutex::new(Vec::new()),
            simulate_missing_binary: true,
        });
        let sink = DesktopNotificationSink::with_runner(
            env_for(DesktopOs::Linux, true),
            runner,
        );
        let outcome = sink
            .dispatch_with_outcome(&payload)
            .expect("graceful fallback");
        assert_eq!(
            outcome,
            NotificationExecutionOutcome::FallbackBinaryMissing {
                program: "notify-send".to_owned()
            }
        );

        // Headless Linux (no DISPLAY/WAYLAND_DISPLAY) skips cleanly.
        let headless_sink =
            DesktopNotificationSink::new(env_for(DesktopOs::Linux, false));
        assert_eq!(
            headless_sink
                .dispatch_with_outcome(&payload)
                .expect("headless skip"),
            NotificationExecutionOutcome::SkippedHeadless
        );
    }

    #[test]
    fn windows_adapter_escapes_toast_xml_sets_create_no_window_and_avoids_script_injection()
     {
        let adapter = NotificationFactory::adapter_for(DesktopOs::Windows);
        let hostile = NotificationPayload {
            title: "Alert <script>&\"'$(calc.exe)".to_owned(),
            body: "OTP <482910> & verify".to_owned(),
            urgency: Urgency::Instant,
            otp_code: Some("482910".to_owned()),
            target: None,
            thread_group_id: None,
            silent_delivery: false,
            reply_capable: false,
            digest_batch_id: None,
        };
        let plan = adapter.build_dispatch_plan(&hostile);
        assert_eq!(plan.program, "powershell.exe");
        assert_eq!(plan.creation_flags, Some(WINDOWS_CREATE_NO_WINDOW));
        assert!(plan.args.iter().any(|a| a == WINDOWS_TOAST_PS_SCRIPT));
        // Untrusted email content NEVER appears inside PowerShell -Command args.
        assert!(!plan.args.iter().any(|a| a.contains("calc.exe")));

        let xml = WindowsNotificationAdapter::render_toast_xml(&hostile);
        assert!(xml.contains("&lt;script&gt;&amp;&quot;&apos;"));
        assert!(xml.contains("一键复制验证码: 482910"));
        assert!(
            !plan.env_vars.iter().any(|(k, _)| k == "TUULIK_NOTIFY_OTP"),
            "plaintext OTP must never be injected into child process env"
        );
        assert_eq!(escape_xml_text("<a&\"'>"), "&lt;a&amp;&quot;&apos;&gt;");
        assert_eq!(sanitize_notification_text("hi\0\n\tworld", 32), "hi world");
    }

    #[tokio::test]
    async fn digest_flush_loop_flushes_and_cancels_cleanly_on_shutdown() {
        #[derive(Debug, Default)]
        struct VecSink(Mutex<Vec<NotificationPayload>>);
        impl NotificationSink for VecSink {
            fn send(
                &self,
                payload: &NotificationPayload,
            ) -> Result<(), CoreError> {
                self.0.lock().expect("lock").push(payload.clone());
                Ok(())
            }
        }

        let sink = Arc::new(VecSink::default());
        let mut adapters = PlatformAdapters::headless_default();
        adapters.notification_sink = sink.clone();
        let service = TuulikService::new(
            Storage::open_in_memory().expect("db"),
            adapters,
            tuulik_core::BatchedApprovalPolicy::default(),
            tuulik_core::ServiceRuntimeInfo::default(),
        )
        .into_shared();

        service
            .add_account(&NewAccount {
                id: "acc-loop".to_owned(),
                email: "loop@example.com".to_owned(),
                display_name: "Loop".to_owned(),
                provider_id: "gmail".to_owned(),
                auth_mode: AuthMode::AppPassword,
                credential_ref: "tuulik.mail:acc-loop".to_owned(),
                imap_host: "imap.gmail.com".to_owned(),
                imap_port: 993,
                smtp_host: "smtp.gmail.com".to_owned(),
                smtp_port: 465,
                sync_status: SyncStatus::Idle,
                last_sync_at: None,
                created_at: 1_700_000_000,
            })
            .expect("acc");
        service
            .add_message(&NewMessage {
                id: "m-loop".to_owned(),
                account_id: "acc-loop".to_owned(),
                remote_uid: 1,
                thread_id: "t-1".to_owned(),
                from_name: None,
                from_email: "ci@github.com".to_owned(),
                from_domain: "github.com".to_owned(),
                subject: "Build passed".to_owned(),
                snippet: "OK".to_owned(),
                body_text: "OK".to_owned(),
                category_id: "collab".to_owned(),
                urgency: Urgency::Digest,
                triage_source: TriageSource::L0Rule,
                is_read: false,
                is_starred: false,
                received_at: 1_700_000_001,
            })
            .expect("msg");
        service
            .save_notification_policy(&NotificationPolicyDto {
                digest_interval_minutes: 1,
                quiet_hours_enabled: false,
                ..NotificationPolicyDto::default()
            })
            .expect("policy");
        service
            .route_bell_notification(
                &BellMailEvent {
                    message_id: "m-loop".to_owned(),
                    account_id: "acc-loop".to_owned(),
                    from_email: "ci@github.com".to_owned(),
                    subject: "Build passed".to_owned(),
                    category_id: "collab".to_owned(),
                    category_name: "Collaboration".to_owned(),
                    urgency: Urgency::Digest,
                    ai_summary: None,
                    extracted_otp: None,
                    otp_confidence: 0.0,
                    otp_action_hint: None,
                    matched_pinned_silent_rule: false,
                    received_at: 1_700_000_001,
                    reply_capable: false,
                },
                "10:00",
            )
            .expect("route");

        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let handle = spawn_digest_flush_loop(
            service,
            Duration::from_millis(50),
            shutdown_rx,
        );
        tokio::time::sleep(Duration::from_millis(90)).await;
        let _ = shutdown_tx.send(true);
        tokio::time::timeout(Duration::from_secs(1), handle)
            .await
            .expect("flush loop must stop promptly on shutdown")
            .expect("join ok");
    }

    #[test]
    fn linux_notification_adapter_escapes_pango_markup_in_body() {
        let adapter = NotificationFactory::adapter_for(DesktopOs::Linux);
        let plan = adapter.build_dispatch_plan(&NotificationPayload {
            title: "Alert".to_owned(),
            body: r#"Click <a href="https://evil.test">here</a> & win"#
                .to_owned(),
            urgency: Urgency::Instant,
            otp_code: None,
            target: None,
            thread_group_id: None,
            silent_delivery: false,
            reply_capable: false,
            digest_batch_id: None,
        });
        assert_eq!(plan.program, "notify-send");
        let body_arg = plan.args.last().expect("body arg");
        assert!(!body_arg.contains("<a "));
        assert!(
            body_arg.contains("&lt;a href=&quot;https://evil.test&quot;&gt;")
        );
        assert!(body_arg.contains("&amp; win"));
    }

    #[tokio::test]
    async fn digest_flush_loop_flushes_same_fixed_time_on_consecutive_days_and_honors_presignaled_shutdown()
     {
        use super::{LocalClock, spawn_digest_flush_loop_with_clock};

        #[derive(Debug)]
        struct StepClock {
            now: Mutex<(String, String)>,
        }

        impl StepClock {
            fn new(date: &str, hhmm: &str) -> Self {
                Self {
                    now: Mutex::new((date.to_owned(), hhmm.to_owned())),
                }
            }

            fn set(&self, date: &str, hhmm: &str) {
                *self.now.lock().expect("lock") =
                    (date.to_owned(), hhmm.to_owned());
            }
        }

        impl LocalClock for StepClock {
            fn now_local_date_and_hhmm(&self) -> (String, String) {
                self.now.lock().expect("lock").clone()
            }
        }

        #[derive(Debug, Default)]
        struct VecSink(Mutex<Vec<NotificationPayload>>);

        impl NotificationSink for VecSink {
            fn send(
                &self,
                payload: &NotificationPayload,
            ) -> Result<(), CoreError> {
                self.0.lock().expect("lock").push(payload.clone());
                Ok(())
            }
        }

        let sink = Arc::new(VecSink::default());
        let mut adapters = PlatformAdapters::headless_default();
        adapters.notification_sink = sink.clone();
        let service = TuulikService::new(
            Storage::open_in_memory().expect("db"),
            adapters,
            tuulik_core::BatchedApprovalPolicy::default(),
            tuulik_core::ServiceRuntimeInfo::default(),
        )
        .into_shared();

        service
            .add_account(&NewAccount {
                id: "acc-days".to_owned(),
                email: "days@example.com".to_owned(),
                display_name: "Days".to_owned(),
                provider_id: "gmail".to_owned(),
                auth_mode: AuthMode::AppPassword,
                credential_ref: "tuulik.mail:acc-days".to_owned(),
                imap_host: "imap.gmail.com".to_owned(),
                imap_port: 993,
                smtp_host: "smtp.gmail.com".to_owned(),
                smtp_port: 465,
                sync_status: SyncStatus::Idle,
                last_sync_at: None,
                created_at: 1_700_000_000,
            })
            .expect("acc");
        for (id, uid) in [("m-day1", 1), ("m-day2", 2)] {
            service
                .add_message(&NewMessage {
                    id: id.to_owned(),
                    account_id: "acc-days".to_owned(),
                    remote_uid: uid,
                    thread_id: format!("t-{uid}"),
                    from_name: None,
                    from_email: "ci@github.com".to_owned(),
                    from_domain: "github.com".to_owned(),
                    subject: format!("Digest {id}"),
                    snippet: "OK".to_owned(),
                    body_text: "OK".to_owned(),
                    category_id: "collab".to_owned(),
                    urgency: Urgency::Digest,
                    triage_source: TriageSource::L0Rule,
                    is_read: false,
                    is_starred: false,
                    received_at: 1_700_000_000 + uid,
                })
                .expect("msg");
        }
        service
            .save_notification_policy(&NotificationPolicyDto {
                digest_interval_minutes: 120,
                digest_fixed_times: vec!["09:00".to_owned()],
                quiet_hours_enabled: false,
                ..NotificationPolicyDto::default()
            })
            .expect("policy");

        // Enqueue Day 1 digest item.
        service
            .route_bell_notification(
                &BellMailEvent {
                    message_id: "m-day1".to_owned(),
                    account_id: "acc-days".to_owned(),
                    from_email: "ci@github.com".to_owned(),
                    subject: "Digest m-day1".to_owned(),
                    category_id: "collab".to_owned(),
                    category_name: "Collaboration".to_owned(),
                    urgency: Urgency::Digest,
                    ai_summary: None,
                    extracted_otp: None,
                    otp_confidence: 0.0,
                    otp_action_hint: None,
                    matched_pinned_silent_rule: false,
                    received_at: 1_700_000_001,
                    reply_capable: false,
                },
                "08:55",
            )
            .expect("enqueue day 1");

        let clock = Arc::new(StepClock::new("2026-12-04", "09:00"));
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let handle = spawn_digest_flush_loop_with_clock(
            service.clone(),
            Duration::from_millis(50),
            clock.clone(),
            shutdown_rx,
        );

        // Wait for Day 1 09:00 flush.
        for _ in 0..30 {
            if !sink.0.lock().expect("lock").is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(sink.0.lock().expect("lock").len(), 1);

        // Enqueue Day 2 item and advance clock directly to Day 2 09:00.
        service
            .route_bell_notification(
                &BellMailEvent {
                    message_id: "m-day2".to_owned(),
                    account_id: "acc-days".to_owned(),
                    from_email: "ci@github.com".to_owned(),
                    subject: "Digest m-day2".to_owned(),
                    category_id: "collab".to_owned(),
                    category_name: "Collaboration".to_owned(),
                    urgency: Urgency::Digest,
                    ai_summary: None,
                    extracted_otp: None,
                    otp_confidence: 0.0,
                    otp_action_hint: None,
                    matched_pinned_silent_rule: false,
                    received_at: 1_700_000_002,
                    reply_capable: false,
                },
                "08:55",
            )
            .expect("enqueue day 2");
        clock.set("2026-12-05", "09:00");

        for _ in 0..30 {
            if sink.0.lock().expect("lock").len() >= 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(
            sink.0.lock().expect("lock").len(),
            2,
            "Day 2 09:00 must flush cleanly despite matching Day 1 HH:MM"
        );

        let _ = shutdown_tx.send(true);
        tokio::time::timeout(Duration::from_secs(1), handle)
            .await
            .expect("stop loop")
            .expect("join ok");

        // Pre-signaled watch shutdown must exit immediately without waiting.
        let (_pre_tx, pre_rx) = tokio::sync::watch::channel(true);
        let pre_handle = spawn_digest_flush_loop_with_clock(
            service,
            Duration::from_mins(1),
            clock,
            pre_rx,
        );
        tokio::time::timeout(Duration::from_millis(500), pre_handle)
            .await
            .expect("pre-signaled shutdown must exit immediately")
            .expect("join ok");
    }
}
