import { useCallback, type Dispatch, type SetStateAction } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { toast } from "@/components/ui/toast";
import {
  formatUserFacingSyncError,
  resolveEffectiveMessageFolder,
} from "@/lib/format";
import { useExecuteCleanup } from "@/services/queries/cleanup";
import {
  useMarkMessageRead,
  useMarkNotSpam,
  useReportSpam,
  useRestoreMessages,
  useSetMessageStarred,
} from "@/services/queries/messages";
import { tuulikQueryKeys } from "@/services/queries/workbench";
import type {
  BatchMessageMutationResult,
  CleanupExecutionResult,
  FolderFilterRole,
  MessageDetail,
  MessageSummary,
} from "@/services/transport";

export interface UseWorkbenchMessageActionsOptions {
  selectedFolder: FolderFilterRole;
  visibleMessages: MessageSummary[];
  selectedMessageId: string | null;
  activeMessageId: string | null;
  isMobile: boolean;
  setSelectedIds: Dispatch<SetStateAction<Set<string>>>;
  setSelectedMessageId: Dispatch<SetStateAction<string | null>>;
  setMobilePane: Dispatch<SetStateAction<"list" | "reader">>;
}

type RestorableOriginFolder = "inbox" | "archive" | "spam";

function toRestorableOrigin(
  folder: FolderFilterRole,
): RestorableOriginFolder {
  if (folder === "archive" || folder === "spam") {
    return folder;
  }
  return "inbox";
}

