//! Release changelog extraction, version bumping, and tagging utilities.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

const NOTES_USAGE: &str = "\
usage: cargo xtask release-notes --version <V> [--changelog CHANGELOG.md] [--out <path>]
";

const PREP_USAGE: &str = "\
usage: cargo xtask release-prep <version> [--changelog CHANGELOG.md] [--dry-run]
";

const TAG_USAGE: &str = "\
usage: cargo xtask release-tag <version> [--remote <name>] [--push] [--skip-ci-check]
";

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ReleaseTagOptions {
    pub version: String,
    pub remote: String,
    pub push: bool,
    pub skip_ci_check: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GhCiRun {
    pub database_id: u64,
    pub status: String,
    #[serde(default)]
    pub conclusion: Option<String>,
    pub url: String,
    #[serde(default)]
    pub event: String,
}

/// Extracts the Markdown release notes body for `version` from `changelog`.
pub(crate) fn extract_release_notes(
    changelog: &str,
    version: &str,
) -> Result<String, String> {
    let target = normalize_version_tag(version)?;
    let mut collecting = false;
    let mut lines: Vec<&str> = Vec::new();

    for line in changelog.lines() {
        if let Some(heading_ver) = parse_section_heading_version(line) {
            if collecting {
                break;
            }
            if heading_ver == target {
                collecting = true;
            }
            continue;
        }
        if collecting {
            if is_link_reference_line(line) {
                break;
            }
            lines.push(line);
        }
    }

    if !collecting {
        return Err(format!("version `{target}` not found in changelog"));
    }

    let start = lines.iter().position(|l| !l.trim().is_empty());
    let end = lines.iter().rposition(|l| !l.trim().is_empty());
    let (Some(start), Some(end)) = (start, end) else {
        return Err(format!("release notes for `{target}` are empty"));
    };

    Ok(lines.get(start..=end).unwrap_or(&[]).join("\n"))
}

/// Updates `[workspace.package] version = "..."` in `Cargo.toml` text.
pub(crate) fn update_workspace_version(
    cargo_toml: &str,
    new_version: &str,
) -> Result<String, String> {
    let parsed = semver::Version::parse(new_version.trim())
        .map_err(|err| format!("invalid SemVer `{new_version}`: {err}"))?;
    let normalized = parsed.to_string();

    let mut in_workspace_pkg = false;
    let mut updated = false;
    let mut out_lines: Vec<String> = Vec::new();

    for line in cargo_toml.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_workspace_pkg = trimmed == "[workspace.package]";
            out_lines.push(line.to_owned());
            continue;
        }
        if in_workspace_pkg
            && !updated
            && let Some((key, _)) = trimmed.split_once('=')
            && key.trim() == "version"
        {
            out_lines.push(format!("version = \"{normalized}\""));
            updated = true;
            continue;
        }
        out_lines.push(line.to_owned());
    }

    if !updated {
        return Err(
            "could not find `version = \"...\"` under `[workspace.package]`"
                .into(),
        );
    }

    let mut result = out_lines.join("\n");
    if cargo_toml.ends_with('\n') {
        result.push('\n');
    }
    Ok(result)
}

/// Updates `"version": "..."` in a JSON manifest while preserving formatting.
pub(crate) fn update_json_version(
    json_text: &str,
    new_version: &str,
) -> Result<String, String> {
    let parsed = semver::Version::parse(new_version.trim())
        .map_err(|err| format!("invalid SemVer `{new_version}`: {err}"))?;
    let normalized = parsed.to_string();

    let mut updated = false;
    let mut out_lines: Vec<String> = Vec::new();
    for line in json_text.lines() {
        let trimmed = line.trim_start();
        if !updated && trimmed.starts_with("\"version\"") {
            let indent_len = line.len() - trimmed.len();
            let indent = &line[..indent_len];
            let trailing_comma = if trimmed.trim_end().ends_with(',') {
                ","
            } else {
                ""
            };
            out_lines.push(format!(
                "{indent}\"version\": \"{normalized}\"{trailing_comma}"
            ));
            updated = true;
            continue;
        }
        out_lines.push(line.to_owned());
    }

    if !updated {
        return Err("could not find `\"version\": \"...\"` field".into());
    }

    let mut result = out_lines.join("\n");
    if json_text.ends_with('\n') {
        result.push('\n');
    }
    Ok(result)
}

