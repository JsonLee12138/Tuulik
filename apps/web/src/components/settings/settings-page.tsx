import { useEffect } from "react";
import { useTranslation } from "react-i18next";
import {
  ArrowLeftIcon,
  BellRingIcon,
  BotIcon,
  ChartColumnIcon,
  CpuIcon,
  KeyRoundIcon,
  LayersIcon,
  MailIcon,
  PlugIcon,
  SettingsIcon,
  SlidersHorizontalIcon,
} from "@animateicons/react/lucide";
import { AcpSettingsPanel } from "@/components/settings/acp-settings-panel";
import { AiEnginePanel } from "@/components/settings/ai-engine-panel";
import { AnalyticsDistillationPanel } from "@/components/settings/analytics-distillation-panel";
import { AccountsSettingsPanel } from "@/components/settings/accounts-settings-panel";
import { CredentialsPanel } from "@/components/settings/credentials-panel";
import { GeneralSettingsPanel } from "@/components/settings/general-settings-panel";
import { McpSettingsPanel } from "@/components/settings/mcp-settings-panel";
import { NotificationPolicyPanel } from "@/components/settings/notification-policy-panel";
import { RulesMemoryPanel } from "@/components/settings/rules-memory-panel";
import {
  SETTINGS_TAB_GROUPS,
  getSettingsTabItems,
  getSettingsTabMeta,
  type SettingsTab,
  type SettingsTabMeta,
} from "@/components/settings/settings-tabs";
import { Button } from "@/components/ui/button";
import { Kbd } from "@/components/ui/kbd";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import { shouldBlockGlobalShortcut } from "@/lib/keyboard-guard";
import { cn } from "@/lib/utils";
import { useAppUpdateStore } from "@/services/queries/app-update";
import {
  useAiRoutingStatus,
  useDaemonStatus,
} from "@/services/queries/workbench";

function SettingsNavIcon({
  tab,
  iconProps,
}: {
  tab: SettingsTab;
  iconProps: ReturnType<typeof useAnimatedIcon>["iconProps"];
}) {
  switch (tab) {
    case "general":
      return <SlidersHorizontalIcon size={16} className="size-4 shrink-0" {...iconProps} />;
    case "accounts":
      return <MailIcon size={16} className="size-4 shrink-0" {...iconProps} />;
    case "credentials":
      return <KeyRoundIcon size={16} className="size-4 shrink-0" {...iconProps} />;
    case "ai":
      return <CpuIcon size={16} className="size-4 shrink-0" {...iconProps} />;
    case "acp":
      return <BotIcon size={16} className="size-4 shrink-0" {...iconProps} />;
    case "mcp":
      return <PlugIcon size={16} className="size-4 shrink-0" {...iconProps} />;
    case "notifications":
      return <BellRingIcon size={16} className="size-4 shrink-0" {...iconProps} />;
    case "rules":
      return <LayersIcon size={16} className="size-4 shrink-0" {...iconProps} />;
    case "analytics":
      return <ChartColumnIcon size={16} className="size-4 shrink-0" {...iconProps} />;
  }
}

