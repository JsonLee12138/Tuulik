import { useId, useMemo, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import {
  AlertTriangleIcon,
  ArchiveIcon,
  CheckCircle2Icon,
  ClockIcon,
  InboxIcon,
  Loader2Icon,
  RefreshCwIcon,
  ShieldAlertIcon,
  ShieldCheckIcon,
  StarIcon,
  Trash2Icon,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import { Input } from "@/components/ui/input";
import { Skeleton } from "@/components/ui/skeleton";
import { toast } from "@/components/ui/toast";
import { formatScheduleLabel } from "@/lib/format";
import { handleRadioGroupKeyDown } from "@/lib/radiogroup-key";
import { cn } from "@/lib/utils";
import {
  cleanupPlanQueryOptions,
  formatCleanupError,
  useExecuteCleanup,
} from "@/services/queries/cleanup";
import type {
  CleanupAction,
  CleanupExecutionResult,
  CleanupScope,
  PlanCleanupInput,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";

export interface CleanupPlanRequest {
  scope: CleanupScope;
  accountId?: string | null;
  categoryId?: string | null;
  messageIds?: string[] | null;
  olderThanDays?: number | null;
  senderEmail?: string | null;
  unreadOnly?: boolean | null;
  readOnly?: boolean | null;
  action: CleanupAction;
  scopeLabel?: string;
}

export interface CleanupReviewDialogProps {
  open: boolean;
  sessionKey: number;
  request: CleanupPlanRequest | null;
  onOpenChange: (open: boolean) => void;
  onOpenReviewCenter: () => void;
  onCleanupApplied?: (
    result: CleanupExecutionResult,
    appliedMessageIds: string[],
  ) => void;
}

const ACTION_OPTIONS: CleanupAction[] = ["archive", "trash", "expunge"];

interface CleanupReviewDialogBodyProps {
  sessionKey: number;
  request: CleanupPlanRequest;
  onOpenChange: (open: boolean) => void;
  onOpenReviewCenter: () => void;
  onCleanupApplied?: (
    result: CleanupExecutionResult,
    appliedMessageIds: string[],
  ) => void;
}

function CleanupReviewDialogBody({
  sessionKey,
  request,
  onOpenChange,
  onOpenReviewCenter,
  onCleanupApplied,
}: CleanupReviewDialogBodyProps) {
  const { t } = useTranslation("dialogs");
  const baseId = useId();
  const transport = useTuulikTransport();
  const executeMutation = useExecuteCleanup();
  const inFlightRef = useRef(false);

  const getLocalizedCleanupAction = (action: CleanupAction) => {
    switch (action) {
      case "archive":
        return {
          label: t("cleanupReview.actions.archive.label"),
          shortLabel: t("cleanupReview.actions.archive.shortLabel"),
          description: t("cleanupReview.actions.archive.description"),
        };
      case "trash":
        return {
          label: t("cleanupReview.actions.trash.label"),
          shortLabel: t("cleanupReview.actions.trash.shortLabel"),
          description: t("cleanupReview.actions.trash.description"),
        };
      case "expunge":
        return {
          label: t("cleanupReview.actions.expunge.label"),
          shortLabel: t("cleanupReview.actions.expunge.shortLabel"),
          description: t("cleanupReview.actions.expunge.description"),
        };
    }
  };

  const [activeAction, setActiveAction] = useState<CleanupAction>(request.action);
  const [refreshNonce, setRefreshNonce] = useState(0);
  const [expungeConfirmedPlanId, setExpungeConfirmedPlanId] = useState<
    string | null
  >(null);
  const [reason, setReason] = useState("");
  const [executionResult, setExecutionResult] =
    useState<CleanupExecutionResult | null>(null);
  const [executionError, setExecutionError] = useState<string | null>(null);

  const planInput: PlanCleanupInput = useMemo(
    () => ({
      scope: request.scope,
      accountId: request.accountId ?? null,
      categoryId: request.categoryId ?? null,
      messageIds: request.messageIds ?? null,
      olderThanDays: request.olderThanDays ?? null,
      senderEmail: request.senderEmail?.trim() || null,
      unreadOnly: request.unreadOnly ?? null,
      readOnly: request.readOnly ?? null,
      action: activeAction,
    }),
    [activeAction, request],
  );

  const planQuery = useQuery(
    cleanupPlanQueryOptions(
      transport,
      planInput,
      sessionKey * 1000 + refreshNonce,
    ),
  );

  const plan = planQuery.data ?? null;
  const actionMeta = getLocalizedCleanupAction(activeAction);
  const isExpunge = activeAction === "expunge";
  const expungeConfirmed = Boolean(
    plan && expungeConfirmedPlanId === plan.planId,
  );
  const canExecute = Boolean(
    plan &&
      plan.eligibleCount > 0 &&
      plan.eligibleMessageIds.length > 0 &&
      (!isExpunge || expungeConfirmed) &&
      !planQuery.isFetching &&
      !executeMutation.isPending &&
      !executionResult,
  );

  const handleActionChange = (nextAction: CleanupAction) => {
    if (nextAction === activeAction || executeMutation.isPending) {
      return;
    }
    setActiveAction(nextAction);
    setExpungeConfirmedPlanId(null);
    setExecutionResult(null);
    setExecutionError(null);
  };

  const handleConfirmExecute = async () => {
    if (!plan || !canExecute || inFlightRef.current) {
      return;
    }
    inFlightRef.current = true;
    setExecutionError(null);
    try {
      const result = await executeMutation.mutateAsync({
        action: plan.action,
        messageIds: plan.eligibleMessageIds,
        reason: reason.trim() || null,
      });
      setExecutionResult(result);
      const failedIds = new Set(result.errors.map((err) => err.messageId));
      const appliedIds = plan.eligibleMessageIds.filter(
        (id) => !failedIds.has(id),
      );
      if (result.status === "completed") {
        toast.add({
          type: "success",
          title: t("cleanupReview.toastCompletedTitle", {
            action: actionMeta.shortLabel,
          }),
          description: t("cleanupReview.toastCompletedDescription", {
            count: result.affectedCount,
            auditId: result.auditId,
          }),
        });
        onCleanupApplied?.(result, appliedIds);
      } else if (result.status === "partial") {
        toast.add({
          type: "warning",
          title: t("cleanupReview.toastPartialTitle", {
            action: actionMeta.shortLabel,
          }),
          description: t("cleanupReview.toastPartialDescription", {
            succeeded: result.affectedCount,
            failed: result.errors.length,
          }),
        });
        onCleanupApplied?.(result, appliedIds);
      } else {
        onCleanupApplied?.(result, []);
      }
    } catch (error) {
      setExecutionError(
        formatCleanupError(error, t("cleanupReview.executionErrorFallback")),
      );
    } finally {
      inFlightRef.current = false;
    }
  };

  const handleDialogOpenChange = (nextOpen: boolean) => {
    if (!nextOpen && executeMutation.isPending) {
      return;
    }
    onOpenChange(nextOpen);
  };

  const closeDialog = () => {
    handleDialogOpenChange(false);
  };

  const maxSenderCount = plan?.topSenders[0]?.count ?? 1;
  const expungeCheckboxId = `${baseId}-expunge-confirm`;
  const reasonInputId = `${baseId}-cleanup-reason`;

  const scopeBadgeText =
    request.scopeLabel ??
    (request.scope === "trash"
      ? t("cleanupReview.scopeTrash")
      : request.scope === "selectedMessages"
        ? t("cleanupReview.scopeSelected", {
            count: request.messageIds?.length ?? 0,
          })
        : t("cleanupReview.scopeCategory"));

  const activeActionIndex = ACTION_OPTIONS.indexOf(activeAction);
  const submitLabel = plan?.requiresApprovalQueue
    ? isExpunge
      ? t("cleanupReview.submitQueueExpunge", { count: plan.eligibleCount })
      : t("cleanupReview.submitQueue", { count: plan.eligibleCount })
    : isExpunge
      ? t("cleanupReview.submitDirectExpunge", { count: plan?.eligibleCount ?? 0 })
      : t("cleanupReview.submitDirect", {
          action: actionMeta.shortLabel,
          count: plan?.eligibleCount ?? 0,
        });

  return (
    <Dialog open onOpenChange={handleDialogOpenChange}>
      <DialogContent
        showCloseButton={!executeMutation.isPending}
        className="max-h-[90svh] overflow-y-auto sm:max-w-xl"
      >
      <DialogHeader>
        <div className="flex flex-wrap items-center justify-between gap-2 pr-6">
          <div className="flex flex-wrap items-center gap-2">
            <DialogTitle className="flex items-center gap-2">
              {isExpunge ? (
                <ShieldAlertIcon
                  className="size-4.5 text-destructive"
                  aria-hidden="true"
                />
              ) : (
                <ShieldCheckIcon
                  className="size-4.5 text-foreground"
                  aria-hidden="true"
                />
              )}
              <span>{t("cleanupReview.title")}</span>
            </DialogTitle>
            <Badge variant="secondary" className="h-5 rounded-sm px-1.5 text-[11px]">
              {scopeBadgeText}
            </Badge>
          </div>

          <Button
            type="button"
            variant="ghost"
            size="xs"
            aria-label={t("cleanupReview.refreshLabel")}
            disabled={
              planQuery.isFetching ||
              executeMutation.isPending ||
              Boolean(executionResult)
            }
            onClick={() => setRefreshNonce((prev) => prev + 1)}
            className="h-7 gap-1 px-2 text-[11px]"
          >
            <RefreshCwIcon
              className={cn("size-3", planQuery.isFetching && "animate-spin")}
              aria-hidden="true"
            />
            <span>{t("cleanupReview.refreshLabel")}</span>
          </Button>
        </div>
        <DialogDescription>{t("cleanupReview.description")}</DialogDescription>
      </DialogHeader>

      {/* Action switcher */}
      <fieldset className="space-y-1.5">
        <legend className="text-xs font-medium text-foreground">
          {t("cleanupReview.actionLegend")}
        </legend>
        <div
          role="radiogroup"
          aria-label={t("cleanupReview.actionRadioGroupLabel")}
          onKeyDown={(event) => {
            if (executeMutation.isPending || executionResult) {
              return;
            }
            handleRadioGroupKeyDown(
              event,
              ACTION_OPTIONS,
              activeActionIndex,
              handleActionChange,
            );
          }}
          className="grid grid-cols-1 gap-1.5 sm:grid-cols-3"
        >
          {ACTION_OPTIONS.map((opt, index) => {
            const meta = getLocalizedCleanupAction(opt);
            const isSelected = activeAction === opt;
            const Icon =
              opt === "archive"
                ? ArchiveIcon
                : opt === "trash"
                  ? Trash2Icon
                  : ShieldAlertIcon;
            return (
              <button
                key={opt}
                type="button"
                role="radio"
                aria-checked={isSelected}
                aria-label={meta.shortLabel}
                tabIndex={index === (activeActionIndex >= 0 ? activeActionIndex : 0) ? 0 : -1}
                disabled={executeMutation.isPending || Boolean(executionResult)}
                onClick={() => handleActionChange(opt)}
                className={cn(
                  "flex items-center gap-2 rounded-lg border px-2.5 py-2 text-left text-xs transition-colors focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:outline-none disabled:opacity-60",
                  isSelected
                    ? opt === "expunge"
                      ? "border-destructive bg-destructive/8 font-medium text-destructive"
                      : "border-foreground bg-muted/70 font-medium text-foreground"
                    : "border-border bg-background text-muted-foreground hover:bg-muted/40 hover:text-foreground",
                )}
              >
                <Icon className="size-3.5 shrink-0" aria-hidden="true" />
                <span className="truncate">{meta.label}</span>
              </button>
            );
          })}
        </div>
        <p className="text-[11px] text-muted-foreground">{actionMeta.description}</p>
      </fieldset>

      {/* Plan Loading / Error / Content */}
      {planQuery.isLoading ? (
        <div
          className="space-y-3 py-2"
          role="status"
          aria-label={t("cleanupReview.loadingLabel")}
        >
          <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
            <Skeleton className="h-16 rounded-lg" />
            <Skeleton className="h-16 rounded-lg" />
            <Skeleton className="h-16 rounded-lg" />
            <Skeleton className="h-16 rounded-lg" />
          </div>
          <Skeleton className="h-24 w-full rounded-lg" />
        </div>
      ) : planQuery.error || !plan ? (
        <Alert variant="destructive">
          <AlertTitle>{t("cleanupReview.planErrorTitle")}</AlertTitle>
          <AlertDescription className="mt-1 space-y-2 text-xs">
            <p>
              {formatCleanupError(
                planQuery.error,
                t("cleanupReview.planErrorFallback"),
              )}
            </p>
            <Button
              type="button"
              variant="outline"
              size="xs"
              disabled={planQuery.isFetching}
              onClick={() => setRefreshNonce((prev) => prev + 1)}
            >
              <RefreshCwIcon className="size-3" aria-hidden="true" />
              {t("cleanupReview.repreview")}
            </Button>
          </AlertDescription>
        </Alert>
      ) : (
        <div className="space-y-3.5">
          {/* Summary KPI Grid */}
          <div
            aria-label={t("cleanupReview.statsAriaLabel")}
            className="grid grid-cols-2 gap-2 sm:grid-cols-4"
          >
            <div className="rounded-lg border border-border bg-muted/25 p-2.5">
              <p className="text-[11px] text-muted-foreground">
                {t("cleanupReview.candidateCount")}
              </p>
              <p className="mt-0.5 text-lg font-semibold tabular-nums text-foreground">
                {plan.candidateCount}
              </p>
            </div>
            <div className="rounded-lg border border-border bg-muted/25 p-2.5">
              <p className="text-[11px] text-muted-foreground">
                {t("cleanupReview.eligibleCount")}
              </p>
              <p className="mt-0.5 text-lg font-semibold tabular-nums text-foreground">
                {plan.eligibleCount}
              </p>
            </div>
            <div className="rounded-lg border border-amber-500/30 bg-amber-500/8 p-2.5">
              <p className="flex items-center gap-1 text-[11px] text-amber-800 dark:text-amber-300">
                <StarIcon className="size-3 shrink-0" aria-hidden="true" />
                {t("cleanupReview.starredExcluded")}
              </p>
              <p className="mt-0.5 text-lg font-semibold tabular-nums text-amber-950 dark:text-amber-100">
                {plan.excludedStarredCount}
              </p>
            </div>
            <div className="rounded-lg border border-emerald-500/30 bg-emerald-500/8 p-2.5">
              <p className="flex items-center gap-1 text-[11px] text-emerald-800 dark:text-emerald-300">
                <ShieldCheckIcon className="size-3 shrink-0" aria-hidden="true" />
                {t("cleanupReview.whitelistExcluded")}
              </p>
              <p className="mt-0.5 text-lg font-semibold tabular-nums text-emerald-950 dark:text-emerald-100">
                {plan.excludedWhitelistCount}
              </p>
            </div>
          </div>

          {/* CleanupGuard Automatic Protection Highlight */}
          {(plan.excludedStarredCount > 0 || plan.excludedWhitelistCount > 0) && (
            <div
              role="status"
              className="flex items-start gap-2 rounded-lg border border-emerald-500/30 bg-emerald-500/8 px-3 py-2 text-xs text-emerald-950 dark:border-emerald-400/25 dark:bg-emerald-400/10 dark:text-emerald-100"
            >
              <ShieldCheckIcon
                className="mt-0.5 size-4 shrink-0 text-emerald-600 dark:text-emerald-400"
                aria-hidden="true"
              />
              <p>
                {t("cleanupReview.guardNotice", {
                  starred: plan.excludedStarredCount,
                  whitelist: plan.excludedWhitelistCount,
                })}
              </p>
            </div>
          )}

          {/* Approval Queue / Risk Warning */}
          {plan.requiresApprovalQueue && (
            <Alert className="border-amber-500/35 bg-amber-500/8 py-2.5 text-amber-950 dark:border-amber-400/30 dark:bg-amber-400/10 dark:text-amber-100">
              <ClockIcon
                className="size-4 text-amber-600 dark:text-amber-300"
                aria-hidden="true"
              />
              <AlertTitle className="text-xs font-semibold">
                {t("cleanupReview.approvalTitle")}
              </AlertTitle>
              <AlertDescription className="text-xs text-amber-900/90 dark:text-amber-100/90">
                {t("cleanupReview.approvalDescription")}
              </AlertDescription>
            </Alert>
          )}

          {(isExpunge || plan.requiresApprovalQueue || plan.warning) && (
            <Alert
              variant={isExpunge ? "destructive" : "default"}
              className="py-2.5"
            >
              <AlertTriangleIcon className="size-4" aria-hidden="true" />
              <AlertTitle className="text-xs font-semibold">
                {t("cleanupReview.warningTitle")}
              </AlertTitle>
              <AlertDescription className="text-xs">
                {isExpunge || plan.requiresApprovalQueue
                  ? t("cleanupReview.permanentWarning")
                  : plan.excludedStarredCount > 0 ||
                      plan.excludedWhitelistCount > 0
                    ? t("cleanupReview.guardProtectionWarning")
                    : t("cleanupReview.emptyScopeWarning")}
              </AlertDescription>
            </Alert>
          )}

          {/* Top Senders Distribution */}
          {plan.topSenders.length > 0 && (
            <section aria-label={t("cleanupReview.topSendersLabel")} className="space-y-2">
              <h3 className="text-xs font-semibold text-foreground">
                {t("cleanupReview.topSendersLabel")}
              </h3>
              <ul className="space-y-1.5 rounded-lg border border-border bg-card p-3">
                {plan.topSenders.map((bucket) => {
                  const widthPct = Math.max(
                    8,
                    Math.min(100, Math.round((bucket.count / maxSenderCount) * 100)),
                  );
                  return (
                    <li key={bucket.senderEmail} className="space-y-1 text-xs">
                      <div className="flex items-center justify-between gap-2">
                        <span className="min-w-0 truncate font-mono text-[11px] text-foreground">
                          {bucket.senderEmail}
                        </span>
                        <Badge
                          variant="secondary"
                          className="h-4.5 shrink-0 rounded-sm px-1.5 text-[10px] tabular-nums"
                        >
                          {t("cleanupReview.senderCount", { count: bucket.count })}
                        </Badge>
                      </div>
                      <div
                        aria-hidden="true"
                        className="h-1.5 w-full overflow-hidden rounded-full bg-muted"
                      >
                        <div
                          className={cn(
                            "h-full rounded-full transition-all",
                            isExpunge ? "bg-destructive/75" : "bg-foreground/70",
                          )}
                          style={{ width: `${widthPct}%` }}
                        />
                      </div>
                    </li>
                  );
                })}
              </ul>
            </section>
          )}

          {/* Empty eligible state */}
          {plan.eligibleCount === 0 ? (
            <Empty className="rounded-lg border border-dashed border-border py-6">
              <EmptyHeader>
                <EmptyMedia variant="icon">
                  <InboxIcon className="size-4" aria-hidden="true" />
                </EmptyMedia>
                <EmptyTitle className="text-xs">
                  {t("cleanupReview.emptyTitle")}
                </EmptyTitle>
                <EmptyDescription className="text-xs">
                  {t("cleanupReview.emptyDescription")}
                </EmptyDescription>
              </EmptyHeader>
            </Empty>
          ) : (
            !executionResult && (
              <div className="space-y-3">
                <div className="space-y-1.5">
                  <label
                    htmlFor={reasonInputId}
                    className="block text-xs font-medium text-foreground"
                  >
                    {t("cleanupReview.reasonLabel")}
                  </label>
                  <Input
                    id={reasonInputId}
                    value={reason}
                    onChange={(event) => setReason(event.currentTarget.value)}
                    disabled={executeMutation.isPending}
                    placeholder={t("cleanupReview.reasonPlaceholder")}
                    className="h-8 text-xs"
                  />
                </div>

                {isExpunge && (
                  <div className="rounded-lg border border-destructive/40 bg-destructive/8 p-3">
                    <label
                      htmlFor={expungeCheckboxId}
                      className="flex cursor-pointer items-start gap-2.5 text-xs text-destructive"
                    >
                      <Checkbox
                        id={expungeCheckboxId}
                        checked={expungeConfirmed}
                        onCheckedChange={(checked) =>
                          setExpungeConfirmedPlanId(
                            checked && plan ? plan.planId : null,
                          )
                        }
                        disabled={planQuery.isFetching || executeMutation.isPending}
                        className="mt-0.5"
                      />
                      <span className="font-medium leading-relaxed">
                        {t("cleanupReview.expungeConfirm", {
                          count: plan.eligibleCount,
                        })}
                      </span>
                    </label>
                  </div>
                )}
              </div>
            )
          )}

          {/* Execution Error */}
          {executionError && (
            <Alert variant="destructive" className="py-2.5">
              <AlertTriangleIcon className="size-4" aria-hidden="true" />
              <AlertTitle className="text-xs font-semibold">
                {t("cleanupReview.executionErrorTitle")}
              </AlertTitle>
              <AlertDescription className="text-xs">{executionError}</AlertDescription>
            </Alert>
          )}

          {/* Execution Result */}
          {executionResult && (
            <div
              role="region"
              aria-label={t("cleanupReview.resultAriaLabel")}
              className="space-y-2.5 rounded-xl border border-border bg-card p-3.5"
            >
              {executionResult.status === "queuedForReview" ? (
                <div className="space-y-2">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="flex items-center gap-1.5 text-xs font-semibold text-amber-800 dark:text-amber-300">
                      <ClockIcon className="size-4" aria-hidden="true" />
                      {t("cleanupReview.queuedTitle")}
                    </span>
                    <Badge variant="outline" className="text-[10px] tabular-nums">
                      {t("cleanupReview.queuedBadge", {
                        count: executionResult.affectedCount,
                      })}
                    </Badge>
                  </div>
                  <div className="space-y-1 text-xs text-muted-foreground">
                    <p>
                      {t("cleanupReview.scheduledWindow")}
                      <span className="font-medium text-foreground">
                        {executionResult.scheduledWindow ??
                          formatScheduleLabel(null)}
                      </span>
                    </p>
                    <p>
                      {t("cleanupReview.proposalId")}
                      <code className="rounded bg-muted px-1 py-0.5 font-mono text-[11px] text-foreground">
                        {executionResult.queuedProposalId ?? "-"}
                      </code>
                      {" · "}
                      {t("cleanupReview.auditId")}
                      <code className="rounded bg-muted px-1 py-0.5 font-mono text-[11px] text-foreground">
                        {executionResult.auditId}
                      </code>
                    </p>
                  </div>
                  <Button
                    type="button"
                    size="sm"
                    onClick={() => {
                      closeDialog();
                      onOpenReviewCenter();
                    }}
                    className="h-8 gap-1.5 text-xs"
                  >
                    <ShieldAlertIcon className="size-3.5" aria-hidden="true" />
                    {t("cleanupReview.goToReviewCenter")}
                  </Button>
                </div>
              ) : executionResult.status === "completed" ? (
                <div className="space-y-1.5 text-xs">
                  <div className="flex items-center gap-1.5 font-semibold text-emerald-700 dark:text-emerald-300">
                    <CheckCircle2Icon className="size-4" aria-hidden="true" />
                    {t("cleanupReview.completedTitle", {
                      count: executionResult.affectedCount,
                    })}
                  </div>
                  <p className="text-muted-foreground">
                    {t("cleanupReview.auditId")}
                    <code className="rounded bg-muted px-1 py-0.5 font-mono text-[11px] text-foreground">
                      {executionResult.auditId}
                    </code>
                  </p>
                </div>
              ) : (
                <div className="space-y-2 text-xs">
                  <div className="flex items-center gap-1.5 font-semibold text-amber-800 dark:text-amber-300">
                    <AlertTriangleIcon className="size-4" aria-hidden="true" />
                    {t("cleanupReview.partialTitle", {
                      succeeded: executionResult.affectedCount,
                      failed: executionResult.errors.length,
                    })}
                  </div>
                  <p className="text-muted-foreground">
                    {t("cleanupReview.auditId")}
                    <code className="rounded bg-muted px-1 py-0.5 font-mono text-[11px] text-foreground">
                      {executionResult.auditId}
                    </code>
                  </p>
                  <ul className="space-y-1 rounded-md border border-destructive/30 bg-destructive/8 p-2">
                    {executionResult.errors.map((errItem) => (
                      <li
                        key={errItem.messageId}
                        className="flex flex-wrap items-baseline gap-1.5 text-[11px] text-destructive"
                      >
                        <code className="font-mono font-semibold">
                          {errItem.messageId}
                        </code>
                        <span>
                          ：{formatCleanupError(errItem.message, t("cleanupReview.itemErrorFallback"))}
                        </span>
                      </li>
                    ))}
                  </ul>
                </div>
              )}
            </div>
          )}
        </div>
      )}

      <DialogFooter>
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={executeMutation.isPending}
          onClick={closeDialog}
        >
          {executionResult ? t("common.close") : t("common.cancel")}
        </Button>

        {!executionResult && (
          <Button
            type="button"
            variant={isExpunge ? "destructive" : "default"}
            size="sm"
            disabled={!canExecute}
            onClick={() => void handleConfirmExecute()}
          >
            {executeMutation.isPending ? (
              <>
                <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
                {t("cleanupReview.submitting")}
              </>
            ) : (
              submitLabel
            )}
          </Button>
        )}
      </DialogFooter>
    </DialogContent>
    </Dialog>
  );
}

export function CleanupReviewDialog({
  open,
  sessionKey,
  request,
  onOpenChange,
  onOpenReviewCenter,
  onCleanupApplied,
}: CleanupReviewDialogProps) {
  if (!open || !request) {
    return null;
  }

  return (
    <CleanupReviewDialogBody
      key={sessionKey}
      sessionKey={sessionKey}
      request={request}
      onOpenChange={onOpenChange}
      onOpenReviewCenter={onOpenReviewCenter}
      onCleanupApplied={onCleanupApplied}
    />
  );
}
