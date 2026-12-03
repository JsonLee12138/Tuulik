import { CpuIcon, ShieldAlertIcon } from "lucide-react";
import { Separator } from "@/components/ui/separator";
import { formatBytes, formatHitRate, formatScheduleLabel } from "@/lib/format";
import { cn } from "@/lib/utils";
import type {
  AiRoutingStatus,
  DaemonStatus,
  TransportMode,
} from "@/services/transport";

export interface StatusBarProps {
  transportMode: TransportMode;
  daemonStatus: DaemonStatus | undefined;
  daemonLoading: boolean;
  daemonError: Error | null;
  aiRoutingStatus: AiRoutingStatus | undefined;
  aiLoading: boolean;
  aiError: Error | null;
  onOpenApprovals: () => void;
  onOpenAiRouting: () => void;
}

export function StatusBar({
  transportMode,
  daemonStatus,
  daemonLoading,
  daemonError,
  aiRoutingStatus,
  aiLoading,
  aiError,
  onOpenApprovals,
  onOpenAiRouting,
}: StatusBarProps) {
  const isConnected = Boolean(daemonStatus?.connected) && !daemonError;

  return (
    <footer
      aria-label="守护进程与 AI 路由状态条"
      className="flex h-(--status-bar-height) shrink-0 items-center justify-between gap-3 border-t border-border bg-sidebar px-3 text-[11px] text-muted-foreground select-none"
    >
      {/* Left: Daemon connection, version, RSS, next distillation */}
      <div className="flex min-w-0 items-center gap-2.5 overflow-hidden">
        <span className="flex shrink-0 items-center gap-1.5 font-medium text-foreground">
          <span
            aria-hidden="true"
            className={cn(
              "size-2 rounded-full",
              daemonLoading
                ? "bg-amber-500"
                : isConnected
                  ? "bg-emerald-500"
                  : "bg-destructive",
            )}
          />
          <span>
            {daemonLoading
              ? "守护进程连接中"
              : daemonError
                ? "守护进程连接异常"
                : isConnected
                  ? "守护进程在线"
                  : "守护进程离线"}
          </span>
        </span>

        {daemonStatus && !daemonError && (
          <>
            <span className="hidden shrink-0 tabular-nums sm:inline">
              v{daemonStatus.daemonVersion}
            </span>
            <Separator orientation="vertical" className="hidden h-3 sm:block" />
            <span className="shrink-0 tabular-nums">
              {formatBytes(daemonStatus.rssBytes)} RSS
            </span>
            <Separator orientation="vertical" className="hidden h-3 md:block" />
            <span className="hidden truncate tabular-nums md:inline">
              下次蒸馏 {formatScheduleLabel(daemonStatus.nextDistillationAt)}
            </span>
          </>
        )}

        <Separator orientation="vertical" className="hidden h-3 xl:block" />
        <span className="hidden shrink-0 rounded bg-muted px-1.5 py-0.5 text-[10px] font-medium text-muted-foreground xl:inline">
          {transportMode === "tauri" ? "Tauri IPC" : "Browser Mock"}
        </span>
      </div>

      {/* Right: AI Routing & 30d L0 Hit Rate + Pending Approvals */}
      <div className="flex shrink-0 items-center gap-2.5">
        {daemonStatus && !daemonError && daemonStatus.pendingApprovalCount > 0 && (
          <button
            type="button"
            onClick={onOpenApprovals}
            className="hidden items-center gap-1 rounded px-1.5 py-0.5 text-amber-700 transition-colors hover:bg-muted dark:text-amber-300 sm:inline-flex"
          >
            <ShieldAlertIcon className="size-3" aria-hidden="true" />
            <span className="tabular-nums">
              待审批 {daemonStatus.pendingApprovalCount}
            </span>
          </button>
        )}

        <button
          type="button"
          onClick={onOpenAiRouting}
          className="flex items-center gap-2 rounded px-1.5 py-0.5 transition-colors hover:bg-muted hover:text-foreground"
        >
          <CpuIcon className="size-3 shrink-0" aria-hidden="true" />
          {aiLoading ? (
            <span>AI 状态检测中...</span>
          ) : aiError ? (
            <span>AI 路由异常</span>
          ) : aiRoutingStatus ? (
            <span className="flex items-center gap-2 tabular-nums">
              <span className="hidden max-w-44 truncate lg:inline">
                {aiRoutingStatus.decisionProvider}
              </span>
              <span className="hidden max-w-44 truncate xl:inline">
                / {aiRoutingStatus.generativeProvider}
              </span>
              <span className="font-medium text-foreground">
                L0 {formatHitRate(aiRoutingStatus.l0HitRate30d)}
              </span>
              <span className="hidden sm:inline">
                · {aiRoutingStatus.aiCalls30d} 次调用
              </span>
            </span>
          ) : (
            <span>AI 路由不可用</span>
          )}
        </button>
      </div>
    </footer>
  );
}
