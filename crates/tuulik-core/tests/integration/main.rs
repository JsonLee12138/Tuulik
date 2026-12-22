//! Consolidated integration test binary for `tuulik-core`.

#![expect(
    clippy::expect_used,
    reason = "clippy.toml allow-expect-in-tests does not cover non-#[test] helpers in integration test crates"
)]

mod analytics_distillation_cleanup;
mod mcp_stdio;
mod smart_reading_assistant;
