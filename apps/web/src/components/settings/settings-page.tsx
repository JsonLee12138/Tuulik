import { useEffect } from "react";
import {
  ArrowLeftIcon,
  BarChart3Icon,
  BellRingIcon,
  CpuIcon,
  KeyRoundIcon,
  LayersIcon,
  MailIcon,
  MoonIcon,
  SettingsIcon,
  SlidersHorizontalIcon,
  SunIcon,
} from "lucide-react";
import { AiEnginePanel } from "@/components/settings/ai-engine-panel";
import { AnalyticsDistillationPanel } from "@/components/settings/analytics-distillation-panel";
import { AccountsSettingsPanel } from "@/components/settings/accounts-settings-panel";
import { CredentialsPanel } from "@/components/settings/credentials-panel";
import { GeneralSettingsPanel } from "@/components/settings/general-settings-panel";
import { NotificationPolicyPanel } from "@/components/settings/notification-policy-panel";
import { RulesMemoryPanel } from "@/components/settings/rules-memory-panel";
import {
  SETTINGS_TAB_ITEMS,
  getSettingsTabMeta,
  type SettingsTab,
} from "@/components/settings/settings-tabs";
import { Button } from "@/components/ui/button";
import { Kbd } from "@/components/ui/kbd";
import { useTheme } from "@/lib/theme";
import { cn } from "@/lib/utils";
import {
  useAiRoutingStatus,
  useDaemonStatus,
} from "@/services/queries/workbench";

const TAB_ICONS: Record<SettingsTab, typeof SlidersHorizontalIcon> = {
  general: SlidersHorizontalIcon,
  accounts: MailIcon,
  credentials: KeyRoundIcon,
  ai: CpuIcon,
  notifications: BellRingIcon,
  rules: LayersIcon,
  analytics: BarChart3Icon,
};

const OPEN_OVERLAY_SELECTOR = [
  '[role="dialog"]:not([data-slot="toast"]):not([hidden]):not([aria-hidden="true"]):not([data-closed])',
  '[role="alertdialog"]:not([data-slot="toast"]):not([hidden]):not([aria-hidden="true"]):not([data-closed])',
  '[data-slot="dialog-content"]:not([hidden]):not([aria-hidden="true"]):not([data-closed])',
  '[data-slot="popover-content"]:not([hidden]):not([aria-hidden="true"]):not([data-closed])',
  '[data-slot="sheet-content"]:not([hidden]):not([aria-hidden="true"]):not([data-closed])',
  '[role="menu"]:not([hidden]):not([aria-hidden="true"]):not([data-closed])',
  '[role="listbox"]:not([hidden]):not([aria-hidden="true"]):not([data-closed])',
].join(", ");

const EDITABLE_ELEMENT_SELECTOR = [
  "input",
  "textarea",
  "select",
  '[contenteditable="true"]',
  '[contenteditable=""]',
  '[role="textbox"]',
  '[role="searchbox"]',
  '[role="combobox"]',
  '[role="dialog"]:not([data-slot="toast"])',
  '[role="alertdialog"]:not([data-slot="toast"])',
  '[data-slot="popover-content"]',
].join(", ");

function isEditableOrModalContext(target: EventTarget | null): boolean {
  if (document.querySelector(OPEN_OVERLAY_SELECTOR)) {
    return true;
  }

  const checkElement = (node: unknown): boolean => {
    if (!(node instanceof HTMLElement)) {
      return false;
    }
    if (
      node instanceof HTMLInputElement ||
      node instanceof HTMLTextAreaElement ||
      node instanceof HTMLSelectElement ||
      node.isContentEditable
    ) {
      return true;
    }
    return Boolean(node.closest(EDITABLE_ELEMENT_SELECTOR));
  };

  return checkElement(target) || checkElement(document.activeElement);
}

export interface SettingsPageProps {
  activeTab: SettingsTab;
  onTabChange: (tab: SettingsTab) => void;
  onReturnToInbox: () => void;
}

