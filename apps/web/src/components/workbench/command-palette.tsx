import { useEffect, useMemo, useState } from "react";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { isImeComposingEvent } from "@/lib/ime";
import {
  BellRingIcon,
  ChartColumnIcon,
  CompassIcon,
  CpuIcon,
  InboxIcon,
  KeyRoundIcon,
  LayersIcon,
  MailIcon,
  MoonIcon,
  SearchIcon,
  SparklesIcon,
  SquareCheckIcon,
  SquarePenIcon,
  SunIcon,
  TagIcon,
} from "@animateicons/react/lucide";
import { Loader2Icon, RefreshCwIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Command,
  CommandDialog,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
  CommandSeparator,
  CommandShortcut,
  type CommandIcon,
} from "@/components/ui/command";
import { useDebouncedValue } from "@/hooks/use-debounced-value";
import { PlusIcon as AnimatedPlusIcon } from "@/lib/animated-icons";
import {
  formatRelativeTime,
  formatSenderName,
  formatUserFacingSyncError,
  getProviderLabel,
  getUrgencyMeta,
} from "@/lib/format";
import { getLocalizedCategoryName } from "@/lib/i18n-labels";
import { useTheme } from "@/lib/theme";
import { cn } from "@/lib/utils";
import { useSearchMessages } from "@/services/queries/messages";
import { isTauriRuntime } from "@/services/transport";
import type {
  AccountSummary,
  CategorySummary,
  FolderFilterRole,
  MessageSearchHit,
} from "@/services/transport";

export interface CommandPaletteProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  accounts: AccountSummary[];
  categories: CategorySummary[];
  batchMode: boolean;
  onSelectFolderScope: (folder: FolderFilterRole, accountId: string | null) => void;
  onSelectCategory: (categoryId: string) => void;
  onSelectSearchHit: (hit: MessageSearchHit) => void;
  onOpenCompose?: () => void;
  onOpenAddAccount: () => void;
  onTriggerSync: () => void;
  onRunBatchTriage?: () => void;
  onOpenAiRouting: () => void;
  onOpenAnalytics?: () => void;
  onOpenNotifications?: () => void;
  onOpenRules?: () => void;
  onOpenSettings: () => void;
  onReplayOnboardingTour?: () => void;
  onToggleBatchMode: () => void;
}

interface QuickCommandItem {
  id: string;
  label: string;
  keywords: string;
  shortcut: string;
  icon: CommandIcon;
  onSelect: () => void;
}

function matchesKeyword(haystack: string, keyword: string): boolean {
  if (!keyword) {
    return true;
  }

  return haystack.toLowerCase().includes(keyword);
}

