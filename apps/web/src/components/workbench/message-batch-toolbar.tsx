import { useTranslation } from "react-i18next";
import {
  AlertTriangleIcon,
  ArchiveIcon,
  BellOffIcon,
  Loader2Icon,
  MailIcon,
  MailOpenIcon,
  ShieldAlertIcon,
  ShieldCheckIcon,
  StarIcon,
  Trash2Icon,
  Undo2Icon,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { resolveEffectiveMessageFolder } from "@/lib/format";
import type {
  CleanupAction,
  FolderFilterRole,
  MessageSummary,
} from "@/services/transport";
import { UnsubscribeResultBanner } from "./unsubscribe-result-banner";
import { useTargetUnsubscribe } from "./use-target-unsubscribe";

export interface MessageBatchToolbarProps {
  activeFolder: FolderFilterRole;
  allVisibleSelected: boolean;
  selectedIds: Set<string>;
  selectedMessages: MessageSummary[];
  onToggleSelectAllVisible: (checked: boolean) => void;
  onArchiveMessages?: (messageIds: string[]) => void;
  onTrashMessages?: (messageIds: string[]) => void;
  onReportSpam?: (messageIds: string[]) => void;
  onRestoreMessages?: (messageIds: string[], fromFolder: FolderFilterRole) => void;
  onMarkNotSpam?: (messageIds: string[]) => void;
  onToggleStar?: (messageIds: string[], nextStarred: boolean) => void;
  onBatchMarkRead?: (messageIds: string[], nextIsRead: boolean) => void;
  onTriggerSelectedCleanup: (action: CleanupAction, actionLabel: string) => void;
  onOpenApprovals: () => void;
}

export function MessageBatchToolbar({
  activeFolder,
  allVisibleSelected,
  selectedIds,
  selectedMessages,
  onToggleSelectAllVisible,
  onArchiveMessages,
  onTrashMessages,
  onReportSpam,
  onRestoreMessages,
  onMarkNotSpam,
  onToggleStar,
  onBatchMarkRead,
  onTriggerSelectedCleanup,
  onOpenApprovals,
}: MessageBatchToolbarProps) {
  const { t } = useTranslation("list");
  const selectedList = Array.from(selectedIds);
  const singleSelectedId =
    selectedIds.size === 1 ? (selectedList[0] ?? null) : null;
  const {
    result: batchUnsubResult,
    error: batchUnsubError,
    isPending: isBatchUnsubscribing,
    trigger: handleBatchUnsubscribe,
    dismiss: dismissBatchUnsubscribe,
  } = useTargetUnsubscribe(singleSelectedId);

  const shouldStarSelection = selectedMessages.some((msg) => !msg.isStarred);
  const isMixedView = activeFolder === "starred" || activeFolder === "all";
  const archivableIds = isMixedView
    ? selectedMessages
        .filter((msg) => {
          const eff = resolveEffectiveMessageFolder(msg.folderRole, activeFolder);
          return eff !== "archive" && eff !== "trash" && eff !== "spam";
        })
        .map((msg) => msg.id)
    : selectedList;
  const archivedSelectedIds = isMixedView
    ? selectedMessages
        .filter((msg) => msg.folderRole === "archive")
        .map((msg) => msg.id)
    : activeFolder === "archive"
      ? selectedList
      : [];

  return (
    <div
      role="region"
      aria-label={t("batchToolbar.regionLabel")}
      className="flex max-h-[24svh] min-w-0 shrink-0 flex-col gap-2 overflow-y-auto border-b border-border bg-muted/50 px-3 py-2 text-xs"
    >
      <div className="flex min-w-0 flex-wrap items-center justify-between gap-2">
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <label className="flex cursor-pointer items-center gap-2 font-medium text-foreground">
            <Checkbox
              checked={allVisibleSelected}
              onCheckedChange={(checked) => onToggleSelectAllVisible(Boolean(checked))}
              aria-label={t("batchToolbar.selectAllAria")}
            />
            <span className="tabular-nums">
              {t("batchToolbar.selectedCount", { count: selectedIds.size })}
            </span>
          </label>
          {selectedIds.size > 0 && (
            <Button
              type="button"
              variant="ghost"
              size="xs"
              onClick={() => onToggleSelectAllVisible(false)}
              className="h-6 px-1.5 text-[11px] text-muted-foreground hover:text-foreground"
            >
              {t("batchToolbar.clearSelection")}
            </Button>
          )}
        </div>

        <div className="flex min-w-0 flex-wrap items-center gap-1">
          {(activeFolder === "inbox" || isMixedView) && (
            <Button
              type="button"
              variant="outline"
              size="xs"
              disabled={selectedIds.size === 0 || archivableIds.length === 0}
              onClick={() =>
                onArchiveMessages
                  ? onArchiveMessages(archivableIds)
                  : onTriggerSelectedCleanup("archive", t("batchToolbar.archive"))
              }
              className="h-6.5 gap-1 px-2 text-[11px]"
            >
              <ArchiveIcon className="size-3" aria-hidden="true" />
              {t("batchToolbar.archive")}
            </Button>
          )}

          {(activeFolder === "archive" ||
            (isMixedView && archivedSelectedIds.length > 0)) &&
            onRestoreMessages && (
              <Button
                type="button"
                variant="outline"
                size="xs"
                disabled={archivedSelectedIds.length === 0}
                onClick={() => onRestoreMessages(archivedSelectedIds, "archive")}
                className="h-6.5 gap-1 px-2 text-[11px]"
              >
                <Undo2Icon className="size-3" aria-hidden="true" />
                {t("batchToolbar.unarchive")}
              </Button>
            )}

          {activeFolder === "trash" && onRestoreMessages && (
            <Button
              type="button"
              variant="outline"
              size="xs"
              disabled={selectedIds.size === 0}
              onClick={() => onRestoreMessages(selectedList, "trash")}
              className="h-6.5 gap-1 px-2 text-[11px]"
            >
              <Undo2Icon className="size-3" aria-hidden="true" />
              {t("batchToolbar.restoreToInbox")}
            </Button>
          )}

          {activeFolder === "spam" && onMarkNotSpam && (
            <Button
              type="button"
              variant="outline"
              size="xs"
              disabled={selectedIds.size === 0}
              onClick={() => onMarkNotSpam(selectedList)}
              className="h-6.5 gap-1 px-2 text-[11px]"
            >
              <ShieldCheckIcon className="size-3" aria-hidden="true" />
              {t("batchToolbar.notSpam")}
            </Button>
          )}

          {activeFolder !== "spam" &&
            activeFolder !== "trash" &&
            onReportSpam && (
              <Button
                type="button"
                variant="outline"
                size="xs"
                disabled={selectedIds.size === 0}
                onClick={() => onReportSpam(selectedList)}
                className="h-6.5 gap-1 px-2 text-[11px]"
              >
                <AlertTriangleIcon className="size-3" aria-hidden="true" />
                {t("batchToolbar.reportSpam")}
              </Button>
            )}

          {activeFolder !== "trash" && (
            <Button
              type="button"
              variant="outline"
              size="xs"
              disabled={selectedIds.size === 0}
              onClick={() =>
                onTrashMessages
                  ? onTrashMessages(selectedList)
                  : onTriggerSelectedCleanup("trash", t("batchToolbar.trash"))
              }
              className="h-6.5 gap-1 px-2 text-[11px]"
            >
              <Trash2Icon className="size-3" aria-hidden="true" />
              {t("batchToolbar.trash")}
            </Button>
          )}

          {onToggleStar && (
            <Button
              type="button"
              variant="outline"
              size="xs"
              disabled={selectedIds.size === 0}
              onClick={() => onToggleStar(selectedList, shouldStarSelection)}
              className="h-6.5 gap-1 px-2 text-[11px]"
            >
              <StarIcon className="size-3" aria-hidden="true" />
              {shouldStarSelection
                ? t("batchToolbar.star")
                : t("batchToolbar.unstar")}
            </Button>
          )}

          {onBatchMarkRead && (
            <>
              <Button
                type="button"
                variant="outline"
                size="xs"
                disabled={selectedIds.size === 0}
                onClick={() => onBatchMarkRead(selectedList, true)}
                className="h-6.5 gap-1 px-2 text-[11px]"
              >
                <MailOpenIcon className="size-3" aria-hidden="true" />
                {t("batchToolbar.markRead")}
              </Button>
              <Button
                type="button"
                variant="outline"
                size="xs"
                disabled={selectedIds.size === 0}
                onClick={() => onBatchMarkRead(selectedList, false)}
                className="h-6.5 gap-1 px-2 text-[11px]"
              >
                <MailIcon className="size-3" aria-hidden="true" />
                {t("batchToolbar.markUnread")}
              </Button>
            </>
          )}

          <Button
            type="button"
            variant="outline"
            size="xs"
            disabled={selectedIds.size === 0}
            onClick={() =>
              onTriggerSelectedCleanup("expunge", t("batchToolbar.expunge"))
            }
            className="h-6.5 gap-1 border-destructive/30 px-2 text-[11px] text-destructive hover:bg-destructive/10 hover:text-destructive"
          >
            <ShieldAlertIcon className="size-3" aria-hidden="true" />
            {t("batchToolbar.expunge")}
          </Button>
          {singleSelectedId && (
            <Button
              type="button"
              variant="outline"
              size="xs"
              disabled={isBatchUnsubscribing}
              onClick={() => void handleBatchUnsubscribe()}
              className="h-6.5 gap-1 px-2 text-[11px]"
            >
              {isBatchUnsubscribing ? (
                <Loader2Icon className="size-3 animate-spin" aria-hidden="true" />
              ) : (
                <BellOffIcon className="size-3" aria-hidden="true" />
              )}
              {t("batchToolbar.unsubscribeSender")}
            </Button>
          )}
          <Button
            type="button"
            variant="secondary"
            size="xs"
            onClick={onOpenApprovals}
            className="h-6.5 gap-1 px-2 text-[11px]"
          >
            <ShieldCheckIcon className="size-3" aria-hidden="true" />
            {t("batchToolbar.approvalsQueue")}
          </Button>
        </div>
      </div>

      <UnsubscribeResultBanner
        result={batchUnsubResult}
        error={batchUnsubError}
        isRetrying={isBatchUnsubscribing}
        onRetry={() => void handleBatchUnsubscribe()}
        onDismiss={dismissBatchUnsubscribe}
      />
    </div>
  );
}