/// Reads top-level `"version": "..."` from JSON text.
pub(crate) fn read_json_version(json_text: &str) -> Result<String, String> {
    let parsed: serde_json::Value = serde_json::from_str(json_text)
        .map_err(|err| format!("invalid JSON manifest: {err}"))?;
    parsed
        .get("version")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|val| !val.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| "missing non-empty `\"version\"` field".into())
}

/// Inserts a new release section at the top of `CHANGELOG.md` text if missing.
pub(crate) fn prepend_changelog_draft(
    changelog: &str,
    version: &str,
    date_ymd: &str,
    body: &str,
) -> Result<String, String> {
    let target = normalize_version_tag(version)?;
    for line in changelog.lines() {
        if parse_section_heading_version(line) == Some(target) {
            return Err(format!(
                "version `{target}` already exists in changelog"
            ));
        }
    }

    let section = format!("## [{target}] - {date_ymd}\n\n{}\n", body.trim());

    let mut lines: Vec<&str> = changelog.lines().collect();
    let insert_idx = lines
        .iter()
        .position(|line| parse_section_heading_version(line).is_some())
        .unwrap_or(lines.len());

    let before = lines.drain(..insert_idx).collect::<Vec<_>>().join("\n");
    let after = lines.join("\n");

    let mut out = String::new();
    if before.trim().is_empty() {
        out.push_str("# Changelog\n\n");
    } else {
        out.push_str(before.trim_end());
        out.push_str("\n\n");
    }
    out.push_str(&section);
    if !after.trim().is_empty() {
        out.push('\n');
        out.push_str(after.trim_start_matches('\n'));
        out.push('\n');
    }
    Ok(out)
}

/// Converts UNIX epoch seconds to `(year, month, day)` in UTC.
pub(crate) const fn unix_secs_to_ymd(secs: u64) -> (i64, u32, u32) {
    let days = (secs / 86_400).cast_signed();
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m as u32, d as u32)
}

/// Converts UNIX epoch seconds to an RFC 3339 UTC timestamp string.
pub(crate) fn unix_secs_to_rfc3339(secs: u64) -> String {
    let (year, month, day) = unix_secs_to_ymd(secs);
    let day_secs = secs % 86_400;
    let hour = day_secs / 3_600;
    let minute = (day_secs % 3_600) / 60;
    let second = day_secs % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Returns current UNIX epoch seconds.
pub(crate) fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Entry point for `cargo xtask release-notes`.
pub(crate) fn release_notes(args: &[String]) -> Result<(), String> {
    if args
        .first()
        .is_some_and(|a| matches!(a.as_str(), "-h" | "--help" | "help"))
    {
        println!("{NOTES_USAGE}");
        return Ok(());
    }

    let mut version: Option<String> = None;
    let mut changelog = PathBuf::from("CHANGELOG.md");
    let mut out: Option<PathBuf> = None;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--version" => {
                version = Some(next_arg(&mut iter, "--version")?.to_owned());
            }
            "--changelog" => {
                changelog = PathBuf::from(next_arg(&mut iter, "--changelog")?);
            }
            "--out" => out = Some(PathBuf::from(next_arg(&mut iter, "--out")?)),
            other => {
                return Err(format!("unknown release-notes option `{other}`"));
            }
        }
    }

    let version = version.ok_or("--version is required")?;
    let changelog_path = resolve_default_path(&changelog, "CHANGELOG.md");
    let raw = fs::read_to_string(&changelog_path).map_err(|err| {
        format!("cannot read {}: {err}", changelog_path.display())
    })?;
    let notes = extract_release_notes(&raw, &version)?;

    if let Some(out_path) = out {
        if let Some(parent) = out_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|err| {
                format!("cannot create {}: {err}", parent.display())
            })?;
        }
        fs::write(&out_path, format!("{notes}\n")).map_err(|err| {
            format!("cannot write {}: {err}", out_path.display())
        })?;
        println!("{}", out_path.display());
    } else {
        println!("{notes}");
    }
    Ok(())
}

