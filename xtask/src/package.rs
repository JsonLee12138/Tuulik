//! Cross-platform packaging staging and SHA-256 checksum generation (`cargo
//! xtask package <linux-stage|windows-stage|checksums>`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{BufReader, Read as _};
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use ed25519_dalek::{Signer as _, SigningKey};
use sha2::{Digest as _, Sha256};

use crate::bundle::BundleChannel;

const DESKTOP_TEMPLATE: &str =
    include_str!("../../packaging/linux/tuulik.desktop.in");
const SERVICE_TEMPLATE: &str =
    include_str!("../../packaging/linux/tuulik-daemon.service.in");
const NFPM_TEMPLATE: &str = include_str!("../../packaging/linux/nfpm.yaml.in");
const APPRUN_SCRIPT: &str = include_str!("../../packaging/linux/AppRun");
const APPDATA_TEMPLATE: &str =
    include_str!("../../packaging/linux/tuulik.appdata.xml.in");
const WXS_TEMPLATE: &str =
    include_str!("../../packaging/windows/tuulik.wxs.in");
const ISS_TEMPLATE: &str =
    include_str!("../../packaging/windows/tuulik.iss.in");

const USAGE: &str = "\
usage: cargo xtask package <subcommand> [options]

subcommands:
  linux-stage    --channel <dev|beta|stable> --arch <x86_64|aarch64> --out <dir> [--bin-dir <dir>] [--version <V>]
  windows-stage  --channel <dev|beta|stable> --arch <x86_64|aarch64> --out <dir> [--bin-dir <dir>] [--version <V>]
  checksums      --dir <dist_dir>
  manifest       --version <V> --tag <T> --channel <stable|beta> --repo <owner/repo> --dir <dist_dir> --notes-file <path> --out <path> [--sign-key-env <ENV>] [--published-at <RFC3339>]
";

/// Target release CPU architecture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Arch {
    X86_64,
    Aarch64,
}

impl Arch {
    pub(crate) fn parse(value: &str) -> Result<Self, String> {
        match value.trim() {
            "x86_64" => Ok(Self::X86_64),
            "aarch64" => Ok(Self::Aarch64),
            other => Err(format!(
                "unsupported architecture `{other}` (expected x86_64 or aarch64)"
            )),
        }
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::X86_64 => "x86_64",
            Self::Aarch64 => "aarch64",
        }
    }

    pub(crate) const fn nfpm_arch(self) -> &'static str {
        match self {
            Self::X86_64 => "amd64",
            Self::Aarch64 => "arm64",
        }
    }

    pub(crate) const fn inno_arch(self) -> &'static str {
        match self {
            Self::X86_64 => "x64compatible",
            Self::Aarch64 => "arm64",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinuxStageOptions {
    pub channel: BundleChannel,
    pub arch: Arch,
    pub out: PathBuf,
    pub bin_dir: Option<PathBuf>,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WindowsStageOptions {
    pub channel: BundleChannel,
    pub arch: Arch,
    pub out: PathBuf,
    pub bin_dir: Option<PathBuf>,
    pub version: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ManifestChannel {
    Stable,
    Beta,
}

impl ManifestChannel {
    pub(crate) fn parse(value: &str) -> Result<Self, String> {
        match value.trim() {
            "stable" => Ok(Self::Stable),
            "beta" => Ok(Self::Beta),
            other => Err(format!(
                "unsupported channel `{other}` (expected stable or beta)"
            )),
        }
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Beta => "beta",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ManifestOptions {
    pub version: String,
    pub tag: String,
    pub channel: ManifestChannel,
    pub repo: String,
    pub dir: PathBuf,
    pub notes_file: PathBuf,
    pub out: PathBuf,
    pub sign_key_env: Option<String>,
    pub published_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct ManifestAsset {
    pub filename: String,
    pub path: String,
    pub fallback_url: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct ReleaseManifest {
    pub schema_version: u32,
    pub version: String,
    pub tag: String,
    pub channel: String,
    pub published_at: String,
    pub release_url: String,
    pub notes: String,
    pub assets: BTreeMap<String, ManifestAsset>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Subcommand {
    LinuxStage(LinuxStageOptions),
    WindowsStage(WindowsStageOptions),
    Checksums { dir: PathBuf },
    Manifest(ManifestOptions),
}

struct WindowsChannelGuids {
    app_id: &'static str,
    upgrade_code: &'static str,
    cli_comp: &'static str,
    gui_comp: &'static str,
    daemon_comp: &'static str,
    readme_comp: &'static str,
    license_comp: &'static str,
    shortcut_comp: &'static str,
    path_comp: &'static str,
}

const fn windows_channel_guids(channel: BundleChannel) -> WindowsChannelGuids {
    match channel {
        BundleChannel::Stable => WindowsChannelGuids {
            app_id: "9D2A6C14-4F81-4A1E-9B10-3C72A5E4F001",
            upgrade_code: "9D2A6C14-4F81-4A1E-9B10-3C72A5E4F001",
            cli_comp: "9D2A6C14-4F81-4A1E-9B10-3C72A5E4F101",
            gui_comp: "9D2A6C14-4F81-4A1E-9B10-3C72A5E4F102",
            daemon_comp: "9D2A6C14-4F81-4A1E-9B10-3C72A5E4F103",
            readme_comp: "9D2A6C14-4F81-4A1E-9B10-3C72A5E4F104",
            license_comp: "9D2A6C14-4F81-4A1E-9B10-3C72A5E4F105",
            shortcut_comp: "9D2A6C14-4F81-4A1E-9B10-3C72A5E4F106",
            path_comp: "9D2A6C14-4F81-4A1E-9B10-3C72A5E4F107",
        },
        BundleChannel::Dev => WindowsChannelGuids {
            app_id: "7B3E91F0-2C48-4B67-A4D1-8F50C9E2A003",
            upgrade_code: "7B3E91F0-2C48-4B67-A4D1-8F50C9E2A003",
            cli_comp: "7B3E91F0-2C48-4B67-A4D1-8F50C9E2A101",
            gui_comp: "7B3E91F0-2C48-4B67-A4D1-8F50C9E2A102",
            daemon_comp: "7B3E91F0-2C48-4B67-A4D1-8F50C9E2A103",
            readme_comp: "7B3E91F0-2C48-4B67-A4D1-8F50C9E2A104",
            license_comp: "7B3E91F0-2C48-4B67-A4D1-8F50C9E2A105",
            shortcut_comp: "7B3E91F0-2C48-4B67-A4D1-8F50C9E2A106",
            path_comp: "7B3E91F0-2C48-4B67-A4D1-8F50C9E2A107",
        },
    }
}

pub(crate) fn package(args: &[String]) -> Result<(), String> {
    if args
        .first()
        .is_some_and(|a| matches!(a.as_str(), "-h" | "--help" | "help"))
    {
        println!("{USAGE}");
        return Ok(());
    }
    match parse_args(args)? {
        Subcommand::LinuxStage(opts) => stage_linux(&opts),
        Subcommand::WindowsStage(opts) => stage_windows(&opts),
        Subcommand::Checksums { dir } => {
            let entries = generate_and_verify_checksums(&dir)?;
            for (name, hex) in entries {
                println!("{hex}  {name}");
            }
            Ok(())
        }
        Subcommand::Manifest(opts) => {
            build_and_write_manifest(&opts)?;
            println!("{}", opts.out.display());
            Ok(())
        }
    }
}

fn parse_args(args: &[String]) -> Result<Subcommand, String> {
    let Some((sub, rest)) = args.split_first() else {
        return Err(format!("missing package subcommand\n\n{USAGE}"));
    };
    match sub.as_str() {
        "linux-stage" => parse_linux_stage(rest).map(Subcommand::LinuxStage),
        "windows-stage" => {
            parse_windows_stage(rest).map(Subcommand::WindowsStage)
        }
        "checksums" => {
            parse_checksums(rest).map(|dir| Subcommand::Checksums { dir })
        }
        "manifest" => parse_manifest(rest).map(Subcommand::Manifest),
        other => {
            Err(format!("unknown package subcommand `{other}`\n\n{USAGE}"))
        }
    }
}

fn next_arg<'a>(
    iter: &mut std::slice::Iter<'a, String>,
    flag: &str,
) -> Result<&'a str, String> {
    iter.next()
        .map(String::as_str)
        .filter(|val| !val.trim().is_empty())
        .ok_or_else(|| format!("{flag} requires a non-empty value"))
}

fn parse_linux_stage(args: &[String]) -> Result<LinuxStageOptions, String> {
    let mut channel = None;
    let mut arch = None;
    let mut out = None;
    let mut bin_dir = None;
    let mut version = env!("CARGO_PKG_VERSION").to_owned();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--channel" => {
                channel = Some(BundleChannel::parse(next_arg(
                    &mut iter,
                    "--channel",
                )?)?);
            }
            "--arch" => {
                arch = Some(Arch::parse(next_arg(&mut iter, "--arch")?)?);
            }
            "--out" => out = Some(PathBuf::from(next_arg(&mut iter, "--out")?)),
            "--bin-dir" => {
                bin_dir =
                    Some(PathBuf::from(next_arg(&mut iter, "--bin-dir")?));
            }
            "--version" => {
                next_arg(&mut iter, "--version")?.clone_into(&mut version);
            }
            other => {
                return Err(format!("unknown linux-stage option `{other}`"));
            }
        }
    }
    Ok(LinuxStageOptions {
        channel: channel.ok_or("--channel is required")?,
        arch: arch.ok_or("--arch is required")?,
        out: out.ok_or("--out is required")?,
        bin_dir,
        version,
    })
}

fn parse_windows_stage(args: &[String]) -> Result<WindowsStageOptions, String> {
    let mut channel = None;
    let mut arch = None;
    let mut out = None;
    let mut bin_dir = None;
    let mut version = env!("CARGO_PKG_VERSION").to_owned();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--channel" => {
                channel = Some(BundleChannel::parse(next_arg(
                    &mut iter,
                    "--channel",
                )?)?);
            }
            "--arch" => {
                arch = Some(Arch::parse(next_arg(&mut iter, "--arch")?)?);
            }
            "--out" => out = Some(PathBuf::from(next_arg(&mut iter, "--out")?)),
            "--bin-dir" => {
                bin_dir =
                    Some(PathBuf::from(next_arg(&mut iter, "--bin-dir")?));
            }
            "--version" => {
                next_arg(&mut iter, "--version")?.clone_into(&mut version);
            }
            other => {
                return Err(format!("unknown windows-stage option `{other}`"));
            }
        }
    }
    Ok(WindowsStageOptions {
        channel: channel.ok_or("--channel is required")?,
        arch: arch.ok_or("--arch is required")?,
        out: out.ok_or("--out is required")?,
        bin_dir,
        version,
    })
}

