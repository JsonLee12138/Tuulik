import { useCallback, useMemo, type KeyboardEvent } from "react";
import {
  CheckSquareIcon,
  InboxIcon,
  Loader2Icon,
  PlusIcon,
  RefreshCwIcon,
  SearchIcon,
  XIcon,
} from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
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
import { ScrollArea } from "@/components/ui/scroll-area";
import { SidebarTrigger } from "@/components/ui/sidebar";
import { Skeleton } from "@/components/ui/skeleton";
import { toast } from "@/components/ui/toast";
import { getFolderMeta, getUrgencyMeta } from "@/lib/format";
import { cn } from "@/lib/utils";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import type {
  AccountSummary,
  CategorySummary,
  CleanupAction,
  FolderFilterRole,
  MessageSummary,
} from "@/services/transport";
import { CategoryCleanupBar } from "./category-cleanup-bar";
import type { CleanupPlanRequest } from "./cleanup-review-dialog";
import { MessageBatchToolbar } from "./message-batch-toolbar";
import { MessageListRow } from "./message-list-row";

export interface MessageListPaneProps {
  messages: MessageSummary[];
  totalCount: number;
  hasMore: boolean;
  isFetchingNextPage: boolean;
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
  isSyncing: boolean;
  error: unknown;
  syncError: string | null;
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
  onSync: () => void;
  onToggleBatchMode: () => void;
  onToggleMessageSelection: (messageId: string, checked: boolean) => void;
  onToggleSelectAllVisible: (checked: boolean) => void;
  onClearFilters: () => void;
  onRetry: () => void;
  onOpenApprovals: () => void;
  onOpenAddAccount: () => void;
  onRequestCleanup?: (request: CleanupPlanRequest) => void;
}

