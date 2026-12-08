//! Build-time release channel selection for `tuulik-daemon`.
//!
//! `cfg!(debug_assertions)` always forces `dev` at runtime regardless of this
//! variable. Release builds default to `dev` and adopt `stable` when
//! `TUULIK_RELEASE_CHANNEL=stable` (or `beta`/`release` aliases) is supplied.

fn main() {
    println!("cargo:rerun-if-env-changed=TUULIK_RELEASE_CHANNEL");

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
        panic!(
            "unsupported TUULIK_RELEASE_CHANNEL `{trimmed}` (expected `dev`, `stable`, `beta`, or `release`)"
        );
    };

    println!("cargo:rustc-env=TUULIK_COMPILED_CHANNEL={channel}");
}