fn parse_checksums(args: &[String]) -> Result<PathBuf, String> {
    let mut dir = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--dir" => dir = Some(PathBuf::from(next_arg(&mut iter, "--dir")?)),
            other => return Err(format!("unknown checksums option `{other}`")),
        }
    }
    dir.ok_or_else(|| "--dir is required".to_owned())
}

fn parse_manifest(args: &[String]) -> Result<ManifestOptions, String> {
    let mut version = None;
    let mut tag = None;
    let mut channel = None;
    let mut repo = None;
    let mut dir = None;
    let mut notes_file = None;
    let mut out = None;
    let mut sign_key_env = None;
    let mut published_at = None;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--version" => {
                version = Some(next_arg(&mut iter, "--version")?.to_owned());
            }
            "--tag" => tag = Some(next_arg(&mut iter, "--tag")?.to_owned()),
            "--channel" => {
                channel = Some(ManifestChannel::parse(next_arg(
                    &mut iter,
                    "--channel",
                )?)?);
            }
            "--repo" => repo = Some(next_arg(&mut iter, "--repo")?.to_owned()),
            "--dir" => dir = Some(PathBuf::from(next_arg(&mut iter, "--dir")?)),
            "--notes-file" => {
                notes_file =
                    Some(PathBuf::from(next_arg(&mut iter, "--notes-file")?));
            }
            "--out" => out = Some(PathBuf::from(next_arg(&mut iter, "--out")?)),
            "--sign-key-env" => {
                sign_key_env =
                    Some(next_arg(&mut iter, "--sign-key-env")?.to_owned());
            }
            "--published-at" => {
                published_at =
                    Some(next_arg(&mut iter, "--published-at")?.to_owned());
            }
            other => return Err(format!("unknown manifest option `{other}`")),
        }
    }

    Ok(ManifestOptions {
        version: version.ok_or("--version is required")?,
        tag: tag.ok_or("--tag is required")?,
        channel: channel.ok_or("--channel is required")?,
        repo: repo.ok_or("--repo is required")?,
        dir: dir.ok_or("--dir is required")?,
        notes_file: notes_file.ok_or("--notes-file is required")?,
        out: out.ok_or("--out is required")?,
        sign_key_env,
        published_at,
    })
}

/// Signs raw manifest UTF-8 bytes with a base64-encoded 32-byte Ed25519 seed.
pub(crate) fn sign_manifest_bytes(
    bytes: &[u8],
    seed_b64: &str,
) -> Result<String, String> {
    let decoded = BASE64
        .decode(seed_b64.trim())
        .map_err(|err| format!("invalid base64 signing key: {err}"))?;
    let seed: [u8; 32] = decoded.try_into().map_err(|v: Vec<u8>| {
        format!(
            "Ed25519 signing seed must be 32 bytes, got {} bytes",
            v.len()
        )
    })?;
    let signing_key = SigningKey::from_bytes(&seed);
    let sig = signing_key.sign(bytes);
    Ok(BASE64.encode(sig.to_bytes()))
}

/// Verifies raw manifest UTF-8 bytes against a base64 signature and public key.
#[cfg(test)]
pub(crate) fn verify_manifest_bytes(
    bytes: &[u8],
    sig_b64: &str,
    pub_b64: &str,
) -> Result<(), String> {
    use ed25519_dalek::{Signature, Verifier as _, VerifyingKey};

    let pub_decoded = BASE64
        .decode(pub_b64.trim())
        .map_err(|err| format!("invalid base64 public key: {err}"))?;
    let pub_bytes: [u8; 32] =
        pub_decoded.try_into().map_err(|v: Vec<u8>| {
            format!(
                "Ed25519 public key must be 32 bytes, got {} bytes",
                v.len()
            )
        })?;
    let verifying_key = VerifyingKey::from_bytes(&pub_bytes)
        .map_err(|err| format!("invalid Ed25519 public key: {err}"))?;

    let sig_decoded = BASE64
        .decode(sig_b64.trim())
        .map_err(|err| format!("invalid base64 signature: {err}"))?;
    let sig_bytes: [u8; 64] =
        sig_decoded.try_into().map_err(|v: Vec<u8>| {
            format!("Ed25519 signature must be 64 bytes, got {} bytes", v.len())
        })?;
    let signature = Signature::from_bytes(&sig_bytes);

    verifying_key
        .verify(bytes, &signature)
        .map_err(|err| format!("Ed25519 signature verification failed: {err}"))
}

