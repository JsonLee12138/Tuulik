//! Consolidated integration test binary for `tuulik-daemon`.
//!
//! `credentials_ipc.rs` remains a standalone test binary because it installs a
//! process-global `tracing::subscriber::set_global_default` to capture logs
//! emitted from background daemon threads.

#![expect(
    clippy::expect_used,
    reason = "clippy.toml allow-expect-in-tests does not cover non-#[test] helpers in integration test crates"
)]

mod account_mail_ipc;
mod ai_triage_notification_ipc;
mod analytics_cleanup_ipc;
mod autostart_tray_ipc;
mod batched_approval;
mod ipc_server;
mod mcp_backend;
mod outbox_worker;
mod sync_supervisor_e2e;
mod triage_pipeline;
