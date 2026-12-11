//! Tri-platform OS native authentication `Factory + Adapter` (Touch ID /
//! zenity-kdialog-pkexec / Windows Hello-WinForms) aligned with Ruum's
//! fail-closed `auth.rs`.

use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tuulik_core::{CoreError, OsAuthChallenge, OsAuthVerifier};

use crate::platform::{DesktopEnv, DesktopOs, WINDOWS_CREATE_NO_WINDOW};

/// Maximum time an interactive OS authentication dialog is allowed to block
/// before failing closed.
pub const DEFAULT_OS_AUTH_TIMEOUT: Duration = Duration::from_mins(2);

/// Maximum character length allowed for sanitized OS auth environment strings.
pub const MAX_AUTH_ENV_CHARS: usize = 512;

/// Absolute path to macOS `osascript` binary.
pub const MACOS_OSASCRIPT_PATH: &str = "/usr/bin/osascript";

/// Absolute path to POSIX `/bin/sh` binary for Linux GUI auth dispatch.
pub const LINUX_SH_PATH: &str = "/bin/sh";

const MACOS_LACONTEXT_SCRIPT: &str = "\
ObjC.import('Foundation');\
ObjC.import('LocalAuthentication');\
ObjC.import('stdlib');\
const env = $.NSProcessInfo.processInfo.environment;\
const reason = ObjC.unwrap(env.objectForKey('TUULIK_AUTH_REASON')) || 'Approve Tuulik high-risk action';\
const ctx = $.LAContext.alloc.init;\
if (!ctx.canEvaluatePolicyError(2, null)) { $.exit(1); }\
let done = false; let ok = false;\
ctx.evaluatePolicyLocalizedReasonReply(2, reason, function(success, _err) { ok = Boolean(success); done = true; });\
while (!done) { $.NSRunLoop.currentRunLoop.runUntilDate($.NSDate.dateWithTimeIntervalSinceNow(0.05)); }\
$.exit(ok ? 0 : 1);";

const LINUX_AUTH_SCRIPT: &str = "\
if [ -z \"${DISPLAY:-}\" ] && [ -z \"${WAYLAND_DISPLAY:-}\" ]; then exit 1; fi; \
if command -v zenity >/dev/null 2>&1; then \
exec zenity --question --default-cancel --no-markup --title=\"$TUULIK_AUTH_TITLE\" --text=\"$TUULIK_AUTH_REASON\"; \
elif command -v kdialog >/dev/null 2>&1; then \
exec kdialog --title \"$TUULIK_AUTH_TITLE\" --yesno \"$TUULIK_AUTH_REASON\"; \
elif command -v pkexec >/dev/null 2>&1; then \
exec pkexec /bin/true; \
else exit 1; fi";

const WINDOWS_AUTH_SCRIPT: &str = "\
$fallback = $false; \
$avail = $null; \
try { \
  [void][Windows.Security.Credentials.UI.UserConsentVerifier, Windows.Security.Credentials.UI, ContentType=WindowsRuntime]; \
  $availTask = [Windows.Security.Credentials.UI.UserConsentVerifier]::CheckAvailabilityAsync(); \
  while ($availTask.Status.ToString() -eq 'Started') { Start-Sleep -Milliseconds 20 }; \
  $avail = $availTask.GetResults().ToString(); \
} catch { \
  $fallback = $true \
} \
if ($avail -eq 'Available') { \
  try { \
    $verifyTask = [Windows.Security.Credentials.UI.UserConsentVerifier]::RequestVerificationAsync($env:TUULIK_AUTH_REASON); \
    while ($verifyTask.Status.ToString() -eq 'Started') { Start-Sleep -Milliseconds 25 }; \
    $res = $verifyTask.GetResults().ToString(); \
    if ($res -eq 'Verified') { exit 0 } else { exit 1 } \
  } catch { \
    exit 1 \
  } \
} elseif ($avail -eq 'DeviceNotPresent' -or $avail -eq 'NotConfiguredForUser') { \
  $fallback = $true \
} elseif (-not $fallback) { \
  exit 1 \
} \
if (-not $fallback) { exit 1 } \
Add-Type -AssemblyName System.Windows.Forms; \
$msgRes = [System.Windows.Forms.MessageBox]::Show(\
$env:TUULIK_AUTH_REASON, $env:TUULIK_AUTH_TITLE, \
[System.Windows.Forms.MessageBoxButtons]::YesNo, \
[System.Windows.Forms.MessageBoxIcon]::Warning, \
[System.Windows.Forms.MessageBoxDefaultButton]::Button2); \
if ($msgRes -eq [System.Windows.Forms.DialogResult]::Yes) { exit 0 } else { exit 1 }";