export function SettingsPage({
  activeTab,
  onTabChange,
  onReturnToInbox,
}: SettingsPageProps) {
  const { resolvedTheme, toggleTheme } = useTheme();
  const aiRoutingQuery = useAiRoutingStatus();
  const daemonQuery = useDaemonStatus();
  const activeMeta = getSettingsTabMeta(activeTab);

  useEffect(() => {
    let blockedOnCapture = false;

    const handleCaptureKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") {
        blockedOnCapture = false;
        return;
      }
      blockedOnCapture = isEditableOrModalContext(event.target);
    };

    const handleKeyDown = (event: KeyboardEvent) => {
      const wasBlocked = blockedOnCapture;
      blockedOnCapture = false;

      if (
        event.key !== "Escape" ||
        event.defaultPrevented ||
        event.isComposing ||
        event.metaKey ||
        event.ctrlKey ||
        event.altKey ||
        event.shiftKey
      ) {
        return;
      }
      if (wasBlocked || isEditableOrModalContext(event.target)) {
        return;
      }
      event.preventDefault();
      onReturnToInbox();
    };

    window.addEventListener("keydown", handleCaptureKeyDown, { capture: true });
    window.addEventListener("keydown", handleKeyDown);
    return () => {
      window.removeEventListener("keydown", handleCaptureKeyDown, {
        capture: true,
      });
      window.removeEventListener("keydown", handleKeyDown);
    };
  }, [onReturnToInbox]);

  return (
    <div className="flex h-svh w-full flex-col overflow-hidden bg-background text-foreground">
      {/* Top Global Settings Header */}
      <header className="flex shrink-0 items-center justify-between gap-3 border-b border-border bg-sidebar px-4 py-3 sm:px-6">
        <div className="flex min-w-0 items-center gap-3">
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={onReturnToInbox}
            className="h-8 shrink-0 gap-1.5 bg-background px-2.5 text-xs"
          >
            <ArrowLeftIcon className="size-3.5" aria-hidden="true" />
            <span>返回收件箱</span>
            <Kbd className="hidden h-4 px-1 text-[10px] sm:inline-flex">Esc</Kbd>
          </Button>

          <div className="flex min-w-0 items-center gap-2">
            <SettingsIcon
              className="size-4 shrink-0 text-muted-foreground"
              aria-hidden="true"
            />
            <h1 className="truncate text-sm font-semibold tracking-tight text-foreground sm:text-base">
              Tuulik 设置 · {activeMeta.label}
            </h1>
          </div>
        </div>

        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          aria-label={resolvedTheme === "dark" ? "切换为浅色主题" : "切换为深色主题"}
          onClick={toggleTheme}
        >
          {resolvedTheme === "dark" ? (
            <SunIcon className="size-3.5" aria-hidden="true" />
          ) : (
            <MoonIcon className="size-3.5" aria-hidden="true" />
          )}
        </Button>
      </header>

      {/* Main Split Body: Left Category Nav + Wide Content Area */}
      <div className="flex min-h-0 flex-1 flex-col overflow-hidden md:flex-row">
        {/* Desktop Sidebar Navigation */}
        <aside
          aria-label="设置分类导航"
          className="shrink-0 border-b border-border bg-sidebar/50 md:w-56 md:border-r md:border-b-0 lg:w-64"
        >
          <nav
            aria-label="设置菜单"
            className="flex gap-1 overflow-x-auto px-3 py-2 md:flex-col md:overflow-x-visible md:overflow-y-auto md:p-3"
          >
            {SETTINGS_TAB_ITEMS.map((item) => {
              const Icon = TAB_ICONS[item.id];
              const isActive = activeTab === item.id;
              return (
                <button
                  key={item.id}
                  type="button"
                  aria-current={isActive ? "page" : undefined}
                  onClick={() => onTabChange(item.id)}
                  className={cn(
                    "flex shrink-0 items-center gap-2.5 rounded-lg px-3 py-2 text-left text-xs font-medium transition-colors focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none md:w-full",
                    isActive
                      ? "bg-accent text-accent-foreground shadow-2xs"
                      : "text-muted-foreground hover:bg-muted/60 hover:text-foreground",
                  )}
                >
                  <Icon className="size-4 shrink-0" aria-hidden="true" />
                  <span className="truncate md:hidden">{item.shortLabel}</span>
                  <span className="hidden truncate md:inline">{item.label}</span>
                </button>
              );
            })}
          </nav>
        </aside>

        {/* Wide Content Area */}
        <main className="min-h-0 min-w-0 flex-1 overflow-y-auto px-4 py-5 sm:px-8 sm:py-6">
          <div className="mx-auto w-full max-w-4xl space-y-5">
            <div className="space-y-1 border-b border-border pb-4">
              <p className="text-xs font-medium uppercase tracking-wider text-muted-foreground">
                Preferences & Control Plane
              </p>
              <p className="text-xs leading-relaxed text-muted-foreground">
                {activeMeta.description}
              </p>
            </div>

            {activeTab === "general" && <GeneralSettingsPanel />}
            {activeTab === "accounts" && <AccountsSettingsPanel />}
            {activeTab === "credentials" && <CredentialsPanel headingLevel={2} />}
            {activeTab === "ai" && (
              <AiEnginePanel
                aiRoutingStatus={aiRoutingQuery.data}
                onOpenCredentialsTab={() => onTabChange("credentials")}
              />
            )}
            {activeTab === "notifications" && <NotificationPolicyPanel />}
            {activeTab === "rules" && (
              <RulesMemoryPanel daemonStatus={daemonQuery.data} />
            )}
            {activeTab === "analytics" && <AnalyticsDistillationPanel />}
          </div>
        </main>
      </div>
    </div>
  );
}