/// Entry point for `cargo xtask release-prep`.
pub(crate) fn release_prep(args: &[String]) -> Result<(), String> {
    if args
        .first()
        .is_some_and(|a| matches!(a.as_str(), "-h" | "--help" | "help"))
    {
        println!("{PREP_USAGE}");
        return Ok(());
    }

    let mut version: Option<String> = None;
    let mut changelog = workspace_root().join("CHANGELOG.md");
    let mut cargo_toml = workspace_root().join("Cargo.toml");
    let mut web_pkg = workspace_root().join("apps/web/package.json");
    let mut tauri_conf =
        workspace_root().join("crates/tuulik-app/tauri.conf.json");
    let mut dry_run = false;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--changelog" => {
                changelog = PathBuf::from(next_arg(&mut iter, "--changelog")?);
            }
            "--cargo-toml" => {
                cargo_toml =
                    PathBuf::from(next_arg(&mut iter, "--cargo-toml")?);
            }
            "--web-package" => {
                web_pkg = PathBuf::from(next_arg(&mut iter, "--web-package")?);
            }
            "--tauri-conf" => {
                tauri_conf =
                    PathBuf::from(next_arg(&mut iter, "--tauri-conf")?);
            }
            "--dry-run" => dry_run = true,
            other if other.starts_with('-') => {
                return Err(format!("unknown release-prep option `{other}`"));
            }
            positional => {
                if version.is_some() {
                    return Err(format!(
                        "unexpected extra positional argument `{positional}`"
                    ));
                }
                version = Some(positional.to_owned());
            }
        }
    }

    let raw_version = version.ok_or("<version> is required")?;
    let parsed = semver::Version::parse(raw_version.trim())
        .map_err(|err| format!("invalid SemVer `{raw_version}`: {err}"))?;
    let version_str = parsed.to_string();

    let cargo_raw = fs::read_to_string(&cargo_toml).map_err(|err| {
        format!("cannot read {}: {err}", cargo_toml.display())
    })?;
    let updated_cargo = update_workspace_version(&cargo_raw, &version_str)?;

    let web_raw = fs::read_to_string(&web_pkg)
        .map_err(|err| format!("cannot read {}: {err}", web_pkg.display()))?;
    let updated_web = update_json_version(&web_raw, &version_str)?;

    let tauri_raw = fs::read_to_string(&tauri_conf).map_err(|err| {
        format!("cannot read {}: {err}", tauri_conf.display())
    })?;
    let updated_tauri = update_json_version(&tauri_raw, &version_str)?;

    let existing_changelog = if changelog.exists() {
        fs::read_to_string(&changelog).map_err(|err| {
            format!("cannot read {}: {err}", changelog.display())
        })?
    } else {
        "# Changelog\n\nAll notable changes to Tuulik are documented in this file.\n"
            .to_owned()
    };

    let already_exists = existing_changelog.lines().any(|l| {
        parse_section_heading_version(l) == Some(version_str.as_str())
    });

    let (year, month, day) = unix_secs_to_ymd(now_unix_secs());
    let date_ymd = format!("{year:04}-{month:02}-{day:02}");

    if dry_run {
        println!(
            "dry-run: would set version = \"{version_str}\" in {}, {}, and {}",
            cargo_toml.display(),
            web_pkg.display(),
            tauri_conf.display()
        );
        if already_exists {
            println!(
                "dry-run: {} already contains [{version_str}]",
                changelog.display()
            );
        } else {
            println!(
                "dry-run: would prepend [{version_str}] - {date_ymd} to {}",
                changelog.display()
            );
        }
        return Ok(());
    }

    fs::write(&cargo_toml, updated_cargo).map_err(|err| {
        format!("cannot write {}: {err}", cargo_toml.display())
    })?;
    fs::write(&web_pkg, updated_web)
        .map_err(|err| format!("cannot write {}: {err}", web_pkg.display()))?;
    fs::write(&tauri_conf, updated_tauri).map_err(|err| {
        format!("cannot write {}: {err}", tauri_conf.display())
    })?;

    if !already_exists && !try_git_cliff_prepend(&changelog, &version_str) {
        let draft_body =
            format!("### Changes\n\n- Prepare release `{version_str}`.");
        let updated_changelog = prepend_changelog_draft(
            &existing_changelog,
            &version_str,
            &date_ymd,
            &draft_body,
        )?;
        fs::write(&changelog, updated_changelog).map_err(|err| {
            format!("cannot write {}: {err}", changelog.display())
        })?;
    }

    println!("prepared release {version_str}");
    Ok(())
}

