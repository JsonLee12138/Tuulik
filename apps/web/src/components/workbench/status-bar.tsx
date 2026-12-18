import { AlertTriangleIcon } from "lucide-react";
import {
  CpuIcon,
  DownloadIcon,
  ShieldAlertIcon,
} from "@animateicons/react/lucide";
import { useTranslation } from "react-i18next";
import { Separator } from "@/components/ui/separator";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import {
  formatDecisionProviderLabel,
  formatHitRate,
  formatScheduleLabel,
  formatTokenCount,
} from "@/lib/format";
import {
  openAppUpdateDialog,
  useAppUpdateStore,
} from "@/services/queries/app-update";
import type { AiRoutingStatus, DaemonStatus } from "@/services/transport";

export interface StatusBarProps {
  daemonStatus: DaemonStatus | undefined;
  daemonLoading: boolean;
  daemonError: unknown;
  aiRoutingStatus: AiRoutingStatus | undefined;
  aiLoading: boolean;
  aiError: unknown;
  onOpenApprovals: () => void;
  onOpenAiRouting: () => void;
}

export function StatusBar({
  daemonStatus,
  daemonLoading,
  daemonError,
  aiRoutingStatus,
  aiLoading,
  aiError,
  onOpenApprovals,
  onOpenAiRouting,
}: StatusBarProps) {
  const { t } = useTranslation("sync");
  const updateSnapshot = useAppUpdateStore();
  const updateIcon = useAnimatedIcon({ initial: true, hover: true });
  const approvalsIcon = useAnimatedIcon({ initial: true, hover: true });
  const aiIcon = useAnimatedIcon({ initial: true, hover: true });
  const hasSyncServiceError =
    Boolean(daemonError) ||
    (!daemonLoading && Boolean(daemonStatus) && !daemonStatus?.connected);

  const updateBadgeText = (() => {
    const { uiState, availableUpdate } = updateSnapshot;
    if (uiState.phase === "downloading") {
      return t("statusBar.updateDownloading", { percent: uiState.percent });
    }
    if (uiState.phase === "readyToInstall") {
      return t("statusBar.updateReady", { version: uiState.info.latestVersion });
    }
    if (availableUpdate && !availableUpdate.skippedByUser) {
      return t("statusBar.updateAvailable", {
        version: availableUpdate.latestVersion,
      });
    }
    return null;
  })();

  return (
    <footer
      aria-label={t("statusBar.label")}
      className="flex h-(--status-bar-height) shrink-0 items-center justify-between gap-3 border-t border-border bg-sidebar px-3 text-[11px] text-muted-foreground select-none"
    >
      {/* Left: Only surface sync service issue when abnormal; keep healthy state quiet */}
      <div className="flex min-w-0 items-center gap-2.5 overflow-hidden">
        {hasSyncServiceError && (
          <span
            role="status"
            className="flex shrink-0 items-center gap-1.5 font-medium text-destructive"
          >
            <AlertTriangleIcon className="size-3 shrink-0" aria-hidden="true" />
            <span>
              {daemonError
                ? t("statusBar.serviceUnavailable")
                : t("statusBar.serviceDisconnected")}
            </span>
          </span>
        )}

        {daemonStatus && !daemonError && (
          <>
            <span className="hidden shrink-0 tabular-nums sm:inline">
              v{daemonStatus.daemonVersion}
            </span>
            {updateBadgeText && (
              <button
                type="button"
                onClick={openAppUpdateDialog}
                {...updateIcon.triggerProps}
                className="inline-flex shrink-0 items-center gap-1 rounded-full border border-primary/25 bg-primary/10 px-2 py-0.5 text-[10px] font-medium text-primary tabular-nums transition-colors hover:bg-primary/15"
              >
                <DownloadIcon {...updateIcon.iconProps} size={11} />
                <span>{updateBadgeText}</span>
              </button>
            )}
            <Separator orientation="vertical" className="hidden h-3 md:block" />
            <span className="hidden truncate tabular-nums md:inline">
              {t("statusBar.nextDistillation", {
                time: formatScheduleLabel(daemonStatus.nextDistillationAt),
              })}
            </span>
          </>
        )}
      </div>

      {/* Right: AI Routing & 30d L0 Hit Rate + Pending Approvals */}
      <div className="flex shrink-0 items-center gap-2.5">
        {daemonStatus && !daemonError && daemonStatus.pendingApprovalCount > 0 && (
          <button
            type="button"
            onClick={onOpenApprovals}
            {...approvalsIcon.triggerProps}
            className="hidden items-center gap-1 rounded px-1.5 py-0.5 text-amber-700 transition-colors hover:bg-muted dark:text-amber-300 sm:inline-flex"
          >
            <ShieldAlertIcon
              size={12}
              className="size-3"
              {...approvalsIcon.iconProps}
            />
            <span className="tabular-nums">
              {t("statusBar.pendingApprovals", {
                count: daemonStatus.pendingApprovalCount,
              })}
            </span>
          </button>
        )}

        <button
          type="button"
          onClick={onOpenAiRouting}
          {...aiIcon.triggerProps}
          className="flex items-center gap-2 rounded px-1.5 py-0.5 transition-colors hover:bg-muted hover:text-foreground"
        >
          <CpuIcon
            size={12}
            className="size-3 shrink-0"
            {...aiIcon.iconProps}
          />
          {aiLoading ? (
            <span>{t("statusBar.aiChecking")}</span>
          ) : aiError ? (
            <span>{t("statusBar.aiError")}</span>
          ) : aiRoutingStatus ? (
            <span className="flex items-center gap-2 tabular-nums">
              <span className="hidden max-w-44 truncate lg:inline">
                {formatDecisionProviderLabel(aiRoutingStatus.decisionProvider)}
              </span>
              <span className="hidden max-w-44 truncate xl:inline">
                / {aiRoutingStatus.generativeProvider}
              </span>
              <span className="font-medium text-foreground">
                L0 {formatHitRate(aiRoutingStatus.l0HitRate30d)}
              </span>
              <span className="hidden sm:inline">
                {t("statusBar.aiCalls", { count: aiRoutingStatus.aiCalls30d })}
              </span>
              {(aiRoutingStatus.totalTokens30d ?? 0) > 0 && (
                <span className="hidden md:inline">
                  {t("statusBar.aiTokens", {
                    tokens: formatTokenCount(aiRoutingStatus.totalTokens30d ?? 0),
                  })}
                </span>
              )}
            </span>
          ) : (
            <span>{t("statusBar.aiUnavailable")}</span>
          )}
        </button>
      </div>
    </footer>
  );
}
