import {
  ArchiveIcon,
  CheckSquareIcon,
  InboxIcon,
  RefreshCwIcon,
  SearchIcon,
  ShieldCheckIcon,
  StarIcon,
  Trash2Icon,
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
import { getCategoryDotClass, getUrgencyMeta } from "@/lib/format";
import { cn } from "@/lib/utils";
import type { AccountSummary, CategorySummary } from "@/services/transport";
import type { PreviewMessage } from "./preview-messages";

export interface MessageListPaneProps {
  messages: PreviewMessage[];
  selectedMessageId: string | null;
  activeAccount: AccountSummary | null;
  activeCategory: CategorySummary | null;
  categoriesById: Map<string, CategorySummary>;
  searchQuery: string;
  batchMode: boolean;
  selectedIds: Set<string>;
  isLoading: boolean;
  error: Error | null;
  isTauriPendingPhase2?: boolean;
  onSearchChange: (value: string) => void;
  onSelectMessage: (messageId: string) => void;
  onToggleBatchMode: () => void;
  onToggleMessageSelection: (messageId: string, checked: boolean) => void;
  onToggleSelectAllVisible: (checked: boolean) => void;
  onClearFilters: () => void;
  onRetry: () => void;
  onOpenApprovals: () => void;
}

export function MessageListPane({
  messages,
  selectedMessageId,
  activeAccount,
  activeCategory,
  categoriesById,
  searchQuery,
  batchMode,
  selectedIds,
  isLoading,
  error,
  isTauriPendingPhase2 = false,
  onSearchChange,
  onSelectMessage,
  onToggleBatchMode,
  onToggleMessageSelection,
  onToggleSelectAllVisible,
  onClearFilters,
  onRetry,
  onOpenApprovals,
}: MessageListPaneProps) {
  const scopeTitle = activeCategory
    ? activeCategory.name
    : activeAccount
      ? activeAccount.displayName
      : "合并收件箱";

  const activeCategoryUrgency = activeCategory
    ? getUrgencyMeta(activeCategory.defaultUrgency)
    : null;
  const scopeSubtitle = activeCategoryUrgency
    ? `${activeCategoryUrgency.shortLabel} · ${activeCategoryUrgency.zhLabel}`
    : activeAccount
      ? activeAccount.email
      : isTauriPendingPhase2
        ? "Tauri IPC 已连接 · Phase 2 接入真实邮件流"
        : "全账号聚合视图 · Phase 1B 骨架预览";

  const allVisibleSelected =
    messages.length > 0 && messages.every((msg) => selectedIds.has(msg.id));

  const notifyPlaceholderBatchAction = (actionLabel: string) => {
    toast.add({
      type: "info",
      title: `已预览批量动作：${actionLabel}`,
      description: `已圈选 ${selectedIds.size} 封邮件。Phase 2/4 接入后端后将写入幂等 mutation_queue 并经 CleanupGuard 校验。`,
    });
  };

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
                <span className="text-xs tabular-nums text-muted-foreground">
                  {messages.length}
                </span>
              </div>
              <p className="truncate text-[11px] text-muted-foreground">{scopeSubtitle}</p>
            </div>
          </div>

          <div className="flex shrink-0 items-center gap-1">
            <Button
              type="button"
              variant={batchMode ? "secondary" : "ghost"}
              size="sm"
              aria-pressed={batchMode}
              onClick={onToggleBatchMode}
              className="h-7 gap-1.5 px-2 text-xs"
            >
              <CheckSquareIcon className="size-3.5" aria-hidden="true" />
              <span>{batchMode ? "退出批量" : "批量选择"}</span>
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="icon-sm"
              aria-label="刷新列表状态"
              onClick={onRetry}
            >
              <RefreshCwIcon className="size-3.5" aria-hidden="true" />
            </Button>
          </div>
        </div>

        {/* Search input placeholder */}
        <div className="relative">
          <SearchIcon
            aria-hidden="true"
            className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted-foreground"
          />
          <Input
            type="search"
            value={searchQuery}
            onChange={(event) => onSearchChange(event.currentTarget.value)}
            placeholder="搜索发件人、主题或正文（Phase 2 接入本地 FTS5）"
            aria-label="搜索邮件列表"
            className="h-8 bg-muted/40 pl-8 pr-8 text-xs shadow-none [&::-webkit-search-cancel-button]:hidden [&::-webkit-search-decoration]:hidden"
          />
          {searchQuery && (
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
          )}
        </div>

        {/* Active filter indicators */}
        {(activeAccount || activeCategory) && (
          <div className="flex flex-wrap items-center gap-1.5">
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
      </header>

      {/* Batch selection action bar placeholder */}
      {batchMode && (
        <div
          role="region"
          aria-label="批量操作栏"
          className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-border bg-muted/50 px-3 py-2 text-xs"
        >
          <label className="flex cursor-pointer items-center gap-2 font-medium text-foreground">
            <Checkbox
              checked={allVisibleSelected}
              onCheckedChange={(checked) => onToggleSelectAllVisible(Boolean(checked))}
              aria-label="全选当前列表邮件"
            />
            <span className="tabular-nums">已选 {selectedIds.size} 封</span>
          </label>

          <div className="flex items-center gap-1">
            <Button
              type="button"
              variant="outline"
              size="xs"
              disabled={selectedIds.size === 0}
              onClick={() => notifyPlaceholderBatchAction("归档")}
              className="h-6.5 gap-1 px-2 text-[11px]"
            >
              <ArchiveIcon className="size-3" aria-hidden="true" />
              归档
            </Button>
            <Button
              type="button"
              variant="outline"
              size="xs"
              disabled={selectedIds.size === 0}
              onClick={() => notifyPlaceholderBatchAction("移至垃圾箱")}
              className="h-6.5 gap-1 px-2 text-[11px]"
            >
              <Trash2Icon className="size-3" aria-hidden="true" />
              移至垃圾箱
            </Button>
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
      )}

      {/* List content with Loading / Error / Empty states */}
      <ScrollArea className="min-h-0 flex-1">
        {isLoading ? (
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
                <p>{error.message || "与本地 tuulik-daemon 的 IPC 通信暂时中断。"}</p>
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
                {isTauriPendingPhase2
                  ? "等待 Phase 2 邮件引擎接入"
                  : "当前筛选下没有匹配的预览邮件"}
              </EmptyTitle>
              <EmptyDescription className="text-xs">
                {isTauriPendingPhase2
                  ? "桌面 Tauri IPC 通道已就绪，左侧账号、AI 分类与状态条均实时读取本地守护进程；邮件列表与沙盒正文流将于 Phase 2 接通。"
                  : "尝试清除搜索关键词或切换回合并收件箱。"}
              </EmptyDescription>
            </EmptyHeader>
            {!isTauriPendingPhase2 && (
              <EmptyContent>
                <Button type="button" variant="outline" size="sm" onClick={onClearFilters}>
                  返回合并收件箱
                </Button>
              </EmptyContent>
            )}
          </Empty>
        ) : (
          <ul aria-label="邮件会话列表" className="divide-y divide-border/70">
            {messages.map((message) => {
              const isSelected = message.id === selectedMessageId;
              const isChecked = selectedIds.has(message.id);
              const urgency = getUrgencyMeta(message.urgency);
              const categoryMeta = categoriesById.get(message.categoryId);

              return (
                <li
                  key={message.id}
                  className={cn(
                    "group relative flex items-start gap-2.5 px-3 py-2.5 transition-colors",
                    isSelected
                      ? "bg-accent text-accent-foreground"
                      : "hover:bg-muted/50",
                  )}
                >
                  {batchMode && (
                    <div className="pt-0.5">
                      <Checkbox
                        checked={isChecked}
                        onCheckedChange={(checked) =>
                          onToggleMessageSelection(message.id, Boolean(checked))
                        }
                        aria-label={`选择邮件：${message.subject}`}
                      />
                    </div>
                  )}

                  <button
                    type="button"
                    aria-current={isSelected ? "true" : undefined}
                    onClick={() => onSelectMessage(message.id)}
                    className="flex min-w-0 flex-1 flex-col gap-1 rounded-sm text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                  >
                    <div className="flex w-full items-center justify-between gap-2">
                      <span className="flex min-w-0 items-center gap-1.5">
                        {message.unread && (
                          <span
                            aria-label="未读"
                            className="size-1.5 shrink-0 rounded-full bg-foreground"
                          />
                        )}
                        <span
                          className={cn(
                            "truncate text-xs",
                            message.unread
                              ? "font-semibold text-foreground"
                              : "font-medium text-foreground/85",
                          )}
                        >
                          {message.fromName}
                        </span>
                        {message.starred && (
                          <StarIcon
                            aria-label="已加星标"
                            className="size-3 shrink-0 fill-amber-400 text-amber-500"
                          />
                        )}
                      </span>
                      <time className="shrink-0 text-[11px] tabular-nums text-muted-foreground">
                        {message.receivedLabel}
                      </time>
                    </div>

                    <p
                      className={cn(
                        "truncate text-[13px] leading-snug",
                        message.unread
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
                        {message.categoryName}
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
                      <span className="ml-auto truncate text-[10px] text-muted-foreground">
                        {message.triageSourceLabel}
                      </span>
                    </div>
                  </button>
                </li>
              );
            })}
          </ul>
        )}
      </ScrollArea>
    </section>
  );
}