/// Prepared OS authentication command plan using env-var parameter passing
/// (never string-interpolating untrusted user text into shell scripts).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OsAuthCommandPlan {
    pub os: DesktopOs,
    pub program: String,
    pub args: Vec<String>,
    pub env_vars: Vec<(String, String)>,
    pub creation_flags: Option<u32>,
}

/// Stateless OS authentication adapter contract.
pub trait OsAuthAdapter: Send + Sync {
    fn os(&self) -> DesktopOs;
    fn build_command_plan(
        &self,
        challenge: &OsAuthChallenge,
    ) -> OsAuthCommandPlan;
}

/// macOS Touch ID / password adapter (`LocalAuthentication`).
#[derive(Clone, Copy, Debug, Default)]
pub struct MacOsOsAuthAdapter;

impl OsAuthAdapter for MacOsOsAuthAdapter {
    fn os(&self) -> DesktopOs {
        DesktopOs::MacOs
    }

    fn build_command_plan(
        &self,
        challenge: &OsAuthChallenge,
    ) -> OsAuthCommandPlan {
        OsAuthCommandPlan {
            os: DesktopOs::MacOs,
            program: MACOS_OSASCRIPT_PATH.to_owned(),
            args: vec![
                "-l".to_owned(),
                "JavaScript".to_owned(),
                "-e".to_owned(),
                MACOS_LACONTEXT_SCRIPT.to_owned(),
            ],
            env_vars: auth_env_vars(challenge),
            creation_flags: None,
        }
    }
}

/// Linux `zenity`/`kdialog`/`pkexec` adapter.
#[derive(Clone, Copy, Debug, Default)]
pub struct LinuxOsAuthAdapter;

impl OsAuthAdapter for LinuxOsAuthAdapter {
    fn os(&self) -> DesktopOs {
        DesktopOs::Linux
    }

    fn build_command_plan(
        &self,
        challenge: &OsAuthChallenge,
    ) -> OsAuthCommandPlan {
        OsAuthCommandPlan {
            os: DesktopOs::Linux,
            program: LINUX_SH_PATH.to_owned(),
            args: vec!["-c".to_owned(), LINUX_AUTH_SCRIPT.to_owned()],
            env_vars: auth_env_vars(challenge),
            creation_flags: None,
        }
    }
}

/// Windows `WinForms` / Hello adapter with `CREATE_NO_WINDOW`.
#[derive(Clone, Copy, Debug, Default)]
pub struct WindowsOsAuthAdapter;

/// Resolve the absolute path to Windows `powershell.exe` under
/// `%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe`.
pub fn resolve_windows_powershell_path(system_root: Option<&str>) -> String {
    let root = system_root
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(r"C:\Windows")
        .trim_end_matches(['\\', '/']);
    format!(r"{root}\System32\WindowsPowerShell\v1.0\powershell.exe")
}

impl OsAuthAdapter for WindowsOsAuthAdapter {
    fn os(&self) -> DesktopOs {
        DesktopOs::Windows
    }

    fn build_command_plan(
        &self,
        challenge: &OsAuthChallenge,
    ) -> OsAuthCommandPlan {
        let sys_root = std::env::var("SystemRoot")
            .or_else(|_| std::env::var("WINDIR"))
            .ok();
        OsAuthCommandPlan {
            os: DesktopOs::Windows,
            program: resolve_windows_powershell_path(sys_root.as_deref()),
            args: vec![
                "-NoProfile".to_owned(),
                "-NonInteractive".to_owned(),
                "-Command".to_owned(),
                WINDOWS_AUTH_SCRIPT.to_owned(),
            ],
            env_vars: auth_env_vars(challenge),
            creation_flags: Some(WINDOWS_CREATE_NO_WINDOW),
        }
    }
}