/// Builds `manifest.json`, writes it to `opts.out`, and optionally signs it
/// using the environment variable specified in `opts.sign_key_env`.
pub(crate) fn build_and_write_manifest(
    opts: &ManifestOptions,
) -> Result<ReleaseManifest, String> {
    let env_seed = match &opts.sign_key_env {
        Some(name) => std::env::var(name)
            .ok()
            .map(|val| val.trim().to_owned())
            .filter(|val| !val.is_empty()),
        None => None,
    };
    build_manifest_with_signing_key(opts, env_seed.as_deref())
}

/// Builds and writes `manifest.json`, writing `<out>.sig` when `signing_seed`
/// is `Some`.
pub(crate) fn build_manifest_with_signing_key(
    opts: &ManifestOptions,
    signing_seed: Option<&str>,
) -> Result<ReleaseManifest, String> {
    let parsed_ver = semver::Version::parse(opts.version.trim())
        .map_err(|err| format!("invalid SemVer `{}`: {err}", opts.version))?;
    let version = parsed_ver.to_string();

    let tag = opts.tag.trim();
    if tag.is_empty()
        || tag.chars().any(char::is_whitespace)
        || tag.contains("..")
        || tag.contains('/')
        || tag.contains('\\')
    {
        return Err(format!("invalid release tag `{}`", opts.tag));
    }

    let repo = validate_repo(&opts.repo)?;
    let notes_raw = fs::read_to_string(&opts.notes_file).map_err(|err| {
        format!("cannot read `{}`: {err}", opts.notes_file.display())
    })?;
    let notes = notes_raw.trim().to_owned();

    let sums_path = opts.dir.join("SHA256SUMS");
    let recorded_sums = if sums_path.is_file() {
        parse_sha256sums_map(&sums_path)?
    } else {
        HashMap::new()
    };

    let mut assets = BTreeMap::new();
    for (key, filename) in known_asset_specs(&version) {
        let asset_path = opts.dir.join(&filename);
        if !asset_path.is_file() {
            continue;
        }
        let meta = fs::metadata(&asset_path).map_err(|err| {
            format!("cannot stat `{}`: {err}", asset_path.display())
        })?;
        let sha256 = sha256_file(&asset_path)?;
        if let Some(expected) = recorded_sums.get(&filename)
            && expected != &sha256
        {
            return Err(format!(
                "SHA256SUMS mismatch for {filename}: expected {expected}, computed {sha256}"
            ));
        }
        assets.insert(
            key.to_owned(),
            ManifestAsset {
                path: format!("releases/{tag}/{filename}"),
                fallback_url: format!(
                    "https://github.com/{repo}/releases/download/{tag}/{filename}"
                ),
                filename,
                sha256,
                size: meta.len(),
            },
        );
    }

    if assets.is_empty() {
        return Err(format!(
            "no known release assets for version `{version}` found in `{}`",
            opts.dir.display()
        ));
    }

    let published_at = opts
        .published_at
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(
            || {
                crate::release::unix_secs_to_rfc3339(
                    crate::release::now_unix_secs(),
                )
            },
            ToOwned::to_owned,
        );

    let manifest = ReleaseManifest {
        schema_version: 1,
        version,
        tag: tag.to_owned(),
        channel: opts.channel.as_str().to_owned(),
        published_at,
        release_url: format!("https://github.com/{repo}/releases/tag/{tag}"),
        notes,
        assets,
    };

    let mut json = serde_json::to_string_pretty(&manifest)
        .map_err(|err| format!("failed to serialize manifest: {err}"))?;
    json.push('\n');

    if let Some(parent) = opts.out.parent()
        && !parent.as_os_str().is_empty()
    {
        create_dir_all(parent)?;
    }
    write_file(&opts.out, &json)?;

    if let Some(seed_b64) = signing_seed.filter(|s| !s.trim().is_empty()) {
        let sig_b64 = sign_manifest_bytes(json.as_bytes(), seed_b64)?;
        let mut sig_os = opts.out.as_os_str().to_os_string();
        sig_os.push(".sig");
        let sig_path = PathBuf::from(sig_os);
        write_file(&sig_path, &sig_b64)?;
    }

    Ok(manifest)
}

fn validate_repo(raw: &str) -> Result<&str, String> {
    let repo = raw.trim();
    let Some((owner, name)) = repo.split_once('/') else {
        return Err(format!("--repo `{repo}` must look like owner/repo"));
    };
    if owner.is_empty()
        || name.is_empty()
        || name.contains('/')
        || !repo.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/')
        })
    {
        return Err(format!("--repo `{repo}` must look like owner/repo"));
    }
    Ok(repo)
}

fn known_asset_specs(version: &str) -> [(&'static str, String); 18] {
    [
        (
            "macos-aarch64-app_zip",
            format!("tuulik-{version}-aarch64-macos.zip"),
        ),
        (
            "macos-aarch64-dmg",
            format!("tuulik-{version}-aarch64-macos.dmg"),
        ),
        (
            "macos-x86_64-app_zip",
            format!("tuulik-{version}-x86_64-macos.zip"),
        ),
        (
            "macos-x86_64-dmg",
            format!("tuulik-{version}-x86_64-macos.dmg"),
        ),
        (
            "windows-x86_64-inno",
            format!("tuulik-{version}-x86_64-windows-setup.exe"),
        ),
        (
            "windows-x86_64-msi",
            format!("tuulik-{version}-x86_64-windows.msi"),
        ),
        (
            "windows-x86_64-portable_zip",
            format!("tuulik-{version}-x86_64-windows.zip"),
        ),
        (
            "windows-aarch64-inno",
            format!("tuulik-{version}-aarch64-windows-setup.exe"),
        ),
        (
            "windows-aarch64-msi",
            format!("tuulik-{version}-aarch64-windows.msi"),
        ),
        (
            "windows-aarch64-portable_zip",
            format!("tuulik-{version}-aarch64-windows.zip"),
        ),
        (
            "linux-x86_64-appimage",
            format!("tuulik-{version}-x86_64.AppImage"),
        ),
        (
            "linux-x86_64-tarball",
            format!("tuulik-{version}-x86_64-linux.tar.gz"),
        ),
        (
            "linux-x86_64-deb",
            format!("tuulik-{version}-x86_64-linux.deb"),
        ),
        (
            "linux-x86_64-rpm",
            format!("tuulik-{version}-x86_64-linux.rpm"),
        ),
        (
            "linux-aarch64-appimage",
            format!("tuulik-{version}-aarch64.AppImage"),
        ),
        (
            "linux-aarch64-tarball",
            format!("tuulik-{version}-aarch64-linux.tar.gz"),
        ),
        (
            "linux-aarch64-deb",
            format!("tuulik-{version}-aarch64-linux.deb"),
        ),
        (
            "linux-aarch64-rpm",
            format!("tuulik-{version}-aarch64-linux.rpm"),
        ),
    ]
}

fn parse_sha256sums_map(
    path: &Path,
) -> Result<HashMap<String, String>, String> {
    let raw = fs::read_to_string(path)
        .map_err(|err| format!("cannot read `{}`: {err}", path.display()))?;
    let mut map = HashMap::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(rest) = parts.next() else {
            continue;
        };
        let name = rest.trim().trim_start_matches('*');
        if !name.is_empty() {
            map.insert(name.to_owned(), hash.to_ascii_lowercase());
        }
    }
    Ok(map)
}

