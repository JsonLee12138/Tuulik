//! Standalone headless `tuulik-daemon` binary (zero `WebView`).

use std::process::ExitCode;

fn main() -> ExitCode {
    tuulik_daemon::run_daemon_cli()
}
