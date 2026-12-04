import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent as ReactKeyboardEvent,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { useQueryClient } from "@tanstack/react-query";
import { useRouter } from "@tanstack/react-router";
import type { SettingsTab } from "@/components/settings/settings-tabs";
import { SidebarInset, SidebarProvider } from "@/components/ui/sidebar";
import { toast } from "@/components/ui/toast";
import { useNotificationNavigation } from "@/contexts/notification-navigation-context";
import { useDebouncedValue } from "@/hooks/use-debounced-value";
import { useIsMobile } from "@/hooks/use-mobile";
import { cn } from "@/lib/utils";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import {
  DEFAULT_MESSAGE_PAGE_SIZE,
  useInfiniteMessages,
  useMessageDetail,
  useSearchMessages,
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
import {
  isTauriRuntime,
  type FolderFilterRole,
  type MessageSearchHit,
  type MessageSummary,
  type NotificationNavigationEvent,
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
import type { BreezePullRefreshResult } from "./use-breeze-pull-refresh";
import { useGmailShortcuts } from "./use-gmail-shortcuts";
import { useWorkbenchMessageActions } from "./use-workbench-message-actions";
import {
  MESSAGE_LIST_DEFAULT_WIDTH_PX,
  MESSAGE_LIST_MIN_WIDTH_PX,
  clampMessageListWidth,
  getMaxMessageListWidth,
  readStoredMessageListWidth,
  saveStoredMessageListWidth,
} from "./workbench-split-layout";

export interface TuulikWorkbenchProps {
  onNavigateToSettings?: (tab: SettingsTab) => void;
}

const NOTIFICATION_PERMISSION_GUIDE_KEY = "tuulik.notificationPermissionGuideSeen";

function resolveNotificationFolder(
  role: string | null | undefined,
): FolderFilterRole {
  switch (role) {
    case "inbox":
    case "starred":
    case "archive":
    case "spam":
    case "trash":
    case "all":
      return role;
    default:
      return "inbox";
  }
}

export function TuulikWorkbench({
  onNavigateToSettings,
}: TuulikWorkbenchProps = {}) {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  const isMobile = useIsMobile();
  const { peekPendingNavigation, subscribeNavigation } =
    useNotificationNavigation();
  const [initialNav] = useState<NotificationNavigationEvent | null>(() =>
    peekPendingNavigation(),
  );
  const maybeRouter = useRouter({ warn: false }) as
    | ReturnType<typeof useRouter>
    | undefined;

  const daemonQuery = useDaemonStatus();
  const accountsQuery = useAccounts();
  const categoriesQuery = useCategories();
  const approvalsQuery = usePendingApprovals();
  const aiRoutingQuery = useAiRoutingStatus();

  const [selectedFolder, setSelectedFolder] = useState<FolderFilterRole>(() =>
    initialNav ? resolveNotificationFolder(initialNav.target.folderRole) : "inbox",
  );
  const [selectedAccountId, setSelectedAccountId] = useState<string | null>(() =>
    initialNav ? (initialNav.target.accountId ?? null) : null,
  );
  const [selectedCategoryId, setSelectedCategoryId] = useState<string | null>(() =>
    initialNav &&
    initialNav.target.kind === "digest" &&
    !initialNav.target.messageId
      ? (initialNav.target.categoryId ?? null)
      : null,
  );
  const folderCountsQuery = useFolderCounts(selectedAccountId ?? undefined);
  const [unreadOnly, setUnreadOnly] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [batchMode, setBatchMode] = useState(false);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [selectedMessageId, setSelectedMessageId] = useState<string | null>(() =>
    initialNav ? (initialNav.target.messageId ?? null) : null,
  );
  const [deepLinkMessageId, setDeepLinkMessageId] = useState<string | null>(() =>
    initialNav ? (initialNav.target.messageId ?? null) : null,
  );
  const [mobilePane, setMobilePane] = useState<"list" | "reader">(() =>
    initialNav?.target.messageId ? "reader" : "list",
  );
  const [syncError, setSyncError] = useState<string | null>(null);
  const notifiedMissingDeepLinkRef = useRef<string | null>(null);

  const [commandOpen, setCommandOpen] = useState(false);
  const [addAccountOpen, setAddAccountOpen] = useState(false);
  const [approvalsOpen, setApprovalsOpen] = useState(false);
  const [cleanupOpen, setCleanupOpen] = useState(false);
  const [cleanupSessionKey, setCleanupSessionKey] = useState(0);
  const [cleanupRequest, setCleanupRequest] = useState<CleanupPlanRequest | null>(
    null,
  );
  const splitContainerRef = useRef<HTMLDivElement | null>(null);
  const [splitContainerWidthPx, setSplitContainerWidthPx] = useState(0);
  const [preferredListWidthPx, setPreferredListWidthPx] = useState<number>(() =>
    readStoredMessageListWidth(),
  );
  const [isDraggingSplit, setIsDraggingSplit] = useState(false);
  const splitDragCleanupRef = useRef<(() => void) | null>(null);

  const effectiveListWidthPx = clampMessageListWidth(
    preferredListWidthPx,
    splitContainerWidthPx,
  );
  const maxListWidthPx = getMaxMessageListWidth(splitContainerWidthPx);

  useEffect(() => {
    const el = splitContainerRef.current;
    if (!el || isMobile) {
      return;
    }
    const updateWidth = (width: number) => {
      if (width > 0) {
        setSplitContainerWidthPx(Math.round(width));
      }
    };
    updateWidth(el.clientWidth || el.getBoundingClientRect().width);
    if (typeof ResizeObserver === "undefined") {
      return;
    }
    const observer = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (!entry) {
        return;
      }
      updateWidth(entry.contentRect.width);
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [isMobile]);

  useEffect(() => {
    return () => {
      splitDragCleanupRef.current?.();
    };
  }, []);

  const handleSplitPointerDown = useCallback(
    (event: ReactPointerEvent<HTMLDivElement>) => {
      if (event.button !== 0) {
        return;
      }
      event.preventDefault();
      splitDragCleanupRef.current?.();

      const startX = event.clientX;
      const startWidth = effectiveListWidthPx;
      const containerWidth =
        splitContainerRef.current?.clientWidth ||
        splitContainerRef.current?.getBoundingClientRect().width ||
        splitContainerWidthPx;
      let latestWidth = startWidth;

      const prevUserSelect = document.body.style.userSelect;
      const prevCursor = document.body.style.cursor;
      document.body.style.userSelect = "none";
      document.body.style.cursor = "col-resize";
      setIsDraggingSplit(true);

      const onPointerMove = (moveEvent: PointerEvent) => {
        const nextWidth = clampMessageListWidth(
          startWidth + (moveEvent.clientX - startX),
          containerWidth,
        );
        latestWidth = nextWidth;
        setPreferredListWidthPx(nextWidth);
      };

      const finishDrag = () => {
        cleanup();
        saveStoredMessageListWidth(latestWidth);
      };

      const cleanup = () => {
        window.removeEventListener("pointermove", onPointerMove);
        window.removeEventListener("pointerup", finishDrag);
        window.removeEventListener("pointercancel", finishDrag);
        document.body.style.userSelect = prevUserSelect;
        document.body.style.cursor = prevCursor;
        setIsDraggingSplit(false);
        splitDragCleanupRef.current = null;
      };

      splitDragCleanupRef.current = cleanup;
      window.addEventListener("pointermove", onPointerMove);
      window.addEventListener("pointerup", finishDrag);
      window.addEventListener("pointercancel", finishDrag);
    },
    [effectiveListWidthPx, splitContainerWidthPx],
  );

  const handleSplitKeyDown = useCallback(
    (event: ReactKeyboardEvent<HTMLDivElement>) => {
      const step = event.shiftKey ? 48 : 16;
      let nextWidth: number | null = null;
      if (event.key === "ArrowLeft") {
        nextWidth = clampMessageListWidth(
          effectiveListWidthPx - step,
          splitContainerWidthPx,
        );
      } else if (event.key === "ArrowRight") {
        nextWidth = clampMessageListWidth(
          effectiveListWidthPx + step,
          splitContainerWidthPx,
        );
      } else if (event.key === "Home") {
        nextWidth = MESSAGE_LIST_MIN_WIDTH_PX;
      } else if (event.key === "End") {
        nextWidth = maxListWidthPx;
      }
      if (nextWidth !== null) {
        event.preventDefault();
        setPreferredListWidthPx(nextWidth);
        saveStoredMessageListWidth(nextWidth);
      }
    },
    [effectiveListWidthPx, maxListWidthPx, splitContainerWidthPx],
  );

  const handleSplitDoubleClick = useCallback(() => {
    const resetWidth = clampMessageListWidth(
      MESSAGE_LIST_DEFAULT_WIDTH_PX,
      splitContainerWidthPx,
    );
    setPreferredListWidthPx(resetWidth);
    saveStoredMessageListWidth(resetWidth);
  }, [splitContainerWidthPx]);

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

  const syncMutation = useTriggerAccountSync();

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
        const haystack = `${msg.fromName ?? ""} ${msg.fromEmail} ${msg.subject} ${msg.snippet}`.toLowerCase();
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

  const applyNotificationNavigation = useCallback(
    (event: NotificationNavigationEvent) => {
      const { target } = event;
      setSelectedFolder(resolveNotificationFolder(target.folderRole));
      setSelectedAccountId(target.accountId ?? null);
      setSelectedCategoryId(
        target.kind === "digest" && !target.messageId
          ? (target.categoryId ?? null)
          : null,
      );
      setUnreadOnly(false);
      setSearchQuery("");
      setBatchMode(false);
      clearSelection();
      setSelectedMessageId(target.messageId ?? null);
      setDeepLinkMessageId(target.messageId ?? null);
      if (isMobile && target.messageId) {
        setMobilePane("reader");
      } else if (!target.messageId) {
        setMobilePane("list");
      }
    },
    [clearSelection, isMobile],
  );

  useEffect(() => {
    return subscribeNavigation(applyNotificationNavigation);
  }, [applyNotificationNavigation, subscribeNavigation]);

  const deepLinkDetailQuery = useMessageDetail(deepLinkMessageId);

  useEffect(() => {
    if (!deepLinkMessageId) {
      return;
    }
    if (deepLinkDetailQuery.isSuccess) {
      queueMicrotask(() => {
        setDeepLinkMessageId((prev) => (prev === deepLinkMessageId ? null : prev));
      });
      return;
    }
    if (
      deepLinkDetailQuery.isError &&
      !deepLinkDetailQuery.isFetching &&
      notifiedMissingDeepLinkRef.current !== deepLinkMessageId
    ) {
      notifiedMissingDeepLinkRef.current = deepLinkMessageId;
      toast.add({
        type: "warning",
        title: "通知对应的邮件已不存在",
        description: "该邮件可能已被移动或彻底删除，已为您打开目标邮箱列表。",
      });
      const missingId = deepLinkMessageId;
      queueMicrotask(() => {
        setDeepLinkMessageId((prev) => (prev === missingId ? null : prev));
        setSelectedMessageId((prev) => (prev === missingId ? null : prev));
      });
    }
  }, [
    deepLinkDetailQuery.isError,
    deepLinkDetailQuery.isFetching,
    deepLinkDetailQuery.isSuccess,
    deepLinkMessageId,
  ]);

  useEffect(() => {
    if (transport.mode !== "tauri" && !isTauriRuntime()) {
      return;
    }
    try {
      if (window.localStorage.getItem(NOTIFICATION_PERMISSION_GUIDE_KEY) === "1") {
        return;
      }
    } catch {
      return;
    }

    let cancelled = false;
    void transport
      .getOsNotificationPermissionStatus()
      .then(async (status) => {
        if (cancelled || status === "unsupported") {
          return;
        }
        try {
          window.localStorage.setItem(NOTIFICATION_PERMISSION_GUIDE_KEY, "1");
        } catch {
          // Ignore storage write errors.
        }
        if (status === "notDetermined") {
          const next = await transport.requestOsNotificationPermission();
          if (!cancelled && next === "denied") {
            toast.add({
              type: "info",
              title: "系统通知权限未开启",
              description:
                "如需在收到邮件时弹出并点击直达邮件，可在「系统设置 → 通知 → Tuulik」中开启允许通知。",
            });
          }
        } else if (status === "denied") {
          toast.add({
            type: "info",
            title: "系统通知权限未开启",
            description:
              "可前往「系统设置 → 通知 → Tuulik」允许通知，点击桌面通知即可直达对应邮件。",
          });
        }
      })
      .catch(() => {
        // Ignore transient permission query failures.
      });

    return () => {
      cancelled = true;
    };
  }, [transport]);

  const {
    handleCleanupApplied,
    handleArchiveMessages,
    handleTrashMessages,
    handleReportSpam,
    handleMarkNotSpam,
    handleRestoreMessages,
    handleToggleStar,
    handleToggleMessageRead,
    handleBatchMarkRead,
  } = useWorkbenchMessageActions({
    selectedFolder,
    visibleMessages,
    selectedMessageId,
    activeMessageId,
    isMobile,
    setSelectedIds,
    setSelectedMessageId,
    setMobilePane,
  });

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

  const handleTriggerSync = useCallback(async (): Promise<BreezePullRefreshResult> => {
    setSyncError(null);
    try {
      const result = await syncMutation.mutateAsync(
        selectedAccountId ? { accountId: selectedAccountId } : {},
      );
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
        return {
          ok: result.fetchedMessages > 0,
          fetchedCount: result.fetchedMessages,
        };
      }
      setSyncError(null);
      toast.add({
        type: "success",
        title: "邮件同步完成",
        description: `已同步 ${result.syncedAccounts} 个账号，新拉取 ${result.fetchedMessages} 封邮件。`,
      });
      return { ok: true, fetchedCount: result.fetchedMessages };
    } catch (error) {
      const message = sanitizeCredentialError(
        error,
        undefined,
        "邮件同步失败，请检查网络连接后重试。",
      );
      setSyncError(message);
      toast.add({
        type: "error",
        title: "邮件同步失败",
        description: message,
      });
      return { ok: false };
    }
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
  const nextPageError: unknown =
    !isSearchActive && messagesQuery.isFetchNextPageError
      ? messagesQuery.error
      : null;
  const listPageError: unknown =
    !isSearchActive && !messagesQuery.isFetchNextPageError
      ? messagesQuery.error
      : null;
  const listError: unknown =
    accountsQuery.error ??
    categoriesQuery.error ??
    (isSearchActive ? inlineSearchQuery.error : listPageError) ??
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
      nextPageError={nextPageError}
      syncError={syncError}
      onSearchChange={handleSearchChange}
      onToggleUnreadOnly={handleToggleUnreadOnly}
      onSelectMessage={handleSelectMessage}
      onToggleMessageRead={handleToggleMessageRead}
      onToggleStar={handleToggleStar}
      onArchiveMessages={handleArchiveMessages}
      onTrashMessages={handleTrashMessages}
      onReportSpam={handleReportSpam}
      onRestoreMessages={handleRestoreMessages}
      onMarkNotSpam={handleMarkNotSpam}
      onBatchMarkRead={handleBatchMarkRead}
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
            <div
              ref={splitContainerRef}
              data-testid="workbench-split-layout"
              className="flex h-full min-h-0 w-full overflow-hidden"
            >
              <div
                data-testid="message-list-column"
                style={{ width: `${effectiveListWidthPx}px` }}
                className="h-full min-h-0 shrink-0 overflow-hidden"
              >
                {messageListPane}
              </div>

              <div
                role="separator"
                tabIndex={0}
                aria-orientation="vertical"
                aria-label="调整邮件列表宽度"
                aria-valuemin={MESSAGE_LIST_MIN_WIDTH_PX}
                aria-valuemax={maxListWidthPx}
                aria-valuenow={effectiveListWidthPx}
                data-testid="workbench-split-handle"
                onPointerDown={handleSplitPointerDown}
                onKeyDown={handleSplitKeyDown}
                onDoubleClick={handleSplitDoubleClick}
                className={cn(
                  "relative flex w-px shrink-0 cursor-col-resize items-center justify-center bg-border select-none transition-colors",
                  "after:absolute after:inset-y-0 after:left-1/2 after:w-2 after:-translate-x-1/2",
                  "hover:bg-foreground/30 focus-visible:bg-ring focus-visible:ring-1 focus-visible:ring-ring focus-visible:outline-none",
                  isDraggingSplit && "bg-foreground/40",
                )}
              >
                <div
                  aria-hidden="true"
                  className="z-10 flex h-6 w-1 shrink-0 rounded-lg bg-border"
                />
              </div>

              <div
                data-testid="reading-pane-column"
                className="h-full min-h-0 min-w-0 flex-1 overflow-hidden"
              >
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
              </div>
            </div>
          )}
        </SidebarInset>
      </SidebarProvider>

      <StatusBar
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
