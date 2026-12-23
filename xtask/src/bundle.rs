//! Icon generation, macOS `.app`/`.zip`/`.dmg` release bundling, and
//! isolated `Tuulik Dev.app` development runner
//! (`cargo xtask icons | bundle | dev-app`).

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

pub(crate) const FORMAL_APP_DIR_NAME: &str = "Tuulik.app";
pub(crate) const FORMAL_BUNDLE_ID: &str = "io.github.jsonlee12138.tuulik";
pub(crate) const FORMAL_DISPLAY_NAME: &str = "Tuulik";

pub(crate) const DEV_APP_DIR_NAME: &str = "Tuulik Dev.app";
pub(crate) const DEV_BUNDLE_ID: &str = "io.github.jsonlee12138.tuulik.dev";
pub(crate) const DEV_DISPLAY_NAME: &str = "Tuulik Dev";

const EXECUTABLE_NAME: &str = "tuulik-app";
const SIBLING_EXECUTABLES: [&str; 2] = ["tuulik", "tuulik-daemon"];
const SIGN_ORDER_INNER_BINS: [&str; 3] =
    ["tuulik", "tuulik-daemon", "tuulik-app"];
const DEPLOYMENT_TARGET: &str = "12.0";
const HDIUTIL_BACKOFFS_MS: [u64; 6] = [1000, 2000, 4000, 8000, 8000, 8000];
const LSREGISTER_PATH: &str = "/System/Library/Frameworks/\
    CoreServices.framework/Frameworks/LaunchServices.framework/Support/\
    lsregister";
const INFO_PLIST_TEMPLATE: &str =
    include_str!("../../packaging/macos/Info.plist.in");
const TAURI_DEV_CONF_JSON: &str =
    include_str!("../../packaging/tauri/tauri.dev.conf.json");
const TAURI_STABLE_CONF_JSON: &str =
    include_str!("../../packaging/tauri/tauri.stable.conf.json");

const ICONSET_SIZES: [(&str, u32); 10] = [
    ("icon_16x16.png", 16),
    ("icon_16x16@2x.png", 32),
    ("icon_32x32.png", 32),
    ("icon_32x32@2x.png", 64),
    ("icon_128x128.png", 128),
    ("icon_128x128@2x.png", 256),
    ("icon_256x256.png", 256),
    ("icon_256x256@2x.png", 512),
    ("icon_512x512.png", 512),
    ("icon_512x512@2x.png", 1024),
];

const ICO_FRAME_SIZES: [u32; 4] = [16, 32, 48, 256];

/// Release/build channel shared between `bundle` and `package`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum BundleChannel {
    #[default]
    Dev,
    Stable,
}

