import { useEffect, useMemo, useState } from "react";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import {
  BarChart3Icon,
  BellRingIcon,
  CheckSquareIcon,
  CpuIcon,
  InboxIcon,
  KeyRoundIcon,
  LayersIcon,
  Loader2Icon,
  MailIcon,
  MoonIcon,
  PlusIcon,
  RefreshCwIcon,
  SearchIcon,
  ShieldAlertIcon,
  SunIcon,
  TagIcon,
  Trash2Icon,
} from "lucide-react";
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
} from "@/components/ui/command";
import { useDebouncedValue } from "@/hooks/use-debounced-value";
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
  pendingApprovalCount: number;
  batchMode: boolean;
  onSelectFolderScope: (folder: FolderFilterRole, accountId: string | null) => void;
  onSelectCategory: (categoryId: string) => void;
  onSelectSearchHit: (hit: MessageSearchHit) => void;
  onOpenAddAccount: () => void;
  onTriggerSync: () => void;
  onOpenApprovals: () => void;
  onOpenTrashCleanup?: () => void;
  onOpenAiRouting: () => void;
  onOpenAnalytics?: () => void;
  onOpenNotifications?: () => void;
  onOpenRules?: () => void;
  onOpenSettings: () => void;
  onToggleBatchMode: () => void;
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
  pendingApprovalCount,
  batchMode,
  onSelectFolderScope,
  onSelectCategory,
  onSelectSearchHit,
  onOpenAddAccount,
  onTriggerSync,
  onOpenApprovals,
  onOpenTrashCleanup,
  onOpenAiRouting,
  onOpenAnalytics,
  onOpenNotifications,
  onOpenRules,
  onOpenSettings,
  onToggleBatchMode,
}: CommandPaletteProps) {
  const { t } = useTranslation(["dialogs", "categories"]);
  const { resolvedTheme, toggleTheme } = useTheme();
  const [searchValue, setSearchValue] = useState("");
  const debouncedQuery = useDebouncedValue(searchValue, 200);
  const trimmedInput = searchValue.trim();
  const trimmedDebounced = debouncedQuery.trim();
  const normalizedKeyword = trimmedInput.toLowerCase();

  const searchQuery = useSearchMessages(
    { query: trimmedDebounced, limit: 12 },
    open,
  );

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
          event.isComposing ||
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

  const quickCommands = [
    {
      id: "unified",
      label: t("dialogs:commandPalette.commands.unified"),
      keywords: "全部邮件 all mail inbox",
      shortcut: "All Mail",
      icon: InboxIcon,
      onSelect: () => onSelectFolderScope("inbox", null),
    },
    {
      id: "add-account",
      label: t("dialogs:commandPalette.commands.addAccount"),
      keywords: "添加邮箱账号 新增账号 add account imap 163 qq gmail outlook",
      shortcut: "Account",
      icon: PlusIcon,
      onSelect: onOpenAddAccount,
    },
    {
      id: "sync-now",
      label: t("dialogs:commandPalette.commands.syncNow"),
      keywords: "同步 刷新 sync refresh imap",
      shortcut: "Sync",
      icon: RefreshCwIcon,
      onSelect: onTriggerSync,
    },
    {
      id: "approvals",
      label: t("dialogs:commandPalette.commands.approvals"),
      keywords: "待审批 提案 清理 approvals review",
      shortcut: t("dialogs:commandPalette.commands.approvalsShortcut", {
        count: pendingApprovalCount,
      }),
      icon: ShieldAlertIcon,
      onSelect: onOpenApprovals,
    },
    ...(onOpenTrashCleanup
      ? [
          {
            id: "trash-cleanup",
            label: t("dialogs:commandPalette.commands.trashCleanup"),
            keywords: "清理 回收站 垃圾箱 批量删除 trash cleanup expunge",
            shortcut: "Cleanup",
            icon: Trash2Icon,
            onSelect: onOpenTrashCleanup,
          },
        ]
      : []),
    {
      id: "ai-routing",
      label: t("dialogs:commandPalette.commands.aiRouting"),
      keywords: "ai 引擎 规则蒸馏 laya routing 测速",
      shortcut: "L0/L1/L2",
      icon: CpuIcon,
      onSelect: onOpenAiRouting,
    },
    ...(onOpenAnalytics
      ? [
          {
            id: "analytics-distillation",
            label: t("dialogs:commandPalette.commands.analytics"),
            keywords: "分析 台账 成本 节省 token 蒸馏 回滚 画像 analytics distillation",
            shortcut: "Analytics",
            icon: BarChart3Icon,
            onSelect: onOpenAnalytics,
          },
        ]
      : []),
    ...(onOpenNotifications
      ? [
          {
            id: "notifications-policy",
            label: t("dialogs:commandPalette.commands.notifications"),
            keywords: "风铃 通知 摘要 免打扰 digest quiet notifications",
            shortcut: "Notify",
            icon: BellRingIcon,
            onSelect: onOpenNotifications,
          },
        ]
      : []),
    ...(onOpenRules
      ? [
          {
            id: "rules-memory",
            label: t("dialogs:commandPalette.commands.rules"),
            keywords: "规则 硬规则 纠错 记忆 rules memory",
            shortcut: "Rules",
            icon: LayersIcon,
            onSelect: onOpenRules,
          },
        ]
      : []),
    {
      id: "settings",
      label: t("dialogs:commandPalette.commands.settings"),
      keywords: "设置 凭据管理 密钥 settings credentials",
      shortcut: "Settings",
      icon: KeyRoundIcon,
      onSelect: onOpenSettings,
    },
  ].filter((item) =>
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
                  <span>
                    {t("dialogs:commandPalette.searching", { query: trimmedInput })}
                  </span>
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
                  const categoryLabel = getLocalizedCategoryName(
                    hit.categoryId,
                    category?.name,
                  );
                  const urgency = getUrgencyMeta(hit.urgency);
                  return (
                    <CommandItem
                      key={hit.id}
                      value={`search-hit-${hit.id}`}
                      onSelect={() => runAndClose(() => onSelectSearchHit(hit))}
                      className="flex items-start gap-2.5 py-2"
                    >
                      <span className="mt-1 flex shrink-0 items-center">
                        {!hit.isRead ? (
                          <span
                            aria-label={t("dialogs:commandPalette.unreadDotLabel")}
                            className="size-1.5 rounded-full bg-foreground"
                          />
                        ) : (
                          <SearchIcon
                            className="size-3.5 text-muted-foreground"
                            aria-hidden="true"
                          />
                        )}
                      </span>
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
                          <span className="text-[10px] text-muted-foreground">
                            {categoryLabel}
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
              {quickCommands.map((cmd) => {
                const Icon = cmd.icon;
                return (
                  <CommandItem
                    key={cmd.id}
                    value={cmd.id}
                    onSelect={() => runAndClose(cmd.onSelect)}
                  >
                    <Icon aria-hidden="true" />
                    <span>{cmd.label}</span>
                    <CommandShortcut>{cmd.shortcut}</CommandShortcut>
                  </CommandItem>
                );
              })}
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
                    onSelect={() =>
                      runAndClose(() => onSelectFolderScope("inbox", account.id))
                    }
                  >
                    <MailIcon aria-hidden="true" />
                    <span className="truncate">{account.displayName}</span>
                    <span className="truncate text-xs text-muted-foreground">
                      {account.email}
                    </span>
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
                    onSelect={() => runAndClose(() => onSelectCategory(category.id))}
                  >
                    <TagIcon aria-hidden="true" />
                    <span>
                      {getLocalizedCategoryName(category.id, category.name)}
                    </span>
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
                    onSelect={() => runAndClose(toggleTheme)}
                  >
                    {resolvedTheme === "dark" ? (
                      <SunIcon aria-hidden="true" />
                    ) : (
                      <MoonIcon aria-hidden="true" />
                    )}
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
                    onSelect={() => runAndClose(onToggleBatchMode)}
                  >
                    <CheckSquareIcon aria-hidden="true" />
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
