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
import { CLEANUP_ACTION_META, getCleanupActionMeta } from "@/lib/format";
import { handleRadioGroupKeyDown } from "@/lib/radiogroup-key";
import { cn } from "@/lib/utils";
import {
  cleanupPlanQueryOptions,
  useExecuteCleanup,
} from "@/services/queries/cleanup";
import { sanitizeCredentialError } from "@/services/queries/credentials";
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
  const baseId = useId();
  const transport = useTuulikTransport();
  const executeMutation = useExecuteCleanup();
  const inFlightRef = useRef(false);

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
  const actionMeta = getCleanupActionMeta(activeAction);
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
          title: `已完成${actionMeta.shortLabel}`,
          description: `共处理 ${result.affectedCount} 封邮件（审计单号：${result.auditId}）。`,
        });
        onCleanupApplied?.(result, appliedIds);
      } else if (result.status === "partial") {
        toast.add({
          type: "warning",
          title: `${actionMeta.shortLabel}部分完成`,
          description: `成功 ${result.affectedCount} 封，失败 ${result.errors.length} 封。`,
        });
        onCleanupApplied?.(result, appliedIds);
      } else {
        onCleanupApplied?.(result, []);
      }
    } catch (error) {
      setExecutionError(
        sanitizeCredentialError(error, undefined, "执行批量清理失败，请稍后重试"),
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
      ? "垃圾箱清理"
      : request.scope === "selectedMessages"
        ? `手动勾选 ${request.messageIds?.length ?? 0} 封`
        : "分类批量清理");

  const activeActionIndex = ACTION_OPTIONS.indexOf(activeAction);
  const submitLabel = plan?.requiresApprovalQueue
    ? isExpunge
      ? `提交永久删除至审批队列 (${plan.eligibleCount})`
      : `提交至合并审批队列 (${plan.eligibleCount})`
    : isExpunge
      ? `确认永久删除 (${plan?.eligibleCount ?? 0})`
      : `确认执行${actionMeta.shortLabel} (${plan?.eligibleCount ?? 0})`;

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
              <span>Mark-and-Review 批量清理预览</span>
            </DialogTitle>
            <Badge variant="secondary" className="h-5 rounded-sm px-1.5 text-[11px]">
              {scopeBadgeText}
            </Badge>
          </div>

          <Button
            type="button"
            variant="ghost"
            size="xs"
            aria-label="刷新清理预览"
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
            <span>刷新清理预览</span>
          </Button>
        </div>
        <DialogDescription>
          先预览命中范围、Top 发件人与 CleanupGuard 自动排除项，确认后再提交执行或落入合并审批队列。
        </DialogDescription>
      </DialogHeader>

      {/* Action switcher */}
      <fieldset className="space-y-1.5">
        <legend className="text-xs font-medium text-foreground">清理动作</legend>
        <div
          role="radiogroup"
          aria-label="选择清理动作"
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
            const meta = CLEANUP_ACTION_META[opt];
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
                <span className="truncate">{meta.shortLabel}</span>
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
          aria-label="正在生成清理预览计划"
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
          <AlertTitle>清理预览生成失败</AlertTitle>
          <AlertDescription className="mt-1 space-y-2 text-xs">
            <p>
              {sanitizeCredentialError(
                planQuery.error,
                undefined,
                "无法计算清理范围，请检查守护进程连接后重试。",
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
              重新预览
            </Button>
          </AlertDescription>
        </Alert>
      ) : (
        <div className="space-y-3.5">
          {/* Summary KPI Grid */}
          <div
            aria-label="清理影响统计"
            className="grid grid-cols-2 gap-2 sm:grid-cols-4"
          >
            <div className="rounded-lg border border-border bg-muted/25 p-2.5">
              <p className="text-[11px] text-muted-foreground">候选总数</p>
              <p className="mt-0.5 text-lg font-semibold tabular-nums text-foreground">
                {plan.candidateCount}
              </p>
            </div>
            <div className="rounded-lg border border-border bg-muted/25 p-2.5">
              <p className="text-[11px] text-muted-foreground">实际可执行数</p>
              <p className="mt-0.5 text-lg font-semibold tabular-nums text-foreground">
                {plan.eligibleCount}
              </p>
            </div>
            <div className="rounded-lg border border-amber-500/30 bg-amber-500/8 p-2.5">
              <p className="flex items-center gap-1 text-[11px] text-amber-800 dark:text-amber-300">
                <StarIcon className="size-3 shrink-0" aria-hidden="true" />
                星标排除
              </p>
              <p className="mt-0.5 text-lg font-semibold tabular-nums text-amber-950 dark:text-amber-100">
                {plan.excludedStarredCount}
              </p>
            </div>
            <div className="rounded-lg border border-emerald-500/30 bg-emerald-500/8 p-2.5">
              <p className="flex items-center gap-1 text-[11px] text-emerald-800 dark:text-emerald-300">
                <ShieldCheckIcon className="size-3 shrink-0" aria-hidden="true" />
                白名单排除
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
                CleanupGuard 自动保护已生效：已跳过{" "}
                <strong className="font-semibold tabular-nums">
                  {plan.excludedStarredCount}
                </strong>{" "}
                封星标邮件与{" "}
                <strong className="font-semibold tabular-nums">
                  {plan.excludedWhitelistCount}
                </strong>{" "}
                封白名单保护发件人邮件，不会对其执行任何清理动作。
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
                将进入合并审批队列（ADR-002）
              </AlertTitle>
              <AlertDescription className="text-xs text-amber-900/90 dark:text-amber-100/90">
                提交后不会立刻销毁邮件，而是写入待审批提案队列等待集中审阅窗与 OS 原生生物/密码鉴权放行。
              </AlertDescription>
            </Alert>
          )}

          {plan.warning && (
            <Alert
              variant={isExpunge ? "destructive" : "default"}
              className="py-2.5"
            >
              <AlertTriangleIcon className="size-4" aria-hidden="true" />
              <AlertTitle className="text-xs font-semibold">安全提示</AlertTitle>
              <AlertDescription className="text-xs">{plan.warning}</AlertDescription>
            </Alert>
          )}

          {/* Top Senders Distribution */}
          {plan.topSenders.length > 0 && (
            <section aria-label="Top 发件人分布" className="space-y-2">
              <h3 className="text-xs font-semibold text-foreground">
                Top 发件人分布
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
                          {bucket.count} 封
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
                <EmptyTitle className="text-xs">当前没有可执行清理的邮件</EmptyTitle>
                <EmptyDescription className="text-xs">
                  所有候选邮件已被星标/白名单护栏保护，或筛选条件下暂无匹配邮件。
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
                    清理原因 / 审计备注（可选）
                  </label>
                  <Input
                    id={reasonInputId}
                    value={reason}
                    onChange={(event) => setReason(event.currentTarget.value)}
                    disabled={executeMutation.isPending}
                    placeholder="例如：清理 90 天前过期促销邮件"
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
                        我确认永久删除这 {plan.eligibleCount} 封邮件，此操作不可恢复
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
              <AlertTitle className="text-xs font-semibold">执行清理失败</AlertTitle>
              <AlertDescription className="text-xs">{executionError}</AlertDescription>
            </Alert>
          )}

          {/* Execution Result */}
          {executionResult && (
            <div
              role="region"
              aria-label="清理执行结果"
              className="space-y-2.5 rounded-xl border border-border bg-card p-3.5"
            >
              {executionResult.status === "queuedForReview" ? (
                <div className="space-y-2">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="flex items-center gap-1.5 text-xs font-semibold text-amber-800 dark:text-amber-300">
                      <ClockIcon className="size-4" aria-hidden="true" />
                      已加入合并审批队列（pending_batch_review）
                    </span>
                    <Badge variant="outline" className="text-[10px] tabular-nums">
                      待审 {executionResult.affectedCount} 封
                    </Badge>
                  </div>
                  <div className="space-y-1 text-xs text-muted-foreground">
                    <p>
                      预计审阅窗口：
                      <span className="font-medium text-foreground">
                        {executionResult.scheduledWindow ?? "待分配审阅窗口"}
                      </span>
                    </p>
                    <p>
                      提案 ID：
                      <code className="rounded bg-muted px-1 py-0.5 font-mono text-[11px] text-foreground">
                        {executionResult.queuedProposalId ?? "-"}
                      </code>
                      {" · "}审计单号：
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
                    前往合并审批中心（Review Center）
                  </Button>
                </div>
              ) : executionResult.status === "completed" ? (
                <div className="space-y-1.5 text-xs">
                  <div className="flex items-center gap-1.5 font-semibold text-emerald-700 dark:text-emerald-300">
                    <CheckCircle2Icon className="size-4" aria-hidden="true" />
                    已完成清理（处理 {executionResult.affectedCount} 封邮件）
                  </div>
                  <p className="text-muted-foreground">
                    审计单号：
                    <code className="rounded bg-muted px-1 py-0.5 font-mono text-[11px] text-foreground">
                      {executionResult.auditId}
                    </code>
                  </p>
                </div>
              ) : (
                <div className="space-y-2 text-xs">
                  <div className="flex items-center gap-1.5 font-semibold text-amber-800 dark:text-amber-300">
                    <AlertTriangleIcon className="size-4" aria-hidden="true" />
                    部分邮件处理完成（成功 {executionResult.affectedCount} 封，失败{" "}
                    {executionResult.errors.length} 封）
                  </div>
                  <p className="text-muted-foreground">
                    审计单号：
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
                        <span>：{errItem.message}</span>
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
          {executionResult ? "关闭" : "取消"}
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
                提交中...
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