impl BundleChannel {
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "dev" => Ok(Self::Dev),
            "stable" | "beta" | "release" => Ok(Self::Stable),
            other => Err(format!(
                "unsupported --channel `{other}` (expected `dev`, `stable`, `beta`, or `release`)"
            )),
        }
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Dev => "dev",
            Self::Stable => "stable",
        }
    }

    pub(crate) const fn artifact_prefix(self) -> &'static str {
        match self {
            Self::Dev => "tuulik-dev",
            Self::Stable => "tuulik",
        }
    }

    pub(crate) const fn app_dir_name(self) -> &'static str {
        match self {
            Self::Dev => DEV_APP_DIR_NAME,
            Self::Stable => FORMAL_APP_DIR_NAME,
        }
    }

    pub(crate) const fn bundle_id(self) -> &'static str {
        match self {
            Self::Dev => DEV_BUNDLE_ID,
            Self::Stable => FORMAL_BUNDLE_ID,
        }
    }

    pub(crate) const fn display_name(self) -> &'static str {
        match self {
            Self::Dev => DEV_DISPLAY_NAME,
            Self::Stable => FORMAL_DISPLAY_NAME,
        }
    }

    pub(crate) const fn linux_systemd_unit_name(self) -> &'static str {
        match self {
            Self::Dev => "tuulik-dev-daemon.service",
            Self::Stable => "tuulik-daemon.service",
        }
    }

    pub(crate) const fn tauri_override_config_json(self) -> &'static str {
        match self {
            Self::Dev => TAURI_DEV_CONF_JSON,
            Self::Stable => TAURI_STABLE_CONF_JSON,
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct BundleOptions {
    channel: BundleChannel,
    version: Option<String>,
    target: Option<String>,
    zip: bool,
    dmg: bool,
    install: bool,
    sign_identity: Option<String>,
    skip_web_build: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct DevAppOptions {
    no_launch: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CodesignPhase {
    Sign,
    Verify,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CodesignStep {
    phase: CodesignPhase,
    args: Vec<String>,
    target: PathBuf,
}

fn build_codesign_plan(
    app_bundle: &Path,
    identity: Option<&str>,
) -> Vec<CodesignStep> {
    let macos_dir = app_bundle.join("Contents/MacOS");
    let sign_args = || -> Vec<String> {
        let mut args = vec!["--force".to_owned()];
        if let Some(id) = identity {
            args.push("--timestamp".to_owned());
            args.push("--options".to_owned());
            args.push("runtime".to_owned());
            args.push("--sign".to_owned());
            args.push(id.to_owned());
        } else {
            args.push("--sign".to_owned());
            args.push("-".to_owned());
        }
        args
    };
    let verify_args = || -> Vec<String> {
        vec![
            "--verify".to_owned(),
            "--strict".to_owned(),
            "--verbose=2".to_owned(),
        ]
    };

    let mut steps = Vec::with_capacity((SIGN_ORDER_INNER_BINS.len() + 1) * 2);

    // 1. Inside-out signing: inner binaries (`tuulik` -> `tuulik-daemon` ->
    // `tuulik-app`), then the outer `.app` bundle (never `--deep`).
    for bin in SIGN_ORDER_INNER_BINS {
        steps.push(CodesignStep {
            phase: CodesignPhase::Sign,
            args: sign_args(),
            target: macos_dir.join(bin),
        });
    }
    steps.push(CodesignStep {
        phase: CodesignPhase::Sign,
        args: sign_args(),
        target: app_bundle.to_path_buf(),
    });

    // 2. Strict verification of every inner binary and the outer `.app`
    // bundle individually (never `--deep`).
    for bin in SIGN_ORDER_INNER_BINS {
        steps.push(CodesignStep {
            phase: CodesignPhase::Verify,
            args: verify_args(),
            target: macos_dir.join(bin),
        });
    }
    steps.push(CodesignStep {
        phase: CodesignPhase::Verify,
        args: verify_args(),
        target: app_bundle.to_path_buf(),
    });

    steps
}

pub(crate) fn icons(args: &[String]) -> Result<(), String> {
    if !args.is_empty() {
        return Err(format!("unknown icons argument(s): {}", args.join(" ")));
    }
    if !cfg!(target_os = "macos") {
        return Err(
            "cargo xtask icons requires macOS (`sips` and `iconutil`) to rasterize SVG brand icons"
                .to_owned(),
        );
    }

    let root = workspace_root()?;
    let svg_path = root.join("apps/web/public/favicon.svg");
    if !svg_path.is_file() {
        return Err(format!(
            "brand icon source SVG not found at `{}`",
            svg_path.display()
        ));
    }

    let icons_dir = root.join("crates/tuulik-app/icons");
    fs::create_dir_all(&icons_dir).map_err(|err| {
        format!("cannot create `{}`: {err}", icons_dir.display())
    })?;

    let scratch = root.join("target/icons-scratch");
    remove_dir_if_exists(&scratch)?;
    fs::create_dir_all(&scratch).map_err(|err| {
        format!("cannot create `{}`: {err}", scratch.display())
    })?;

    let outcome = generate_all_icons(&svg_path, &icons_dir, &scratch);
    let _ = fs::remove_dir_all(&scratch);
    outcome
}

fn generate_all_icons(
    svg_path: &Path,
    icons_dir: &Path,
    scratch: &Path,
) -> Result<(), String> {
    for (filename, size) in [
        ("32x32.png", 32_u32),
        ("128x128.png", 128_u32),
        ("128x128@2x.png", 256_u32),
        ("icon.png", 512_u32),
    ] {
        rasterize_svg_to_png(svg_path, size, &icons_dir.join(filename))?;
    }

    let iconset_dir = scratch.join("AppIcon.iconset");
    fs::create_dir_all(&iconset_dir).map_err(|err| {
        format!("cannot create `{}`: {err}", iconset_dir.display())
    })?;
    for (name, size) in ICONSET_SIZES {
        rasterize_svg_to_png(svg_path, size, &iconset_dir.join(name))?;
    }

    let icns_out = icons_dir.join("icon.icns");
    run_required_tool(
        Command::new("iconutil")
            .args(["-c", "icns"])
            .arg(&iconset_dir)
            .arg("-o")
            .arg(&icns_out),
        "iconutil",
    )?;

    let mut ico_frames = Vec::with_capacity(ICO_FRAME_SIZES.len());
    for size in ICO_FRAME_SIZES {
        let frame_path = scratch.join(format!("ico-{size}.png"));
        rasterize_svg_to_png(svg_path, size, &frame_path)?;
        let bytes = fs::read(&frame_path).map_err(|err| {
            format!("cannot read `{}`: {err}", frame_path.display())
        })?;
        ico_frames.push((size, bytes));
    }
    let ico_bytes = encode_png_ico(&ico_frames)?;
    fs::write(icons_dir.join("icon.ico"), ico_bytes).map_err(|err| {
        format!(
            "cannot write `{}`: {err}",
            icons_dir.join("icon.ico").display()
        )
    })?;

    Ok(())
}

fn rasterize_svg_to_png(
    svg_path: &Path,
    pixels: u32,
    out_path: &Path,
) -> Result<(), String> {
    let px = pixels.to_string();
    run_required_tool(
        Command::new("sips")
            .args(["-s", "format", "png", "-z", &px, &px])
            .arg(svg_path)
            .arg("--out")
            .arg(out_path)
            .stdout(Stdio::null()),
        "sips",
    )
}

pub(crate) fn encode_png_ico(
    frames: &[(u32, Vec<u8>)],
) -> Result<Vec<u8>, String> {
    if frames.is_empty() {
        return Err("cannot encode empty ICO without PNG frames".to_owned());
    }
    let count = u16::try_from(frames.len())
        .map_err(|_| "too many ICO frames".to_owned())?;

    let dir_size = 6_usize + frames.len() * 16;
    let total_payload: usize = frames.iter().map(|(_, data)| data.len()).sum();
    let mut out = Vec::with_capacity(dir_size + total_payload);

    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());

    let mut offset = u32::try_from(dir_size)
        .map_err(|_| "ICO header offset overflow".to_owned())?;
    for (size, png_bytes) in frames {
        if *size == 0 || *size > 256 {
            return Err(format!(
                "unsupported ICO frame dimension {size} (expected 1..=256)"
            ));
        }
        if png_bytes.is_empty() {
            return Err(format!(
                "empty PNG payload for {size}x{size} ICO frame"
            ));
        }
        let dim = if *size == 256 { 0_u8 } else { *size as u8 };
        let len = u32::try_from(png_bytes.len())
            .map_err(|_| "ICO PNG frame exceeds u32 size".to_owned())?;

        out.push(dim);
        out.push(dim);
        out.push(0);
        out.push(0);
        out.extend_from_slice(&1_u16.to_le_bytes());
        out.extend_from_slice(&32_u16.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());

        offset = offset
            .checked_add(len)
            .ok_or_else(|| "ICO total size exceeds 4 GiB".to_owned())?;
    }

    for (_, png_bytes) in frames {
        out.extend_from_slice(png_bytes);
    }
    Ok(out)
}

pub(crate) fn render_info_plist(
    template: &str,
    bundle_id: &str,
    display_name: &str,
    version: &str,
) -> String {
    template
        .replace("@BUNDLE_ID@", bundle_id)
        .replace("@DISPLAY_NAME@", display_name)
        .replace("@VERSION@", version)
}

fn macos_target_arches(
    target: &str,
) -> Result<(&'static str, &'static str), String> {
    match target.trim() {
        "aarch64-apple-darwin" => Ok(("aarch64", "arm64")),
        "x86_64-apple-darwin" => Ok(("x86_64", "x86_64")),
        other => Err(format!(
            "unsupported macOS --target `{other}` (expected `aarch64-apple-darwin` or `x86_64-apple-darwin`)"
        )),
    }
}

fn release_bin_dir(target_dir: &Path, target: Option<&str>) -> PathBuf {
    match target {
        Some(triple) => target_dir.join(triple).join("release"),
        None => target_dir.join("release"),
    }
}

fn parse_bundle_options(args: &[String]) -> Result<BundleOptions, String> {
    let mut options = BundleOptions::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if let Some(val) = arg.strip_prefix("--channel=") {
            options.channel = BundleChannel::parse(val)?;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--version=") {
            let trimmed = val.trim();
            if trimmed.is_empty() {
                return Err("--version received an empty value".to_owned());
            }
            options.version = Some(trimmed.to_owned());
            continue;
        }
        if let Some(val) = arg.strip_prefix("--target=") {
            macos_target_arches(val)?;
            options.target = Some(val.trim().to_owned());
            continue;
        }
        if let Some(val) = arg.strip_prefix("--sign=") {
            if val.trim().is_empty() {
                return Err("--sign received an empty identity".to_owned());
            }
            options.sign_identity = Some(val.to_owned());
            continue;
        }
        match arg.as_str() {
            "--install" => options.install = true,
            "--skip-web-build" => options.skip_web_build = true,
            "--zip" => options.zip = true,
            "--dmg" => options.dmg = true,
            "--all" => {
                options.zip = true;
                options.dmg = true;
            }
            "--channel" => {
                let raw = iter.next().ok_or_else(|| {
                    "--channel requires `dev`, `stable`, `beta`, or `release`"
                        .to_owned()
                })?;
                options.channel = BundleChannel::parse(raw)?;
            }
            "--version" => {
                let raw = iter.next().ok_or_else(|| {
                    "--version requires a non-empty version string".to_owned()
                })?;
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    return Err("--version received an empty value".to_owned());
                }
                options.version = Some(trimmed.to_owned());
            }
            "--target" => {
                let raw = iter.next().ok_or_else(|| {
                    "--target requires a macOS target triple".to_owned()
                })?;
                macos_target_arches(raw)?;
                options.target = Some(raw.trim().to_owned());
            }
            "--sign" => {
                let id = iter.next().ok_or_else(|| {
                    "--sign requires a signing identity".to_owned()
                })?;
                if id.trim().is_empty() {
                    return Err("--sign received an empty identity".to_owned());
                }
                options.sign_identity = Some(id.clone());
            }
            other => return Err(format!("unknown bundle option `{other}`")),
        }
    }
    Ok(options)
}

fn parse_dev_app_options(args: &[String]) -> Result<DevAppOptions, String> {
    let mut options = DevAppOptions::default();
    for arg in args {
        match arg.as_str() {
            "--no-launch" | "--build-only" => options.no_launch = true,
            other => return Err(format!("unknown dev-app option `{other}`")),
        }
    }
    Ok(options)
}

fn release_bundle_cargo_env(
    channel: BundleChannel,
    target_triple: Option<&str>,
    signed: bool,
) -> Result<Vec<(&'static str, String)>, String> {
    let mut envs = vec![
        ("TUULIK_RELEASE_CHANNEL", channel.as_str().to_owned()),
        (
            "TUULIK_MACOS_SIGNED",
            if signed { "1" } else { "0" }.to_owned(),
        ),
        (
            "TAURI_CONFIG",
            channel.tauri_override_config_json().to_owned(),
        ),
        ("MACOSX_DEPLOYMENT_TARGET", DEPLOYMENT_TARGET.to_owned()),
        // macOS 27 (`ld-27106.1`+) with `MACOSX_DEPLOYMENT_TARGET=12.0` and
        // Cargo's implicit release `-C strip=debuginfo` emits 4-byte aligned
        // `LC_SYMTAB.stroff` on proc-macro dylibs that `dyld` rejects; disable
        // cargo stripping here and on `profile.release.build-override` (which
        // does not inherit `CARGO_PROFILE_RELEASE_STRIP`), while
        // `assemble_macos_bundle` still runs `strip -x` on packaged binaries.
        ("CARGO_PROFILE_RELEASE_STRIP", "none".to_owned()),
        (
            "CARGO_PROFILE_RELEASE_BUILD_OVERRIDE_STRIP",
            "none".to_owned(),
        ),
    ];
    if let Some(triple) = target_triple {
        let (_, cmake_arch) = macos_target_arches(triple)?;
        envs.push(("CMAKE_OSX_ARCHITECTURES", cmake_arch.to_owned()));
    }
    Ok(envs)
}

pub(crate) fn bundle(args: &[String]) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err(
            "cargo xtask bundle builds macOS .app bundles on macOS only"
                .to_owned(),
        );
    }
    let options = parse_bundle_options(args)?;
    let root = workspace_root()?;
    let version = options
        .version
        .as_deref()
        .unwrap_or(env!("CARGO_PKG_VERSION"));
    let arch = match options.target.as_deref() {
        Some(triple) => macos_target_arches(triple)?.0,
        None => std::env::consts::ARCH,
    };

    if !options.skip_web_build {
        run_required_tool(
            Command::new("pnpm")
                .args(["--dir", "apps/web", "build"])
                .current_dir(&root),
            "pnpm",
        )?;
    }

    let target_dir = root.join("target");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let mut build_cmd = Command::new(&cargo);
    build_cmd.current_dir(&root);
    for (key, value) in release_bundle_cargo_env(
        options.channel,
        options.target.as_deref(),
        options.sign_identity.is_some(),
    )? {
        build_cmd.env(key, value);
    }
    build_cmd
        .args([
            "build",
            "--release",
            "--locked",
            "-p",
            "tuulik-app",
            "-p",
            "tuulik-daemon",
            "--bins",
            "--features",
            "tuulik-app/custom-protocol",
            "--target-dir",
        ])
        .arg(&target_dir);
    if let Some(triple) = options.target.as_deref() {
        build_cmd.arg("--target").arg(triple);
    }
    run_required_tool(&mut build_cmd, &cargo)?;

    let out_dir = target_dir.join("bundle");
    let app_dir_name = options.channel.app_dir_name();
    let app_bundle = out_dir.join(app_dir_name);
    let release_dir = release_bin_dir(&target_dir, options.target.as_deref());
    let binary_src = release_dir.join(EXECUTABLE_NAME);
    let sibling_bins: Vec<PathBuf> = SIBLING_EXECUTABLES
        .iter()
        .map(|name| release_dir.join(name))
        .collect();
    assemble_macos_bundle(
        &root,
        &app_bundle,
        &binary_src,
        &sibling_bins,
        options.channel.bundle_id(),
        options.channel.display_name(),
        version,
        true,
        options.sign_identity.as_deref(),
    )?;

    let mut produced = vec![app_bundle.clone()];
    let prefix = options.channel.artifact_prefix();

    if options.zip {
        let zip_path =
            out_dir.join(format!("{prefix}-{version}-{arch}-macos.zip"));
        archive_zip(&app_bundle, &zip_path)?;
        produced.push(zip_path);
    }

    if options.dmg {
        let dmg_path =
            out_dir.join(format!("{prefix}-{version}-{arch}-macos.dmg"));
        build_dmg(
            &app_bundle,
            &dmg_path,
            &out_dir,
            app_dir_name,
            options.channel.display_name(),
            options.sign_identity.as_deref(),
        )?;
        produced.push(dmg_path);
    }

    if options.install {
        install_macos_bundle(&app_bundle, app_dir_name)?;
    }

    for path in produced {
        println!("{}", path.display());
    }
    Ok(())
}

