//! Icon generation, macOS `.app` release bundling, and isolated `Tuulik Dev.app`
//! development runner (`cargo xtask icons | bundle | dev-app`).

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const FORMAL_APP_DIR_NAME: &str = "Tuulik.app";
pub const FORMAL_BUNDLE_ID: &str = "io.github.jsonlee12138.tuulik";
pub const FORMAL_DISPLAY_NAME: &str = "Tuulik";

pub const BETA_APP_DIR_NAME: &str = "Tuulik Beta.app";
pub const BETA_BUNDLE_ID: &str = "io.github.jsonlee12138.tuulik.beta";
pub const BETA_DISPLAY_NAME: &str = "Tuulik Beta";

pub const DEV_APP_DIR_NAME: &str = "Tuulik Dev.app";
pub const DEV_BUNDLE_ID: &str = "io.github.jsonlee12138.tuulik.dev";
pub const DEV_DISPLAY_NAME: &str = "Tuulik Dev";

const EXECUTABLE_NAME: &str = "tuulik-app";
const SIBLING_EXECUTABLES: [&str; 2] = ["tuulik-daemon", "tuulik"];
const LSREGISTER_PATH: &str = "/System/Library/Frameworks/\
    CoreServices.framework/Frameworks/LaunchServices.framework/Support/\
    lsregister";
const INFO_PLIST_TEMPLATE: &str =
    include_str!("../../packaging/macos/Info.plist.in");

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum BundleChannel {
    #[default]
    Dev,
    Beta,
    Stable,
}

