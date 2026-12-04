import {
  AlertTriangleIcon,
  CheckCircle2Icon,
  LaptopIcon,
  Loader2Icon,
  MonitorIcon,
  MoonIcon,
  PowerIcon,
  RefreshCwIcon,
  SunIcon,
} from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import { Switch } from "@/components/ui/switch";
import { toast } from "@/components/ui/toast";
import { useTheme, type ThemePreference } from "@/lib/theme";
import { cn } from "@/lib/utils";
import {
  useAutostartStatus,
  useSetAutostartEnabled,
} from "@/services/queries/autostart";
import { sanitizeCredentialError } from "@/services/queries/credentials";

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

function getPlatformDisplayName(platform: string): string {
  const normalized = platform.trim().toLowerCase();
  switch (normalized) {
    case "macos":
    case "darwin":
      return "macOS";
    case "linux":
      return "Linux";
    case "windows":
      return "Windows";
    default:
      return platform || "未知平台";
  }
}

export function GeneralSettingsPanel() {
  const { preference, setPreference } = useTheme();
  const autostartQuery = useAutostartStatus();
  const setAutostartMutation = useSetAutostartEnabled();

  const status = autostartQuery.data;

  const handleToggleAutostart = async (nextEnabled: boolean) => {
    if (!status?.supported || setAutostartMutation.isPending) {
      return;
    }
    try {
      const updated = await setAutostartMutation.mutateAsync({ enabled: nextEnabled });
      toast.add({
        type: updated.requiresApproval ? "warning" : "success",
        title: updated.enabled ? "已开启开机自启动" : "已关闭开机自启动",
        description: updated.requiresApproval
          ? "请在系统设置中批准后台登录项授权，以确保自启动生效。"
          : `已同步更新 ${getPlatformDisplayName(updated.platform)} 系统登录项配置。`,
      });
    } catch (error) {
      toast.add({
        type: "error",
        title: "更新开机自启动失败",
        description: sanitizeCredentialError(
          error,
          undefined,
          "无法更新系统开机自启动配置，请稍后重试。",
        ),
      });
    }
  };

  return (
    <div className="space-y-5">
      {/* Autostart Configuration */}
      <Card className="gap-4 py-4 shadow-none">
        <CardHeader className="px-4 py-0 sm:px-5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <PowerIcon className="size-4 text-foreground" aria-hidden="true" />
              <CardTitle className="text-sm font-semibold">开机自启动与后台驻留</CardTitle>
            </div>
            {status && (
              <Badge
                variant={status.enabled ? "default" : "secondary"}
                className="h-5 rounded-sm px-1.5 text-[11px]"
              >
                {!status.supported
                  ? "当前平台不支持"
                  : status.enabled
                    ? "已开启"
                    : "未开启"}
              </Badge>
            )}
          </div>
          <CardDescription className="text-xs">
            开机自动以无头后台守护进程模式（tuulik-daemon）启动并保持多邮箱 IDLE 同步，关闭桌面窗口不会消耗 WebView 内存。
          </CardDescription>
        </CardHeader>

        <CardContent className="space-y-4 px-4 py-0 sm:px-5">
          {autostartQuery.isLoading ? (
            <div
              className="space-y-2.5"
              role="status"
              aria-label="正在读取开机自启动状态"
            >
              <Skeleton className="h-12 w-full rounded-lg" />
              <Skeleton className="h-16 w-full rounded-lg" />
            </div>
          ) : autostartQuery.error || !status ? (
            <Alert variant="destructive">
              <AlertTriangleIcon className="size-4" aria-hidden="true" />
              <AlertTitle className="text-xs font-semibold">
                无法读取开机自启动状态
              </AlertTitle>
              <AlertDescription className="mt-1 space-y-2 text-xs">
                <p>
                  {sanitizeCredentialError(
                    autostartQuery.error,
                    undefined,
                    "与守护进程通信异常，暂时无法查询登录项状态。",
                  )}
                </p>
                <Button
                  type="button"
                  variant="outline"
                  size="xs"
                  onClick={() => void autostartQuery.refetch()}
                >
                  <RefreshCwIcon className="size-3" aria-hidden="true" />
                  重试读取
                </Button>
              </AlertDescription>
            </Alert>
          ) : (
            <>
              <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border bg-muted/30 px-3.5 py-3">
                <div className="min-w-0 space-y-0.5">
                  <div className="flex items-center gap-2">
                    <span className="text-xs font-medium text-foreground">
                      开机自动启动 Tuulik 后台守护进程
                    </span>
                    {setAutostartMutation.isPending && (
                      <Loader2Icon
                        className="size-3.5 animate-spin text-muted-foreground"
                        aria-label="正在应用自启动设置"
                      />
                    )}
                  </div>
                  <p className="text-[11px] text-muted-foreground">
                    {status.supported
                      ? "开启后系统登录时自动拉起同步与规则蒸馏调度器。"
                      : "当前运行环境不支持自动注册系统登录项，请手动启动守护进程。"}
                  </p>
                </div>

                <Switch
                  aria-label="开机自启动"
                  checked={status.enabled}
                  disabled={!status.supported || setAutostartMutation.isPending}
                  onCheckedChange={(checked) => void handleToggleAutostart(Boolean(checked))}
                />
              </div>

              {setAutostartMutation.error && (
                <Alert variant="destructive" className="py-2.5">
                  <AlertTriangleIcon className="size-4" aria-hidden="true" />
                  <AlertTitle className="text-xs font-semibold">
                    更新开机自启动失败
                  </AlertTitle>
                  <AlertDescription className="text-xs">
                    {sanitizeCredentialError(
                      setAutostartMutation.error,
                      undefined,
                      "无法更新系统登录项，请检查系统权限后重试。",
                    )}
                  </AlertDescription>
                </Alert>
              )}

              {status.requiresApproval && (
                <Alert className="border-amber-500/35 bg-amber-500/8 py-2.5 text-amber-950 dark:border-amber-400/30 dark:bg-amber-400/10 dark:text-amber-100">
                  <AlertTriangleIcon
                    className="size-4 text-amber-600 dark:text-amber-300"
                    aria-hidden="true"
                  />
                  <AlertTitle className="text-xs font-semibold">
                    需要操作系统登录项审批
                  </AlertTitle>
                  <AlertDescription className="text-xs text-amber-900/90 dark:text-amber-100/90">
                    操作系统要求用户显式允许后台登录项运行。请前往系统设置（例如 macOS「系统设置 → 通用 → 登录项与扩展」）确认允许 Tuulik。
                  </AlertDescription>
                </Alert>
              )}

              <dl className="grid grid-cols-1 gap-2 rounded-lg border border-border/80 bg-background p-3 text-xs sm:grid-cols-3">
                <div className="space-y-0.5">
                  <dt className="flex items-center gap-1 text-[11px] text-muted-foreground">
                    <LaptopIcon className="size-3" aria-hidden="true" />
                    当前平台
                  </dt>
                  <dd className="font-medium text-foreground">
                    {getPlatformDisplayName(status.platform)}
                  </dd>
                </div>
                <div className="space-y-0.5">
                  <dt className="text-[11px] text-muted-foreground">注册机制</dt>
                  <dd className="font-medium text-foreground">
                    {status.method || "未指定"}
                  </dd>
                </div>
                <div className="space-y-0.5">
                  <dt className="text-[11px] text-muted-foreground">配置目标路径</dt>
                  <dd className="min-w-0 truncate">
                    <code
                      title={status.target}
                      className="rounded bg-muted px-1.5 py-0.5 font-mono text-[11px] text-foreground"
                    >
                      {status.target || "-"}
                    </code>
                  </dd>
                </div>
              </dl>
            </>
          )}
        </CardContent>
      </Card>

      {/* Appearance & Theme */}
      <Card className="gap-4 py-4 shadow-none">
        <CardHeader className="px-4 py-0 sm:px-5">
          <CardTitle className="text-sm font-semibold">界面主题与外观</CardTitle>
          <CardDescription className="text-xs">
            首帧主题初始化通过外置静态脚本同步执行，符合 Tauri 严格 CSP 策略且冷刷新零闪屏。
          </CardDescription>
        </CardHeader>
        <CardContent className="grid grid-cols-1 gap-2.5 px-4 py-0 sm:grid-cols-3 sm:px-5">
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
                  "flex flex-col items-start gap-1.5 rounded-lg border p-3.5 text-left transition-colors focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none",
                  isActive
                    ? "border-foreground bg-muted/60 text-foreground"
                    : "border-border bg-background text-muted-foreground hover:bg-muted/35 hover:text-foreground",
                )}
              >
                <div className="flex w-full items-center justify-between gap-1.5 text-xs font-medium text-foreground">
                  <span className="flex items-center gap-1.5">
                    <Icon className="size-3.5 shrink-0" aria-hidden="true" />
                    <span>{option.label}</span>
                  </span>
                  {isActive && (
                    <CheckCircle2Icon className="size-3.5 shrink-0 text-foreground" aria-hidden="true" />
                  )}
                </div>
                <p className="text-[11px] leading-snug text-muted-foreground">
                  {option.description}
                </p>
              </button>
            );
          })}
        </CardContent>
      </Card>
    </div>
  );
}