/// Sanitize untrusted prompt strings passed to OS authentication dialogs via
/// environment variables (normalizing whitespace, stripping control chars, and
/// capping at [`MAX_AUTH_ENV_CHARS`] characters).
pub fn sanitize_auth_env_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(MAX_AUTH_ENV_CHARS));
    let mut char_count = 0_usize;
    for ch in raw.chars() {
        let mapped = match ch {
            '\n' | '\r' | '\t' => ' ',
            c if c.is_control() => continue,
            c => c,
        };
        if char_count >= MAX_AUTH_ENV_CHARS {
            break;
        }
        out.push(mapped);
        char_count += 1;
    }
    out.trim().to_owned()
}

fn auth_env_vars(challenge: &OsAuthChallenge) -> Vec<(String, String)> {
    vec![
        (
            "TUULIK_AUTH_TITLE".to_owned(),
            sanitize_auth_env_value(&challenge.title),
        ),
        (
            "TUULIK_AUTH_REASON".to_owned(),
            sanitize_auth_env_value(&challenge.reason),
        ),
    ]
}

/// Factory returning the stateless OS auth adapter for any [`DesktopOs`].
#[derive(Clone, Copy, Debug, Default)]
pub struct OsAuthFactory;

impl OsAuthFactory {
    pub fn adapter_for(os: DesktopOs) -> Box<dyn OsAuthAdapter> {
        match os {
            DesktopOs::MacOs => Box::new(MacOsOsAuthAdapter),
            DesktopOs::Linux => Box::new(LinuxOsAuthAdapter),
            DesktopOs::Windows => Box::new(WindowsOsAuthAdapter),
        }
    }
}

/// Abstraction executing a prepared [`OsAuthCommandPlan`] so production uses
/// real OS dialogs and unit tests inject deterministic outcomes without triggering
/// Touch ID or system popups.
pub trait OsAuthCommandRunner: Send + Sync + std::fmt::Debug {
    fn execute(&self, plan: &OsAuthCommandPlan) -> Result<bool, CoreError>;
}

/// Fail-closed subprocess runner for [`OsAuthCommandPlan`].
#[derive(Clone, Copy, Debug)]
pub struct SubprocessOsAuthRunner {
    timeout: Duration,
}

impl Default for SubprocessOsAuthRunner {
    fn default() -> Self {
        Self::new(DEFAULT_OS_AUTH_TIMEOUT)
    }
}

impl SubprocessOsAuthRunner {
    /// Construct a subprocess runner bounded by `timeout`.
    pub const fn new(timeout: Duration) -> Self {
        Self { timeout }
    }
}

impl OsAuthCommandRunner for SubprocessOsAuthRunner {
    fn execute(&self, plan: &OsAuthCommandPlan) -> Result<bool, CoreError> {
        if plan.os != DesktopOs::current() {
            return Ok(false);
        }

        let mut cmd = Command::new(&plan.program);
        cmd.args(&plan.args);
        for (key, value) in &plan.env_vars {
            cmd.env(key, value);
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        apply_windows_creation_flags(&mut cmd, plan.creation_flags);

        let Ok(mut child) = cmd.spawn() else {
            return Ok(false);
        };
        let deadline = Instant::now() + self.timeout;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return Ok(status.success()),
                Ok(None) => {
                    let now = Instant::now();
                    if now >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Ok(false);
                    }
                    let wait_step = Duration::from_millis(25)
                        .min(deadline.saturating_duration_since(now));
                    std::thread::sleep(wait_step);
                }
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Ok(false);
                }
            }
        }
    }
}

#[cfg(windows)]
fn apply_windows_creation_flags(cmd: &mut Command, flags: Option<u32>) {
    use std::os::windows::process::CommandExt as _;
    if let Some(raw_flags) = flags {
        cmd.creation_flags(raw_flags);
    }
}

#[cfg(not(windows))]
const fn apply_windows_creation_flags(_cmd: &mut Command, _flags: Option<u32>) {
}

/// Core [`OsAuthVerifier`] implementation enforcing Fail-Closed behavior when
/// no interactive desktop session is present.
#[derive(Clone, Debug)]
pub struct DesktopOsAuthVerifier {
    env: DesktopEnv,
    runner: Arc<dyn OsAuthCommandRunner>,
}