pub(crate) fn dev_app(args: &[String]) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err(
            "cargo xtask dev-app builds and runs Tuulik Dev.app on macOS only"
                .to_owned(),
        );
    }
    let options = parse_dev_app_options(args)?;
    let root = workspace_root()?;
    let version = env!("CARGO_PKG_VERSION");
    let target_dir = root.join("target");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());

    run_required_tool(
        Command::new(&cargo)
            .current_dir(&root)
            .env("TUULIK_RELEASE_CHANNEL", "dev")
            .env(
                "TAURI_CONFIG",
                BundleChannel::Dev.tauri_override_config_json(),
            )
            .args([
                "build",
                "--locked",
                "-p",
                "tuulik-app",
                "-p",
                "tuulik-daemon",
                "--bins",
                "--target-dir",
            ])
            .arg(&target_dir),
        &cargo,
    )?;

    let dev_bundle = target_dir.join("dev-bundle").join(DEV_APP_DIR_NAME);
    let debug_dir = target_dir.join("debug");
    let binary_src = debug_dir.join(EXECUTABLE_NAME);
    let sibling_bins: Vec<PathBuf> = SIBLING_EXECUTABLES
        .iter()
        .map(|name| debug_dir.join(name))
        .collect();
    assemble_macos_bundle(
        &root,
        &dev_bundle,
        &binary_src,
        &sibling_bins,
        DEV_BUNDLE_ID,
        DEV_DISPLAY_NAME,
        version,
        false,
        None,
    )?;

    register_launch_services(&dev_bundle)?;

    if options.no_launch {
        println!("{}", dev_bundle.display());
        return Ok(());
    }

    let exe = dev_bundle.join("Contents/MacOS").join(EXECUTABLE_NAME);
    println!(
        "Launching {} ({}) connecting to Vite HMR at http://localhost:1420",
        dev_bundle.display(),
        DEV_BUNDLE_ID
    );
    let status =
        Command::new(&exe)
            .current_dir(&root)
            .status()
            .map_err(|err| {
                format!("failed to launch `{}`: {err}", exe.display())
            })?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`{}` exited with {status}", exe.display()))
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "explicit assembly parameters keep formal and dev bundle paths uniform without extra option structs"
)]
fn assemble_macos_bundle(
    root: &Path,
    app_bundle: &Path,
    binary_src: &Path,
    sibling_bins: &[PathBuf],
    bundle_id: &str,
    display_name: &str,
    version: &str,
    strip_symbols: bool,
    sign_identity: Option<&str>,
) -> Result<(), String> {
    if !binary_src.is_file() {
        return Err(format!(
            "compiled binary missing at `{}`",
            binary_src.display()
        ));
    }
    for sibling in sibling_bins {
        if !sibling.is_file() {
            return Err(format!(
                "compiled sibling binary missing at `{}`",
                sibling.display()
            ));
        }
    }
    let icns_src = root.join("crates/tuulik-app/icons/icon.icns");
    if !icns_src.is_file() {
        return Err(format!(
            "missing `{}`; run `cargo xtask icons` first",
            icns_src.display()
        ));
    }

    remove_dir_if_exists(app_bundle)?;
    let contents = app_bundle.join("Contents");
    let macos_dir = contents.join("MacOS");
    let resources_dir = contents.join("Resources");
    for dir in [&macos_dir, &resources_dir] {
        fs::create_dir_all(dir).map_err(|err| {
            format!("cannot create `{}`: {err}", dir.display())
        })?;
    }

    // Copy all binaries as real files (never symlinks) so codesign seals every executable.
    let mut installed_bins = Vec::with_capacity(1 + sibling_bins.len());
    let binary_dst = macos_dir.join(EXECUTABLE_NAME);
    fs::copy(binary_src, &binary_dst).map_err(|err| {
        format!(
            "cannot copy `{}` to `{}`: {err}",
            binary_src.display(),
            binary_dst.display()
        )
    })?;
    installed_bins.push(binary_dst);

    for sibling in sibling_bins {
        let Some(file_name) = sibling.file_name() else {
            return Err(format!(
                "sibling binary path missing filename: `{}`",
                sibling.display()
            ));
        };
        let dst = macos_dir.join(file_name);
        fs::copy(sibling, &dst).map_err(|err| {
            format!(
                "cannot copy `{}` to `{}`: {err}",
                sibling.display(),
                dst.display()
            )
        })?;
        installed_bins.push(dst);
    }

    if strip_symbols {
        for bin in &installed_bins {
            run_required_tool(
                Command::new("strip").arg("-x").arg(bin),
                "strip",
            )?;
        }
    }

    let plist_path = contents.join("Info.plist");
    let plist_body = render_info_plist(
        INFO_PLIST_TEMPLATE,
        bundle_id,
        display_name,
        version,
    );
    fs::write(&plist_path, plist_body).map_err(|err| {
        format!("cannot write `{}`: {err}", plist_path.display())
    })?;
    run_required_tool(
        Command::new("plutil").arg("-lint").arg(&plist_path),
        "plutil",
    )?;

    let icns_dst = resources_dir.join("AppIcon.icns");
    fs::copy(&icns_src, &icns_dst).map_err(|err| {
        format!(
            "cannot copy `{}` to `{}`: {err}",
            icns_src.display(),
            icns_dst.display()
        )
    })?;

    sign_bundle(app_bundle, sign_identity)?;
    Ok(())
}

