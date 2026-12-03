import { useState } from "react";
import {
  BarChart3Icon,
  BellRingIcon,
  CpuIcon,
  KeyRoundIcon,
  LayersIcon,
  MonitorIcon,
  MoonIcon,
  SettingsIcon,
  SlidersHorizontalIcon,
  SunIcon,
} from "lucide-react";
import { AiEnginePanel } from "@/components/settings/ai-engine-panel";
import { AnalyticsDistillationPanel } from "@/components/settings/analytics-distillation-panel";
import { CredentialsPanel } from "@/components/settings/credentials-panel";
import { NotificationPolicyPanel } from "@/components/settings/notification-policy-panel";
import { RulesMemoryPanel } from "@/components/settings/rules-memory-panel";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { ScrollArea } from "@/components/ui/scroll-area";
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from "@/components/ui/sheet";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { useTheme, type ThemePreference } from "@/lib/theme";
import { cn } from "@/lib/utils";
import type { AiRoutingStatus, DaemonStatus } from "@/services/transport";

export type SettingsTab =
  | "ai"
  | "notifications"
  | "rules"
  | "analytics"
  | "credentials"
  | "appearance";

const VALID_SETTINGS_TABS = new Set<SettingsTab>([
  "ai",
  "notifications",
  "rules",
  "analytics",
  "credentials",
  "appearance",
]);

function isSettingsTab(value: unknown): value is SettingsTab {
  return typeof value === "string" && VALID_SETTINGS_TABS.has(value as SettingsTab);
}

export interface SettingsSheetProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  defaultTab?: SettingsTab;
  aiRoutingStatus?: AiRoutingStatus;
  daemonStatus?: DaemonStatus;
}

const THEME_OPTIONS: ReadonlyArray<{
  value: ThemePreference;
  label: string;
  description: string;
  icon: typeof MonitorIcon;
}> = [
  {
    value: "system",
    label: "跟随系统",
    description: "随 macOS / Linux / Windows 外观自动切换",
    icon: MonitorIcon,
  },
  {
    value: "light",
    label: "浅色外观",
    description: "明亮高对比阅读界面，适合日间处理邮件",
    icon: SunIcon,
  },
  {
    value: "dark",
    label: "深色外观",
    description: "低眩光暗色桌面工作台，冷刷新零闪屏",
    icon: MoonIcon,
  },
];

