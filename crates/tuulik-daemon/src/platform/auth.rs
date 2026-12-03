//! Tri-platform OS native authentication `Factory + Adapter` (Touch ID /
//! zenity-kdialog-pkexec / Windows Hello-WinForms) aligned with Ruum's
//! fail-closed `auth.rs`.

use tuulik_core::{CoreError, OsAuthChallenge, OsAuthVerifier};

use crate::platform::{DesktopEnv, DesktopOs, WINDOWS_CREATE_NO_WINDOW};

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
if command -v zenity >/dev/null 2>&1 && { [ -n \"${DISPLAY:-}\" ] || [ -n \"${WAYLAND_DISPLAY:-}\" ]; }; then \
exec zenity --question --default-cancel --title=\"$TUULIK_AUTH_TITLE\" --text=\"$TUULIK_AUTH_REASON\"; \
elif command -v kdialog >/dev/null 2>&1 && { [ -n \"${DISPLAY:-}\" ] || [ -n \"${WAYLAND_DISPLAY:-}\" ]; }; then \
exec kdialog --title \"$TUULIK_AUTH_TITLE\" --yesno \"$TUULIK_AUTH_REASON\"; \
elif command -v pkexec >/dev/null 2>&1; then exec pkexec /bin/true; \
else exit 1; fi";

const WINDOWS_AUTH_SCRIPT: &str = "\
Add-Type -AssemblyName System.Windows.Forms; \
$res = [System.Windows.Forms.MessageBox]::Show(\
$env:TUULIK_AUTH_REASON, $env:TUULIK_AUTH_TITLE, \
[System.Windows.Forms.MessageBoxButtons]::YesNo, \
[System.Windows.Forms.MessageBoxIcon]::Warning, \
[System.Windows.Forms.MessageBoxDefaultButton]::Button2); \
if ($res -eq [System.Windows.Forms.DialogResult]::Yes) { exit 0 } else { exit 1 }";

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
            program: "osascript".to_owned(),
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
            program: "sh".to_owned(),
            args: vec!["-c".to_owned(), LINUX_AUTH_SCRIPT.to_owned()],
            env_vars: auth_env_vars(challenge),
            creation_flags: None,
        }
    }
}

/// Windows `WinForms` / Hello adapter with `CREATE_NO_WINDOW`.
#[derive(Clone, Copy, Debug, Default)]
pub struct WindowsOsAuthAdapter;

impl OsAuthAdapter for WindowsOsAuthAdapter {
    fn os(&self) -> DesktopOs {
        DesktopOs::Windows
    }

    fn build_command_plan(
        &self,
        challenge: &OsAuthChallenge,
    ) -> OsAuthCommandPlan {
        OsAuthCommandPlan {
            os: DesktopOs::Windows,
            program: "powershell.exe".to_owned(),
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

fn auth_env_vars(challenge: &OsAuthChallenge) -> Vec<(String, String)> {
    vec![
        ("TUULIK_AUTH_TITLE".to_owned(), challenge.title.clone()),
        ("TUULIK_AUTH_REASON".to_owned(), challenge.reason.clone()),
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

/// Core [`OsAuthVerifier`] implementation enforcing Fail-Closed behavior when
/// no interactive desktop session is present.
#[derive(Clone, Debug)]
pub struct DesktopOsAuthVerifier {
    env: DesktopEnv,
}

impl DesktopOsAuthVerifier {
    pub const fn new(env: DesktopEnv) -> Self {
        Self { env }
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
        let _plan = self.command_plan(challenge);
        // Phase 1A skeleton stays fail-closed until interactive desktop auth
        // subprocess runner is enabled in Phase 4A.
        Ok(false)
    }
}
