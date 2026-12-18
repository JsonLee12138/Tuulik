import { useState, type ReactNode } from "react";
import { Collapsible } from "@base-ui/react/collapsible";
import {
  ArchiveIcon,
  BellRingIcon,
  ChevronRightIcon,
  CommandIcon,
  HashIcon,
  InboxIcon,
  KeyRoundIcon,
  MailIcon,
  MoonIcon,
  PencilIcon,
  SettingsIcon,
  SparklesIcon,
  SquarePenIcon,
  StarIcon,
  SunIcon,
  SunMoonIcon,
  Trash2Icon,
  TriangleAlertIcon,
} from "@animateicons/react/lucide";
import { Loader2Icon, RefreshCwIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import { ProviderIcon } from "@/components/icons/provider-icon";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuTrigger,
} from "@/components/ui/context-menu";
import { Kbd } from "@/components/ui/kbd";
import { ScrollArea } from "@/components/ui/scroll-area";
import { Separator } from "@/components/ui/separator";
import {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarGroupContent,
  SidebarGroupLabel,
  SidebarHeader,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarMenuSub,
  SidebarMenuSubButton,
  SidebarMenuSubItem,
  useSidebar,
} from "@/components/ui/sidebar";
import { Skeleton } from "@/components/ui/skeleton";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import type { BatchTriageProgressEvent } from "@/hooks/use-daemon-events";
import { requestReauthorizeAccount } from "@/hooks/use-daemon-events";
import { PlusIcon as AnimatedPlusIcon } from "@/lib/animated-icons";
import {
  SYSTEM_FOLDER_LIST,
  getCategoryDotClass,
  getLocalizedSyncStatusMeta,
  getProviderLabel,
  getUrgencyMeta,
} from "@/lib/format";
import {
  getLocalizedCategoryName,
  getLocalizedFolderLabel,
} from "@/lib/i18n-labels";
import { useTheme } from "@/lib/theme";
import { cn } from "@/lib/utils";
import { useAppUpdateStore } from "@/services/queries/app-update";
import type {
  AccountSummary,
  AiRoutingStatus,
  BatchTriageScope,
  CategorySummary,
  DaemonStatus,
  FolderCounts,
  FolderFilterRole,
} from "@/services/transport";

export interface SidebarNavProps {
  accounts: AccountSummary[] | undefined;
  accountsLoading: boolean;
  accountsError: unknown;
  categories: CategorySummary[] | undefined;
  categoriesLoading: boolean;
  categoriesError: unknown;
  daemonStatus: DaemonStatus | undefined;
  aiRoutingStatus: AiRoutingStatus | undefined;
  selectedAccountId: string | null;
  selectedCategoryId: string | null;
  selectedFolder?: FolderFilterRole;
  folderCounts?: FolderCounts;
  onSelectFolderScope: (folder: FolderFilterRole, accountId: string | null) => void;
  onSelectCategory: (categoryId: string) => void;
  onOpenCommandPalette: () => void;
  onOpenCompose?: () => void;
  onOpenAddAccount: () => void;
  onEditAccount?: (account: AccountSummary) => void;
  onSyncAccount?: (account: AccountSummary) => void;
  onDeleteAccount?: (account: AccountSummary) => void;
  onOpenAiRouting?: () => void;
  onOpenRules?: () => void;
  onCreateCategory?: () => void;
  onEditCategory?: (category: CategorySummary) => void;
  onDeleteCategory?: (category: CategorySummary) => void;
  onOpenNotifications?: () => void;
  onOpenSettings: () => void;
  batchTriageProgress?: BatchTriageProgressEvent | null;
  isStartingBatchTriage?: boolean;
  isBatchTriageRunning?: boolean;
  onStartBatchTriage?: (scope: BatchTriageScope) => void;
  onCancelBatchTriage?: () => void;
  onRetryLoad: () => void;
}

function TuulikMark() {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      aria-hidden="true"
      className="size-4.5 shrink-0 text-foreground"
    >
      <path
        d="M5 5.5h14M8.5 5.5v7.5M12 5.5v11.5M15.5 5.5v9.25"
        stroke="currentColor"
        strokeWidth="1.75"
        strokeLinecap="round"
      />
      <circle cx="8.5" cy="14.75" r="1.25" fill="currentColor" />
      <circle cx="12" cy="18.75" r="1.25" fill="currentColor" />
      <circle cx="15.5" cy="16.5" r="1.25" fill="currentColor" />
    </svg>
  );
}

export const SIDEBAR_EXPANDED_FOLDER_STORAGE_KEY =
  "tuulik.sidebarExpandedFolder";
export const SIDEBAR_COUNT_MODE_STORAGE_KEY = "tuulik.sidebarCountMode";

type SidebarCountMode = "unread" | "total";

function readInitialCountMode(): SidebarCountMode {
  if (typeof window === "undefined") {
    return "unread";
  }
  try {
    const stored = window.localStorage.getItem(SIDEBAR_COUNT_MODE_STORAGE_KEY);
    if (stored === "total" || stored === "unread") {
      return stored;
    }
  } catch {
    // Ignore storage read errors.
  }
  return "unread";
}

function readInitialExpandedFolder(): FolderFilterRole | null {
  if (typeof window === "undefined") {
    return "inbox";
  }
  try {
    const stored = window.localStorage.getItem(
      SIDEBAR_EXPANDED_FOLDER_STORAGE_KEY,
    );
    if (stored === "none") {
      return null;
    }
    if (
      stored === "inbox" ||
      stored === "starred" ||
      stored === "archive" ||
      stored === "spam" ||
      stored === "trash"
    ) {
      return stored;
    }
  } catch {
    // Ignore storage read errors.
  }
  return "inbox";
}

function getFolderRootCount(
  folderCounts: FolderCounts | undefined,
  role: FolderFilterRole,
  countMode: SidebarCountMode,
): number | undefined {
  if (!folderCounts) {
    return undefined;
  }
  if (countMode === "unread") {
    switch (role) {
      case "inbox":
        return folderCounts.inboxUnread;
      case "starred":
        return folderCounts.starredUnread ?? folderCounts.starredTotal;
      case "archive":
        return folderCounts.archiveUnread ?? folderCounts.archiveTotal;
      case "spam":
        return folderCounts.spamUnread ?? folderCounts.spamTotal;
      case "trash":
        return folderCounts.trashUnread ?? folderCounts.trashTotal;
      default:
        return undefined;
    }
  }
  switch (role) {
    case "inbox":
      return folderCounts.inboxTotal;
    case "starred":
      return folderCounts.starredTotal;
    case "archive":
      return folderCounts.archiveTotal;
    case "spam":
      return folderCounts.spamTotal;
    case "trash":
      return folderCounts.trashTotal;
    default:
      return undefined;
  }
}

