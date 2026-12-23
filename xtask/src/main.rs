//! Workspace quality gates for Tuulik.
//!
//! Each check can be invoked individually (`cargo xtask fmt`, `clippy`, `test`,
//! `check-core`, `check-secrets`) or through the aggregate CI entry point
//! (`cargo xtask ci`). `lint` never mutates files so a local failure matches
//! CI exactly.

mod bundle;
mod package;
mod release;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

const FORBIDDEN_FRONTEND_PATTERNS: &[(&[u8], &str)] = &[
    (b"TUULIK_OAUTH_", "TUULIK_OAUTH_"),
    (b"TUULIK_SENTRY_", "TUULIK_SENTRY_"),
];

const USAGE: &str = "\
usage: cargo xtask <task> [flags]

tasks:
  fmt            rustfmt --all --check across the workspace
  fmt-fix        rustfmt --all in place
  clippy         clippy --workspace --all-targets -- -D warnings
  lint           fmt --check, then clippy with -D warnings
  test           cargo test --workspace
  check-core     verify cross-platform core and ai-cli feature isolation
  machete        run cargo-machete unused dependency check (optional locally; enforced in CI)
  check-secrets  verify no tracked .env*, clean tauri.conf.json, and no TUULIK_OAUTH_ in apps/web/dist
                 (pass --require-web-dist to fail if apps/web/dist is missing)
  icons          regenerate desktop icons in crates/tuulik-app/icons from apps/web/public/favicon.svg
  bundle         macOS: build target/bundle/Tuulik*.app (with --channel, --version, --target, --zip, --dmg, --all, --sign, --install)
  package        cross-platform staging and checksums (linux-stage, windows-stage, checksums, manifest)
  release-notes  extract release notes for a version from CHANGELOG.md
  release-prep   bump Cargo.toml, apps/web/package.json, tauri.conf.json, and prepend CHANGELOG.md
  release-tag    verify tree/CI/manifests and create/push annotated release tag
  dev-app        macOS: build target/dev-bundle/Tuulik Dev.app and launch against Vite HMR (--no-launch to build only)
  ci             lint, then test, then check-core, then check-secrets
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let task = args.first().map_or("lint", String::as_str);
    let task_args = args.get(1..).unwrap_or(&[]);
    let require_web_dist =
        args.iter().skip(1).any(|a| a == "--require-web-dist")
            || std::env::var("TUULIK_REQUIRE_WEB_DIST").is_ok_and(|v| {
                let trimmed = v.trim();
                trimmed == "1" || trimmed.eq_ignore_ascii_case("true")
            });

    let outcome = match task {
        "fmt" => fmt(false),
        "fmt-fix" => fmt(true),
        "clippy" => clippy(),
        "lint" => lint(),
        "test" => test(),
        "check-core" => check_core(),
        "machete" => machete(),
        "check-secrets" => check_secrets(require_web_dist),
        "icons" => bundle::icons(task_args),
        "bundle" => bundle::bundle(task_args),
        "package" => package::package(task_args),
        "release-notes" => release::release_notes(task_args),
        "release-prep" => release::release_prep(task_args),
        "release-tag" => release::release_tag(task_args),
        "dev-app" => bundle::dev_app(task_args),
        "ci" => lint()
            .and_then(|()| test())
            .and_then(|()| check_core())
            .and_then(|()| check_secrets(require_web_dist)),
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

pub(crate) fn lint() -> Result<(), String> {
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
    // Keep env consistent with `test()` so `tuulik-mail/build.rs` does not
    // recompile between `lint` and `test`.
    run_with_env(
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
        &[
            ("TUULIK_OAUTH_DISABLE_DOTENV", "1"),
            ("TUULIK_SENTRY_DISABLE_DOTENV", "1"),
        ],
    )
}

fn test() -> Result<(), String> {
    // Isolate workspace tests from any local `.env` so tests asserting missing
    // client IDs remain deterministic on developer machines.
    run_with_env(
        &["test", "--workspace"],
        &[
            ("TUULIK_OAUTH_DISABLE_DOTENV", "1"),
            ("TUULIK_SENTRY_DISABLE_DOTENV", "1"),
        ],
    )
}

pub(crate) fn check_core() -> Result<(), String> {
    // Verify 100% cross-platform core lints cleanly without default or desktop
    // features (required for future Flutter mobile FFI targets), including
    // `#[cfg(not(feature = "ai-cli"))]` stubs.
    run_with_env(
        &[
            "clippy",
            "-p",
            "tuulik-core",
            "-p",
            "tuulik-mail",
            "-p",
            "tuulik-ai",
            "--no-default-features",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
        &[
            ("TUULIK_OAUTH_DISABLE_DOTENV", "1"),
            ("TUULIK_SENTRY_DISABLE_DOTENV", "1"),
        ],
    )?;
    // Only `tuulik-ai` carries optional features; core/mail tests already ran
    // in `test()`.
    run_with_env(
        &["test", "-p", "tuulik-ai", "--no-default-features"],
        &[
            ("TUULIK_OAUTH_DISABLE_DOTENV", "1"),
            ("TUULIK_SENTRY_DISABLE_DOTENV", "1"),
        ],
    )?;
    // Verify desktop local AI CLI adapter lints cleanly under `ai-cli` alone
    // (without `ort-local`, which `tuulik-daemon` enables in workspace runs).
    run_with_env(
        &[
            "clippy",
            "-p",
            "tuulik-ai",
            "--all-targets",
            "--features",
            "ai-cli",
            "--",
            "-D",
            "warnings",
        ],
        &[
            ("TUULIK_OAUTH_DISABLE_DOTENV", "1"),
            ("TUULIK_SENTRY_DISABLE_DOTENV", "1"),
        ],
    )
}

fn build_machete_command(root: &Path, cargo: &str) -> Command {
    let mut cmd = Command::new(cargo);
    cmd.args(["machete"])
        .current_dir(root)
        .env_remove("CARGO_PKG_NAME")
        .stdin(Stdio::null());
    cmd
}

fn machete() -> Result<(), String> {
    let root = workspace_root()?;
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let output =
        build_machete_command(&root, &cargo)
            .status()
            .map_err(|err| {
                format!(
                    "could not start `{cargo} machete`: {err} \
                 (install via `cargo install cargo-machete`)"
                )
            })?;
    if output.success() {
        Ok(())
    } else {
        Err(
            "`cargo machete` failed (if missing, run `cargo install cargo-machete`)"
                .to_owned(),
        )
    }
}

fn check_secrets(require_web_dist: bool) -> Result<(), String> {
    let root = workspace_root()?;
    check_git_tracked_env_files(&root)?;
    check_tauri_conf(&root)?;
    check_web_dist_bundle(&root, require_web_dist)
}

fn workspace_root() -> Result<PathBuf, String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest_dir.parent().map(Path::to_path_buf).ok_or_else(|| {
        "could not resolve workspace root from CARGO_MANIFEST_DIR".to_owned()
    })
}

fn check_git_tracked_env_files(root: &Path) -> Result<(), String> {
    let output = Command::new("git")
        .args(["ls-files", "-z"])
        .current_dir(root)
        .stdin(Stdio::null())
        .output()
        .map_err(|err| format!("failed to run `git ls-files -z`: {err}"))?;
    if !output.status.success() {
        return Err("`git ls-files -z` exited with non-zero status".to_owned());
    }

    let tracked = String::from_utf8_lossy(&output.stdout);
    let offending: Vec<&str> = tracked
        .split('\0')
        .filter(|path| !path.is_empty() && is_forbidden_tracked_env_path(path))
        .collect();

    if !offending.is_empty() {
        return Err(format!(
            "forbidden tracked .env file(s) detected: {}",
            offending.join(", ")
        ));
    }
    Ok(())
}

fn is_forbidden_tracked_env_path(rel_path: &str) -> bool {
    let Some(file_name) =
        Path::new(rel_path).file_name().and_then(|n| n.to_str())
    else {
        return false;
    };
    (file_name == ".env" || file_name.starts_with(".env."))
        && file_name != ".env.example"
}

fn check_tauri_conf(root: &Path) -> Result<(), String> {
    let mut conf_paths = vec![root.join("crates/tuulik-app/tauri.conf.json")];
    for channel in ["dev", "stable"] {
        let override_path =
            root.join(format!("packaging/tauri/tauri.{channel}.conf.json"));
        if override_path.is_file() {
            conf_paths.push(override_path);
        }
    }
    for conf_path in conf_paths {
        let contents = fs::read_to_string(&conf_path).map_err(|err| {
            format!("failed reading `{}`: {err}", conf_path.display())
        })?;
        validate_tauri_conf_contents(&contents)?;
    }
    Ok(())
}

fn validate_tauri_conf_contents(contents: &str) -> Result<(), String> {
    if contents.contains(".env") {
        return Err(
            "crates/tuulik-app/tauri.conf.json must never reference `.env` resources"
                .to_owned(),
        );
    }
    Ok(())
}

fn check_web_dist_bundle(
    root: &Path,
    require_web_dist: bool,
) -> Result<(), String> {
    let dist_dir = root.join("apps/web/dist");
    if !dist_dir.exists() {
        if require_web_dist {
            return Err(format!(
                "`{}` is required for release secret leak verification",
                dist_dir.display()
            ));
        }
        eprintln!(
            "xtask check-secrets: `{}` not present; skipping frontend bundle scan",
            dist_dir.display()
        );
        return Ok(());
    }

    for &(pattern, label) in FORBIDDEN_FRONTEND_PATTERNS {
        match scan_dir_for_forbidden_pattern(&dist_dir, pattern)? {
            ScanOutcome::Empty => {
                return Err(format!(
                    "`{}` exists but contains no files to verify",
                    dist_dir.display()
                ));
            }
            ScanOutcome::Clean => {}
            ScanOutcome::Hit(hit) => {
                return Err(format!(
                    "forbidden `{label}` symbol found in frontend dist artifact: {}",
                    hit.display()
                ));
            }
        }
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum ScanOutcome {
    Empty,
    Clean,
    Hit(PathBuf),
}

fn scan_dir_for_forbidden_pattern(
    dir: &Path,
    pattern: &[u8],
) -> Result<ScanOutcome, String> {
    let mut stack = vec![dir.to_path_buf()];
    let mut scanned_files = 0usize;
    while let Some(current) = stack.pop() {
        let entries = fs::read_dir(&current).map_err(|err| {
            format!("failed reading directory `{}`: {err}", current.display())
        })?;
        for entry_res in entries {
            let entry = entry_res.map_err(|err| {
                format!(
                    "failed reading entry in `{}`: {err}",
                    current.display()
                )
            })?;
            let path = entry.path();
            let file_type = entry.file_type().map_err(|err| {
                format!("failed inspecting `{}`: {err}", path.display())
            })?;
            if file_type.is_dir() {
                stack.push(path);
            } else if file_type.is_file() {
                scanned_files += 1;
                let bytes = fs::read(&path).map_err(|err| {
                    format!("failed reading `{}`: {err}", path.display())
                })?;
                if contains_subslice(&bytes, pattern) {
                    return Ok(ScanOutcome::Hit(path));
                }
            }
        }
    }
    if scanned_files == 0 {
        Ok(ScanOutcome::Empty)
    } else {
        Ok(ScanOutcome::Clean)
    }
}

fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

fn run(args: &[&str]) -> Result<(), String> {
    run_with_env(args, &[])
}

fn run_with_env(
    args: &[&str],
    extra_env: &[(&str, &str)],
) -> Result<(), String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let display = format!("{cargo} {}", args.join(" "));
    let status = Command::new(&cargo)
        .args(args)
        .envs(extra_env.iter().copied())
        .stdin(Stdio::null())
        .status()
        .map_err(|err| format!("could not start `{display}`: {err}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`{display}` failed"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracked_env_filter_permits_only_env_example() {
        assert!(!is_forbidden_tracked_env_path(".env.example"));
        assert!(!is_forbidden_tracked_env_path("README.md"));
        assert!(is_forbidden_tracked_env_path(".env"));
        assert!(is_forbidden_tracked_env_path(".env.local"));
        assert!(is_forbidden_tracked_env_path(".env.production"));
        assert!(is_forbidden_tracked_env_path("apps/web/.env"));
        assert!(is_forbidden_tracked_env_path("apps/web/.env.local"));
    }

    #[test]
    fn tauri_conf_guard_rejects_env_resource() {
        assert!(
            validate_tauri_conf_contents(
                r#"{"bundle":{"active":true,"icon":["icons/icon.png"]}}"#
            )
            .is_ok()
        );
        assert!(
            validate_tauri_conf_contents(
                r#"{"bundle":{"resources":[".env"]}}"#
            )
            .is_err()
        );
    }

    #[test]
    fn tc_009_machete_command_uses_workspace_root_and_clears_cargo_pkg_name() {
        let root = workspace_root().expect("workspace root");
        let cmd = build_machete_command(&root, "cargo");
        assert_eq!(cmd.get_current_dir(), Some(root.as_path()));
        let removed_pkg_name = cmd
            .get_envs()
            .any(|(k, v)| k == "CARGO_PKG_NAME" && v.is_none());
        assert!(
            removed_pkg_name,
            "machete command must remove CARGO_PKG_NAME so cargo-machete scans the workspace root"
        );
    }

    #[test]
    fn web_dist_scanner_catches_tuulik_oauth_leak_and_rejects_empty_dir() {
        let tmp = std::env::temp_dir()
            .join(format!("tuulik-xtask-secret-scan-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let assets = tmp.join("assets");
        fs::create_dir_all(&assets).expect("create assets");
        assert_eq!(
            scan_dir_for_forbidden_pattern(&tmp, b"TUULIK_OAUTH_")
                .expect("empty scan"),
            ScanOutcome::Empty
        );

        fs::write(tmp.join("index.html"), "<html><body>ok</body></html>")
            .expect("write html");
        fs::write(assets.join("app.js"), "console.log('clean');")
            .expect("write clean js");

        assert_eq!(
            scan_dir_for_forbidden_pattern(&tmp, b"TUULIK_OAUTH_")
                .expect("clean scan"),
            ScanOutcome::Clean
        );

        let leaked = assets.join("leaked.js");
        fs::write(&leaked, "const id = 'TUULIK_OAUTH_GMAIL_CLIENT_SECRET';")
            .expect("write leaked js");
        let hit = scan_dir_for_forbidden_pattern(&tmp, b"TUULIK_OAUTH_")
            .expect("leak scan");
        assert_eq!(hit, ScanOutcome::Hit(leaked));

        let _ = fs::remove_dir_all(&tmp);
    }
}
