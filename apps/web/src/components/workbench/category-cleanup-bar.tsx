import { useState } from "react";
import {
  ArchiveIcon,
  BellOffIcon,
  ChevronDownIcon,
  ChevronUpIcon,
  FilterIcon,
  Loader2Icon,
  ShieldAlertIcon,
  Trash2Icon,
  XIcon,
} from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { handleRadioGroupKeyDown } from "@/lib/radiogroup-key";
import { cn } from "@/lib/utils";
import type {
  AccountSummary,
  CategorySummary,
  CleanupAction,
} from "@/services/transport";
import type { CleanupPlanRequest } from "./cleanup-review-dialog";
import { UnsubscribeResultBanner } from "./unsubscribe-result-banner";
import { useTargetUnsubscribe } from "./use-target-unsubscribe";

type ReadFilterState = "all" | "unread" | "read";

const OLDER_THAN_OPTIONS: ReadonlyArray<{
  value: number | null;
  label: string;
}> = [
  { value: null, label: "全部时间" },
  { value: 7, label: "7 天前" },
  { value: 30, label: "30 天前" },
  { value: 90, label: "90 天前" },
];

const READ_FILTER_OPTIONS: ReadonlyArray<{
  value: ReadFilterState;
  label: string;
  ariaLabel: string;
}> = [
  { value: "all", label: "全部", ariaLabel: "清理筛选：全部状态" },
  { value: "unread", label: "仅未读", ariaLabel: "清理筛选：仅未读" },
  { value: "read", label: "仅已读", ariaLabel: "清理筛选：仅已读" },
];

export interface CategoryCleanupBarProps {
  activeAccount: AccountSummary | null;
  activeCategory: CategorySummary | null;
  selectedIds: Set<string>;
  activeMessageId: string | null;
  onRequestCleanup: (request: CleanupPlanRequest) => void;
}

