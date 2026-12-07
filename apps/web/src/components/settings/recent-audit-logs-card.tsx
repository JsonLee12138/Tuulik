import { useState } from "react";
import {
  CheckCircle2Icon,
  HistoryIcon,
  Loader2Icon,
  RefreshCwIcon,
  ShieldCheckIcon,
  Undo2Icon,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import { Skeleton } from "@/components/ui/skeleton";
import { toast } from "@/components/ui/toast";
import { formatDateTimeLabel } from "@/lib/format";
import { useAuditLogs, useUndoAuditAction } from "@/services/queries/cleanup";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import type { AuditLogSummary } from "@/services/transport";

function formatFriendlyAuditAction(action: string, isChinese: boolean): string {
  switch (action) {
    case "approval.expired":
      return isChinese ? "待审提案已过期失效" : "Pending proposal expired";
    case "bulk_cleanup.archive":
      return isChinese ? "批量归档邮件" : "Bulk archive messages";
    case "bulk_cleanup.trash":
      return isChinese ? "批量移至回收站" : "Bulk move to Trash";
    case "bulk_cleanup.expunge":
      return isChinese ? "确认永久删除邮件" : "Confirmed permanent deletion";
    case "bulk_cleanup.expunge:os_auth_denied":
      return isChinese ? "永久删除身份验证未通过" : "Permanent deletion auth cancelled";
    case "high_risk_unsubscribe":
      return isChinese ? "执行高风险退订" : "Executed unsubscribe request";
    case "message.triage_mark":
      return isChinese ? "调整邮件分类与提醒" : "Adjusted message triage";
    default:
      return action
        .replace(/[._:]/g, " ")
        .replace(/\b\w/g, (ch) => ch.toUpperCase());
  }
}

function formatFriendlyActor(actor: string, isChinese: boolean): string {
  switch (actor) {
    case "user":
    case "desktop_ui":
      return isChinese ? "桌面操作" : "Desktop App";
    case "mcp_client":
      return isChinese ? "外部智能助手" : "External Assistant";
    case "daemon_scheduler":
    case "scheduler":
      return isChinese ? "定时调度" : "Scheduled Check";
    case "distiller":
      return isChinese ? "自动规则蒸馏" : "Auto Rule Learning";
    default:
      return actor
        .replace(/[_-]/g, " ")
        .replace(/\b\w/g, (ch) => ch.toUpperCase());
  }
}

export function RecentAuditLogsCard() {
  const { t, i18n } = useTranslation("settings");
  const isChinese = i18n.language.startsWith("zh");
  const auditLogsQuery = useAuditLogs({ limit: 15 });
  const undoMutation = useUndoAuditAction();
  const [undoingAuditId, setUndoingAuditId] = useState<string | null>(null);

  const items = auditLogsQuery.data?.items ?? [];

  const handleUndo = async (entry: AuditLogSummary) => {
    if (!entry.undoToken || undoingAuditId) {
      return;
    }
    setUndoingAuditId(entry.id);
    const label = formatFriendlyAuditAction(entry.action, isChinese);
    try {
      await undoMutation.mutateAsync({ undoToken: entry.undoToken });
      toast.add({
        type: "success",
        title: t("rules.auditLogs.toastUndoTitle"),
        description: t("rules.auditLogs.toastUndoDescription", { action: label }),
      });
    } catch (error) {
      toast.add({
        type: "error",
        title: t("rules.auditLogs.undoErrorTitle"),
        description: sanitizeCredentialError(
          error,
          undefined,
          t("rules.auditLogs.undoErrorFallback"),
        ),
      });
    } finally {
      setUndoingAuditId(null);
    }
  };

  return (
    <Card className="gap-3.5 py-4 shadow-none">
      <CardHeader className="px-4 py-0">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="space-y-0.5">
            <CardTitle className="flex items-center gap-1.5 text-sm font-semibold">
              <HistoryIcon
                className="size-4 text-muted-foreground"
                aria-hidden="true"
              />
              {t("rules.auditLogs.title")}
            </CardTitle>
            <CardDescription className="text-xs">
              {t("rules.auditLogs.description")}
            </CardDescription>
          </div>
          <Button
            type="button"
            variant="outline"
            size="xs"
            disabled={auditLogsQuery.isFetching}
            onClick={() => void auditLogsQuery.refetch()}
            className="h-7 gap-1 px-2.5 text-xs"
          >
            <RefreshCwIcon
              className={auditLogsQuery.isFetching ? "size-3 animate-spin" : "size-3"}
              aria-hidden="true"
            />
            {t("rules.auditLogs.refreshButton")}
          </Button>
        </div>
      </CardHeader>

      <CardContent className="px-4 py-0">
        {auditLogsQuery.isLoading ? (
          <div
            role="status"
            aria-label={t("rules.auditLogs.loadingLabel")}
            className="space-y-2"
          >
            <Skeleton className="h-14 w-full rounded-lg" />
            <Skeleton className="h-14 w-full rounded-lg" />
          </div>
        ) : auditLogsQuery.error ? (
          <Alert variant="destructive">
            <AlertTitle>{t("rules.auditLogs.loadErrorTitle")}</AlertTitle>
            <AlertDescription>
              {sanitizeCredentialError(
                auditLogsQuery.error,
                undefined,
                t("rules.auditLogs.loadErrorFallback"),
              )}
            </AlertDescription>
          </Alert>
        ) : items.length === 0 ? (
          <Empty className="gap-2 rounded-lg border py-6">
            <EmptyHeader className="gap-1.5">
              <EmptyMedia variant="icon">
                <HistoryIcon className="size-4" aria-hidden="true" />
              </EmptyMedia>
              <EmptyTitle className="text-sm">
                {t("rules.auditLogs.emptyTitle")}
              </EmptyTitle>
              <EmptyDescription className="text-xs">
                {t("rules.auditLogs.emptyDescription")}
              </EmptyDescription>
            </EmptyHeader>
          </Empty>
        ) : (
          <ul className="divide-y divide-border/70 rounded-lg border border-border/80">
            {items.map((entry) => {
              const actionLabel = formatFriendlyAuditAction(entry.action, isChinese);
              const actorLabel = formatFriendlyActor(entry.actor, isChinese);
              const isUndoing = undoingAuditId === entry.id;
              return (
                <li
                  key={entry.id}
                  className="flex flex-wrap items-center justify-between gap-3 px-3.5 py-2.5"
                >
                  <div className="min-w-0 space-y-1">
                    <div className="flex flex-wrap items-center gap-1.5">
                      <span className="text-xs font-medium text-foreground">
                        {actionLabel}
                      </span>
                      {entry.affectedCount > 0 && (
                        <Badge
                          variant="secondary"
                          className="h-4.5 rounded-sm px-1.5 text-[10px] tabular-nums"
                        >
                          {entry.affectedCount}
                        </Badge>
                      )}
                      {entry.osAuthVerified && (
                        <Badge
                          variant="outline"
                          className="h-4.5 gap-0.5 rounded-sm border-emerald-500/35 bg-emerald-500/10 px-1.5 text-[10px] text-emerald-700 dark:text-emerald-300"
                        >
                          <ShieldCheckIcon className="size-2.5" aria-hidden="true" />
                          {isChinese ? "身份已确认" : "Verified"}
                        </Badge>
                      )}
                      {entry.undoneAt ? (
                        <Badge
                          variant="outline"
                          className="h-4.5 gap-0.5 rounded-sm px-1.5 text-[10px] text-muted-foreground"
                        >
                          <CheckCircle2Icon className="size-2.5" aria-hidden="true" />
                          {t("rules.auditLogs.undoneBadge", {
                            time: formatDateTimeLabel(entry.undoneAt),
                          })}
                        </Badge>
                      ) : entry.canUndo ? (
                        <Badge
                          variant="outline"
                          className="h-4.5 rounded-sm border-sky-500/35 bg-sky-500/10 px-1.5 text-[10px] text-sky-700 dark:text-sky-300"
                        >
                          {t("rules.auditLogs.reversibleBadge")}
                        </Badge>
                      ) : (
                        <Badge
                          variant="outline"
                          className="h-4.5 rounded-sm px-1.5 text-[10px] text-muted-foreground"
                        >
                          {t("rules.auditLogs.irreversibleBadge")}
                        </Badge>
                      )}
                    </div>
                    <div className="flex flex-wrap items-center gap-2 text-[11px] text-muted-foreground">
                      <span>
                        {t("rules.auditLogs.actorLabel")}
                        {actorLabel}
                      </span>
                      <span>·</span>
                      <span className="tabular-nums">
                        {formatDateTimeLabel(entry.createdAt)}
                      </span>
                    </div>
                  </div>

                  {entry.canUndo && entry.undoToken && !entry.undoneAt && (
                    <Button
                      type="button"
                      variant="outline"
                      size="xs"
                      disabled={isUndoing}
                      onClick={() => void handleUndo(entry)}
                      aria-label={t("rules.auditLogs.undoAria", {
                        action: actionLabel,
                      })}
                      className="h-7 shrink-0 gap-1 px-2.5 text-xs"
                    >
                      {isUndoing ? (
                        <>
                          <Loader2Icon
                            className="size-3 animate-spin"
                            aria-hidden="true"
                          />
                          {t("rules.auditLogs.undoingButton")}
                        </>
                      ) : (
                        <>
                          <Undo2Icon className="size-3" aria-hidden="true" />
                          {t("rules.auditLogs.undoButton")}
                        </>
                      )}
                    </Button>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </CardContent>
    </Card>
  );
}
