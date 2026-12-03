use serde_json::Value;
use tuulik_daemon::DaemonRuntime;

use crate::commands::AppState;
use crate::tauri_context;

#[test]
fn tauri_conf_preserves_day1_dev_url_and_frontend_dist_contract() {
    let raw = include_str!("../tauri.conf.json");
    let parsed: Value = serde_json::from_str(raw).expect("valid json");
    assert_eq!(parsed["build"]["devUrl"], "http://localhost:1420");
    assert_eq!(parsed["build"]["frontendDist"], "../../apps/web/dist");

    // Verify `tauri::generate_context!()` succeeds without `apps/web/dist`.
    let ctx = tauri_context();
    assert_eq!(ctx.config().identifier, "io.github.jsonlee12138.tuulik");
}

#[test]
fn app_state_forwards_all_five_day1_commands_to_tuulik_service() {
    let runtime = DaemonRuntime::boot_in_memory("app-test-token")
        .expect("boot daemon runtime");
    let state = AppState::new(runtime.service);

    let status = state.daemon_status().expect("get_daemon_status");
    assert!(status.connected);
    assert_eq!(status.active_accounts, 0);
    assert_eq!(status.pending_approval_count, 0);

    let accounts = state.accounts().expect("list_accounts");
    assert!(accounts.is_empty());

    let categories = state.categories().expect("list_categories");
    assert!(!categories.is_empty());
    assert!(categories.iter().any(|c| c.id == "verification"));

    let approvals = state.pending_approvals().expect("list_pending_approvals");
    assert!(approvals.is_empty());

    let routing = state.ai_routing_status().expect("get_ai_routing_status");
    assert_eq!(routing.decision_provider, "laya-sidecar");
    assert_eq!(routing.generative_provider, "direct-api");
}
