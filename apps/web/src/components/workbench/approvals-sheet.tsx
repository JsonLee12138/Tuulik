import { useMemo, useRef, useState } from "react";
import {
  AlertTriangleIcon,
  CheckCircle2Icon,
  ClockIcon,
  FingerprintIcon,
  Loader2Icon,
  RefreshCwIcon,
  ShieldAlertIcon,
  ShieldCheckIcon,
  ShieldOffIcon,
  XCircleIcon,
} from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Checkbox } from "@/components/ui/checkbox";
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import { Input } from "@/components/ui/input";
import { ScrollArea } from "@/components/ui/scroll-area";
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from "@/components/ui/sheet";
import { Skeleton } from "@/components/ui/skeleton";
import { toast } from "@/components/ui/toast";
import {
  formatApprovalWindow,
  formatScheduleLabel,
  getApprovalKindLabel,
  getApprovalResolutionMeta,
  getApprovalSourceLabel,
  isDestructiveApprovalKind,
} from "@/lib/format";
import { handleRadioGroupKeyDown } from "@/lib/radiogroup-key";
import { cn } from "@/lib/utils";
import { useResolveApprovalBatch } from "@/services/queries/cleanup";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import type {
  ApprovalBatchDecision,
  ApprovalProposalSummary,
  ApprovalResolutionItem,
} from "@/services/transport";

export interface ApprovalsSheetProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  proposals: ApprovalProposalSummary[] | undefined;
  isLoading: boolean;
  error: unknown;
  onRetry: () => void;
}

interface DisplayedResolutionItem extends ApprovalResolutionItem {
  title: string;
}