/// Normalizes a `SemVer` version string into an MSI `Major.Minor.Patch` string.
pub(crate) fn normalize_msi_version(version: &str) -> Result<String, String> {
    let trimmed = version.trim();
    if trimmed.is_empty() {
        return Err("MSI version cannot be empty".to_owned());
    }
    let without_build = trimmed.split('+').next().unwrap_or(trimmed);
    let core = without_build.split('-').next().unwrap_or(without_build);
    let parts: Vec<&str> = core.split('.').collect();
    if !(2..=3).contains(&parts.len()) {
        return Err(format!(
            "cannot normalize `{version}` to MSI Major.Minor.Patch"
        ));
    }
    let parse_part =
        |raw: &str, max: u16, label: &str| -> Result<u16, String> {
            if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
                return Err(format!("invalid MSI {label} component `{raw}`"));
            }
            let val: u16 = raw.parse().map_err(|_| {
                format!("MSI {label} component `{raw}` overflows u16")
            })?;
            if val > max {
                return Err(format!(
                    "MSI {label} component `{val}` exceeds maximum {max}"
                ));
            }
            Ok(val)
        };
    let (major, minor, patch) = match parts.as_slice() {
        [maj, min] => (
            parse_part(maj, 255, "major")?,
            parse_part(min, 255, "minor")?,
            0,
        ),
        [maj, min, pat] => (
            parse_part(maj, 255, "major")?,
            parse_part(min, 255, "minor")?,
            parse_part(pat, 65535, "patch")?,
        ),
        _ => {
            return Err(format!(
                "invalid MSI version `{version}` (expected 2 or 3 components)"
            ));
        }
    };
    Ok(format!("{major}.{minor}.{patch}"))
}

/// Normalizes a `SemVer` string for `nfpm` so prerelease hyphens become `~`.
pub(crate) fn normalize_nfpm_version(version: &str) -> Result<String, String> {
    let trimmed = version.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return Err(format!("invalid package version `{version}`"));
    }
    Ok(trimmed.replace('-', "~"))
}

fn require_binary(bin_dir: &Path, filename: &str) -> Result<PathBuf, String> {
    let path = bin_dir.join(filename);
    if !path.is_file() {
        return Err(format!(
            "required binary `{filename}` not found at `{}`",
            path.display()
        ));
    }
    Ok(path)
}

pub(crate) fn stage_linux(opts: &LinuxStageOptions) -> Result<(), String> {
    let root = workspace_root()?;
    let raw_bin_dir = opts
        .bin_dir
        .clone()
        .unwrap_or_else(|| root.join("target/release"));
    let bin_dir = to_absolute_path(&raw_bin_dir)?;

    let cli_src = require_binary(&bin_dir, "tuulik")?;
    let gui_src = require_binary(&bin_dir, "tuulik-app")?;
    let daemon_src = require_binary(&bin_dir, "tuulik-daemon")?;
    let nfpm_version = normalize_nfpm_version(&opts.version)?;

    let pkg_name = opts.channel.artifact_prefix();
    let display_name = opts.channel.display_name();
    let bundle_id = opts.channel.bundle_id();
    let desktop_filename = format!("{pkg_name}.desktop");
    let service_filename = opts.channel.linux_systemd_unit_name();

    create_dir_all(&opts.out)?;
    let out_dir = to_absolute_path(&opts.out)?;

    let appdir = out_dir.join("AppDir");
    let appdir_bin = appdir.join("usr/bin");
    create_dir_all(&appdir_bin)?;

    let staged_cli = appdir_bin.join("tuulik");
    let staged_gui = appdir_bin.join("tuulik-app");
    let staged_daemon = appdir_bin.join("tuulik-daemon");
    for (src, dst) in [
        (&cli_src, &staged_cli),
        (&gui_src, &staged_gui),
        (&daemon_src, &staged_daemon),
    ] {
        copy_file(src, dst)?;
        set_executable(dst)?;
    }

    let (cli_dst, gui_dst, daemon_dst, cli_symlink_entry, system_bin_dir) =
        if opts.channel == BundleChannel::Stable {
            (
                "/usr/bin/tuulik".to_owned(),
                "/usr/bin/tuulik-app".to_owned(),
                "/usr/bin/tuulik-daemon".to_owned(),
                String::new(),
                "/usr/bin".to_owned(),
            )
        } else {
            let lib_dir = format!("/usr/lib/{pkg_name}");
            let cli_target = format!("{lib_dir}/tuulik");
            let symlink_entry = format!(
                "  - src: \"{cli_target}\"\n    dst: \"/usr/bin/{pkg_name}\"\n    type: symlink\n"
            );
            (
                cli_target,
                format!("{lib_dir}/tuulik-app"),
                format!("{lib_dir}/tuulik-daemon"),
                symlink_entry,
                lib_dir,
            )
        };

    let desktop_system = DESKTOP_TEMPLATE
        .replace("@DISPLAY_NAME@", display_name)
        .replace("@EXEC_PREFIX@", &format!("{system_bin_dir}/"))
        .replace("@ICON_NAME@", pkg_name)
        .replace("@VERSION@", &opts.version);
    let desktop_path = out_dir.join(&desktop_filename);
    write_file(&desktop_path, &desktop_system)?;

    let desktop_appdir = DESKTOP_TEMPLATE
        .replace("@DISPLAY_NAME@", display_name)
        .replace("@EXEC_PREFIX@", "")
        .replace("@ICON_NAME@", pkg_name)
        .replace("@VERSION@", &opts.version);
    write_file(&appdir.join(&desktop_filename), &desktop_appdir)?;
    let share_apps = appdir.join("usr/share/applications");
    create_dir_all(&share_apps)?;
    write_file(&share_apps.join(&desktop_filename), &desktop_appdir)?;

    let service_contents = SERVICE_TEMPLATE
        .replace("@DISPLAY_NAME@", display_name)
        .replace("@BINDIR@", &system_bin_dir);
    let service_path = out_dir.join(service_filename);
    write_file(&service_path, &service_contents)?;

    let svg_src = root.join("apps/web/public/favicon.svg");
    let png_src = root.join("crates/tuulik-app/icons/icon.png");
    let staged_svg = appdir.join(format!("{pkg_name}.svg"));
    let staged_png = appdir.join(format!("{pkg_name}.png"));
    copy_file(&svg_src, &staged_svg)?;
    copy_file(&png_src, &staged_png)?;
    copy_file(&png_src, &appdir.join(".DirIcon"))?;

    let icon_512_dir = appdir.join("usr/share/icons/hicolor/512x512/apps");
    create_dir_all(&icon_512_dir)?;
    copy_file(&png_src, &icon_512_dir.join(format!("{pkg_name}.png")))?;

    let icon_scalable_dir =
        appdir.join("usr/share/icons/hicolor/scalable/apps");
    create_dir_all(&icon_scalable_dir)?;
    copy_file(&svg_src, &icon_scalable_dir.join(format!("{pkg_name}.svg")))?;

    let metainfo_dir = appdir.join("usr/share/metainfo");
    create_dir_all(&metainfo_dir)?;
    let appdata = APPDATA_TEMPLATE
        .replace("@BUNDLE_ID@", bundle_id)
        .replace("@DISPLAY_NAME@", display_name)
        .replace("@DESKTOP_ID@", &desktop_filename);
    write_file(
        &metainfo_dir.join(format!("{bundle_id}.appdata.xml")),
        &appdata,
    )?;

    let apprun_path = appdir.join("AppRun");
    write_file(&apprun_path, APPRUN_SCRIPT)?;
    set_executable(&apprun_path)?;

    let nfpm = NFPM_TEMPLATE
        .replace("@PKG_NAME@", pkg_name)
        .replace("@NFPM_ARCH@", opts.arch.nfpm_arch())
        .replace("@NFPM_VERSION@", &nfpm_version)
        .replace("@CLI_BIN_PATH@", &slash_path(&staged_cli))
        .replace("@GUI_BIN_PATH@", &slash_path(&staged_gui))
        .replace("@DAEMON_BIN_PATH@", &slash_path(&staged_daemon))
        .replace("@CLI_DST@", &cli_dst)
        .replace("@GUI_DST@", &gui_dst)
        .replace("@DAEMON_DST@", &daemon_dst)
        .replace("@CLI_SYMLINK_ENTRY@", &cli_symlink_entry)
        .replace("@DESKTOP_PATH@", &slash_path(&desktop_path))
        .replace("@DESKTOP_FILE@", &desktop_filename)
        .replace("@SERVICE_PATH@", &slash_path(&service_path))
        .replace("@SERVICE_FILE@", service_filename)
        .replace("@ICON_SVG_PATH@", &slash_path(&staged_svg))
        .replace("@ICON_PNG_PATH@", &slash_path(&staged_png))
        .replace("@ICON_NAME@", pkg_name)
        .replace("@LICENSE_PATH@", &slash_path(&root.join("LICENSE")))
        .replace("@README_PATH@", &slash_path(&root.join("README.md")));
    let nfpm_path = out_dir.join("nfpm.yaml");
    write_file(&nfpm_path, &nfpm)?;

    // Canonical `.tar.gz` directory skeleton.
    let tarball_dir = out_dir.join("tarball").join(format!(
        "{pkg_name}-{}-{}-linux",
        opts.version,
        opts.arch.as_str()
    ));
    create_dir_all(&tarball_dir)?;
    for (src, name) in [
        (&cli_src, "tuulik"),
        (&gui_src, "tuulik-app"),
        (&daemon_src, "tuulik-daemon"),
    ] {
        let dst = tarball_dir.join(name);
        copy_file(src, &dst)?;
        set_executable(&dst)?;
    }
    copy_file(&desktop_path, &tarball_dir.join(&desktop_filename))?;
    copy_file(&service_path, &tarball_dir.join(service_filename))?;
    copy_file(&svg_src, &tarball_dir.join(format!("{pkg_name}.svg")))?;
    copy_file(&root.join("LICENSE"), &tarball_dir.join("LICENSE"))?;
    copy_file(&root.join("README.md"), &tarball_dir.join("README.md"))?;

    println!("{}", nfpm_path.display());
    println!("{}", appdir.display());
    println!("{}", tarball_dir.display());
    Ok(())
}