export function useWorkbenchMessageActions({
  selectedFolder,
  visibleMessages,
  selectedMessageId,
  activeMessageId,
  isMobile,
  setSelectedIds,
  setSelectedMessageId,
  setMobilePane,
}: UseWorkbenchMessageActionsOptions) {
  const { t } = useTranslation("dialogs");
  const queryClient = useQueryClient();
  const markReadMutation = useMarkMessageRead();
  const executeCleanupMutation = useExecuteCleanup();
  const setStarredMutation = useSetMessageStarred();
  const restoreMessagesMutation = useRestoreMessages();
  const reportSpamMutation = useReportSpam();
  const markNotSpamMutation = useMarkNotSpam();

  const clearAffectedSelection = useCallback(
    (
      appliedMessageIds: string[],
      options?: { preserveReaderFocus?: boolean },
    ) => {
      if (appliedMessageIds.length === 0) {
        return;
      }
      const appliedSet = new Set(appliedMessageIds);
      setSelectedIds((prev) => {
        if (prev.size === 0) {
          return prev;
        }
        const next = new Set<string>();
        for (const id of prev) {
          if (!appliedSet.has(id)) {
            next.add(id);
          }
        }
        return next.size === prev.size ? prev : next;
      });
      if (options?.preserveReaderFocus) {
        return;
      }
      if (selectedMessageId && appliedSet.has(selectedMessageId)) {
        setSelectedMessageId(null);
      }
      if (isMobile && activeMessageId && appliedSet.has(activeMessageId)) {
        setMobilePane("list");
      }
    },
    [
      activeMessageId,
      isMobile,
      selectedMessageId,
      setMobilePane,
      setSelectedIds,
      setSelectedMessageId,
    ],
  );

  const showUndoToast = useCallback(
    (options: {
      title: string;
      description?: string;
      undoErrorTitle: string;
      onUndo: () => Promise<void>;
    }) => {
      let undone = false;
      let toastId = "";
      toastId = toast.add({
        type: "success",
        title: options.title,
        description: options.description,
        actionProps: {
          children: t("messageActions.undo"),
          onClick: () => {
            if (undone) {
              return;
            }
            undone = true;
            if (toastId) {
              toast.close(toastId);
            }
            void options.onUndo().catch((error: unknown) => {
              toast.add({
                type: "error",
                title: options.undoErrorTitle,
                description: formatUserFacingSyncError(
                  error,
                  t("messageActions.undoFallback"),
                ),
              });
            });
          },
        },
      });
    },
    [t],
  );

  const resolveMessageSummaryOrDetail = useCallback(
    (messageId: string): Pick<MessageSummary, "folderRole" | "isRead"> | undefined => {
      const visible = visibleMessages.find((item) => item.id === messageId);
      if (visible) {
        return visible;
      }
      return queryClient.getQueryData<MessageDetail>(
        tuulikQueryKeys.messageDetail(messageId),
      );
    },
    [queryClient, visibleMessages],
  );

  const applyBatchResult = useCallback(
    (
      messageIds: string[],
      result: Pick<BatchMessageMutationResult, "errors">,
      options: {
        errorTitle: string;
        successTitle: (count: number) => string;
        undoErrorTitle: string;
        preserveReaderFocus?: boolean;
        onUndo: (appliedIds: string[]) => Promise<void>;
      },
    ) => {
      const failedIds = new Set(result.errors.map((err) => err.messageId));
      const appliedIds = messageIds.filter((id) => !failedIds.has(id));
      if (appliedIds.length > 0) {
        clearAffectedSelection(appliedIds, {
          preserveReaderFocus: options.preserveReaderFocus,
        });
        showUndoToast({
          title: options.successTitle(appliedIds.length),
          undoErrorTitle: options.undoErrorTitle,
          onUndo: () => options.onUndo(appliedIds),
        });
      }
      if (result.errors.length > 0) {
        toast.add({
          type: "warning",
          title: options.errorTitle,
          description: formatUserFacingSyncError(
            result.errors[0]?.message,
            t("messageActions.partialFallback"),
          ),
        });
      }
    },
    [clearAffectedSelection, showUndoToast, t],
  );

  const handleCleanupApplied = useCallback(
    (_result: CleanupExecutionResult, appliedMessageIds: string[]) => {
      clearAffectedSelection(appliedMessageIds);
    },
    [clearAffectedSelection],
  );

  const handleArchiveMessages = useCallback(
    async (messageIds: string[]) => {
      const archivableIds = messageIds.filter((id) => {
        const record = resolveMessageSummaryOrDetail(id);
        const eff = resolveEffectiveMessageFolder(
          record?.folderRole,
          selectedFolder,
        );
        return eff !== "archive" && eff !== "trash" && eff !== "spam";
      });
      if (archivableIds.length === 0) {
        return;
      }
      const inPlaceFolder =
        selectedFolder === "starred" || selectedFolder === "all";
      try {
        const result = await executeCleanupMutation.mutateAsync({
          action: "archive",
          messageIds: archivableIds,
        });
        applyBatchResult(archivableIds, result, {
          errorTitle: t("messageActions.archivePartialError"),
          successTitle: (count) => t("messageActions.archiveSuccess", { count }),
          undoErrorTitle: t("messageActions.archiveUndoError"),
          preserveReaderFocus: inPlaceFolder,
          onUndo: async (appliedIds) => {
            await restoreMessagesMutation.mutateAsync({
              messageIds: appliedIds,
              targetFolder: "inbox",
            });
          },
        });
      } catch (error) {
        toast.add({
          type: "error",
          title: t("messageActions.archiveError"),
          description: formatUserFacingSyncError(
            error,
            t("messageActions.archiveErrorDesc"),
          ),
        });
      }
    },
    [
      applyBatchResult,
      executeCleanupMutation,
      resolveMessageSummaryOrDetail,
      restoreMessagesMutation,
      selectedFolder,
      t,
    ],
  );

  const handleTrashMessages = useCallback(
    async (messageIds: string[]) => {
      if (messageIds.length === 0) {
        return;
      }
      const originById = new Map<string, RestorableOriginFolder>();
      for (const id of messageIds) {
        const record = resolveMessageSummaryOrDetail(id);
        const eff = resolveEffectiveMessageFolder(
          record?.folderRole,
          selectedFolder,
        );
        originById.set(id, toRestorableOrigin(eff));
      }

      try {
        const result = await executeCleanupMutation.mutateAsync({
          action: "trash",
          messageIds,
        });
        applyBatchResult(messageIds, result, {
          errorTitle: t("messageActions.trashPartialError"),
          successTitle: (count) => t("messageActions.trashSuccess", { count }),
          undoErrorTitle: t("messageActions.trashUndoError"),
          onUndo: async (appliedIds) => {
            const grouped = new Map<RestorableOriginFolder, string[]>();
            for (const id of appliedIds) {
              const target = originById.get(id) ?? "inbox";
              const bucket = grouped.get(target) ?? [];
              bucket.push(id);
              grouped.set(target, bucket);
            }
            await Promise.all(
              Array.from(grouped.entries()).map(([targetFolder, ids]) =>
                restoreMessagesMutation.mutateAsync({
                  messageIds: ids,
                  targetFolder,
                }),
              ),
            );
          },
        });
      } catch (error) {
        toast.add({
          type: "error",
          title: t("messageActions.trashError"),
          description: formatUserFacingSyncError(
            error,
            t("messageActions.trashErrorDesc"),
          ),
        });
      }
    },
    [
      applyBatchResult,
      executeCleanupMutation,
      resolveMessageSummaryOrDetail,
      restoreMessagesMutation,
      selectedFolder,
      t,
    ],
  );

  const handleReportSpam = useCallback(
    async (messageIds: string[]) => {
      if (messageIds.length === 0) {
        return;
      }
      try {
        const result = await reportSpamMutation.mutateAsync({ messageIds });
        applyBatchResult(messageIds, result, {
          errorTitle: t("messageActions.spamPartialError"),
          successTitle: (count) => t("messageActions.spamSuccess", { count }),
          undoErrorTitle: t("messageActions.spamUndoError"),
          onUndo: async (appliedIds) => {
            await markNotSpamMutation.mutateAsync({ messageIds: appliedIds });
          },
        });
      } catch (error) {
        toast.add({
          type: "error",
          title: t("messageActions.spamError"),
          description: formatUserFacingSyncError(
            error,
            t("messageActions.spamErrorDesc"),
          ),
        });
      }
    },
    [applyBatchResult, markNotSpamMutation, reportSpamMutation, t],
  );

  const handleMarkNotSpam = useCallback(
    async (messageIds: string[]) => {
      if (messageIds.length === 0) {
        return;
      }
      try {
        const result = await markNotSpamMutation.mutateAsync({ messageIds });
        applyBatchResult(messageIds, result, {
          errorTitle: t("messageActions.notSpamPartialError"),
          successTitle: (count) => t("messageActions.notSpamSuccess", { count }),
          undoErrorTitle: t("messageActions.notSpamUndoError"),
          preserveReaderFocus:
            selectedFolder === "starred" || selectedFolder === "all",
          onUndo: async (appliedIds) => {
            await reportSpamMutation.mutateAsync({ messageIds: appliedIds });
          },
        });
      } catch (error) {
        toast.add({
          type: "error",
          title: t("messageActions.notSpamError"),
          description: formatUserFacingSyncError(
            error,
            t("messageActions.notSpamErrorDesc"),
          ),
        });
      }
    },
    [
      applyBatchResult,
      markNotSpamMutation,
      reportSpamMutation,
      selectedFolder,
      t,
    ],
  );

  const handleRestoreMessages = useCallback(
    async (messageIds: string[], fromFolder: FolderFilterRole) => {
      if (messageIds.length === 0) {
        return;
      }
      const inPlaceFolder =
        selectedFolder === "starred" || selectedFolder === "all";
      try {
        const result = await restoreMessagesMutation.mutateAsync({
          messageIds,
          targetFolder: "inbox",
        });
        applyBatchResult(messageIds, result, {
          errorTitle: t("messageActions.restorePartialError"),
          successTitle: (count) =>
            fromFolder === "archive"
              ? t("messageActions.restoreFromArchiveSuccess", { count })
              : t("messageActions.restoreFromTrashSuccess", { count }),
          undoErrorTitle: t("messageActions.restoreUndoError"),
          preserveReaderFocus: inPlaceFolder,
          onUndo: async (appliedIds) => {
            if (fromFolder === "archive") {
              await executeCleanupMutation.mutateAsync({
                action: "archive",
                messageIds: appliedIds,
              });
            } else if (fromFolder === "trash") {
              await executeCleanupMutation.mutateAsync({
                action: "trash",
                messageIds: appliedIds,
              });
            }
          },
        });
      } catch (error) {
        toast.add({
          type: "error",
          title: t("messageActions.restoreError"),
          description: formatUserFacingSyncError(
            error,
            t("messageActions.restoreErrorDesc"),
          ),
        });
      }
    },
    [
      applyBatchResult,
      executeCleanupMutation,
      restoreMessagesMutation,
      selectedFolder,
      t,
    ],
  );

  const handleToggleStar = useCallback(
    async (messageIds: string[], nextStarred: boolean) => {
      if (messageIds.length === 0) {
        return;
      }
      try {
        await setStarredMutation.mutateAsync({
          messageIds,
          isStarred: nextStarred,
        });
        if (selectedFolder === "starred" && !nextStarred) {
          clearAffectedSelection(messageIds);
          showUndoToast({
            title: t("messageActions.unstarSuccess", { count: messageIds.length }),
            undoErrorTitle: t("messageActions.unstarUndoError"),
            onUndo: async () => {
              await setStarredMutation.mutateAsync({
                messageIds,
                isStarred: true,
              });
            },
          });
        }
      } catch (error) {
        toast.add({
          type: "error",
          title: t("messageActions.starError"),
          description: formatUserFacingSyncError(
            error,
            t("messageActions.starErrorDesc"),
          ),
        });
      }
    },
    [
      clearAffectedSelection,
      selectedFolder,
      setStarredMutation,
      showUndoToast,
      t,
    ],
  );

  const handleToggleMessageRead = useCallback(
    (messageId: string, nextIsRead: boolean) => {
      markReadMutation.mutate(
        { messageId, isRead: nextIsRead },
        {
          onError: (error) => {
            toast.add({
              type: "error",
              title: t("messageActions.markReadError"),
              description: formatUserFacingSyncError(
                error,
                t("messageActions.markReadErrorDesc"),
              ),
            });
          },
        },
      );
    },
    [markReadMutation, t],
  );

  const handleBatchMarkRead = useCallback(
    async (messageIds: string[], nextIsRead: boolean) => {
      if (messageIds.length === 0) {
        return;
      }
      const targetIds = messageIds.filter((messageId) => {
        const record = resolveMessageSummaryOrDetail(messageId);
        return record === undefined || record.isRead !== nextIsRead;
      });
      if (targetIds.length === 0) {
        return;
      }

      const results = await Promise.allSettled(
        targetIds.map((messageId) =>
          markReadMutation.mutateAsync({ messageId, isRead: nextIsRead }),
        ),
      );
      const succeededIds = targetIds.filter(
        (_, index) => results[index]?.status === "fulfilled",
      );
      if (succeededIds.length > 0) {
        showUndoToast({
          title: nextIsRead
            ? t("messageActions.batchMarkReadSuccess", { count: succeededIds.length })
            : t("messageActions.batchMarkUnreadSuccess", { count: succeededIds.length }),
          undoErrorTitle: t("messageActions.batchMarkReadUndoError"),
          onUndo: async () => {
            await Promise.all(
              succeededIds.map((messageId) =>
                markReadMutation.mutateAsync({
                  messageId,
                  isRead: !nextIsRead,
                }),
              ),
            );
          },
        });
      }
      if (succeededIds.length < targetIds.length) {
        toast.add({
          type: "error",
          title: t("messageActions.batchMarkReadError"),
          description: t("messageActions.batchMarkReadErrorDesc"),
        });
      }
    },
    [markReadMutation, resolveMessageSummaryOrDetail, showUndoToast, t],
  );

  return {
    handleCleanupApplied,
    handleArchiveMessages,
    handleTrashMessages,
    handleReportSpam,
    handleMarkNotSpam,
    handleRestoreMessages,
    handleToggleStar,
    handleToggleMessageRead,
    handleBatchMarkRead,
  };
}