/// Parses CLI options for `cargo xtask release-tag`.
pub(crate) fn parse_release_tag_args(
    args: &[String],
) -> Result<Option<ReleaseTagOptions>, String> {
    let mut version: Option<String> = None;
    let mut remote = "origin".to_owned();
    let mut push = false;
    let mut skip_ci_check = false;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--remote" => {
                next_arg(&mut iter, "--remote")?.clone_into(&mut remote);
            }
            "--push" => push = true,
            "--skip-ci-check" => skip_ci_check = true,
            "-h" | "--help" | "help" => {
                println!("{TAG_USAGE}");
                return Ok(None);
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown release-tag option `{other}`"));
            }
            positional => {
                if version.is_some() {
                    return Err(format!(
                        "unexpected extra positional argument `{positional}`"
                    ));
                }
                version = Some(positional.to_owned());
            }
        }
    }

    let raw_version = version.ok_or("<version> is required")?;
    let parsed = semver::Version::parse(raw_version.trim())
        .map_err(|err| format!("invalid SemVer `{raw_version}`: {err}"))?;
    Ok(Some(ReleaseTagOptions {
        version: parsed.to_string(),
        remote,
        push,
        skip_ci_check,
    }))
}

/// Reads `[workspace.package].version` from `Cargo.toml` text.
pub(crate) fn read_workspace_version(
    cargo_toml: &str,
) -> Result<String, String> {
    let mut in_workspace_pkg = false;
    for line in cargo_toml.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_workspace_pkg = trimmed == "[workspace.package]";
            continue;
        }
        if !in_workspace_pkg {
            continue;
        }
        let Some((key, rhs)) = trimmed.split_once('=') else {
            continue;
        };
        if key.trim() != "version" {
            continue;
        }
        let val = rhs.trim();
        if let Some(rest) = val.strip_prefix('"')
            && let Some((ver, _)) = rest.split_once('"')
        {
            return Ok(ver.to_owned());
        }
        if let Some(rest) = val.strip_prefix('\'')
            && let Some((ver, _)) = rest.split_once('\'')
        {
            return Ok(ver.to_owned());
        }
    }
    Err("could not find `version = \"...\"` under `[workspace.package]`".into())
}

/// Verifies that `[workspace.package].version` matches `expected_version`.
pub(crate) fn verify_workspace_version(
    cargo_toml: &str,
    expected_version: &str,
) -> Result<(), String> {
    let actual = read_workspace_version(cargo_toml)?;
    if actual != expected_version {
        return Err(format!(
            "Cargo.toml [workspace.package].version is `{actual}`, \
             expected `{expected_version}`"
        ));
    }
    Ok(())
}

