import { useCallback, type Dispatch, type SetStateAction } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { toast } from "@/components/ui/toast";
import { resolveEffectiveMessageFolder } from "@/lib/format";
import { useExecuteCleanup } from "@/services/queries/cleanup";
import { sanitizeCredentialError } from "@/services/queries/credentials";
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
          children: "撤销",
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
                description: sanitizeCredentialError(
                  error,
                  undefined,
                  "撤销操作失败，请稍后重试。",
                ),
              });
            });
          },
        },
      });
    },
    [],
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
          description: sanitizeCredentialError(
            result.errors[0]?.message,
            undefined,
            "部分邮件处理失败，请稍后重试。",
          ),
        });
      }
    },
    [clearAffectedSelection, showUndoToast],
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
          errorTitle: "部分邮件归档失败",
          successTitle: (count) => `已归档 ${count} 封邮件`,
          undoErrorTitle: "撤销归档失败",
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
          title: "归档失败",
          description: sanitizeCredentialError(
            error,
            undefined,
            "无法归档所选邮件，请稍后重试。",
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
          errorTitle: "部分邮件移至垃圾箱失败",
          successTitle: (count) => `已将 ${count} 封邮件移至垃圾箱`,
          undoErrorTitle: "恢复邮件失败",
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
          title: "移至垃圾箱失败",
          description: sanitizeCredentialError(
            error,
            undefined,
            "无法移至垃圾箱，请稍后重试。",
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
          errorTitle: "部分邮件举报失败",
          successTitle: (count) => `已将 ${count} 封邮件移入垃圾邮件`,
          undoErrorTitle: "撤销垃圾邮件标记失败",
          onUndo: async (appliedIds) => {
            await markNotSpamMutation.mutateAsync({ messageIds: appliedIds });
          },
        });
      } catch (error) {
        toast.add({
          type: "error",
          title: "举报垃圾邮件失败",
          description: sanitizeCredentialError(
            error,
            undefined,
            "无法标记为垃圾邮件，请稍后重试。",
          ),
        });
      }
    },
    [applyBatchResult, markNotSpamMutation, reportSpamMutation],
  );

  const handleMarkNotSpam = useCallback(
    async (messageIds: string[]) => {
      if (messageIds.length === 0) {
        return;
      }
      try {
        const result = await markNotSpamMutation.mutateAsync({ messageIds });
        applyBatchResult(messageIds, result, {
          errorTitle: "部分邮件移出垃圾邮件失败",
          successTitle: (count) => `已将 ${count} 封邮件恢复至收件箱`,
          undoErrorTitle: "撤销移出失败",
          preserveReaderFocus:
            selectedFolder === "starred" || selectedFolder === "all",
          onUndo: async (appliedIds) => {
            await reportSpamMutation.mutateAsync({ messageIds: appliedIds });
          },
        });
      } catch (error) {
        toast.add({
          type: "error",
          title: "移出垃圾邮件失败",
          description: sanitizeCredentialError(
            error,
            undefined,
            "无法移出垃圾邮件，请稍后重试。",
          ),
        });
      }
    },
    [
      applyBatchResult,
      markNotSpamMutation,
      reportSpamMutation,
      selectedFolder,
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
          errorTitle: "部分邮件恢复失败",
          successTitle: (count) =>
            fromFolder === "archive"
              ? `已将 ${count} 封邮件移回收件箱`
              : `已从垃圾箱恢复 ${count} 封邮件`,
          undoErrorTitle: "撤销恢复失败",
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
          title: "恢复邮件失败",
          description: sanitizeCredentialError(
            error,
            undefined,
            "无法恢复邮件至收件箱，请稍后重试。",
          ),
        });
      }
    },
    [
      applyBatchResult,
      executeCleanupMutation,
      restoreMessagesMutation,
      selectedFolder,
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
            title: `已取消 ${messageIds.length} 封邮件星标`,
            undoErrorTitle: "恢复星标失败",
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
          title: "更新星标失败",
          description: sanitizeCredentialError(
            error,
            undefined,
            "无法更新星标状态，请稍后重试。",
          ),
        });
      }
    },
    [
      clearAffectedSelection,
      selectedFolder,
      setStarredMutation,
      showUndoToast,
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
              title: "更新已读状态失败",
              description: sanitizeCredentialError(
                error,
                undefined,
                "无法更新邮件已读状态，请稍后重试。",
              ),
            });
          },
        },
      );
    },
    [markReadMutation],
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
            ? `已将 ${succeededIds.length} 封邮件标为已读`
            : `已将 ${succeededIds.length} 封邮件标为未读`,
          undoErrorTitle: "撤销已读状态失败",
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
          title: "部分邮件状态更新失败",
          description: "无法更新部分邮件的已读状态，请稍后重试。",
        });
      }
    },
    [markReadMutation, resolveMessageSummaryOrDetail, showUndoToast],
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