export function CommandPalette({
  open,
  onOpenChange,
  accounts,
  categories,
  batchMode,
  onSelectFolderScope,
  onSelectCategory,
  onSelectSearchHit,
  onOpenCompose,
  onOpenAddAccount,
  onTriggerSync,
  onRunBatchTriage,
  onOpenAiRouting,
  onOpenAnalytics,
  onOpenNotifications,
  onOpenRules,
  onOpenSettings,
  onReplayOnboardingTour,
  onToggleBatchMode,
}: CommandPaletteProps) {
  const { t } = useTranslation(["dialogs", "categories"]);
  const { resolvedTheme, toggleTheme } = useTheme();
  const [searchValue, setSearchValue] = useState("");
  const debouncedQuery = useDebouncedValue(searchValue, 200);
  const trimmedInput = searchValue.trim();
  const trimmedDebounced = debouncedQuery.trim();
  const normalizedKeyword = trimmedInput.toLowerCase();

  const searchQuery = useSearchMessages({ query: trimmedDebounced, limit: 12 }, open);

  const handleOpenChange = (nextOpen: boolean) => {
    if (!nextOpen) {
      setSearchValue("");
    }

    onOpenChange(nextOpen);
  };

  useEffect(() => {
    const tauriMode = isTauriRuntime();

    if (!tauriMode) {
      const handleKeyDown = (event: KeyboardEvent) => {
        if (
          isImeComposingEvent(event) ||
          event.repeat ||
          event.defaultPrevented ||
          event.altKey ||
          event.shiftKey
        ) {
          return;
        }

        if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
          event.preventDefault();

          if (open) {
            setSearchValue("");
          }

          onOpenChange(!open);
        }
      };

      window.addEventListener("keydown", handleKeyDown);

      return () => window.removeEventListener("keydown", handleKeyDown);
    }

    let cancelled = false;
    let unlisten: UnlistenFn | null = null;
    void listen("tuulik://toggle-command-palette", () => {
      if (open) {
        setSearchValue("");
      }

      onOpenChange(!open);
    })
      .then((fn) => {
        if (cancelled) {
          fn();
        } else {
          unlisten = fn;
        }
      })
      .catch(() => {
        // Ignore unavailable Tauri event bridge.
      });

    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [open, onOpenChange]);

  const categoriesById = useMemo(
    () => new Map(categories.map((category) => [category.id, category])),
    [categories],
  );

  const runAndClose = (action: () => void) => {
    action();
    handleOpenChange(false);
  };

  const allQuickCommands: QuickCommandItem[] = [
    ...(onOpenCompose
      ? [
          {
            id: "compose-mail",
            label: t("dialogs:commandPalette.commands.compose"),
            keywords: "写邮件 新邮件 发送 compose new email write",
            shortcut: "Compose",
            icon: (iconProps) => (
              <SquarePenIcon {...iconProps} size={16} className="size-4 shrink-0" />
            ),
            onSelect: onOpenCompose,
          } satisfies QuickCommandItem,
        ]
      : []),
    {
      id: "unified",
      label: t("dialogs:commandPalette.commands.unified"),
      keywords: "全部邮件 all mail inbox",
      shortcut: "All Mail",
      icon: (iconProps) => <InboxIcon {...iconProps} size={16} className="size-4 shrink-0" />,
      onSelect: () => onSelectFolderScope("inbox", null),
    },
    {
      id: "add-account",
      label: t("dialogs:commandPalette.commands.addAccount"),
      keywords: "添加邮箱账号 新增账号 add account imap 163 qq gmail outlook",
      shortcut: "Account",
      icon: (iconProps) => (
        <AnimatedPlusIcon {...iconProps} size={16} className="size-4 shrink-0" />
      ),
      onSelect: onOpenAddAccount,
    },
    {
      id: "sync-now",
      label: t("dialogs:commandPalette.commands.syncNow"),
      keywords: "同步 刷新 sync refresh imap",
      shortcut: "Sync",
      icon: <RefreshCwIcon className="size-4 shrink-0" aria-hidden="true" />,
      onSelect: onTriggerSync,
    },
    ...(onRunBatchTriage
      ? [
          {
            id: "batch-triage",
            label: t("dialogs:commandPalette.commands.batchTriage"),
            keywords: "ai 分类 全部 整理 classify triage batch",
            shortcut: "AI",
            icon: (iconProps) => (
              <SparklesIcon {...iconProps} size={16} className="size-4 shrink-0" />
            ),
            onSelect: onRunBatchTriage,
          } satisfies QuickCommandItem,
        ]
      : []),
    {
      id: "ai-routing",
      label: t("dialogs:commandPalette.commands.aiRouting"),
      keywords: "ai 引擎 规则蒸馏 laya routing 测速",
      shortcut: "L0/L1/L2",
      icon: (iconProps) => <CpuIcon {...iconProps} size={16} className="size-4 shrink-0" />,
      onSelect: onOpenAiRouting,
    },
    ...(onOpenAnalytics
      ? [
          {
            id: "analytics-distillation",
            label: t("dialogs:commandPalette.commands.analytics"),
            keywords: "分析 台账 成本 节省 token 蒸馏 回滚 画像 analytics distillation",
            shortcut: "Analytics",
            icon: (iconProps) => (
              <ChartColumnIcon {...iconProps} size={16} className="size-4 shrink-0" />
            ),
            onSelect: onOpenAnalytics,
          } satisfies QuickCommandItem,
        ]
      : []),
    ...(onOpenNotifications
      ? [
          {
            id: "notifications-policy",
            label: t("dialogs:commandPalette.commands.notifications"),
            keywords: "风铃 通知 摘要 免打扰 digest quiet notifications",
            shortcut: "Notify",
            icon: (iconProps) => (
              <BellRingIcon {...iconProps} size={16} className="size-4 shrink-0" />
            ),
            onSelect: onOpenNotifications,
          } satisfies QuickCommandItem,
        ]
      : []),
    ...(onOpenRules
      ? [
          {
            id: "rules-memory",
            label: t("dialogs:commandPalette.commands.rules"),
            keywords: "规则 硬规则 纠错 记忆 rules memory",
            shortcut: "Rules",
            icon: (iconProps) => (
              <LayersIcon {...iconProps} size={16} className="size-4 shrink-0" />
            ),
            onSelect: onOpenRules,
          } satisfies QuickCommandItem,
        ]
      : []),
    {
      id: "settings",
      label: t("dialogs:commandPalette.commands.settings"),
      keywords: "设置 凭据管理 密钥 settings credentials",
      shortcut: "Settings",
      icon: (iconProps) => <KeyRoundIcon {...iconProps} size={16} className="size-4 shrink-0" />,
      onSelect: onOpenSettings,
    },
    ...(onReplayOnboardingTour
      ? [
          {
            id: "onboarding-tour",
            label: t("dialogs:commandPalette.commands.onboardingTour"),
            keywords: "新手引导 教程 指南 帮助 onboarding tour guide walkthrough",
            shortcut: "Tour",
            icon: (iconProps) => (
              <CompassIcon {...iconProps} size={16} className="size-4 shrink-0" />
            ),
            onSelect: onReplayOnboardingTour,
          } satisfies QuickCommandItem,
        ]
      : []),
  ];

  const quickCommands = allQuickCommands.filter((item) =>
    matchesKeyword(`${item.label} ${item.keywords}`, normalizedKeyword),
  );

  const filteredAccounts = accounts.filter((account) =>
    matchesKeyword(
      `${account.displayName} ${account.email} ${getProviderLabel(account.providerId)}`,
      normalizedKeyword,
    ),
  );

  const filteredCategories = categories.filter((category) => {
    const localized = getLocalizedCategoryName(category.id, category.name);

    return matchesKeyword(
      `${localized} ${category.name} ${category.defaultUrgency}`,
      normalizedKeyword,
    );
  });

  const showThemeCommand = matchesKeyword(
    "切换为浅色主题 切换为深色主题 主题 明暗 theme dark light",
    normalizedKeyword,
  );

  const showBatchCommand = matchesKeyword(
    "进入批量选择模式 退出批量选择模式 批量 batch",
    normalizedKeyword,
  );

  const isSearching =
    trimmedInput.length > 0 &&
    (trimmedInput !== trimmedDebounced || searchQuery.isPending || searchQuery.isFetching);

  const searchHits = trimmedDebounced.length > 0 ? (searchQuery.data ?? []) : [];

  const hasAnyStaticMatches =
    quickCommands.length > 0 ||
    filteredAccounts.length > 0 ||
    filteredCategories.length > 0 ||
    showThemeCommand ||
    showBatchCommand;

  const showEmptyAll =
    trimmedInput.length > 0 &&
    !isSearching &&
    !searchQuery.error &&
    searchHits.length === 0 &&
    !hasAnyStaticMatches;

  return (
    <CommandDialog
      open={open}
      onOpenChange={handleOpenChange}
      title={t("dialogs:commandPalette.title")}
      description={t("dialogs:commandPalette.description")}
      className="sm:max-w-lg"
    >
      <Command shouldFilter={false}>
        <CommandInput
          value={searchValue}
          onValueChange={setSearchValue}
          placeholder={t("dialogs:commandPalette.placeholder")}
        />
        <CommandList className="max-h-96">
          {trimmedInput.length > 0 && (
            <CommandGroup heading={t("dialogs:commandPalette.searchGroup")}>
              {isSearching ? (
                <div
                  role="status"
                  aria-live="polite"
                  className="flex items-center gap-2 px-2 py-4 text-xs text-muted-foreground"
                >
                  <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
                  <span>{t("dialogs:commandPalette.searching", { query: trimmedInput })}</span>
                </div>
              ) : searchQuery.error ? (
                <div
                  role="alert"
                  className="flex items-center justify-between gap-2 rounded-md border border-destructive/30 bg-destructive/5 px-2.5 py-2 text-xs text-destructive"
                >
                  <span className="truncate">
                    {formatUserFacingSyncError(
                      searchQuery.error,
                      t("dialogs:commandPalette.searchErrorFallback"),
                    )}
                  </span>
                  <Button
                    type="button"
                    variant="ghost"
                    size="xs"
                    onClick={() => void searchQuery.refetch()}
                    className="h-6 shrink-0 px-2 text-destructive hover:text-destructive"
                  >
                    {t("dialogs:common.retry")}
                  </Button>
                </div>
              ) : searchHits.length > 0 ? (
                searchHits.map((hit) => {
                  const category = categoriesById.get(hit.categoryId);
                  const categoryLabel = getLocalizedCategoryName(hit.categoryId, category?.name);
                  const urgency = getUrgencyMeta(hit.urgency);

                  return (
                    <CommandItem
                      key={hit.id}
                      value={`search-hit-${hit.id}`}
                      icon={
                        !hit.isRead ? (
                          <span className="mt-1 flex shrink-0 items-center">
                            <span
                              aria-label={t("dialogs:commandPalette.unreadDotLabel")}
                              className="size-1.5 rounded-full bg-foreground"
                            />
                          </span>
                        ) : (
                          (iconProps) => (
                            <SearchIcon
                              {...iconProps}
                              size={14}
                              className="mt-0.5 size-3.5 shrink-0 text-muted-foreground"
                            />
                          )
                        )
                      }
                      onSelect={() => runAndClose(() => onSelectSearchHit(hit))}
                      className="flex items-start gap-2.5 py-2"
                    >
                      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                        <div className="flex items-center justify-between gap-2">
                          <span className="truncate text-xs font-medium text-foreground">
                            {hit.subject}
                          </span>
                          <span className="shrink-0 text-[10px] tabular-nums text-muted-foreground">
                            {formatRelativeTime(hit.receivedAt)}
                          </span>
                        </div>
                        <div className="flex items-center gap-1.5 text-[11px] text-muted-foreground">
                          <span className="truncate font-medium">
                            {formatSenderName(hit.fromName, hit.fromEmail)}
                          </span>
                          <span aria-hidden="true">·</span>
                          <span className="truncate">{hit.snippet}</span>
                        </div>
                        <div className="mt-0.5 flex items-center gap-1.5">
                          <span className="text-[10px] text-muted-foreground">{categoryLabel}</span>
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
                      </div>
                    </CommandItem>
                  );
                })
              ) : (
                <div className="px-2 py-3 text-center text-xs text-muted-foreground">
                  {t("dialogs:commandPalette.noSearchHits", { query: trimmedInput })}
                </div>
              )}
            </CommandGroup>
          )}

          {trimmedInput.length > 0 && hasAnyStaticMatches && <CommandSeparator />}

          {quickCommands.length > 0 && (
            <CommandGroup heading={t("dialogs:commandPalette.quickGroup")}>
              {quickCommands.map((cmd) => (
                <CommandItem
                  key={cmd.id}
                  value={cmd.id}
                  icon={cmd.icon}
                  onSelect={() => runAndClose(cmd.onSelect)}
                >
                  <span>{cmd.label}</span>
                  <CommandShortcut>{cmd.shortcut}</CommandShortcut>
                </CommandItem>
              ))}
            </CommandGroup>
          )}

          {filteredAccounts.length > 0 && (
            <>
              <CommandSeparator />
              <CommandGroup heading={t("dialogs:commandPalette.accountsGroup")}>
                {filteredAccounts.map((account) => (
                  <CommandItem
                    key={account.id}
                    value={`account-${account.id}`}
                    icon={(iconProps) => (
                      <MailIcon {...iconProps} size={16} className="size-4 shrink-0" />
                    )}
                    onSelect={() => runAndClose(() => onSelectFolderScope("inbox", account.id))}
                  >
                    <span className="truncate">{account.displayName}</span>
                    <span className="truncate text-xs text-muted-foreground">{account.email}</span>
                    <CommandShortcut>
                      {t("dialogs:commandPalette.accountUnread", {
                        count: account.unreadCount,
                      })}
                    </CommandShortcut>
                  </CommandItem>
                ))}
              </CommandGroup>
            </>
          )}

          {filteredCategories.length > 0 && (
            <>
              <CommandSeparator />
              <CommandGroup heading={t("dialogs:commandPalette.categoriesGroup")}>
                {filteredCategories.map((category) => (
                  <CommandItem
                    key={category.id}
                    value={`category-${category.id}`}
                    icon={(iconProps) => (
                      <TagIcon {...iconProps} size={16} className="size-4 shrink-0" />
                    )}
                    onSelect={() => runAndClose(() => onSelectCategory(category.id))}
                  >
                    <span>{getLocalizedCategoryName(category.id, category.name)}</span>
                    <CommandShortcut>
                      {getUrgencyMeta(category.defaultUrgency).shortLabel}
                    </CommandShortcut>
                  </CommandItem>
                ))}
              </CommandGroup>
            </>
          )}

          {(showThemeCommand || showBatchCommand) && (
            <>
              <CommandSeparator />
              <CommandGroup heading={t("dialogs:commandPalette.appearanceGroup")}>
                {showThemeCommand && (
                  <CommandItem
                    value="toggle-theme"
                    icon={(iconProps) =>
                      resolvedTheme === "dark" ? (
                        <SunIcon {...iconProps} size={16} className="size-4 shrink-0" />
                      ) : (
                        <MoonIcon {...iconProps} size={16} className="size-4 shrink-0" />
                      )
                    }
                    onSelect={() => runAndClose(toggleTheme)}
                  >
                    <span>
                      {resolvedTheme === "dark"
                        ? t("dialogs:commandPalette.switchLight")
                        : t("dialogs:commandPalette.switchDark")}
                    </span>
                    <CommandShortcut>Theme</CommandShortcut>
                  </CommandItem>
                )}
                {showBatchCommand && (
                  <CommandItem
                    value="toggle-batch"
                    icon={(iconProps) => (
                      <SquareCheckIcon {...iconProps} size={16} className="size-4 shrink-0" />
                    )}
                    onSelect={() => runAndClose(onToggleBatchMode)}
                  >
                    <span>
                      {batchMode
                        ? t("dialogs:commandPalette.exitBatch")
                        : t("dialogs:commandPalette.enterBatch")}
                    </span>
                    <CommandShortcut>Batch</CommandShortcut>
                  </CommandItem>
                )}
              </CommandGroup>
            </>
          )}

          {showEmptyAll && (
            <div className="py-6 text-center text-xs text-muted-foreground">
              {t("dialogs:commandPalette.emptyAll", { query: trimmedInput })}
            </div>
          )}
        </CommandList>
      </Command>
    </CommandDialog>
  );
}
