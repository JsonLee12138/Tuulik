import { useState } from "react";
import { UndoIcon } from "@animateicons/react/lucide";
import {
  CheckCircle2Icon,
  HistoryIcon,
  Loader2Icon,
  RefreshCwIcon,
  ShieldCheckIcon,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { AnimatedIconButton } from "@/components/settings/animated-icon-button";
import type { TFunction } from "i18next";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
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

function formatFriendlyAuditAction(t: TFunction<"settings">, action: string): string {
  switch (action) {
    case "approval.expired":
      return t("rules.auditLogs.actions.approvalExpired");
    case "approval.replay":
    case "expunge_messages:rejected":
    case "bulk_cross_category_delete:rejected":
    case "high_risk_unsubscribe:rejected":
    case "high_risk_rule_change:rejected":
      return t("rules.auditLogs.actions.approvalRejected");
    case "audit.undo":
      return t("rules.auditLogs.actions.auditUndo");
    case "account.create":
      return t("rules.auditLogs.actions.accountCreate");
    case "account.delete":
      return t("rules.auditLogs.actions.accountDelete");
    case "credential.save":
      return t("rules.auditLogs.actions.credentialSave");
    case "bulk_cleanup.archive":
    case "cleanup.archive":
      return t("rules.auditLogs.actions.cleanupArchive");
    case "bulk_cleanup.trash":
    case "cleanup.trash":
      return t("rules.auditLogs.actions.cleanupTrash");
    case "bulk_cleanup.expunge":
    case "cleanup.expunge":
    case "expunge_messages":
      return t("rules.auditLogs.actions.cleanupExpunge");
    case "cleanup.expunge_deferred":
      return t("rules.auditLogs.actions.cleanupExpungeDeferred");
    case "bulk_cleanup.expunge:os_auth_denied":
    case "expunge_messages:os_auth_denied":
    case "bulk_cross_category_delete:os_auth_denied":
      return t("rules.auditLogs.actions.expungeAuthDenied");
    case "bulk_cross_category_delete":
      return t("rules.auditLogs.actions.bulkCrossCategoryDelete");
    case "high_risk_unsubscribe":
      return t("rules.auditLogs.actions.highRiskUnsubscribe");
    case "high_risk_unsubscribe:failed":
      return t("rules.auditLogs.actions.unsubscribeFailed");
    case "send_email":
      return t("rules.auditLogs.actions.sendEmail");
    case "send_email:failed":
      return t("rules.auditLogs.actions.sendEmailFailed");
    case "send_email.rejected":
      return t("rules.auditLogs.actions.approvalRejected");
    case "mcp.send_email_queued":
      return t("rules.auditLogs.actions.mcpSendEmailQueued");
    case "assistant.a2ui_repair_lesson":
      return t("rules.auditLogs.actions.assistantRepairLesson");
    case "high_risk_rule_change":
      return t("rules.auditLogs.actions.highRiskRuleChange");
    case "unsubscribe":
      return t("rules.auditLogs.actions.unsubscribe");
    case "message.triage_mark":
      return t("rules.auditLogs.actions.messageTriageMark");
    case "message.star":
      return t("rules.auditLogs.actions.messageStar");
    case "message.unstar":
      return t("rules.auditLogs.actions.messageUnstar");
    case "message.restore":
      return t("rules.auditLogs.actions.messageRestore");
    case "message.report_spam":
      return t("rules.auditLogs.actions.messageReportSpam");
    case "message.mark_not_spam":
      return t("rules.auditLogs.actions.messageMarkNotSpam");
    case "distill.daily":
    case "distill.weekly":
    case "distill.monthly":
    case "distill.rollback":
      return t("rules.auditLogs.actions.distillRun");
    case "mcp.create_category":
      return t("rules.auditLogs.actions.mcpCreateCategory");
    case "mcp.update_category":
      return t("rules.auditLogs.actions.mcpUpdateCategory");
    case "mcp.classify_messages":
      return t("rules.auditLogs.actions.mcpClassifyMessages");
    case "mcp.mark_rule":
      return t("rules.auditLogs.actions.mcpMarkRule");
    case "mcp.archive_messages":
      return t("rules.auditLogs.actions.mcpArchiveMessages");
    case "mcp.trash_messages":
      return t("rules.auditLogs.actions.mcpTrashMessages");
    case "mcp.trash_escalated":
      return t("rules.auditLogs.actions.mcpTrashEscalated");
    case "mcp.expunge_messages":
    case "mcp.expunge_queued":
      return t("rules.auditLogs.actions.mcpExpungeQueued");
    case "mcp.bulk_cross_category_delete":
    case "mcp.bulk_delete_queued":
      return t("rules.auditLogs.actions.mcpBulkDeleteQueued");
    case "mcp.high_risk_unsubscribe":
    case "mcp.high_risk_unsubscribe_queued":
      return t("rules.auditLogs.actions.mcpUnsubscribeQueued");
    case "mcp.l3_queued":
      return t("rules.auditLogs.actions.mcpQueued");
    case "mcp.expunge_rejected":
    case "mcp.bulk_delete_rejected":
    case "mcp.high_risk_unsubscribe_rejected":
    case "mcp.l3_rejected":
      return t("rules.auditLogs.actions.mcpRejected");
    default:
      return t("rules.auditLogs.actions.other");
  }
}

function formatFriendlyActor(t: TFunction<"settings">, actor: string): string {
  switch (actor) {
    case "user":
    case "desktop_ui":
    case "gui_user":
    case "user_mark":
    case "userMark":
      return t("rules.auditLogs.actors.user");
    case "user_assistant_confirm":
      return t("rules.auditLogs.actors.assistantConfirm");
    case "user_assistant_repair":
      return t("rules.auditLogs.actors.assistantRepair");
    case "mcp_client":
    case "mcpClient":
      return t("rules.auditLogs.actors.mcpClient");
    case "daemon_scheduler":
    case "scheduler":
      return t("rules.auditLogs.actors.scheduler");
    case "distiller":
    case "distill_scheduler":
      return t("rules.auditLogs.actors.distiller");
    case "system":
    case "ipc_client":
      return t("rules.auditLogs.actors.system");
    default:
      return t("rules.auditLogs.actors.other");
  }
}

export function RecentAuditLogsCard() {
  const { t } = useTranslation("settings");
  const auditLogsQuery = useAuditLogs({ limit: 15 });
  const undoMutation = useUndoAuditAction();
  const [undoingAuditId, setUndoingAuditId] = useState<string | null>(null);

  const items = auditLogsQuery.data?.items ?? [];

  const handleUndo = async (entry: AuditLogSummary) => {
    if (!entry.undoToken || undoingAuditId) {
      return;
    }

    setUndoingAuditId(entry.id);
    const label = formatFriendlyAuditAction(t, entry.action);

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
              <HistoryIcon className="size-4 text-muted-foreground" aria-hidden="true" />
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
          <div role="status" aria-label={t("rules.auditLogs.loadingLabel")} className="space-y-2">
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
              <EmptyTitle className="text-sm">{t("rules.auditLogs.emptyTitle")}</EmptyTitle>
              <EmptyDescription className="text-xs">
                {t("rules.auditLogs.emptyDescription")}
              </EmptyDescription>
            </EmptyHeader>
          </Empty>
        ) : (
          <ul className="divide-y divide-border/70 rounded-lg border border-border/80">
            {items.map((entry) => {
              const actionLabel = formatFriendlyAuditAction(t, entry.action);
              const actorLabel = formatFriendlyActor(t, entry.actor);
              const isUndoing = undoingAuditId === entry.id;

              return (
                <li
                  key={entry.id}
                  className="flex flex-wrap items-center justify-between gap-3 px-3.5 py-2.5"
                >
                  <div className="min-w-0 space-y-1">
                    <div className="flex flex-wrap items-center gap-1.5">
                      <span className="text-xs font-medium text-foreground">{actionLabel}</span>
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
                          {t("rules.auditLogs.verifiedBadge")}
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
                      <span className="tabular-nums">{formatDateTimeLabel(entry.createdAt)}</span>
                    </div>
                  </div>

                  {entry.canUndo && entry.undoToken && !entry.undoneAt && (
                    <AnimatedIconButton
                      type="button"
                      variant="outline"
                      size="xs"
                      disabled={isUndoing}
                      onClick={() => void handleUndo(entry)}
                      aria-label={t("rules.auditLogs.undoAria", {
                        action: actionLabel,
                      })}
                      className="h-7 shrink-0 gap-1 px-2.5 text-xs"
                      renderIcon={(iconProps) =>
                        isUndoing ? (
                          <Loader2Icon className="size-3 animate-spin" aria-hidden="true" />
                        ) : (
                          <UndoIcon size={12} className="size-3" {...iconProps} />
                        )
                      }
                    >
                      {isUndoing
                        ? t("rules.auditLogs.undoingButton")
                        : t("rules.auditLogs.undoButton")}
                    </AnimatedIconButton>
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
