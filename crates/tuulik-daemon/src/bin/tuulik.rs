//! Console subsystem CLI binary `tuulik` (`mcp`, `daemon`, `gui`, `--version`,
//! `--help`).
//!
//! Never declares `windows_subsystem = "windows"`, never initializes Tauri or
//! `WebView`, writes all diagnostics strictly to `stderr`, and keeps `stdout`
//! reserved for clean JSON-RPC 2.0 NDJSON frames during `tuulik mcp`.

use std::io::{self, BufReader, BufWriter};
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};

use tracing_subscriber::EnvFilter;
use tuulik_core::{McpAccessMode, McpServer};
use tuulik_daemon::platform::AppChannel;
use tuulik_daemon::{
    HybridMcpBackend, HybridMcpConfig, run_daemon_cli_from_args,
};

const HELP_TEXT: &str = "\
Tuulik headless Console CLI

USAGE:
    tuulik <COMMAND> [OPTIONS]

COMMANDS:
    mcp       Run headless MCP JSON-RPC 2.0 stdio server
    daemon    Run headless tuulik-daemon foreground service
    gui       Launch the sibling desktop GUI (tuulik-app) detached
    help      Show this help message

OPTIONS (global):
    -h, --help       Print help
    -V, --version    Print version and compiled channel

MCP OPTIONS:
    --read-only               Expose only L1 read-only tools (reject L2/L3)
    --data-dir <PATH>         Override Tuulik data directory
    --channel <dev|beta|stable>
                              Select isolated channel profile";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((first, rest)) = args.split_first() else {
        eprintln!("{HELP_TEXT}");
        return ExitCode::FAILURE;
    };

    match first.as_str() {
        "-V" | "--version" => {
            println!(
                "tuulik {} ({})",
                env!("CARGO_PKG_VERSION"),
                AppChannel::compiled().as_str()
            );
            ExitCode::SUCCESS
        }
        "-h" | "--help" | "help" => {
            println!("{HELP_TEXT}");
            ExitCode::SUCCESS
        }
        "mcp" => run_mcp_cmd(rest),
        "daemon" => run_daemon_cli_from_args(rest),
        "gui" => run_gui_cmd(rest),
        other => {
            eprintln!("unknown subcommand `{other}`\n\n{HELP_TEXT}");
            ExitCode::FAILURE
        }
    }
}

fn init_mcp_tracing_stderr() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("warn"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();
}

fn run_mcp_cmd(args: &[String]) -> ExitCode {
    init_mcp_tracing_stderr();

    let mut read_only = false;
    let mut data_dir: Option<PathBuf> = None;
    let mut channel: Option<AppChannel> = None;
    let mut idx = 0_usize;
    while let Some(arg) = args.get(idx) {
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{HELP_TEXT}");
                return ExitCode::SUCCESS;
            }
            "--read-only" => {
                read_only = true;
                idx += 1;
            }
            "--data-dir" => {
                let Some(val) = args.get(idx + 1) else {
                    eprintln!("tuulik mcp: missing value after `--data-dir`");
                    return ExitCode::FAILURE;
                };
                data_dir = Some(PathBuf::from(val));
                idx += 2;
            }
            arg if arg.starts_with("--data-dir=") => {
                data_dir = Some(PathBuf::from(&arg["--data-dir=".len()..]));
                idx += 1;
            }
            "--channel" => {
                let Some(val) = args.get(idx + 1) else {
                    eprintln!("tuulik mcp: missing value after `--channel`");
                    return ExitCode::FAILURE;
                };
                if let Some(c) = AppChannel::parse(val) {
                    channel = Some(c);
                } else {
                    eprintln!(
                        "tuulik mcp: invalid `--channel` `{val}` (expected dev|beta|stable)"
                    );
                    return ExitCode::FAILURE;
                }
                idx += 2;
            }
            arg if arg.starts_with("--channel=") => {
                let raw = &arg["--channel=".len()..];
                if let Some(c) = AppChannel::parse(raw) {
                    channel = Some(c);
                } else {
                    eprintln!(
                        "tuulik mcp: invalid `--channel` `{raw}` (expected dev|beta|stable)"
                    );
                    return ExitCode::FAILURE;
                }
                idx += 1;
            }
            other => {
                eprintln!("tuulik mcp: unknown option `{other}`");
                return ExitCode::FAILURE;
            }
        }
    }

    let access_mode = if read_only {
        McpAccessMode::ReadOnly
    } else {
        McpAccessMode::ReadWrite
    };
    let config = match HybridMcpConfig::resolve(access_mode, data_dir, channel)
    {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("tuulik mcp configuration error: {err}");
            return ExitCode::FAILURE;
        }
    };

    let backend = HybridMcpBackend::new(config);
    let mut server = McpServer::new(backend);
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = BufWriter::new(stdout.lock());

    if let Err(err) = server.run_stdio(&mut reader, &mut writer) {
        eprintln!("tuulik mcp transport error: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn run_gui_cmd(args: &[String]) -> ExitCode {
    let mut data_dir: Option<PathBuf> = None;
    let mut pass_args = Vec::new();
    let mut idx = 0_usize;
    while let Some(arg) = args.get(idx) {
        if arg == "--data-dir" {
            let Some(val) = args.get(idx + 1) else {
                eprintln!("tuulik gui: missing value after `--data-dir`");
                return ExitCode::FAILURE;
            };
            data_dir = Some(PathBuf::from(val));
            idx += 2;
        } else if let Some(rest) = arg.strip_prefix("--data-dir=") {
            data_dir = Some(PathBuf::from(rest));
            idx += 1;
        } else {
            pass_args.push(arg.clone());
            idx += 1;
        }
    }

    let gui_name = if cfg!(windows) {
        "tuulik-app.exe"
    } else {
        "tuulik-app"
    };
    let exe_dir = std::env::current_exe()
        .ok()
        .map(|p| p.canonicalize().unwrap_or(p))
        .and_then(|p| p.parent().map(PathBuf::from));
    let target = exe_dir
        .as_ref()
        .map(|d| d.join(gui_name))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from(gui_name));

    let mut cmd = Command::new(&target);
    cmd.args(&pass_args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(dir) = data_dir {
        cmd.env("TUULIK_DATA_DIR", dir);
    }

    match cmd.spawn() {
        Ok(_child) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!(
                "tuulik gui: failed to launch `{}`: {err}",
                target.display()
            );
            ExitCode::FAILURE
        }
    }
}