export function CategoryCleanupBar({
  activeAccount,
  activeCategory,
  selectedIds,
  activeMessageId,
  onRequestCleanup,
}: CategoryCleanupBarProps) {
  const scopeResetKey = `${activeAccount?.id ?? "all"}:${activeCategory?.id ?? "all"}`;
  const [prevScopeKey, setPrevScopeKey] = useState(scopeResetKey);
  const [expanded, setExpanded] = useState(false);
  const [olderThanDays, setOlderThanDays] = useState<number | null>(null);
  const [readFilter, setReadFilter] = useState<ReadFilterState>("all");
  const [senderEmail, setSenderEmail] = useState("");

  const targetUnsubscribeId =
    selectedIds.size === 1
      ? (Array.from(selectedIds)[0] ?? null)
      : activeMessageId;

  const {
    result: unsubResult,
    error: unsubError,
    isPending: isUnsubscribing,
    trigger: handleUnsubscribe,
    dismiss: dismissUnsubscribe,
  } = useTargetUnsubscribe(targetUnsubscribeId, scopeResetKey);

  if (prevScopeKey !== scopeResetKey) {
    setPrevScopeKey(scopeResetKey);
    setOlderThanDays(null);
    setReadFilter("all");
    setSenderEmail("");
  }

  const hasManualSelection = selectedIds.size > 0;
  const trimmedSender = senderEmail.trim();
  const hasCleanupFilters = Boolean(
    olderThanDays !== null || readFilter !== "all" || trimmedSender.length > 0,
  );

  const scopeTitle = activeCategory
    ? activeCategory.name
    : activeAccount
      ? activeAccount.displayName
      : "合并收件箱";

  const triggerCleanup = (action: CleanupAction) => {
    if (selectedIds.size > 0) {
      onRequestCleanup({
        scope: "selectedMessages",
        accountId: activeAccount?.id ?? null,
        categoryId: activeCategory?.id ?? null,
        messageIds: Array.from(selectedIds),
        action,
        scopeLabel: `已手动勾选 ${selectedIds.size} 封邮件`,
      });
      return;
    }

    onRequestCleanup({
      scope: "category",
      accountId: activeAccount?.id ?? null,
      categoryId: activeCategory?.id ?? null,
      olderThanDays,
      senderEmail: trimmedSender || null,
      unreadOnly: readFilter === "unread" ? true : null,
      readOnly: readFilter === "read" ? true : null,
      action,
      scopeLabel: `${scopeTitle}${hasCleanupFilters ? "（已筛选）" : ""}`,
    });
  };

  const resetFilters = () => {
    setOlderThanDays(null);
    setReadFilter("all");
    setSenderEmail("");
  };

  return (
    <div
      role="region"
      aria-label="分类批量清理工具栏"
      className="shrink-0 border-b border-border bg-muted/25 px-3 py-1.5"
    >
      <div className="flex flex-wrap items-center justify-between gap-1.5">
        <div className="flex min-w-0 flex-wrap items-center gap-1.5">
          <Button
            type="button"
            variant={expanded ? "secondary" : "ghost"}
            size="xs"
            aria-expanded={expanded}
            onClick={() => setExpanded((prev) => !prev)}
            className="h-6.5 gap-1 px-2 text-[11px] font-medium"
          >
            <FilterIcon className="size-3 shrink-0" aria-hidden="true" />
            <span>批量清理与退订</span>
            {expanded ? (
              <ChevronUpIcon className="size-3 shrink-0" aria-hidden="true" />
            ) : (
              <ChevronDownIcon className="size-3 shrink-0" aria-hidden="true" />
            )}
          </Button>

          {selectedIds.size > 0 && (
            <Badge variant="secondary" className="h-5 rounded-sm px-1.5 text-[10px] tabular-nums">
              已勾选 {selectedIds.size} 封
            </Badge>
          )}
          {olderThanDays !== null && (
            <Badge variant="outline" className="h-5 rounded-sm px-1.5 text-[10px]">
              {olderThanDays} 天前
            </Badge>
          )}
          {readFilter !== "all" && (
            <Badge variant="outline" className="h-5 rounded-sm px-1.5 text-[10px]">
              {readFilter === "unread" ? "仅未读" : "仅已读"}
            </Badge>
          )}
          {trimmedSender.length > 0 && (
            <Badge variant="outline" className="h-5 max-w-36 truncate rounded-sm px-1.5 text-[10px]">
              发件人：{trimmedSender}
            </Badge>
          )}
        </div>

        <div className="flex shrink-0 items-center gap-1">
          <Button
            type="button"
            variant="outline"
            size="xs"
            onClick={() => triggerCleanup("trash")}
            className="h-6.5 gap-1 px-2 text-[11px]"
          >
            <Trash2Icon className="size-3" aria-hidden="true" />
            <span>清理预览</span>
          </Button>
        </div>
      </div>

      {expanded && (
        <div className="mt-2 space-y-2 border-t border-border/70 pt-2">
          {hasManualSelection && (
            <p
              role="status"
              className="rounded-md border border-border bg-muted/60 px-2.5 py-1.5 text-[11px] font-medium text-foreground"
            >
              已勾选邮件，将以手动勾选范围为准（共 {selectedIds.size} 封），以下条件筛选已禁用。
            </p>
          )}

          {/* Time & Read filters + Sender filter */}
          <fieldset
            disabled={hasManualSelection}
            className={cn(
              "m-0 space-y-2 border-0 p-0",
              hasManualSelection && "opacity-60",
            )}
          >
            <div className="flex flex-wrap items-center gap-2">
              <div
                role="radiogroup"
                aria-label="清理时间范围"
                onKeyDown={(event) => {
                  if (hasManualSelection) {
                    return;
                  }
                  const values = OLDER_THAN_OPTIONS.map((opt) => opt.value);
                  handleRadioGroupKeyDown(
                    event,
                    values,
                    values.indexOf(olderThanDays),
                    setOlderThanDays,
                  );
                }}
                className="flex flex-wrap items-center gap-1"
              >
                {OLDER_THAN_OPTIONS.map((opt, index) => {
                  const isSelected = olderThanDays === opt.value;
                  const activeIndex = OLDER_THAN_OPTIONS.findIndex(
                    (item) => item.value === olderThanDays,
                  );
                  return (
                    <button
                      key={opt.label}
                      type="button"
                      role="radio"
                      aria-checked={isSelected}
                      disabled={hasManualSelection}
                      tabIndex={
                        index === (activeIndex >= 0 ? activeIndex : 0) ? 0 : -1
                      }
                      onClick={() => {
                        if (!hasManualSelection) {
                          setOlderThanDays(opt.value);
                        }
                      }}
                      className={cn(
                        "rounded-md border px-2 py-0.5 text-[11px] transition-colors focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:outline-none disabled:cursor-not-allowed",
                        isSelected
                          ? "border-foreground bg-foreground text-background font-medium"
                          : "border-border bg-background text-muted-foreground hover:bg-muted hover:text-foreground",
                      )}
                    >
                      {opt.label}
                    </button>
                  );
                })}
              </div>

              <div
                role="radiogroup"
                aria-label="清理已读状态"
                onKeyDown={(event) => {
                  if (hasManualSelection) {
                    return;
                  }
                  const values = READ_FILTER_OPTIONS.map((opt) => opt.value);
                  handleRadioGroupKeyDown(
                    event,
                    values,
                    values.indexOf(readFilter),
                    setReadFilter,
                  );
                }}
                className="flex flex-wrap items-center gap-1"
              >
                {READ_FILTER_OPTIONS.map((opt, index) => {
                  const isSelected = readFilter === opt.value;
                  const activeIndex = READ_FILTER_OPTIONS.findIndex(
                    (item) => item.value === readFilter,
                  );
                  return (
                    <button
                      key={opt.value}
                      type="button"
                      role="radio"
                      aria-label={opt.ariaLabel}
                      aria-checked={isSelected}
                      disabled={hasManualSelection}
                      tabIndex={
                        index === (activeIndex >= 0 ? activeIndex : 0) ? 0 : -1
                      }
                      onClick={() => {
                        if (!hasManualSelection) {
                          setReadFilter(opt.value);
                        }
                      }}
                      className={cn(
                        "rounded-md border px-2 py-0.5 text-[11px] transition-colors focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:outline-none disabled:cursor-not-allowed",
                        isSelected
                          ? "border-foreground bg-muted font-medium text-foreground"
                          : "border-border bg-background text-muted-foreground hover:bg-muted/50 hover:text-foreground",
                      )}
                    >
                      {opt.label}
                    </button>
                  );
                })}
              </div>
            </div>

            {/* Sender filter + reset */}
            <div className="flex flex-wrap items-center gap-1.5">
              <div className="relative min-w-40 flex-1">
                <Input
                  type="text"
                  value={senderEmail}
                  disabled={hasManualSelection}
                  onChange={(event) => setSenderEmail(event.currentTarget.value)}
                  aria-label="按发件人邮箱筛选"
                  placeholder="按发件人邮箱筛选（如 promo@）"
                  className="h-7 bg-background pr-7 text-xs"
                />
                {senderEmail && (
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-xs"
                    disabled={hasManualSelection}
                    aria-label="清空发件人筛选"
                    onClick={() => setSenderEmail("")}
                    className="absolute top-1/2 right-1 -translate-y-1/2"
                  >
                    <XIcon className="size-3" aria-hidden="true" />
                  </Button>
                )}
              </div>

              {hasCleanupFilters && (
                <Button
                  type="button"
                  variant="ghost"
                  size="xs"
                  disabled={hasManualSelection}
                  onClick={resetFilters}
                  className="h-7 px-2 text-[11px] text-muted-foreground hover:text-foreground"
                >
                  重置条件
                </Button>
              )}
            </div>
          </fieldset>

          {/* Cleanup action buttons */}
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="text-[11px] text-muted-foreground">
              {selectedIds.size > 0
                ? `作用范围：已勾选 ${selectedIds.size} 封（selectedMessages）`
                : `作用范围：${scopeTitle}`}
            </span>

            <div className="flex flex-wrap items-center gap-1">
              <Button
                type="button"
                variant="outline"
                size="xs"
                onClick={() => triggerCleanup("archive")}
                className="h-7 gap-1 px-2 text-[11px]"
              >
                <ArchiveIcon className="size-3" aria-hidden="true" />
                <span>批量归档</span>
              </Button>
              <Button
                type="button"
                variant="outline"
                size="xs"
                onClick={() => triggerCleanup("trash")}
                className="h-7 gap-1 px-2 text-[11px]"
              >
                <Trash2Icon className="size-3" aria-hidden="true" />
                <span>批量移至垃圾箱</span>
              </Button>
              <Button
                type="button"
                variant="outline"
                size="xs"
                onClick={() => triggerCleanup("expunge")}
                className="h-7 gap-1 border-destructive/30 px-2 text-[11px] text-destructive hover:bg-destructive/10 hover:text-destructive"
              >
                <ShieldAlertIcon className="size-3" aria-hidden="true" />
                <span>批量彻底删除</span>
              </Button>
              <Button
                type="button"
                variant="secondary"
                size="xs"
                disabled={!targetUnsubscribeId || isUnsubscribing}
                onClick={() => void handleUnsubscribe()}
                className="h-7 gap-1 px-2 text-[11px]"
              >
                {isUnsubscribing ? (
                  <Loader2Icon className="size-3 animate-spin" aria-hidden="true" />
                ) : (
                  <BellOffIcon className="size-3" aria-hidden="true" />
                )}
                <span>快捷退订</span>
              </Button>
            </div>
          </div>

          <UnsubscribeResultBanner
            result={unsubResult}
            error={unsubError}
            isRetrying={isUnsubscribing}
            onRetry={() => void handleUnsubscribe()}
            onDismiss={dismissUnsubscribe}
          />
        </div>
      )}
    </div>
  );
}
