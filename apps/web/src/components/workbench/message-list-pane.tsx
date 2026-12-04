import { useCallback, useMemo, type KeyboardEvent } from "react";
import {
  AlertTriangleIcon,
  ArchiveIcon,
  BellOffIcon,
  CheckSquareIcon,
  InboxIcon,
  Loader2Icon,
  MailIcon,
  MailOpenIcon,
  PaperclipIcon,
  PlusIcon,
  RefreshCwIcon,
  SearchIcon,
  ShieldAlertIcon,
  ShieldCheckIcon,
  StarIcon,
  TagIcon,
  Trash2Icon,
  Undo2Icon,
  XIcon,
} from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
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
import {
  formatRelativeTime,
  getCategoryDotClass,
  getFolderMeta,
  getUrgencyMeta,
} from "@/lib/format";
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
import { MarkTriagePopover } from "./mark-triage-popover";
import { UnsubscribeResultBanner } from "./unsubscribe-result-banner";
import { useTargetUnsubscribe } from "./use-target-unsubscribe";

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
  const singleSelectedId =
    selectedIds.size === 1 ? (Array.from(selectedIds)[0] ?? null) : null;
  const {
    result: batchUnsubResult,
    error: batchUnsubError,
    isPending: isBatchUnsubscribing,
    trigger: handleBatchUnsubscribe,
    dismiss: dismissBatchUnsubscribe,
  } = useTargetUnsubscribe(singleSelectedId);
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
  const selectedList = useMemo(() => Array.from(selectedIds), [selectedIds]);
  const selectedMessages = useMemo(
    () => messages.filter((msg) => selectedIds.has(msg.id)),
    [messages, selectedIds],
  );
  const shouldStarSelection = selectedMessages.some((msg) => !msg.isStarred);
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

  const triggerSelectedCleanup = (action: CleanupAction, actionLabel: string) => {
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
  };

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
        <div
          role="region"
          aria-label="批量操作栏"
          className="flex shrink-0 flex-col gap-2 border-b border-border bg-muted/50 px-3 py-2 text-xs"
        >
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <label className="flex cursor-pointer items-center gap-2 font-medium text-foreground">
                <Checkbox
                  checked={allVisibleSelected}
                  onCheckedChange={(checked) => onToggleSelectAllVisible(Boolean(checked))}
                  aria-label="全选当前列表邮件"
                />
                <span className="tabular-nums">已选 {selectedIds.size} 封</span>
              </label>
              {selectedIds.size > 0 && (
                <Button
                  type="button"
                  variant="ghost"
                  size="xs"
                  onClick={() => onToggleSelectAllVisible(false)}
                  className="h-6 px-1.5 text-[11px] text-muted-foreground hover:text-foreground"
                >
                  清空选择
                </Button>
              )}
            </div>

            <div className="flex flex-wrap items-center gap-1">
              {(activeFolder === "inbox" ||
                activeFolder === "starred" ||
                activeFolder === "all") && (
                <Button
                  type="button"
                  variant="outline"
                  size="xs"
                  disabled={selectedIds.size === 0}
                  onClick={() =>
                    onArchiveMessages
                      ? onArchiveMessages(selectedList)
                      : triggerSelectedCleanup("archive", "归档")
                  }
                  className="h-6.5 gap-1 px-2 text-[11px]"
                >
                  <ArchiveIcon className="size-3" aria-hidden="true" />
                  归档
                </Button>
              )}

              {(activeFolder === "archive" || activeFolder === "trash") &&
                onRestoreMessages && (
                  <Button
                    type="button"
                    variant="outline"
                    size="xs"
                    disabled={selectedIds.size === 0}
                    onClick={() => onRestoreMessages(selectedList, activeFolder)}
                    className="h-6.5 gap-1 px-2 text-[11px]"
                  >
                    <Undo2Icon className="size-3" aria-hidden="true" />
                    {activeFolder === "archive" ? "取消归档" : "恢复到收件箱"}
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
                  不是垃圾邮件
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
                    举报垃圾邮件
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
                      : triggerSelectedCleanup("trash", "移至垃圾箱")
                  }
                  className="h-6.5 gap-1 px-2 text-[11px]"
                >
                  <Trash2Icon className="size-3" aria-hidden="true" />
                  移至垃圾箱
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
                  {shouldStarSelection ? "加星标" : "取消星标"}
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
                    标为已读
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
                    标为未读
                  </Button>
                </>
              )}

              <Button
                type="button"
                variant="outline"
                size="xs"
                disabled={selectedIds.size === 0}
                onClick={() => triggerSelectedCleanup("expunge", "彻底删除")}
                className="h-6.5 gap-1 border-destructive/30 px-2 text-[11px] text-destructive hover:bg-destructive/10 hover:text-destructive"
              >
                <ShieldAlertIcon className="size-3" aria-hidden="true" />
                彻底删除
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
                  退订发件人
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
                审批队列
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
              {messages.map((message) => {
                const isSelected = message.id === selectedMessageId;
                const isChecked = selectedIds.has(message.id);
                const isUnread = !message.isRead;
                const urgency = getUrgencyMeta(message.urgency);
                const categoryMeta = categoriesById.get(message.categoryId);

                return (
                  <li
                    key={message.id}
                    className={cn(
                      "group relative flex items-start gap-2 px-3 py-2.5 transition-colors",
                      isSelected
                        ? "bg-accent text-accent-foreground"
                        : "hover:bg-muted/50",
                    )}
                  >
                    <div
                      className={cn(
                        "pt-0.5 transition-opacity",
                        batchMode || isChecked || selectedIds.size > 0
                          ? "opacity-100"
                          : "opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus-within:opacity-100",
                      )}
                    >
                      <Checkbox
                        checked={isChecked}
                        onCheckedChange={(checked) =>
                          onToggleMessageSelection(message.id, Boolean(checked))
                        }
                        aria-label={`选择邮件：${message.subject}`}
                      />
                    </div>

                    <button
                      type="button"
                      data-message-item-button="true"
                      aria-current={isSelected ? "true" : undefined}
                      onClick={() => onSelectMessage(message)}
                      className="flex min-w-0 flex-1 flex-col gap-1 rounded-sm text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                    >
                      <div className="flex w-full items-center justify-between gap-2">
                        <span className="flex min-w-0 items-center gap-1.5">
                          {isUnread && (
                            <span
                              aria-label="未读"
                              className="size-1.5 shrink-0 rounded-full bg-foreground"
                            />
                          )}
                          <span
                            className={cn(
                              "truncate text-xs",
                              isUnread
                                ? "font-semibold text-foreground"
                                : "font-medium text-foreground/80",
                            )}
                          >
                            {message.fromName}
                          </span>
                          {message.isStarred && (
                            <StarIcon
                              aria-hidden="true"
                              className="size-3 shrink-0 fill-amber-400 text-amber-500"
                            />
                          )}
                          {message.hasAttachments && (
                            <PaperclipIcon
                              aria-label="含附件"
                              className="size-3 shrink-0 text-muted-foreground"
                            />
                          )}
                        </span>
                        <time
                          dateTime={message.receivedAt}
                          className="shrink-0 text-[11px] tabular-nums text-muted-foreground"
                        >
                          {formatRelativeTime(message.receivedAt)}
                        </time>
                      </div>

                      <p
                        className={cn(
                          "truncate text-[13px] leading-snug",
                          isUnread
                            ? "font-medium text-foreground"
                            : "font-normal text-foreground/80",
                        )}
                      >
                        {message.subject}
                      </p>

                      <p className="line-clamp-1 text-xs text-muted-foreground">
                        {message.snippet}
                      </p>

                      <div className="mt-0.5 flex flex-wrap items-center gap-1.5">
                        <span className="inline-flex items-center gap-1 text-[11px] text-muted-foreground">
                          <span
                            aria-hidden="true"
                            className={cn(
                              "size-1.5 rounded-full",
                              getCategoryDotClass(categoryMeta?.colorToken ?? "slate"),
                            )}
                          />
                          {categoryMeta?.name ?? message.categoryId}
                        </span>
                        <Badge
                          variant="outline"
                          className={cn(
                            "h-4 rounded-sm px-1 text-[10px] font-medium leading-none",
                            urgency.badgeClass,
                          )}
                        >
                          {urgency.shortLabel}
                        </Badge>
                      </div>
                    </button>

                    <div className="flex shrink-0 items-center gap-0.5 pt-0.5">
                      {onToggleStar && (
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon-xs"
                          data-row-action="toggle-star"
                          aria-pressed={message.isStarred}
                          aria-label={
                            message.isStarred
                              ? `取消星标：${message.subject}`
                              : `加星标：${message.subject}`
                          }
                          title={message.isStarred ? "取消星标 (s)" : "加星标 (s)"}
                          onClick={(event) => {
                            event.stopPropagation();
                            onToggleStar([message.id], !message.isStarred);
                          }}
                          className={cn(
                            "transition-opacity focus-visible:opacity-100 group-hover:opacity-100 group-focus-within:opacity-100",
                            message.isStarred
                              ? "text-amber-500 opacity-100 hover:text-amber-600"
                              : "text-muted-foreground opacity-0 hover:text-foreground",
                          )}
                        >
                          <StarIcon
                            className={cn(
                              "size-3.5",
                              message.isStarred && "fill-amber-400 text-amber-500",
                            )}
                            aria-hidden="true"
                          />
                        </Button>
                      )}

                      {(activeFolder === "inbox" ||
                        activeFolder === "starred" ||
                        activeFolder === "all") &&
                        onArchiveMessages && (
                          <Button
                            type="button"
                            variant="ghost"
                            size="icon-xs"
                            data-row-action="archive"
                            aria-label={`归档：${message.subject}`}
                            title="归档 (e)"
                            onClick={(event) => {
                              event.stopPropagation();
                              onArchiveMessages([message.id]);
                            }}
                            className="text-muted-foreground opacity-0 transition-opacity hover:text-foreground focus-visible:opacity-100 group-hover:opacity-100 group-focus-within:opacity-100"
                          >
                            <ArchiveIcon className="size-3.5" aria-hidden="true" />
                          </Button>
                        )}

                      {(activeFolder === "archive" || activeFolder === "trash") &&
                        onRestoreMessages && (
                          <Button
                            type="button"
                            variant="ghost"
                            size="icon-xs"
                            data-row-action="restore"
                            aria-label={
                              activeFolder === "archive"
                                ? `取消归档：${message.subject}`
                                : `恢复到收件箱：${message.subject}`
                            }
                            title={
                              activeFolder === "archive"
                                ? "取消归档"
                                : "恢复到收件箱"
                            }
                            onClick={(event) => {
                              event.stopPropagation();
                              onRestoreMessages([message.id], activeFolder);
                            }}
                            className="text-muted-foreground opacity-0 transition-opacity hover:text-foreground focus-visible:opacity-100 group-hover:opacity-100 group-focus-within:opacity-100"
                          >
                            <Undo2Icon className="size-3.5" aria-hidden="true" />
                          </Button>
                        )}

                      {activeFolder === "spam" && onMarkNotSpam && (
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon-xs"
                          data-row-action="not-spam"
                          aria-label={`不是垃圾邮件：${message.subject}`}
                          title="不是垃圾邮件"
                          onClick={(event) => {
                            event.stopPropagation();
                            onMarkNotSpam([message.id]);
                          }}
                          className="text-muted-foreground opacity-0 transition-opacity hover:text-foreground focus-visible:opacity-100 group-hover:opacity-100 group-focus-within:opacity-100"
                        >
                          <ShieldCheckIcon className="size-3.5" aria-hidden="true" />
                        </Button>
                      )}

                      {activeFolder !== "spam" &&
                        activeFolder !== "trash" &&
                        onReportSpam && (
                          <Button
                            type="button"
                            variant="ghost"
                            size="icon-xs"
                            data-row-action="report-spam"
                            aria-label={`举报垃圾邮件：${message.subject}`}
                            title="举报垃圾邮件 (!)"
                            onClick={(event) => {
                              event.stopPropagation();
                              onReportSpam([message.id]);
                            }}
                            className="text-muted-foreground opacity-0 transition-opacity hover:text-foreground focus-visible:opacity-100 group-hover:opacity-100 group-focus-within:opacity-100"
                          >
                            <AlertTriangleIcon className="size-3.5" aria-hidden="true" />
                          </Button>
                        )}

                      {activeFolder !== "trash" && onTrashMessages && (
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon-xs"
                          data-row-action="trash"
                          aria-label={`移至垃圾箱：${message.subject}`}
                          title="移至垃圾箱 (#)"
                          onClick={(event) => {
                            event.stopPropagation();
                            onTrashMessages([message.id]);
                          }}
                          className="text-muted-foreground opacity-0 transition-opacity hover:text-destructive focus-visible:opacity-100 group-hover:opacity-100 group-focus-within:opacity-100"
                        >
                          <Trash2Icon className="size-3.5" aria-hidden="true" />
                        </Button>
                      )}

                      {activeFolder === "trash" && onRequestCleanup && (
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon-xs"
                          data-row-action="expunge"
                          aria-label={`彻底删除：${message.subject}`}
                          title="彻底删除"
                          onClick={(event) => {
                            event.stopPropagation();
                            onRequestCleanup({
                              scope: "selectedMessages",
                              accountId: activeAccount?.id ?? null,
                              categoryId: activeCategory?.id ?? null,
                              messageIds: [message.id],
                              action: "expunge",
                              scopeLabel: `彻底删除：${message.subject}`,
                            });
                          }}
                          className="text-destructive/80 opacity-0 transition-opacity hover:text-destructive focus-visible:opacity-100 group-hover:opacity-100 group-focus-within:opacity-100"
                        >
                          <ShieldAlertIcon className="size-3.5" aria-hidden="true" />
                        </Button>
                      )}

                      <MarkTriagePopover
                        message={{
                          id: message.id,
                          subject: message.subject,
                          fromName: message.fromName,
                          fromEmail: message.fromEmail,
                          categoryId: message.categoryId,
                          urgency: message.urgency,
                        }}
                        categories={categoryList}
                        align="end"
                        trigger={
                          <Button
                            type="button"
                            variant="ghost"
                            size="icon-xs"
                            data-row-action="mark-triage"
                            aria-label={`调整分类 / 提醒方式：${message.subject}`}
                            title="调整分类 / 提醒方式"
                            onClick={(event) => event.stopPropagation()}
                            className="text-muted-foreground opacity-70 transition-opacity hover:text-foreground focus-visible:opacity-100 group-hover:opacity-100 group-focus-within:opacity-100"
                          >
                            <TagIcon className="size-3.5" aria-hidden="true" />
                          </Button>
                        }
                      />
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon-xs"
                        data-row-action="toggle-read"
                        aria-label={
                          message.isRead
                            ? `标为未读：${message.subject}`
                            : `标为已读：${message.subject}`
                        }
                        title={message.isRead ? "标为未读" : "标为已读"}
                        onClick={(event) => {
                          event.stopPropagation();
                          onToggleMessageRead(message.id, !message.isRead);
                        }}
                        className="text-muted-foreground opacity-70 transition-opacity hover:text-foreground focus-visible:opacity-100 group-hover:opacity-100"
                      >
                        {message.isRead ? (
                          <MailIcon className="size-3.5" aria-hidden="true" />
                        ) : (
                          <MailOpenIcon className="size-3.5" aria-hidden="true" />
                        )}
                      </Button>
                    </div>
                  </li>
                );
              })}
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