export function SettingsSheet({
  open,
  onOpenChange,
  defaultTab = "credentials",
  aiRoutingStatus,
  daemonStatus,
}: SettingsSheetProps) {
  const { preference, setPreference } = useTheme();
  const [activeTab, setActiveTab] = useState<SettingsTab>(defaultTab);
  const [prevSync, setPrevSync] = useState<{ open: boolean; defaultTab: SettingsTab }>({
    open,
    defaultTab,
  });

  if (open !== prevSync.open || defaultTab !== prevSync.defaultTab) {
    setPrevSync({ open, defaultTab });
    if (open) {
      setActiveTab(defaultTab);
    }
  }

  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SheetContent
        side="right"
        className="flex w-full flex-col gap-0 p-0 data-[side=right]:w-full data-[side=right]:sm:max-w-2xl"
      >
        <SheetHeader className="border-b border-border px-5 py-4">
          <div className="flex items-center gap-2">
            <SettingsIcon className="size-4.5 text-foreground" aria-hidden="true" />
            <SheetTitle>Tuulik 设置与 AI 控制台</SheetTitle>
          </div>
          <SheetDescription>
            配置双槽位 AI 引擎、风铃通知策略、L0 硬规则与 AI 语义记忆，以及本地单根加密凭据。
          </SheetDescription>
        </SheetHeader>

        <ScrollArea className="min-h-0 flex-1">
          <div className="p-4 sm:p-5">
            <Tabs
              value={activeTab}
              onValueChange={(nextValue) => {
                if (isSettingsTab(nextValue)) {
                  setActiveTab(nextValue);
                }
              }}
              className="gap-4"
            >
              <div className="overflow-x-auto pb-0.5">
                <TabsList className="inline-flex h-auto min-h-9 w-full min-w-max flex-nowrap gap-0.5 p-1">
                  <TabsTrigger value="ai" className="gap-1.5 px-2.5 py-1.5 text-xs">
                    <CpuIcon className="size-3.5" aria-hidden="true" />
                    AI 引擎
                  </TabsTrigger>
                  <TabsTrigger
                    value="notifications"
                    className="gap-1.5 px-2.5 py-1.5 text-xs"
                  >
                    <BellRingIcon className="size-3.5" aria-hidden="true" />
                    风铃通知策略
                  </TabsTrigger>
                  <TabsTrigger value="rules" className="gap-1.5 px-2.5 py-1.5 text-xs">
                    <LayersIcon className="size-3.5" aria-hidden="true" />
                    规则与 AI 记忆
                  </TabsTrigger>
                  <TabsTrigger
                    value="analytics"
                    className="gap-1.5 px-2.5 py-1.5 text-xs"
                  >
                    <BarChart3Icon className="size-3.5" aria-hidden="true" />
                    分析与蒸馏
                  </TabsTrigger>
                  <TabsTrigger
                    value="credentials"
                    className="gap-1.5 px-2.5 py-1.5 text-xs"
                  >
                    <KeyRoundIcon className="size-3.5" aria-hidden="true" />
                    凭据管理
                  </TabsTrigger>
                  <TabsTrigger
                    value="appearance"
                    className="gap-1.5 px-2.5 py-1.5 text-xs"
                  >
                    <SlidersHorizontalIcon className="size-3.5" aria-hidden="true" />
                    外观与偏好
                  </TabsTrigger>
                </TabsList>
              </div>

              <TabsContent value="ai" className="min-w-0">
                <AiEnginePanel
                  aiRoutingStatus={aiRoutingStatus}
                  onOpenCredentialsTab={() => setActiveTab("credentials")}
                />
              </TabsContent>

              <TabsContent value="notifications" className="min-w-0">
                <NotificationPolicyPanel />
              </TabsContent>

              <TabsContent value="rules" className="min-w-0">
                <RulesMemoryPanel daemonStatus={daemonStatus} />
              </TabsContent>

              <TabsContent value="analytics" className="min-w-0">
                <AnalyticsDistillationPanel />
              </TabsContent>

              <TabsContent value="credentials" className="min-w-0">
                <CredentialsPanel headingLevel={3} />
              </TabsContent>

              <TabsContent value="appearance" className="space-y-4">
                <Card className="gap-3 py-4 shadow-none">
                  <CardHeader className="px-4 py-0">
                    <CardTitle className="text-sm font-semibold">界面主题</CardTitle>
                    <CardDescription className="text-xs">
                      首帧主题初始化通过外置静态脚本同步执行，符合 Tauri 严格 CSP 策略。
                    </CardDescription>
                  </CardHeader>
                  <CardContent className="grid grid-cols-1 gap-2 px-4 py-0 sm:grid-cols-3">
                    {THEME_OPTIONS.map((option) => {
                      const Icon = option.icon;
                      const isActive = preference === option.value;
                      return (
                        <button
                          key={option.value}
                          type="button"
                          aria-pressed={isActive}
                          onClick={() => setPreference(option.value)}
                          className={cn(
                            "flex flex-col items-start gap-1 rounded-lg border p-3 text-left transition-colors focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none",
                            isActive
                              ? "border-foreground bg-muted/60 text-foreground"
                              : "border-border bg-background text-muted-foreground hover:bg-muted/35 hover:text-foreground",
                          )}
                        >
                          <div className="flex items-center gap-1.5 text-xs font-medium text-foreground">
                            <Icon className="size-3.5 shrink-0" aria-hidden="true" />
                            <span>{option.label}</span>
                          </div>
                          <p className="text-[11px] leading-snug text-muted-foreground">
                            {option.description}
                          </p>
                        </button>
                      );
                    })}
                  </CardContent>
                </Card>
              </TabsContent>
            </Tabs>
          </div>
        </ScrollArea>
      </SheetContent>
    </Sheet>
  );
}