export function ApprovalsSheet({
  open,
  onOpenChange,
  proposals,
  isLoading,
  error,
  onRetry,
}: ApprovalsSheetProps) {
  const resolveBatchMutation = useResolveApprovalBatch();
  const inFlightRef = useRef(false);

  const [prevOpen, setPrevOpen] = useState(open);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [decisionsById, setDecisionsById] = useState<Record<string, boolean>>({});
  const [notesById, setNotesById] = useState<Record<string, string>>({});
  const [batchResults, setBatchResults] = useState<
    DisplayedResolutionItem[] | null
  >(null);
  const [submitError, setSubmitError] = useState<string | null>(null);

  if (open !== prevOpen) {
    setPrevOpen(open);
    if (!open) {
      setSelectedIds(new Set());
      setDecisionsById({});
      setNotesById({});
      setBatchResults(null);
      setSubmitError(null);
    }
  }

  const proposalList = useMemo(() => proposals ?? [], [proposals]);

  const visibleSelectedIds = useMemo(() => {
    if (selectedIds.size === 0 || proposalList.length === 0) {
      return new Set<string>();
    }
    const validIds = new Set(proposalList.map((item) => item.id));
    const pruned = new Set<string>();
    for (const id of selectedIds) {
      if (validIds.has(id)) {
        pruned.add(id);
      }
    }
    return pruned;
  }, [proposalList, selectedIds]);

  const selectedSummary = useMemo(() => {
    let approveCount = 0;
    let rejectCount = 0;
    for (const proposal of proposalList) {
      if (!visibleSelectedIds.has(proposal.id)) {
        continue;
      }
      const approved = decisionsById[proposal.id] ?? true;
      if (approved) {
        approveCount += 1;
      } else {
        rejectCount += 1;
      }
    }
    return {
      total: visibleSelectedIds.size,
      approveCount,
      rejectCount,
    };
  }, [decisionsById, proposalList, visibleSelectedIds]);

  const toggleProposalSelection = (proposalId: string, checked: boolean) => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (checked) {
        next.add(proposalId);
      } else {
        next.delete(proposalId);
      }
      return next;
    });
  };

  const handleSelectAll = () => {
    setSelectedIds(new Set(proposalList.map((item) => item.id)));
  };

  const handleInvertSelection = () => {
    setSelectedIds((prev) => {
      const next = new Set<string>();
      for (const item of proposalList) {
        if (!prev.has(item.id)) {
          next.add(item.id);
        }
      }
      return next;
    });
  };

  const handleClearSelection = () => {
    setSelectedIds(new Set());
  };

  const handleSetAllDecisions = (approved: boolean) => {
    const next: Record<string, boolean> = {};
    for (const item of proposalList) {
      next[item.id] = approved;
    }
    setDecisionsById(next);
  };

  const handleSetProposalDecision = (proposalId: string, approved: boolean) => {
    setDecisionsById((prev) => ({
      ...prev,
      [proposalId]: approved,
    }));
  };

  const handleSetProposalNote = (proposalId: string, note: string) => {
    setNotesById((prev) => ({
      ...prev,
      [proposalId]: note,
    }));
  };

  const handleSubmitBatch = async () => {
    if (
      visibleSelectedIds.size === 0 ||
      resolveBatchMutation.isPending ||
      inFlightRef.current
    ) {
      return;
    }

    const selectedProposals = proposalList.filter((item) =>
      visibleSelectedIds.has(item.id),
    );
    if (selectedProposals.length === 0) {
      return;
    }

    const titleById = new Map(
      selectedProposals.map((item) => [item.id, item.title]),
    );
    const decisions: ApprovalBatchDecision[] = selectedProposals.map((item) => ({
      proposalId: item.id,
      approved: decisionsById[item.id] ?? true,
      reviewerNote: notesById[item.id]?.trim() || null,
    }));

    inFlightRef.current = true;
    setSubmitError(null);

    try {
      const response = await resolveBatchMutation.mutateAsync({ decisions });
      const enriched: DisplayedResolutionItem[] = response.results.map(
        (resItem) => ({
          ...resItem,
          title: titleById.get(resItem.proposalId) ?? resItem.proposalId,
        }),
      );
      setBatchResults(enriched);

      const resolvedIds = new Set(
        response.results
          .filter((item) => item.status !== "failed")
          .map((item) => item.proposalId),
      );
      if (resolvedIds.size > 0) {
        setSelectedIds((prev) => {
          const next = new Set(prev);
          for (const id of resolvedIds) {
            next.delete(id);
          }
          return next;
        });
      }

      const failedCount = response.results.filter(
        (item) => item.status === "failed",
      ).length;
      const succeededCount = response.results.length - failedCount;
      if (failedCount === 0) {
        toast.add({
          type: "success",
          title: "合并审批决定已提交",
          description: `已处理 ${succeededCount} 条提案并同步更新邮箱与规则状态。`,
        });
      } else {
        toast.add({
          type: "warning",
          title: "合并审批部分完成",
          description: `成功 ${succeededCount} 条，失败 ${failedCount} 条，请查看审阅结果详情。`,
        });
      }
    } catch (err) {
      setSubmitError(
        sanitizeCredentialError(
          err,
          undefined,
          "提交合并审批决定失败，请检查守护进程连接后重试。",
        ),
      );
    } finally {
      inFlightRef.current = false;
    }
  };

  const handleSheetOpenChange = (nextOpen: boolean) => {
    if (!nextOpen && resolveBatchMutation.isPending) {
      return;
    }
    onOpenChange(nextOpen);
  };

  return (
    <Sheet open={open} onOpenChange={handleSheetOpenChange}>
      <SheetContent
        side="right"
        showCloseButton={!resolveBatchMutation.isPending}
        className="flex w-full flex-col gap-0 p-0 data-[side=right]:w-full data-[side=right]:sm:max-w-2xl"
      >
        <SheetHeader className="border-b border-border px-5 py-4">
          <div className="flex flex-wrap items-center gap-2 pr-8">
            <ShieldAlertIcon
              className="size-4.5 text-amber-600 dark:text-amber-400"
              aria-hidden="true"
            />
            <SheetTitle>待审批提案队列</SheetTitle>
            <Badge variant="secondary" className="h-5 rounded-full px-2 text-[11px] tabular-nums">
              {proposalList.length} 条待审
            </Badge>
          </div>
          <SheetDescription>
            高危不可逆操作与高影响规则提案按 ADR-002 落入合并审阅中心（Review Center），支持批量勾选批准或驳回。
          </SheetDescription>
        </SheetHeader>

        <div className="border-b border-border bg-muted/35 px-5 py-2.5 text-xs text-muted-foreground">
          永久删除（Expunge）等 L3 操作放行时须叠加逐条勾选确认与 OS 原生生物/密码验证；无桌面会话一律 Fail-Closed。
        </div>

        {/* Batch selection & preset decision toolbar */}
        {!isLoading && !error && proposalList.length > 0 && (
          <div
            role="region"
            aria-label="合并审批批量操作栏"
            className="flex flex-wrap items-center justify-between gap-2 border-b border-border bg-background px-5 py-2.5 text-xs"
          >
            <div className="flex flex-wrap items-center gap-1.5">
              <Button
                type="button"
                variant="outline"
                size="xs"
                disabled={resolveBatchMutation.isPending}
                onClick={handleSelectAll}
                className="h-7 px-2 text-[11px]"
              >
                全选
              </Button>
              <Button
                type="button"
                variant="outline"
                size="xs"
                disabled={resolveBatchMutation.isPending}
                onClick={handleInvertSelection}
                className="h-7 px-2 text-[11px]"
              >
                反选
              </Button>
              <Button
                type="button"
                variant="ghost"
                size="xs"
                disabled={
                  resolveBatchMutation.isPending || visibleSelectedIds.size === 0
                }
                onClick={handleClearSelection}
                className="h-7 px-2 text-[11px] text-muted-foreground hover:text-foreground"
              >
                清空选择
              </Button>
              <span className="ml-1 text-[11px] tabular-nums text-muted-foreground">
                已选 {visibleSelectedIds.size} / {proposalList.length}
              </span>
            </div>

            <div className="flex flex-wrap items-center gap-1.5">
              <Button
                type="button"
                variant="outline"
                size="xs"
                disabled={resolveBatchMutation.isPending}
                onClick={() => handleSetAllDecisions(true)}
                className="h-7 px-2 text-[11px]"
              >
                全部设为批准
              </Button>
              <Button
                type="button"
                variant="outline"
                size="xs"
                disabled={resolveBatchMutation.isPending}
                onClick={() => handleSetAllDecisions(false)}
                className="h-7 px-2 text-[11px]"
              >
                全部设为驳回
              </Button>
            </div>
          </div>
        )}

        <ScrollArea className="min-h-0 flex-1">
          <div className="space-y-3 p-5">
            {submitError && (
              <Alert variant="destructive">
                <AlertTriangleIcon className="size-4" aria-hidden="true" />
                <AlertTitle className="text-xs font-semibold">
                  批量提交失败
                </AlertTitle>
                <AlertDescription className="text-xs">{submitError}</AlertDescription>
              </Alert>
            )}

            {batchResults && batchResults.length > 0 && (
              <section
                aria-label="批量审阅结果"
                className="space-y-2 rounded-xl border border-border bg-muted/25 p-3.5"
              >
                <div className="flex items-center justify-between gap-2">
                  <h3 className="text-xs font-semibold text-foreground">
                    最近一次批量审阅执行结果
                  </h3>
                  <Button
                    type="button"
                    variant="ghost"
                    size="xs"
                    onClick={() => setBatchResults(null)}
                    className="h-6 px-2 text-[11px] text-muted-foreground hover:text-foreground"
                  >
                    收起结果
                  </Button>
                </div>
                <ul className="space-y-2">
                  {batchResults.map((item) => {
                    const statusMeta = getApprovalResolutionMeta(item.status);
                    return (
                      <li
                        key={item.proposalId}
                        className="space-y-1.5 rounded-lg border border-border bg-card p-2.5 text-xs"
                      >
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <span className="min-w-0 flex-1 truncate font-medium text-foreground">
                            {item.title}
                          </span>
                          <div className="flex flex-wrap items-center gap-1.5">
                            <Badge
                              variant="outline"
                              className={cn(
                                "h-5 rounded-sm px-1.5 text-[10px]",
                                statusMeta.badgeClass,
                              )}
                            >
                              {statusMeta.label}
                            </Badge>
                            {item.osAuthVerified ? (
                              <Badge
                                variant="outline"
                                className="h-5 gap-1 rounded-sm border-emerald-500/30 bg-emerald-500/10 px-1.5 text-[10px] text-emerald-800 dark:text-emerald-200"
                              >
                                <FingerprintIcon
                                  className="size-3"
                                  aria-hidden="true"
                                />
                                系统生物/密码鉴权已验证
                              </Badge>
                            ) : (
                              <Badge
                                variant="outline"
                                className="h-5 gap-1 rounded-sm border-border bg-muted/60 px-1.5 text-[10px] text-muted-foreground"
                              >
                                <ShieldOffIcon
                                  className="size-3"
                                  aria-hidden="true"
                                />
                                未经过 OS 鉴权
                              </Badge>
                            )}
                          </div>
                        </div>
                        {item.message && (
                          <p className="text-[11px] text-muted-foreground">
                            {item.message}
                          </p>
                        )}
                      </li>
                    );
                  })}
                </ul>
              </section>
            )}

            {isLoading ? (
              <div className="space-y-3" role="status" aria-label="提案队列加载中">
                <Skeleton className="h-32 w-full rounded-xl" />
                <Skeleton className="h-32 w-full rounded-xl" />
              </div>
            ) : error ? (
              <Alert variant="destructive">
                <AlertTitle>待审批队列加载失败</AlertTitle>
                <AlertDescription className="mt-1 space-y-2">
                  <p>
                    {sanitizeCredentialError(
                      error,
                      undefined,
                      "无法读取待审批提案队列，请检查守护进程连接。",
                    )}
                  </p>
                  <Button type="button" variant="outline" size="sm" onClick={onRetry}>
                    <RefreshCwIcon className="size-3.5" aria-hidden="true" />
                    重新获取
                  </Button>
                </AlertDescription>
              </Alert>
            ) : proposalList.length === 0 ? (
              <Empty className="border border-dashed border-border py-12">
                <EmptyHeader>
                  <EmptyMedia variant="icon">
                    <ShieldCheckIcon className="size-5" aria-hidden="true" />
                  </EmptyMedia>
                  <EmptyTitle className="text-sm">当前没有待审阅提案</EmptyTitle>
                  <EmptyDescription className="text-xs">
                    当 MCP Agent 发起清理请求、用户提交永久删除或周期规则蒸馏产生高影响建议时，会汇总在此处等待你统一放行。
                  </EmptyDescription>
                </EmptyHeader>
              </Empty>
            ) : (
              proposalList.map((proposal) => {
                const isSelected = visibleSelectedIds.has(proposal.id);
                const approved = decisionsById[proposal.id] ?? true;
                const noteValue = notesById[proposal.id] ?? "";
                const isDestructive = isDestructiveApprovalKind(proposal.kind);

                return (
                  <Card
                    key={proposal.id}
                    className={cn(
                      "gap-3 py-4 shadow-none transition-colors",
                      isSelected && "border-foreground/50 bg-muted/20",
                    )}
                  >
                    <CardHeader className="gap-2 px-4 py-0">
                      <div className="flex items-start gap-3">
                        <div className="pt-0.5">
                          <Checkbox
                            checked={isSelected}
                            disabled={resolveBatchMutation.isPending}
                            onCheckedChange={(checked) =>
                              toggleProposalSelection(
                                proposal.id,
                                Boolean(checked),
                              )
                            }
                            aria-label={`选择提案：${proposal.title}`}
                          />
                        </div>

                        <div className="min-w-0 flex-1 space-y-1.5">
                          <div className="flex flex-wrap items-center justify-between gap-2">
                            <Badge
                              variant={isDestructive ? "destructive" : "secondary"}
                              className="rounded-sm text-[11px]"
                            >
                              {getApprovalKindLabel(proposal.kind)}
                            </Badge>
                            <span className="text-xs font-medium tabular-nums text-foreground">
                              影响 {proposal.affectedCount} 项
                            </span>
                          </div>
                          <CardTitle className="text-sm font-medium leading-snug">
                            {proposal.title}
                          </CardTitle>
                        </div>
                      </div>
                    </CardHeader>

                    <CardContent className="space-y-3 px-4 py-0 text-xs text-muted-foreground">
                      <div className="grid grid-cols-1 gap-1.5 sm:grid-cols-2">
                        <div>
                          <span className="text-foreground/70">提案来源：</span>
                          <code className="rounded bg-muted px-1.5 py-0.5 font-mono text-[11px] text-foreground">
                            {getApprovalSourceLabel(proposal.source)}
                          </code>
                        </div>
                        <div className="flex items-center gap-1">
                          <ClockIcon className="size-3 shrink-0" aria-hidden="true" />
                          <span>
                            计划窗：{formatApprovalWindow(proposal.scheduledWindow)}
                          </span>
                        </div>
                      </div>

                      {/* Per-proposal Approve / Reject decision + optional reviewer note */}
                      <div className="space-y-2 rounded-lg border border-border/80 bg-muted/25 p-2.5">
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <div
                            role="radiogroup"
                            aria-label={`审阅决定：${proposal.title}`}
                            onKeyDown={(event) => {
                              if (resolveBatchMutation.isPending) {
                                return;
                              }
                              handleRadioGroupKeyDown(
                                event,
                                [true, false] as const,
                                approved ? 0 : 1,
                                (nextApproved) =>
                                  handleSetProposalDecision(
                                    proposal.id,
                                    nextApproved,
                                  ),
                              );
                            }}
                            className="inline-flex items-center gap-1.5"
                          >
                            <button
                              type="button"
                              role="radio"
                              aria-checked={approved}
                              tabIndex={approved ? 0 : -1}
                              disabled={resolveBatchMutation.isPending}
                              onClick={() =>
                                handleSetProposalDecision(proposal.id, true)
                              }
                              className={cn(
                                "inline-flex h-7 items-center gap-1 rounded-md border px-2.5 text-[11px] font-medium transition-colors focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:outline-none",
                                approved
                                  ? "border-emerald-600/40 bg-emerald-500/15 text-emerald-900 dark:border-emerald-400/40 dark:text-emerald-200"
                                  : "border-border bg-background text-muted-foreground hover:bg-muted",
                              )}
                            >
                              <CheckCircle2Icon className="size-3" aria-hidden="true" />
                              批准
                            </button>
                            <button
                              type="button"
                              role="radio"
                              aria-checked={!approved}
                              tabIndex={!approved ? 0 : -1}
                              disabled={resolveBatchMutation.isPending}
                              onClick={() =>
                                handleSetProposalDecision(proposal.id, false)
                              }
                              className={cn(
                                "inline-flex h-7 items-center gap-1 rounded-md border px-2.5 text-[11px] font-medium transition-colors focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:outline-none",
                                !approved
                                  ? "border-destructive/40 bg-destructive/12 text-destructive"
                                  : "border-border bg-background text-muted-foreground hover:bg-muted",
                              )}
                            >
                              <XCircleIcon className="size-3" aria-hidden="true" />
                              驳回
                            </button>
                          </div>

                          <span className="tabular-nums text-[11px]">
                            创建于 {formatScheduleLabel(proposal.createdAt)}
                          </span>
                        </div>

                        <Input
                          type="text"
                          value={noteValue}
                          disabled={resolveBatchMutation.isPending}
                          onChange={(event) =>
                            handleSetProposalNote(
                              proposal.id,
                              event.currentTarget.value,
                            )
                          }
                          aria-label={`审核备注：${proposal.title}`}
                          placeholder="审核备注（可选，将写入审计日志）"
                          className="h-7.5 bg-background text-xs"
                        />
                      </div>
                    </CardContent>
                  </Card>
                );
              })
            )}
          </div>
        </ScrollArea>

        {/* Sticky Batch Submit Footer */}
        <footer className="flex shrink-0 flex-wrap items-center justify-between gap-3 border-t border-border bg-muted/30 px-5 py-3">
          <div className="text-xs text-muted-foreground tabular-nums">
            {selectedSummary.total > 0 ? (
              <span>
                已勾选{" "}
                <strong className="font-semibold text-foreground">
                  {selectedSummary.total}
                </strong>{" "}
                项（批准 {selectedSummary.approveCount} · 驳回{" "}
                {selectedSummary.rejectCount}）
              </span>
            ) : (
              <span>请先勾选要审阅的提案再提交决定</span>
            )}
          </div>

          <div className="flex items-center gap-2">
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={resolveBatchMutation.isPending}
              onClick={() => handleSheetOpenChange(false)}
            >
              关闭
            </Button>
            <Button
              type="button"
              size="sm"
              disabled={
                selectedSummary.total === 0 || resolveBatchMutation.isPending
              }
              onClick={() => void handleSubmitBatch()}
              className="gap-1.5"
            >
              {resolveBatchMutation.isPending ? (
                <>
                  <Loader2Icon
                    className="size-3.5 animate-spin"
                    aria-hidden="true"
                  />
                  正在提交审批...
                </>
              ) : (
                "批量提交决定"
              )}
            </Button>
          </div>
        </footer>
      </SheetContent>
    </Sheet>
  );
}