pub(crate) fn stage_windows(opts: &WindowsStageOptions) -> Result<(), String> {
    let root = workspace_root()?;
    let msi_version = normalize_msi_version(&opts.version)?;
    let raw_bin_dir = opts
        .bin_dir
        .clone()
        .unwrap_or_else(|| root.join("target/release"));
    let bin_dir = to_absolute_path(&raw_bin_dir)?;

    let cli_exe = require_binary(&bin_dir, "tuulik.exe")?;
    let gui_exe = require_binary(&bin_dir, "tuulik-app.exe")?;
    let daemon_exe = require_binary(&bin_dir, "tuulik-daemon.exe")?;

    let pkg_name = opts.channel.artifact_prefix();
    let display_name = opts.channel.display_name();
    let bundle_id = opts.channel.bundle_id();
    let guids = windows_channel_guids(opts.channel);

    let icon_path = root.join("crates/tuulik-app/icons/icon.ico");
    let readme_path = root.join("README.md");
    let license_path = root.join("LICENSE");

    create_dir_all(&opts.out)?;
    let out_dir = to_absolute_path(&opts.out)?;

    let wxs = WXS_TEMPLATE
        .replace("@DISPLAY_NAME@", &xml_escape(display_name))
        .replace("@PKG_NAME@", &xml_escape(pkg_name))
        .replace("@BUNDLE_ID@", &xml_escape(bundle_id))
        .replace("@MSI_VERSION@", &xml_escape(&msi_version))
        .replace("@UPGRADE_GUID@", guids.upgrade_code)
        .replace("@CLI_COMP_GUID@", guids.cli_comp)
        .replace("@GUI_COMP_GUID@", guids.gui_comp)
        .replace("@DAEMON_COMP_GUID@", guids.daemon_comp)
        .replace("@README_COMP_GUID@", guids.readme_comp)
        .replace("@LICENSE_COMP_GUID@", guids.license_comp)
        .replace("@SHORTCUT_COMP_GUID@", guids.shortcut_comp)
        .replace("@PATH_COMP_GUID@", guids.path_comp)
        .replace("@CLI_EXE_PATH@", &xml_escape(&native_path(&cli_exe)))
        .replace("@GUI_EXE_PATH@", &xml_escape(&native_path(&gui_exe)))
        .replace("@DAEMON_EXE_PATH@", &xml_escape(&native_path(&daemon_exe)))
        .replace("@ICON_PATH@", &xml_escape(&native_path(&icon_path)))
        .replace("@README_PATH@", &xml_escape(&native_path(&readme_path)))
        .replace("@LICENSE_PATH@", &xml_escape(&native_path(&license_path)));
    let wxs_path = out_dir.join(format!("{pkg_name}.wxs"));
    write_file(&wxs_path, &wxs)?;

    let iss = ISS_TEMPLATE
        .replace("@APP_GUID@", guids.app_id)
        .replace("@DISPLAY_NAME@", display_name)
        .replace("@PKG_NAME@", pkg_name)
        .replace("@BUNDLE_ID@", bundle_id)
        .replace("@VERSION@", &opts.version)
        .replace("@ARCH@", opts.arch.as_str())
        .replace("@INNO_ARCH_ALLOWED@", opts.arch.inno_arch())
        .replace("@INNO_ARCH_INSTALL64@", opts.arch.inno_arch())
        .replace("@OUTPUT_DIR@", &native_path(&out_dir))
        .replace("@CLI_EXE_PATH@", &native_path(&cli_exe))
        .replace("@GUI_EXE_PATH@", &native_path(&gui_exe))
        .replace("@DAEMON_EXE_PATH@", &native_path(&daemon_exe))
        .replace("@ICON_PATH@", &native_path(&icon_path))
        .replace("@README_PATH@", &native_path(&readme_path))
        .replace("@LICENSE_PATH@", &native_path(&license_path));
    let iss_path = out_dir.join(format!("{pkg_name}.iss"));
    write_file(&iss_path, &iss)?;

    // Portable `.zip` 3-binary directory skeleton.
    let portable_dir = out_dir.join("portable").join(format!(
        "{pkg_name}-{}-{}-windows",
        opts.version,
        opts.arch.as_str()
    ));
    create_dir_all(&portable_dir)?;
    copy_file(&cli_exe, &portable_dir.join("tuulik.exe"))?;
    copy_file(&gui_exe, &portable_dir.join("tuulik-app.exe"))?;
    copy_file(&daemon_exe, &portable_dir.join("tuulik-daemon.exe"))?;
    copy_file(&icon_path, &portable_dir.join("icon.ico"))?;
    copy_file(&license_path, &portable_dir.join("LICENSE"))?;
    copy_file(&readme_path, &portable_dir.join("README.md"))?;

    println!("{}", wxs_path.display());
    println!("{}", iss_path.display());
    println!("{}", portable_dir.display());
    Ok(())
}

fn collect_artifact_files(
    dir: &Path,
) -> Result<Vec<(String, PathBuf)>, String> {
    let entries = fs::read_dir(dir)
        .map_err(|err| format!("cannot read `{}`: {err}", dir.display()))?;
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|err| {
            format!("cannot read entry in `{}`: {err}", dir.display())
        })?;
        let path = entry.path();
        let meta = entry.metadata().map_err(|err| {
            format!("cannot stat `{}`: {err}", path.display())
        })?;
        if !meta.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "SHA256SUMS"
            || name.starts_with("manifest.json")
            || name.ends_with(".sha256")
            || name.starts_with('.')
        {
            continue;
        }
        files.push((name, path));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

