//! Standalone headless `tuulik-daemon` binary (zero `WebView`).
//!
//! Acquires the OS single-instance lock (`daemon.lock`), initializes `SQLite`
//! WAL + encrypted credential store, writes the `0600` `ipc.token`, and serves
//! authenticated Local IPC requests until graceful shutdown.

use std::path::PathBuf;
use std::process::ExitCode;

use tracing_subscriber::EnvFilter;
use tuulik_daemon::platform::DesktopEnv;
use tuulik_daemon::{DaemonConfig, DaemonServer};

fn main() -> ExitCode {
    init_tracing();

    let data_dir = match resolve_cli_data_dir() {
        Ok(dir) => dir,
        Err(err) => {
            eprintln!("tuulik-daemon configuration error: {err}");
            return ExitCode::FAILURE;
        }
    };

    let config = DaemonConfig::for_data_dir(data_dir);
    match DaemonServer::start(config) {
        Ok(handle) => {
            tracing::info!(
                version = env!("CARGO_PKG_VERSION"),
                endpoint = ?handle.endpoint(),
                data_dir = %handle.data_dir().display(),
                "tuulik-daemon started"
            );
            handle.wait_until_shutdown();
            handle.shutdown();
            tracing::info!("tuulik-daemon exited cleanly");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("tuulik-daemon failed to start: {err}");
            ExitCode::FAILURE
        }
    }
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();
}

fn resolve_cli_data_dir() -> Result<PathBuf, String> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--data-dir" {
            let value = args
                .next()
                .ok_or_else(|| "missing value after `--data-dir`".to_owned())?;
            return Ok(PathBuf::from(value));
        }
        if let Some(rest) = arg.strip_prefix("--data-dir=") {
            return Ok(PathBuf::from(rest));
        }
    }

    if let Some(env_dir) = std::env::var_os("TUULIK_DATA_DIR")
        && !env_dir.is_empty()
    {
        return Ok(PathBuf::from(env_dir));
    }

    DesktopEnv::current().app_data_dir().ok_or_else(|| {
        "unable to determine Tuulik app data directory".to_owned()
    })
}
