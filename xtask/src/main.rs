//! Workspace quality gates for Tuulik.
//!
//! Each check can be invoked individually (`cargo xtask fmt`, `clippy`, `test`,
//! `check-core`) or through the aggregate CI entry point (`cargo xtask ci`).
//! `lint` never mutates files so a local failure matches CI exactly.

use std::process::{Command, ExitCode, Stdio};

const USAGE: &str = "\
usage: cargo xtask <task>

tasks:
  fmt         rustfmt --all --check across the workspace
  fmt-fix     rustfmt --all in place
  clippy      clippy --workspace --all-targets -- -D warnings
  lint        fmt --check, then clippy with -D warnings
  test        cargo test --workspace
  check-core  verify cross-platform core and ai-cli feature isolation
  ci          lint, then test, then check-core
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let task = args.first().map_or("lint", String::as_str);

    let outcome = match task {
        "fmt" => fmt(false),
        "fmt-fix" => fmt(true),
        "clippy" => clippy(),
        "lint" => lint(),
        "test" => test(),
        "check-core" => check_core(),
        "ci" => lint().and_then(|()| test()).and_then(|()| check_core()),
        "help" | "-h" | "--help" => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        other => {
            eprintln!("unknown task: {other}\n\n{USAGE}");
            return ExitCode::FAILURE;
        }
    };

    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("xtask {task}: {message}");
            ExitCode::FAILURE
        }
    }
}

fn lint() -> Result<(), String> {
    fmt(false).and_then(|()| clippy())
}

fn fmt(fix: bool) -> Result<(), String> {
    if fix {
        run(&["fmt", "--all"])
    } else {
        run(&["fmt", "--all", "--", "--check"])
    }
}

fn clippy() -> Result<(), String> {
    run(&[
        "clippy",
        "--workspace",
        "--all-targets",
        "--",
        "-D",
        "warnings",
    ])
}

fn test() -> Result<(), String> {
    run(&["test", "--workspace"])
}

fn check_core() -> Result<(), String> {
    // Verify 100% cross-platform core compiles and passes tests without default
    // or desktop features (required for future Flutter mobile FFI targets).
    run(&[
        "check",
        "-p",
        "tuulik-core",
        "-p",
        "tuulik-mail",
        "-p",
        "tuulik-ai",
        "--no-default-features",
    ])?;
    run(&[
        "test",
        "-p",
        "tuulik-core",
        "-p",
        "tuulik-mail",
        "-p",
        "tuulik-ai",
        "--no-default-features",
    ])?;
    // Verify desktop local AI CLI adapter compiles and passes tests under
    // the isolated `ai-cli` feature flag.
    run(&[
        "clippy",
        "-p",
        "tuulik-ai",
        "--all-targets",
        "--features",
        "ai-cli",
        "--",
        "-D",
        "warnings",
    ])?;
    run(&["test", "-p", "tuulik-ai", "--features", "ai-cli"])
}

fn run(args: &[&str]) -> Result<(), String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let display = format!("{cargo} {}", args.join(" "));
    let status = Command::new(&cargo)
        .args(args)
        .stdin(Stdio::null())
        .status()
        .map_err(|err| format!("could not start `{display}`: {err}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`{display}` failed"))
    }
}