function getAccountFolderCount(
  folderCounts: FolderCounts | undefined,
  accountId: string,
  role: FolderFilterRole,
  countMode: SidebarCountMode,
): number | undefined {
  if (!folderCounts?.byAccount) {
    return undefined;
  }
  const bucket = folderCounts.byAccount[accountId];
  if (countMode === "unread") {
    switch (role) {
      case "inbox":
        return bucket?.inboxUnread ?? 0;
      case "starred":
        return bucket?.starredUnread ?? bucket?.starredTotal ?? 0;
      case "archive":
        return bucket?.archiveUnread ?? bucket?.archiveTotal ?? 0;
      case "spam":
        return bucket?.spamUnread ?? bucket?.spamTotal ?? 0;
      case "trash":
        return bucket?.trashUnread ?? bucket?.trashTotal ?? 0;
      default:
        return undefined;
    }
  }
  switch (role) {
    case "inbox":
      return bucket?.inboxTotal ?? 0;
    case "starred":
      return bucket?.starredTotal ?? 0;
    case "archive":
      return bucket?.archiveTotal ?? 0;
    case "spam":
      return bucket?.spamTotal ?? 0;
    case "trash":
      return bucket?.trashTotal ?? 0;
    default:
      return undefined;
  }
}

type AnimatedIconHandleProps = ReturnType<typeof useAnimatedIcon>["iconProps"];

function AnimatedContextMenuItem({
  variant,
  disabled,
  onClick,
  renderIcon,
  label,
}: {
  variant?: "default" | "destructive";
  disabled?: boolean;
  onClick: () => void;
  renderIcon: (iconProps: AnimatedIconHandleProps) => ReactNode;
  label: string;
}) {
  const anim = useAnimatedIcon({ initial: false, hover: true });

  return (
    <ContextMenuItem
      variant={variant}
      disabled={disabled}
      onClick={onClick}
      {...anim.triggerProps}
    >
      {renderIcon(anim.iconProps)}
      <span>{label}</span>
    </ContextMenuItem>
  );
}

function AccountReauthIconButton({
  title,
  ariaLabel,
  onClick,
}: {
  title: string;
  ariaLabel: string;
  onClick: () => void;
}) {
  const anim = useAnimatedIcon({ initial: false, hover: true });

  return (
    <Button
      type="button"
      variant="ghost"
      size="icon-xs"
      title={title}
      aria-label={ariaLabel}
      onClick={onClick}
      {...anim.triggerProps}
      className="size-6 shrink-0 text-destructive hover:bg-destructive/10 hover:text-destructive"
    >
      <KeyRoundIcon size={12} className="size-3" {...anim.iconProps} />
    </Button>
  );
}

function CategoryHoverActionButtons({
  categoryLabel,
  canDeleteCategory,
  editAria,
  editTooltip,
  deleteAria,
  deleteTooltip,
  onEdit,
  onDelete,
}: {
  categoryLabel: string;
  canDeleteCategory: boolean;
  editAria: string;
  editTooltip: string;
  deleteAria: string;
  deleteTooltip: string;
  onEdit?: () => void;
  onDelete?: () => void;
}) {
  const editAnim = useAnimatedIcon({ initial: false, hover: true });
  const deleteAnim = useAnimatedIcon({ initial: false, hover: true });

  return (
    <div
      data-category-label={categoryLabel}
      className="pointer-events-none absolute top-1/2 right-1.5 flex -translate-y-1/2 items-center gap-0.5 opacity-0 transition-opacity group-hover/cat-row:pointer-events-auto group-hover/cat-row:opacity-100 group-focus-within/cat-row:pointer-events-auto group-focus-within/cat-row:opacity-100"
    >
      {onEdit && (
        <Tooltip>
          <TooltipTrigger
            render={
              <button
                type="button"
                aria-label={editAria}
                onClick={onEdit}
                {...editAnim.triggerProps}
                className="flex size-5 items-center justify-center rounded text-muted-foreground hover:bg-sidebar-accent hover:text-foreground"
              />
            }
          >
            <PencilIcon size={12} className="size-3" {...editAnim.iconProps} />
          </TooltipTrigger>
          <TooltipContent side="top">{editTooltip}</TooltipContent>
        </Tooltip>
      )}
      {onDelete && (
        <Tooltip>
          <TooltipTrigger
            render={
              <button
                type="button"
                disabled={!canDeleteCategory}
                aria-label={deleteAria}
                onClick={onDelete}
                {...deleteAnim.triggerProps}
                className="flex size-5 items-center justify-center rounded text-muted-foreground hover:bg-destructive/10 hover:text-destructive disabled:cursor-not-allowed disabled:opacity-35"
              />
            }
          >
            <Trash2Icon size={12} className="size-3" {...deleteAnim.iconProps} />
          </TooltipTrigger>
          <TooltipContent side="top">{deleteTooltip}</TooltipContent>
        </Tooltip>
      )}
    </div>
  );
}

