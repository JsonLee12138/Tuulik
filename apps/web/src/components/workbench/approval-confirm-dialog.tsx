import { useEffect, useMemo, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import type { TFunction } from "i18next";
import { useTranslation } from "react-i18next";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { useNotificationNavigation } from "@/contexts/notification-navigation-context";
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { toast } from "@/components/ui/toast";
import {
  consumePendingApprovalReviewWake,
  subscribeApprovalReviewRequested,
  subscribeOpenApprovalDialog,
} from "@/hooks/use-daemon-events";
import {
  formatApprovalWindow,
  formatRelativeTime,
  getApprovalKindLabel,
  getApprovalSourceLabel,
  isDestructiveApprovalKind,
} from "@/lib/format";
import { cn, isDataRecord, isNumber, isString } from "@/lib/utils";
import { useResolveApprovalBatch } from "@/services/queries/cleanup";
import { pendingApprovalsQueryOptions, tuulikQueryKeys } from "@/services/queries/workbench";
import {
  isTauriRuntime,
  type ApprovalBatchDecision,
  type ApprovalProposalSummary,
  type ApprovalResolutionItem,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import { ActionConfirmPreview, type SampleMessageTarget } from "./action-confirm-preview";
import {
  AlertTriangleIcon,
  CheckCircle2Icon,
  MessageSquarePlusIcon,
  RefreshCwIcon,
  ShieldAlertIcon,
  XCircleIcon,
} from "lucide-react";

export interface ApprovalConfirmDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  proposals: ApprovalProposalSummary[] | undefined;
  isLoading: boolean;
  error: Error | null;
  onRefetch: () => void;
}

export interface ApprovalReviewViewProps {
  mode: "dialog" | "window";
  onClose: () => void;
  proposals: ApprovalProposalSummary[] | undefined;
  isLoading: boolean;
  error: Error | null;
  onRefetch: () => void;
}

export function ApprovalConfirmDialog({
  open,
  onOpenChange,
  proposals,
  isLoading,
  error,
  onRefetch,
}: ApprovalConfirmDialogProps) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      {open ? (
        <ApprovalReviewView
          mode="dialog"
          onClose={() => onOpenChange(false)}
          proposals={proposals}
          isLoading={isLoading}
          error={error}
          onRefetch={onRefetch}
        />
      ) : null}
    </Dialog>
  );
}

function resolveProposalDisplayTitle(
  proposal: ApprovalProposalSummary,
  t: TFunction<"dialogs">,
): string {
  const preview = proposal.payloadPreview;

  if (isDataRecord(preview)) {
    const proposalType = isString(preview.proposalType) ? preview.proposalType.trim() : "";

    if (proposal.kind === "highRiskRuleChange") {
      if (proposalType === "demote_l0") {
        return t("approvalsSheet.titles.demoteRule");
      }

      if (proposalType === "suggest_silent") {
        return t("approvalsSheet.titles.suggestSilent");
      }

      return t("approvalsSheet.titles.addRule");
    }

    if (proposal.kind === "highRiskUnsubscribe" && proposalType === "suggest_unsub") {
      return t("approvalsSheet.titles.suggestUnsub");
    }

    const currentName = isString(preview.currentCategoryName)
      ? preview.currentCategoryName.trim()
      : "";

    if (proposal.kind === "deleteCategory" && currentName) {
      return t("approvalsSheet.titles.deleteCategory", { name: currentName });
    }

    if (proposal.kind === "updateCategory" && currentName) {
      return t("approvalsSheet.titles.updateCategory", { name: currentName });
    }
  }

  return proposal.title;
}

