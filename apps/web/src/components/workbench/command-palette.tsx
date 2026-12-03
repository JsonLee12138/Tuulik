import { useEffect } from "react";
import {
  CheckSquareIcon,
  CpuIcon,
  InboxIcon,
  KeyRoundIcon,
  MailIcon,
  MoonIcon,
  ShieldAlertIcon,
  SunIcon,
  TagIcon,
} from "lucide-react";
import {
  Command,
  CommandDialog,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
  CommandSeparator,
  CommandShortcut,
} from "@/components/ui/command";
import { getProviderLabel, getUrgencyMeta } from "@/lib/format";
import { useTheme } from "@/lib/theme";
import type { AccountSummary, CategorySummary } from "@/services/transport";

export interface CommandPaletteProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  accounts: AccountSummary[];
  categories: CategorySummary[];
  pendingApprovalCount: number;
  batchMode: boolean;
  onSelectUnifiedInbox: () => void;
  onSelectAccount: (accountId: string) => void;
  onSelectCategory: (categoryId: string) => void;
  onOpenApprovals: () => void;
  onOpenAiRouting: () => void;
  onOpenSettings: () => void;
  onToggleBatchMode: () => void;
}

export function CommandPalette({
  open,
  onOpenChange,
  accounts,
  categories,
  pendingApprovalCount,
  batchMode,
  onSelectUnifiedInbox,
  onSelectAccount,
  onSelectCategory,
  onOpenApprovals,
  onOpenAiRouting,
  onOpenSettings,
  onToggleBatchMode,
}: CommandPaletteProps) {
  const { resolvedTheme, toggleTheme } = useTheme();

  useEffect(() => {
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
        onOpenChange(!open);
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [open, onOpenChange]);

  const runAndClose = (action: () => void) => {
    action();
    onOpenChange(false);
  };

  return (
    <CommandDialog
      open={open}
      onOpenChange={onOpenChange}
      title="Tuulik 命令面板"
      description="快速切换账号、AI 分类、待审批提案队列、AI 引擎面板或明暗主题"
    >
      <Command>
        <CommandInput placeholder="输入命令、邮箱账号或 AI 分类..." />
        <CommandList>
          <CommandEmpty>未找到匹配的命令或视图</CommandEmpty>

          <CommandGroup heading="工作台与审阅中心">
            <CommandItem onSelect={() => runAndClose(onSelectUnifiedInbox)}>
              <InboxIcon aria-hidden="true" />
              <span>切换到合并收件箱</span>
              <CommandShortcut>Unified</CommandShortcut>
            </CommandItem>
            <CommandItem onSelect={() => runAndClose(onOpenApprovals)}>
              <ShieldAlertIcon aria-hidden="true" />
              <span>打开待审批提案队列</span>
              <CommandShortcut>{pendingApprovalCount} 条</CommandShortcut>
            </CommandItem>
            <CommandItem onSelect={() => runAndClose(onOpenAiRouting)}>
              <CpuIcon aria-hidden="true" />
              <span>打开 AI 引擎与规则蒸馏设置</span>
              <CommandShortcut>L0/L1/L2</CommandShortcut>
            </CommandItem>
            <CommandItem
              value="设置 凭据管理 密钥 settings credentials"
              onSelect={() => runAndClose(onOpenSettings)}
            >
              <KeyRoundIcon aria-hidden="true" />
              <span>打开设置与凭据管理</span>
              <CommandShortcut>Settings</CommandShortcut>
            </CommandItem>
          </CommandGroup>

          {accounts.length > 0 && (
            <>
              <CommandSeparator />
              <CommandGroup heading="切换邮箱账号">
                {accounts.map((account) => (
                  <CommandItem
                    key={account.id}
                    value={`${account.displayName} ${account.email} ${getProviderLabel(account.providerId)}`}
                    onSelect={() => runAndClose(() => onSelectAccount(account.id))}
                  >
                    <MailIcon aria-hidden="true" />
                    <span className="truncate">{account.displayName}</span>
                    <span className="truncate text-xs text-muted-foreground">
                      {account.email}
                    </span>
                    <CommandShortcut>{account.unreadCount} 未读</CommandShortcut>
                  </CommandItem>
                ))}
              </CommandGroup>
            </>
          )}

          {categories.length > 0 && (
            <>
              <CommandSeparator />
              <CommandGroup heading="按 AI 分类筛选">
                {categories.map((category) => (
                  <CommandItem
                    key={category.id}
                    value={`${category.name} ${category.defaultUrgency}`}
                    onSelect={() => runAndClose(() => onSelectCategory(category.id))}
                  >
                    <TagIcon aria-hidden="true" />
                    <span>{category.name}</span>
                    <CommandShortcut>
                      {getUrgencyMeta(category.defaultUrgency).shortLabel}
                    </CommandShortcut>
                  </CommandItem>
                ))}
              </CommandGroup>
            </>
          )}

          <CommandSeparator />
          <CommandGroup heading="外观与交互">
            <CommandItem onSelect={() => runAndClose(toggleTheme)}>
              {resolvedTheme === "dark" ? (
                <SunIcon aria-hidden="true" />
              ) : (
                <MoonIcon aria-hidden="true" />
              )}
              <span>
                {resolvedTheme === "dark" ? "切换为浅色主题" : "切换为深色主题"}
              </span>
              <CommandShortcut>Theme</CommandShortcut>
            </CommandItem>
            <CommandItem onSelect={() => runAndClose(onToggleBatchMode)}>
              <CheckSquareIcon aria-hidden="true" />
              <span>{batchMode ? "退出批量选择模式" : "进入批量选择模式"}</span>
              <CommandShortcut>Batch</CommandShortcut>
            </CommandItem>
          </CommandGroup>
        </CommandList>
      </Command>
    </CommandDialog>
  );
}
