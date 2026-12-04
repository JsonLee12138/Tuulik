//! Compile-time `OAuth2` credential injection for `tuulik-mail` (ADR-001).
//!
//! Reads whitelisted `TUULIK_OAUTH_*` variables from process env or workspace
//! root `../../.env` (skipped when `CI=true` or `TUULIK_OAUTH_DISABLE_DOTENV=1`)
//! and emits `cargo:rustc-env=TUULIK_OAUTH_BUILTIN_*` without ever printing
//! credential values to build logs.

#[path = "src/oauth_build_env.rs"]
mod oauth_build_env;

use std::path::PathBuf;

use oauth_build_env::{
    RERUN_ENV_KEYS, resolve_build_time_oauth_vars, should_skip_dotenv,
};

fn main() {
    println!("cargo:rerun-if-changed=../../.env");
    for key in RERUN_ENV_KEYS {
        println!("cargo:rerun-if-env-changed={key}");
    }

    let process_env = |key: &str| std::env::var(key).ok();
    let dotenv_contents = if should_skip_dotenv(&process_env) {
        None
    } else {
        workspace_dotenv_path()
            .and_then(|path| std::fs::read_to_string(path).ok())
    };

    let resolved =
        resolve_build_time_oauth_vars(&process_env, dotenv_contents.as_deref());
    for (key, value) in resolved {
        // Never emit newlines or credential values in warnings; `cargo:rustc-env`
        // forwards compile-time constants to `option_env!` only.
        let clean = value.replace(['\r', '\n'], "");
        if !clean.is_empty() {
            println!("cargo:rustc-env={key}={clean}");
        }
    }
}

fn workspace_dotenv_path() -> Option<PathBuf> {
    let manifest_dir = std::env::var_os("CARGO_MANIFEST_DIR")?;
    let path = PathBuf::from(manifest_dir);
    let workspace_root = path.parent()?.parent()?;
    Some(workspace_root.join(".env"))
}
