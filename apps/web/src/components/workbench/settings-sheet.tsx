import { useState } from "react";
import {
  KeyRoundIcon,
  MonitorIcon,
  MoonIcon,
  SettingsIcon,
  SlidersHorizontalIcon,
  SunIcon,
} from "lucide-react";
import { CredentialsPanel } from "@/components/settings/credentials-panel";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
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

export type SettingsTab = "credentials" | "appearance";

export interface SettingsSheetProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  defaultTab?: SettingsTab;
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
      <SheetContent side="right" className="flex w-full flex-col gap-0 p-0 sm:max-w-2xl">
        <SheetHeader className="border-b border-border px-5 py-4">
          <div className="flex items-center gap-2">
            <SettingsIcon className="size-4.5 text-foreground" aria-hidden="true" />
            <SheetTitle>设置</SheetTitle>
          </div>
          <SheetDescription>
            管理本地加密凭据与工作台外观偏好；所有凭据加解密与存储均由 Rust 后端执行。
          </SheetDescription>
        </SheetHeader>

        <ScrollArea className="min-h-0 flex-1">
          <div className="p-5">
            <Tabs
              value={activeTab}
              onValueChange={(nextValue) => {
                if (nextValue === "credentials" || nextValue === "appearance") {
                  setActiveTab(nextValue);
                }
              }}
              className="gap-4"
            >
              <TabsList className="w-full">
                <TabsTrigger value="credentials" className="flex-1 gap-1.5">
                  <KeyRoundIcon className="size-3.5" aria-hidden="true" />
                  凭据管理
                </TabsTrigger>
                <TabsTrigger value="appearance" className="flex-1 gap-1.5">
                  <SlidersHorizontalIcon className="size-3.5" aria-hidden="true" />
                  外观与偏好
                </TabsTrigger>
              </TabsList>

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