export function SidebarNav({
  accounts,
  accountsLoading,
  accountsError,
  categories,
  categoriesLoading,
  categoriesError,
  daemonStatus: _daemonStatus,
  aiRoutingStatus: _aiRoutingStatus,
  selectedAccountId,
  selectedCategoryId,
  selectedFolder = "inbox",
  folderCounts,
  onSelectFolderScope,
  onSelectCategory,
  onOpenCommandPalette,
  onOpenCompose,
  onOpenAddAccount,
  onEditAccount,
  onSyncAccount,
  onDeleteAccount,
  onOpenAiRouting: _onOpenAiRouting,
  onOpenRules: _onOpenRules,
  onCreateCategory,
  onEditCategory,
  onDeleteCategory,
  onOpenNotifications,
  onOpenSettings,
  batchTriageProgress = null,
  isStartingBatchTriage = false,
  isBatchTriageRunning = false,
  onStartBatchTriage,
  onCancelBatchTriage,
  onRetryLoad: _onRetryLoad,
}: SidebarNavProps) {
  const { t } = useTranslation(["folders", "categories", "sync", "settings"]);
  const { preference, toggleTheme } = useTheme();
  const { state, isMobile } = useSidebar();
  const updateSnapshot = useAppUpdateStore();
  const hasAvailableUpdate = Boolean(updateSnapshot.availableUpdate);
  const commandIcon = useAnimatedIcon({ initial: true, hover: true });
  const themeIcon = useAnimatedIcon({ initial: true, hover: true });
  const countModeIcon = useAnimatedIcon({ initial: true, hover: true });
  const composeIcon = useAnimatedIcon({ initial: true, hover: true });
  const inboxFolderIcon = useAnimatedIcon({ initial: true, hover: true });
  const starredFolderIcon = useAnimatedIcon({ initial: true, hover: true });
  const archiveFolderIcon = useAnimatedIcon({ initial: true, hover: true });
  const spamFolderIcon = useAnimatedIcon({ initial: true, hover: true });
  const trashFolderIcon = useAnimatedIcon({ initial: true, hover: true });
  const addAccountIcon = useAnimatedIcon({ initial: true, hover: true });
  const addAccountCollapsedIcon = useAnimatedIcon({ initial: true, hover: true });
  const addCategoryIcon = useAnimatedIcon({ initial: true, hover: true });
  const notificationsIcon = useAnimatedIcon({ initial: true, hover: true });
  const notificationsCollapsedIcon = useAnimatedIcon({ initial: true, hover: true });
  const batchTriageIcon = useAnimatedIcon({ initial: true, hover: true });
  const settingsIcon = useAnimatedIcon({ initial: true, hover: true });

  const getFolderIconControl = (role: FolderFilterRole) => {
    switch (role) {
      case "inbox":
        return inboxFolderIcon;
      case "starred":
        return starredFolderIcon;
      case "archive":
        return archiveFolderIcon;
      case "spam":
        return spamFolderIcon;
      case "trash":
      default:
        return trashFolderIcon;
    }
  };
  const isCollapsed = state === "collapsed" && !isMobile;
  const [expandedFolder, setExpandedFolder] = useState<FolderFilterRole | null>(
    () => readInitialExpandedFolder(),
  );
  const [countMode, setCountMode] = useState<SidebarCountMode>(() =>
    readInitialCountMode(),
  );
  const [batchTriageExpanded, setBatchTriageExpanded] = useState(false);

  const toggleCountMode = () => {
    const next: SidebarCountMode = countMode === "unread" ? "total" : "unread";
    setCountMode(next);
    try {
      window.localStorage.setItem(SIDEBAR_COUNT_MODE_STORAGE_KEY, next);
    } catch {
      // Ignore storage write errors.
    }
  };
  const nextThemeAria =
    preference === "light"
      ? t("folders:sidebar.switchDark")
      : preference === "dark"
        ? t("folders:sidebar.switchSystem")
        : t("folders:sidebar.switchLight");
  const nextThemeTooltip =
    preference === "light"
      ? t("folders:sidebar.switchDarkTooltip")
      : preference === "dark"
        ? t("folders:sidebar.switchSystemTooltip")
        : t("folders:sidebar.switchLightTooltip");

  const handleAccordionChange = (role: FolderFilterRole, nextOpen: boolean) => {
    const nextValue = nextOpen ? role : null;
    setExpandedFolder(nextValue);
    try {
      window.localStorage.setItem(
        SIDEBAR_EXPANDED_FOLDER_STORAGE_KEY,
        nextValue ?? "none",
      );
    } catch {
      // Ignore storage write errors.
    }
  };

  const renderFolderIcon = (
    role: FolderFilterRole,
    iconProps: AnimatedIconHandleProps,
  ) => {
    switch (role) {
      case "inbox":
        return <InboxIcon size={16} className="size-4 shrink-0" {...iconProps} />;
      case "starred":
        return <StarIcon size={16} className="size-4 shrink-0" {...iconProps} />;
      case "archive":
        return <ArchiveIcon size={16} className="size-4 shrink-0" {...iconProps} />;
      case "spam":
        return (
          <TriangleAlertIcon size={16} className="size-4 shrink-0" {...iconProps} />
        );
      case "trash":
      default:
        return <Trash2Icon size={16} className="size-4 shrink-0" {...iconProps} />;
    }
  };

  return (
    <Sidebar
      collapsible="icon"
      className="border-r border-sidebar-border md:bottom-(--status-bar-height) md:h-[calc(100svh-var(--status-bar-height))]"
    >
      <SidebarHeader className="gap-2.5 border-b border-sidebar-border px-3 py-2.5 group-data-[collapsible=icon]:items-center group-data-[collapsible=icon]:px-2">
        <div className="flex items-center justify-between gap-2 group-data-[collapsible=icon]:flex-col group-data-[collapsible=icon]:justify-center group-data-[collapsible=icon]:gap-1.5">
          <div className="flex min-w-0 items-center gap-2 group-data-[collapsible=icon]:gap-0">
            <span className="flex size-7 shrink-0 items-center justify-center rounded-md border border-sidebar-border bg-background">
              <TuulikMark />
            </span>
            {!isCollapsed && (
              <div className="flex min-w-0 items-baseline gap-1.5 group-data-[collapsible=icon]:hidden">
                <span className="truncate text-sm font-semibold tracking-tight text-sidebar-foreground">
                  Tuulik
                </span>
                <span className="text-xs text-muted-foreground">
                  {t("folders:sidebar.tagline")}
                </span>
              </div>
            )}
          </div>

          <div className="flex items-center gap-1">
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label={nextThemeAria}
                    onClick={toggleTheme}
                    {...themeIcon.triggerProps}
                  />
                }
              >
                {preference === "light" ? (
                  <SunIcon
                    size={14}
                    className="size-3.5"
                    {...themeIcon.iconProps}
                  />
                ) : preference === "dark" ? (
                  <MoonIcon
                    size={14}
                    className="size-3.5"
                    {...themeIcon.iconProps}
                  />
                ) : (
                  <SunMoonIcon
                    size={14}
                    className="size-3.5"
                    {...themeIcon.iconProps}
                  />
                )}
              </TooltipTrigger>
              <TooltipContent side={isCollapsed ? "right" : "bottom"}>
                {nextThemeTooltip}
              </TooltipContent>
            </Tooltip>
          </div>
        </div>

        <div className="flex items-center gap-1 group-data-[collapsible=icon]:flex-col group-data-[collapsible=icon]:gap-1.5">
          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="control"
                  size="sm"
                  data-tour="sidebar-command-palette"
                  onClick={onOpenCommandPalette}
                  {...commandIcon.triggerProps}
                  className="h-8 min-w-0 flex-1 justify-between px-2.5 text-xs text-muted-foreground hover:text-foreground group-data-[collapsible=icon]:size-8 group-data-[collapsible=icon]:flex-none group-data-[collapsible=icon]:justify-center group-data-[collapsible=icon]:px-0"
                />
              }
            >
              <span className="flex items-center gap-1.5 truncate group-data-[collapsible=icon]:gap-0">
                <CommandIcon
                  size={14}
                  className="size-3.5 shrink-0"
                  {...commandIcon.iconProps}
                />
                <span className="truncate group-data-[collapsible=icon]:sr-only">
                  {t("folders:sidebar.commandPalette")}
                </span>
              </span>
              {!isCollapsed && (
                <Kbd className="h-5 px-1.5 text-[10px] group-data-[collapsible=icon]:hidden">
                  ⌘K
                </Kbd>
              )}
            </TooltipTrigger>
            <TooltipContent side="right" hidden={!isCollapsed}>
              {t("folders:sidebar.commandPaletteTooltip")}
            </TooltipContent>
          </Tooltip>

          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="outline"
                  size="icon-sm"
                  aria-label={
                    countMode === "unread"
                      ? t("folders:sidebar.countModeUnread")
                      : t("folders:sidebar.countModeTotal")
                  }
                  aria-pressed={countMode === "total"}
                  onClick={toggleCountMode}
                  {...countModeIcon.triggerProps}
                  className="size-8 shrink-0 bg-background/80 text-muted-foreground hover:text-foreground"
                />
              }
            >
              {countMode === "unread" ? (
                <MailIcon
                  size={14}
                  className="size-3.5"
                  {...countModeIcon.iconProps}
                />
              ) : (
                <HashIcon
                  size={14}
                  className="size-3.5"
                  {...countModeIcon.iconProps}
                />
              )}
            </TooltipTrigger>
            <TooltipContent side={isCollapsed ? "right" : "bottom"}>
              {countMode === "unread"
                ? t("folders:sidebar.countModeUnread")
                : t("folders:sidebar.countModeTotal")}
            </TooltipContent>
          </Tooltip>
        </div>

        {onOpenCompose && (
          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="default"
                  size="sm"
                  onClick={onOpenCompose}
                  {...composeIcon.triggerProps}
                  className="h-8 w-full justify-center gap-1.5 text-xs font-medium group-data-[collapsible=icon]:size-8 group-data-[collapsible=icon]:px-0"
                />
              }
            >
              <SquarePenIcon
                size={14}
                className="size-3.5 shrink-0"
                {...composeIcon.iconProps}
              />
              <span className="truncate group-data-[collapsible=icon]:sr-only">
                {t("folders:sidebar.compose")}
              </span>
            </TooltipTrigger>
            <TooltipContent side="right" hidden={!isCollapsed}>
              {t("folders:sidebar.composeTooltip")}
            </TooltipContent>
          </Tooltip>
        )}
      </SidebarHeader>

      <SidebarContent className="min-h-0 overflow-hidden">
        <ScrollArea className="h-full overflow-x-hidden">
          <nav
            aria-label={t("folders:sidebar.navLabel")}
            className="flex w-full min-w-0 flex-col gap-1 overflow-x-hidden py-1.5"
          >
            {/* 5 Single-Open Accordion Mailbox Trees */}
            <SidebarGroup
              data-tour="sidebar-mailboxes"
              className="py-1 group-data-[collapsible=icon]:items-center"
            >
              <SidebarGroupLabel className="flex items-center justify-between px-2.5 text-[11px] font-medium text-muted-foreground group-data-[collapsible=icon]:hidden">
                <span>{t("folders:sidebar.accountsGroup")}</span>
                {!isCollapsed && (
                  <Button
                    type="button"
                    variant="ghost"
                    size="xs"
                    onClick={onOpenAddAccount}
                    {...addAccountIcon.triggerProps}
                    className="h-5 gap-1 px-1.5 text-[11px] text-muted-foreground hover:text-foreground"
                  >
                    <AnimatedPlusIcon
                      size={12}
                      className="size-3"
                      {...addAccountIcon.iconProps}
                    />
                    <span>{t("folders:sidebar.addAccount")}</span>
                  </Button>
                )}
              </SidebarGroupLabel>
              <SidebarGroupContent>
                <SidebarMenu className="group-data-[collapsible=icon]:items-center">
                  {SYSTEM_FOLDER_LIST.map((folder) => {
                    const isRootActive =
                      selectedFolder === folder.role &&
                      selectedAccountId === null &&
                      selectedCategoryId === null;
                    const isExpanded = !isCollapsed && expandedFolder === folder.role;
                    const count = getFolderRootCount(
                      folderCounts,
                      folder.role,
                      countMode,
                    );
                    const folderLabel = getLocalizedFolderLabel(folder.role);
                    const folderIcon = getFolderIconControl(folder.role);
                    const tooltipLabel =
                      typeof count === "number" && count > 0
                        ? folder.role === "inbox"
                          ? countMode === "unread"
                            ? t("folders:sidebar.unifiedInboxTooltipUnread", {
                                count,
                              })
                            : t("folders:sidebar.unifiedInboxTooltipTotal", {
                                count,
                              })
                          : t("folders:sidebar.folderTooltipCount", {
                              label: folderLabel,
                              count,
                            })
                        : folderLabel;

                    return (
                      <Collapsible.Root
                        key={folder.role}
                        open={isExpanded}
                        onOpenChange={(nextOpen) =>
                          handleAccordionChange(folder.role, nextOpen)
                        }
                        render={(props) => <SidebarMenuItem {...props} />}
                      >
                        {isCollapsed ? (
                          <div className="flex w-full min-w-0 items-center justify-center">
                            <SidebarMenuButton
                              isActive={isRootActive}
                              data-folder-role={folder.role}
                              tooltip={tooltipLabel}
                              onClick={() => onSelectFolderScope(folder.role, null)}
                              {...folderIcon.triggerProps}
                              className="h-8 flex-none justify-center gap-0 px-2.5"
                            >
                              {renderFolderIcon(folder.role, folderIcon.iconProps)}
                              <span className="sr-only">{folderLabel}</span>
                            </SidebarMenuButton>
                          </div>
                        ) : (
                          <div
                            data-folder-row={folder.role}
                            data-active={isRootActive}
                            {...folderIcon.triggerProps}
                            className={cn(
                              "group/folder-row flex h-8 w-full min-w-0 items-center rounded-md px-2.5 text-sm transition-colors hover:bg-sidebar-accent hover:text-sidebar-accent-foreground has-[[data-slot=sidebar-menu-button]:focus-visible]:ring-2 has-[[data-slot=sidebar-menu-button]:focus-visible]:ring-sidebar-ring",
                              isRootActive &&
                                "bg-sidebar-accent font-medium text-sidebar-accent-foreground",
                            )}
                          >
                            <button
                              type="button"
                              data-slot="sidebar-menu-button"
                              data-folder-role={folder.role}
                              data-active={isRootActive}
                              onClick={() => onSelectFolderScope(folder.role, null)}
                              className="flex h-full min-w-0 flex-1 items-center gap-2 bg-transparent text-left outline-hidden"
                            >
                              {renderFolderIcon(folder.role, folderIcon.iconProps)}
                              <span className="min-w-0 flex-1 truncate font-medium">
                                {folderLabel}
                              </span>
                              {typeof count === "number" && count > 0 && (
                                <div className="ml-auto shrink-0 text-xs tabular-nums text-muted-foreground">
                                  {count}
                                </div>
                              )}
                            </button>
                            <Tooltip>
                              <TooltipTrigger
                                render={
                                  <Collapsible.Trigger
                                    type="button"
                                    data-folder-toggle={folder.role}
                                    onClick={(event) => event.stopPropagation()}
                                    aria-label={
                                      isExpanded
                                        ? t("folders:sidebar.collapseFolderAria", {
                                            label: folderLabel,
                                          })
                                        : t("folders:sidebar.expandFolderAria", {
                                            label: folderLabel,
                                          })
                                    }
                                    className="ml-1 flex size-6 shrink-0 items-center justify-center rounded-sm bg-transparent text-muted-foreground transition-colors hover:text-foreground focus-visible:outline-hidden focus-visible:ring-1 focus-visible:ring-sidebar-ring"
                                  />
                                }
                              >
                                <ChevronRightIcon
                                  aria-hidden="true"
                                  className={cn(
                                    "size-3.5 transition-transform duration-150",
                                    isExpanded && "rotate-90",
                                  )}
                                />
                              </TooltipTrigger>
                              <TooltipContent side="right">
                                {isExpanded
                                  ? t("folders:sidebar.collapseFolderAria", {
                                      label: folderLabel,
                                    })
                                  : t("folders:sidebar.expandFolderAria", {
                                      label: folderLabel,
                                    })}
                              </TooltipContent>
                            </Tooltip>
                          </div>
                        )}

                        {!isCollapsed && (
                          <Collapsible.Panel>
                            <SidebarMenuSub
                              data-folder-sub={folder.role}
                              className="mr-0 pr-0"
                            >
                              {accountsLoading && (
                                <div
                                  className="space-y-1.5 py-1"
                                  aria-label={t("folders:sidebar.accountsLoading")}
                                >
                                  <Skeleton className="h-7 w-full rounded-md" />
                                  <Skeleton className="h-7 w-5/6 rounded-md" />
                                </div>
                              )}

                              {!accountsLoading &&
                                !accountsError &&
                                (accounts ?? []).length === 0 && (
                                  <div className="px-2 py-1 text-[11px] text-muted-foreground">
                                    {t("folders:sidebar.emptyFolderAccounts")}
                                  </div>
                                )}

                              {!accountsLoading &&
                                !accountsError &&
                                (accounts ?? []).map((account) => {
                                  const syncMeta = getLocalizedSyncStatusMeta(
                                    account.syncStatus,
                                  );
                                  const hasDuplicateEmail =
                                    (accounts ?? []).filter(
                                      (item) =>
                                        item.email.trim().toLowerCase() ===
                                        account.email.trim().toLowerCase(),
                                    ).length > 1;
                                  const accountEmailLabel = hasDuplicateEmail
                                    ? `${account.email} · ${getProviderLabel(account.providerId)}`
                                    : account.email;
                                  const isSubActive =
                                    selectedFolder === folder.role &&
                                    selectedAccountId === account.id &&
                                    selectedCategoryId === null;
                                  const accountCount = getAccountFolderCount(
                                    folderCounts,
                                    account.id,
                                    folder.role,
                                    countMode,
                                  );
                                  const accountSubRow = (
                                    <SidebarMenuSubItem className="flex items-center gap-1">
                                      <SidebarMenuSubButton
                                        render={<button type="button" />}
                                        size="sm"
                                        isActive={isSubActive}
                                        data-folder-role={folder.role}
                                        data-account-id={account.id}
                                        title={
                                          typeof accountCount === "number"
                                            ? t("folders:sidebar.folderAccountTooltip", {
                                                account: account.displayName,
                                                email: accountEmailLabel,
                                                label: folderLabel,
                                                count: accountCount,
                                              })
                                            : `${account.displayName} (${accountEmailLabel})`
                                        }
                                        onClick={() =>
                                          onSelectFolderScope(folder.role, account.id)
                                        }
                                        className="h-auto min-h-8 min-w-0 flex-1 justify-start gap-2 px-2 py-1 text-left"
                                      >
                                        <span className="relative flex size-4 shrink-0 items-center justify-center">
                                          <ProviderIcon
                                            providerId={account.providerId}
                                            size={14}
                                          />
                                          <span
                                            aria-hidden="true"
                                            title={syncMeta.label}
                                            className={cn(
                                              "absolute -right-0.5 -bottom-0.5 size-1.5 rounded-full ring-2 ring-sidebar",
                                              syncMeta.dotClass,
                                            )}
                                          />
                                          <span className="sr-only">
                                            {syncMeta.label}
                                          </span>
                                        </span>
                                        <div className="min-w-0 flex-1 leading-tight">
                                          <span className="block truncate text-xs font-medium text-sidebar-foreground">
                                            {account.displayName}
                                          </span>
                                          <span className="block truncate text-[10px] text-muted-foreground">
                                            {accountEmailLabel}
                                          </span>
                                        </div>
                                        {typeof accountCount === "number" && (
                                          <div
                                            data-account-folder-count={accountCount}
                                            className={cn(
                                              "ml-auto shrink-0 text-xs tabular-nums",
                                              accountCount > 0
                                                ? "text-muted-foreground"
                                                : "text-muted-foreground/60",
                                            )}
                                          >
                                            {accountCount}
                                          </div>
                                        )}
                                      </SidebarMenuSubButton>
                                      {account.syncStatus === "authExpired" && (
                                        <AccountReauthIconButton
                                          title={t("settings:accounts.reauthorize")}
                                          ariaLabel={t(
                                            "settings:accounts.reauthorizeAria",
                                            { email: accountEmailLabel },
                                          )}
                                          onClick={() =>
                                            requestReauthorizeAccount(
                                              account.id,
                                              account.lastError,
                                            )
                                          }
                                        />
                                      )}
                                    </SidebarMenuSubItem>
                                  );

                                  return (
                                    <ContextMenu key={account.id}>
                                      <ContextMenuTrigger
                                        render={<div className="w-full" />}
                                      >
                                        {accountSubRow}
                                      </ContextMenuTrigger>
                                      <ContextMenuContent>
                                        {onEditAccount && (
                                          <AnimatedContextMenuItem
                                            onClick={() => onEditAccount(account)}
                                            renderIcon={(iconProps) => (
                                              <PencilIcon size={14} {...iconProps} />
                                            )}
                                            label={t("folders:sidebar.contextMenu.edit")}
                                          />
                                        )}
                                        {onSyncAccount && (
                                          <ContextMenuItem
                                            onClick={() => onSyncAccount(account)}
                                          >
                                            <RefreshCwIcon
                                              className="size-3.5"
                                              aria-hidden="true"
                                            />
                                            <span>
                                              {t("folders:sidebar.contextMenu.sync")}
                                            </span>
                                          </ContextMenuItem>
                                        )}
                                        <AnimatedContextMenuItem
                                          onClick={() =>
                                            requestReauthorizeAccount(
                                              account.id,
                                              account.lastError,
                                            )
                                          }
                                          renderIcon={(iconProps) => (
                                            <KeyRoundIcon size={14} {...iconProps} />
                                          )}
                                          label={t("folders:sidebar.contextMenu.reauthorize")}
                                        />
                                        {onDeleteAccount && (
                                          <AnimatedContextMenuItem
                                            variant="destructive"
                                            onClick={() => onDeleteAccount(account)}
                                            renderIcon={(iconProps) => (
                                              <Trash2Icon size={14} {...iconProps} />
                                            )}
                                            label={t("folders:sidebar.contextMenu.delete")}
                                          />
                                        )}
                                      </ContextMenuContent>
                                    </ContextMenu>
                                  );
                                })}
                            </SidebarMenuSub>
                          </Collapsible.Panel>
                        )}
                      </Collapsible.Root>
                    );
                  })}

                  {isCollapsed && (
                    <SidebarMenuItem>
                      <SidebarMenuButton
                        tooltip={t("folders:sidebar.addAccount")}
                        onClick={onOpenAddAccount}
                        {...addAccountCollapsedIcon.triggerProps}
                        className="h-8 px-2.5 group-data-[collapsible=icon]:justify-center group-data-[collapsible=icon]:gap-0"
                      >
                        <AnimatedPlusIcon
                          size={16}
                          className="size-4 shrink-0"
                          {...addAccountCollapsedIcon.iconProps}
                        />
                        <span className="sr-only">
                          {t("folders:sidebar.addAccount")}
                        </span>
                      </SidebarMenuButton>
                    </SidebarMenuItem>
                  )}
                </SidebarMenu>
              </SidebarGroupContent>
            </SidebarGroup>

            <Separator className="mx-2.5 w-auto bg-sidebar-border group-data-[collapsible=icon]:mx-2" />

            {/* AI Categories with Wind-Chime Urgency Badges */}
            <SidebarGroup
              data-tour="sidebar-categories"
              className="py-1 group-data-[collapsible=icon]:items-center"
            >
              <SidebarGroupLabel className="flex items-center justify-between px-2.5 text-[11px] font-medium text-muted-foreground group-data-[collapsible=icon]:hidden">
                <span>{t("folders:sidebar.categoriesGroup")}</span>
                <div className="flex items-center gap-0.5">
                  {onCreateCategory && !isCollapsed && (
                    <Button
                      type="button"
                      variant="ghost"
                      size="xs"
                      onClick={onCreateCategory}
                      aria-label={t("folders:sidebar.addCategoryAria")}
                      {...addCategoryIcon.triggerProps}
                      className="h-5 gap-0.5 px-1.5 text-[11px] text-muted-foreground hover:text-foreground"
                    >
                      <AnimatedPlusIcon
                        size={12}
                        className="size-3"
                        {...addCategoryIcon.iconProps}
                      />
                      <span>{t("folders:sidebar.addCategoryShort")}</span>
                    </Button>
                  )}
                  {onOpenNotifications && !isCollapsed ? (
                    <Button
                      type="button"
                      variant="ghost"
                      size="xs"
                      onClick={onOpenNotifications}
                      aria-label={t("folders:sidebar.notificationsButtonAria")}
                      {...notificationsIcon.triggerProps}
                      className="h-5 gap-1 px-1.5 text-[11px] text-muted-foreground hover:text-foreground"
                    >
                      <BellRingIcon
                        size={12}
                        className="size-3"
                        {...notificationsIcon.iconProps}
                      />
                      <span>{t("folders:sidebar.notificationsShort")}</span>
                    </Button>
                  ) : (
                    <BellRingIcon className="size-3 opacity-60" aria-hidden="true" />
                  )}
                </div>
              </SidebarGroupLabel>
              <SidebarGroupContent>
                <SidebarMenu className="group-data-[collapsible=icon]:items-center">
                  {categoriesLoading && !isCollapsed && (
                    <div
                      className="space-y-1.5 px-2.5 py-1"
                      aria-label={t("folders:sidebar.categoriesLoading")}
                    >
                      <Skeleton className="h-7 w-full rounded-md" />
                      <Skeleton className="h-7 w-11/12 rounded-md" />
                      <Skeleton className="h-7 w-4/5 rounded-md" />
                    </div>
                  )}

                  {!categoriesLoading &&
                    !categoriesError &&
                    (categories ?? []).map((category) => {
                      const urgency = getUrgencyMeta(category.defaultUrgency);
                      const isActive = selectedCategoryId === category.id;
                      const categoryLabel = getLocalizedCategoryName(
                        category.id,
                        category.name,
                      );
                      const canDeleteCategory = (categories?.length ?? 0) > 1;
                      const categoryDisplayCount =
                        countMode === "unread"
                          ? category.unreadCount
                          : category.totalCount;
                      const categoryButton = (
                        <SidebarMenuButton
                          isActive={isActive}
                          tooltip={
                            countMode === "unread"
                              ? t("folders:sidebar.categoryTooltip", {
                                  name: categoryLabel,
                                  urgency: urgency.shortLabel,
                                  count: categoryDisplayCount,
                                })
                              : t("folders:sidebar.categoryTooltipTotal", {
                                  name: categoryLabel,
                                  urgency: urgency.shortLabel,
                                  count: categoryDisplayCount,
                                })
                          }
                          onClick={() => onSelectCategory(category.id)}
                          className={cn(
                            "h-8.5 w-full gap-2 px-2.5 group-data-[collapsible=icon]:justify-center group-data-[collapsible=icon]:gap-0",
                            !isCollapsed &&
                              (onEditCategory || onDeleteCategory) &&
                              "pr-2 transition-[padding] duration-150 group-hover/cat-row:pr-13 group-focus-within/cat-row:pr-13",
                          )}
                        >
                          <span
                            aria-hidden="true"
                            className="flex size-4 shrink-0 items-center justify-center"
                          >
                            <span
                              className={cn(
                                "size-2.5 rounded-full",
                                getCategoryDotClass(category.colorToken),
                              )}
                            />
                          </span>
                          <span className="min-w-0 flex-1 truncate text-xs font-medium group-data-[collapsible=icon]:sr-only">
                            {categoryLabel}
                          </span>
                          {!isCollapsed && (
                            <>
                              <Badge
                                variant="outline"
                                className={cn(
                                  "h-4.5 shrink-0 rounded-sm px-1.5 text-[10px] font-medium leading-none",
                                  urgency.badgeClass,
                                )}
                              >
                                {urgency.shortLabel}
                              </Badge>
                              <span
                                aria-label={
                                  countMode === "unread"
                                    ? t("folders:sidebar.categoryUnreadAria", {
                                        name: categoryLabel,
                                        count: categoryDisplayCount,
                                      })
                                    : t("folders:sidebar.categoryTotalAria", {
                                        name: categoryLabel,
                                        count: categoryDisplayCount,
                                      })
                                }
                                className="w-5 shrink-0 text-right text-[11px] tabular-nums text-muted-foreground"
                              >
                                {categoryDisplayCount}
                              </span>
                            </>
                          )}
                        </SidebarMenuButton>
                      );

                      return (
                        <SidebarMenuItem key={category.id} className="group/cat-row">
                          {isCollapsed && (onEditCategory || onDeleteCategory) ? (
                            <ContextMenu>
                              <ContextMenuTrigger
                                render={
                                  <div className="flex w-full items-center justify-center" />
                                }
                              >
                                {categoryButton}
                              </ContextMenuTrigger>
                              <ContextMenuContent>
                                {onEditCategory && (
                                  <AnimatedContextMenuItem
                                    onClick={() => onEditCategory(category)}
                                    renderIcon={(iconProps) => (
                                      <PencilIcon size={14} {...iconProps} />
                                    )}
                                    label={t("folders:sidebar.editCategoryActionAria")}
                                  />
                                )}
                                {onDeleteCategory && (
                                  <AnimatedContextMenuItem
                                    variant="destructive"
                                    disabled={!canDeleteCategory}
                                    onClick={() => onDeleteCategory(category)}
                                    renderIcon={(iconProps) => (
                                      <Trash2Icon size={14} {...iconProps} />
                                    )}
                                    label={t("folders:sidebar.deleteCategoryActionAria")}
                                  />
                                )}
                              </ContextMenuContent>
                            </ContextMenu>
                          ) : (
                            <div className="relative flex w-full items-center">
                              {categoryButton}
                              {!isCollapsed && (onEditCategory || onDeleteCategory) && (
                                <CategoryHoverActionButtons
                                  categoryLabel={categoryLabel}
                                  canDeleteCategory={canDeleteCategory}
                                  editAria={t("folders:sidebar.editCategoryActionAria")}
                                  editTooltip={t("folders:sidebar.editCategoryAria", {
                                    name: categoryLabel,
                                  })}
                                  deleteAria={t("folders:sidebar.deleteCategoryActionAria")}
                                  deleteTooltip={t("folders:sidebar.deleteCategoryAria", {
                                    name: categoryLabel,
                                  })}
                                  onEdit={
                                    onEditCategory
                                      ? () => onEditCategory(category)
                                      : undefined
                                  }
                                  onDelete={
                                    onDeleteCategory
                                      ? () => onDeleteCategory(category)
                                      : undefined
                                  }
                                />
                              )}
                            </div>
                          )}
                        </SidebarMenuItem>
                      );
                    })}

                  {isCollapsed && onOpenNotifications && (
                    <SidebarMenuItem>
                      <SidebarMenuButton
                        tooltip={t("folders:sidebar.notificationsButtonAria")}
                        onClick={onOpenNotifications}
                        {...notificationsCollapsedIcon.triggerProps}
                        className="h-8 px-2.5 group-data-[collapsible=icon]:justify-center group-data-[collapsible=icon]:gap-0"
                      >
                        <BellRingIcon
                          size={16}
                          className="size-4 shrink-0"
                          {...notificationsCollapsedIcon.iconProps}
                        />
                        <span className="sr-only">
                          {t("folders:sidebar.notificationsButtonAria")}
                        </span>
                      </SidebarMenuButton>
                    </SidebarMenuItem>
                  )}
                </SidebarMenu>
              </SidebarGroupContent>
            </SidebarGroup>
          </nav>
        </ScrollArea>
      </SidebarContent>

      {/* Governance & AI Engine Entries */}
      <SidebarFooter className="gap-1 border-t border-sidebar-border p-2 group-data-[collapsible=icon]:items-center">
        <SidebarMenu className="group-data-[collapsible=icon]:items-center">
          {onStartBatchTriage && (
            <Collapsible.Root
              open={!isCollapsed && batchTriageExpanded}
              onOpenChange={setBatchTriageExpanded}
              render={(props) => <SidebarMenuItem {...props} />}
            >
              {isCollapsed ? (
                <SidebarMenuButton
                  tooltip={t("sync:toolbar.batchTriageTooltip")}
                  data-tour="sidebar-batch-triage"
                  disabled={isStartingBatchTriage || isBatchTriageRunning}
                  onClick={() => onStartBatchTriage("unclassified")}
                  {...batchTriageIcon.triggerProps}
                  className="h-8.5 justify-center gap-0 px-2.5"
                >
                  {isStartingBatchTriage || isBatchTriageRunning ? (
                    <Loader2Icon
                      className="size-4 shrink-0 animate-spin text-primary"
                      aria-hidden="true"
                    />
                  ) : (
                    <SparklesIcon
                      size={16}
                      className="size-4 shrink-0 text-primary"
                      {...batchTriageIcon.iconProps}
                    />
                  )}
                  <span className="sr-only">
                    {t("sync:toolbar.batchTriageButton")}
                  </span>
                </SidebarMenuButton>
              ) : (
                <div
                  data-sidebar-batch-triage=""
                  data-tour="sidebar-batch-triage"
                  className="flex h-8.5 w-full min-w-0 items-center rounded-md px-2.5 text-sm transition-colors hover:bg-sidebar-accent hover:text-sidebar-accent-foreground"
                >
                  <Collapsible.Trigger
                    type="button"
                    data-batch-triage-toggle=""
                    aria-expanded={batchTriageExpanded}
                    {...batchTriageIcon.triggerProps}
                    className="flex h-full min-w-0 flex-1 items-center gap-2 bg-transparent text-left outline-hidden"
                  >
                    {isStartingBatchTriage || isBatchTriageRunning ? (
                      <Loader2Icon
                        className="size-4 shrink-0 animate-spin text-primary"
                        aria-hidden="true"
                      />
                    ) : (
                      <SparklesIcon
                        size={16}
                        className="size-4 shrink-0 text-primary"
                        {...batchTriageIcon.iconProps}
                      />
                    )}
                    <span className="min-w-0 flex-1 truncate text-xs font-medium">
                      {t("sync:toolbar.batchTriageButton")}
                    </span>
                    {batchTriageProgress && (
                      <Badge
                        variant="secondary"
                        className="h-4.5 px-1.5 text-[10px] tabular-nums"
                      >
                        {batchTriageProgress.processed}/{batchTriageProgress.total}
                      </Badge>
                    )}
                    <ChevronRightIcon
                      aria-hidden="true"
                      className={cn(
                        "size-3.5 shrink-0 text-muted-foreground transition-transform duration-150",
                        batchTriageExpanded && "rotate-90",
                      )}
                    />
                  </Collapsible.Trigger>
                </div>
              )}

              {!isCollapsed && (
                <Collapsible.Panel>
                  <SidebarMenuSub className="mr-0 pr-0">
                    <SidebarMenuSubItem>
                      <SidebarMenuSubButton
                        render={
                          <button
                            type="button"
                            disabled={
                              isStartingBatchTriage || isBatchTriageRunning
                            }
                          />
                        }
                        title={t("sync:toolbar.batchTriageUnclassifiedDesc")}
                        onClick={() => onStartBatchTriage("unclassified")}
                        className="h-7.5 w-full text-xs disabled:pointer-events-none disabled:opacity-50"
                      >
                        <span className="truncate">
                          {t("sync:toolbar.batchTriageUnclassified")}
                        </span>
                      </SidebarMenuSubButton>
                    </SidebarMenuSubItem>
                    <SidebarMenuSubItem>
                      <SidebarMenuSubButton
                        render={
                          <button
                            type="button"
                            disabled={
                              isStartingBatchTriage || isBatchTriageRunning
                            }
                          />
                        }
                        title={t("sync:toolbar.batchTriageUnreadDesc")}
                        onClick={() => onStartBatchTriage("unread")}
                        className="h-7.5 w-full text-xs disabled:pointer-events-none disabled:opacity-50"
                      >
                        <span className="truncate">
                          {t("sync:toolbar.batchTriageUnread")}
                        </span>
                      </SidebarMenuSubButton>
                    </SidebarMenuSubItem>
                    <SidebarMenuSubItem>
                      <SidebarMenuSubButton
                        render={
                          <button
                            type="button"
                            disabled={
                              isStartingBatchTriage || isBatchTriageRunning
                            }
                          />
                        }
                        title={t("sync:toolbar.batchTriageAllDesc")}
                        onClick={() => onStartBatchTriage("all")}
                        className="h-7.5 w-full text-xs disabled:pointer-events-none disabled:opacity-50"
                      >
                        <span className="truncate">
                          {t("sync:toolbar.batchTriageAll")}
                        </span>
                      </SidebarMenuSubButton>
                    </SidebarMenuSubItem>
                  </SidebarMenuSub>
                </Collapsible.Panel>
              )}

              {!isCollapsed && batchTriageProgress && (
                <div
                  role="status"
                  aria-live="polite"
                  className="mx-1 mt-1 space-y-1 rounded-md border border-primary/25 bg-primary/5 px-2 py-1.5 text-[11px]"
                >
                  <div className="flex items-center justify-between gap-1">
                    <span className="min-w-0 flex-1 truncate text-foreground">
                      {t("sync:toolbar.batchTriageProgress", {
                        processed: batchTriageProgress.processed,
                        total: batchTriageProgress.total,
                        succeeded: batchTriageProgress.succeeded,
                      })}
                    </span>
                    {onCancelBatchTriage && (
                      <button
                        type="button"
                        onClick={onCancelBatchTriage}
                        className="shrink-0 text-[10px] font-medium text-muted-foreground hover:text-foreground"
                      >
                        {t("sync:toolbar.batchTriageCancel")}
                      </button>
                    )}
                  </div>
                  <div className="h-1 w-full overflow-hidden rounded-full bg-muted">
                    <div
                      className="h-full rounded-full bg-primary transition-all"
                      style={{
                        width: `${
                          batchTriageProgress.total > 0
                            ? Math.min(
                                100,
                                Math.round(
                                  (batchTriageProgress.processed /
                                    batchTriageProgress.total) *
                                    100,
                                ),
                              )
                            : 0
                        }%`,
                      }}
                    />
                  </div>
                </div>
              )}
            </Collapsible.Root>
          )}

          <SidebarMenuItem>
            <SidebarMenuButton
              tooltip={
                updateSnapshot.availableUpdate
                  ? `${t("folders:sidebar.settings")} · v${updateSnapshot.availableUpdate.latestVersion}`
                  : t("folders:sidebar.settings")
              }
              data-tour="sidebar-settings"
              onClick={onOpenSettings}
              {...settingsIcon.triggerProps}
              className="h-8.5 justify-between px-2.5 group-data-[collapsible=icon]:justify-center group-data-[collapsible=icon]:gap-0"
            >
              <span className="relative flex size-4 shrink-0 items-center justify-center">
                <SettingsIcon
                  size={16}
                  className="size-4 shrink-0 text-muted-foreground"
                  {...settingsIcon.iconProps}
                />
                {hasAvailableUpdate && isCollapsed && (
                  <span
                    className="absolute -top-0.5 -right-0.5 size-1.5 rounded-full bg-primary ring-2 ring-sidebar"
                    aria-label={t("settings:page.updateAvailableDotAria")}
                  />
                )}
              </span>
              <span className="min-w-0 flex-1 truncate text-xs font-medium group-data-[collapsible=icon]:sr-only">
                {t("folders:sidebar.settings")}
              </span>
              {hasAvailableUpdate && !isCollapsed && (
                <span
                  className="size-1.5 shrink-0 rounded-full bg-primary"
                  title={t("settings:page.updateAvailableDotAria")}
                  aria-label={t("settings:page.updateAvailableDotAria")}
                />
              )}
            </SidebarMenuButton>
          </SidebarMenuItem>
        </SidebarMenu>
      </SidebarFooter>
    </Sidebar>
  );
}