/// Generate `SHA256SUMS` (and per-file `.sha256` sidecars) in lexicographic
/// order, rejecting empty artifact directories, then immediately run reverse
/// integrity verification via [`verify_checksums`].
pub(crate) fn generate_and_verify_checksums(
    dir: &Path,
) -> Result<Vec<(String, String)>, String> {
    let files = collect_artifact_files(dir)?;
    if files.is_empty() {
        return Err(format!(
            "no package artifacts found in `{}`",
            dir.display()
        ));
    }

    let mut sums = String::new();
    let mut results = Vec::with_capacity(files.len());
    for (name, path) in files {
        let hex = sha256_file(&path)?;
        let line = format!("{hex}  {name}\n");
        write_file(&dir.join(format!("{name}.sha256")), &line)?;
        sums.push_str(&line);
        results.push((name, hex));
    }
    write_file(&dir.join("SHA256SUMS"), &sums)?;

    verify_checksums(dir)?;
    Ok(results)
}

/// Verify every entry in `SHA256SUMS` against the artifact files on disk and
/// confirm complete bidirectional coverage.
pub(crate) fn verify_checksums(dir: &Path) -> Result<(), String> {
    let sums_path = dir.join("SHA256SUMS");
    let raw = fs::read_to_string(&sums_path).map_err(|err| {
        format!("cannot read `{}`: {err}", sums_path.display())
    })?;

    let mut recorded = BTreeMap::new();
    for (idx, line) in raw.lines().enumerate() {
        let line_no = idx + 1;
        if line.trim().is_empty() {
            continue;
        }
        let Some((hex, name)) = line.split_once("  ") else {
            return Err(format!(
                "malformed SHA256SUMS line {line_no} in `{}`",
                sums_path.display()
            ));
        };
        if hex.len() != 64
            || !hex.bytes().all(|b| b.is_ascii_hexdigit())
            || name.is_empty()
            || name.contains('/')
            || name.contains('\\')
            || name.contains("..")
        {
            return Err(format!(
                "invalid SHA256SUMS entry at line {line_no}: `{line}`"
            ));
        }
        if recorded
            .insert(name.to_owned(), hex.to_ascii_lowercase())
            .is_some()
        {
            return Err(format!(
                "duplicate SHA256SUMS entry for `{name}` at line {line_no}"
            ));
        }
    }

    if recorded.is_empty() {
        return Err(format!(
            "`{}` contains no checksum entries",
            sums_path.display()
        ));
    }

    let disk_files: BTreeSet<String> = collect_artifact_files(dir)?
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    let recorded_names: BTreeSet<String> = recorded.keys().cloned().collect();
    if disk_files != recorded_names {
        return Err(format!(
            "SHA256SUMS file set mismatch in `{}`",
            dir.display()
        ));
    }

    for (name, expected_hex) in recorded {
        let target = dir.join(&name);
        let actual_hex = sha256_file(&target)?;
        if actual_hex != expected_hex {
            return Err(format!(
                "SHA-256 mismatch for `{name}`: expected {expected_hex}, got {actual_hex}"
            ));
        }
    }

    Ok(())
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let file = File::open(path)
        .map_err(|err| format!("cannot open `{}`: {err}", path.display()))?;
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut buf = vec![0_u8; 64 * 1024];
    loop {
        let read = reader.read(&mut buf).map_err(|err| {
            format!("cannot read `{}`: {err}", path.display())
        })?;
        if read == 0 {
            break;
        }
        let Some(chunk) = buf.get(..read) else {
            return Err(format!(
                "reader returned byte count exceeding buffer for `{}`",
                path.display()
            ));
        };
        hasher.update(chunk);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex)
}

fn xml_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

fn slash_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn native_path(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn to_absolute_path_from(path: &Path, base: &Path) -> PathBuf {
    use std::path::Component;

    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    };
    let mut normalized = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    normalized.components().next_back(),
                    Some(Component::RootDir | Component::Prefix(_))
                ) {
                    normalized.pop();
                }
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

fn to_absolute_path(path: &Path) -> Result<PathBuf, String> {
    if path.is_absolute() {
        return Ok(to_absolute_path_from(path, Path::new("")));
    }
    let cwd = std::env::current_dir()
        .map_err(|err| format!("cannot resolve current directory: {err}"))?;
    Ok(to_absolute_path_from(path, &cwd))
}

fn workspace_root() -> Result<PathBuf, String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest_dir.parent().map(Path::to_path_buf).ok_or_else(|| {
        "could not resolve workspace root from CARGO_MANIFEST_DIR".to_owned()
    })
}

fn create_dir_all(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path)
        .map_err(|err| format!("cannot create `{}`: {err}", path.display()))
}

fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    fs::copy(from, to).map(drop).map_err(|err| {
        format!(
            "cannot copy `{}` to `{}`: {err}",
            from.display(),
            to.display()
        )
    })
}

fn write_file(path: &Path, contents: &str) -> Result<(), String> {
    fs::write(path, contents)
        .map_err(|err| format!("cannot write `{}`: {err}", path.display()))
}

#[cfg(unix)]
fn set_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt as _;

    let perms = fs::Permissions::from_mode(0o755);
    fs::set_permissions(path, perms)
        .map_err(|err| format!("cannot chmod 0755 `{}`: {err}", path.display()))
}