/// Selects a passing CI workflow run from `gh run list --json ...` output.
pub(crate) fn select_ci_run_verdict(
    runs_json: &str,
    commit_sha: &str,
) -> Result<GhCiRun, String> {
    let runs: Vec<GhCiRun> =
        serde_json::from_str(runs_json).map_err(|err| {
            format!("could not parse `gh run list` JSON output: {err}")
        })?;
    if runs.is_empty() {
        return Err(format!(
            "no CI workflow runs found for commit `{commit_sha}`; push to \
             remote and wait for CI, or pass --skip-ci-check"
        ));
    }

    let is_completed_success = |run: &&GhCiRun| {
        run.status.eq_ignore_ascii_case("completed")
            && run
                .conclusion
                .as_deref()
                .is_some_and(|c| c.eq_ignore_ascii_case("success"))
    };

    if let Some(preferred) = runs.iter().find(|r| {
        is_completed_success(r)
            && matches!(r.event.as_str(), "push" | "workflow_dispatch")
    }) {
        return Ok(preferred.clone());
    }

    if let Some(any_success) = runs.iter().find(is_completed_success) {
        return Ok(any_success.clone());
    }

    if let Some(active) = runs
        .iter()
        .find(|r| !r.status.eq_ignore_ascii_case("completed"))
    {
        return Err(format!(
            "CI run {} for commit `{commit_sha}` has status `{}` ({}); wait \
             for completion before tagging",
            active.database_id, active.status, active.url
        ));
    }

    let Some(failed) = runs.first() else {
        return Err(format!("no CI runs found for commit `{commit_sha}`"));
    };
    let conclusion = failed.conclusion.as_deref().unwrap_or("unknown");
    Err(format!(
        "CI run {} for commit `{commit_sha}` did not succeed (status: `{}`, \
         conclusion: `{conclusion}`): {}",
        failed.database_id, failed.status, failed.url
    ))
}

