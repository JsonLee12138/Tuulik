//! Build-time release channel selection for `tuulik-daemon`.
//!
//! `cfg!(debug_assertions)` always forces `dev` at runtime regardless of this
//! variable. Release builds default to `dev` and adopt `stable` when
//! `TUULIK_RELEASE_CHANNEL=stable` (or `beta`/`release` aliases) is supplied.

fn main() {
    println!("cargo:rerun-if-env-changed=TUULIK_RELEASE_CHANNEL");
    println!("cargo:rerun-if-env-changed=TUULIK_MACOS_SIGNED");

    let raw = std::env::var("TUULIK_RELEASE_CHANNEL").unwrap_or_default();
    let trimmed = raw.trim();
    let channel = if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("dev") {
        "dev"
    } else if trimmed.eq_ignore_ascii_case("stable")
        || trimmed.eq_ignore_ascii_case("beta")
        || trimmed.eq_ignore_ascii_case("release")
    {
        "stable"
    } else {
        println!(
            "cargo::error=unsupported TUULIK_RELEASE_CHANNEL `{trimmed}` (expected `dev`, `stable`, `beta`, or `release`)"
        );
        std::process::exit(1);
    };

    let raw_signed = std::env::var("TUULIK_MACOS_SIGNED").unwrap_or_default();
    let trimmed_signed = raw_signed.trim();
    let signed = if trimmed_signed == "1"
        || trimmed_signed.eq_ignore_ascii_case("true")
    {
        "1"
    } else {
        "0"
    };

    println!("cargo:rustc-env=TUULIK_COMPILED_CHANNEL={channel}");
    println!("cargo:rustc-env=TUULIK_MACOS_SIGNED={signed}");
}