export function ApprovalReviewView({
  mode,
  onClose,
  proposals,
  isLoading,
  error,
  onRefetch,
}: ApprovalReviewViewProps) {
  const { t } = useTranslation("dialogs");
  const transport = useTuulikTransport();
  const { navigateToMessage } = useNotificationNavigation();
  const resolveMutation = useResolveApprovalBatch();

  const proposalList = useMemo(() => proposals ?? [], [proposals]);
  // `null` means default selection (all currently visible proposals selected).
  const [selectedIds, setSelectedIds] = useState<Set<string> | null>(null);
  const [notesById, setNotesById] = useState<Record<string, string>>({});
  const [expandedNotesById, setExpandedNotesById] = useState<Record<string, boolean>>({});
  const [submitError, setSubmitError] = useState<string | null>(null);
  const [lastResults, setLastResults] = useState<ApprovalResolutionItem[] | null>(null);
  const [locallyResolvedIds, setLocallyResolvedIds] = useState<Set<string>>(() => new Set());

  const visibleProposals = useMemo(
    () => proposalList.filter((item) => !locallyResolvedIds.has(item.id)),
    [proposalList, locallyResolvedIds],
  );

  const effectiveSelectedIds = useMemo(
    () => selectedIds ?? new Set(visibleProposals.map((item) => item.id)),
    [selectedIds, visibleProposals],
  );

  const isBatch = visibleProposals.length > 1;

  const hasDestructive = useMemo(
    () => visibleProposals.some((item) => isDestructiveApprovalKind(item.kind)),
    [visibleProposals],
  );

  const selectedVisible = useMemo(
    () => visibleProposals.filter((item) => effectiveSelectedIds.has(item.id)),
    [visibleProposals, effectiveSelectedIds],
  );

  const getProposalDisplayTitle = (proposal: ApprovalProposalSummary): string =>
    resolveProposalDisplayTitle(proposal, t);

  const getProposalScopeLabel = (proposal: ApprovalProposalSummary): string => {
    const preview = proposal.payloadPreview;

    const proposalType =
      isDataRecord(preview) && isString(preview.proposalType) ? preview.proposalType.trim() : "";

    if (proposal.kind === "highRiskRuleChange") {
      if (proposalType === "demote_l0") {
        return t("approvalsSheet.scopeCorrections", { count: proposal.affectedCount });
      }

      if (proposalType === "suggest_silent") {
        return t("approvalsSheet.scopeDormant30d", { count: proposal.affectedCount });
      }

      return t("approvalsSheet.scopeSampleBased", { count: proposal.affectedCount });
    }

    if (proposal.kind === "highRiskUnsubscribe" && proposalType === "suggest_unsub") {
      return t("approvalsSheet.scopeDormant30d", { count: proposal.affectedCount });
    }

    if (isDestructiveApprovalKind(proposal.kind)) {
      return t("approvalsSheet.scopeAffectedMessages", { count: proposal.affectedCount });
    }

    if (
      (proposal.kind === "deleteCategory" || proposal.kind === "updateCategory") &&
      isDataRecord(preview) &&
      isNumber(preview.affectedMessageCount)
    ) {
      return t("approvalsSheet.scopeAffectedCategoryMessages", {
        count: preview.affectedMessageCount,
      });
    }

    return t("approvalsSheet.affectedCount", { count: proposal.affectedCount });
  };

  const getProposalSourceDisplay = (proposal: ApprovalProposalSummary): string => {
    const preview = proposal.payloadPreview;

    if (isDataRecord(preview) && isString(preview.tier)) {
      const tier = preview.tier.trim();

      if (tier === "daily" || tier === "weekly" || tier === "monthly") {
        return t(`approvalsSheet.tiers.${tier}`);
      }
    }

    return getSourceLabel(proposal.source);
  };

  const handleOpenSampleMessage = (sample: SampleMessageTarget) => {
    if (mode === "window" && transport.focusMessageInMainWindow) {
      void transport.focusMessageInMainWindow({
        messageId: sample.id,
        accountId: sample.accountId ?? null,
        folderRole: sample.folderRole ?? null,
      });

      return;
    }

    navigateToMessage({
      messageId: sample.id,
      accountId: sample.accountId ?? null,
      folderRole: sample.folderRole ?? null,
    });
    onClose();
  };

  const proposalTitleById = useMemo(() => {
    const map = new Map<string, string>();

    for (const item of proposalList) {
      map.set(item.id, resolveProposalDisplayTitle(item, t));
    }

    return map;
  }, [proposalList, t]);

  const getKindLabel = (kind: string) =>
    t(`approvalsSheet.kinds.${kind}`, {
      defaultValue: getApprovalKindLabel(kind),
    });

  const getSourceLabel = (source: string) =>
    t(`approvalsSheet.sources.${source}`, {
      defaultValue: getApprovalSourceLabel(source),
    });

  const getResolutionLabel = (status: string) =>
    t(`approvalsSheet.resolutions.${status}`, {
      defaultValue: status,
    });

  const toggleSelected = (id: string) => {
    setSelectedIds((prev) => {
      const base = prev ?? new Set(visibleProposals.map((item) => item.id));
      const next = new Set(base);

      if (next.has(id)) {
        next.delete(id);
      } else {
        next.add(id);
      }

      return next;
    });
  };

  const handleSelectAll = () => {
    setSelectedIds(null);
  };

  const handleInvertSelection = () => {
    setSelectedIds((prev) => {
      const base = prev ?? new Set(visibleProposals.map((item) => item.id));
      const next = new Set<string>();

      for (const item of visibleProposals) {
        if (!base.has(item.id)) {
          next.add(item.id);
        }
      }

      return next;
    });
  };

  const handleClearSelection = () => {
    setSelectedIds(new Set());
  };

  const submitDecisions = async (targets: ApprovalProposalSummary[], approved: boolean) => {
    if (targets.length === 0 || resolveMutation.isPending) {
      return;
    }

    setSubmitError(null);
    setLastResults(null);

    const decisions: ApprovalBatchDecision[] = targets.map((item) => {
      const trimmedNote = notesById[item.id]?.trim();

      return {
        proposalId: item.id,
        approved,
        reviewerNote: trimmedNote && trimmedNote.length > 0 ? trimmedNote : null,
      };
    });

    try {
      const response = await resolveMutation.mutateAsync({ decisions });
      const results = response.results ?? [];
      const failedItems = results.filter((item) => item.status === "failed");

      const succeededIds = new Set(
        results.filter((item) => item.status !== "failed").map((item) => item.proposalId),
      );

      if (failedItems.length === 0) {
        toast.add({
          title: t("approvalsSheet.toastAllTitle"),
          description: t("approvalsSheet.toastAllDescription", {
            succeeded: succeededIds.size,
          }),
          type: "success",
        });

        const nextResolved = new Set(locallyResolvedIds);

        for (const id of succeededIds) {
          nextResolved.add(id);
        }

        setLocallyResolvedIds(nextResolved);

        const remainingCount = proposalList.filter((item) => !nextResolved.has(item.id)).length;

        if (remainingCount === 0) {
          onClose();
        }

        return;
      }

      setLastResults(results);

      if (succeededIds.size > 0) {
        setLocallyResolvedIds((prev) => {
          const next = new Set(prev);

          for (const id of succeededIds) {
            next.add(id);
          }

          return next;
        });
      }

      toast.add({
        title: t("approvalsSheet.toastPartialTitle"),
        description: t("approvalsSheet.toastPartialDescription", {
          succeeded: succeededIds.size,
          failed: failedItems.length,
        }),
        type: "warning",
      });
    } catch (err) {
      setSubmitError(
        err instanceof Error && err.message.trim().length > 0
          ? err.message
          : t("approvalsSheet.submitErrorFallback"),
      );
    }
  };

  const headerContent = (
    <>
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <ShieldAlertIcon className="size-4 text-destructive" aria-hidden="true" />
          {mode === "dialog" ? (
            <DialogTitle>{t("approvalsSheet.title")}</DialogTitle>
          ) : (
            <h1 className="text-base font-semibold tracking-tight">{t("approvalsSheet.title")}</h1>
          )}
          {visibleProposals.length > 0 && (
            <Badge variant="destructive" className="text-[11px]">
              {t("approvalsSheet.pendingCount", {
                count: visibleProposals.length,
              })}
            </Badge>
          )}
        </div>
      </div>
      {mode === "dialog" ? (
        <DialogDescription>{t("approvalsSheet.description")}</DialogDescription>
      ) : (
        <p className="text-xs text-muted-foreground">{t("approvalsSheet.description")}</p>
      )}
    </>
  );

  const guardNoteText = isBatch
    ? hasDestructive
      ? t("approvalsSheet.guardBatchDestructive")
      : t("approvalsSheet.guardBatchRule")
    : hasDestructive
      ? t("approvalsSheet.guardSingleDestructive")
      : t("approvalsSheet.guardSingleRule");

  const bodyContent = (
    <>
      {visibleProposals.length > 0 && (
        <div
          className={cn(
            "rounded-lg border px-3 py-2 text-xs leading-relaxed",
            hasDestructive
              ? "border-amber-500/30 bg-amber-500/10 text-amber-800 dark:text-amber-200"
              : "border-border bg-muted/40 text-muted-foreground",
          )}
        >
          {guardNoteText}
        </div>
      )}

      {submitError && (
        <Alert variant="destructive">
          <AlertTriangleIcon className="size-4" />
          <AlertTitle>{t("approvalsSheet.submitErrorTitle")}</AlertTitle>
          <AlertDescription>{submitError}</AlertDescription>
        </Alert>
      )}

      {lastResults && lastResults.length > 0 && (
        <section
          aria-label={t("approvalsSheet.resultsAriaLabel")}
          className="flex flex-col gap-2 rounded-lg border bg-muted/30 p-3"
        >
          <div className="flex items-center justify-between gap-2">
            <span className="text-xs font-medium">{t("approvalsSheet.resultsTitle")}</span>
            <Button type="button" size="xs" variant="ghost" onClick={() => setLastResults(null)}>
              {t("approvalsSheet.collapseResults")}
            </Button>
          </div>
          <ul className="flex flex-col gap-1.5">
            {lastResults.map((item) => {
              const ok = item.status !== "failed";
              const label = proposalTitleById.get(item.proposalId) ?? item.proposalId;

              return (
                <li
                  key={item.proposalId}
                  className="flex items-start gap-2 rounded-md border bg-background px-2.5 py-2 text-xs"
                >
                  {ok ? (
                    <CheckCircle2Icon className="mt-0.5 size-3.5 shrink-0 text-emerald-600 dark:text-emerald-400" />
                  ) : (
                    <XCircleIcon className="mt-0.5 size-3.5 shrink-0 text-destructive" />
                  )}
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center justify-between gap-2">
                      <span className="truncate font-medium">{label}</span>
                      <Badge
                        variant={ok ? "secondary" : "destructive"}
                        className="shrink-0 text-[10px]"
                      >
                        {getResolutionLabel(item.status)}
                      </Badge>
                    </div>
                    {item.message && (
                      <p className="mt-0.5 text-[11px] text-muted-foreground">{item.message}</p>
                    )}
                  </div>
                </li>
              );
            })}
          </ul>
        </section>
      )}

      {isBatch && (
        <div
          role="toolbar"
          aria-label={t("approvalsSheet.toolbarAriaLabel")}
          className="flex flex-wrap items-center justify-between gap-2 rounded-lg border bg-muted/20 px-3 py-2"
        >
          <div className="flex flex-wrap items-center gap-1.5">
            <Button
              type="button"
              size="xs"
              variant="outline"
              disabled={resolveMutation.isPending}
              onClick={handleSelectAll}
            >
              {t("approvalsSheet.selectAll")}
            </Button>
            <Button
              type="button"
              size="xs"
              variant="outline"
              disabled={resolveMutation.isPending}
              onClick={handleInvertSelection}
            >
              {t("approvalsSheet.invertSelection")}
            </Button>
            <Button
              type="button"
              size="xs"
              variant="ghost"
              disabled={resolveMutation.isPending || selectedVisible.length === 0}
              onClick={handleClearSelection}
            >
              {t("approvalsSheet.clearSelection")}
            </Button>
          </div>
          <span className="text-xs text-muted-foreground">
            {t("approvalsSheet.selectedSummary", {
              selected: selectedVisible.length,
              total: visibleProposals.length,
            })}
          </span>
        </div>
      )}

      {isLoading ? (
        <div className="flex flex-col gap-2 py-2" aria-label={t("approvalsSheet.loadingLabel")}>
          <div className="h-24 animate-pulse rounded-lg border bg-muted/40" />
          <div className="h-24 animate-pulse rounded-lg border bg-muted/30" />
        </div>
      ) : error ? (
        <Alert variant="destructive">
          <AlertTriangleIcon className="size-4" />
          <AlertTitle>{t("approvalsSheet.loadErrorTitle")}</AlertTitle>
          <AlertDescription className="flex flex-col gap-2">
            <span>{error.message || t("approvalsSheet.loadErrorFallback")}</span>
            <div>
              <Button type="button" size="xs" variant="outline" onClick={onRefetch}>
                <RefreshCwIcon className="mr-1.5 size-3" />
                {t("approvalsSheet.refetch")}
              </Button>
            </div>
          </AlertDescription>
        </Alert>
      ) : visibleProposals.length === 0 ? (
        <div className="rounded-lg border border-dashed px-4 py-8 text-center">
          <p className="text-sm font-medium">{t("approvalsSheet.emptyTitle")}</p>
          <p className="mt-1 text-xs text-muted-foreground">
            {t("approvalsSheet.emptyDescription")}
          </p>
        </div>
      ) : (
        <ul className="flex flex-col gap-3">
          {visibleProposals.map((proposal) => {
            const isSelected = effectiveSelectedIds.has(proposal.id);
            const destructive = isDestructiveApprovalKind(proposal.kind);
            const displayTitle = getProposalDisplayTitle(proposal);
            const scopeLabel = getProposalScopeLabel(proposal);
            const sourceDisplay = getProposalSourceDisplay(proposal);
            const noteExpanded = Boolean(expandedNotesById[proposal.id]);

            return (
              <li
                key={proposal.id}
                className="flex flex-col gap-2.5 rounded-lg border bg-card p-3.5"
              >
                <div className="flex items-start gap-2.5">
                  {isBatch && (
                    <Checkbox
                      aria-label={t("approvalsSheet.selectProposalAria", {
                        title: displayTitle,
                      })}
                      checked={isSelected}
                      disabled={resolveMutation.isPending}
                      onCheckedChange={() => toggleSelected(proposal.id)}
                      className="mt-0.5"
                    />
                  )}
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-1.5">
                      <Badge
                        variant={destructive ? "destructive" : "secondary"}
                        className="text-[11px]"
                      >
                        {getKindLabel(proposal.kind)}
                      </Badge>
                      <Badge variant="outline" className="text-[11px] tabular-nums">
                        {scopeLabel}
                      </Badge>
                      <span className="text-[11px] text-muted-foreground">
                        {t("approvalsSheet.sourceLabel")}
                        {sourceDisplay}
                      </span>
                      {proposal.scheduledWindow && (
                        <span className="text-[11px] text-muted-foreground">
                          {t("approvalsSheet.scheduledWindowLabel")}
                          {formatApprovalWindow(proposal.scheduledWindow)}
                        </span>
                      )}
                    </div>
                    <p className="mt-1.5 text-sm leading-snug font-medium">{displayTitle}</p>
                    {proposal.payloadPreview && (
                      <div className="mt-2">
                        <ActionConfirmPreview
                          actionKind={String(proposal.kind)}
                          payload={proposal.payloadPreview}
                          onOpenMessage={handleOpenSampleMessage}
                        />
                      </div>
                    )}
                    <p className="mt-1.5 text-[11px] text-muted-foreground">
                      {t("approvalsSheet.createdAt", {
                        time: formatRelativeTime(proposal.createdAt),
                      })}
                    </p>
                  </div>
                </div>

                {noteExpanded && (
                  <Input
                    value={notesById[proposal.id] ?? ""}
                    onChange={(event) => {
                      const value = event.target.value;
                      setNotesById((prev) => ({
                        ...prev,
                        [proposal.id]: value,
                      }));
                    }}
                    disabled={resolveMutation.isPending}
                    aria-label={t("approvalsSheet.noteAria", {
                      title: displayTitle,
                    })}
                    placeholder={t("approvalsSheet.notePlaceholder")}
                    autoFocus
                    className="h-8 text-xs"
                  />
                )}

                <div
                  role="group"
                  aria-label={t("approvalsSheet.decisionGroupAria", {
                    title: displayTitle,
                  })}
                  className="flex flex-wrap items-center justify-between gap-2"
                >
                  <Button
                    type="button"
                    size="xs"
                    variant="ghost"
                    disabled={resolveMutation.isPending}
                    onClick={() => {
                      setExpandedNotesById((prev) => ({
                        ...prev,
                        [proposal.id]: !prev[proposal.id],
                      }));
                    }}
                    className="gap-1 px-1.5 text-xs text-muted-foreground hover:text-foreground"
                  >
                    <MessageSquarePlusIcon className="size-3.5" aria-hidden="true" />
                    {noteExpanded ? t("approvalsSheet.hideNote") : t("approvalsSheet.addNote")}
                  </Button>
                  <div className="flex flex-wrap items-center justify-end gap-2">
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      disabled={resolveMutation.isPending}
                      onClick={() => {
                        void submitDecisions([proposal], false);
                      }}
                    >
                      {t("approvalsSheet.reject")}
                    </Button>
                    <Button
                      type="button"
                      size="sm"
                      variant={destructive ? "destructive" : "default"}
                      disabled={resolveMutation.isPending}
                      onClick={() => {
                        void submitDecisions([proposal], true);
                      }}
                    >
                      {t("approvalsSheet.approve")}
                    </Button>
                  </div>
                </div>
              </li>
            );
          })}
        </ul>
      )}
    </>
  );

  const footerContent = isBatch ? (
    <>
      <span className="text-xs text-muted-foreground">
        {selectedVisible.length > 0
          ? t("approvalsSheet.selectedSummary", {
              selected: selectedVisible.length,
              total: visibleProposals.length,
            })
          : t("approvalsSheet.footerEmpty")}
      </span>
      <div className="flex flex-wrap items-center justify-end gap-2">
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={resolveMutation.isPending || selectedVisible.length === 0}
          onClick={() => {
            void submitDecisions(selectedVisible, false);
          }}
        >
          {t("approvalsSheet.rejectSelected")}
        </Button>
        <Button
          type="button"
          size="sm"
          variant="destructive"
          disabled={resolveMutation.isPending || selectedVisible.length === 0}
          onClick={() => {
            void submitDecisions(selectedVisible, true);
          }}
        >
          {t("approvalsSheet.approveSelected")}
        </Button>
      </div>
    </>
  ) : null;

  if (mode === "window") {
    return (
      <div
        data-testid="approval-review-window"
        className="flex h-screen flex-col overflow-hidden bg-background text-foreground"
      >
        <header className="shrink-0 space-y-1 border-b px-5 py-4">{headerContent}</header>
        <main className="flex flex-1 flex-col gap-3 overflow-y-auto px-5 py-4">{bodyContent}</main>
        {footerContent && (
          <footer className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-t bg-background px-5 py-3">
            {footerContent}
          </footer>
        )}
      </div>
    );
  }

  return (
    <DialogContent className="sm:max-w-2xl" data-testid="approval-confirm-dialog">
      <DialogHeader>{headerContent}</DialogHeader>
      <DialogBody className="flex flex-col gap-3">{bodyContent}</DialogBody>
      {footerContent && (
        <DialogFooter className="sm:items-center sm:justify-between">{footerContent}</DialogFooter>
      )}
    </DialogContent>
  );
}

