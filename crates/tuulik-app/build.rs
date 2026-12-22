use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=TAURI_CONFIG");
    println!("cargo:rerun-if-changed=../../.env");
    println!("cargo:rerun-if-env-changed=TUULIK_SENTRY_DSN");
    println!("cargo:rerun-if-env-changed=TUULIK_SENTRY_DISABLE_DOTENV");
    println!("cargo:rerun-if-env-changed=CI");

    if let Some(dsn) = resolve_build_sentry_dsn() {
        let clean = dsn.replace(['\r', '\n'], "");
        if !clean.is_empty() {
            println!("cargo:rustc-env=TUULIK_SENTRY_BUILTIN_DSN={clean}");
        }
    }

    tauri_build::build();
}

fn should_skip_dotenv() -> bool {
    let ci_true = std::env::var("CI").is_ok_and(|v| {
        v.trim().eq_ignore_ascii_case("true") || v.trim() == "1"
    });
    let disabled =
        std::env::var("TUULIK_SENTRY_DISABLE_DOTENV").is_ok_and(|v| {
            v.trim() == "1" || v.trim().eq_ignore_ascii_case("true")
        });
    ci_true || disabled
}

fn resolve_build_sentry_dsn() -> Option<String> {
    if let Ok(val) = std::env::var("TUULIK_SENTRY_DSN") {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    if should_skip_dotenv() {
        return None;
    }
    let manifest_dir = std::env::var_os("CARGO_MANIFEST_DIR")?;
    let dotenv_path =
        PathBuf::from(manifest_dir).parent()?.parent()?.join(".env");
    let contents = std::fs::read_to_string(dotenv_path).ok()?;
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, raw_val)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != "TUULIK_SENTRY_DSN" {
            continue;
        }
        let trimmed =
            raw_val.trim().trim_matches('"').trim_matches('\'').trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    None
}
