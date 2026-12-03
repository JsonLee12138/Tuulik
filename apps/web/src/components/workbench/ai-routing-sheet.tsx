import {
  ActivityIcon,
  CalendarClockIcon,
  CpuIcon,
  LayersIcon,
  RefreshCwIcon,
  SparklesIcon,
} from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Progress } from "@/components/ui/progress";
import { ScrollArea } from "@/components/ui/scroll-area";
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from "@/components/ui/sheet";
import { Skeleton } from "@/components/ui/skeleton";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import {
  formatHitRate,
  formatScheduleLabel,
  hitRateToPercent,
} from "@/lib/format";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import type { AiRoutingStatus, DaemonStatus } from "@/services/transport";

export interface AiRoutingSheetProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  aiRoutingStatus: AiRoutingStatus | undefined;
  daemonStatus: DaemonStatus | undefined;
  isLoading: boolean;
  error: unknown;
  onRetry: () => void;
}

export function AiRoutingSheet({
  open,
  onOpenChange,
  aiRoutingStatus,
  daemonStatus,
  isLoading,
  error,
  onRetry,
}: AiRoutingSheetProps) {
  const hitRatePercent = aiRoutingStatus
    ? Math.round(hitRateToPercent(aiRoutingStatus.l0HitRate30d))
    : 0;

  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SheetContent side="right" className="flex w-full flex-col gap-0 p-0 sm:max-w-xl">
        <SheetHeader className="border-b border-border px-5 py-4">
          <div className="flex items-center gap-2">
            <CpuIcon className="size-4.5 text-foreground" aria-hidden="true" />
            <SheetTitle>AI 引擎与规则蒸馏</SheetTitle>
          </div>
          <SheetDescription>
            遵循 ADR-003 统一多 AI 能力槽位（DecisionSlot + GenerativeSlot）与日/周/月三层规则蒸馏状态总览。
          </SheetDescription>
        </SheetHeader>

        <ScrollArea className="min-h-0 flex-1">
          <div className="space-y-4 p-5">
            {isLoading ? (
              <div className="space-y-3" role="status" aria-label="AI 路由状态加载中">
                <Skeleton className="h-24 w-full rounded-xl" />
                <Skeleton className="h-24 w-full rounded-xl" />
                <Skeleton className="h-28 w-full rounded-xl" />
              </div>
            ) : error ? (
              <Alert variant="destructive">
                <AlertTitle>AI 引擎状态读取失败</AlertTitle>
                <AlertDescription className="mt-1 space-y-2">
                  <p>
                    {sanitizeCredentialError(
                      error,
                      undefined,
                      "无法读取 AI 引擎状态，请检查守护进程连接。",
                    )}
                  </p>
                  <Button type="button" variant="outline" size="sm" onClick={onRetry}>
                    <RefreshCwIcon className="size-3.5" aria-hidden="true" />
                    重试连接
                  </Button>
                </AlertDescription>
              </Alert>
            ) : aiRoutingStatus ? (
              <Tabs defaultValue="routing" className="gap-4">
                <TabsList className="w-full">
                  <TabsTrigger value="routing" className="flex-1">
                    AI 路由槽位
                  </TabsTrigger>
                  <TabsTrigger value="distillation" className="flex-1">
                    多层次规则蒸馏
                  </TabsTrigger>
                </TabsList>

                <TabsContent value="routing" className="space-y-3">
                  <Card className="gap-2.5 py-4 shadow-none">
                    <CardHeader className="px-4 py-0">
                      <div className="flex items-center justify-between gap-2">
                        <CardTitle className="flex items-center gap-2 text-sm font-medium">
                          <ActivityIcon className="size-4 text-muted-foreground" aria-hidden="true" />
                          L1 DecisionSlot · System 1 快速决策
                        </CardTitle>
                        <Badge variant="secondary" className="rounded-sm text-[11px]">
                          毫秒级优先
                        </Badge>
                      </div>
                    </CardHeader>
                    <CardContent className="space-y-1 px-4 py-0">
                      <p className="text-sm font-semibold text-foreground">
                        {aiRoutingStatus.decisionProvider}
                      </p>
                      <p className="text-xs text-muted-foreground">
                        负责结构化分类、实时性（Instant/Digest/Silent）与置信度研判；本地 Laya 模式下正文不出本机。
                      </p>
                    </CardContent>
                  </Card>

                  <Card className="gap-2.5 py-4 shadow-none">
                    <CardHeader className="px-4 py-0">
                      <div className="flex items-center justify-between gap-2">
                        <CardTitle className="flex items-center gap-2 text-sm font-medium">
                          <SparklesIcon className="size-4 text-muted-foreground" aria-hidden="true" />
                          L2 GenerativeSlot · System 2 生成式模型
                        </CardTitle>
                        <Badge variant="outline" className="rounded-sm text-[11px]">
                          低置信度 / 摘要兜底
                        </Badge>
                      </div>
                    </CardHeader>
                    <CardContent className="space-y-1 px-4 py-0">
                      <p className="text-sm font-semibold text-foreground">
                        {aiRoutingStatus.generativeProvider}
                      </p>
                      <p className="text-xs text-muted-foreground">
                        支持直连 API 与桌面 ai-cli 双轨；所有调用由 Rust 侧 crates/tuulik-ai 执行，前端仅展示状态。
                      </p>
                    </CardContent>
                  </Card>

                  <Card className="gap-3 py-4 shadow-none">
                    <CardHeader className="px-4 py-0">
                      <div className="flex items-center justify-between gap-2">
                        <CardTitle className="flex items-center gap-2 text-sm font-medium">
                          <LayersIcon className="size-4 text-muted-foreground" aria-hidden="true" />
                          近 30 天 L0 本地规则拦截率
                        </CardTitle>
                        <span className="text-sm font-semibold tabular-nums text-foreground">
                          {formatHitRate(aiRoutingStatus.l0HitRate30d)}
                        </span>
                      </div>
                    </CardHeader>
                    <CardContent className="space-y-2.5 px-4 py-0">
                      <Progress
                        value={hitRatePercent}
                        aria-label="近 30 天 L0 本地规则拦截率"
                      />
                      <div className="flex items-center justify-between text-xs text-muted-foreground">
                        <span>目标基准 ≥ 70%（0 Token · &lt;5ms）</span>
                        <span className="tabular-nums">
                          近 30 天 AI 调用：{aiRoutingStatus.aiCalls30d} 次
                        </span>
                      </div>
                    </CardContent>
                  </Card>
                </TabsContent>

                <TabsContent value="distillation" className="space-y-3">
                  <Card className="gap-2 py-4 shadow-none">
                    <CardHeader className="px-4 py-0">
                      <CardTitle className="flex items-center gap-2 text-sm font-medium">
                        <CalendarClockIcon className="size-4 text-muted-foreground" aria-hidden="true" />
                        下次守护进程蒸馏调度
                      </CardTitle>
                    </CardHeader>
                    <CardContent className="px-4 py-0 text-xs text-muted-foreground">
                      <p className="text-sm font-semibold tabular-nums text-foreground">
                        {formatScheduleLabel(daemonStatus?.nextDistillationAt ?? null)}
                      </p>
                      <p className="mt-1">
                        全部蒸馏统计与回滚快照均在 tuulik-daemon SQLite 引擎中运行，Phase 3B 将开放模型测速与一键回滚配置。
                      </p>
                    </CardContent>
                  </Card>

                  <div className="divide-y divide-border rounded-xl border border-border">
                    <div className="space-y-1 p-3.5">
                      <div className="flex items-center justify-between text-xs">
                        <span className="font-medium text-foreground">每日战术蒸馏（03:00）</span>
                        <Badge variant="secondary" className="rounded-sm text-[10px]">
                          0 Token 纯统计
                        </Badge>
                      </div>
                      <p className="text-xs text-muted-foreground">
                        将连续高置信度且无纠错冲突的高频发件人固化为 L0 本地硬规则，自动保护多用途发件人。
                      </p>
                    </div>
                    <div className="space-y-1 p-3.5">
                      <div className="flex items-center justify-between text-xs">
                        <span className="font-medium text-foreground">每周策略蒸馏（周日 04:00）</span>
                        <Badge variant="secondary" className="rounded-sm text-[10px]">
                          提案审阅
                        </Badge>
                      </div>
                      <p className="text-xs text-muted-foreground">
                        抽象跨发件人模板、淘汰高纠错率失效规则并压缩纠错记忆库。
                      </p>
                    </div>
                    <div className="space-y-1 p-3.5">
                      <div className="flex items-center justify-between text-xs">
                        <span className="font-medium text-foreground">每月画像蒸馏（每月 1 日 04:30）</span>
                        <Badge variant="secondary" className="rounded-sm text-[10px]">
                          版本可回滚
                        </Badge>
                      </div>
                      <p className="text-xs text-muted-foreground">
                        提炼 ≤ 500 Tokens 用户偏好画像 Prompt、合并冗余规则并输出沉睡订阅退订建议。
                      </p>
                    </div>
                  </div>
                </TabsContent>
              </Tabs>
            ) : null}
          </div>
        </ScrollArea>
      </SheetContent>
    </Sheet>
  );
}
