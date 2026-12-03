//! Desktop GUI entry point for Tuulik (Tauri v2).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> ExitCode {
    match tuulik_app::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("tuulik-app failed: {err}");
            ExitCode::FAILURE
        }
    }
}