fn sign_bundle(
    app_bundle: &Path,
    identity: Option<&str>,
) -> Result<(), String> {
    for step in build_codesign_plan(app_bundle, identity) {
        let mut cmd = Command::new("codesign");
        cmd.args(&step.args).arg(&step.target);
        run_required_tool(&mut cmd, "codesign")?;
    }
    Ok(())
}

fn archive_zip(app_bundle: &Path, zip_path: &Path) -> Result<(), String> {
    if zip_path.exists() {
        fs::remove_file(zip_path).map_err(|err| {
            format!("cannot replace `{}`: {err}", zip_path.display())
        })?;
    }
    run_required_tool(
        Command::new("ditto")
            .args(["-c", "-k", "--sequesterRsrc", "--keepParent"])
            .arg(app_bundle)
            .arg(zip_path),
        "ditto",
    )
}

fn retry_with_backoff<F, S>(
    backoffs_ms: &[u64],
    mut sleep_fn: S,
    mut op: F,
) -> Result<(), String>
where
    F: FnMut() -> Result<(), String>,
    S: FnMut(Duration),
{
    let mut last_err = None;
    for attempt in 0..=backoffs_ms.len() {
        match op() {
            Ok(()) => return Ok(()),
            Err(err) => {
                last_err = Some(err);
                if let Some(&delay) = backoffs_ms.get(attempt) {
                    sleep_fn(Duration::from_millis(delay));
                }
            }
        }
    }
    Err(last_err.unwrap_or_else(|| "operation failed".to_owned()))
}