#[cfg(not(unix))]
#[expect(clippy::unnecessary_wraps, reason = "matches unix signature")]
const fn set_executable(_path: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    fn str_args(items: &[&str]) -> Vec<String> {
        items.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn parses_package_subcommands_across_channels_and_arches() {
        let linux = parse_args(&str_args(&[
            "linux-stage",
            "--channel",
            "beta",
            "--arch",
            "x86_64",
            "--out",
            "dist/linux",
            "--bin-dir",
            "target/release",
            "--version",
            "0.2.0",
        ]))
        .expect("linux-stage args");
        assert_eq!(
            linux,
            Subcommand::LinuxStage(LinuxStageOptions {
                channel: BundleChannel::Stable,
                arch: Arch::X86_64,
                out: PathBuf::from("dist/linux"),
                bin_dir: Some(PathBuf::from("target/release")),
                version: "0.2.0".to_owned(),
            })
        );

        let win = parse_args(&str_args(&[
            "windows-stage",
            "--channel",
            "stable",
            "--arch",
            "aarch64",
            "--out",
            "dist/win",
        ]))
        .expect("windows-stage args");
        assert_eq!(
            win,
            Subcommand::WindowsStage(WindowsStageOptions {
                channel: BundleChannel::Stable,
                arch: Arch::Aarch64,
                out: PathBuf::from("dist/win"),
                bin_dir: None,
                version: env!("CARGO_PKG_VERSION").to_owned(),
            })
        );

        let sums = parse_args(&str_args(&["checksums", "--dir", "dist"]))
            .expect("checksums args");
        assert_eq!(
            sums,
            Subcommand::Checksums {
                dir: PathBuf::from("dist")
            }
        );

        assert!(parse_args(&[]).is_err());
        assert!(parse_args(&str_args(&["unknown"])).is_err());
        assert!(
            parse_args(&str_args(&[
                "linux-stage",
                "--channel",
                "dev",
                "--arch",
                "mips",
                "--out",
                "x",
            ]))
            .is_err()
        );
    }

    #[test]
    fn stages_linux_appdir_nfpm_and_tarball_skeleton_for_all_channels() {
        let tmp = TempDir::new().expect("tempdir");
        let bin_dir = tmp.path().join("bin");
        fs::create_dir_all(&bin_dir).expect("bin_dir");
        fs::write(bin_dir.join("tuulik"), b"ELF-CLI").expect("cli");
        fs::write(bin_dir.join("tuulik-app"), b"ELF-GUI").expect("gui");
        fs::write(bin_dir.join("tuulik-daemon"), b"ELF-DAEMON")
            .expect("daemon");

        for (channel, slug, display_name, bundle_id, service_name) in [
            (
                BundleChannel::Dev,
                "tuulik-dev",
                "Tuulik Dev",
                "io.github.jsonlee12138.tuulik.dev",
                "tuulik-dev-daemon.service",
            ),
            (
                BundleChannel::Stable,
                "tuulik",
                "Tuulik",
                "io.github.jsonlee12138.tuulik",
                "tuulik-daemon.service",
            ),
        ] {
            let out = tmp.path().join(format!("stage-{slug}"));
            stage_linux(&LinuxStageOptions {
                channel,
                arch: Arch::Aarch64,
                out: out.clone(),
                bin_dir: Some(bin_dir.clone()),
                version: "0.1.0-rc.1".to_owned(),
            })
            .expect("stage linux");

            assert!(out.join("AppDir/usr/bin/tuulik").is_file());
            assert!(out.join("AppDir/usr/bin/tuulik-app").is_file());
            assert!(out.join("AppDir/usr/bin/tuulik-daemon").is_file());
            assert!(out.join("AppDir/AppRun").is_file());
            assert!(out.join(format!("AppDir/{slug}.svg")).is_file());
            assert!(out.join(format!("AppDir/{slug}.png")).is_file());
            assert!(out.join("AppDir/.DirIcon").is_file());
            assert!(
                out.join(format!(
                    "AppDir/usr/share/icons/hicolor/512x512/apps/{slug}.png"
                ))
                .is_file()
            );
            assert!(
                out.join(format!(
                    "AppDir/usr/share/icons/hicolor/scalable/apps/{slug}.svg"
                ))
                .is_file()
            );

            let desktop =
                fs::read_to_string(out.join(format!("{slug}.desktop")))
                    .expect("desktop");
            assert!(desktop.contains(&format!("Name={display_name}")));
            let expected_bin_prefix = if channel == BundleChannel::Stable {
                "/usr/bin".to_owned()
            } else {
                format!("/usr/lib/{slug}")
            };
            assert!(desktop.contains(&format!(
                "Exec={expected_bin_prefix}/tuulik-app %u"
            )));
            assert!(desktop.contains(&format!("Icon={slug}")));
            assert!(!desktop.contains('@'));

            let appdir_desktop =
                fs::read_to_string(out.join(format!("AppDir/{slug}.desktop")))
                    .expect("appdir desktop");
            assert!(appdir_desktop.contains("Exec=tuulik-app %u"));
            assert!(!appdir_desktop.contains("/usr/bin/tuulik-app"));
            assert!(!appdir_desktop.contains(&format!("/usr/lib/{slug}")));

            let metainfo = fs::read_to_string(out.join(format!(
                "AppDir/usr/share/metainfo/{bundle_id}.appdata.xml"
            )))
            .expect("appdata");
            assert!(metainfo.contains(&format!("<id>{bundle_id}</id>")));
            assert!(metainfo.contains("<binary>tuulik-daemon</binary>"));
            assert!(!metainfo.contains('@'));

            let nfpm = fs::read_to_string(out.join("nfpm.yaml")).expect("nfpm");
            assert!(nfpm.contains(&format!("name: \"{slug}\"")));
            assert!(nfpm.contains("arch: \"arm64\""));
            assert!(nfpm.contains("version: \"0.1.0~rc.1\""));
            if channel == BundleChannel::Stable {
                assert!(nfpm.contains("dst: \"/usr/bin/tuulik\""));
                assert!(nfpm.contains("dst: \"/usr/bin/tuulik-app\""));
                assert!(nfpm.contains("dst: \"/usr/bin/tuulik-daemon\""));
            } else {
                assert!(
                    nfpm.contains(&format!("dst: \"/usr/lib/{slug}/tuulik\""))
                );
                assert!(
                    nfpm.contains(&format!(
                        "dst: \"/usr/lib/{slug}/tuulik-app\""
                    ))
                );
                assert!(nfpm.contains(&format!(
                    "dst: \"/usr/lib/{slug}/tuulik-daemon\""
                )));
                assert!(nfpm.contains(&format!("dst: \"/usr/bin/{slug}\"")));
                assert!(nfpm.contains("type: symlink"));
            }
            assert!(nfpm.contains(service_name));
            assert!(!nfpm.contains('@'));

            let tarball_dir =
                out.join(format!("tarball/{slug}-0.1.0-rc.1-aarch64-linux"));
            assert!(tarball_dir.join("tuulik").is_file());
            assert!(tarball_dir.join("tuulik-app").is_file());
            assert!(tarball_dir.join("tuulik-daemon").is_file());
            assert!(tarball_dir.join(format!("{slug}.desktop")).is_file());
            assert!(tarball_dir.join(service_name).is_file());

            let apprun =
                fs::read_to_string(out.join("AppDir/AppRun")).expect("apprun");
            assert!(apprun.contains("mcp|daemon|gui"));
        }

        // Missing any of the 3 binaries fails closed.
        let incomplete_dir = tmp.path().join("incomplete");
        fs::create_dir_all(&incomplete_dir).expect("mkdir");
        fs::write(incomplete_dir.join("tuulik"), b"cli").expect("cli");
        assert!(
            stage_linux(&LinuxStageOptions {
                channel: BundleChannel::Stable,
                arch: Arch::X86_64,
                out: tmp.path().join("bad-out"),
                bin_dir: Some(incomplete_dir),
                version: "0.1.0".to_owned(),
            })
            .is_err()
        );
    }

    #[test]
    fn stages_windows_iss_wxs_and_portable_skeleton_for_all_channels() {
        let tmp = TempDir::new().expect("tempdir");
        let bin_dir = tmp.path().join("win&bin");
        fs::create_dir_all(&bin_dir).expect("bin_dir");
        fs::write(bin_dir.join("tuulik.exe"), b"MZ-CLI").expect("cli");
        fs::write(bin_dir.join("tuulik-app.exe"), b"MZ-GUI").expect("gui");
        fs::write(bin_dir.join("tuulik-daemon.exe"), b"MZ-DAEMON")
            .expect("daemon");

        for (channel, slug, display_name, bundle_id) in [
            (
                BundleChannel::Dev,
                "tuulik-dev",
                "Tuulik Dev",
                "io.github.jsonlee12138.tuulik.dev",
            ),
            (
                BundleChannel::Stable,
                "tuulik",
                "Tuulik",
                "io.github.jsonlee12138.tuulik",
            ),
        ] {
            let out = tmp.path().join(format!("win-{slug}"));
            stage_windows(&WindowsStageOptions {
                channel,
                arch: Arch::X86_64,
                out: out.clone(),
                bin_dir: Some(bin_dir.clone()),
                version: "0.1.0-beta.2".to_owned(),
            })
            .expect("stage windows");

            let wxs = fs::read_to_string(out.join(format!("{slug}.wxs")))
                .expect("wxs");
            assert!(wxs.contains("Version=\"0.1.0\""));
            assert!(wxs.contains(&format!("Name=\"{display_name}\"")));
            assert!(wxs.contains(&format!("Value=\"{bundle_id}\"")));
            assert!(wxs.contains("Id=\"TuulikIcon.ico\""));
            assert!(wxs.contains("Icon=\"TuulikIcon.ico\""));
            assert!(wxs.contains("tuulik.exe"));
            assert!(wxs.contains("tuulik-app.exe"));
            assert!(wxs.contains("tuulik-daemon.exe"));
            assert!(wxs.contains("win&amp;bin"));
            assert!(!wxs.contains('@'));

            let iss = fs::read_to_string(out.join(format!("{slug}.iss")))
                .expect("iss");
            assert!(iss.contains(&format!("AppName={display_name}")));
            assert!(iss.contains(&format!("AppUserModelID: \"{bundle_id}\"")));
            assert!(iss.contains(
                "CloseApplicationsFilter=tuulik.exe,tuulik-app.exe,tuulik-daemon.exe"
            ));
            assert!(iss.contains(&format!(
                "OutputBaseFilename={slug}-0.1.0-beta.2-x86_64-windows-setup"
            )));
            assert!(!iss.contains('@'));

            let portable_dir = out
                .join(format!("portable/{slug}-0.1.0-beta.2-x86_64-windows"));
            assert!(portable_dir.join("tuulik.exe").is_file());
            assert!(portable_dir.join("tuulik-app.exe").is_file());
            assert!(portable_dir.join("tuulik-daemon.exe").is_file());
            assert!(portable_dir.join("icon.ico").is_file());
        }
    }

    #[test]
    fn checksums_rejects_empty_sorts_entries_and_catches_tampering() {
        let tmp = TempDir::new().expect("tempdir");
        // Empty dir rejected.
        assert!(generate_and_verify_checksums(tmp.path()).is_err());

        fs::write(tmp.path().join("z-last.zip"), b"hello").expect("write z");
        fs::write(tmp.path().join("a-first.dmg"), b"world").expect("write a");
        fs::write(tmp.path().join("stale.sha256"), b"ignore").expect("write s");
        fs::write(tmp.path().join("SHA256SUMS"), b"ignore").expect("write sum");

        let entries =
            generate_and_verify_checksums(tmp.path()).expect("generate");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].0, "a-first.dmg");
        assert_eq!(entries[1].0, "z-last.zip");
        assert_eq!(
            entries[0].1,
            "486ea46224d1bb4fb680f34f7c9ad96a8f24ec88be73ea8e5a6c65260e9cb8a7"
        );
        assert_eq!(
            entries[1].1,
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
        verify_checksums(tmp.path()).expect("initial verify passes");

        // Tamper with an artifact -> reverse check must fail.
        fs::write(tmp.path().join("a-first.dmg"), b"tampered").expect("tamper");
        let err = verify_checksums(tmp.path())
            .expect_err("tampered artifact must fail verification");
        assert!(err.contains("a-first.dmg"));
        assert!(err.contains("mismatch"));

        // Restore artifact, then add an unlisted artifact -> must fail.
        fs::write(tmp.path().join("a-first.dmg"), b"world").expect("restore");
        verify_checksums(tmp.path()).expect("restored verify passes");
        fs::write(tmp.path().join("extra.tar.gz"), b"unlisted").expect("extra");
        assert!(verify_checksums(tmp.path()).is_err());
    }

    #[test]
    fn relative_out_and_bin_dir_resolve_to_absolute_paths_in_staged_manifests()
    {
        struct RelCleanup(PathBuf);
        impl Drop for RelCleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let cwd = std::env::current_dir().expect("cwd");
        let rel_base = PathBuf::from(format!(
            "target/xtask-rel-stage-test-{}",
            std::process::id()
        ));
        let _cleanup = RelCleanup(cwd.join(&rel_base));
        let rel_bin = rel_base.join("bin");
        let rel_linux_out = rel_base.join("linux-out");
        let rel_win_out = rel_base.join("win-out");
        fs::create_dir_all(&rel_bin).expect("create rel_bin");
        for name in [
            "tuulik",
            "tuulik-app",
            "tuulik-daemon",
            "tuulik.exe",
            "tuulik-app.exe",
            "tuulik-daemon.exe",
        ] {
            fs::write(rel_bin.join(name), b"bin").expect("write mock bin");
        }

        stage_linux(&LinuxStageOptions {
            channel: BundleChannel::Dev,
            arch: Arch::X86_64,
            out: rel_linux_out.clone(),
            bin_dir: Some(rel_bin.clone()),
            version: "0.1.0".to_owned(),
        })
        .expect("relative linux stage");

        let nfpm =
            fs::read_to_string(rel_linux_out.join("nfpm.yaml")).expect("nfpm");
        for line in nfpm.lines() {
            if let Some(val) = line.trim().strip_prefix("src: \"")
                && !line.contains("type: symlink")
            {
                let src_path = val.trim_end_matches('"');
                assert!(
                    Path::new(src_path).is_absolute()
                        || src_path.starts_with("/usr/"),
                    "nfpm src must be absolute: {line}"
                );
            }
        }

        stage_windows(&WindowsStageOptions {
            channel: BundleChannel::Stable,
            arch: Arch::X86_64,
            out: rel_win_out.clone(),
            bin_dir: Some(rel_bin),
            version: "0.1.0".to_owned(),
        })
        .expect("relative windows stage");

        let iss =
            fs::read_to_string(rel_win_out.join("tuulik.iss")).expect("iss");
        let expected_abs_out =
            native_path(&to_absolute_path(&rel_win_out).expect("abs out"));
        assert!(iss.contains(&format!("OutputDir={expected_abs_out}")));
        for line in iss.lines() {
            if let Some(rest) = line.strip_prefix("Source: \"") {
                let path = rest.split('"').next().unwrap_or("");
                assert!(
                    Path::new(path).is_absolute(),
                    "iss Source must be absolute: {line}"
                );
            }
        }

        let wxs =
            fs::read_to_string(rel_win_out.join("tuulik.wxs")).expect("wxs");
        for segment in wxs.split("Source=\"").skip(1) {
            let path = segment.split('"').next().unwrap_or("");
            assert!(
                Path::new(path).is_absolute(),
                "wxs Source must be absolute: {path}"
            );
        }
    }

    #[test]
    fn builds_and_signs_manifest_with_sha256sums_and_ed25519() {
        use base64::Engine as _;
        use base64::engine::general_purpose::STANDARD as BASE64;

        let tmp = TempDir::new().expect("tempdir");
        let dist = tmp.path().join("dist");
        fs::create_dir_all(&dist).expect("mkdir dist");
        fs::write(dist.join("tuulik-1.0.0-aarch64-macos.dmg"), b"dmg-bytes")
            .expect("write dmg");
        fs::write(dist.join("tuulik-1.0.0-x86_64-linux.tar.gz"), b"tar-bytes")
            .expect("write tar");
        generate_and_verify_checksums(&dist).expect("checksums");

        let notes_path = tmp.path().join("notes.md");
        fs::write(&notes_path, "### Features\n\n- Initial stable release.\n")
            .expect("write notes");
        let out_path = dist.join("manifest.json");

        let seed = [7_u8; 32];
        let seed_b64 = BASE64.encode(seed);
        let signing_key = ed25519_dalek::SigningKey::from_bytes(&seed);
        let pub_b64 = BASE64.encode(signing_key.verifying_key().to_bytes());

        let manifest = build_manifest_with_signing_key(
            &ManifestOptions {
                version: "1.0.0".to_owned(),
                tag: "v1.0.0".to_owned(),
                channel: ManifestChannel::Stable,
                repo: "JsonLee12138/Tuulik".to_owned(),
                dir: dist.clone(),
                notes_file: notes_path,
                out: out_path.clone(),
                sign_key_env: None,
                published_at: Some("2026-12-11T09:00:00Z".to_owned()),
            },
            Some(&seed_b64),
        )
        .expect("manifest");

        assert_eq!(manifest.version, "1.0.0");
        assert_eq!(manifest.assets.len(), 2);
        let raw_bytes = fs::read(&out_path).expect("read manifest");
        let sig_b64 =
            fs::read_to_string(dist.join("manifest.json.sig")).expect("sig");
        verify_manifest_bytes(&raw_bytes, &sig_b64, &pub_b64)
            .expect("verify ed25519");
    }
}