fn git_output(repo_root: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .current_dir(repo_root)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|err| {
            format!("could not run `git {}`: {err}", args.join(" "))
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "`git {}` failed: {}",
            args.join(" "),
            stderr.trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn git_tag_exists(repo_root: &Path, tag_name: &str) -> Result<bool, String> {
    let ref_name = format!("refs/tags/{tag_name}");
    let status = Command::new("git")
        .current_dir(repo_root)
        .args(["rev-parse", "-q", "--verify", &ref_name])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|err| format!("could not run `git rev-parse`: {err}"))?;
    Ok(status.success())
}

fn check_gh_ci_for_commit(
    repo_root: &Path,
    commit_sha: &str,
) -> Result<GhCiRun, String> {
    let output = Command::new("gh")
        .current_dir(repo_root)
        .args([
            "run",
            "list",
            "--commit",
            commit_sha,
            "--workflow",
            "CI",
            "--limit",
            "10",
            "--json",
            "databaseId,status,conclusion,url,event",
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|err| {
            format!(
                "could not run `gh run list` (install GitHub CLI or pass \
                 --skip-ci-check): {err}"
            )
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("`gh run list` failed: {}", stderr.trim()));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    select_ci_run_verdict(&stdout, commit_sha)
}

/// Entry point for `cargo xtask release-tag`.
pub(crate) fn release_tag(args: &[String]) -> Result<(), String> {
    let Some(opts) = parse_release_tag_args(args)? else {
        return Ok(());
    };
    let repo_root = workspace_root();
    let tag_name = format!("v{}", opts.version);

    if git_tag_exists(&repo_root, &tag_name)? {
        return Err(format!("tag `{tag_name}` already exists locally"));
    }

    let porcelain = git_output(&repo_root, &["status", "--porcelain"])?;
    if !porcelain.trim().is_empty() {
        return Err(
            "working tree is not clean; commit or stash changes before tagging"
                .into(),
        );
    }

    let cargo_path = repo_root.join("Cargo.toml");
    let cargo_raw = fs::read_to_string(&cargo_path).map_err(|err| {
        format!("cannot read {}: {err}", cargo_path.display())
    })?;
    verify_workspace_version(&cargo_raw, &opts.version)?;

    let web_path = repo_root.join("apps/web/package.json");
    let web_raw = fs::read_to_string(&web_path)
        .map_err(|err| format!("cannot read {}: {err}", web_path.display()))?;
    let web_version = read_json_version(&web_raw)?;
    if web_version != opts.version {
        return Err(format!(
            "apps/web/package.json version is `{web_version}`, expected `{}`",
            opts.version
        ));
    }

    let tauri_path = repo_root.join("crates/tuulik-app/tauri.conf.json");
    let tauri_raw = fs::read_to_string(&tauri_path).map_err(|err| {
        format!("cannot read {}: {err}", tauri_path.display())
    })?;
    let tauri_version = read_json_version(&tauri_raw)?;
    if tauri_version != opts.version {
        return Err(format!(
            "crates/tuulik-app/tauri.conf.json version is `{tauri_version}`, \
             expected `{}`",
            opts.version
        ));
    }

    let changelog_path = repo_root.join("CHANGELOG.md");
    let changelog_raw = fs::read_to_string(&changelog_path).map_err(|err| {
        format!("cannot read {}: {err}", changelog_path.display())
    })?;
    extract_release_notes(&changelog_raw, &opts.version)?;

    crate::lint()?;
    crate::check_core()?;

    if !opts.skip_ci_check {
        let sha = git_output(&repo_root, &["rev-parse", "HEAD"])?;
        let sha = sha.trim();
        let ci_run = check_gh_ci_for_commit(&repo_root, sha)?;
        println!(
            "verified CI run {} ({}, {}) for commit {sha}",
            ci_run.database_id, ci_run.event, ci_run.url
        );
    }

    let branch = if opts.push {
        let raw =
            git_output(&repo_root, &["rev-parse", "--abbrev-ref", "HEAD"])?;
        let name = raw.trim().to_owned();
        if name.is_empty() || name == "HEAD" {
            return Err(
                "cannot push from detached HEAD; check out a branch first"
                    .into(),
            );
        }
        Some(name)
    } else {
        None
    };

    let msg = format!("Release {tag_name}");
    git_output(&repo_root, &["tag", "-a", &tag_name, "-m", &msg])?;
    println!("created tag {tag_name}");

    if let Some(branch_name) = branch {
        git_output(&repo_root, &["push", &opts.remote, &branch_name])?;
        let tag_ref = format!("refs/tags/{tag_name}");
        git_output(&repo_root, &["push", &opts.remote, &tag_ref])?;
        println!("pushed {branch_name} and {tag_name} to {}", opts.remote);
    }

    Ok(())
}

fn try_git_cliff_prepend(changelog: &Path, version: &str) -> bool {
    let repo_root = workspace_root();
    try_git_cliff_prepend_with("git-cliff", &repo_root, changelog, version)
}

fn try_git_cliff_prepend_with(
    bin: &str,
    repo_root: &Path,
    changelog_path: &Path,
    version: &str,
) -> bool {
    let tag = format!("v{version}");
    let mut cmd = Command::new(bin);
    cmd.current_dir(repo_root);
    let config_path = repo_root.join("cliff.toml");
    if config_path.is_file() {
        cmd.arg("--config").arg(config_path);
    }
    let output = cmd
        .arg("--unreleased")
        .arg("--tag")
        .arg(&tag)
        .arg("--prepend")
        .arg(changelog_path)
        .stdin(Stdio::null())
        .output();
    let Ok(out) = output else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    fs::read_to_string(changelog_path)
        .is_ok_and(|updated| extract_release_notes(&updated, version).is_ok())
}

fn normalize_version_tag(raw: &str) -> Result<&str, String> {
    let trimmed = raw.trim();
    let stripped = trimmed.strip_prefix('v').unwrap_or(trimmed);
    if stripped.is_empty() || stripped.chars().any(char::is_whitespace) {
        return Err(format!("invalid version `{raw}`"));
    }
    Ok(stripped)
}

fn parse_section_heading_version(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("## ")?.trim_start();
    let token = if let Some(after_open) = rest.strip_prefix('[') {
        after_open.split(']').next()?
    } else {
        rest.split_whitespace().next()?
    };
    let trimmed = token.trim();
    let clean = trimmed.strip_prefix('v').unwrap_or(trimmed);
    if clean.is_empty() || clean.eq_ignore_ascii_case("unreleased") {
        None
    } else {
        Some(clean)
    }
}

fn is_link_reference_line(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.starts_with('[') && trimmed.contains("]: ")
}

fn next_arg<'a>(
    iter: &mut std::slice::Iter<'a, String>,
    flag: &str,
) -> Result<&'a str, String> {
    iter.next()
        .map(String::as_str)
        .filter(|val| !val.is_empty())
        .ok_or_else(|| format!("{flag} requires a non-empty value"))
}

fn resolve_default_path(path: &Path, default_name: &str) -> PathBuf {
    if path == Path::new(default_name) && !path.exists() {
        workspace_root().join(default_name)
    } else {
        path.to_path_buf()
    }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    const SAMPLE_CHANGELOG: &str = "\
# Changelog

All notable changes to Tuulik are documented in this file.

## [1.0.0] - 2026-12-11

### Features

- Ship the first stable **Tuulik 1.0.0** release.

## [0.1.0-beta.4] - 2026-12-09

### Fixes

- Keep Lexical compose toolbar tooltips non-blocking.
";

    #[test]
    fn extracts_release_notes_for_stable_and_beta_versions() {
        let stable =
            extract_release_notes(SAMPLE_CHANGELOG, "1.0.0").expect("stable");
        assert!(stable.contains("### Features"));
        assert!(stable.contains("Tuulik 1.0.0"));
        assert!(!stable.contains("0.1.0-beta.4"));

        let beta = extract_release_notes(SAMPLE_CHANGELOG, "v0.1.0-beta.4")
            .expect("beta");
        assert!(beta.contains("Lexical compose toolbar tooltips"));

        assert!(extract_release_notes(SAMPLE_CHANGELOG, "9.9.9").is_err());
    }

    #[test]
    fn updates_workspace_and_json_versions_cleanly() {
        let cargo = "\
[workspace]
members = [\"xtask\"]

[workspace.package]
version = \"0.1.0-beta.4\"
edition = \"2024\"
";
        let updated_cargo =
            update_workspace_version(cargo, "1.0.0").expect("cargo bump");
        assert!(updated_cargo.contains("version = \"1.0.0\""));
        assert_eq!(
            read_workspace_version(&updated_cargo).expect("read"),
            "1.0.0"
        );

        let pkg_json = "{\n  \"name\": \"@tuulik/web\",\n  \"version\": \"0.1.0-beta.4\",\n  \"private\": true\n}\n";
        let updated_json =
            update_json_version(pkg_json, "1.0.0").expect("json bump");
        assert!(updated_json.contains("\"version\": \"1.0.0\","));
        assert_eq!(read_json_version(&updated_json).expect("read"), "1.0.0");
    }

    #[test]
    fn prepends_changelog_draft_without_duplication() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("CHANGELOG.md");
        let updated = prepend_changelog_draft(
            SAMPLE_CHANGELOG,
            "1.1.0",
            "2026-12-12",
            "### Features\n\n- Next release.",
        )
        .expect("prepend");
        fs::write(&path, &updated).expect("write");
        let roundtrip = fs::read_to_string(&path).expect("read");
        assert!(extract_release_notes(&roundtrip, "1.1.0").is_ok());
        assert!(
            prepend_changelog_draft(&roundtrip, "1.0.0", "2026-12-11", "x")
                .is_err()
        );
    }

    #[test]
    fn formats_unix_timestamps_to_ymd_and_rfc3339() {
        assert_eq!(unix_secs_to_ymd(0), (1970, 1, 1));
        assert_eq!(unix_secs_to_rfc3339(1_733_961_600), "2024-12-12T00:00:00Z");
    }
}
