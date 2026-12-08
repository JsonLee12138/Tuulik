//! Headless system-tray status model, menu builder, and action dispatcher for
//! `tuulik-daemon` (zero `WebView` or GUI toolkit dependencies).
//!
//! Computes real-time multi-account sync status summaries (idling keepalive
//! count, active sync count, reconnecting/backoff count, auth-expired alerts,
//! and latest sync timestamp) and wires the manual **"立即同步全部账号"**
//! tray menu action directly to [`SyncSupervisorHandle`].

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tuulik_core::{
    AccountSummaryDto, CoreError, SyncStatus, TraySyncSummaryDto,
    TriggerSyncResponseDto, TuulikService,
};

use crate::sync_runner::{AccountSyncExecutor, run_account_sync};
use crate::sync_supervisor::{SupervisorSnapshot, SyncSupervisorHandle};

/// Stable tray menu item IDs shared between `tuulik-daemon` and `tuulik-app`.
pub const TRAY_ITEM_STATUS: &str = "sync_status";
pub const TRAY_ITEM_OPEN_MAIN: &str = "open_main";
pub const TRAY_ITEM_SYNC_ALL: &str = "sync_all_now";
pub const TRAY_ITEM_AUTOSTART: &str = "toggle_autostart";
pub const TRAY_ITEM_QUIT: &str = "quit";

/// Declarative menu item descriptor rendered by the desktop tray shell.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrayMenuItemModel {
    pub id: String,
    pub label: String,
    pub enabled: bool,
}

/// Complete tray menu & tooltip model derived from live sync state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrayMenuModel {
    pub summary: TraySyncSummaryDto,
    pub items: Vec<TrayMenuItemModel>,
}

/// User-triggered tray menu action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    OpenMainWindow,
    SyncAllNow,
    SetAutostart(bool),
    Quit,
}

/// Outcome returned by [`TrayActionDispatcher::handle`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayActionResult {
    OpenMainWindow,
    SyncTriggered {
        supervisor_notified: bool,
        sync_response: Option<TriggerSyncResponseDto>,
    },
    AutostartUpdated {
        enabled: bool,
    },
    QuitRequested,
}

/// Build a [`TraySyncSummaryDto`] from a live [`SupervisorSnapshot`].
pub fn summarize_supervisor_snapshot(
    snap: &SupervisorSnapshot,
) -> TraySyncSummaryDto {
    let status_line = format_status_line(
        snap.total_accounts,
        snap.idling_accounts,
        snap.syncing_accounts,
        snap.reconnecting_accounts,
        snap.auth_expired_accounts,
    );
    let tooltip = format_tooltip(&status_line, snap.last_sync_at.as_deref());
    TraySyncSummaryDto {
        total_accounts: snap.total_accounts,
        idling_accounts: snap.idling_accounts,
        syncing_accounts: snap.syncing_accounts,
        reconnecting_accounts: snap.reconnecting_accounts,
        suspended_accounts: snap.suspended_accounts,
        auth_expired_accounts: snap.auth_expired_accounts,
        last_sync_at: snap.last_sync_at.clone(),
        status_line,
        tooltip,
    }
}

/// Derive a fallback [`TraySyncSummaryDto`] directly from persisted
/// [`AccountSummaryDto`] rows when the live supervisor is inactive.
pub fn summarize_persisted_accounts(
    accounts: &[AccountSummaryDto],
) -> TraySyncSummaryDto {
    let mut idling = 0_u32;
    let mut syncing = 0_u32;
    let mut reconnecting = 0_u32;
    let mut auth_expired = 0_u32;
    let mut last_sync_at: Option<String> = None;

    for acc in accounts {
        match acc.sync_status {
            SyncStatus::Idle => idling = idling.saturating_add(1),
            SyncStatus::Syncing => syncing = syncing.saturating_add(1),
            SyncStatus::Error => reconnecting = reconnecting.saturating_add(1),
            SyncStatus::AuthExpired => {
                auth_expired = auth_expired.saturating_add(1);
            }
        }
        if let Some(ts) = &acc.last_sync_at
            && last_sync_at.as_deref().is_none_or(|cur| ts.as_str() > cur)
        {
            last_sync_at = Some(ts.clone());
        }
    }

    let total = accounts.len() as u32;
    let status_line =
        format_status_line(total, idling, syncing, reconnecting, auth_expired);
    let tooltip = format_tooltip(&status_line, last_sync_at.as_deref());

    TraySyncSummaryDto {
        total_accounts: total,
        idling_accounts: idling,
        syncing_accounts: syncing,
        reconnecting_accounts: reconnecting,
        suspended_accounts: 0,
        auth_expired_accounts: auth_expired,
        last_sync_at,
        status_line,
        tooltip,
    }
}

