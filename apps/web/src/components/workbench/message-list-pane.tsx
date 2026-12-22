import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  ArrowUpIcon,
  ChevronDownIcon,
  ChevronRightIcon,
  InboxIcon,
  LayersIcon,
  ListIcon,
  SearchIcon,
  SquareCheckIcon,
  Trash2Icon,
  XIcon,
} from "@animateicons/react/lucide";
import { Loader2Icon, RefreshCwIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import { Input } from "@/components/ui/input";
import { SidebarTrigger } from "@/components/ui/sidebar";
import { Skeleton } from "@/components/ui/skeleton";
import { toast } from "@/components/ui/toast";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import { PlusIcon as AnimatedPlusIcon } from "@/lib/animated-icons";
import { formatUserFacingSyncError, getUrgencyMeta } from "@/lib/format";
import { getLocalizedCategoryName, getLocalizedFolderMeta } from "@/lib/i18n-labels";
import {
  foldMessageList,
  type FoldedMessageListItem,
  type MessageListViewMode,
} from "@/lib/message-folding";
import { cn, isNumber } from "@/lib/utils";
import type {
  AccountSummary,
  CategorySummary,
  CleanupAction,
  FolderFilterRole,
  MessageSummary,
} from "@/services/transport";
import { BreezePullRefreshHeader } from "./breeze-pull-refresh";
import { CategoryCleanupBar } from "./category-cleanup-bar";
import type { CleanupPlanRequest } from "./confirm-cleanup-dialog";
import { MessageBatchToolbar } from "./message-batch-toolbar";
import { MessageListRow } from "./message-list-row";
import { type BreezePullRefreshResult, useBreezePullRefresh } from "./use-breeze-pull-refresh";

const TOP_ANCHOR_SILENT_THRESHOLD_PX = 32;
const ESTIMATED_ROW_HEIGHT_PX = 88;
const LOAD_MORE_LOOKAHEAD = 6;
const LIST_VIEW_MODE_STORAGE_KEY = "tuulik.messageListViewMode";

export interface MessageListPaneProps {
  messages: MessageSummary[];
  totalCount: number;
  hasMore: boolean;
  hasMoreRemote?: boolean;
  isFetchingNextPage: boolean;
  isFetchingOlderRemote?: boolean;
  fetchOlderError?: unknown;
  selectedMessageId: string | null;
  activeFolder?: FolderFilterRole;
  activeAccount: AccountSummary | null;
  activeCategory: CategorySummary | null;
  unreadOnly: boolean;
  categoriesById: Map<string, CategorySummary>;
  searchQuery: string;
  isSearching?: boolean;
  batchMode: boolean;
  selectedIds: Set<string>;
  isLoading: boolean;
  isFolderLazySyncing?: boolean;
  folderLazySyncError?: string | null;
  isSyncing: boolean;
  error: unknown;
  nextPageError?: unknown;
  onRetryFolderLazySync?: () => void;
  onSearchChange: (value: string) => void;
  onToggleUnreadOnly: (next: boolean) => void;
  onSelectMessage: (message: MessageSummary) => void;
  onToggleMessageRead: (messageId: string, nextIsRead: boolean) => void;
  onToggleStar?: (messageIds: string[], nextStarred: boolean) => void;
  onArchiveMessages?: (messageIds: string[]) => void;
  onTrashMessages?: (messageIds: string[]) => void;
  onReportSpam?: (messageIds: string[]) => void;
  onRestoreMessages?: (messageIds: string[], fromFolder: FolderFilterRole) => void;
  onMarkNotSpam?: (messageIds: string[]) => void;
  onBatchMarkRead?: (messageIds: string[], nextIsRead: boolean) => void;
  onLoadMore: () => void;
  onFetchOlderRemote?: (manual?: boolean) => void;
  onSync: () => Promise<BreezePullRefreshResult> | BreezePullRefreshResult;
  onToggleBatchMode: () => void;
  onToggleMessageSelection: (messageId: string, checked: boolean) => void;
  onToggleSelectAllVisible: (checked: boolean) => void;
  onClearFilters: () => void;
  onRetry: () => void;
  onOpenAddAccount: () => void;
  onRequestCleanup?: (request: CleanupPlanRequest) => void;
  onEmptyTrash?: () => void;
  listViewMode?: MessageListViewMode;
  onToggleListViewMode?: () => void;
}

export function MessageListPane({
  messages,
  totalCount,
  hasMore,
  hasMoreRemote = false,
  isFetchingNextPage,
  isFetchingOlderRemote = false,
  fetchOlderError = null,
  selectedMessageId,
  activeFolder = "inbox",
  activeAccount,
  activeCategory,
  unreadOnly,
  categoriesById,
  searchQuery,
  isSearching = false,
  batchMode,
  selectedIds,
  isLoading,
  isFolderLazySyncing = false,
  folderLazySyncError = null,
  isSyncing,
  error,
  nextPageError = null,
  onRetryFolderLazySync,
  onSearchChange,
  onToggleUnreadOnly,
  onSelectMessage,
  onToggleMessageRead,
  onToggleStar,
  onArchiveMessages,
  onTrashMessages,
  onReportSpam,
  onRestoreMessages,
  onMarkNotSpam,
  onBatchMarkRead,
  onLoadMore,
  onFetchOlderRemote,
  onSync,
  onToggleBatchMode,
  onToggleMessageSelection,
  onToggleSelectAllVisible,
  onClearFilters,
  onRetry,
  onEmptyTrash,
  onOpenAddAccount,
  onRequestCleanup,
  listViewMode: controlledListViewMode,
  onToggleListViewMode: controlledToggleListViewMode,
}: MessageListPaneProps) {
  const { t } = useTranslation(["list", "sync", "categories", "folders"]);
  const folderMeta = getLocalizedFolderMeta(activeFolder);

  const [internalListViewMode, setInternalListViewMode] = useState<MessageListViewMode>(() => {
    try {
      const saved = localStorage.getItem(LIST_VIEW_MODE_STORAGE_KEY);

      return saved === "flat" ? "flat" : "grouped";
    } catch {
      return "grouped";
    }
  });

  const listViewMode = controlledListViewMode ?? internalListViewMode;

  const [expandedBurstKeys, setExpandedBurstKeys] = useState<Set<string>>(() => new Set());

  const toggleListViewMode = useCallback(() => {
    if (controlledToggleListViewMode) {
      controlledToggleListViewMode();

      return;
    }

    setInternalListViewMode((prev) => {
      const next: MessageListViewMode = prev === "grouped" ? "flat" : "grouped";

      try {
        localStorage.setItem(LIST_VIEW_MODE_STORAGE_KEY, next);
      } catch {
        // Ignore storage quota errors in restricted webviews.
      }

      return next;
    });
  }, [controlledToggleListViewMode]);

  const localizedCategoryName = activeCategory
    ? getLocalizedCategoryName(activeCategory.id, activeCategory.name)
    : null;

  const listViewIcon = useAnimatedIcon({ initial: true, hover: true });

  const scopeTitle = localizedCategoryName
    ? localizedCategoryName
    : activeFolder !== "inbox"
      ? activeAccount
        ? t("pane.accountFolderTitle", {
            account: activeAccount.displayName,
            folder: folderMeta.label,
          })
        : folderMeta.label
      : activeAccount
        ? activeAccount.displayName
        : t("pane.unifiedInboxTitle");

  const activeCategoryUrgency = activeCategory
    ? getUrgencyMeta(activeCategory.defaultUrgency)
    : null;

  const activeCategoryUrgencyLabel = activeCategory
    ? (() => {
        switch (activeCategory.defaultUrgency) {
          case "instant":
            return t("urgencyZh.instant");
          case "digest":
            return t("urgencyZh.digest");
          case "silent":
            return t("urgencyZh.silent");
          default:
            return t("urgencyZh.fallback");
        }
      })()
    : "";

  const scopeSubtitle = activeCategoryUrgency
    ? `${activeCategoryUrgency.shortLabel} · ${activeCategoryUrgencyLabel}`
    : activeFolder !== "inbox"
      ? activeAccount
        ? t("pane.accountFolderShortcutsSubtitle", {
            accountEmail: activeAccount.email,
            folder: folderMeta.label,
          })
        : t("pane.folderShortcutsSubtitle", { folder: folderMeta.label })
      : activeAccount
        ? activeAccount.email
        : t("pane.unifiedInboxSubtitle");

  const hasSecondaryFilters = Boolean(
    activeAccount || activeCategory || unreadOnly || searchQuery.trim().length > 0,
  );

  const hasActiveFilters = hasSecondaryFilters || activeFolder !== "inbox";

  const allVisibleSelected =
    messages.length > 0 && messages.every((msg) => selectedIds.has(msg.id));

  const selectedMessages = useMemo(
    () => messages.filter((msg) => selectedIds.has(msg.id)),
    [messages, selectedIds],
  );

  const showBatchToolbar = batchMode || selectedIds.size > 0;
  const trimmedSearch = searchQuery.trim();
  const isSearchActive = trimmedSearch.length > 0;
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const [newTopCount, setNewTopCount] = useState(0);
  const batchModeIcon = useAnimatedIcon({ initial: true, hover: true });
  const newTopIcon = useAnimatedIcon({ initial: true, hover: true });
  const clearSearchIcon = useAnimatedIcon({ initial: true, hover: true });
  const emptyTrashIcon = useAnimatedIcon({ initial: true, hover: true });
  const addAccountEmptyIcon = useAnimatedIcon({ initial: true, hover: true });

  const filterResetKey = `${activeFolder}|${activeAccount?.id ?? "all"}|${activeCategory?.id ?? "all"}|${unreadOnly ? 1 : 0}|${trimmedSearch}`;
  const prevFilterKeyRef = useRef(filterResetKey);
  const prevMessageIdsRef = useRef<string[]>(messages.map((m) => m.id));
  const lastScrollTopRef = useRef(0);
  const anchorSnapshotRef = useRef<{ id: string; delta: number } | null>(null);

  const pullRefresh = useBreezePullRefresh({
    scrollRef,
    isSyncing,
    disabled: isLoading || Boolean(error) || isSearchActive,
    onRefresh: onSync,
  });

  const foldedItems = useMemo<FoldedMessageListItem[]>(
    () =>
      foldMessageList(messages, {
        viewMode: listViewMode,
        isSearchActive,
      }),
    [messages, listViewMode, isSearchActive],
  );

  const virtualizer = useVirtualizer({
    count: foldedItems.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => ESTIMATED_ROW_HEIGHT_PX,
    overscan: 6,
    useFlushSync: false,
    initialRect: { width: 360, height: 640 },
    getItemKey: (index) => foldedItems[index]?.key ?? index,
    observeElementRect: (instance, cb) => {
      const el = instance.scrollElement;

      if (!el) {
        return;
      }

      const emitRect = (width: number, height: number) => {
        cb({
          width: width > 0 ? Math.round(width) : 360,
          height: height > 0 ? Math.round(height) : 640,
        });
      };

      const rect = el.getBoundingClientRect();
      emitRect(el.clientWidth || rect.width, el.clientHeight || rect.height);

      if (typeof ResizeObserver === "undefined") {
        return;
      }

      const ro = new ResizeObserver((entries) => {
        const entry = entries[0];

        if (!entry) {
          return;
        }

        emitRect(entry.contentRect.width, entry.contentRect.height);
      });

      ro.observe(el);

      return () => ro.disconnect();
    },
    measureElement: (element, entry, instance) => {
      const boxHeight = entry?.borderBoxSize?.[0]?.blockSize;

      const fallbackDomHeight =
        element.getBoundingClientRect().height ||
        (element instanceof HTMLElement ? element.offsetHeight : 0);

      const measured =
        isNumber(boxHeight) && boxHeight > 0 ? Math.round(boxHeight) : fallbackDomHeight;

      if (measured > 0) {
        return measured;
      }

      const index = instance.indexFromElement(element);

      return instance.options.estimateSize(index);
    },
  });

  const virtualItems = virtualizer.getVirtualItems();
  const lastVirtualIndex = virtualItems[virtualItems.length - 1]?.index ?? -1;

  // Auto-load next cursor page (or remote older mail backfill) when approaching the bottom 6 virtual rows.
  useEffect(() => {
    if (
      lastVirtualIndex < 0 ||
      lastVirtualIndex < messages.length - LOAD_MORE_LOOKAHEAD ||
      isLoading ||
      isSearchActive
    ) {
      return;
    }

    if (hasMore && !isFetchingNextPage && !nextPageError) {
      onLoadMore();

      return;
    }

    if (
      !hasMore &&
      hasMoreRemote &&
      !isFetchingOlderRemote &&
      !isSyncing &&
      !fetchOlderError &&
      onFetchOlderRemote &&
      (scrollRef.current?.scrollTop ?? 0) > 0
    ) {
      onFetchOlderRemote(false);
    }
  }, [
    fetchOlderError,
    hasMore,
    hasMoreRemote,
    isFetchingNextPage,
    isFetchingOlderRemote,
    isLoading,
    isSearchActive,
    isSyncing,
    lastVirtualIndex,
    messages.length,
    nextPageError,
    onFetchOlderRemote,
    onLoadMore,
  ]);

  const captureAnchorSnapshot = useCallback(
    (el: HTMLDivElement, currentMessages: MessageSummary[]) => {
      const currentScrollTop = el.scrollTop;
      lastScrollTopRef.current = currentScrollTop;

      if (currentScrollTop <= TOP_ANCHOR_SILENT_THRESHOLD_PX) {
        anchorSnapshotRef.current = null;
        setNewTopCount((prev) => (prev === 0 ? prev : 0));

        return;
      }

      const items = virtualizer.getVirtualItems();
      const firstVisible = items.find((item) => item.end > currentScrollTop) ?? items[0];
      const anchorMsg = firstVisible ? currentMessages[firstVisible.index] : undefined;

      if (firstVisible && anchorMsg) {
        anchorSnapshotRef.current = {
          id: anchorMsg.id,
          delta: currentScrollTop - firstVisible.start,
        };
      }
    },
    [virtualizer],
  );

  // Reset scroll on scope switches & preserve anchor row on top insertions.
  useLayoutEffect(() => {
    const el = scrollRef.current;
    const nextIds = messages.map((m) => m.id);

    if (prevFilterKeyRef.current !== filterResetKey) {
      prevFilterKeyRef.current = filterResetKey;
      prevMessageIdsRef.current = nextIds;
      lastScrollTopRef.current = 0;
      anchorSnapshotRef.current = null;
      setNewTopCount(0);

      if (el) {
        el.scrollTop = 0;
        el.dispatchEvent(new Event("scroll"));
      }

      return;
    }

    const prevIds = prevMessageIdsRef.current;
    prevMessageIdsRef.current = nextIds;

    if (!el || isSearchActive || prevIds.length === 0 || nextIds.length === 0) {
      if (el) {
        captureAnchorSnapshot(el, messages);
      }

      return;
    }

    const prevIdSet = new Set(prevIds);
    const nextIdSet = new Set(nextIds);
    const firstSurvivingPrevId = prevIds.find((id) => nextIdSet.has(id));
    let insertedTopCount = 0;

    if (firstSurvivingPrevId) {
      const survivingIndex = nextIds.indexOf(firstSurvivingPrevId);

      for (let i = 0; i < survivingIndex; i += 1) {
        const candidateId = nextIds[i];

        if (candidateId && !prevIdSet.has(candidateId)) {
          insertedTopCount += 1;
        }
      }
    }

    const prevScrollTop = lastScrollTopRef.current;
    const anchor = anchorSnapshotRef.current;

    if (insertedTopCount > 0 && prevScrollTop > TOP_ANCHOR_SILENT_THRESHOLD_PX && anchor) {
      const nextAnchorIndex = nextIds.indexOf(anchor.id);

      if (nextAnchorIndex >= 0) {
        let anchorStart = virtualizer.measurementsCache[nextAnchorIndex]?.start;

        if (anchorStart === undefined) {
          anchorStart = 0;

          for (let i = 0; i < nextAnchorIndex; i += 1) {
            const key = nextIds[i] ?? i;
            anchorStart += virtualizer.itemSizeCache.get(key) ?? ESTIMATED_ROW_HEIGHT_PX;
          }
        }

        const targetScrollTop = Math.max(0, anchorStart + anchor.delta);
        el.scrollTop = targetScrollTop;
        lastScrollTopRef.current = targetScrollTop;
        el.dispatchEvent(new Event("scroll"));
        anchorSnapshotRef.current = {
          id: anchor.id,
          delta: anchor.delta,
        };
      }

      setNewTopCount((prev) => prev + insertedTopCount);

      return;
    }

    captureAnchorSnapshot(el, messages);
  }, [captureAnchorSnapshot, filterResetKey, isSearchActive, messages, virtualizer]);

  const handleScrollViewport = useCallback(() => {
    const el = scrollRef.current;

    if (!el) {
      return;
    }

    captureAnchorSnapshot(el, messages);
  }, [captureAnchorSnapshot, messages]);

  const handleJumpToTop = useCallback(() => {
    const el = scrollRef.current;
    setNewTopCount(0);
    lastScrollTopRef.current = 0;
    anchorSnapshotRef.current = null;

    if (el) {
      el.scrollTop = 0;
      el.dispatchEvent(new Event("scroll"));
    }
  }, []);

  const handleListKeyDown = useCallback(
    (event: KeyboardEvent<HTMLUListElement>) => {
      if (messages.length === 0) {
        return;
      }

      if (event.key !== "ArrowDown" && event.key !== "ArrowUp") {
        return;
      }

      // Ignore arrow key events originating from batch checkboxes or row quick-action buttons.
      const targetEl = event.target instanceof HTMLElement ? event.target : null;

      if (targetEl?.closest('[role="checkbox"], input[type="checkbox"], [data-row-action]')) {
        return;
      }

      event.preventDefault();
      const currentIndex = messages.findIndex((msg) => msg.id === selectedMessageId);

      const nextIndex =
        event.key === "ArrowDown"
          ? Math.min(messages.length - 1, currentIndex < 0 ? 0 : currentIndex + 1)
          : Math.max(0, currentIndex < 0 ? 0 : currentIndex - 1);

      const nextMessage = messages[nextIndex];

      if (nextMessage) {
        onSelectMessage(nextMessage);
        virtualizer.scrollToIndex(nextIndex, { align: "auto" });

        const focusRowButton = () => {
          const btn = scrollRef.current?.querySelector<HTMLButtonElement>(
            `button[data-message-id="${CSS.escape(nextMessage.id)}"]`,
          );

          btn?.focus();
        };

        const immediate = scrollRef.current?.querySelector<HTMLButtonElement>(
          `button[data-message-id="${CSS.escape(nextMessage.id)}"]`,
        );

        if (immediate) {
          immediate.focus();
        } else {
          requestAnimationFrame(focusRowButton);
        }
      }
    },
    [messages, onSelectMessage, selectedMessageId, virtualizer],
  );

  const triggerSelectedCleanup = useCallback(
    (action: CleanupAction, actionLabel: string) => {
      const selectedList = Array.from(selectedIds);

      if (selectedList.length === 0) {
        return;
      }

      if (onRequestCleanup) {
        onRequestCleanup({
          scope: "selectedMessages",
          accountId: activeAccount?.id ?? null,
          categoryId: activeCategory?.id ?? null,
          messageIds: selectedList,
          action,
          scopeLabel: t("pane.selectedScopeLabel", {
            count: selectedList.length,
          }),
        });

        return;
      }

      toast.add({
        type: "info",
        title: t("pane.previewToastTitle", { action: actionLabel }),
        description: t("pane.previewToastDescription", {
          count: selectedIds.size,
        }),
      });
    },
    [activeAccount?.id, activeCategory?.id, onRequestCleanup, selectedIds, t],
  );

  const handleExpungeRowMessage = useCallback(
    (message: MessageSummary) => {
      onRequestCleanup?.({
        scope: "selectedMessages",
        accountId: activeAccount?.id ?? null,
        categoryId: activeCategory?.id ?? null,
        messageIds: [message.id],
        action: "expunge",
        scopeLabel: t("pane.expungeScopeLabel", { subject: message.subject }),
      });
    },
    [activeAccount?.id, activeCategory?.id, onRequestCleanup, t],
  );

  const categoryList = useMemo(() => Array.from(categoriesById.values()), [categoriesById]);

  return (
    <section
      aria-label={t("pane.regionLabel")}
      className="flex h-full min-h-0 min-w-0 flex-col bg-background"
    >
      {/* Header */}
      <header className="flex min-w-0 shrink-0 flex-col gap-2 border-b border-border px-3 py-2.5">
        <div className="flex min-w-0 flex-wrap items-center justify-between gap-2">
          <div className="flex min-w-0 flex-1 items-center gap-2">
            <Tooltip>
              <TooltipTrigger
                render={
                  <SidebarTrigger className="shrink-0" aria-label={t("pane.toggleSidebar")} />
                }
              />
              <TooltipContent side="bottom">{t("pane.toggleSidebar")}</TooltipContent>
            </Tooltip>
            <div className="min-w-0">
              <div className="flex items-center gap-2">
                <h1 className="truncate text-sm font-semibold tracking-tight text-foreground">
                  {scopeTitle}
                </h1>
                <span
                  aria-label={t("pane.totalCountLabel", { count: totalCount })}
                  className="shrink-0 text-xs tabular-nums text-muted-foreground"
                >
                  {totalCount}
                </span>
              </div>
              <p className="truncate text-[11px] text-muted-foreground">{scopeSubtitle}</p>
            </div>
          </div>

          <div className="flex min-w-0 shrink-0 flex-wrap items-center gap-1">
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-disabled={isSyncing}
                    aria-busy={isSyncing}
                    aria-label={
                      isSyncing ? t("sync:toolbar.syncingLabel") : t("sync:toolbar.syncLabel")
                    }
                    onClick={() => {
                      if (isSyncing) {
                        return;
                      }

                      void onSync();
                    }}
                    className={cn(isSyncing && "cursor-default opacity-70")}
                  />
                }
              >
                <RefreshCwIcon
                  className={cn("size-3.5", isSyncing && "animate-spin")}
                  aria-hidden="true"
                />
              </TooltipTrigger>
              <TooltipContent side="bottom">
                {isSyncing ? t("sync:toolbar.syncingTooltip") : t("sync:toolbar.syncTooltip")}
              </TooltipContent>
            </Tooltip>

            <Button
              type="button"
              variant={batchMode ? "secondary" : "ghost"}
              size="sm"
              aria-pressed={batchMode}
              onClick={onToggleBatchMode}
              {...batchModeIcon.triggerProps}
              className="h-7 gap-1.5 px-2 text-xs"
            >
              <SquareCheckIcon size={14} className="size-3.5" {...batchModeIcon.iconProps} />
              <span className="hidden sm:inline">
                {batchMode ? t("pane.exitBatch") : t("pane.enterBatch")}
              </span>
            </Button>
          </div>
        </div>

        {/* Search input & Unread-only toggle */}
        <div className="flex min-w-0 flex-wrap items-center gap-1.5">
          <div className="relative min-w-36 flex-1">
            <SearchIcon
              aria-hidden="true"
              className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted-foreground"
            />
            <Input
              type="search"
              value={searchQuery}
              onChange={(event) => onSearchChange(event.currentTarget.value)}
              placeholder={t("pane.searchPlaceholder")}
              aria-label={t("pane.searchAriaLabel")}
              className="h-8 bg-muted/40 pl-8 pr-8 text-xs shadow-none [&::-webkit-search-cancel-button]:hidden [&::-webkit-search-decoration]:hidden"
            />
            {isSearching ? (
              <Loader2Icon
                aria-hidden="true"
                className="pointer-events-none absolute top-1/2 right-2.5 size-3.5 -translate-y-1/2 animate-spin text-muted-foreground"
              />
            ) : (
              searchQuery && (
                <Tooltip>
                  <TooltipTrigger
                    render={
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon-xs"
                        aria-label={t("pane.clearSearch")}
                        onClick={() => onSearchChange("")}
                        {...clearSearchIcon.triggerProps}
                        className="absolute top-1/2 right-1 -translate-y-1/2"
                      />
                    }
                  >
                    <XIcon size={12} className="size-3" {...clearSearchIcon.iconProps} />
                  </TooltipTrigger>
                  <TooltipContent side="bottom">{t("pane.clearSearch")}</TooltipContent>
                </Tooltip>
              )
            )}
          </div>

          <Button
            type="button"
            variant={unreadOnly ? "secondary" : "outline"}
            size="sm"
            aria-pressed={unreadOnly}
            onClick={() => onToggleUnreadOnly(!unreadOnly)}
            className="h-8 shrink-0 gap-1.5 px-2.5 text-xs"
          >
            <span
              aria-hidden="true"
              className={cn(
                "size-1.5 rounded-full",
                unreadOnly ? "bg-primary" : "bg-muted-foreground/50",
              )}
            />
            <span>{t("pane.unreadOnly")}</span>
          </Button>
          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant={listViewMode === "grouped" ? "secondary" : "outline"}
                  size="icon-sm"
                  aria-label={listViewMode === "grouped" ? "切换为平铺视图" : "切换为折叠视图"}
                  aria-pressed={listViewMode === "grouped"}
                  onClick={toggleListViewMode}
                  className="h-8 w-8 shrink-0"
                  {...listViewIcon.triggerProps}
                />
              }
            >
              {listViewMode === "grouped" ? (
                <LayersIcon size={14} className="size-3.5" {...listViewIcon.iconProps} />
              ) : (
                <ListIcon size={14} className="size-3.5" {...listViewIcon.iconProps} />
              )}
            </TooltipTrigger>
            <TooltipContent side="bottom">
              {listViewMode === "grouped" ? "当前：会话与同源折叠" : "当前：平铺列表"}
            </TooltipContent>
          </Tooltip>
        </div>

        {/* Active filter indicators */}
        {(activeFolder !== "inbox" || activeAccount || activeCategory || unreadOnly) && (
          <div className="flex min-w-0 flex-wrap items-center gap-1.5">
            {activeFolder !== "inbox" && (
              <Badge variant="secondary" className="h-5 gap-1 rounded-md px-1.5 text-[11px]">
                {t("pane.filterFolder", { label: folderMeta.label })}
              </Badge>
            )}
            {activeAccount && (
              <Badge variant="secondary" className="h-5 gap-1 rounded-md px-1.5 text-[11px]">
                {t("pane.filterAccount", { name: activeAccount.displayName })}
              </Badge>
            )}
            {localizedCategoryName && (
              <Badge variant="secondary" className="h-5 gap-1 rounded-md px-1.5 text-[11px]">
                {t("pane.filterCategory", { name: localizedCategoryName })}
              </Badge>
            )}
            {unreadOnly && (
              <Badge variant="secondary" className="h-5 gap-1 rounded-md px-1.5 text-[11px]">
                {t("pane.filterUnread")}
              </Badge>
            )}
            <Button
              type="button"
              variant="link"
              size="xs"
              onClick={onClearFilters}
              className="h-5 px-1 text-[11px] text-muted-foreground hover:text-foreground"
            >
              {t("pane.clearFilters")}
            </Button>
            {activeFolder === "trash" && onEmptyTrash && (
              <Button
                type="button"
                variant="outline"
                size="xs"
                disabled={totalCount === 0}
                onClick={onEmptyTrash}
                {...emptyTrashIcon.triggerProps}
                className="ml-auto h-6 gap-1 border-destructive/30 px-2 text-[11px] text-destructive hover:bg-destructive/10 hover:text-destructive"
              >
                <Trash2Icon size={12} className="size-3" {...emptyTrashIcon.iconProps} />
                <span>{t("pane.emptyTrash")}</span>
              </Button>
            )}
          </div>
        )}
      </header>

      {/* Category & Inbox Cleanup Bar */}
      {onRequestCleanup && (activeCategory !== null || selectedIds.size > 0) && (
        <CategoryCleanupBar
          activeAccount={activeAccount}
          activeCategory={activeCategory}
          selectedIds={selectedIds}
          activeMessageId={selectedMessageId}
          onRequestCleanup={onRequestCleanup}
        />
      )}

      {/* Batch selection action bar */}
      {showBatchToolbar && (
        <MessageBatchToolbar
          activeFolder={activeFolder}
          allVisibleSelected={allVisibleSelected}
          selectedIds={selectedIds}
          selectedMessages={selectedMessages}
          onToggleSelectAllVisible={onToggleSelectAllVisible}
          onArchiveMessages={onArchiveMessages}
          onTrashMessages={onTrashMessages}
          onReportSpam={onReportSpam}
          onRestoreMessages={onRestoreMessages}
          onMarkNotSpam={onMarkNotSpam}
          onToggleStar={onToggleStar}
          onBatchMarkRead={onBatchMarkRead}
          onTriggerSelectedCleanup={triggerSelectedCleanup}
        />
      )}

      {/* Pure SVG breeze pull-to-refresh indicator */}
      <BreezePullRefreshHeader
        phase={pullRefresh.phase}
        pullDistance={pullRefresh.pullDistance}
        fetchedCount={pullRefresh.fetchedCount}
        reducedMotion={pullRefresh.reducedMotion}
      />

      {/* List content with Loading / Error / Empty states & Virtual Scroll */}
      <div className="relative min-h-0 flex-1">
        {newTopCount > 0 && (
          <div className="pointer-events-none absolute inset-x-0 top-2 z-20 flex justify-center px-3">
            <Button
              type="button"
              size="xs"
              variant="secondary"
              onClick={handleJumpToTop}
              {...newTopIcon.triggerProps}
              className="pointer-events-auto h-7 gap-1 rounded-full border border-border/80 bg-background/95 px-3 text-[11px] font-medium shadow-sm backdrop-blur-sm hover:bg-accent"
            >
              <ArrowUpIcon size={12} className="size-3" {...newTopIcon.iconProps} />
              <span>{t("pane.newTopBanner", { count: newTopCount })}</span>
            </Button>
          </div>
        )}

        <div
          ref={scrollRef}
          data-testid="message-list-scroll"
          onScroll={handleScrollViewport}
          className="h-full min-h-0 overflow-y-auto overscroll-y-contain"
        >
          {isLoading ||
          (isSearchActive && isSearching && messages.length === 0) ||
          (!isSearchActive && isFolderLazySyncing && messages.length === 0) ? (
            <div
              className="space-y-3 p-3"
              role="status"
              aria-label={
                !isSearchActive && isFolderLazySyncing
                  ? t("sync:folderSync.loadingAriaLabel", {
                      folder: folderMeta.label,
                    })
                  : t("pane.loadingLabel")
              }
            >
              {!isSearchActive && isFolderLazySyncing && (
                <div
                  data-testid="folder-lazy-sync-loading"
                  className="flex items-center justify-center gap-2 rounded-lg border border-border/60 bg-muted/35 px-3 py-2.5 text-xs text-muted-foreground"
                >
                  <Loader2Icon
                    className="size-3.5 shrink-0 animate-spin text-primary"
                    aria-hidden="true"
                  />
                  <span>{t("sync:folderSync.loadingBanner")}</span>
                </div>
              )}
              {Array.from({ length: 5 }).map((_, index) => (
                <div key={index} className="space-y-2 rounded-lg border border-border/60 p-3">
                  <div className="flex items-center justify-between gap-2">
                    <Skeleton className="h-3.5 w-28" />
                    <Skeleton className="h-3 w-10" />
                  </div>
                  <Skeleton className="h-3.5 w-4/5" />
                  <Skeleton className="h-3 w-full" />
                </div>
              ))}
            </div>
          ) : !isSearchActive && folderLazySyncError && messages.length === 0 ? (
            <Empty className="min-h-72 border-0 py-12">
              <EmptyHeader>
                <EmptyMedia variant="icon">
                  <InboxIcon className="size-5 text-muted-foreground" aria-hidden="true" />
                </EmptyMedia>
                <EmptyTitle className="text-sm">{t("sync:folderSync.failedTitle")}</EmptyTitle>
                <EmptyDescription className="text-xs">
                  {formatUserFacingSyncError(
                    folderLazySyncError,
                    t("sync:folderSync.failedDescription"),
                  )}
                </EmptyDescription>
              </EmptyHeader>
              {onRetryFolderLazySync && (
                <EmptyContent>
                  <Button type="button" variant="outline" size="sm" onClick={onRetryFolderLazySync}>
                    <RefreshCwIcon className="size-3.5" aria-hidden="true" />
                    {t("sync:folderSync.retry")}
                  </Button>
                </EmptyContent>
              )}
            </Empty>
          ) : error && messages.length === 0 ? (
            <Empty className="min-h-72 border-0 py-12">
              <EmptyHeader>
                <EmptyMedia variant="icon">
                  <InboxIcon className="size-5 text-muted-foreground" aria-hidden="true" />
                </EmptyMedia>
                <EmptyTitle className="text-sm">{t("sync:listError.emptyTitle")}</EmptyTitle>
                <EmptyDescription className="text-xs">
                  {formatUserFacingSyncError(error, t("sync:listError.emptyDescription"))}
                </EmptyDescription>
              </EmptyHeader>
              <EmptyContent>
                <Button type="button" variant="outline" size="sm" onClick={onRetry}>
                  <RefreshCwIcon className="size-3.5" aria-hidden="true" />
                  {t("sync:listError.retry")}
                </Button>
              </EmptyContent>
            </Empty>
          ) : messages.length === 0 ? (
            <Empty className="min-h-72 border-0 py-12">
              <EmptyHeader>
                <EmptyMedia variant="icon">
                  <InboxIcon className="size-5" aria-hidden="true" />
                </EmptyMedia>
                <EmptyTitle className="text-sm">
                  {hasSecondaryFilters
                    ? t("pane.emptyFilteredTitle")
                    : activeFolder !== "inbox"
                      ? folderMeta.emptyTitle
                      : t("pane.emptyInboxTitle")}
                </EmptyTitle>
                <EmptyDescription className="text-xs">
                  {hasSecondaryFilters
                    ? t("pane.emptyFilteredDescription")
                    : activeFolder !== "inbox"
                      ? folderMeta.emptyDescription
                      : t("pane.emptyInboxDescription")}
                </EmptyDescription>
              </EmptyHeader>
              <EmptyContent>
                <div className="flex flex-wrap items-center justify-center gap-2">
                  {hasActiveFilters && (
                    <Button type="button" variant="outline" size="sm" onClick={onClearFilters}>
                      {t("pane.backToUnifiedInbox")}
                    </Button>
                  )}
                  <Button
                    type="button"
                    variant={hasActiveFilters ? "ghost" : "default"}
                    size="sm"
                    onClick={onOpenAddAccount}
                    {...addAccountEmptyIcon.triggerProps}
                  >
                    <AnimatedPlusIcon
                      size={14}
                      className="size-3.5"
                      {...addAccountEmptyIcon.iconProps}
                    />
                    {t("pane.addAccount")}
                  </Button>
                </div>
              </EmptyContent>
            </Empty>
          ) : (
            <>
              {!isSearchActive && isFolderLazySyncing && (
                <div
                  data-testid="folder-lazy-sync-banner"
                  role="status"
                  className="flex items-center gap-2 border-b border-border/60 bg-muted/40 px-3 py-2 text-xs text-muted-foreground"
                >
                  <Loader2Icon
                    className="size-3.5 shrink-0 animate-spin text-primary"
                    aria-hidden="true"
                  />
                  <span>{t("sync:folderSync.partialLoadingBanner")}</span>
                </div>
              )}
              <ul
                aria-label={t("pane.threadListLabel")}
                onKeyDown={handleListKeyDown}
                style={{ height: `${virtualizer.getTotalSize()}px` }}
                className="relative w-full"
              >
                {virtualItems.map((virtualItem) => {
                  const folded = foldedItems[virtualItem.index];

                  if (!folded) {
                    return null;
                  }

                  const message = folded.kind === "burst" ? folded.primary : folded.message;

                  if (folded.kind === "burst") {
                    const isBurstOpen = expandedBurstKeys.has(folded.key);
                    const restIds = folded.items.slice(1).map((m) => m.id);

                    return (
                      <li
                        key={virtualItem.key}
                        ref={virtualizer.measureElement}
                        data-index={virtualItem.index}
                        style={{
                          position: "absolute",
                          top: 0,
                          left: 0,
                          width: "100%",
                          transform: `translateY(${virtualItem.start}px)`,
                        }}
                        className="border-b border-border/70 bg-muted/20"
                      >
                        <div className="flex items-center justify-between gap-2 px-3 py-2 text-xs">
                          <button
                            type="button"
                            onClick={() =>
                              setExpandedBurstKeys((prev) => {
                                const next = new Set(prev);

                                if (next.has(folded.key)) {
                                  next.delete(folded.key);
                                } else {
                                  next.add(folded.key);
                                }

                                return next;
                              })
                            }
                            className="flex min-w-0 flex-1 items-center gap-2 text-left"
                          >
                            {isBurstOpen ? (
                              <ChevronDownIcon className="size-3.5 shrink-0 text-muted-foreground" />
                            ) : (
                              <ChevronRightIcon className="size-3.5 shrink-0 text-muted-foreground" />
                            )}
                            <Badge variant="secondary" className="h-4.5 px-1.5 text-[10px]">
                              ×{folded.count}
                            </Badge>
                            <span className="truncate font-medium text-foreground">
                              {folded.primary.fromName || folded.primary.fromEmail}
                            </span>
                            <span className="truncate text-muted-foreground">
                              {folded.primary.subject}
                            </span>
                          </button>
                          {isBurstOpen && onTrashMessages && restIds.length > 0 && (
                            <Tooltip>
                              <TooltipTrigger
                                render={
                                  <Button
                                    type="button"
                                    size="xs"
                                    variant="outline"
                                    onClick={() => onTrashMessages(restIds)}
                                    className="h-6 shrink-0 px-2 text-[10px]"
                                  />
                                }
                              >
                                保留最新，清理其余 {restIds.length} 封
                              </TooltipTrigger>
                              <TooltipContent side="left">
                                保留最新一封，将本组其余 {restIds.length} 封移入回收站
                              </TooltipContent>
                            </Tooltip>
                          )}
                        </div>
                        {isBurstOpen && (
                          <ul className="border-t border-border/50 bg-background pl-4">
                            {folded.items.map((sub) => (
                              <MessageListRow
                                key={sub.id}
                                message={sub}
                                activeFolder={activeFolder}
                                isSelected={sub.id === selectedMessageId}
                                isChecked={selectedIds.has(sub.id)}
                                forceShowCheckbox={batchMode || selectedIds.size > 0}
                                categoryMeta={categoriesById.get(sub.categoryId)}
                                categoryList={categoryList}
                                onSelectMessage={onSelectMessage}
                                onToggleMessageSelection={onToggleMessageSelection}
                                onToggleMessageRead={onToggleMessageRead}
                                onToggleStar={onToggleStar}
                                onArchiveMessages={onArchiveMessages}
                                onTrashMessages={onTrashMessages}
                                onReportSpam={onReportSpam}
                                onRestoreMessages={onRestoreMessages}
                                onMarkNotSpam={onMarkNotSpam}
                                onExpungeMessage={
                                  onRequestCleanup ? handleExpungeRowMessage : undefined
                                }
                              />
                            ))}
                          </ul>
                        )}
                      </li>
                    );
                  }

                  return (
                    <MessageListRow
                      key={virtualItem.key}
                      dataIndex={virtualItem.index}
                      measureRef={virtualizer.measureElement}
                      offsetY={virtualItem.start}
                      message={message}
                      activeFolder={activeFolder}
                      isSelected={message.id === selectedMessageId}
                      isChecked={selectedIds.has(message.id)}
                      forceShowCheckbox={batchMode || selectedIds.size > 0}
                      categoryMeta={categoriesById.get(message.categoryId)}
                      categoryList={categoryList}
                      onSelectMessage={onSelectMessage}
                      onToggleMessageSelection={onToggleMessageSelection}
                      onToggleMessageRead={onToggleMessageRead}
                      onToggleStar={onToggleStar}
                      onArchiveMessages={onArchiveMessages}
                      onTrashMessages={onTrashMessages}
                      onReportSpam={onReportSpam}
                      onRestoreMessages={onRestoreMessages}
                      onMarkNotSpam={onMarkNotSpam}
                      onExpungeMessage={onRequestCleanup ? handleExpungeRowMessage : undefined}
                    />
                  );
                })}
              </ul>

              {(hasMore || hasMoreRemote || Boolean(nextPageError)) && !isSearchActive && (
                <div
                  data-testid="list-pagination-sentinel"
                  className="flex flex-col items-center gap-1.5 border-t border-border/60 px-3 py-3"
                >
                  <span className="text-[11px] tabular-nums text-muted-foreground">
                    {t("pane.loadedCount", {
                      loaded: messages.length,
                      total: totalCount,
                    })}
                  </span>
                  {nextPageError ? (
                    <div className="flex flex-col items-center gap-1.5">
                      <span className="text-xs text-muted-foreground">
                        {formatUserFacingSyncError(
                          nextPageError,
                          t("sync:pagination.loadMoreError"),
                        )}
                      </span>
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        onClick={onLoadMore}
                        className="h-7 gap-1.5 px-3 text-xs"
                      >
                        <RefreshCwIcon className="size-3" aria-hidden="true" />
                        {t("pane.retryLoadMore")}
                      </Button>
                    </div>
                  ) : isFetchingNextPage ? (
                    <div className="flex items-center gap-1.5 text-xs text-muted-foreground">
                      <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
                      <span>{t("pane.loadingMore")}</span>
                    </div>
                  ) : hasMore ? (
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      onClick={onLoadMore}
                      className="h-7 gap-1.5 px-3 text-xs"
                    >
                      {t("pane.loadMore")}
                    </Button>
                  ) : isFetchingOlderRemote ? (
                    <div className="flex items-center gap-1.5 text-xs text-muted-foreground">
                      <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
                      <span>{t("sync:pagination.fetchingOlder")}</span>
                    </div>
                  ) : fetchOlderError && hasMoreRemote && onFetchOlderRemote ? (
                    <div className="flex flex-col items-center gap-1.5">
                      <span className="text-xs text-muted-foreground">
                        {formatUserFacingSyncError(
                          fetchOlderError,
                          t("sync:pagination.loadOlderError"),
                        )}
                      </span>
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        onClick={() => onFetchOlderRemote(true)}
                        className="h-7 gap-1.5 px-3 text-xs"
                      >
                        <RefreshCwIcon className="size-3" aria-hidden="true" />
                        {t("sync:pagination.retryOlder")}
                      </Button>
                    </div>
                  ) : hasMoreRemote && onFetchOlderRemote ? (
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      onClick={() => onFetchOlderRemote(true)}
                      className="h-7 gap-1.5 px-3 text-xs"
                    >
                      {t("sync:pagination.loadOlder")}
                    </Button>
                  ) : null}
                </div>
              )}
            </>
          )}
        </div>
      </div>
    </section>
  );
}