impl DesktopOsAuthVerifier {
    /// Construct a verifier using [`SubprocessOsAuthRunner`].
    pub fn new(env: DesktopEnv) -> Self {
        Self {
            env,
            runner: Arc::new(SubprocessOsAuthRunner::default()),
        }
    }

    /// Construct a verifier with a custom [`OsAuthCommandRunner`].
    pub fn with_runner(
        env: DesktopEnv,
        runner: Arc<dyn OsAuthCommandRunner>,
    ) -> Self {
        Self { env, runner }
    }

    pub fn command_plan(
        &self,
        challenge: &OsAuthChallenge,
    ) -> OsAuthCommandPlan {
        OsAuthFactory::adapter_for(self.env.os).build_command_plan(challenge)
    }
}

impl OsAuthVerifier for DesktopOsAuthVerifier {
    fn verify(&self, challenge: &OsAuthChallenge) -> Result<bool, CoreError> {
        if !self.env.has_gui_session() {
            return Ok(false);
        }
        let plan = self.command_plan(challenge);
        self.runner.execute(&plan)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::platform::{AppChannel, GuiSessionProbe, OsGuiSessionProbe};

    #[derive(Debug)]
    struct CountingProbe {
        available: bool,
        calls: AtomicUsize,
    }

    impl CountingProbe {
        const fn new(available: bool) -> Self {
            Self {
                available,
                calls: AtomicUsize::new(0),
            }
        }
    }

    impl GuiSessionProbe for CountingProbe {
        fn is_gui_session_available(&self, _env: &DesktopEnv) -> bool {
            self.calls.fetch_add(1, Ordering::AcqRel);
            self.available
        }
    }

    #[test]
    fn tri_platform_adapters_build_hardened_command_plans() {
        let challenge = OsAuthChallenge {
            title: "Approve\n\tDeletion\x07".to_owned(),
            reason: "Delete `rm -rf`; $(whoami)\r\n2 messages".to_owned(),
            affected_count: 2,
        };

        let mac_plan = OsAuthFactory::adapter_for(DesktopOs::MacOs)
            .build_command_plan(&challenge);
        assert_eq!(mac_plan.program, "/usr/bin/osascript");
        assert_eq!(mac_plan.creation_flags, None);
        assert_eq!(mac_plan.args[0], "-l");
        assert_eq!(mac_plan.args[1], "JavaScript");
        assert!(
            mac_plan.args[3].contains("evaluatePolicyLocalizedReasonReply")
        );
        assert!(!mac_plan.args[3].contains("$(whoami)"));

        let linux_plan = OsAuthFactory::adapter_for(DesktopOs::Linux)
            .build_command_plan(&challenge);
        assert_eq!(linux_plan.program, "/bin/sh");
        assert_eq!(linux_plan.creation_flags, None);
        assert!(linux_plan.args[1].contains("DISPLAY"));
        assert!(linux_plan.args[1].contains("WAYLAND_DISPLAY"));
        assert!(linux_plan.args[1].contains("--no-markup"));
        assert!(linux_plan.args[1].contains("--default-cancel"));
        assert!(linux_plan.args[1].contains("pkexec /bin/true"));

        let win_plan = OsAuthFactory::adapter_for(DesktopOs::Windows)
            .build_command_plan(&challenge);
        assert_eq!(win_plan.creation_flags, Some(WINDOWS_CREATE_NO_WINDOW));
        assert!(
            win_plan
                .program
                .ends_with(r"\System32\WindowsPowerShell\v1.0\powershell.exe")
        );
        assert!(win_plan.args[3].contains("UserConsentVerifier"));
        assert!(win_plan.args[3].contains(".Status.ToString() -eq 'Started'"));
        assert!(!win_plan.args[3].contains("Windows.Foundation.AsyncStatus"));
        assert!(
            win_plan.args[3].contains("if ($avail -eq 'Available') { try {")
                && win_plan.args[3].contains("} catch { exit 1 } }")
        );
        assert!(win_plan.args[3].contains("DeviceNotPresent"));
        assert!(win_plan.args[3].contains("NotConfiguredForUser"));
        assert!(win_plan.args[3].contains("Button2"));

        assert_eq!(
            resolve_windows_powershell_path(Some(r"D:\WinSys\")),
            r"D:\WinSys\System32\WindowsPowerShell\v1.0\powershell.exe"
        );
        assert_eq!(
            resolve_windows_powershell_path(Some("   ")),
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"
        );
    }

    #[test]
    fn sanitize_auth_env_value_strips_control_chars_and_caps_512() {
        let raw = format!("  hello\n\r\tworld\x00\x1b {}  ", "a".repeat(600));
        let cleaned = sanitize_auth_env_value(&raw);
        assert!(!cleaned.contains('\n'));
        assert!(!cleaned.contains('\r'));
        assert!(!cleaned.contains('\t'));
        assert!(!cleaned.contains('\x00'));
        assert!(!cleaned.contains('\x1b'));
        assert!(cleaned.chars().count() <= MAX_AUTH_ENV_CHARS);
        assert!(cleaned.starts_with("hello   world "));
    }

    #[test]
    fn gui_session_probe_is_lazy_cached_and_checks_headless_and_ssh() {
        let probe = Arc::new(CountingProbe::new(true));
        let env = DesktopEnv::for_test(DesktopOs::MacOs, AppChannel::Dev)
            .with_gui_session_probe(probe.clone());
        // Never eagerly spawned on DesktopEnv construction.
        assert_eq!(probe.calls.load(Ordering::Acquire), 0);

        assert!(env.has_gui_session());
        assert!(env.has_gui_session());
        assert_eq!(probe.calls.load(Ordering::Acquire), 1);

        let os_probe = OsGuiSessionProbe;
        let mut headless =
            DesktopEnv::for_test(DesktopOs::Linux, AppChannel::Dev);
        headless.headless = true;
        headless.display = Some(":0".to_owned());
        assert!(!os_probe.is_gui_session_available(&headless));

        let mut linux_no_display =
            DesktopEnv::for_test(DesktopOs::Linux, AppChannel::Dev);
        linux_no_display.display = Some("   ".to_owned());
        assert!(!os_probe.is_gui_session_available(&linux_no_display));
        linux_no_display.wayland_display = Some("wayland-0".to_owned());
        assert!(os_probe.is_gui_session_available(&linux_no_display));

        let mut win_service =
            DesktopEnv::for_test(DesktopOs::Windows, AppChannel::Dev);
        win_service.session_name = Some("Services".to_owned());
        assert!(!os_probe.is_gui_session_available(&win_service));
        win_service.session_name = Some("Console".to_owned());
        assert!(os_probe.is_gui_session_available(&win_service));
        win_service.ssh_session = true;
        assert!(!os_probe.is_gui_session_available(&win_service));
    }

    #[test]
    fn desktop_verifier_fails_closed_when_headless_or_nonzero_or_timed_out() {
        #[derive(Debug)]
        struct PanicIfCalledRunner;
        impl OsAuthCommandRunner for PanicIfCalledRunner {
            fn execute(
                &self,
                _plan: &OsAuthCommandPlan,
            ) -> Result<bool, CoreError> {
                panic!("runner must not execute without a GUI session");
            }
        }

        let headless_env =
            DesktopEnv::for_test(DesktopOs::MacOs, AppChannel::Dev)
                .with_gui_session_probe(Arc::new(CountingProbe::new(false)));
        let verifier = DesktopOsAuthVerifier::with_runner(
            headless_env,
            Arc::new(PanicIfCalledRunner),
        );
        let challenge = OsAuthChallenge {
            title: "Confirm".to_owned(),
            reason: "Test".to_owned(),
            affected_count: 1,
        };
        assert!(!verifier.verify(&challenge).expect("fail-closed ok(false)"));

        let runner = SubprocessOsAuthRunner::new(Duration::from_millis(500));
        assert!(
            !runner
                .execute(&OsAuthCommandPlan {
                    os: DesktopOs::current(),
                    program: "/nonexistent/tuulik-no-such-auth-bin".to_owned(),
                    args: vec![],
                    env_vars: vec![],
                    creation_flags: None,
                })
                .expect("missing binary fails closed")
        );

        #[cfg(unix)]
        {
            assert!(
                runner
                    .execute(&OsAuthCommandPlan {
                        os: DesktopOs::current(),
                        program: "/bin/sh".to_owned(),
                        args: vec!["-c".to_owned(), "exit 0".to_owned()],
                        env_vars: vec![],
                        creation_flags: None,
                    })
                    .expect("exit 0")
            );
            assert!(
                !runner
                    .execute(&OsAuthCommandPlan {
                        os: DesktopOs::current(),
                        program: "/bin/sh".to_owned(),
                        args: vec!["-c".to_owned(), "exit 1".to_owned()],
                        env_vars: vec![],
                        creation_flags: None,
                    })
                    .expect("exit 1 fails closed")
            );
            assert!(
                !runner
                    .execute(&OsAuthCommandPlan {
                        os: DesktopOs::current(),
                        program: "/bin/sh".to_owned(),
                        args: vec!["-c".to_owned(), "sleep 2".to_owned()],
                        env_vars: vec![],
                        creation_flags: None,
                    })
                    .expect("timeout fails closed")
            );
        }
    }

    #[derive(Debug)]
    struct StubAuthRunner {
        outcome: Result<bool, &'static str>,
        calls: AtomicUsize,
    }

    impl StubAuthRunner {
        const fn allow() -> Self {
            Self {
                outcome: Ok(true),
                calls: AtomicUsize::new(0),
            }
        }

        const fn deny() -> Self {
            Self {
                outcome: Ok(false),
                calls: AtomicUsize::new(0),
            }
        }

        const fn error() -> Self {
            Self {
                outcome: Err("auth prompt timed out"),
                calls: AtomicUsize::new(0),
            }
        }

        fn call_count(&self) -> usize {
            self.calls.load(Ordering::Acquire)
        }
    }

    impl OsAuthCommandRunner for StubAuthRunner {
        fn execute(
            &self,
            _plan: &OsAuthCommandPlan,
        ) -> Result<bool, CoreError> {
            self.calls.fetch_add(1, Ordering::AcqRel);
            match self.outcome {
                Ok(val) => Ok(val),
                Err(msg) => Err(CoreError::Adapter(msg.to_owned())),
            }
        }
    }

    #[test]
    fn desktop_os_auth_verifier_with_mock_runner_enforces_gui_and_fail_closed()
    {
        let challenge = OsAuthChallenge {
            title: "Expunge".to_owned(),
            reason: "Permanent delete".to_owned(),
            affected_count: 2,
        };

        let mut gui_linux =
            DesktopEnv::for_test(DesktopOs::Linux, AppChannel::compiled());
        gui_linux.display = Some(":0".to_owned());
        gui_linux.username = Some("alex".to_owned());
        let allow_runner = Arc::new(StubAuthRunner::allow());
        let verifier_allow = DesktopOsAuthVerifier::with_runner(
            gui_linux.clone(),
            allow_runner.clone(),
        );
        assert!(verifier_allow.verify(&challenge).expect("allow"));
        assert_eq!(allow_runner.call_count(), 1);

        let deny_runner = Arc::new(StubAuthRunner::deny());
        let verifier_deny = DesktopOsAuthVerifier::with_runner(
            gui_linux.clone(),
            deny_runner.clone(),
        );
        assert!(!verifier_deny.verify(&challenge).expect("deny"));
        assert_eq!(deny_runner.call_count(), 1);

        let err_runner = Arc::new(StubAuthRunner::error());
        let verifier_err =
            DesktopOsAuthVerifier::with_runner(gui_linux, err_runner.clone());
        assert!(verifier_err.verify(&challenge).is_err());
        assert_eq!(err_runner.call_count(), 1);

        // Headless session fails closed immediately WITHOUT invoking runner.
        let headless =
            DesktopEnv::for_test(DesktopOs::Linux, AppChannel::compiled());
        let never_called = Arc::new(StubAuthRunner::allow());
        let verifier_headless =
            DesktopOsAuthVerifier::with_runner(headless, never_called.clone());
        assert!(
            !verifier_headless
                .verify(&challenge)
                .expect("headless closed")
        );
        assert_eq!(never_called.call_count(), 0);
    }
}