export function MessageListPane({
  messages,
  totalCount,
  hasMore,
  isFetchingNextPage,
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
  isSyncing,
  error,
  syncError,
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
  onSync,
  onToggleBatchMode,
  onToggleMessageSelection,
  onToggleSelectAllVisible,
  onClearFilters,
  onRetry,
  onOpenApprovals,
  onOpenAddAccount,
  onRequestCleanup,
}: MessageListPaneProps) {
  const folderMeta = getFolderMeta(activeFolder);
  const scopeTitle = activeCategory
    ? activeCategory.name
    : activeFolder !== "inbox"
      ? activeAccount
        ? `${activeAccount.displayName} · ${folderMeta.label}`
        : folderMeta.label
      : activeAccount
        ? activeAccount.displayName
        : "合并收件箱";

  const activeCategoryUrgency = activeCategory
    ? getUrgencyMeta(activeCategory.defaultUrgency)
    : null;
  const scopeSubtitle = activeCategoryUrgency
    ? `${activeCategoryUrgency.shortLabel} · ${activeCategoryUrgency.zhLabel}`
    : activeFolder !== "inbox"
      ? `${activeAccount ? `${activeAccount.email} · ` : ""}${folderMeta.label} · 快捷键 s / e / # / !`
      : activeAccount
        ? activeAccount.email
        : "全账号合并收件箱 · 本地 SQLite FTS5 实时驱动";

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
      if (
        targetEl?.closest(
          '[role="checkbox"], input[type="checkbox"], [data-row-action]',
        )
      ) {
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
        const listEl = event.currentTarget;
        const buttons = listEl.querySelectorAll<HTMLButtonElement>(
          'button[data-message-item-button="true"]',
        );
        buttons[nextIndex]?.focus();
      }
    },
    [messages, selectedMessageId, onSelectMessage],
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
          scopeLabel: `已选 ${selectedList.length} 封邮件`,
        });
        return;
      }
      toast.add({
        type: "info",
        title: `已预览批量动作：${actionLabel}`,
        description: `已圈选 ${selectedIds.size} 封邮件。`,
      });
    },
    [activeAccount?.id, activeCategory?.id, onRequestCleanup, selectedIds],
  );

  const handleExpungeRowMessage = useCallback(
    (message: MessageSummary) => {
      onRequestCleanup?.({
        scope: "selectedMessages",
        accountId: activeAccount?.id ?? null,
        categoryId: activeCategory?.id ?? null,
        messageIds: [message.id],
        action: "expunge",
        scopeLabel: `彻底删除：${message.subject}`,
      });
    },
    [activeAccount?.id, activeCategory?.id, onRequestCleanup],
  );

  const categoryList = useMemo(
    () => Array.from(categoriesById.values()),
    [categoriesById],
  );

  return (
    <section
      aria-label="邮件列表"
      className="flex h-full min-h-0 flex-col bg-background"
    >
      {/* Header */}
      <header className="flex shrink-0 flex-col gap-2 border-b border-border px-3 py-2.5">
        <div className="flex items-center justify-between gap-2">
          <div className="flex min-w-0 items-center gap-2">
            <SidebarTrigger className="shrink-0" aria-label="展开或折叠侧边栏" />
            <div className="min-w-0">
              <div className="flex items-center gap-2">
                <h1 className="truncate text-sm font-semibold tracking-tight text-foreground">
                  {scopeTitle}
                </h1>
                <span
                  aria-label={`共 ${totalCount} 封邮件`}
                  className="text-xs tabular-nums text-muted-foreground"
                >
                  {totalCount}
                </span>
              </div>
              <p className="truncate text-[11px] text-muted-foreground">{scopeSubtitle}</p>
            </div>
          </div>

          <div className="flex shrink-0 items-center gap-1">
            <Button
              type="button"
              variant="ghost"
              size="sm"
              disabled={isSyncing}
              onClick={onSync}
              aria-label={isSyncing ? "正在同步邮件" : "同步邮件"}
              className="h-7 gap-1.5 px-2 text-xs"
            >
              <RefreshCwIcon
                className={cn("size-3.5", isSyncing && "animate-spin")}
                aria-hidden="true"
              />
              <span>{isSyncing ? "同步中" : "同步"}</span>
            </Button>

            <Button
              type="button"
              variant={batchMode ? "secondary" : "ghost"}
              size="sm"
              aria-pressed={batchMode}
              onClick={onToggleBatchMode}
              className="h-7 gap-1.5 px-2 text-xs"
            >
              <CheckSquareIcon className="size-3.5" aria-hidden="true" />
              <span className="hidden sm:inline">
                {batchMode ? "退出批量" : "批量选择"}
              </span>
            </Button>
          </div>
        </div>

        {/* Search input & Unread-only toggle */}
        <div className="flex items-center gap-1.5">
          <div className="relative min-w-0 flex-1">
            <SearchIcon
              aria-hidden="true"
              className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted-foreground"
            />
            <Input
              type="search"
              value={searchQuery}
              onChange={(event) => onSearchChange(event.currentTarget.value)}
              placeholder="搜索发件人、主题或正文（本地 FTS5）"
              aria-label="搜索邮件列表"
              className="h-8 bg-muted/40 pl-8 pr-8 text-xs shadow-none [&::-webkit-search-cancel-button]:hidden [&::-webkit-search-decoration]:hidden"
            />
            {isSearching ? (
              <Loader2Icon
                aria-hidden="true"
                className="pointer-events-none absolute top-1/2 right-2.5 size-3.5 -translate-y-1/2 animate-spin text-muted-foreground"
              />
            ) : (
              searchQuery && (
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-xs"
                  aria-label="清空搜索"
                  onClick={() => onSearchChange("")}
                  className="absolute top-1/2 right-1 -translate-y-1/2"
                >
                  <XIcon className="size-3" aria-hidden="true" />
                </Button>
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
            <span>仅未读</span>
          </Button>
        </div>

        {/* Active filter indicators */}
        {(activeFolder !== "inbox" ||
          activeAccount ||
          activeCategory ||
          unreadOnly) && (
          <div className="flex flex-wrap items-center gap-1.5">
            {activeFolder !== "inbox" && (
              <Badge variant="secondary" className="h-5 gap-1 rounded-md px-1.5 text-[11px]">
                文件夹：{folderMeta.label}
              </Badge>
            )}
            {activeAccount && (
              <Badge variant="secondary" className="h-5 gap-1 rounded-md px-1.5 text-[11px]">
                账号：{activeAccount.displayName}
              </Badge>
            )}
            {activeCategory && (
              <Badge variant="secondary" className="h-5 gap-1 rounded-md px-1.5 text-[11px]">
                分类：{activeCategory.name}
              </Badge>
            )}
            {unreadOnly && (
              <Badge variant="secondary" className="h-5 gap-1 rounded-md px-1.5 text-[11px]">
                状态：仅未读
              </Badge>
            )}
            <Button
              type="button"
              variant="link"
              size="xs"
              onClick={onClearFilters}
              className="h-5 px-1 text-[11px] text-muted-foreground hover:text-foreground"
            >
              清除筛选
            </Button>
          </div>
        )}

        {syncError && (
          <Alert variant="destructive" className="py-2">
            <AlertTitle className="text-xs">同步存在异常</AlertTitle>
            <AlertDescription className="text-xs">{syncError}</AlertDescription>
          </Alert>
        )}
      </header>

      {/* Category & Inbox Cleanup Bar */}
      {onRequestCleanup && (activeFolder === "inbox" || activeCategory !== null) && (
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
          onOpenApprovals={onOpenApprovals}
        />
      )}

      {/* List content with Loading / Error / Empty states */}
      <ScrollArea className="min-h-0 flex-1">
        {isLoading || (searchQuery.trim().length > 0 && isSearching && messages.length === 0) ? (
          <div className="space-y-3 p-3" role="status" aria-label="邮件列表加载中">
            {Array.from({ length: 5 }).map((_, index) => (
              <div
                key={index}
                className="space-y-2 rounded-lg border border-border/60 p-3"
              >
                <div className="flex items-center justify-between gap-2">
                  <Skeleton className="h-3.5 w-28" />
                  <Skeleton className="h-3 w-10" />
                </div>
                <Skeleton className="h-3.5 w-4/5" />
                <Skeleton className="h-3 w-full" />
              </div>
            ))}
          </div>
        ) : error ? (
          <div className="p-4">
            <Alert variant="destructive">
              <AlertTitle>无法读取守护进程数据</AlertTitle>
              <AlertDescription className="mt-1 space-y-2">
                <p>
                  {sanitizeCredentialError(
                    error,
                    undefined,
                    "与本地 tuulik-daemon 的 IPC 通信暂时中断。",
                  )}
                </p>
                <Button type="button" variant="outline" size="sm" onClick={onRetry}>
                  <RefreshCwIcon className="size-3.5" aria-hidden="true" />
                  重试连接
                </Button>
              </AlertDescription>
            </Alert>
          </div>
        ) : messages.length === 0 ? (
          <Empty className="min-h-72 border-0 py-12">
            <EmptyHeader>
              <EmptyMedia variant="icon">
                <InboxIcon className="size-5" aria-hidden="true" />
              </EmptyMedia>
              <EmptyTitle className="text-sm">
                {hasSecondaryFilters
                  ? "当前筛选下没有匹配的邮件"
                  : activeFolder !== "inbox"
                    ? folderMeta.emptyTitle
                    : "收件箱暂时为空"}
              </EmptyTitle>
              <EmptyDescription className="text-xs">
                {hasSecondaryFilters
                  ? "尝试清除搜索关键词、取消「仅未读」筛选，或切换回合并收件箱。"
                  : activeFolder !== "inbox"
                    ? folderMeta.emptyDescription
                    : "连接您的首个邮箱账号或点击同步以拉取最新邮件。"}
              </EmptyDescription>
            </EmptyHeader>
            <EmptyContent>
              <div className="flex flex-wrap items-center justify-center gap-2">
                {hasActiveFilters && (
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    onClick={onClearFilters}
                  >
                    返回合并收件箱
                  </Button>
                )}
                <Button
                  type="button"
                  variant={hasActiveFilters ? "ghost" : "default"}
                  size="sm"
                  onClick={onOpenAddAccount}
                >
                  <PlusIcon className="size-3.5" aria-hidden="true" />
                  添加邮箱账号
                </Button>
              </div>
            </EmptyContent>
          </Empty>
        ) : (
          <>
            <ul
              aria-label="邮件会话列表"
              onKeyDown={handleListKeyDown}
              className="divide-y divide-border/70"
            >
              {messages.map((message) => (
                <MessageListRow
                  key={message.id}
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
                  onExpungeMessage={
                    onRequestCleanup ? handleExpungeRowMessage : undefined
                  }
                />
              ))}
            </ul>

            {hasMore && searchQuery.trim().length === 0 && (
              <div className="flex flex-col items-center gap-1.5 border-t border-border/60 px-3 py-3">
                <span className="text-[11px] tabular-nums text-muted-foreground">
                  已加载 {messages.length} / {totalCount} 封邮件
                </span>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={isFetchingNextPage}
                  onClick={onLoadMore}
                  className="h-7 gap-1.5 px-3 text-xs"
                >
                  {isFetchingNextPage ? (
                    <>
                      <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
                      正在加载更多...
                    </>
                  ) : (
                    "加载更多邮件"
                  )}
                </Button>
              </div>
            )}
          </>
        )}
      </ScrollArea>
    </section>
  );
}
