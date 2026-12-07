//! Build-time release channel selection for `tuulik-daemon`.
//!
//! `cfg!(debug_assertions)` always forces `dev` at runtime regardless of this
//! variable. Release builds default to `dev` and only adopt `beta` or `stable`
//! when `TUULIK_RELEASE_CHANNEL=beta|stable` is explicitly supplied.

fn main() {
    println!("cargo:rerun-if-env-changed=TUULIK_RELEASE_CHANNEL");

    let raw = std::env::var("TUULIK_RELEASE_CHANNEL").unwrap_or_default();
    let trimmed = raw.trim();
    let channel = if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("dev") {
        "dev"
    } else if trimmed.eq_ignore_ascii_case("beta") {
        "beta"
    } else if trimmed.eq_ignore_ascii_case("stable") {
        "stable"
    } else {
        panic!(
            "unsupported TUULIK_RELEASE_CHANNEL `{trimmed}` (expected `dev`, `beta`, or `stable`)"
        );
    };

    println!("cargo:rustc-env=TUULIK_COMPILED_CHANNEL={channel}");
}
