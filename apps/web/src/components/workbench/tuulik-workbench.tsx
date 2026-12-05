import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
} from "react";
import { useQueryClient } from "@tanstack/react-query";
import { useRouter } from "@tanstack/react-router";
import { XIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { SettingsTab } from "@/components/settings/settings-tabs";
import { Button } from "@/components/ui/button";
import { SidebarInset, SidebarProvider } from "@/components/ui/sidebar";
import { toast } from "@/components/ui/toast";
import { useNotificationNavigation } from "@/contexts/notification-navigation-context";
import { useDebouncedValue } from "@/hooks/use-debounced-value";
import { useIsMobile } from "@/hooks/use-mobile";
import { formatUserFacingSyncError } from "@/lib/format";
import { cn } from "@/lib/utils";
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
  useDigestBatchMessages,
  useFolderCounts,
  useFolderSyncStates,
  usePendingApprovals,
} from "@/services/queries/workbench";
import {
  isTauriRuntime,
  type DigestBatchMessageDto,
  type FolderFilterRole,
  type MessageSearchHit,
  type MessageSummary,
  type NotificationNavigationEvent,
  type NotificationTarget,
  type SyncFolderRole,
  type TriggerAccountSyncInput,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import { AddAccountDialog } from "./add-account-dialog";
import { ApprovalsSheet } from "./approvals-sheet";
import {
  CleanupReviewDialog,
  type CleanupPlanRequest,
} from "./cleanup-review-dialog";
import { CommandPalette } from "./command-palette";
import { DigestBatchSheet } from "./digest-batch-sheet";
import { MessageListPane } from "./message-list-pane";
import { ReadingPane } from "./reading-pane";
import type { QuickReplyLaunchIntent } from "./quick-reply-composer";
import { SidebarNav } from "./sidebar-nav";
import { StatusBar } from "./status-bar";
import type { BreezePullRefreshResult } from "./use-breeze-pull-refresh";
import { useGmailShortcuts } from "./use-gmail-shortcuts";
import { useWorkbenchMessageActions } from "./use-workbench-message-actions";
import {
  useWorkbenchSplitLayout,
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

function extractQuickReplyLaunchIntent(
  event: NotificationNavigationEvent | null,
): QuickReplyLaunchIntent | null {
  if (!event) {
    return null;
  }
  const intent = event.target.actionIntent;
  if (intent !== "openQuickReply" && intent !== "retryFailedReply") {
    return null;
  }
  const messageId = event.target.messageId?.trim();
  if (!messageId) {
    return null;
  }
  return {
    nonce: `${event.notificationId}:${intent}:${event.target.failedReplyId ?? ""}`,
    messageId,
    mode: intent,
    failedReplyId: event.target.failedReplyId?.trim() || null,
  };
}

function resolveDigestBatchTargetId(
  target: NotificationTarget,
): string | null {
  const batchId = target.digestBatchId?.trim();
  if (!batchId) {
    return null;
  }
  if (
    target.actionIntent === "openDigestBatch" ||
    (target.kind === "digest" && !target.messageId)
  ) {
    return batchId;
  }
  return null;
}

function resolveSyncFolderRole(
  role: FolderFilterRole,
): SyncFolderRole | null {
  switch (role) {
    case "inbox":
    case "archive":
    case "spam":
    case "trash":
      return role;
    default:
      return null;
  }
}

export function TuulikWorkbench({
  onNavigateToSettings,
}: TuulikWorkbenchProps = {}) {
  const { t } = useTranslation(["workbench", "sync"]);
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
  const folderSyncStatesQuery = useFolderSyncStates(selectedAccountId ?? undefined);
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
  const [quickReplyIntent, setQuickReplyIntent] =
    useState<QuickReplyLaunchIntent | null>(() =>
      extractQuickReplyLaunchIntent(initialNav),
    );
  const [mobilePane, setMobilePane] = useState<"list" | "reader">(() =>
    initialNav?.target.messageId ? "reader" : "list",
  );
  const [isFetchingOlderRemote, setIsFetchingOlderRemote] = useState(false);
  const [fetchOlderErrorState, setFetchOlderErrorState] = useState<{
    scopeKey: string;
    error: unknown;
  } | null>(null);
  const [osNotificationUnsupported, setOsNotificationUnsupported] = useState(false);
  const [unsupportedBannerDismissed, setUnsupportedBannerDismissed] =
    useState(false);
  const notifiedMissingDeepLinkRef = useRef<string | null>(null);
  const autoPulledFolderKeysRef = useRef<Set<string>>(new Set());
  const lazyPullInFlightRef = useRef(false);
  const fetchOlderInFlightRef = useRef<string | null>(null);
  const autoFetchOlderAttemptedKeysRef = useRef<Set<string>>(new Set());

  const [commandOpen, setCommandOpen] = useState(false);
  const [addAccountOpen, setAddAccountOpen] = useState(false);
  const [approvalsOpen, setApprovalsOpen] = useState(false);
  const [digestBatchId, setDigestBatchId] = useState<string | null>(() =>
    initialNav ? resolveDigestBatchTargetId(initialNav.target) : null,
  );
  const [digestBatchOpen, setDigestBatchOpen] = useState<boolean>(() =>
    Boolean(initialNav && resolveDigestBatchTargetId(initialNav.target)),
  );
  const [cleanupOpen, setCleanupOpen] = useState(false);
  const [cleanupSessionKey, setCleanupSessionKey] = useState(0);
  const [cleanupRequest, setCleanupRequest] = useState<CleanupPlanRequest | null>(
    null,
  );
  const {
    splitContainerRef,
    effectiveListWidthPx,
    minListWidthPx,
    maxListWidthPx,
    isNarrowDesktopSplit,
    isDraggingSplit,
    handleSplitPointerDown,
    handleSplitKeyDown,
    handleSplitDoubleClick,
  } = useWorkbenchSplitLayout(isMobile);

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
  const digestBatchQuery = useDigestBatchMessages(digestBatchId, digestBatchOpen);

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

  const scopedAccounts = useMemo(
    () =>
      selectedAccountId
        ? accounts.filter((item) => item.id === selectedAccountId)
        : accounts,
    [accounts, selectedAccountId],
  );

  const triggerPendingForScope =
    syncMutation.isPending &&
    (!syncMutation.variables?.accountId ||
      !selectedAccountId ||
      syncMutation.variables.accountId === selectedAccountId);

  const isSyncing =
    triggerPendingForScope ||
    scopedAccounts.some((account) => account.syncStatus === "syncing");

  const activeSyncFolderRole = resolveSyncFolderRole(selectedFolder);

  const scopedFolderStates = useMemo(() => {
    if (!activeSyncFolderRole || !folderSyncStatesQuery.data?.states) {
      return [];
    }
    return folderSyncStatesQuery.data.states.filter(
      (state) =>
        state.folderRole === activeSyncFolderRole &&
        (!selectedAccountId || state.accountId === selectedAccountId),
    );
  }, [activeSyncFolderRole, folderSyncStatesQuery.data, selectedAccountId]);

  const hasMoreRemote = useMemo(
    () =>
      scopedFolderStates.some(
        (state) => state.initialSyncCompleted && state.hasMoreRemote === true,
      ),
    [scopedFolderStates],
  );

  useEffect(() => {
    if (
      selectedFolder !== "spam" &&
      selectedFolder !== "archive" &&
      selectedFolder !== "trash"
    ) {
      return;
    }
    if (!folderSyncStatesQuery.isSuccess || lazyPullInFlightRef.current) {
      return;
    }

    const activeAccounts = scopedAccounts.filter(
      (account) => account.syncStatus !== "authExpired",
    );
    if (activeAccounts.length === 0) {
      return;
    }

    const statesByAccount = new Map(
      scopedFolderStates.map((state) => [state.accountId, state]),
    );
    const missingAccountIds = activeAccounts
      .filter((account) => !statesByAccount.get(account.id)?.initialSyncCompleted)
      .map((account) => account.id);

    if (missingAccountIds.length === 0) {
      return;
    }

    const dedupKey = `${selectedFolder}:${selectedAccountId ?? "all"}:${missingAccountIds.join(",")}`;
    if (autoPulledFolderKeysRef.current.has(dedupKey)) {
      return;
    }
    autoPulledFolderKeysRef.current.add(dedupKey);
    lazyPullInFlightRef.current = true;

    const targetAccountId =
      selectedAccountId ??
      (missingAccountIds.length === 1 ? missingAccountIds[0] : undefined);

    void syncMutation
      .mutateAsync({
        ...(targetAccountId ? { accountId: targetAccountId } : {}),
        folderRole: selectedFolder,
        fetchOlder: false,
      })
      .catch((error: unknown) => {
        toast.add({
          id: "sync-status-toast",
          type: "error",
          title: t("sync:toast.syncFailedTitle"),
          description: formatUserFacingSyncError(error),
        });
      })
      .finally(() => {
        lazyPullInFlightRef.current = false;
      });
  }, [
    folderSyncStatesQuery.isSuccess,
    scopedAccounts,
    scopedFolderStates,
    selectedAccountId,
    selectedFolder,
    syncMutation,
    t,
  ]);

  const openTrashCleanup = useCallback(() => {
    const accountLabel = activeAccount
      ? t("trashScope.account", { account: activeAccount.displayName })
      : t("trashScope.all");
    openCleanupReview({
      scope: "trash",
      accountId: selectedAccountId ?? null,
      action: "expunge",
      scopeLabel: accountLabel,
    });
  }, [activeAccount, openCleanupReview, selectedAccountId, t]);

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
      const nextBatchId = resolveDigestBatchTargetId(target);
      setSelectedFolder(resolveNotificationFolder(target.folderRole));
      setSelectedAccountId(target.accountId ?? null);
      setSelectedCategoryId(
        target.kind === "digest" && !target.messageId && !nextBatchId
          ? (target.categoryId ?? null)
          : null,
      );
      setUnreadOnly(false);
      setSearchQuery("");
      setBatchMode(false);
      clearSelection();
      setSelectedMessageId(target.messageId ?? null);
      setDeepLinkMessageId(target.messageId ?? null);
      setQuickReplyIntent(extractQuickReplyLaunchIntent(event));
      if (nextBatchId) {
        setDigestBatchId(nextBatchId);
        setDigestBatchOpen(true);
      } else {
        setDigestBatchOpen(false);
      }
      if (isMobile && target.messageId) {
        setMobilePane("reader");
      } else if (!target.messageId) {
        setMobilePane("list");
      }
    },
    [clearSelection, isMobile],
  );

  const digestReplySeqRef = useRef(0);

  const openDigestBatchMessage = useCallback(
    (item: DigestBatchMessageDto) => {
      setDigestBatchOpen(false);
      setSelectedFolder("inbox");
      setSelectedAccountId(item.accountId);
      setSelectedCategoryId(null);
      setUnreadOnly(false);
      setSearchQuery("");
      setBatchMode(false);
      clearSelection();
      setQuickReplyIntent(null);
      setSelectedMessageId(item.messageId);
      setDeepLinkMessageId(item.messageId);
      if (isMobile) {
        setMobilePane("reader");
      }
    },
    [clearSelection, isMobile],
  );

  const openDigestBatchQuickReply = useCallback(
    (item: DigestBatchMessageDto) => {
      openDigestBatchMessage(item);
      setQuickReplyIntent({
        nonce: `digest-reply:${item.messageId}:${++digestReplySeqRef.current}`,
        messageId: item.messageId,
        mode: "openQuickReply",
        failedReplyId: null,
      });
    },
    [openDigestBatchMessage],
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
        title: t("deepLinkMissing.title"),
        description: t("deepLinkMissing.description"),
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
    t,
  ]);

  useEffect(() => {
    if (transport.mode !== "tauri" && !isTauriRuntime()) {
      return;
    }
    let guideSeen = false;
    try {
      guideSeen =
        window.localStorage.getItem(NOTIFICATION_PERMISSION_GUIDE_KEY) === "1";
    } catch {
      // Ignore storage read errors.
    }

    let cancelled = false;
    void transport
      .getOsNotificationPermissionStatus()
      .then(async (status) => {
        if (cancelled) {
          return;
        }
        if (status === "unsupported") {
          setOsNotificationUnsupported(true);
          return;
        }
        setOsNotificationUnsupported(false);
        if (guideSeen) {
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
              title: t("osNotificationPermission.title"),
              description: t("osNotificationPermission.notDeterminedDescription"),
            });
          }
        } else if (status === "denied") {
          toast.add({
            type: "info",
            title: t("osNotificationPermission.title"),
            description: t("osNotificationPermission.deniedDescription"),
          });
        }
      })
      .catch(() => {
        // Ignore transient permission query failures.
      });

    return () => {
      cancelled = true;
    };
  }, [t, transport]);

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
    setQuickReplyIntent(null);
    clearSelection();
    setMobilePane("list");
  }, [clearSelection]);

  const handleSelectFolder = useCallback(
    (folder: FolderFilterRole) => {
      setSelectedFolder(folder);
      setSelectedCategoryId(null);
      setSelectedMessageId(null);
      setQuickReplyIntent(null);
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
      setQuickReplyIntent(null);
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
      setQuickReplyIntent(null);
      clearSelection();
      setMobilePane("list");
    },
    [clearSelection],
  );

  const handleToggleUnreadOnly = useCallback(
    (next: boolean) => {
      setUnreadOnly(next);
      setSelectedMessageId(null);
      setQuickReplyIntent(null);
      clearSelection();
    },
    [clearSelection],
  );

  const handleSearchChange = useCallback((nextQuery: string) => {
    setSearchQuery(nextQuery);
    setSelectedMessageId(null);
    setQuickReplyIntent(null);
    setSelectedIds((prev) => (prev.size === 0 ? prev : new Set()));
  }, []);

  const handleClearFilters = useCallback(() => {
    setSelectedFolder("inbox");
    setSelectedAccountId(null);
    setSelectedCategoryId(null);
    setUnreadOnly(false);
    setSearchQuery("");
    setSelectedMessageId(null);
    setQuickReplyIntent(null);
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

  const handleConsumeQuickReplyIntent = useCallback((nonce: string) => {
    setQuickReplyIntent((prev) => (prev?.nonce === nonce ? null : prev));
  }, []);

  const handleSelectMessage = useCallback(
    (message: MessageSummary) => {
      setQuickReplyIntent(null);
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
      setQuickReplyIntent(null);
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
    try {
      const syncInput: TriggerAccountSyncInput = selectedAccountId
        ? { accountId: selectedAccountId }
        : {};
      if (activeSyncFolderRole && activeSyncFolderRole !== "inbox") {
        syncInput.folderRole = activeSyncFolderRole;
        syncInput.fetchOlder = false;
      }
      const result = await syncMutation.mutateAsync(syncInput);
      if (result.errors.length > 0) {
        const firstErr = formatUserFacingSyncError(result.errors[0]?.message);
        toast.add({
          id: "sync-status-toast",
          type: "warning",
          title: t("sync:toast.syncWarningTitle", {
            count: result.errors.length,
          }),
          description: firstErr,
        });
        return {
          ok: result.fetchedMessages > 0,
          fetchedCount: result.fetchedMessages,
        };
      }
      return { ok: true, fetchedCount: result.fetchedMessages };
    } catch (error) {
      toast.add({
        id: "sync-status-toast",
        type: "error",
        title: t("sync:toast.syncFailedTitle"),
        description: formatUserFacingSyncError(error),
      });
      return { ok: false };
    }
  }, [activeSyncFolderRole, selectedAccountId, syncMutation, t]);

  const remoteBackfillScopeKey = `${activeSyncFolderRole ?? "none"}:${selectedAccountId ?? "all"}`;
  const activeFetchOlderError =
    fetchOlderErrorState?.scopeKey === remoteBackfillScopeKey
      ? fetchOlderErrorState.error
      : null;

  const handleLoadMore = useCallback(() => {
    if (messagesQuery.hasNextPage && !messagesQuery.isFetchingNextPage) {
      void messagesQuery.fetchNextPage();
    }
  }, [messagesQuery]);

  const handleFetchOlderRemote = useCallback(
    (manual = false) => {
      if (!activeSyncFolderRole || !hasMoreRemote) {
        return;
      }
      const uidSignature = scopedFolderStates
        .filter((state) => state.initialSyncCompleted && state.hasMoreRemote)
        .map((state) => `${state.accountId}:${state.backfillOldestUid ?? "none"}`)
        .join("|");
      const dedupKey = `${remoteBackfillScopeKey}:${uidSignature}`;
      if (fetchOlderInFlightRef.current === dedupKey) {
        return;
      }
      if (
        !manual &&
        (autoFetchOlderAttemptedKeysRef.current.has(dedupKey) ||
          activeFetchOlderError !== null)
      ) {
        return;
      }
      autoFetchOlderAttemptedKeysRef.current.add(dedupKey);
      fetchOlderInFlightRef.current = dedupKey;
      if (manual) {
        setFetchOlderErrorState((prev) =>
          prev?.scopeKey === remoteBackfillScopeKey ? null : prev,
        );
      }
      setIsFetchingOlderRemote(true);

      const targetAccountId =
        selectedAccountId ??
        (() => {
          const candidates = scopedFolderStates.filter(
            (state) => state.initialSyncCompleted && state.hasMoreRemote,
          );
          return candidates.length === 1 ? candidates[0]?.accountId : undefined;
        })();

      void syncMutation
        .mutateAsync({
          ...(targetAccountId ? { accountId: targetAccountId } : {}),
          folderRole: activeSyncFolderRole,
          fetchOlder: true,
        })
        .then((result) => {
          if (result.errors.length > 0) {
            const firstMessage =
              result.errors[0]?.message ?? t("sync:pagination.loadOlderError");
            setFetchOlderErrorState({
              scopeKey: remoteBackfillScopeKey,
              error: new Error(firstMessage),
            });
            toast.add({
              id: "sync-status-toast",
              type: "warning",
              title: t("sync:toast.syncWarningTitle", {
                count: result.errors.length,
              }),
              description: formatUserFacingSyncError(firstMessage),
            });
            return;
          }
          setFetchOlderErrorState((prev) =>
            prev?.scopeKey === remoteBackfillScopeKey ? null : prev,
          );
        })
        .catch((error: unknown) => {
          setFetchOlderErrorState({
            scopeKey: remoteBackfillScopeKey,
            error,
          });
          toast.add({
            id: "sync-status-toast",
            type: "error",
            title: t("sync:toast.syncFailedTitle"),
            description: formatUserFacingSyncError(error),
          });
        })
        .finally(() => {
          if (fetchOlderInFlightRef.current === dedupKey) {
            fetchOlderInFlightRef.current = null;
          }
          setIsFetchingOlderRemote(false);
        });
    },
    [
      activeFetchOlderError,
      activeSyncFolderRole,
      hasMoreRemote,
      remoteBackfillScopeKey,
      scopedFolderStates,
      selectedAccountId,
      syncMutation,
      t,
    ],
  );

  const handleRetryAll = useCallback(() => {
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
      hasMoreRemote={!isSearchActive && hasMoreRemote}
      isFetchingNextPage={messagesQuery.isFetchingNextPage}
      isFetchingOlderRemote={isFetchingOlderRemote}
      fetchOlderError={activeFetchOlderError}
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
      isSyncing={isSyncing}
      error={listError}
      nextPageError={nextPageError}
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
      onFetchOlderRemote={handleFetchOlderRemote}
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
      {osNotificationUnsupported && !unsupportedBannerDismissed && (
        <div
          role="status"
          aria-label={t("unsupportedBanner.regionLabel")}
          className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-amber-500/30 bg-amber-500/10 px-4 py-2 text-xs text-amber-950 dark:text-amber-100"
        >
          <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-0.5">
            <span className="font-semibold">{t("unsupportedBanner.title")}</span>
            <span className="text-amber-900/90 dark:text-amber-100/85">
              {t("unsupportedBanner.description")}
            </span>
          </div>
          <div className="flex shrink-0 items-center gap-1.5">
            <Button
              type="button"
              variant="outline"
              size="xs"
              onClick={() => openSettingsAt("notifications")}
              className="h-6.5 border-amber-500/40 bg-background/80 px-2 text-[11px]"
            >
              {t("unsupportedBanner.openSettings")}
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="xs"
              aria-label={t("unsupportedBanner.dismiss")}
              onClick={() => setUnsupportedBannerDismissed(true)}
              className="h-6.5 px-1.5 text-[11px]"
            >
              <XIcon className="size-3.5" aria-hidden="true" />
            </Button>
          </div>
        </div>
      )}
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
                  quickReplyIntent={quickReplyIntent}
                  onConsumeQuickReplyIntent={handleConsumeQuickReplyIntent}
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
              className="flex h-full min-h-0 w-full min-w-0 overflow-hidden"
            >
              <div
                data-testid="message-list-column"
                style={{ width: `${effectiveListWidthPx}px` }}
                className={cn(
                  "h-full min-h-0 overflow-hidden",
                  isNarrowDesktopSplit
                    ? "min-w-[min(200px,45%)] shrink"
                    : "shrink-0",
                )}
              >
                {messageListPane}
              </div>

              <div
                role="separator"
                tabIndex={0}
                aria-orientation="vertical"
                aria-label={t("splitHandle.ariaLabel")}
                aria-valuemin={minListWidthPx}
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
                className={cn(
                  "h-full min-h-0 min-w-0 flex-1 overflow-hidden",
                  isDraggingSplit && "pointer-events-none",
                )}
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
                  quickReplyIntent={quickReplyIntent}
                  onConsumeQuickReplyIntent={handleConsumeQuickReplyIntent}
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

      <DigestBatchSheet
        open={digestBatchOpen}
        onOpenChange={setDigestBatchOpen}
        items={digestBatchQuery.data?.items ?? []}
        accounts={accounts}
        isLoading={digestBatchQuery.isLoading}
        error={digestBatchQuery.error}
        onRetry={() => {
          void digestBatchQuery.refetch();
        }}
        onOpenMessage={openDigestBatchMessage}
        onQuickReplyMessage={openDigestBatchQuickReply}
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
