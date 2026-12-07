import { useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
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
  getApprovalResolutionMeta,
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
  const { t } = useTranslation("dialogs");
  const resolveBatchMutation = useResolveApprovalBatch();
  const inFlightRef = useRef(false);

  const getKindLabel = (kind: string) => {
    switch (kind) {
      case "expungeMessages":
        return t("approvalsSheet.kinds.expungeMessages");
      case "bulkCrossCategoryDelete":
        return t("approvalsSheet.kinds.bulkCrossCategoryDelete");
      case "highRiskUnsubscribe":
        return t("approvalsSheet.kinds.highRiskUnsubscribe");
      case "highRiskRuleChange":
        return t("approvalsSheet.kinds.highRiskRuleChange");
      case "updateCategory":
        return t("approvalsSheet.kinds.updateCategory");
      case "deleteCategory":
        return t("approvalsSheet.kinds.deleteCategory");
      default:
        return kind;
    }
  };

  const getSourceLabel = (source: string) => {
    switch (source) {
      case "mcpClient":
        return t("approvalsSheet.sources.mcpClient");
      case "daemonDistill":
        return t("approvalsSheet.sources.daemonDistill");
      case "bulkCleanup":
        return t("approvalsSheet.sources.bulkCleanup");
      case "userWorkflow":
        return t("approvalsSheet.sources.userWorkflow");
      default:
        return source;
    }
  };

  const getResolutionLabel = (status: string) => {
    switch (status) {
      case "executed":
        return t("approvalsSheet.resolutions.executed");
      case "approved":
        return t("approvalsSheet.resolutions.approved");
      case "rejected":
        return t("approvalsSheet.resolutions.rejected");
      case "failed":
        return t("approvalsSheet.resolutions.failed");
      default:
        return status;
    }
  };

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
  const isCategoryProposalKind = (kind: string) =>
    kind === "updateCategory" || kind === "deleteCategory";
  const allProposalsAreCategoryOnly =
    proposalList.length > 0 &&
    proposalList.every((item) => isCategoryProposalKind(item.kind));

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

  const submitDecisions = async (
    targetProposals: ApprovalProposalSummary[],
    decisions: ApprovalBatchDecision[],
  ) => {
    if (
      decisions.length === 0 ||
      resolveBatchMutation.isPending ||
      inFlightRef.current
    ) {
      return;
    }

    const titleById = new Map(
      targetProposals.map((item) => [item.id, item.title]),
    );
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
          title: t("approvalsSheet.toastAllTitle"),
          description: t("approvalsSheet.toastAllDescription", {
            succeeded: succeededCount,
          }),
        });
      } else {
        toast.add({
          type: "warning",
          title: t("approvalsSheet.toastPartialTitle"),
          description: t("approvalsSheet.toastPartialDescription", {
            succeeded: succeededCount,
            failed: failedCount,
          }),
        });
      }
    } catch (err) {
      setSubmitError(
        sanitizeCredentialError(
          err,
          undefined,
          t("approvalsSheet.submitErrorFallback"),
        ),
      );
    } finally {
      inFlightRef.current = false;
    }
  };

  const handleSubmitBatch = async () => {
    if (visibleSelectedIds.size === 0) {
      return;
    }

    const selectedProposals = proposalList.filter((item) =>
      visibleSelectedIds.has(item.id),
    );
    if (selectedProposals.length === 0) {
      return;
    }

    const decisions: ApprovalBatchDecision[] = selectedProposals.map((item) => ({
      proposalId: item.id,
      approved: decisionsById[item.id] ?? true,
      reviewerNote: notesById[item.id]?.trim() || null,
    }));
    await submitDecisions(selectedProposals, decisions);
  };

  const handleQuickCategoryDecision = async (
    proposal: ApprovalProposalSummary,
    approved: boolean,
  ) => {
    await submitDecisions([proposal], [
      {
        proposalId: proposal.id,
        approved,
        reviewerNote: notesById[proposal.id]?.trim() || null,
      },
    ]);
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
            <SheetTitle>{t("approvalsSheet.title")}</SheetTitle>
            <Badge variant="secondary" className="h-5 rounded-full px-2 text-[11px] tabular-nums">
              {t("approvalsSheet.pendingCount", { count: proposalList.length })}
            </Badge>
          </div>
          <SheetDescription>
            {t("approvalsSheet.description")}
          </SheetDescription>
        </SheetHeader>

        <div className="border-b border-border bg-muted/35 px-5 py-2.5 text-xs text-muted-foreground">
          {allProposalsAreCategoryOnly
            ? t("approvalsSheet.categoryConfirmNote")
            : t("approvalsSheet.guardNote")}
        </div>

        {/* Batch selection & preset decision toolbar */}
        {!isLoading && !error && proposalList.length > 0 && (
          <div
            role="region"
            aria-label={t("approvalsSheet.toolbarAriaLabel")}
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
                {t("approvalsSheet.selectAll")}
              </Button>
              <Button
                type="button"
                variant="outline"
                size="xs"
                disabled={resolveBatchMutation.isPending}
                onClick={handleInvertSelection}
                className="h-7 px-2 text-[11px]"
              >
                {t("approvalsSheet.invertSelection")}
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
                {t("approvalsSheet.clearSelection")}
              </Button>
              <span className="ml-1 text-[11px] tabular-nums text-muted-foreground">
                {t("approvalsSheet.selectedSummary", {
                  selected: visibleSelectedIds.size,
                  total: proposalList.length,
                })}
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
                {t("approvalsSheet.approveAll")}
              </Button>
              <Button
                type="button"
                variant="outline"
                size="xs"
                disabled={resolveBatchMutation.isPending}
                onClick={() => handleSetAllDecisions(false)}
                className="h-7 px-2 text-[11px]"
              >
                {t("approvalsSheet.rejectAll")}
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
                  {t("approvalsSheet.submitErrorTitle")}
                </AlertTitle>
                <AlertDescription className="text-xs">{submitError}</AlertDescription>
              </Alert>
            )}

            {batchResults && batchResults.length > 0 && (
              <section
                aria-label={t("approvalsSheet.resultsAriaLabel")}
                className="space-y-2 rounded-xl border border-border bg-muted/25 p-3.5"
              >
                <div className="flex items-center justify-between gap-2">
                  <h3 className="text-xs font-semibold text-foreground">
                    {t("approvalsSheet.resultsTitle")}
                  </h3>
                  <Button
                    type="button"
                    variant="ghost"
                    size="xs"
                    onClick={() => setBatchResults(null)}
                    className="h-6 px-2 text-[11px] text-muted-foreground hover:text-foreground"
                  >
                    {t("approvalsSheet.collapseResults")}
                  </Button>
                </div>
                <ul className="space-y-2">
                  {batchResults.map((item) => {
                    const statusMeta = getApprovalResolutionMeta(item.status);
                    const matchedProposal = proposalList.find(
                      (p) => p.id === item.proposalId,
                    );
                    const showOsAuthBadge =
                      item.osAuthVerified ||
                      (matchedProposal
                        ? !isCategoryProposalKind(matchedProposal.kind)
                        : true);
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
                              {getResolutionLabel(item.status)}
                            </Badge>
                            {showOsAuthBadge &&
                              (item.osAuthVerified ? (
                                <Badge
                                  variant="outline"
                                  className="h-5 gap-1 rounded-sm border-emerald-500/30 bg-emerald-500/10 px-1.5 text-[10px] text-emerald-800 dark:text-emerald-200"
                                >
                                  <FingerprintIcon
                                    className="size-3"
                                    aria-hidden="true"
                                  />
                                  {t("approvalsSheet.osAuthVerified")}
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
                                  {t("approvalsSheet.osAuthUnverified")}
                                </Badge>
                              ))}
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
              <div
                className="space-y-3"
                role="status"
                aria-label={t("approvalsSheet.loadingLabel")}
              >
                <Skeleton className="h-32 w-full rounded-xl" />
                <Skeleton className="h-32 w-full rounded-xl" />
              </div>
            ) : error ? (
              <Alert variant="destructive">
                <AlertTitle>{t("approvalsSheet.loadErrorTitle")}</AlertTitle>
                <AlertDescription className="mt-1 space-y-2">
                  <p>
                    {sanitizeCredentialError(
                      error,
                      undefined,
                      t("approvalsSheet.loadErrorFallback"),
                    )}
                  </p>
                  <Button type="button" variant="outline" size="sm" onClick={onRetry}>
                    <RefreshCwIcon className="size-3.5" aria-hidden="true" />
                    {t("approvalsSheet.refetch")}
                  </Button>
                </AlertDescription>
              </Alert>
            ) : proposalList.length === 0 ? (
              <Empty className="border border-dashed border-border py-12">
                <EmptyHeader>
                  <EmptyMedia variant="icon">
                    <ShieldCheckIcon className="size-5" aria-hidden="true" />
                  </EmptyMedia>
                  <EmptyTitle className="text-sm">
                    {t("approvalsSheet.emptyTitle")}
                  </EmptyTitle>
                  <EmptyDescription className="text-xs">
                    {t("approvalsSheet.emptyDescription")}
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
                            aria-label={t("approvalsSheet.selectProposalAria", {
                              title: proposal.title,
                            })}
                          />
                        </div>

                        <div className="min-w-0 flex-1 space-y-1.5">
                          <div className="flex flex-wrap items-center justify-between gap-2">
                            <Badge
                              variant={isDestructive ? "destructive" : "secondary"}
                              className="rounded-sm text-[11px]"
                            >
                              {getKindLabel(proposal.kind)}
                            </Badge>
                            <span className="text-xs font-medium tabular-nums text-foreground">
                              {t("approvalsSheet.affectedCount", {
                                count: proposal.affectedCount,
                              })}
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
                          <span className="text-foreground/70">
                            {t("approvalsSheet.sourceLabel")}
                          </span>
                          <code className="rounded bg-muted px-1.5 py-0.5 font-mono text-[11px] text-foreground">
                            {getSourceLabel(proposal.source)}
                          </code>
                        </div>
                        <div className="flex items-center gap-1">
                          <ClockIcon className="size-3 shrink-0" aria-hidden="true" />
                          <span>
                            {t("approvalsSheet.scheduledWindowLabel")}
                            {formatApprovalWindow(proposal.scheduledWindow)}
                          </span>
                        </div>
                      </div>

                      {/* Per-proposal Approve / Reject decision + optional reviewer note */}
                      <div className="space-y-2 rounded-lg border border-border/80 bg-muted/25 p-2.5">
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <div
                            role="radiogroup"
                            aria-label={t("approvalsSheet.decisionGroupAria", {
                              title: proposal.title,
                            })}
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
                              {t("approvalsSheet.approve")}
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
                              {t("approvalsSheet.reject")}
                            </button>
                          </div>

                          <span className="tabular-nums text-[11px]">
                            {t("approvalsSheet.createdAt", {
                              time: formatScheduleLabel(proposal.createdAt),
                            })}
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
                          aria-label={t("approvalsSheet.noteAria", {
                            title: proposal.title,
                          })}
                          placeholder={t("approvalsSheet.notePlaceholder")}
                          className="h-7.5 bg-background text-xs"
                        />

                        {isCategoryProposalKind(proposal.kind) && (
                          <div className="flex flex-wrap items-center justify-end gap-2 pt-1">
                            <Button
                              type="button"
                              variant="outline"
                              size="xs"
                              disabled={resolveBatchMutation.isPending}
                              onClick={() =>
                                void handleQuickCategoryDecision(proposal, false)
                              }
                            >
                              {t("approvalsSheet.quickCancel")}
                            </Button>
                            <Button
                              type="button"
                              size="xs"
                              disabled={resolveBatchMutation.isPending}
                              onClick={() =>
                                void handleQuickCategoryDecision(proposal, true)
                              }
                            >
                              {t("approvalsSheet.quickConfirm")}
                            </Button>
                          </div>
                        )}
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
                {t("approvalsSheet.footerSummarySelected", {
                  total: selectedSummary.total,
                  approve: selectedSummary.approveCount,
                  reject: selectedSummary.rejectCount,
                })}
              </span>
            ) : (
              <span>{t("approvalsSheet.footerEmpty")}</span>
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
              {t("common.close")}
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
                  {t("approvalsSheet.submitting")}
                </>
              ) : (
                t("approvalsSheet.submitButton")
              )}
            </Button>
          </div>
        </footer>
      </SheetContent>
    </Sheet>
  );
}