fn build_dmg(
    app_bundle: &Path,
    dmg_path: &Path,
    scratch: &Path,
    app_dir_name: &str,
    volume_name: &str,
    identity: Option<&str>,
) -> Result<(), String> {
    let stage = scratch.join("dmg-stage");
    remove_dir_if_exists(&stage)?;
    fs::create_dir_all(&stage)
        .map_err(|err| format!("cannot create `{}`: {err}", stage.display()))?;

    run_required_tool(
        Command::new("ditto")
            .arg(app_bundle)
            .arg(stage.join(app_dir_name)),
        "ditto",
    )?;
    create_applications_symlink(&stage.join("Applications"))?;

    if dmg_path.exists() {
        fs::remove_file(dmg_path).map_err(|err| {
            format!("cannot replace `{}`: {err}", dmg_path.display())
        })?;
    }

    let create_outcome =
        retry_with_backoff(&HDIUTIL_BACKOFFS_MS, std::thread::sleep, || {
            let outcome = run_required_tool(
                Command::new("hdiutil")
                    .args(["create", "-volname", volume_name, "-srcfolder"])
                    .arg(&stage)
                    .args(["-ov", "-format", "UDZO"])
                    .arg(dmg_path),
                "hdiutil",
            );
            if outcome.is_err() {
                let _ = fs::remove_file(dmg_path);
            }
            outcome
        });
    remove_dir_if_exists(&stage)?;
    create_outcome?;

    if let Some(id) = identity {
        retry_with_backoff(&HDIUTIL_BACKOFFS_MS, std::thread::sleep, || {
            run_required_tool(
                Command::new("codesign")
                    .args(["--force", "--timestamp", "--sign", id])
                    .arg(dmg_path),
                "codesign",
            )
        })?;
    }

    retry_with_backoff(&HDIUTIL_BACKOFFS_MS, std::thread::sleep, || {
        run_required_tool(
            Command::new("hdiutil").arg("verify").arg(dmg_path),
            "hdiutil",
        )
    })
}

