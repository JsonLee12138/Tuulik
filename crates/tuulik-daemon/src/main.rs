//! Standalone headless `tuulik-daemon` binary (zero `WebView`).

use std::process::ExitCode;

use tuulik_daemon::DaemonRuntime;

fn main() -> ExitCode {
    match DaemonRuntime::boot_in_memory("bootstrap-dev-token") {
        Ok(runtime) => match runtime.service.get_daemon_status() {
            Ok(status) => {
                eprintln!(
                    "tuulik-daemon v{} ready (endpoint={:?}, providers={}, accounts={})",
                    status.daemon_version,
                    runtime.endpoint,
                    runtime.registered_provider_count(),
                    status.active_accounts,
                );
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("tuulik-daemon status error: {err}");
                ExitCode::FAILURE
            }
        },
        Err(err) => {
            eprintln!("tuulik-daemon failed to boot: {err}");
            ExitCode::FAILURE
        }
    }
}
