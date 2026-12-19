//! Consolidated integration test binary for `tuulik-mail`.

#![expect(
    clippy::expect_used,
    reason = "clippy.toml allow-expect-in-tests does not cover non-#[test] helpers in integration test crates"
)]

mod cn_protocol_replay;
mod imap_idle_engine;
mod imap_mutations;
mod rfc8058_unsubscribe;