#[cfg(unix)]
fn create_applications_symlink(link: &Path) -> Result<(), String> {
    std::os::unix::fs::symlink("/Applications", link)
        .map_err(|err| format!("cannot symlink `{}`: {err}", link.display()))
}

#[cfg(not(unix))]
#[expect(clippy::unnecessary_wraps, reason = "matches unix signature")]
const fn create_applications_symlink(_link: &Path) -> Result<(), String> {
    Ok(())
}

fn install_macos_bundle(
    staging_bundle: &Path,
    app_dir_name: &str,
) -> Result<(), String> {
    let dest_dir = resolve_install_app_dir()?;
    fs::create_dir_all(&dest_dir).map_err(|err| {
        format!(
            "cannot create install directory `{}`: {err}",
            dest_dir.display()
        )
    })?;
    let dest_bundle = dest_dir.join(app_dir_name);

    let _ = Command::new(LSREGISTER_PATH)
        .arg("-u")
        .arg(staging_bundle)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    remove_dir_if_exists(&dest_bundle)?;
    run_required_tool(
        Command::new("ditto").arg(staging_bundle).arg(&dest_bundle),
        "ditto",
    )?;

    let _ = Command::new("touch")
        .arg(&dest_bundle)
        .arg(dest_bundle.join("Contents/Info.plist"))
        .stdin(Stdio::null())
        .status();

    register_launch_services(&dest_bundle)?;

    // Best-effort icon/notification cache refresh; ignore if processes are not running.
    let _ = Command::new("killall")
        .args(["NotificationCenter", "usernoted"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    println!("Installed {}", dest_bundle.display());
    Ok(())
}

fn register_launch_services(bundle: &Path) -> Result<(), String> {
    let lsregister = Path::new(LSREGISTER_PATH);
    if !lsregister.is_file() {
        return Err(format!(
            "LaunchServices registration tool missing at `{LSREGISTER_PATH}`"
        ));
    }
    run_required_tool(
        Command::new(lsregister).arg("-f").arg(bundle),
        LSREGISTER_PATH,
    )
}

fn resolve_install_app_dir() -> Result<PathBuf, String> {
    if let Some(custom) = std::env::var_os("TUULIK_BUNDLE_APP_DIR")
        && !custom.is_empty()
    {
        return Ok(PathBuf::from(custom));
    }
    std::env::home_dir()
        .map(|home| home.join("Applications"))
        .ok_or_else(|| {
            "cannot resolve HOME directory for ~/Applications; set TUULIK_BUNDLE_APP_DIR"
                .to_owned()
        })
}

fn workspace_root() -> Result<PathBuf, String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest_dir.parent().map(Path::to_path_buf).ok_or_else(|| {
        "could not resolve workspace root from CARGO_MANIFEST_DIR".to_owned()
    })
}

fn remove_dir_if_exists(dir: &Path) -> Result<(), String> {
    if dir.exists() {
        fs::remove_dir_all(dir).map_err(|err| {
            format!("cannot remove `{}`: {err}", dir.display())
        })?;
    }
    Ok(())
}

fn run_required_tool(
    command: &mut Command,
    tool_name: &str,
) -> Result<(), String> {
    let status = command.stdin(Stdio::null()).status().map_err(|err| {
        if err.kind() == ErrorKind::NotFound {
            format!(
                "required system tool `{tool_name}` was not found in PATH or standard location"
            )
        } else {
            format!("failed to start `{tool_name}`: {err}")
        }
    })?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`{tool_name}` failed with status {status}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn info_plist_renders_distinct_dev_and_release_bundles_with_app_icon() {
        let release_plist = render_info_plist(
            INFO_PLIST_TEMPLATE,
            FORMAL_BUNDLE_ID,
            FORMAL_DISPLAY_NAME,
            "0.1.0",
        );
        let dev_plist = render_info_plist(
            INFO_PLIST_TEMPLATE,
            DEV_BUNDLE_ID,
            DEV_DISPLAY_NAME,
            "0.1.0",
        );

        assert!(release_plist.contains(
            "<key>CFBundleIdentifier</key>\n\t<string>io.github.jsonlee12138.tuulik</string>"
        ));
        assert!(release_plist.contains(
            "<key>CFBundleDisplayName</key>\n\t<string>Tuulik</string>"
        ));
        assert!(release_plist.contains(
            "<key>CFBundleIconFile</key>\n\t<string>AppIcon</string>"
        ));
        assert!(!release_plist.contains("@BUNDLE_ID@"));
        assert!(!release_plist.contains("@DISPLAY_NAME@"));
        assert!(!release_plist.contains("@VERSION@"));

        assert!(dev_plist.contains(
            "<key>CFBundleIdentifier</key>\n\t<string>io.github.jsonlee12138.tuulik.dev</string>"
        ));
        assert!(dev_plist.contains(
            "<key>CFBundleDisplayName</key>\n\t<string>Tuulik Dev</string>"
        ));
        assert!(dev_plist.contains(
            "<key>CFBundleIconFile</key>\n\t<string>AppIcon</string>"
        ));
        assert_ne!(FORMAL_BUNDLE_ID, DEV_BUNDLE_ID);
        assert_ne!(FORMAL_DISPLAY_NAME, DEV_DISPLAY_NAME);
    }

    #[test]
    fn encode_png_ico_writes_valid_icondir_header_and_frame_offsets() {
        let f16 = vec![0x89, b'P', b'N', b'G', 1, 2];
        let f256 = vec![0x89, b'P', b'N', b'G', 3, 4, 5, 6];
        let ico = encode_png_ico(&[(16, f16.clone()), (256, f256.clone())])
            .expect("valid ico");

        assert_eq!(&ico[0..6], &[0, 0, 1, 0, 2, 0]);
        assert_eq!(ico[6], 16);
        assert_eq!(ico[7], 16);
        assert_eq!(u32::from_le_bytes(ico[14..18].try_into().unwrap()), 6);
        assert_eq!(u32::from_le_bytes(ico[18..22].try_into().unwrap()), 38);
        assert_eq!(ico[22], 0);
        assert_eq!(ico[23], 0);
        assert_eq!(u32::from_le_bytes(ico[30..34].try_into().unwrap()), 8);
        assert_eq!(u32::from_le_bytes(ico[34..38].try_into().unwrap()), 44);
        assert_eq!(&ico[38..44], f16.as_slice());
        assert_eq!(&ico[44..52], f256.as_slice());
    }

    #[test]
    fn parses_bundle_and_dev_app_flags() {
        assert_eq!(
            parse_bundle_options(&args(&["--install", "--skip-web-build"]))
                .expect("valid default dev bundle flags"),
            BundleOptions {
                channel: BundleChannel::Dev,
                version: None,
                target: None,
                zip: false,
                dmg: false,
                install: true,
                sign_identity: None,
                skip_web_build: true,
            }
        );
        assert_eq!(
            parse_bundle_options(&args(&[
                "--channel",
                "beta",
                "--version",
                "0.1.0-beta.1",
                "--target",
                "aarch64-apple-darwin",
                "--all",
                "--install",
            ]))
            .expect("valid beta alias bundle flags"),
            BundleOptions {
                channel: BundleChannel::Stable,
                version: Some("0.1.0-beta.1".to_owned()),
                target: Some("aarch64-apple-darwin".to_owned()),
                zip: true,
                dmg: true,
                install: true,
                sign_identity: None,
                skip_web_build: false,
            }
        );
        assert_eq!(
            parse_bundle_options(&args(&[
                "--channel=release",
                "--version=0.2.0",
                "--target=x86_64-apple-darwin",
                "--zip",
                "--dmg",
            ]))
            .expect("valid release alias bundle flags"),
            BundleOptions {
                channel: BundleChannel::Stable,
                version: Some("0.2.0".to_owned()),
                target: Some("x86_64-apple-darwin".to_owned()),
                zip: true,
                dmg: true,
                install: false,
                sign_identity: None,
                skip_web_build: false,
            }
        );
        assert!(parse_bundle_options(&args(&["--channel", "canary"])).is_err());
        assert!(parse_bundle_options(&args(&["--channel"])).is_err());
        assert!(parse_bundle_options(&args(&["--version"])).is_err());
        assert!(parse_bundle_options(&args(&["--version", "  "])).is_err());
        assert!(parse_bundle_options(&args(&["--version="])).is_err());
        assert!(
            parse_bundle_options(&args(&["--target", "x86_64-unknown-linux"]))
                .is_err()
        );
        assert!(parse_bundle_options(&args(&["--sign", ""])).is_err());
        assert!(parse_bundle_options(&args(&["--bogus"])).is_err());

        assert_eq!(BundleChannel::Dev.app_dir_name(), "Tuulik Dev.app");
        assert_eq!(BundleChannel::Stable.app_dir_name(), "Tuulik.app");
        assert_eq!(
            BundleChannel::Dev.bundle_id(),
            "io.github.jsonlee12138.tuulik.dev"
        );
        assert_eq!(
            BundleChannel::Stable.bundle_id(),
            "io.github.jsonlee12138.tuulik"
        );
        assert_eq!(BundleChannel::parse("beta"), Ok(BundleChannel::Stable));
        assert_eq!(BundleChannel::parse("release"), Ok(BundleChannel::Stable));

        assert_eq!(
            parse_dev_app_options(&args(&["--no-launch"]))
                .expect("--no-launch"),
            DevAppOptions { no_launch: true }
        );
        assert_eq!(
            parse_dev_app_options(&args(&["--build-only"]))
                .expect("--build-only"),
            DevAppOptions { no_launch: true }
        );
        assert!(parse_dev_app_options(&args(&["--unknown"])).is_err());
    }

    #[test]
    fn codesign_plan_follows_inside_out_order_and_forbids_deep() {
        let app = Path::new("/tmp/Tuulik.app");
        let plan =
            build_codesign_plan(app, Some("Developer ID Application: X"));

        assert_eq!(plan.len(), 8);
        assert_eq!(
            plan[0].target,
            PathBuf::from("/tmp/Tuulik.app/Contents/MacOS/tuulik")
        );
        assert_eq!(
            plan[1].target,
            PathBuf::from("/tmp/Tuulik.app/Contents/MacOS/tuulik-daemon")
        );
        assert_eq!(
            plan[2].target,
            PathBuf::from("/tmp/Tuulik.app/Contents/MacOS/tuulik-app")
        );
        assert_eq!(plan[3].target, PathBuf::from("/tmp/Tuulik.app"));

        for step in &plan[0..4] {
            assert_eq!(step.phase, CodesignPhase::Sign);
            assert!(step.args.contains(&"--force".to_owned()));
            assert!(step.args.contains(&"--timestamp".to_owned()));
            assert!(step.args.contains(&"runtime".to_owned()));
            assert!(!step.args.contains(&"--deep".to_owned()));
        }

        assert_eq!(plan[4].target, plan[0].target);
        assert_eq!(plan[5].target, plan[1].target);
        assert_eq!(plan[6].target, plan[2].target);
        assert_eq!(plan[7].target, plan[3].target);

        for step in &plan[4..8] {
            assert_eq!(step.phase, CodesignPhase::Verify);
            assert!(step.args.contains(&"--verify".to_owned()));
            assert!(step.args.contains(&"--strict".to_owned()));
            assert!(!step.args.contains(&"--deep".to_owned()));
        }

        let adhoc = build_codesign_plan(app, None);
        assert!(adhoc[0].args.contains(&"-".to_owned()));
        assert!(!adhoc[0].args.contains(&"--timestamp".to_owned()));
    }

    #[test]
    fn retry_with_backoff_retries_until_success_and_surfaces_final_error() {
        let mut attempts = 0_u32;
        let mut sleeps = Vec::new();
        retry_with_backoff(
            &[10, 20, 40],
            |d| sleeps.push(d),
            || {
                attempts += 1;
                if attempts < 3 {
                    Err(format!("busy #{attempts}"))
                } else {
                    Ok(())
                }
            },
        )
        .expect("third attempt succeeds");
        assert_eq!(attempts, 3);
        assert_eq!(
            sleeps,
            vec![Duration::from_millis(10), Duration::from_millis(20)]
        );

        let err = retry_with_backoff(
            &[5, 5],
            |_| {},
            || Err("still locked".to_owned()),
        )
        .expect_err("exhausted retries must fail");
        assert_eq!(err, "still locked");
    }

    #[test]
    fn missing_required_tool_returns_clear_error_message() {
        let err = run_required_tool(
            &mut Command::new("tuulik-nonexistent-tool-xyz"),
            "tuulik-nonexistent-tool-xyz",
        )
        .expect_err("missing tool must fail clearly");
        assert!(err.contains("tuulik-nonexistent-tool-xyz"));
        assert!(err.contains("not found"));
    }

    #[test]
    fn tauri_channel_overrides_match_bundle_channel_contracts() {
        let dev = BundleChannel::Dev.tauri_override_config_json();
        let stable = BundleChannel::Stable.tauri_override_config_json();

        for (raw, bundle_id, display_name) in [
            (dev, DEV_BUNDLE_ID, DEV_DISPLAY_NAME),
            (stable, FORMAL_BUNDLE_ID, FORMAL_DISPLAY_NAME),
        ] {
            assert!(raw.contains(bundle_id));
            assert!(raw.contains(display_name));
            assert!(!raw.contains(".env"));
            // Tauri v2 RFC 7396 merge replaces `app.windows` array as a whole,
            // so every channel override must retain the full window geometry.
            assert!(raw.contains("\"label\": \"main\""));
            assert!(raw.contains("\"width\": 1280"));
            assert!(raw.contains("\"height\": 820"));
            assert!(raw.contains("\"minWidth\": 960"));
            assert!(raw.contains("\"minHeight\": 640"));
            assert!(raw.contains("\"resizable\": true"));
            // Omitting `"create": false` lets Tauri auto-create `"main"`
            // before `setup()`, skipping `build_main_window` hooks
            // (`on_navigation` / `on_new_window`).
            assert!(raw.contains("\"create\": false"));
        }
    }

    #[test]
    fn release_bundle_cargo_env_sets_strip_none_and_channel_overrides() {
        for channel in [BundleChannel::Dev, BundleChannel::Stable] {
            let envs = release_bundle_cargo_env(channel, None, false)
                .expect("native env should build");
            let get = |key: &str| {
                envs.iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| v.as_str())
            };
            assert_eq!(get("TUULIK_RELEASE_CHANNEL"), Some(channel.as_str()));
            assert_eq!(get("TUULIK_MACOS_SIGNED"), Some("0"));
            assert_eq!(
                get("TAURI_CONFIG"),
                Some(channel.tauri_override_config_json())
            );
            assert_eq!(get("MACOSX_DEPLOYMENT_TARGET"), Some("12.0"));
            assert_eq!(get("CARGO_PROFILE_RELEASE_STRIP"), Some("none"));
            assert_eq!(
                get("CARGO_PROFILE_RELEASE_BUILD_OVERRIDE_STRIP"),
                Some("none")
            );
            assert_eq!(get("CMAKE_OSX_ARCHITECTURES"), None);
        }

        let cross_envs = release_bundle_cargo_env(
            BundleChannel::Stable,
            Some("x86_64-apple-darwin"),
            true,
        )
        .expect("cross env should build");
        assert!(
            cross_envs
                .iter()
                .any(|(k, v)| *k == "CMAKE_OSX_ARCHITECTURES" && v == "x86_64")
        );
        assert!(
            cross_envs
                .iter()
                .any(|(k, v)| *k == "TUULIK_MACOS_SIGNED" && v == "1")
        );
    }
}
