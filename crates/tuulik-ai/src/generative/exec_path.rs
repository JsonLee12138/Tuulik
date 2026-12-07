//! Desktop subprocess executable and `PATH` resolution helpers
//! (`feature = "ai-cli"`).
//!
//! macOS/Linux/Windows GUI bundles launch with a minimal `PATH` (for example
//! `/usr/bin:/bin:/usr/sbin:/sbin` on macOS) that omits user-local binaries
//! such as `~/.local/bin/agy` or `/opt/homebrew/bin/codex`. This module
//! locates the requested binary across standard desktop directories and
//! (on Unix) a cached read-only login shell `PATH` without ever executing
//! user commands through a shell.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
#[cfg(unix)]
use std::sync::OnceLock;
use std::time::{Duration, Instant};

#[cfg(unix)]
static LOGIN_SHELL_PATH: OnceLock<Option<String>> = OnceLock::new();

/// Resolved subprocess target: executable path (either canonicalized path or
/// original command string) paired with an augmented `PATH` value suitable for
/// `Command::env("PATH", ...)`.
#[derive(Clone, Debug)]
pub struct ResolvedExecutable {
    pub program: PathBuf,
    pub path_env: OsString,
}

/// Resolve `raw_program` and construct an augmented `PATH` for desktop child
/// processes (`agy`, `codex`, `claude`, `grok`, etc.).
pub fn resolve_executable_and_path(raw_program: &str) -> ResolvedExecutable {
    let trimmed = raw_program.trim();
    let candidate_dirs = collect_search_dirs(trimmed);
    let path_env = join_dedup_paths(&candidate_dirs);

    let program = if has_path_separator(trimmed) {
        expand_tilde_prefix(trimmed)
    } else {
        find_executable_in_dirs(trimmed, &candidate_dirs)
            .unwrap_or_else(|| PathBuf::from(trimmed))
    };

    ResolvedExecutable { program, path_env }
}

fn has_path_separator(raw: &str) -> bool {
    raw.contains('/') || raw.contains('\\')
}

fn expand_tilde_prefix(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/")
        && let Some(home) = home_dir()
    {
        return home.join(rest);
    }
    PathBuf::from(raw)
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn collect_search_dirs(raw_program: &str) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(existing) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&existing));
    }

    dirs.extend(well_known_desktop_dirs());

    // Only invoke the login shell lookup if `raw_program` is a bare binary
    // name and was not already found in PATH or well-known directories.
    if !raw_program.is_empty()
        && !has_path_separator(raw_program)
        && find_executable_in_dirs(raw_program, &dirs).is_none()
        && let Some(shell_path) = read_login_shell_path()
    {
        dirs.extend(std::env::split_paths(&shell_path));
    }

    dedup_paths(dirs)
}

fn well_known_desktop_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let home = home_dir();

    #[cfg(unix)]
    {
        if let Some(h) = &home {
            out.push(h.join(".local/bin"));
            out.push(h.join(".cargo/bin"));
            out.push(h.join(".bun/bin"));
            out.push(h.join(".npm-global/bin"));
            out.push(h.join(".volta/bin"));
            out.push(h.join(".asdf/shims"));
            out.push(h.join(".mise/shims"));
            out.push(h.join(".local/share/pnpm"));
            out.push(h.join("Library/pnpm"));
            out.push(h.join("bin"));
        }
        out.push(PathBuf::from("/opt/homebrew/bin"));
        out.push(PathBuf::from("/opt/homebrew/sbin"));
        out.push(PathBuf::from("/usr/local/bin"));
        out.push(PathBuf::from(
            "/Applications/Antigravity.app/Contents/Resources/app/bin",
        ));
        out.push(PathBuf::from("/usr/bin"));
        out.push(PathBuf::from("/bin"));
        out.push(PathBuf::from("/usr/sbin"));
        out.push(PathBuf::from("/sbin"));
    }

    #[cfg(windows)]
    {
        if let Some(h) = &home {
            out.push(h.join(".local").join("bin"));
            out.push(h.join(".cargo").join("bin"));
            out.push(h.join(".bun").join("bin"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let p = PathBuf::from(local);
            out.push(p.join("Programs").join("antigravity").join("bin"));
            out.push(p.join("pnpm"));
        }
        if let Some(appdata) = std::env::var_os("APPDATA") {
            out.push(PathBuf::from(appdata).join("npm"));
        }
    }

    out
}

fn dedup_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(paths.len());
    for dir in paths {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let key = dir.to_string_lossy().into_owned();
        if seen.insert(key) {
            out.push(dir);
        }
    }
    out
}

fn join_dedup_paths(dirs: &[PathBuf]) -> OsString {
    std::env::join_paths(dirs)
        .unwrap_or_else(|_| std::env::var_os("PATH").unwrap_or_default())
}

fn find_executable_in_dirs(program: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    for dir in dirs {
        let candidate = dir.join(program);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            if candidate.extension().is_none() {
                for ext in ["exe", "cmd", "bat"] {
                    let with_ext = dir.join(format!("{program}.{ext}"));
                    if is_executable_file(&with_ext) {
                        return Some(with_ext);
                    }
                }
            }
        }
    }
    None
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(unix)]
fn read_login_shell_path() -> Option<String> {
    LOGIN_SHELL_PATH
        .get_or_init(|| {
            let shell = std::env::var("SHELL")
                .ok()
                .map(|s| s.trim().to_owned())
                .filter(|s| {
                    matches!(
                        Path::new(s).file_name().and_then(|n| n.to_str()),
                        Some("zsh" | "bash" | "sh" | "fish")
                    )
                })
                .unwrap_or_else(|| "/bin/sh".to_owned());

            let mut child = Command::new(shell)
                .args(["-lc", "printf '%s' \"$PATH\""])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .ok()?;

            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        if !status.success() {
                            return None;
                        }
                        let output = child.wait_with_output().ok()?;
                        let text = String::from_utf8_lossy(&output.stdout)
                            .trim()
                            .to_owned();
                        return (!text.is_empty()).then_some(text);
                    }
                    Ok(None) => {
                        if Instant::now() >= deadline {
                            let _ = child.kill();
                            let _ = child.wait();
                            return None;
                        }
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    Err(_) => {
                        let _ = child.kill();
                        let _ = child.wait();
                        return None;
                    }
                }
            }
        })
        .clone()
}

#[cfg(not(unix))]
fn read_login_shell_path() -> Option<String> {
    let _ = (
        Command::new(""),
        Stdio::null(),
        Duration::ZERO,
        Instant::now(),
    );
    None
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use tempfile::TempDir;

    #[test]
    fn finds_executable_in_extra_search_dirs_even_when_not_in_path() {
        let dir = TempDir::new().expect("tempdir");
        let bin_path = dir.path().join("custom-agy-test");
        fs::write(&bin_path, "#!/bin/sh\necho ok\n").expect("write");
        let mut perms = fs::metadata(&bin_path).expect("meta").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&bin_path, perms).expect("chmod");

        let found = find_executable_in_dirs(
            "custom-agy-test",
            &[dir.path().to_path_buf()],
        );
        assert_eq!(found, Some(bin_path));
    }
}