impl BundleChannel {
    fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "dev" => Ok(Self::Dev),
            "beta" => Ok(Self::Beta),
            "stable" => Ok(Self::Stable),
            other => Err(format!(
                "unsupported --channel `{other}` (expected `dev`, `beta`, or `stable`)"
            )),
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Dev => "dev",
            Self::Beta => "beta",
            Self::Stable => "stable",
        }
    }

    const fn app_dir_name(self) -> &'static str {
        match self {
            Self::Dev => DEV_APP_DIR_NAME,
            Self::Beta => BETA_APP_DIR_NAME,
            Self::Stable => FORMAL_APP_DIR_NAME,
        }
    }

    const fn bundle_id(self) -> &'static str {
        match self {
            Self::Dev => DEV_BUNDLE_ID,
            Self::Beta => BETA_BUNDLE_ID,
            Self::Stable => FORMAL_BUNDLE_ID,
        }
    }

    const fn display_name(self) -> &'static str {
        match self {
            Self::Dev => DEV_DISPLAY_NAME,
            Self::Beta => BETA_DISPLAY_NAME,
            Self::Stable => FORMAL_DISPLAY_NAME,
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct BundleOptions {
    channel: BundleChannel,
    install: bool,
    sign_identity: Option<String>,
    skip_web_build: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct DevAppOptions {
    no_launch: bool,
}

pub fn icons(args: &[String]) -> Result<(), String> {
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

pub fn encode_png_ico(frames: &[(u32, Vec<u8>)]) -> Result<Vec<u8>, String> {
    if frames.is_empty() {
        return Err("cannot encode empty ICO without PNG frames".to_owned());
    }
    let count = u16::try_from(frames.len())
        .map_err(|_| "too many ICO frames".to_owned())?;

    let dir_size = 6_usize + frames.len() * 16;
    let total_payload: usize = frames.iter().map(|(_, data)| data.len()).sum();
    let mut out = Vec::with_capacity(dir_size + total_payload);

    // ICONDIR: reserved (0), type (1 = icon), count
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

        out.push(dim); // bWidth
        out.push(dim); // bHeight
        out.push(0); // bColorCount
        out.push(0); // bReserved
        out.extend_from_slice(&1_u16.to_le_bytes()); // wPlanes
        out.extend_from_slice(&32_u16.to_le_bytes()); // wBitCount
        out.extend_from_slice(&len.to_le_bytes()); // dwBytesInRes
        out.extend_from_slice(&offset.to_le_bytes()); // dwImageOffset

        offset = offset
            .checked_add(len)
            .ok_or_else(|| "ICO total size exceeds 4 GiB".to_owned())?;
    }

    for (_, png_bytes) in frames {
        out.extend_from_slice(png_bytes);
    }
    Ok(out)
}

pub fn render_info_plist(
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

fn parse_bundle_options(args: &[String]) -> Result<BundleOptions, String> {
    let mut options = BundleOptions::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if let Some(val) = arg.strip_prefix("--channel=") {
            options.channel = BundleChannel::parse(val)?;
            continue;
        }
        match arg.as_str() {
            "--install" => options.install = true,
            "--skip-web-build" => options.skip_web_build = true,
            "--channel" => {
                let raw = iter.next().ok_or_else(|| {
                    "--channel requires `dev`, `beta`, or `stable`".to_owned()
                })?;
                options.channel = BundleChannel::parse(raw)?;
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

pub fn bundle(args: &[String]) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err(
            "cargo xtask bundle builds macOS .app bundles on macOS only"
                .to_owned(),
        );
    }
    let options = parse_bundle_options(args)?;
    let root = workspace_root()?;
    let version = env!("CARGO_PKG_VERSION");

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
    run_required_tool(
        Command::new(&cargo)
            .current_dir(&root)
            .env("TUULIK_RELEASE_CHANNEL", options.channel.as_str())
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
            .arg(&target_dir),
        &cargo,
    )?;

    let out_dir = target_dir.join("bundle");
    let app_dir_name = options.channel.app_dir_name();
    let app_bundle = out_dir.join(app_dir_name);
    let release_dir = target_dir.join("release");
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

    if options.install {
        install_macos_bundle(&app_bundle, app_dir_name)?;
    }

    println!("{}", app_bundle.display());
    Ok(())
}

pub fn dev_app(args: &[String]) -> Result<(), String> {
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

#[allow(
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

    sign_bundle(app_bundle, &installed_bins, sign_identity)?;
    Ok(())
}

fn sign_bundle(
    app_bundle: &Path,
    installed_bins: &[PathBuf],
    identity: Option<&str>,
) -> Result<(), String> {
    for bin in installed_bins {
        let mut cmd = Command::new("codesign");
        cmd.arg("--force");
        match identity {
            Some(id) => {
                cmd.args(["--timestamp", "--options", "runtime", "--sign"])
                    .arg(id);
            }
            None => {
                cmd.args(["--sign", "-"]);
            }
        }
        cmd.arg(bin);
        run_required_tool(&mut cmd, "codesign")?;
    }

    let mut cmd = Command::new("codesign");
    cmd.arg("--force");
    match identity {
        Some(id) => {
            cmd.args(["--timestamp", "--options", "runtime", "--sign"])
                .arg(id);
        }
        None => {
            cmd.args(["--sign", "-"]);
        }
    }
    cmd.arg(app_bundle);
    run_required_tool(&mut cmd, "codesign")?;

    run_required_tool(
        Command::new("codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(app_bundle),
        "codesign",
    )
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
        // First entry: 16x16, size 6, offset 6 + 32 = 38
        assert_eq!(ico[6], 16);
        assert_eq!(ico[7], 16);
        assert_eq!(u32::from_le_bytes(ico[14..18].try_into().unwrap()), 6);
        assert_eq!(u32::from_le_bytes(ico[18..22].try_into().unwrap()), 38);
        // Second entry: 256 encoded as 0, size 8, offset 38 + 6 = 44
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
                install: true,
                sign_identity: None,
                skip_web_build: true,
            }
        );
        assert_eq!(
            parse_bundle_options(&args(&["--channel", "beta", "--install"]))
                .expect("valid beta bundle flags"),
            BundleOptions {
                channel: BundleChannel::Beta,
                install: true,
                sign_identity: None,
                skip_web_build: false,
            }
        );
        assert_eq!(
            parse_bundle_options(&args(&["--channel=stable"]))
                .expect("valid stable bundle flags"),
            BundleOptions {
                channel: BundleChannel::Stable,
                install: false,
                sign_identity: None,
                skip_web_build: false,
            }
        );
        assert!(parse_bundle_options(&args(&["--channel", "canary"])).is_err());
        assert!(parse_bundle_options(&args(&["--channel"])).is_err());
        assert!(parse_bundle_options(&args(&["--sign", ""])).is_err());
        assert!(parse_bundle_options(&args(&["--bogus"])).is_err());

        assert_eq!(BundleChannel::Dev.app_dir_name(), "Tuulik Dev.app");
        assert_eq!(BundleChannel::Beta.app_dir_name(), "Tuulik Beta.app");
        assert_eq!(BundleChannel::Stable.app_dir_name(), "Tuulik.app");
        assert_eq!(
            BundleChannel::Dev.bundle_id(),
            "io.github.jsonlee12138.tuulik.dev"
        );
        assert_eq!(
            BundleChannel::Beta.bundle_id(),
            "io.github.jsonlee12138.tuulik.beta"
        );
        assert_eq!(
            BundleChannel::Stable.bundle_id(),
            "io.github.jsonlee12138.tuulik"
        );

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
    fn missing_required_tool_returns_clear_error_message() {
        let err = run_required_tool(
            &mut Command::new("tuulik-nonexistent-tool-xyz"),
            "tuulik-nonexistent-tool-xyz",
        )
        .expect_err("missing tool must fail clearly");
        assert!(err.contains("tuulik-nonexistent-tool-xyz"));
        assert!(err.contains("not found"));
    }
}