/// Build the complete [`TrayMenuModel`] for a given sync summary and autostart
/// setting.
pub fn build_tray_menu_model(
    summary: TraySyncSummaryDto,
    autostart_enabled: bool,
) -> TrayMenuModel {
    let autostart_label = if autostart_enabled {
        "开机自启：已开启".to_owned()
    } else {
        "开机自启：已关闭".to_owned()
    };
    let items = vec![
        TrayMenuItemModel {
            id: TRAY_ITEM_STATUS.to_owned(),
            label: summary.status_line.clone(),
            enabled: false,
        },
        TrayMenuItemModel {
            id: TRAY_ITEM_OPEN_MAIN.to_owned(),
            label: "打开主窗口".to_owned(),
            enabled: true,
        },
        TrayMenuItemModel {
            id: TRAY_ITEM_SYNC_ALL.to_owned(),
            label: "立即同步全部账号".to_owned(),
            enabled: summary.total_accounts > 0,
        },
        TrayMenuItemModel {
            id: TRAY_ITEM_AUTOSTART.to_owned(),
            label: autostart_label,
            enabled: true,
        },
        TrayMenuItemModel {
            id: TRAY_ITEM_QUIT.to_owned(),
            label: "退出".to_owned(),
            enabled: true,
        },
    ];
    TrayMenuModel { summary, items }
}

/// Headless tray action dispatcher bridging tray menu clicks directly into
/// [`SyncSupervisorHandle`] and [`TuulikService`].
#[derive(Debug)]
pub struct TrayActionDispatcher {
    service: Arc<TuulikService>,
    supervisor: Option<SyncSupervisorHandle>,
    sync_executor: Option<Arc<dyn AccountSyncExecutor>>,
}

impl TrayActionDispatcher {
    pub const fn new(
        service: Arc<TuulikService>,
        supervisor: Option<SyncSupervisorHandle>,
        sync_executor: Option<Arc<dyn AccountSyncExecutor>>,
    ) -> Self {
        Self {
            service,
            supervisor,
            sync_executor,
        }
    }

    /// Build the live [`TraySyncSummaryDto`], preferring the active
    /// [`SyncSupervisorHandle`] snapshot when running.
    pub fn current_summary(&self) -> Result<TraySyncSummaryDto, CoreError> {
        if let Some(sup) = &self.supervisor {
            let snap = sup.snapshot();
            if snap.total_accounts > 0 {
                return Ok(summarize_supervisor_snapshot(&snap));
            }
        }
        let accounts = self.service.list_accounts()?;
        Ok(summarize_persisted_accounts(&accounts))
    }

    /// Build the full [`TrayMenuModel`] including live sync status and
    /// autostart status.
    pub fn build_menu(&self) -> Result<TrayMenuModel, CoreError> {
        let summary = self.current_summary()?;
        let autostart =
            self.service.get_autostart_status().is_ok_and(|s| s.enabled);
        Ok(build_tray_menu_model(summary, autostart))
    }

    /// Dispatch a user [`TrayAction`] directly to the supervisor / service.
    pub fn handle(
        &self,
        action: TrayAction,
    ) -> Result<TrayActionResult, CoreError> {
        match action {
            TrayAction::OpenMainWindow => Ok(TrayActionResult::OpenMainWindow),
            TrayAction::SyncAllNow => {
                if let Some(sup) = &self.supervisor {
                    let sync_response =
                        sup.request_sync_async(None, None, false)?;
                    return Ok(TrayActionResult::SyncTriggered {
                        supervisor_notified: true,
                        sync_response: Some(sync_response),
                    });
                }
                let sync_response = if let Some(exec) = &self.sync_executor {
                    Some(run_account_sync(&self.service, exec.as_ref(), None)?)
                } else {
                    None
                };
                Ok(TrayActionResult::SyncTriggered {
                    supervisor_notified: false,
                    sync_response,
                })
            }
            TrayAction::SetAutostart(enabled) => {
                let status = self.service.set_autostart_enabled(enabled)?;
                Ok(TrayActionResult::AutostartUpdated {
                    enabled: status.enabled,
                })
            }
            TrayAction::Quit => Ok(TrayActionResult::QuitRequested),
        }
    }
}