function SettingsNavButton({
  item,
  isActive,
  hasUpdateDot,
  updateDotAria,
  onSelect,
}: {
  item: SettingsTabMeta;
  isActive: boolean;
  hasUpdateDot: boolean;
  updateDotAria: string;
  onSelect: (tab: SettingsTab) => void;
}) {
  const anim = useAnimatedIcon({ initial: true, hover: true });

  return (
    <button
      type="button"
      aria-current={isActive ? "page" : undefined}
      onClick={() => onSelect(item.id)}
      {...anim.triggerProps}
      className={cn(
        "flex shrink-0 items-center gap-2.5 rounded-lg px-3 py-2 text-left text-xs font-medium transition-colors focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none md:w-full",
        isActive
          ? "bg-accent text-accent-foreground shadow-2xs"
          : "text-muted-foreground hover:bg-muted/60 hover:text-foreground",
      )}
    >
      <SettingsNavIcon tab={item.id} iconProps={anim.iconProps} />
      <span className="truncate md:hidden">{item.shortLabel}</span>
      <span className="hidden min-w-0 flex-1 truncate md:inline">
        {item.label}
      </span>
      {hasUpdateDot && (
        <span
          className="size-1.5 shrink-0 rounded-full bg-primary"
          title={updateDotAria}
          aria-label={updateDotAria}
        />
      )}
    </button>
  );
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
  const { t } = useTranslation("settings");
  const aiRoutingQuery = useAiRoutingStatus({ enabled: activeTab === "ai" });
  const daemonQuery = useDaemonStatus({ enabled: activeTab === "rules" });
  const updateSnapshot = useAppUpdateStore();
  const returnIcon = useAnimatedIcon({ initial: true, hover: true });
  const tabItems = getSettingsTabItems();
  const activeMeta = getSettingsTabMeta(activeTab);
  const hasAvailableUpdate = Boolean(updateSnapshot.availableUpdate);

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
            {...returnIcon.triggerProps}
            className="h-8 shrink-0 gap-1.5 bg-background px-2.5 text-xs"
          >
            <ArrowLeftIcon
              size={14}
              className="size-3.5"
              {...returnIcon.iconProps}
            />
            <span>{t("page.returnToInbox")}</span>
            <Kbd className="hidden h-4 px-1 text-[10px] sm:inline-flex">Esc</Kbd>
          </Button>

          <div className="flex min-w-0 items-center gap-2">
            <SettingsIcon
              size={16}
              className="size-4 shrink-0 text-muted-foreground"
              aria-hidden="true"
            />
            <h1 className="truncate text-sm font-semibold tracking-tight text-foreground sm:text-base">
              {t("page.headerTitle", { label: activeMeta.label })}
            </h1>
          </div>
        </div>
      </header>

      {/* Main Split Body: Left Category Nav + Wide Content Area */}
      <div className="flex min-h-0 flex-1 flex-col overflow-hidden md:flex-row">
        {/* Desktop Sidebar Navigation */}
        <aside
          aria-label={t("page.sidebarAriaLabel")}
          className="shrink-0 border-b border-border bg-sidebar/50 md:flex md:h-full md:min-h-0 md:w-56 md:flex-col md:overflow-hidden md:border-r md:border-b-0 lg:w-64"
        >
          <nav
            aria-label={t("page.menuAriaLabel")}
            className="flex gap-1 overflow-x-auto px-3 py-2 md:min-h-0 md:flex-1 md:flex-col md:gap-4 md:overflow-x-visible md:overflow-y-auto md:p-3"
          >
            {SETTINGS_TAB_GROUPS.map((group) => {
              const groupItems = tabItems.filter(
                (item) => item.group === group,
              );
              return (
                <div
                  key={group}
                  className="flex shrink-0 gap-1 md:flex-col md:gap-0.5"
                >
                  <p className="hidden px-3 pb-1 text-[10px] font-semibold tracking-wider text-muted-foreground/80 uppercase md:block">
                    {t(`navGroups.${group}`)}
                  </p>
                  {groupItems.map((item) => (
                    <SettingsNavButton
                      key={item.id}
                      item={item}
                      isActive={activeTab === item.id}
                      hasUpdateDot={item.id === "general" && hasAvailableUpdate}
                      updateDotAria={t("page.updateAvailableDotAria")}
                      onSelect={onTabChange}
                    />
                  ))}
                </div>
              );
            })}
          </nav>
        </aside>

        {/* Wide Content Area */}
        <main className="min-h-0 min-w-0 flex-1 overflow-y-auto px-4 py-5 sm:px-8 sm:py-6">
          <div className="mx-auto w-full max-w-4xl space-y-5">
            <div className="space-y-1 border-b border-border pb-4">
              <p className="text-xs font-medium uppercase tracking-wider text-muted-foreground">
                {t("page.eyebrow")}
              </p>
              <p className="text-xs leading-relaxed text-muted-foreground">
                {activeMeta.description}
              </p>
            </div>

            {activeTab === "general" && (
              <GeneralSettingsPanel onStartOnboardingTour={onReturnToInbox} />
            )}
            {activeTab === "accounts" && <AccountsSettingsPanel />}
            {activeTab === "credentials" && <CredentialsPanel headingLevel={2} />}
            {activeTab === "ai" && (
              <AiEnginePanel
                aiRoutingStatus={aiRoutingQuery.data}
                onOpenCredentialsTab={() => onTabChange("credentials")}
              />
            )}
            {activeTab === "acp" && <AcpSettingsPanel />}
            {activeTab === "mcp" && <McpSettingsPanel />}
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