/**
 * Mounted once at the application root (`__root.tsx`) so MCP / daemon urgent
 * confirmation requests and StatusBar fallback clicks open the centered modal
 * regardless of the active route.
 */
export function GlobalApprovalDialogHost() {
  const transport = useTuulikTransport();
  const isDedicatedWindowMode = transport.mode === "tauri" || isTauriRuntime();
  const queryClient = useQueryClient();

  const [open, setOpen] = useState<boolean>(() =>
    isDedicatedWindowMode ? false : Boolean(consumePendingApprovalReviewWake()),
  );

  const approvalsQuery = useQuery({
    ...pendingApprovalsQueryOptions(transport),
    enabled: !isDedicatedWindowMode && open,
  });

  useEffect(() => {
    if (isDedicatedWindowMode) {
      return;
    }

    let cancelled = false;

    const unsubWake = subscribeApprovalReviewRequested((_wake) => {
      setOpen(true);
      void queryClient.invalidateQueries({
        queryKey: tuulikQueryKeys.pendingApprovals(),
      });
    });

    const unsubOpen = subscribeOpenApprovalDialog(() => {
      setOpen(true);
      void queryClient.invalidateQueries({
        queryKey: tuulikQueryKeys.pendingApprovals(),
      });
    });

    if (transport.consumePendingApprovalReview !== undefined) {
      void transport
        .consumePendingApprovalReview()
        .then((wake) => {
          if (!cancelled && wake) {
            setOpen(true);
            void queryClient.invalidateQueries({
              queryKey: tuulikQueryKeys.pendingApprovals(),
            });
          }
        })
        .catch(() => {});
    }

    return () => {
      cancelled = true;
      unsubWake();
      unsubOpen();
    };
  }, [isDedicatedWindowMode, queryClient, transport]);

  if (isDedicatedWindowMode) {
    return null;
  }

  return (
    <ApprovalConfirmDialog
      open={open}
      onOpenChange={setOpen}
      proposals={approvalsQuery.data}
      isLoading={approvalsQuery.isLoading}
      error={approvalsQuery.error instanceof Error ? approvalsQuery.error : null}
      onRefetch={() => {
        void approvalsQuery.refetch();
      }}
    />
  );
}