fn format_status_line(
    total: u32,
    idling: u32,
    syncing: u32,
    reconnecting: u32,
    auth_expired: u32,
) -> String {
    if total == 0 {
        return "Tuulik · 尚未配置邮箱账号".to_owned();
    }
    if auth_expired > 0 {
        return format!(
            "Tuulik · {auth_expired}/{total} 个账号认证已过期，请重新授权"
        );
    }
    if syncing > 0 {
        return format!("Tuulik · 正在同步 ({syncing}/{total})");
    }
    if reconnecting > 0 {
        return format!("Tuulik · {idling} 保活中 · {reconnecting} 重连中");
    }
    format!("Tuulik · {idling}/{total} 个账号保活中")
}

fn format_tooltip(status_line: &str, last_sync_at: Option<&str>) -> String {
    match last_sync_at {
        Some(ts) if !ts.is_empty() => format!("{status_line} · 最近同步 {ts}"),
        _ => status_line.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use tuulik_core::{AccountSummaryDto, SyncStatus};

    use super::{
        TRAY_ITEM_OPEN_MAIN, TRAY_ITEM_QUIT, TRAY_ITEM_STATUS,
        TRAY_ITEM_SYNC_ALL, build_tray_menu_model,
        summarize_persisted_accounts, summarize_supervisor_snapshot,
    };
    use crate::idle_fsm::IdleFsmState;
    use crate::sync_supervisor::{AccountRuntimeStatus, SupervisorSnapshot};

    #[test]
    fn tray_summary_reflects_idling_syncing_reconnecting_and_auth_expired() {
        let snap = SupervisorSnapshot {
            total_accounts: 3,
            idling_accounts: 1,
            syncing_accounts: 0,
            reconnecting_accounts: 1,
            suspended_accounts: 0,
            auth_expired_accounts: 1,
            last_sync_at: Some("2026-12-03T12:00:00Z".to_owned()),
            accounts: vec![AccountRuntimeStatus {
                account_id: "a1".to_owned(),
                email: "a@qq.com".to_owned(),
                provider_id: "qq".to_owned(),
                state: IdleFsmState::Idling,
                sync_status: SyncStatus::Idle,
                last_sync_at: Some("2026-12-03T12:00:00Z".to_owned()),
                last_error: None,
                consecutive_failures: 0,
            }],
        };

        let summary = summarize_supervisor_snapshot(&snap);
        assert_eq!(summary.total_accounts, 3);
        assert_eq!(summary.idling_accounts, 1);
        assert_eq!(summary.reconnecting_accounts, 1);
        assert_eq!(summary.auth_expired_accounts, 1);
        assert!(summary.status_line.contains("认证已过期"));
        assert!(summary.tooltip.contains("2026-12-03T12:00:00Z"));

        let menu = build_tray_menu_model(summary, true);
        assert_eq!(menu.items[0].id, TRAY_ITEM_STATUS);
        assert!(!menu.items[0].enabled);
        assert!(
            menu.items
                .iter()
                .any(|i| i.id == TRAY_ITEM_OPEN_MAIN && i.enabled)
        );
        assert!(menu.items.iter().any(|i| {
            i.id == TRAY_ITEM_SYNC_ALL
                && i.label == "立即同步全部账号"
                && i.enabled
        }));
        assert!(
            menu.items
                .iter()
                .any(|i| i.id == TRAY_ITEM_QUIT && i.enabled)
        );

        let fallback = summarize_persisted_accounts(&[AccountSummaryDto {
            id: "a1".to_owned(),
            email: "a@163.com".to_owned(),
            display_name: "163".to_owned(),
            provider_id: "netease_163".to_owned(),
            sync_status: SyncStatus::Idle,
            unread_count: 2,
            last_sync_at: Some("2026-12-03T12:30:00Z".to_owned()),
            last_error: None,
            auth_mode: None,
            imap_host: None,
            imap_port: None,
            smtp_host: None,
            smtp_port: None,
        }]);
        assert_eq!(fallback.idling_accounts, 1);
        assert!(fallback.status_line.contains("1/1 个账号保活中"));
    }
}
