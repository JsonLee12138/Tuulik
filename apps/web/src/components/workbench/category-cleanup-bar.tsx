import { useState } from "react";
import { useTranslation } from "react-i18next";
import {
  ArchiveIcon,
  BellOffIcon,
  FilterIcon,
  Trash2Icon,
  XIcon,
} from "@animateicons/react/lucide";
import {
  ChevronDownIcon,
  ChevronUpIcon,
  Loader2Icon,
} from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import { getLocalizedCategoryName } from "@/lib/i18n-labels";
import { handleRadioGroupKeyDown } from "@/lib/radiogroup-key";
import { cn } from "@/lib/utils";
import type {
  AccountSummary,
  CategorySummary,
  CleanupAction,
} from "@/services/transport";
import type { CleanupPlanRequest } from "./confirm-cleanup-dialog";
import { UnsubscribeResultBanner } from "./unsubscribe-result-banner";
import { useTargetUnsubscribe } from "./use-target-unsubscribe";

type ReadFilterState = "all" | "unread" | "read";

const OLDER_THAN_VALUES: ReadonlyArray<number | null> = [null, 7, 30, 90];

const READ_FILTER_VALUES: ReadonlyArray<ReadFilterState> = [
  "all",
  "unread",
  "read",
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
  const { t } = useTranslation("list");
  const filterIcon = useAnimatedIcon({ initial: true, hover: true });
  const previewTrashIcon = useAnimatedIcon({ initial: true, hover: true });
  const clearSenderIcon = useAnimatedIcon({ initial: true, hover: true });
  const batchArchiveIcon = useAnimatedIcon({ initial: true, hover: true });
  const batchTrashIcon = useAnimatedIcon({ initial: true, hover: true });
  const batchExpungeIcon = useAnimatedIcon({ initial: true, hover: true });
  const batchUnsubIcon = useAnimatedIcon({ initial: true, hover: true });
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

  const olderThanOptions = OLDER_THAN_VALUES.map((value) => ({
    value,
    label:
      value === null
        ? t("cleanupBar.allTime")
        : t("cleanupBar.daysAgo", { days: value }),
  }));

  const readFilterOptions: ReadonlyArray<{
    value: ReadFilterState;
    label: string;
    ariaLabel: string;
  }> = [
    {
      value: "all",
      label: t("cleanupBar.readAll"),
      ariaLabel: t("cleanupBar.readAllAria"),
    },
    {
      value: "unread",
      label: t("cleanupBar.readUnread"),
      ariaLabel: t("cleanupBar.readUnreadAria"),
    },
    {
      value: "read",
      label: t("cleanupBar.readRead"),
      ariaLabel: t("cleanupBar.readReadAria"),
    },
  ];

  const categoryId = activeCategory?.id?.trim() ?? "";
  const canTriggerCleanup = selectedIds.size > 0 || categoryId.length > 0;
  const localizedCategoryName = activeCategory
    ? getLocalizedCategoryName(activeCategory.id, activeCategory.name)
    : null;
  const scopeTitle =
    localizedCategoryName ??
    activeAccount?.displayName ??
    t("cleanupBar.noCategorySelected");

  const triggerCleanup = (action: CleanupAction) => {
    if (selectedIds.size > 0) {
      onRequestCleanup({
        scope: "selectedMessages",
        accountId: activeAccount?.id ?? null,
        categoryId: categoryId || null,
        messageIds: Array.from(selectedIds),
        action,
        scopeLabel: t("cleanupBar.selectedScopeLabel", {
          count: selectedIds.size,
        }),
      });
      return;
    }

    if (!categoryId) {
      return;
    }

    onRequestCleanup({
      scope: "category",
      accountId: activeAccount?.id ?? null,
      categoryId,
      olderThanDays,
      senderEmail: trimmedSender || null,
      unreadOnly: readFilter === "unread" ? true : null,
      readOnly: readFilter === "read" ? true : null,
      action,
      scopeLabel: `${scopeTitle}${hasCleanupFilters ? t("cleanupBar.filteredSuffix") : ""}`,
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
      aria-label={t("cleanupBar.regionLabel")}
      className="min-w-0 shrink-0 border-b border-border bg-muted/25 px-3 py-1.5"
    >
      <div className="flex min-w-0 flex-wrap items-center justify-between gap-1.5">
        <div className="flex min-w-0 flex-wrap items-center gap-1.5">
          <Button
            type="button"
            variant={expanded ? "secondary" : "ghost"}
            size="xs"
            aria-expanded={expanded}
            onClick={() => setExpanded((prev) => !prev)}
            {...filterIcon.triggerProps}
            className="h-6.5 gap-1 px-2 text-[11px] font-medium"
          >
            <FilterIcon
              size={12}
              className="size-3 shrink-0"
              {...filterIcon.iconProps}
            />
            <span>{t("cleanupBar.toggleButton")}</span>
            {expanded ? (
              <ChevronUpIcon className="size-3 shrink-0" aria-hidden="true" />
            ) : (
              <ChevronDownIcon className="size-3 shrink-0" aria-hidden="true" />
            )}
          </Button>

          {selectedIds.size > 0 && (
            <Badge variant="secondary" className="h-5 rounded-sm px-1.5 text-[10px] tabular-nums">
              {t("cleanupBar.selectedCountBadge", { count: selectedIds.size })}
            </Badge>
          )}
          {olderThanDays !== null && (
            <Badge variant="outline" className="h-5 rounded-sm px-1.5 text-[10px]">
              {t("cleanupBar.daysAgo", { days: olderThanDays })}
            </Badge>
          )}
          {readFilter !== "all" && (
            <Badge variant="outline" className="h-5 rounded-sm px-1.5 text-[10px]">
              {readFilter === "unread"
                ? t("cleanupBar.readUnread")
                : t("cleanupBar.readRead")}
            </Badge>
          )}
          {trimmedSender.length > 0 && (
            <Badge variant="outline" className="h-5 max-w-36 truncate rounded-sm px-1.5 text-[10px]">
              {t("cleanupBar.senderBadge", { sender: trimmedSender })}
            </Badge>
          )}
        </div>

        <div className="flex shrink-0 items-center gap-1">
          <Button
            type="button"
            variant="outline"
            size="xs"
            disabled={!canTriggerCleanup}
            onClick={() => triggerCleanup("trash")}
            {...previewTrashIcon.triggerProps}
            className="h-6.5 gap-1 px-2 text-[11px]"
          >
            <Trash2Icon
              size={12}
              className="size-3"
              {...previewTrashIcon.iconProps}
            />
            <span>{t("cleanupBar.previewCleanup")}</span>
          </Button>
        </div>
      </div>

      {expanded && (
        <div className="mt-2 max-h-[34svh] space-y-2 overflow-y-auto border-t border-border/70 pt-2">
          {hasManualSelection && (
            <p
              role="status"
              className="rounded-md border border-border bg-muted/60 px-2.5 py-1.5 text-[11px] font-medium text-foreground"
            >
              {t("cleanupBar.manualSelectionNotice", {
                count: selectedIds.size,
              })}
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
                aria-label={t("cleanupBar.timeRangeAria")}
                onKeyDown={(event) => {
                  if (hasManualSelection) {
                    return;
                  }
                  handleRadioGroupKeyDown(
                    event,
                    OLDER_THAN_VALUES,
                    OLDER_THAN_VALUES.indexOf(olderThanDays),
                    setOlderThanDays,
                  );
                }}
                className="flex flex-wrap items-center gap-1"
              >
                {olderThanOptions.map((opt, index) => {
                  const isSelected = olderThanDays === opt.value;
                  const activeIndex = olderThanOptions.findIndex(
                    (item) => item.value === olderThanDays,
                  );
                  return (
                    <button
                      key={String(opt.value)}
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
                aria-label={t("cleanupBar.readFilterAria")}
                onKeyDown={(event) => {
                  if (hasManualSelection) {
                    return;
                  }
                  handleRadioGroupKeyDown(
                    event,
                    READ_FILTER_VALUES,
                    READ_FILTER_VALUES.indexOf(readFilter),
                    setReadFilter,
                  );
                }}
                className="flex flex-wrap items-center gap-1"
              >
                {readFilterOptions.map((opt, index) => {
                  const isSelected = readFilter === opt.value;
                  const activeIndex = readFilterOptions.findIndex(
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
            <div className="flex min-w-0 flex-wrap items-center gap-1.5">
              <div className="relative min-w-0 flex-1">
                <Input
                  type="text"
                  value={senderEmail}
                  disabled={hasManualSelection}
                  onChange={(event) => setSenderEmail(event.currentTarget.value)}
                  aria-label={t("cleanupBar.senderAria")}
                  placeholder={t("cleanupBar.senderPlaceholder")}
                  className="h-7 bg-background pr-7 text-xs"
                />
                {senderEmail && (
                  <Tooltip>
                    <TooltipTrigger
                      render={
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon-xs"
                          disabled={hasManualSelection}
                          aria-label={t("cleanupBar.clearSender")}
                          onClick={() => setSenderEmail("")}
                          {...clearSenderIcon.triggerProps}
                          className="absolute top-1/2 right-1 -translate-y-1/2"
                        />
                      }
                    >
                      <XIcon size={12} className="size-3" {...clearSenderIcon.iconProps} />
                    </TooltipTrigger>
                    <TooltipContent side="top">
                      {t("cleanupBar.clearSender")}
                    </TooltipContent>
                  </Tooltip>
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
                  {t("cleanupBar.resetFilters")}
                </Button>
              )}
            </div>
          </fieldset>

          {/* Cleanup action buttons */}
          <div className="flex min-w-0 flex-wrap items-center justify-between gap-2">
            <span className="min-w-0 truncate text-[11px] text-muted-foreground">
              {selectedIds.size > 0
                ? t("cleanupBar.scopeSelected", { count: selectedIds.size })
                : t("cleanupBar.scopeTitle", { title: scopeTitle })}
            </span>

            <div className="flex min-w-0 flex-wrap items-center gap-1">
              <Button
                type="button"
                variant="outline"
                size="xs"
                disabled={!canTriggerCleanup}
                onClick={() => triggerCleanup("archive")}
                {...batchArchiveIcon.triggerProps}
                className="h-7 gap-1 px-2 text-[11px]"
              >
                <ArchiveIcon
                  size={12}
                  className="size-3"
                  {...batchArchiveIcon.iconProps}
                />
                <span>{t("cleanupBar.batchArchive")}</span>
              </Button>
              <Button
                type="button"
                variant="outline"
                size="xs"
                disabled={!canTriggerCleanup}
                onClick={() => triggerCleanup("trash")}
                {...batchTrashIcon.triggerProps}
                className="h-7 gap-1 px-2 text-[11px]"
              >
                <Trash2Icon
                  size={12}
                  className="size-3"
                  {...batchTrashIcon.iconProps}
                />
                <span>{t("cleanupBar.batchTrash")}</span>
              </Button>
              <Button
                type="button"
                variant="outline"
                size="xs"
                disabled={!canTriggerCleanup}
                onClick={() => triggerCleanup("expunge")}
                {...batchExpungeIcon.triggerProps}
                className="h-7 gap-1 border-destructive/30 px-2 text-[11px] text-destructive hover:bg-destructive/10 hover:text-destructive"
              >
                <Trash2Icon
                  size={12}
                  className="size-3"
                  {...batchExpungeIcon.iconProps}
                />
                <span>{t("cleanupBar.batchExpunge")}</span>
              </Button>
              <Button
                type="button"
                variant="secondary"
                size="xs"
                disabled={!targetUnsubscribeId || isUnsubscribing}
                onClick={() => void handleUnsubscribe()}
                {...batchUnsubIcon.triggerProps}
                className="h-7 gap-1 px-2 text-[11px]"
              >
                {isUnsubscribing ? (
                  <Loader2Icon className="size-3 animate-spin" aria-hidden="true" />
                ) : (
                  <BellOffIcon
                    size={12}
                    className="size-3"
                    {...batchUnsubIcon.iconProps}
                  />
                )}
                <span>{t("cleanupBar.quickUnsubscribe")}</span>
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
