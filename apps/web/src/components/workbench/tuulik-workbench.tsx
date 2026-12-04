import { useCallback, useMemo, useState, type CSSProperties } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { useRouter } from "@tanstack/react-router";
import type { SettingsTab } from "@/components/settings/settings-tabs";
import {
  ResizableHandle,
  ResizablePanel,
  ResizablePanelGroup,
} from "@/components/ui/resizable";
import { SidebarInset, SidebarProvider } from "@/components/ui/sidebar";
import { toast } from "@/components/ui/toast";
import { useDebouncedValue } from "@/hooks/use-debounced-value";
import { useIsMobile } from "@/hooks/use-mobile";
import {
  useExecuteCleanup,
} from "@/services/queries/cleanup";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import {
  DEFAULT_MESSAGE_PAGE_SIZE,
  useInfiniteMessages,
  useMarkMessageRead,
  useMarkNotSpam,
  useReportSpam,
  useRestoreMessages,
  useSearchMessages,
  useSetMessageStarred,
  useTriggerAccountSync,
} from "@/services/queries/messages";
import {
  tuulikQueryKeys,
  useAccounts,
  useAiRoutingStatus,
  useCategories,
  useDaemonStatus,
  useFolderCounts,
  usePendingApprovals,
} from "@/services/queries/workbench";
import type {
  BatchMessageMutationResult,
  CleanupExecutionResult,
  FolderFilterRole,
  MessageSearchHit,
  MessageSummary,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import { AddAccountDialog } from "./add-account-dialog";
import { ApprovalsSheet } from "./approvals-sheet";
import {
  CleanupReviewDialog,
  type CleanupPlanRequest,
} from "./cleanup-review-dialog";
import { CommandPalette } from "./command-palette";
import { MessageListPane } from "./message-list-pane";
import { ReadingPane } from "./reading-pane";
import { SidebarNav } from "./sidebar-nav";
import { StatusBar } from "./status-bar";
import { useGmailShortcuts } from "./use-gmail-shortcuts";

export interface TuulikWorkbenchProps {
  onNavigateToSettings?: (tab: SettingsTab) => void;
}

export function TuulikWorkbench({
  onNavigateToSettings,
}: TuulikWorkbenchProps = {}) {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  const isMobile = useIsMobile();
  const maybeRouter = useRouter({ warn: false }) as
    | ReturnType<typeof useRouter>
    | undefined;

  const daemonQuery = useDaemonStatus();
  const accountsQuery = useAccounts();
  const categoriesQuery = useCategories();
  const approvalsQuery = usePendingApprovals();
  const aiRoutingQuery = useAiRoutingStatus();

  const [selectedFolder, setSelectedFolder] = useState<FolderFilterRole>("inbox");
  const [selectedAccountId, setSelectedAccountId] = useState<string | null>(null);
  const [selectedCategoryId, setSelectedCategoryId] = useState<string | null>(null);
  const folderCountsQuery = useFolderCounts(selectedAccountId ?? undefined);
  const [unreadOnly, setUnreadOnly] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [batchMode, setBatchMode] = useState(false);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [selectedMessageId, setSelectedMessageId] = useState<string | null>(null);
  const [mobilePane, setMobilePane] = useState<"list" | "reader">("list");
  const [syncError, setSyncError] = useState<string | null>(null);

  const [commandOpen, setCommandOpen] = useState(false);
  const [addAccountOpen, setAddAccountOpen] = useState(false);
  const [approvalsOpen, setApprovalsOpen] = useState(false);
  const [cleanupOpen, setCleanupOpen] = useState(false);
  const [cleanupSessionKey, setCleanupSessionKey] = useState(0);
  const [cleanupRequest, setCleanupRequest] = useState<CleanupPlanRequest | null>(
    null,
  );

  const openSettingsAt = useCallback(
    (tab: SettingsTab) => {
      if (onNavigateToSettings) {
        onNavigateToSettings(tab);
        return;
      }
      if (maybeRouter?.navigate) {
        void maybeRouter.navigate({
          to: "/settings",
          search: { tab },
        });
      }
    },
    [maybeRouter, onNavigateToSettings],
  );

  const openCleanupReview = useCallback((request: CleanupPlanRequest) => {
    setCleanupSessionKey((prev) => prev + 1);
    setCleanupRequest(request);
    setCleanupOpen(true);
  }, []);

  const openReviewCenter = useCallback(() => {
    setApprovalsOpen(true);
    void queryClient.invalidateQueries({
      queryKey: tuulikQueryKeys.pendingApprovals(),
    });
  }, [queryClient]);

  const debouncedSearchQuery = useDebouncedValue(searchQuery, 200);
  const trimmedSearch = searchQuery.trim();
  const trimmedDebouncedSearch = debouncedSearchQuery.trim();
  const isSearchActive = trimmedSearch.length > 0;

  const messagesQuery = useInfiniteMessages({
    accountId: selectedAccountId ?? undefined,
    categoryId: selectedCategoryId ?? undefined,
    folderRole: selectedFolder,
    unreadOnly: unreadOnly || undefined,
    limit: DEFAULT_MESSAGE_PAGE_SIZE,
  });

  const inlineSearchQuery = useSearchMessages(
    {
      query: trimmedDebouncedSearch,
      accountId: selectedAccountId ?? undefined,
      categoryId: selectedCategoryId ?? undefined,
      limit: 30,
    },
    trimmedDebouncedSearch.length > 0,
  );

  const markReadMutation = useMarkMessageRead();
  const syncMutation = useTriggerAccountSync();
  const executeCleanupMutation = useExecuteCleanup();
  const setStarredMutation = useSetMessageStarred();
  const restoreMessagesMutation = useRestoreMessages();
  const reportSpamMutation = useReportSpam();
  const markNotSpamMutation = useMarkNotSpam();

  const accounts = useMemo(() => accountsQuery.data ?? [], [accountsQuery.data]);
  const categories = useMemo(() => categoriesQuery.data ?? [], [categoriesQuery.data]);

  const categoriesById = useMemo(
    () => new Map(categories.map((item) => [item.id, item])),
    [categories],
  );

  const activeAccount = useMemo(
    () => accounts.find((item) => item.id === selectedAccountId) ?? null,
    [accounts, selectedAccountId],
  );

  const openTrashCleanup = useCallback(() => {
    const accountLabel = activeAccount
      ? `${activeAccount.displayName} · 垃圾箱`
      : "全账号垃圾箱";
    openCleanupReview({
      scope: "trash",
      accountId: selectedAccountId ?? null,
      action: "expunge",
      scopeLabel: accountLabel,
    });
  }, [activeAccount, openCleanupReview, selectedAccountId]);

  const activeCategory = useMemo(
    () => categories.find((item) => item.id === selectedCategoryId) ?? null,
    [categories, selectedCategoryId],
  );

  const pagedMessages = useMemo(() => {
    const pages = messagesQuery.data?.pages ?? [];
    const seen = new Set<string>();
    const flattened: MessageSummary[] = [];
    for (const page of pages) {
      for (const item of page.items) {
        if (!seen.has(item.id)) {
          seen.add(item.id);
          flattened.push(item);
        }
      }
    }
    return flattened;
  }, [messagesQuery.data]);

  const pagedMessagesById = useMemo(
    () => new Map(pagedMessages.map((item) => [item.id, item])),
    [pagedMessages],
  );

  const visibleMessages = useMemo<MessageSummary[]>(() => {
    if (!isSearchActive) {
      return pagedMessages;
    }
    if (trimmedSearch !== trimmedDebouncedSearch) {
      const lowered = trimmedSearch.toLowerCase();
      return pagedMessages.filter((msg) => {
        if (unreadOnly && msg.isRead) {
          return false;
        }
        const haystack = `${msg.fromName} ${msg.fromEmail} ${msg.subject} ${msg.snippet}`.toLowerCase();
        return haystack.includes(lowered);
      });
    }
    const hits = inlineSearchQuery.data ?? [];
    return hits
      .filter((hit) => (!unreadOnly ? true : !hit.isRead))
      .map((hit) => {
        const cached = pagedMessagesById.get(hit.id);
        return {
          ...hit,
          folderRole: cached?.folderRole ?? "inbox",
          isStarred: cached?.isStarred ?? false,
          hasAttachments: cached?.hasAttachments ?? false,
        };
      });
  }, [
    inlineSearchQuery.data,
    isSearchActive,
    pagedMessages,
    pagedMessagesById,
    trimmedDebouncedSearch,
    trimmedSearch,
    unreadOnly,
  ]);

  const totalCount = isSearchActive
    ? visibleMessages.length
    : (messagesQuery.data?.pages[0]?.total ?? pagedMessages.length);

  // Enforce "what you see is what you act on": hidden messages are never retained in batch selection.
  const visibleSelectedIds = useMemo(() => {
    if (selectedIds.size === 0) {
      return selectedIds;
    }
    const visibleIdSet = new Set(visibleMessages.map((msg) => msg.id));
    const pruned = new Set<string>();
    for (const id of selectedIds) {
      if (visibleIdSet.has(id)) {
        pruned.add(id);
      }
    }
    return pruned;
  }, [selectedIds, visibleMessages]);

  const activeMessageId = useMemo(() => {
    if (selectedMessageId) {
      return selectedMessageId;
    }
    return visibleMessages[0]?.id ?? null;
  }, [selectedMessageId, visibleMessages]);

  const clearSelection = useCallback(() => {
    setSelectedIds((prev) => (prev.size === 0 ? prev : new Set()));
  }, []);

  const clearAffectedSelection = useCallback(
    (appliedMessageIds: string[]) => {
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
      if (selectedMessageId && appliedSet.has(selectedMessageId)) {
        setSelectedMessageId(null);
      }
      if (isMobile && activeMessageId && appliedSet.has(activeMessageId)) {
        setMobilePane("list");
      }
    },
    [activeMessageId, isMobile, selectedMessageId],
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

  const applyBatchResult = useCallback(
    (
      messageIds: string[],
      result: Pick<BatchMessageMutationResult, "errors">,
      options: {
        errorTitle: string;
        successTitle: (count: number) => string;
        undoErrorTitle: string;
        onUndo: (appliedIds: string[]) => Promise<void>;
      },
    ) => {
      const failedIds = new Set(result.errors.map((err) => err.messageId));
      const appliedIds = messageIds.filter((id) => !failedIds.has(id));
      if (appliedIds.length > 0) {
        clearAffectedSelection(appliedIds);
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
      if (messageIds.length === 0) {
        return;
      }
      try {
        const result = await executeCleanupMutation.mutateAsync({
          action: "archive",
          messageIds,
        });
        applyBatchResult(messageIds, result, {
          errorTitle: "部分邮件归档失败",
          successTitle: (count) => `已归档 ${count} 封邮件`,
          undoErrorTitle: "撤销归档失败",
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
    [applyBatchResult, executeCleanupMutation, restoreMessagesMutation],
  );

  const handleTrashMessages = useCallback(
    async (messageIds: string[]) => {
      if (messageIds.length === 0) {
        return;
      }
      const restoreTarget: "inbox" | "archive" | "spam" =
        selectedFolder === "archive"
          ? "archive"
          : selectedFolder === "spam"
            ? "spam"
            : "inbox";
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
            await restoreMessagesMutation.mutateAsync({
              messageIds: appliedIds,
              targetFolder: restoreTarget,
            });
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
    [applyBatchResult, markNotSpamMutation, reportSpamMutation],
  );

  const handleRestoreMessages = useCallback(
    async (messageIds: string[], fromFolder: FolderFilterRole) => {
      if (messageIds.length === 0) {
        return;
      }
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
    [applyBatchResult, executeCleanupMutation, restoreMessagesMutation],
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

  const handleSelectUnifiedInbox = useCallback(() => {
    setSelectedFolder("inbox");
    setSelectedAccountId(null);
    setSelectedCategoryId(null);
    setSelectedMessageId(null);
    clearSelection();
    setMobilePane("list");
  }, [clearSelection]);

  const handleSelectFolder = useCallback(
    (folder: FolderFilterRole) => {
      setSelectedFolder(folder);
      setSelectedCategoryId(null);
      setSelectedMessageId(null);
      clearSelection();
      setMobilePane("list");
    },
    [clearSelection],
  );

  const handleSelectAccount = useCallback(
    (accountId: string) => {
      setSelectedAccountId(accountId);
      setSelectedCategoryId(null);
      setSelectedMessageId(null);
      clearSelection();
      setMobilePane("list");
    },
    [clearSelection],
  );

  const handleSelectCategory = useCallback(
    (categoryId: string) => {
      setSelectedFolder("inbox");
      setSelectedCategoryId(categoryId);
      setSelectedMessageId(null);
      clearSelection();
      setMobilePane("list");
    },
    [clearSelection],
  );

  const handleToggleUnreadOnly = useCallback(
    (next: boolean) => {
      setUnreadOnly(next);
      setSelectedMessageId(null);
      clearSelection();
    },
    [clearSelection],
  );

  const handleSearchChange = useCallback((nextQuery: string) => {
    setSearchQuery(nextQuery);
    setSelectedMessageId(null);
    setSelectedIds((prev) => (prev.size === 0 ? prev : new Set()));
  }, []);

  const handleClearFilters = useCallback(() => {
    setSelectedFolder("inbox");
    setSelectedAccountId(null);
    setSelectedCategoryId(null);
    setUnreadOnly(false);
    setSearchQuery("");
    setSelectedMessageId(null);
    clearSelection();
  }, [clearSelection]);

  const handleToggleBatchMode = useCallback(() => {
    setBatchMode((prev) => {
      if (prev) {
        setSelectedIds(new Set());
      }
      return !prev;
    });
  }, []);

  const handleToggleMessageSelection = useCallback(
    (messageId: string, checked: boolean) => {
      setSelectedIds((prev) => {
        const next = new Set(prev);
        if (checked) {
          next.add(messageId);
        } else {
          next.delete(messageId);
        }
        return next;
      });
    },
    [],
  );

  const handleToggleSelectAllVisible = useCallback(
    (checked: boolean) => {
      if (checked) {
        setSelectedIds(new Set(visibleMessages.map((msg) => msg.id)));
      } else {
        setSelectedIds(new Set());
      }
    },
    [visibleMessages],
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
      const results = await Promise.allSettled(
        messageIds.map((messageId) =>
          markReadMutation.mutateAsync({ messageId, isRead: nextIsRead }),
        ),
      );
      const succeededIds = messageIds.filter(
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
      if (succeededIds.length < messageIds.length) {
        toast.add({
          type: "error",
          title: "部分邮件状态更新失败",
          description: "无法更新部分邮件的已读状态，请稍后重试。",
        });
      }
    },
    [markReadMutation, showUndoToast],
  );

  const shortcutTargetIds = useMemo(() => {
    if (visibleSelectedIds.size > 0) {
      return Array.from(visibleSelectedIds);
    }
    return activeMessageId ? [activeMessageId] : [];
  }, [activeMessageId, visibleSelectedIds]);

  useGmailShortcuts({
    targetMessageIds: shortcutTargetIds,
    activeFolder: selectedFolder,
    disabled: commandOpen || addAccountOpen || approvalsOpen || cleanupOpen,
    onArchive: (ids) => {
      void handleArchiveMessages(ids);
    },
    onTrash: (ids) => {
      void handleTrashMessages(ids);
    },
    onReportSpam: (ids) => {
      void handleReportSpam(ids);
    },
    onToggleStar: (ids) => {
      const visibleById = new Map(
        visibleMessages.map((item) => [item.id, item]),
      );
      const shouldStar = ids.some(
        (id) => !(visibleById.get(id)?.isStarred ?? false),
      );
      void handleToggleStar(ids, shouldStar);
    },
    onMarkRead: (ids) => {
      void handleBatchMarkRead(ids, true);
    },
    onMarkUnread: (ids) => {
      void handleBatchMarkRead(ids, false);
    },
  });

  const handleSelectMessage = useCallback(
    (message: MessageSummary) => {
      setSelectedMessageId(message.id);
      if (isMobile) {
        setMobilePane("reader");
      }
      if (!message.isRead) {
        handleToggleMessageRead(message.id, true);
      }
    },
    [handleToggleMessageRead, isMobile],
  );

  const handleSelectSearchHit = useCallback(
    (hit: MessageSearchHit) => {
      if (selectedAccountId && selectedAccountId !== hit.accountId) {
        setSelectedAccountId(null);
      }
      if (selectedCategoryId && selectedCategoryId !== hit.categoryId) {
        setSelectedCategoryId(null);
      }
      if (unreadOnly && hit.isRead) {
        setUnreadOnly(false);
      }
      setSearchQuery("");
      clearSelection();
      setSelectedMessageId(hit.id);
      if (isMobile) {
        setMobilePane("reader");
      }
      if (!hit.isRead) {
        handleToggleMessageRead(hit.id, true);
      }
    },
    [
      clearSelection,
      handleToggleMessageRead,
      isMobile,
      selectedAccountId,
      selectedCategoryId,
      unreadOnly,
    ],
  );

  const handleTriggerSync = useCallback(() => {
    setSyncError(null);
    syncMutation.mutate(
      selectedAccountId ? { accountId: selectedAccountId } : {},
      {
        onSuccess: (result) => {
          if (result.errors.length > 0) {
            const firstErr = sanitizeCredentialError(
              result.errors[0]?.message,
              undefined,
              "部分账号同步失败",
            );
            setSyncError(firstErr);
            toast.add({
              type: "warning",
              title: `同步完成（${result.errors.length} 个账号存在异常）`,
              description: firstErr,
            });
            return;
          }
          setSyncError(null);
          toast.add({
            type: "success",
            title: "邮件同步完成",
            description: `已同步 ${result.syncedAccounts} 个账号，新拉取 ${result.fetchedMessages} 封邮件。`,
          });
        },
        onError: (error) => {
          const message = sanitizeCredentialError(
            error,
            undefined,
            "邮件同步失败，请检查守护进程或网络状态后重试。",
          );
          setSyncError(message);
          toast.add({
            type: "error",
            title: "邮件同步失败",
            description: message,
          });
        },
      },
    );
  }, [selectedAccountId, syncMutation]);

  const handleLoadMore = useCallback(() => {
    if (messagesQuery.hasNextPage && !messagesQuery.isFetchingNextPage) {
      void messagesQuery.fetchNextPage();
    }
  }, [messagesQuery]);

  const handleRetryAll = useCallback(() => {
    setSyncError(null);
    void queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.all });
  }, [queryClient]);

  const listLoading =
    accountsQuery.isLoading ||
    categoriesQuery.isLoading ||
    (!isSearchActive && messagesQuery.isLoading) ||
    (isSearchActive && inlineSearchQuery.isPending);
  const listError: unknown =
    accountsQuery.error ??
    categoriesQuery.error ??
    (isSearchActive ? inlineSearchQuery.error : messagesQuery.error) ??
    null;

  const isInlineSearching =
    isSearchActive &&
    (trimmedSearch !== trimmedDebouncedSearch ||
      inlineSearchQuery.isPending ||
      inlineSearchQuery.isFetching);

  const messageListPane = (
    <MessageListPane
      messages={visibleMessages}
      totalCount={totalCount}
      hasMore={!isSearchActive && Boolean(messagesQuery.hasNextPage)}
      isFetchingNextPage={messagesQuery.isFetchingNextPage}
      selectedMessageId={activeMessageId}
      activeFolder={selectedFolder}
      activeAccount={activeAccount}
      activeCategory={activeCategory}
      unreadOnly={unreadOnly}
      categoriesById={categoriesById}
      searchQuery={searchQuery}
      isSearching={isInlineSearching}
      batchMode={batchMode}
      selectedIds={visibleSelectedIds}
      isLoading={listLoading}
      isSyncing={syncMutation.isPending}
      error={listError}
      syncError={syncError}
      onSearchChange={handleSearchChange}
      onToggleUnreadOnly={handleToggleUnreadOnly}
      onSelectMessage={handleSelectMessage}
      onToggleMessageRead={handleToggleMessageRead}
      onToggleStar={(ids, nextStarred) => {
        void handleToggleStar(ids, nextStarred);
      }}
      onArchiveMessages={(ids) => {
        void handleArchiveMessages(ids);
      }}
      onTrashMessages={(ids) => {
        void handleTrashMessages(ids);
      }}
      onReportSpam={(ids) => {
        void handleReportSpam(ids);
      }}
      onRestoreMessages={(ids, fromFolder) => {
        void handleRestoreMessages(ids, fromFolder);
      }}
      onMarkNotSpam={(ids) => {
        void handleMarkNotSpam(ids);
      }}
      onBatchMarkRead={(ids, nextIsRead) => {
        void handleBatchMarkRead(ids, nextIsRead);
      }}
      onLoadMore={handleLoadMore}
      onSync={handleTriggerSync}
      onToggleBatchMode={handleToggleBatchMode}
      onToggleMessageSelection={handleToggleMessageSelection}
      onToggleSelectAllVisible={handleToggleSelectAllVisible}
      onClearFilters={handleClearFilters}
      onRetry={handleRetryAll}
      onOpenApprovals={openReviewCenter}
      onOpenAddAccount={() => setAddAccountOpen(true)}
      onRequestCleanup={openCleanupReview}
    />
  );

  return (
    <div className="flex h-svh w-full flex-col overflow-hidden bg-background text-foreground">
      <SidebarProvider
        className="min-h-0 flex-1 overflow-hidden"
        style={{ "--sidebar-width": "16.5rem" } as CSSProperties}
      >
        <SidebarNav
          accounts={accountsQuery.data}
          accountsLoading={accountsQuery.isLoading}
          accountsError={accountsQuery.error}
          categories={categoriesQuery.data}
          categoriesLoading={categoriesQuery.isLoading}
          categoriesError={categoriesQuery.error}
          daemonStatus={daemonQuery.data}
          aiRoutingStatus={aiRoutingQuery.data}
          selectedAccountId={selectedAccountId}
          selectedCategoryId={selectedCategoryId}
          selectedFolder={selectedFolder}
          folderCounts={folderCountsQuery.data}
          onSelectUnifiedInbox={handleSelectUnifiedInbox}
          onSelectFolder={handleSelectFolder}
          onSelectAccount={handleSelectAccount}
          onSelectCategory={handleSelectCategory}
          onOpenCommandPalette={() => setCommandOpen(true)}
          onOpenAddAccount={() => setAddAccountOpen(true)}
          onOpenApprovals={openReviewCenter}
          onOpenTrashCleanup={openTrashCleanup}
          onOpenAiRouting={() => openSettingsAt("ai")}
          onOpenRules={() => openSettingsAt("rules")}
          onOpenNotifications={() => openSettingsAt("notifications")}
          onOpenSettings={() => openSettingsAt("general")}
          onRetryLoad={handleRetryAll}
        />

        <SidebarInset className="min-h-0 min-w-0 flex-1 overflow-hidden">
          {isMobile ? (
            <div className="h-full min-h-0 w-full overflow-hidden">
              {mobilePane === "reader" && activeMessageId ? (
                <ReadingPane
                  messageId={activeMessageId}
                  categoriesById={categoriesById}
                  activeFolder={selectedFolder}
                  onToggleRead={handleToggleMessageRead}
                  onToggleStar={(id, nextStarred) => {
                    void handleToggleStar([id], nextStarred);
                  }}
                  onArchiveMessage={(id) => {
                    void handleArchiveMessages([id]);
                  }}
                  onTrashMessage={(id) => {
                    void handleTrashMessages([id]);
                  }}
                  onReportSpam={(id) => {
                    void handleReportSpam([id]);
                  }}
                  onRestoreMessage={(id, fromFolder) => {
                    void handleRestoreMessages([id], fromFolder);
                  }}
                  onMarkNotSpam={(id) => {
                    void handleMarkNotSpam([id]);
                  }}
                  onRequestCleanup={openCleanupReview}
                  showBackButton
                  onBackToList={() => setMobilePane("list")}
                />
              ) : (
                messageListPane
              )}
            </div>
          ) : (
            <ResizablePanelGroup
              orientation="horizontal"
              className="h-full min-h-0 w-full"
            >
              <ResizablePanel defaultSize="38%" minSize="26%" maxSize="55%">
                {messageListPane}
              </ResizablePanel>

              <ResizableHandle withHandle />

              <ResizablePanel defaultSize="62%" minSize="38%">
                <ReadingPane
                  messageId={activeMessageId}
                  categoriesById={categoriesById}
                  activeFolder={selectedFolder}
                  onToggleRead={handleToggleMessageRead}
                  onToggleStar={(id, nextStarred) => {
                    void handleToggleStar([id], nextStarred);
                  }}
                  onArchiveMessage={(id) => {
                    void handleArchiveMessages([id]);
                  }}
                  onTrashMessage={(id) => {
                    void handleTrashMessages([id]);
                  }}
                  onReportSpam={(id) => {
                    void handleReportSpam([id]);
                  }}
                  onRestoreMessage={(id, fromFolder) => {
                    void handleRestoreMessages([id], fromFolder);
                  }}
                  onMarkNotSpam={(id) => {
                    void handleMarkNotSpam([id]);
                  }}
                  onRequestCleanup={openCleanupReview}
                />
              </ResizablePanel>
            </ResizablePanelGroup>
          )}
        </SidebarInset>
      </SidebarProvider>

      <StatusBar
        transportMode={transport.mode}
        daemonStatus={daemonQuery.data}
        daemonLoading={daemonQuery.isLoading}
        daemonError={daemonQuery.error}
        aiRoutingStatus={aiRoutingQuery.data}
        aiLoading={aiRoutingQuery.isLoading}
        aiError={aiRoutingQuery.error}
        onOpenApprovals={openReviewCenter}
        onOpenAiRouting={() => openSettingsAt("ai")}
      />

      <CleanupReviewDialog
        open={cleanupOpen}
        sessionKey={cleanupSessionKey}
        request={cleanupRequest}
        onOpenChange={setCleanupOpen}
        onOpenReviewCenter={openReviewCenter}
        onCleanupApplied={handleCleanupApplied}
      />

      <ApprovalsSheet
        open={approvalsOpen}
        onOpenChange={setApprovalsOpen}
        proposals={approvalsQuery.data}
        isLoading={approvalsQuery.isLoading}
        error={approvalsQuery.error}
        onRetry={() => {
          void approvalsQuery.refetch();
        }}
      />

      <AddAccountDialog
        open={addAccountOpen}
        onOpenChange={setAddAccountOpen}
      />

      <CommandPalette
        open={commandOpen}
        onOpenChange={setCommandOpen}
        accounts={accounts}
        categories={categories}
        pendingApprovalCount={daemonQuery.data?.pendingApprovalCount ?? 0}
        batchMode={batchMode}
        onSelectUnifiedInbox={handleSelectUnifiedInbox}
        onSelectAccount={handleSelectAccount}
        onSelectCategory={handleSelectCategory}
        onSelectSearchHit={handleSelectSearchHit}
        onOpenAddAccount={() => setAddAccountOpen(true)}
        onTriggerSync={handleTriggerSync}
        onOpenApprovals={openReviewCenter}
        onOpenTrashCleanup={openTrashCleanup}
        onOpenAiRouting={() => openSettingsAt("ai")}
        onOpenAnalytics={() => openSettingsAt("analytics")}
        onOpenNotifications={() => openSettingsAt("notifications")}
        onOpenRules={() => openSettingsAt("rules")}
        onOpenSettings={() => openSettingsAt("credentials")}
        onToggleBatchMode={handleToggleBatchMode}
      />
    </div>
  );
}
