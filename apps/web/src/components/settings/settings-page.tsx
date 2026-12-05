import { useEffect } from "react";
import { useTranslation } from "react-i18next";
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
  type SettingsTab,
} from "@/components/settings/settings-tabs";
import { Button } from "@/components/ui/button";
import { Kbd } from "@/components/ui/kbd";
import { shouldBlockGlobalShortcut } from "@/lib/keyboard-guard";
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
  const { t } = useTranslation("workbench");
  const { resolvedTheme, toggleTheme } = useTheme();
  const aiRoutingQuery = useAiRoutingStatus({ enabled: activeTab === "ai" });
  const daemonQuery = useDaemonStatus({ enabled: activeTab === "rules" });

  const tabMetaById: Record<
    SettingsTab,
    { label: string; shortLabel: string; description: string }
  > = {
    general: {
      label: t("settingsPage.tabs.general.label"),
      shortLabel: t("settingsPage.tabs.general.shortLabel"),
      description: t("settingsPage.tabs.general.description"),
    },
    accounts: {
      label: t("settingsPage.tabs.accounts.label"),
      shortLabel: t("settingsPage.tabs.accounts.shortLabel"),
      description: t("settingsPage.tabs.accounts.description"),
    },
    credentials: {
      label: t("settingsPage.tabs.credentials.label"),
      shortLabel: t("settingsPage.tabs.credentials.shortLabel"),
      description: t("settingsPage.tabs.credentials.description"),
    },
    ai: {
      label: t("settingsPage.tabs.ai.label"),
      shortLabel: t("settingsPage.tabs.ai.shortLabel"),
      description: t("settingsPage.tabs.ai.description"),
    },
    notifications: {
      label: t("settingsPage.tabs.notifications.label"),
      shortLabel: t("settingsPage.tabs.notifications.shortLabel"),
      description: t("settingsPage.tabs.notifications.description"),
    },
    rules: {
      label: t("settingsPage.tabs.rules.label"),
      shortLabel: t("settingsPage.tabs.rules.shortLabel"),
      description: t("settingsPage.tabs.rules.description"),
    },
    analytics: {
      label: t("settingsPage.tabs.analytics.label"),
      shortLabel: t("settingsPage.tabs.analytics.shortLabel"),
      description: t("settingsPage.tabs.analytics.description"),
    },
  };
  const activeMeta = tabMetaById[activeTab] ?? tabMetaById.general;

  useEffect(() => {
    let blockedOnCapture = false;

    const handleCaptureKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") {
        blockedOnCapture = false;
        return;
      }
      blockedOnCapture = shouldBlockGlobalShortcut(event.target);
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
      if (wasBlocked || shouldBlockGlobalShortcut(event.target)) {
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
            <span>{t("settingsPage.backToInbox")}</span>
            <Kbd className="hidden h-4 px-1 text-[10px] sm:inline-flex">Esc</Kbd>
          </Button>

          <div className="flex min-w-0 items-center gap-2">
            <SettingsIcon
              className="size-4 shrink-0 text-muted-foreground"
              aria-hidden="true"
            />
            <h1 className="truncate text-sm font-semibold tracking-tight text-foreground sm:text-base">
              {t("settingsPage.title", { tab: activeMeta.label })}
            </h1>
          </div>
        </div>

        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          aria-label={
            resolvedTheme === "dark"
              ? t("settingsPage.switchToLight")
              : t("settingsPage.switchToDark")
          }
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
          aria-label={t("settingsPage.navRegionLabel")}
          className="shrink-0 border-b border-border bg-sidebar/50 md:flex md:h-full md:min-h-0 md:w-56 md:flex-col md:overflow-hidden md:border-r md:border-b-0 lg:w-64"
        >
          <nav
            aria-label={t("settingsPage.navMenuLabel")}
            className="flex gap-1 overflow-x-auto px-3 py-2 md:min-h-0 md:flex-1 md:flex-col md:overflow-x-visible md:overflow-y-auto md:p-3"
          >
            {SETTINGS_TAB_ITEMS.map((item) => {
              const Icon = TAB_ICONS[item.id];
              const isActive = activeTab === item.id;
              const localizedTab = tabMetaById[item.id];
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
                  <span className="truncate md:hidden">{localizedTab.shortLabel}</span>
                  <span className="hidden truncate md:inline">{localizedTab.label}</span>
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
                {t("settingsPage.eyebrow")}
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
