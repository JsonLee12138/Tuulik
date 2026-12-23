import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { XIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { SettingsTab } from "@/components/settings/settings-tabs";
import { DeleteAccountDialog } from "@/components/settings/delete-account-dialog";
import { EditAccountDialog } from "@/components/settings/edit-account-dialog";
import { Button } from "@/components/ui/button";
import { SidebarInset, SidebarProvider, useSidebar } from "@/components/ui/sidebar";
import { toast } from "@/components/ui/toast";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useNotificationNavigation } from "@/contexts/notification-navigation-context";
import {
  requestOpenApprovalDialog,
  subscribeFolderSyncSettled,
  type FolderSyncEventNotification,
} from "@/hooks/use-daemon-events";
import { useDebouncedValue } from "@/hooks/use-debounced-value";
import { useBatchTriage } from "@/hooks/use-batch-triage";
import { useIsMobile } from "@/hooks/use-mobile";
import { useOptionalRouter } from "@/hooks/use-optional-router";
import { formatUserFacingSyncError } from "@/lib/format";
import {
  ONBOARDING_TOUR_PREPARE_WORKBENCH_EVENT,
  requestOnboardingTourReplay,
} from "@/lib/onboarding-tour";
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
} from "@/services/queries/workbench";
import {
  isTauriRuntime,
  type AccountSummary,
  type CategorySummary,
  type DigestBatchMessageDto,
  type FolderFilterRole,
  type MessageSearchHit,
  type MessageSummary,
  type NotificationNavigationEvent,
  type NotificationTarget,
  type SyncFolderRole,
  type TriggerAccountSyncInput,
  type TriggerAccountSyncResult,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import { AssistantDock } from "@/components/assistant/assistant-dock";
import { AddAccountDialog } from "./add-account-dialog";
import { CategoryEditorDialog, DeleteCategoryDialog } from "./category-editor-dialog";
import { ConfirmCleanupDialog, type CleanupPlanRequest } from "./confirm-cleanup-dialog";
import { CommandPalette } from "./command-palette";
import { ComposeMailDialog, type ComposeMailPrefill } from "./compose-mail-dialog";
import { DigestBatchSheet } from "./digest-batch-sheet";
import { MessageListPane } from "./message-list-pane";
import { ReadingPane } from "./reading-pane";
import type { QuickReplyLaunchIntent } from "./quick-reply-composer";
import { SidebarNav } from "./sidebar-nav";
import { StatusBar } from "./status-bar";
import type { BreezePullRefreshResult } from "./use-breeze-pull-refresh";
import { useGmailShortcuts } from "./use-gmail-shortcuts";
import { useWorkbenchMessageActions } from "./use-workbench-message-actions";
import { useWorkbenchSplitLayout } from "./workbench-split-layout";

export interface TuulikWorkbenchProps {
  onNavigateToSettings?: (tab: SettingsTab) => void;
}

function WorkbenchTourBridge() {
  const { open, setOpen, isMobile } = useSidebar();
  const latestSidebarRef = useRef({ open, isMobile });

  useEffect(() => {
    latestSidebarRef.current = { open, isMobile };
  });

  useEffect(() => {
    const handlePrepareWorkbench = () => {
      const current = latestSidebarRef.current;

      if (!current.isMobile && !current.open) {
        setOpen(true);
      }
    };

    window.addEventListener(ONBOARDING_TOUR_PREPARE_WORKBENCH_EVENT, handlePrepareWorkbench);

    return () => {
      window.removeEventListener(ONBOARDING_TOUR_PREPARE_WORKBENCH_EVENT, handlePrepareWorkbench);
    };
  }, [setOpen]);

  return null;
}

const NOTIFICATION_PERMISSION_GUIDE_KEY = "tuulik.notificationPermissionGuideSeen";

function resolveNotificationFolder(role: string | null | undefined): FolderFilterRole {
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

function resolveDigestBatchTargetId(target: NotificationTarget): string | null {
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

function resolveSyncFolderRole(role: FolderFilterRole): SyncFolderRole | null {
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

const FOLDER_SYNC_SAFETY_TIMEOUT_MS = 25_000;

type FolderSyncScopePhase = "loading" | "failed" | "settled";

interface FolderSyncScopeState {
  phase: FolderSyncScopePhase;
  generation: number;
  startedAt: number;
  error?: string;
  attemptedSignature?: string;
  pendingAccountIds: string[];
  settledAccountIds: string[];
  failedError?: string;
}

interface FolderSyncScopeMap {
  [scopeKey: string]: FolderSyncScopeState;
}

function isSecondarySyncFolder(folder: FolderFilterRole): folder is "archive" | "spam" | "trash" {
  return folder === "archive" || folder === "spam" || folder === "trash";
}

function buildFolderScopeKey(accountId: string | null | undefined, folderRole: string): string {
  return `${accountId ?? "all"}:${folderRole}`;
}

function clearScopeTimer(
  timers: Map<string, ReturnType<typeof setTimeout>>,
  scopeKey: string,
): void {
  const existing = timers.get(scopeKey);

  if (existing !== undefined) {
    clearTimeout(existing);
    timers.delete(scopeKey);
  }
}

function applyFolderSyncEventToMap(
  prev: FolderSyncScopeMap,
  event: FolderSyncEventNotification,
  timers: Map<string, ReturnType<typeof setTimeout>>,
): FolderSyncScopeMap {
  const candidateKeys = [
    buildFolderScopeKey(event.accountId, event.folderRole),
    buildFolderScopeKey(null, event.folderRole),
  ];

  let next: FolderSyncScopeMap | null = null;

  for (const key of candidateKeys) {
    const entry = (next ?? prev)[key];

    if (!entry || entry.phase !== "loading") {
      continue;
    }

    if (event.phase === "started") {
      if (
        entry.pendingAccountIds.includes(event.accountId) ||
        entry.settledAccountIds.includes(event.accountId)
      ) {
        continue;
      }

      next ??= { ...prev };
      next[key] = {
        ...entry,
        pendingAccountIds: [...entry.pendingAccountIds, event.accountId],
      };
      continue;
    }

    // Ignore events for accounts not tracked by this scope (e.g., excluded authExpired
    // accounts when an "all" sync runs across remaining healthy accounts).
    if (!entry.pendingAccountIds.includes(event.accountId)) {
      continue;
    }

    const settledAccountIds = entry.settledAccountIds.includes(event.accountId)
      ? entry.settledAccountIds
      : [...entry.settledAccountIds, event.accountId];

    const pendingAccountIds = entry.pendingAccountIds.filter((id) => id !== event.accountId);

    const nextFailedError =
      event.phase === "failed"
        ? (entry.failedError ?? formatUserFacingSyncError(event.error))
        : entry.failedError;

    next ??= { ...prev };

    if (pendingAccountIds.length === 0) {
      clearScopeTimer(timers, key);
      next[key] = {
        ...entry,
        phase: nextFailedError ? "failed" : "settled",
        error: nextFailedError,
        pendingAccountIds: [],
        settledAccountIds,
        failedError: nextFailedError,
      };
    } else {
      next[key] = {
        ...entry,
        pendingAccountIds,
        settledAccountIds,
        failedError: nextFailedError,
      };
    }
  }

  return next ?? prev;
}

function filterRelevantSyncErrors(
  errors: TriggerAccountSyncResult["errors"],
  trackedAccountIds: readonly string[],
  acceptedAccounts?: string[],
): TriggerAccountSyncResult["errors"] {
  if (!acceptedAccounts || acceptedAccounts.length === 0) {
    return errors;
  }

  const trackedSet = new Set([...trackedAccountIds, ...acceptedAccounts]);

  return errors.filter((err) => trackedSet.has(err.accountId));
}

function reconcileAcceptedAccountsInMap(
  prev: FolderSyncScopeMap,
  scopeKey: string,
  generation: number,
  result: Pick<TriggerAccountSyncResult, "syncedAccounts" | "acceptedAccounts" | "errors">,
  timers: Map<string, ReturnType<typeof setTimeout>>,
): FolderSyncScopeMap {
  const entry = prev[scopeKey];

  if (!entry || entry.generation !== generation || entry.phase !== "loading") {
    return prev;
  }

  const { syncedAccounts, acceptedAccounts, errors } = result;

  const relevantErrors = filterRelevantSyncErrors(
    errors,
    entry.pendingAccountIds,
    acceptedAccounts,
  );

  const firstErrMsg =
    relevantErrors.length > 0 ? formatUserFacingSyncError(relevantErrors[0]?.message) : undefined;

  // Synchronous transport completion (e.g. non-evented BrowserMockTransport or legacy
  // mocks returning syncedAccounts > 0 / no acceptedAccounts) must settle immediately
  // instead of waiting 25s for a daemon event that will never arrive.
  if (!acceptedAccounts || acceptedAccounts.length === 0 || syncedAccounts > 0) {
    clearScopeTimer(timers, scopeKey);
    const mergedError = entry.failedError ?? firstErrMsg;

    return {
      ...prev,
      [scopeKey]: {
        ...entry,
        phase: mergedError ? "failed" : "settled",
        error: mergedError,
        pendingAccountIds: [],
        failedError: mergedError,
      },
    };
  }

  const settledSet = new Set(entry.settledAccountIds);
  const remaining = acceptedAccounts.filter((id) => !settledSet.has(id));
  const mergedError = entry.failedError ?? firstErrMsg;

  if (remaining.length === 0) {
    clearScopeTimer(timers, scopeKey);

    return {
      ...prev,
      [scopeKey]: {
        ...entry,
        phase: mergedError ? "failed" : "settled",
        error: mergedError,
        pendingAccountIds: [],
        failedError: mergedError,
      },
    };
  }

  return {
    ...prev,
    [scopeKey]: {
      ...entry,
      pendingAccountIds: remaining,
      failedError: mergedError,
    },
  };
}

function failScopeInMap(
  prev: FolderSyncScopeMap,
  scopeKey: string,
  generation: number,
  errorMessage: string,
  timers: Map<string, ReturnType<typeof setTimeout>>,
): FolderSyncScopeMap {
  const entry = prev[scopeKey];

  if (!entry || entry.generation !== generation) {
    return prev;
  }

  clearScopeTimer(timers, scopeKey);

  return {
    ...prev,
    [scopeKey]: {
      ...entry,
      phase: "failed",
      error: errorMessage,
      pendingAccountIds: [],
      failedError: errorMessage,
    },
  };
}

export function TuulikWorkbench({ onNavigateToSettings }: TuulikWorkbenchProps = {}) {
  const { t } = useTranslation(["workbench", "sync"]);
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  const isMobile = useIsMobile();
  const { peekPendingNavigation, subscribeNavigation } = useNotificationNavigation();
  const [initialNav] = useState<NotificationNavigationEvent | null>(() => peekPendingNavigation());
  const maybeRouter = useOptionalRouter();

  const daemonQuery = useDaemonStatus();
  const accountsQuery = useAccounts();
  const categoriesQuery = useCategories();
  const aiRoutingQuery = useAiRoutingStatus();

  const [selectedFolder, setSelectedFolder] = useState<FolderFilterRole>(() =>
    initialNav ? resolveNotificationFolder(initialNav.target.folderRole) : "inbox",
  );

  const [selectedAccountId, setSelectedAccountId] = useState<string | null>(() =>
    initialNav ? (initialNav.target.accountId ?? null) : null,
  );

  const [selectedCategoryId, setSelectedCategoryId] = useState<string | null>(() =>
    initialNav && initialNav.target.kind === "digest" && !initialNav.target.messageId
      ? (initialNav.target.categoryId ?? null)
      : null,
  );

  const folderCountsQuery = useFolderCounts();
  const folderSyncStatesQuery = useFolderSyncStates(selectedAccountId ?? undefined);
  const [unreadOnly, setUnreadOnly] = useState(false);
  const [categoryEditorMode, setCategoryEditorMode] = useState<"create" | "edit" | null>(null);
  const [categoryEditorTarget, setCategoryEditorTarget] = useState<CategorySummary | null>(null);
  const [deleteCategoryTarget, setDeleteCategoryTarget] = useState<CategorySummary | null>(null);
  const [searchQuery, setSearchQuery] = useState("");
  const [batchMode, setBatchMode] = useState(false);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());

  const [selectedMessageId, setSelectedMessageId] = useState<string | null>(() =>
    initialNav ? (initialNav.target.messageId ?? null) : null,
  );

  const [deepLinkMessageId, setDeepLinkMessageId] = useState<string | null>(() =>
    initialNav ? (initialNav.target.messageId ?? null) : null,
  );

  const [quickReplyIntent, setQuickReplyIntent] = useState<QuickReplyLaunchIntent | null>(() =>
    extractQuickReplyLaunchIntent(initialNav),
  );

  const [mobilePane, setMobilePane] = useState<"list" | "reader">(() =>
    initialNav?.target.messageId ? "reader" : "list",
  );

  const [folderLazySyncMap, setFolderLazySyncMap] = useState<FolderSyncScopeMap>({});

  const [fetchingOlderMap, setFetchingOlderMap] = useState<FolderSyncScopeMap>({});

  const [osNotificationUnsupported, setOsNotificationUnsupported] = useState(false);
  const [unsupportedBannerDismissed, setUnsupportedBannerDismissed] = useState(false);
  const notifiedMissingDeepLinkRef = useRef<string | null>(null);
  const syncGenerationRef = useRef(0);
  const lazySyncTimersRef = useRef<Map<string, ReturnType<typeof setTimeout>>>(new Map());
  const fetchOlderTimersRef = useRef<Map<string, ReturnType<typeof setTimeout>>>(new Map());
  const autoFetchOlderAttemptedKeysRef = useRef<Set<string>>(new Set());

  const [commandOpen, setCommandOpen] = useState(false);
  const [composeOpen, setComposeOpen] = useState(false);
  const [composePrefill, setComposePrefill] = useState<ComposeMailPrefill | null>(null);
  const [addAccountOpen, setAddAccountOpen] = useState(false);
  const [editAccountTarget, setEditAccountTarget] = useState<AccountSummary | null>(null);
  const [deleteAccountTarget, setDeleteAccountTarget] = useState<AccountSummary | null>(null);

  const [digestBatchId, setDigestBatchId] = useState<string | null>(() =>
    initialNav ? resolveDigestBatchTargetId(initialNav.target) : null,
  );

  const [digestBatchOpen, setDigestBatchOpen] = useState<boolean>(() =>
    Boolean(initialNav && resolveDigestBatchTargetId(initialNav.target)),
  );

  const [cleanupOpen, setCleanupOpen] = useState(false);
  const [cleanupSessionKey, setCleanupSessionKey] = useState(0);
  const [cleanupRequest, setCleanupRequest] = useState<CleanupPlanRequest | null>(null);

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

  const batchTriageForPalette = useBatchTriage({
    accountId: selectedAccountId,
    onNavigateToAiSettings: () => openSettingsAt("ai"),
  });

  const openCleanupReview = useCallback((request: CleanupPlanRequest) => {
    setCleanupSessionKey((prev) => prev + 1);
    setCleanupRequest(request);
    setCleanupOpen(true);
  }, []);

  const debouncedSearchQuery = useDebouncedValue(searchQuery, 200);
  const trimmedSearch = searchQuery.trim();
  const trimmedDebouncedSearch = debouncedSearchQuery.trim();
  const isSearchActive = trimmedSearch.length > 0;

  const [listViewMode, setListViewMode] = useState<"grouped" | "flat">(() => {
    try {
      const saved = localStorage.getItem("tuulik.messageListViewMode");

      return saved === "flat" ? "flat" : "grouped";
    } catch {
      return "grouped";
    }
  });

  const handleToggleListViewMode = useCallback(() => {
    setListViewMode((prev) => {
      const next = prev === "grouped" ? "flat" : "grouped";

      try {
        localStorage.setItem("tuulik.messageListViewMode", next);
      } catch {
        // Ignore storage quota errors in restricted webviews.
      }

      return next;
    });
  }, []);

  const messagesQuery = useInfiniteMessages({
    accountId: selectedAccountId ?? undefined,
    categoryId: selectedCategoryId ?? undefined,
    folderRole: selectedFolder,
    unreadOnly: unreadOnly || undefined,
    limit: DEFAULT_MESSAGE_PAGE_SIZE,
    groupByThread: listViewMode === "grouped",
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
    () => (selectedAccountId ? accounts.filter((item) => item.id === selectedAccountId) : accounts),
    [accounts, selectedAccountId],
  );

  const triggerPendingForScope =
    syncMutation.isPending &&
    (!syncMutation.variables?.accountId ||
      !selectedAccountId ||
      syncMutation.variables.accountId === selectedAccountId);

  const isSyncing =
    triggerPendingForScope || scopedAccounts.some((account) => account.syncStatus === "syncing");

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
    const unsubscribe = subscribeFolderSyncSettled((event) => {
      setFolderLazySyncMap((prev) =>
        applyFolderSyncEventToMap(prev, event, lazySyncTimersRef.current),
      );
      setFetchingOlderMap((prev) =>
        applyFolderSyncEventToMap(prev, event, fetchOlderTimersRef.current),
      );
    });

    return unsubscribe;
  }, []);

  useEffect(() => {
    const lazyTimers = lazySyncTimersRef.current;
    const olderTimers = fetchOlderTimersRef.current;

    return () => {
      for (const timer of lazyTimers.values()) {
        clearTimeout(timer);
      }

      lazyTimers.clear();

      for (const timer of olderTimers.values()) {
        clearTimeout(timer);
      }

      olderTimers.clear();
    };
  }, []);

  const activeLazyScopeKey = activeSyncFolderRole
    ? buildFolderScopeKey(selectedAccountId, activeSyncFolderRole)
    : null;

  const activeLazySyncEntry = activeLazyScopeKey
    ? folderLazySyncMap[activeLazyScopeKey]
    : undefined;

  const activeScopedAccounts = useMemo(
    () => scopedAccounts.filter((account) => account.syncStatus !== "authExpired"),
    [scopedAccounts],
  );

  const missingSecondaryAccountIds = useMemo(() => {
    if (!isSecondarySyncFolder(selectedFolder) || !folderSyncStatesQuery.isSuccess) {
      return [];
    }

    const statesByAccount = new Map(scopedFolderStates.map((state) => [state.accountId, state]));

    return activeScopedAccounts
      .filter((account) => !statesByAccount.get(account.id)?.initialSyncCompleted)
      .map((account) => account.id);
  }, [activeScopedAccounts, folderSyncStatesQuery.isSuccess, scopedFolderStates, selectedFolder]);

  const startLazyPullForScope = useCallback(
    (
      scopeKey: string,
      folderRole: "archive" | "spam" | "trash",
      targetAccountId: string | undefined,
      pendingIds: string[],
    ) => {
      const generation = ++syncGenerationRef.current;
      const startedAt = Date.now();
      const signature = pendingIds.join(",");
      clearScopeTimer(lazySyncTimersRef.current, scopeKey);

      const timer = setTimeout(() => {
        lazySyncTimersRef.current.delete(scopeKey);
        setFolderLazySyncMap((prev) => {
          const current = prev[scopeKey];

          if (!current || current.generation !== generation || current.phase !== "loading") {
            return prev;
          }

          return {
            ...prev,
            [scopeKey]: {
              ...current,
              phase: "settled",
              pendingAccountIds: [],
            },
          };
        });
      }, FOLDER_SYNC_SAFETY_TIMEOUT_MS);

      lazySyncTimersRef.current.set(scopeKey, timer);

      setFolderLazySyncMap((prev) => ({
        ...prev,
        [scopeKey]: {
          phase: "loading",
          generation,
          startedAt,
          attemptedSignature: signature,
          pendingAccountIds: [...pendingIds],
          settledAccountIds: [],
        },
      }));

      const syncPayload: TriggerAccountSyncInput = {
        folderRole,
        fetchOlder: false,
      };

      if (targetAccountId) {
        syncPayload.accountId = targetAccountId;
      }

      void syncMutation
        .mutateAsync(syncPayload)
        .then((result) => {
          setFolderLazySyncMap((prev) =>
            reconcileAcceptedAccountsInMap(
              prev,
              scopeKey,
              generation,
              result,
              lazySyncTimersRef.current,
            ),
          );
        })
        .catch((cause: unknown) => {
          const safeErr = formatUserFacingSyncError(cause, t("sync:folderSync.failedDescription"));
          setFolderLazySyncMap((prev) =>
            failScopeInMap(prev, scopeKey, generation, safeErr, lazySyncTimersRef.current),
          );
          toast.add({
            id: "sync-status-toast",
            type: "error",
            title: t("sync:toast.syncFailedTitle"),
            description: safeErr,
          });
        });
    },
    [syncMutation, t],
  );

  useEffect(() => {
    if (!isSecondarySyncFolder(selectedFolder)) {
      return;
    }

    if (!folderSyncStatesQuery.isSuccess || missingSecondaryAccountIds.length === 0) {
      return;
    }

    const scopeKey = buildFolderScopeKey(selectedAccountId, selectedFolder);
    const existing = folderLazySyncMap[scopeKey];
    const signature = missingSecondaryAccountIds.join(",");

    if (
      existing &&
      (existing.phase === "loading" ||
        existing.phase === "failed" ||
        existing.attemptedSignature === signature)
    ) {
      return;
    }

    const targetAccountId =
      selectedAccountId ??
      (missingSecondaryAccountIds.length === 1 ? missingSecondaryAccountIds[0] : undefined);

    startLazyPullForScope(scopeKey, selectedFolder, targetAccountId, missingSecondaryAccountIds);
  }, [
    folderLazySyncMap,
    folderSyncStatesQuery.isSuccess,
    missingSecondaryAccountIds,
    selectedAccountId,
    selectedFolder,
    startLazyPullForScope,
  ]);

  const handleRetryFolderLazySync = useCallback(() => {
    if (!isSecondarySyncFolder(selectedFolder)) {
      return;
    }

    const scopeKey = buildFolderScopeKey(selectedAccountId, selectedFolder);

    const pendingIds =
      missingSecondaryAccountIds.length > 0
        ? missingSecondaryAccountIds
        : activeScopedAccounts.map((account) => account.id);

    if (pendingIds.length === 0) {
      return;
    }

    const targetAccountId =
      selectedAccountId ?? (pendingIds.length === 1 ? pendingIds[0] : undefined);

    startLazyPullForScope(scopeKey, selectedFolder, targetAccountId, pendingIds);
  }, [
    activeScopedAccounts,
    missingSecondaryAccountIds,
    selectedAccountId,
    selectedFolder,
    startLazyPullForScope,
  ]);

  const isFolderLazySyncing = useMemo(() => {
    if (!isSecondarySyncFolder(selectedFolder)) {
      return false;
    }

    if (activeLazySyncEntry?.phase === "loading") {
      return true;
    }

    if (folderSyncStatesQuery.isLoading && activeScopedAccounts.length > 0) {
      return true;
    }

    if (
      !activeLazySyncEntry &&
      folderSyncStatesQuery.isSuccess &&
      missingSecondaryAccountIds.length > 0
    ) {
      return true;
    }

    return false;
  }, [
    activeLazySyncEntry,
    activeScopedAccounts.length,
    folderSyncStatesQuery.isLoading,
    folderSyncStatesQuery.isSuccess,
    missingSecondaryAccountIds.length,
    selectedFolder,
  ]);

  const folderLazySyncError =
    isSecondarySyncFolder(selectedFolder) && activeLazySyncEntry?.phase === "failed"
      ? (activeLazySyncEntry.error ?? t("sync:folderSync.failedDescription"))
      : null;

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

        const haystack =
          `${msg.fromName ?? ""} ${msg.fromEmail} ${msg.subject} ${msg.snippet}`.toLowerCase();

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

  const activeMessageSummary = useMemo(
    () => visibleMessages.find((msg) => msg.id === activeMessageId) ?? null,
    [visibleMessages, activeMessageId],
  );

  const selectedWasInVisibleListRef = useRef<string | null>(null);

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
      guideSeen = window.localStorage.getItem(NOTIFICATION_PERMISSION_GUIDE_KEY) === "1";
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

        const showPermissionToast = (description: string) => {
          toast.add({
            type: "info",
            title: t("osNotificationPermission.title"),
            description,
            actionProps: {
              children: t("osNotificationPermission.openSettings"),
              onClick: () => {
                void transport
                  .openOsNotificationSettings()
                  .then((res) => {
                    if (!res.opened) {
                      openSettingsAt("notifications");
                    }
                  })
                  .catch(() => {
                    openSettingsAt("notifications");
                  });
              },
            },
          });
        };

        if (status === "notDetermined") {
          const next = await transport.requestOsNotificationPermission();

          if (!cancelled && next === "denied") {
            showPermissionToast(t("osNotificationPermission.notDeterminedDescription"));
          }
        } else if (status === "denied") {
          showPermissionToast(t("osNotificationPermission.deniedDescription"));
        }
      })
      .catch(() => {
        // Ignore transient permission query failures.
      });

    return () => {
      cancelled = true;
    };
  }, [openSettingsAt, t, transport]);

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

  const handleSelectFolderScope = useCallback(
    (folder: FolderFilterRole, accountId: string | null) => {
      setSelectedFolder(folder);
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

  const handleToggleMessageSelection = useCallback((messageId: string, checked: boolean) => {
    setSelectedIds((prev) => {
      const next = new Set(prev);

      if (checked) {
        next.add(messageId);
      } else {
        next.delete(messageId);
      }

      return next;
    });
  }, []);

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
    disabled: commandOpen || addAccountOpen || cleanupOpen,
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
      const visibleById = new Map(visibleMessages.map((item) => [item.id, item]));
      const shouldStar = ids.some((id) => !(visibleById.get(id)?.isStarred ?? false));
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

  const handleOpenAssistantMessage = useCallback(
    (messageId: string) => {
      setSearchQuery("");
      setQuickReplyIntent(null);
      clearSelection();
      setSelectedMessageId(messageId);

      if (isMobile) {
        setMobilePane("reader");
      }
    },
    [clearSelection, isMobile],
  );

  const handleOpenComposeDraft = useCallback((draft: ComposeMailPrefill) => {
    setComposePrefill(draft);
    setComposeOpen(true);
  }, []);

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

  const remoteBackfillScopeKey = buildFolderScopeKey(
    selectedAccountId,
    activeSyncFolderRole ?? "none",
  );

  const activeFetchOlderEntry = activeSyncFolderRole
    ? fetchingOlderMap[remoteBackfillScopeKey]
    : undefined;

  const isFetchingOlderRemote = activeFetchOlderEntry?.phase === "loading";

  const activeFetchOlderError =
    activeFetchOlderEntry?.phase === "failed"
      ? (activeFetchOlderEntry.error ?? t("sync:pagination.loadOlderError"))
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

      const candidates = scopedFolderStates.filter(
        (state) => state.initialSyncCompleted && state.hasMoreRemote,
      );

      const uidSignature = candidates
        .map((state) => `${state.accountId}:${state.backfillOldestUid ?? "none"}`)
        .join("|");

      const scopeKey = buildFolderScopeKey(selectedAccountId, activeSyncFolderRole);
      const existing = fetchingOlderMap[scopeKey];

      if (existing?.phase === "loading") {
        return;
      }

      const dedupKey = `${scopeKey}:${uidSignature}`;

      if (
        !manual &&
        (autoFetchOlderAttemptedKeysRef.current.has(dedupKey) || existing?.phase === "failed")
      ) {
        return;
      }

      autoFetchOlderAttemptedKeysRef.current.add(dedupKey);

      const targetAccountId =
        selectedAccountId ?? (candidates.length === 1 ? candidates[0]?.accountId : undefined);

      const pendingIds = targetAccountId
        ? [targetAccountId]
        : candidates.map((state) => state.accountId);

      const generation = ++syncGenerationRef.current;
      const startedAt = Date.now();
      clearScopeTimer(fetchOlderTimersRef.current, scopeKey);

      const timer = setTimeout(() => {
        fetchOlderTimersRef.current.delete(scopeKey);
        setFetchingOlderMap((prev) => {
          const current = prev[scopeKey];

          if (!current || current.generation !== generation || current.phase !== "loading") {
            return prev;
          }

          return {
            ...prev,
            [scopeKey]: {
              ...current,
              phase: "settled",
              pendingAccountIds: [],
            },
          };
        });
      }, FOLDER_SYNC_SAFETY_TIMEOUT_MS);

      fetchOlderTimersRef.current.set(scopeKey, timer);

      setFetchingOlderMap((prev) => ({
        ...prev,
        [scopeKey]: {
          phase: "loading",
          generation,
          startedAt,
          pendingAccountIds: pendingIds,
          settledAccountIds: [],
        },
      }));

      const fetchOlderPayload: TriggerAccountSyncInput = {
        folderRole: activeSyncFolderRole,
        fetchOlder: true,
      };

      if (targetAccountId) {
        fetchOlderPayload.accountId = targetAccountId;
      }

      void syncMutation
        .mutateAsync(fetchOlderPayload)
        .then((result) => {
          const relevantErrors = filterRelevantSyncErrors(
            result.errors,
            pendingIds,
            result.acceptedAccounts,
          );

          if (relevantErrors.length > 0) {
            const firstMessage = formatUserFacingSyncError(
              relevantErrors[0]?.message,
              t("sync:pagination.loadOlderError"),
            );

            toast.add({
              id: "sync-status-toast",
              type: "warning",
              title: t("sync:toast.syncWarningTitle", {
                count: relevantErrors.length,
              }),
              description: firstMessage,
            });
          }

          setFetchingOlderMap((prev) =>
            reconcileAcceptedAccountsInMap(
              prev,
              scopeKey,
              generation,
              result,
              fetchOlderTimersRef.current,
            ),
          );
        })
        .catch((cause: unknown) => {
          const safeErr = formatUserFacingSyncError(cause, t("sync:pagination.loadOlderError"));
          setFetchingOlderMap((prev) =>
            failScopeInMap(prev, scopeKey, generation, safeErr, fetchOlderTimersRef.current),
          );
          toast.add({
            id: "sync-status-toast",
            type: "error",
            title: t("sync:toast.syncFailedTitle"),
            description: safeErr,
          });
        });
    },
    [
      activeSyncFolderRole,
      fetchingOlderMap,
      hasMoreRemote,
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
    !isSearchActive && messagesQuery.isFetchNextPageError ? messagesQuery.error : null;

  const listPageError: unknown =
    !isSearchActive && !messagesQuery.isFetchNextPageError ? messagesQuery.error : null;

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

  useEffect(() => {
    if (!selectedMessageId) {
      selectedWasInVisibleListRef.current = null;

      return;
    }

    if (visibleMessages.some((msg) => msg.id === selectedMessageId)) {
      selectedWasInVisibleListRef.current = selectedMessageId;

      return;
    }

    if (
      selectedWasInVisibleListRef.current === selectedMessageId &&
      !unreadOnly &&
      !listLoading &&
      !isInlineSearching
    ) {
      const removedId = selectedMessageId;
      selectedWasInVisibleListRef.current = null;
      queueMicrotask(() => {
        setSelectedMessageId((prev) => (prev === removedId ? null : prev));

        if (isMobile && visibleMessages.length === 0) {
          setMobilePane("list");
        }
      });
    }
  }, [isInlineSearching, isMobile, listLoading, selectedMessageId, unreadOnly, visibleMessages]);

  const handleMessageMissing = useCallback(
    (missingId: string) => {
      queryClient.removeQueries({
        queryKey: tuulikQueryKeys.messageDetail(missingId),
        exact: true,
      });

      if (selectedWasInVisibleListRef.current === missingId) {
        selectedWasInVisibleListRef.current = null;
      }

      setSelectedMessageId((prev) => (prev === missingId ? null : prev));

      if (isMobile && visibleMessages.every((msg) => msg.id === missingId)) {
        setMobilePane("list");
      }
    },
    [isMobile, queryClient, visibleMessages],
  );

  const messageListPane = (
    <MessageListPane
      messages={visibleMessages}
      totalCount={totalCount}
      hasMore={!isSearchActive && Boolean(messagesQuery.hasNextPage)}
      hasMoreRemote={!isSearchActive && hasMoreRemote}
      listViewMode={listViewMode}
      onToggleListViewMode={handleToggleListViewMode}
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
      isFolderLazySyncing={isFolderLazySyncing}
      folderLazySyncError={folderLazySyncError}
      onRetryFolderLazySync={handleRetryFolderLazySync}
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
      onOpenAddAccount={() => setAddAccountOpen(true)}
      onRequestCleanup={openCleanupReview}
      onEmptyTrash={openTrashCleanup}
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
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    type="button"
                    variant="ghost"
                    size="xs"
                    aria-label={t("unsupportedBanner.dismiss")}
                    onClick={() => setUnsupportedBannerDismissed(true)}
                    className="h-6.5 px-1.5 text-[11px]"
                  />
                }
              >
                <XIcon className="size-3.5" aria-hidden="true" />
              </TooltipTrigger>
              <TooltipContent>{t("unsupportedBanner.dismiss")}</TooltipContent>
            </Tooltip>
          </div>
        </div>
      )}
      <SidebarProvider
        className="min-h-0 flex-1 overflow-hidden"
        // SAFETY: CSS custom property `--sidebar-width` is valid at runtime for SidebarProvider styling.
        style={{ "--sidebar-width": "15.25rem" } as CSSProperties}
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
          onSelectFolderScope={handleSelectFolderScope}
          onSelectCategory={handleSelectCategory}
          onOpenCommandPalette={() => setCommandOpen(true)}
          onOpenCompose={() => setComposeOpen(true)}
          onOpenAddAccount={() => setAddAccountOpen(true)}
          onEditAccount={(account) => setEditAccountTarget(account)}
          onSyncAccount={(account) => {
            void syncMutation.mutateAsync({ accountId: account.id }).catch(() => {});
          }}
          onDeleteAccount={(account) => setDeleteAccountTarget(account)}
          batchTriageProgress={batchTriageForPalette.progress}
          isStartingBatchTriage={batchTriageForPalette.isStarting}
          isBatchTriageRunning={batchTriageForPalette.isRunning}
          onStartBatchTriage={(scope) => void batchTriageForPalette.startBatchTriage(scope)}
          onCancelBatchTriage={() => void batchTriageForPalette.cancelBatchTriage()}
          onCreateCategory={() => {
            setCategoryEditorTarget(null);
            setCategoryEditorMode("create");
          }}
          onEditCategory={(cat) => {
            setCategoryEditorTarget(cat);
            setCategoryEditorMode("edit");
          }}
          onDeleteCategory={(cat) => {
            setDeleteCategoryTarget(cat);
          }}
          onOpenNotifications={() => openSettingsAt("notifications")}
          onOpenSettings={() => openSettingsAt("general")}
          onRetryLoad={handleRetryAll}
        />

        <WorkbenchTourBridge />

        <SidebarInset className="min-h-0 min-w-0 flex-1 overflow-hidden">
          {isMobile ? (
            <div className="h-full min-h-0 w-full overflow-hidden">
              {mobilePane === "reader" && activeMessageId ? (
                <ReadingPane
                  messageId={activeMessageId}
                  categoriesById={categoriesById}
                  activeFolder={selectedFolder}
                  hasMessages={visibleMessages.length > 0}
                  onMessageMissing={handleMessageMissing}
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
                  isNarrowDesktopSplit ? "min-w-[min(200px,45%)] shrink" : "shrink-0",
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
                  hasMessages={visibleMessages.length > 0}
                  onMessageMissing={handleMessageMissing}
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
        onOpenApprovals={() => {
          if (transport.openApprovalWindow) {
            void transport.openApprovalWindow();
          } else {
            requestOpenApprovalDialog();
          }
        }}
        onOpenAiRouting={() => openSettingsAt("ai")}
      />

      <ConfirmCleanupDialog
        open={cleanupOpen}
        sessionKey={cleanupSessionKey}
        request={cleanupRequest}
        onOpenChange={setCleanupOpen}
        onCleanupApplied={handleCleanupApplied}
      />

      <ComposeMailDialog
        open={composeOpen}
        onOpenChange={(nextOpen) => {
          setComposeOpen(nextOpen);

          if (!nextOpen) {
            setComposePrefill(null);
          }
        }}
        accounts={accounts}
        defaultAccountId={selectedAccountId}
        initialPrefill={composePrefill}
      />

      <EditAccountDialog
        account={editAccountTarget}
        open={editAccountTarget !== null}
        onOpenChange={(nextOpen) => {
          if (!nextOpen) {
            setEditAccountTarget(null);
          }
        }}
      />

      <DeleteAccountDialog
        target={deleteAccountTarget}
        onClose={() => setDeleteAccountTarget(null)}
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

      <AddAccountDialog open={addAccountOpen} onOpenChange={setAddAccountOpen} />

      <CategoryEditorDialog
        mode={categoryEditorMode}
        target={categoryEditorTarget}
        onClose={() => {
          setCategoryEditorMode(null);
          setCategoryEditorTarget(null);
        }}
      />

      <DeleteCategoryDialog
        target={deleteCategoryTarget}
        categories={categories}
        onClose={() => setDeleteCategoryTarget(null)}
        onDeleted={(deletedId) => {
          if (selectedCategoryId === deletedId) {
            setSelectedCategoryId(null);
          }
        }}
      />

      <CommandPalette
        open={commandOpen}
        onOpenChange={setCommandOpen}
        accounts={accounts}
        categories={categories}
        batchMode={batchMode}
        onSelectFolderScope={handleSelectFolderScope}
        onSelectCategory={handleSelectCategory}
        onSelectSearchHit={handleSelectSearchHit}
        onOpenCompose={() => setComposeOpen(true)}
        onOpenAddAccount={() => setAddAccountOpen(true)}
        onTriggerSync={handleTriggerSync}
        onRunBatchTriage={() => void batchTriageForPalette.startBatchTriage("unclassified")}
        onOpenAiRouting={() => openSettingsAt("ai")}
        onOpenAnalytics={() => openSettingsAt("analytics")}
        onOpenNotifications={() => openSettingsAt("notifications")}
        onOpenRules={() => openSettingsAt("rules")}
        onOpenSettings={() => openSettingsAt("credentials")}
        onReplayOnboardingTour={requestOnboardingTourReplay}
        onToggleBatchMode={handleToggleBatchMode}
      />

      <AssistantDock
        contextSnapshot={{
          activeFolder: selectedFolder,
          activeCategoryId: selectedCategoryId,
          searchQuery: debouncedSearchQuery || null,
          messageId: activeMessageId,
          threadId: activeMessageSummary?.threadId ?? deepLinkDetailQuery.data?.threadId ?? null,
          subject: activeMessageSummary?.subject ?? deepLinkDetailQuery.data?.subject ?? null,
        }}
        onOpenMessage={handleOpenAssistantMessage}
        onOpenComposeDraft={handleOpenComposeDraft}
      />
    </div>
  );
}
