import { useRef, useState } from "react";
import {
  ActivityIcon,
  AlertTriangleIcon,
  BarChart3Icon,
  CheckCircle2Icon,
  ClockIcon,
  CoinsIcon,
  HistoryIcon,
  Loader2Icon,
  RefreshCwIcon,
  RotateCcwIcon,
  SparklesIcon,
  UserCheckIcon,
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
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import { Progress } from "@/components/ui/progress";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import { toast } from "@/components/ui/toast";
import {
  formatDateTimeLabel,
  formatHitRate,
  formatLatencyMs,
  formatTokenCount,
  getDistillationStatusMeta,
  getDistillationTierMeta,
  hitRateToPercent,
} from "@/lib/format";
import { handleRadioGroupKeyDown } from "@/lib/radiogroup-key";
import { cn } from "@/lib/utils";
import {
  useAnalysisStats,
  useDistillationRuns,
  useRunDistillation,
} from "@/services/queries/analytics";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import type {
  DistillationRunSummary,
  DistillationTier,
  RollbackDistillationRunResult,
} from "@/services/transport";
import { DistillationRollbackDialog } from "./distillation-rollback-dialog";

type WindowOptionDays = 7 | 30 | 90;

const WINDOW_OPTIONS: ReadonlyArray<{
  days: WindowOptionDays;
  label: string;
}> = [
  { days: 7, label: "最近 7 天" },
  { days: 30, label: "最近 30 天" },
  { days: 90, label: "最近 90 天" },
];

const DISTILL_TRIGGER_TIERS: ReadonlyArray<{
  tier: DistillationTier;
  label: string;
}> = [
  { tier: "daily", label: "立即执行日蒸馏" },
  { tier: "weekly", label: "立即执行周蒸馏" },
  { tier: "monthly", label: "立即执行月蒸馏" },
];

const MAX_PROFILE_TOKENS = 500;

function computeSharePercent(part: number, total: number): number {
  if (!Number.isFinite(part) || !Number.isFinite(total) || total <= 0 || part <= 0) {
    return 0;
  }
  return Math.min(100, Math.round((part / total) * 1000) / 10);
}

export function AnalyticsDistillationPanel() {
  const [windowDays, setWindowDays] = useState<WindowOptionDays>(30);
  const [runningTier, setRunningTier] = useState<DistillationTier | null>(null);
  const [rollbackTarget, setRollbackTarget] =
    useState<DistillationRunSummary | null>(null);
  const [lastRollbackSummary, setLastRollbackSummary] = useState<{
    runId: string;
    result: RollbackDistillationRunResult;
  } | null>(null);
  const [triggerError, setTriggerError] = useState<string | null>(null);

  const statsQuery = useAnalysisStats(windowDays);
  const runsQuery = useDistillationRuns(20);
  const runDistillationMutation = useRunDistillation();
  const inFlightRef = useRef(false);

  const handleRunDistillation = async (tier: DistillationTier) => {
    if (runDistillationMutation.isPending || runningTier !== null || inFlightRef.current) {
      return;
    }
    inFlightRef.current = true;
    setRunningTier(tier);
    setTriggerError(null);
    const tierMeta = getDistillationTierMeta(tier);
    try {
      const run = await runDistillationMutation.mutateAsync({ tier });
      toast.add({
        type: "success",
        title: `${tierMeta.label}已完成`,
        description: run.summary,
      });
    } catch (error) {
      setTriggerError(
        sanitizeCredentialError(
          error,
          undefined,
          `执行${tierMeta.label}失败，请稍后重试`,
        ),
      );
    } finally {
      inFlightRef.current = false;
      setRunningTier(null);
    }
  };

  const stats = statsQuery.data ?? null;
  const runsData = runsQuery.data ?? null;
  const activeProfile = runsData?.activeProfile ?? null;
  const runs = runsData?.runs ?? [];

  const totalCalls = stats
    ? Math.max(
        stats.totalAnalyzed,
        stats.l0RuleHits + stats.l1DecisionCalls + stats.l2LlmCalls,
      )
    : 0;
  const l0Share = stats ? computeSharePercent(stats.l0RuleHits, totalCalls) : 0;
  const l1Share = stats
    ? computeSharePercent(stats.l1DecisionCalls, totalCalls)
    : 0;
  const l2Share = stats ? computeSharePercent(stats.l2LlmCalls, totalCalls) : 0;

  return (
    <div className="space-y-5">
      {/* 1. Analysis Stats & Cost Ledger */}
      <section aria-label="分析台账成本报表" className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <BarChart3Icon
              className="size-4 text-muted-foreground"
              aria-hidden="true"
            />
            <h3 className="text-sm font-semibold text-foreground">
              分析台账成本报表
            </h3>
          </div>

          <div
            role="radiogroup"
            aria-label="分析统计时间窗口"
            onKeyDown={(event) => {
              const values = WINDOW_OPTIONS.map((opt) => opt.days);
              handleRadioGroupKeyDown(
                event,
                values,
                values.indexOf(windowDays),
                setWindowDays,
              );
            }}
            className="inline-flex items-center rounded-lg border border-border bg-muted/40 p-0.5"
          >
            {WINDOW_OPTIONS.map((opt) => {
              const isSelected = windowDays === opt.days;
              return (
                <button
                  key={opt.days}
                  type="button"
                  role="radio"
                  aria-checked={isSelected}
                  tabIndex={isSelected ? 0 : -1}
                  onClick={() => setWindowDays(opt.days)}
                  className={cn(
                    "rounded-md px-2.5 py-1 text-xs transition-colors focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:outline-none",
                    isSelected
                      ? "bg-background font-medium text-foreground shadow-xs"
                      : "text-muted-foreground hover:text-foreground",
                  )}
                >
                  {opt.label}
                </button>
              );
            })}
          </div>
        </div>

        {statsQuery.isLoading ? (
          <div
            className="space-y-3"
            role="status"
            aria-label="分析统计加载中"
          >
            <Skeleton className="h-24 w-full rounded-xl" />
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
              <Skeleton className="h-20 rounded-xl" />
              <Skeleton className="h-20 rounded-xl" />
            </div>
          </div>
        ) : statsQuery.error || !stats ? (
          <Alert variant="destructive">
            <AlertTitle>分析台账加载失败</AlertTitle>
            <AlertDescription className="mt-1 space-y-2">
              <p>
                {sanitizeCredentialError(
                  statsQuery.error,
                  undefined,
                  "无法读取分析台账统计，请检查守护进程连接。",
                )}
              </p>
              <Button
                type="button"
                variant="outline"
                size="xs"
                onClick={() => void statsQuery.refetch()}
              >
                <RefreshCwIcon className="size-3" aria-hidden="true" />
                重新加载
              </Button>
            </AlertDescription>
          </Alert>
        ) : (
          <div className="space-y-3">
            {/* L0 Hit Rate & Layered Call Distribution */}
            <Card className="gap-3 py-4 shadow-none">
              <CardHeader className="gap-1.5 px-4 py-0">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <CardTitle className="text-xs font-semibold">
                    L0 本地硬规则拦截率（近 {stats.windowDays} 天）
                  </CardTitle>
                  <span className="text-sm font-semibold tabular-nums text-foreground">
                    {formatHitRate(stats.l0HitRate)}
                  </span>
                </div>
                <Progress
                  value={hitRateToPercent(stats.l0HitRate)}
                  aria-label="L0 本地硬规则拦截率"
                  className="gap-1"
                />
              </CardHeader>

              <CardContent className="space-y-2.5 px-4 py-0 text-xs">
                <div
                  aria-label="L0 L1 L2 分层调用占比"
                  className="flex h-2.5 w-full overflow-hidden rounded-full bg-muted"
                >
                  {l0Share > 0 && (
                    <div
                      title={`L0 硬规则 ${l0Share}%`}
                      className="h-full bg-emerald-500"
                      style={{ width: `${l0Share}%` }}
                    />
                  )}
                  {l1Share > 0 && (
                    <div
                      title={`L1 决策槽位 ${l1Share}%`}
                      className="h-full bg-sky-500"
                      style={{ width: `${l1Share}%` }}
                    />
                  )}
                  {l2Share > 0 && (
                    <div
                      title={`L2 大模型 ${l2Share}%`}
                      className="h-full bg-amber-500"
                      style={{ width: `${l2Share}%` }}
                    />
                  )}
                </div>

                <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
                  <div className="flex items-center justify-between rounded-md border border-border/70 bg-muted/25 px-2.5 py-1.5">
                    <span className="flex items-center gap-1.5 text-muted-foreground">
                      <span
                        aria-hidden="true"
                        className="size-2 rounded-full bg-emerald-500"
                      />
                      L0 硬规则
                    </span>
                    <span className="font-medium tabular-nums text-foreground">
                      {formatTokenCount(stats.l0RuleHits)} ({l0Share}%)
                    </span>
                  </div>
                  <div className="flex items-center justify-between rounded-md border border-border/70 bg-muted/25 px-2.5 py-1.5">
                    <span className="flex items-center gap-1.5 text-muted-foreground">
                      <span
                        aria-hidden="true"
                        className="size-2 rounded-full bg-sky-500"
                      />
                      L1 快速决策
                    </span>
                    <span className="font-medium tabular-nums text-foreground">
                      {formatTokenCount(stats.l1DecisionCalls)} ({l1Share}%)
                    </span>
                  </div>
                  <div className="flex items-center justify-between rounded-md border border-border/70 bg-muted/25 px-2.5 py-1.5">
                    <span className="flex items-center gap-1.5 text-muted-foreground">
                      <span
                        aria-hidden="true"
                        className="size-2 rounded-full bg-amber-500"
                      />
                      L2 LLM 推理
                    </span>
                    <span className="font-medium tabular-nums text-foreground">
                      {formatTokenCount(stats.l2LlmCalls)} ({l2Share}%)
                    </span>
                  </div>
                </div>
              </CardContent>
            </Card>

            {/* Token Savings & Telemetry Metrics */}
            <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
              <Card className="gap-1.5 py-3.5 shadow-none">
                <CardHeader className="px-4 py-0">
                  <CardTitle className="flex items-center gap-1.5 text-xs font-medium text-muted-foreground">
                    <CoinsIcon className="size-3.5" aria-hidden="true" />
                    估算节省 Token
                  </CardTitle>
                </CardHeader>
                <CardContent className="space-y-1 px-4 py-0">
                  <p className="text-xl font-semibold tabular-nums text-foreground">
                    {formatTokenCount(stats.estimatedTokensSaved)}
                  </p>
                  <p className="text-[11px] tabular-nums text-muted-foreground">
                    实际消耗 Prompt {formatTokenCount(stats.totalPromptTokens)} ·
                    Completion {formatTokenCount(stats.totalCompletionTokens)}
                  </p>
                </CardContent>
              </Card>

              <Card className="gap-1.5 py-3.5 shadow-none">
                <CardHeader className="px-4 py-0">
                  <CardTitle className="flex items-center gap-1.5 text-xs font-medium text-muted-foreground">
                    <ActivityIcon className="size-3.5" aria-hidden="true" />
                    分拣吞吐与纠错反馈
                  </CardTitle>
                </CardHeader>
                <CardContent className="space-y-1 px-4 py-0">
                  <p className="text-xl font-semibold tabular-nums text-foreground">
                    {formatTokenCount(stats.totalAnalyzed)} 封 ·{" "}
                    {formatLatencyMs(stats.avgLatencyMs)}
                  </p>
                  <p className="text-[11px] tabular-nums text-muted-foreground">
                    用户标记 {formatTokenCount(stats.userMarks)} 次 · AI 纠错{" "}
                    {formatTokenCount(stats.correctedCount)} 次
                  </p>
                </CardContent>
              </Card>
            </div>
          </div>
        )}
      </section>

      <Separator />

      {/* 2. Active Monthly User Profile Prompt */}
      <section aria-label="当前生效月度用户偏好画像" className="space-y-3">
        <div className="flex items-center gap-2">
          <UserCheckIcon
            className="size-4 text-muted-foreground"
            aria-hidden="true"
          />
          <h3 className="text-sm font-semibold text-foreground">
            当前生效月度用户偏好画像
          </h3>
        </div>

        {runsQuery.isLoading ? (
          <Skeleton className="h-28 w-full rounded-xl" />
        ) : runsQuery.error ? (
          <Alert variant="destructive">
            <AlertTitle>用户偏好画像读取失败</AlertTitle>
            <AlertDescription className="text-xs">
              {sanitizeCredentialError(
                runsQuery.error,
                undefined,
                "无法读取规则蒸馏记录与偏好画像。",
              )}
            </AlertDescription>
          </Alert>
        ) : !activeProfile ? (
          <Empty className="rounded-xl border border-dashed border-border py-7">
            <EmptyHeader>
              <EmptyMedia variant="icon">
                <SparklesIcon className="size-4" aria-hidden="true" />
              </EmptyMedia>
              <EmptyTitle className="text-xs">尚未生成月度用户偏好画像</EmptyTitle>
              <EmptyDescription className="text-xs">
                执行月蒸馏后将从历史语义记忆与阅读行为中提炼不超过 500 Token 的全局偏好画像。
              </EmptyDescription>
            </EmptyHeader>
            <EmptyContent>
              <Button
                type="button"
                variant="outline"
                size="xs"
                disabled={runDistillationMutation.isPending}
                onClick={() => void handleRunDistillation("monthly")}
                className="gap-1.5 text-xs"
              >
                {runningTier === "monthly" ? (
                  <Loader2Icon
                    className="size-3 animate-spin"
                    aria-hidden="true"
                  />
                ) : (
                  <SparklesIcon className="size-3" aria-hidden="true" />
                )}
                立即执行月蒸馏
              </Button>
            </EmptyContent>
          </Empty>
        ) : (
          <Card className="gap-2.5 py-3.5 shadow-none">
            <CardHeader className="gap-1.5 px-4 py-0">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex flex-wrap items-center gap-1.5">
                  <Badge variant="secondary" className="h-5 rounded-sm px-1.5 text-[11px]">
                    v{activeProfile.version}
                  </Badge>
                  <Badge
                    variant="outline"
                    className={cn(
                      "h-5 rounded-sm px-1.5 text-[10px] tabular-nums",
                      activeProfile.tokenCount <= MAX_PROFILE_TOKENS
                        ? "border-emerald-500/30 bg-emerald-500/10 text-emerald-800 dark:text-emerald-200"
                        : "border-destructive/40 bg-destructive/10 text-destructive",
                    )}
                  >
                    {activeProfile.tokenCount} / {MAX_PROFILE_TOKENS} Token{" "}
                    {activeProfile.tokenCount <= MAX_PROFILE_TOKENS
                      ? "· 合规"
                      : "· 超出上限"}
                  </Badge>
                </div>
                <span className="text-[11px] tabular-nums text-muted-foreground">
                  更新于 {formatDateTimeLabel(activeProfile.createdAt)}
                </span>
              </div>
              <CardDescription className="text-[11px]">
                来源批次：
                <code className="rounded bg-muted px-1 py-0.5 font-mono text-[10px] text-foreground">
                  {activeProfile.sourceRunId ?? "手动初始化"}
                </code>
              </CardDescription>
            </CardHeader>
            <CardContent className="px-4 py-0">
              <pre className="whitespace-pre-wrap break-words rounded-lg border border-border/70 bg-muted/30 p-3 font-sans text-xs leading-relaxed text-foreground">
                {activeProfile.promptText}
              </pre>
            </CardContent>
          </Card>
        )}
      </section>

      <Separator />

      {/* 3. Distillation Runs Review & One-Click Rollback */}
      <section aria-label="规则蒸馏审阅与一键回滚" className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <HistoryIcon
              className="size-4 text-muted-foreground"
              aria-hidden="true"
            />
            <h3 className="text-sm font-semibold text-foreground">
              规则蒸馏执行记录
            </h3>
            <Badge
              variant="secondary"
              className="h-5 rounded-full px-2 text-[11px] tabular-nums"
            >
              {runs.length}
            </Badge>
          </div>

          <Button
            type="button"
            variant="ghost"
            size="xs"
            disabled={runsQuery.isFetching}
            onClick={() => void runsQuery.refetch()}
            className="h-7 gap-1 px-2 text-xs text-muted-foreground hover:text-foreground"
          >
            <RefreshCwIcon
              className={cn("size-3", runsQuery.isFetching && "animate-spin")}
              aria-hidden="true"
            />
            刷新
          </Button>
        </div>

        {/* Manual Trigger Buttons */}
        <div className="flex flex-wrap items-center gap-1.5">
          {DISTILL_TRIGGER_TIERS.map((item) => {
            const isThisRunning = runningTier === item.tier;
            return (
              <Button
                key={item.tier}
                type="button"
                variant="outline"
                size="xs"
                disabled={
                  runDistillationMutation.isPending || runningTier !== null
                }
                onClick={() => void handleRunDistillation(item.tier)}
                className="h-7.5 gap-1.5 px-2.5 text-xs"
              >
                {isThisRunning ? (
                  <Loader2Icon
                    className="size-3 animate-spin"
                    aria-hidden="true"
                  />
                ) : (
                  <SparklesIcon className="size-3" aria-hidden="true" />
                )}
                <span>{isThisRunning ? "执行中..." : item.label}</span>
              </Button>
            );
          })}
        </div>

        {triggerError && (
          <Alert variant="destructive" className="py-2.5">
            <AlertTriangleIcon className="size-4" aria-hidden="true" />
            <AlertTitle className="text-xs font-semibold">
              手动蒸馏失败
            </AlertTitle>
            <AlertDescription className="text-xs">{triggerError}</AlertDescription>
          </Alert>
        )}

        {lastRollbackSummary && lastRollbackSummary.result.rolledBack && (
          <Alert
            role="status"
            aria-live="polite"
            className="border-emerald-500/30 bg-emerald-500/8 py-2.5 text-emerald-950 dark:border-emerald-400/25 dark:bg-emerald-400/10 dark:text-emerald-100"
          >
            <CheckCircle2Icon
              className="size-4 text-emerald-600 dark:text-emerald-400"
              aria-hidden="true"
            />
            <AlertTitle className="text-xs font-semibold">
              已回滚批次 {lastRollbackSummary.runId}
            </AlertTitle>
            <AlertDescription className="text-xs text-emerald-900/90 dark:text-emerald-100/90">
              恢复规则数：{lastRollbackSummary.result.restoredRulesCount} 条
              {lastRollbackSummary.result.restoredProfileVersion !== null
                ? ` · 偏好画像恢复至 v${lastRollbackSummary.result.restoredProfileVersion}`
                : ""}
              。
            </AlertDescription>
          </Alert>
        )}

        {runsQuery.isLoading ? (
          <div
            className="space-y-2.5"
            role="status"
            aria-label="蒸馏记录加载中"
          >
            <Skeleton className="h-24 w-full rounded-xl" />
            <Skeleton className="h-24 w-full rounded-xl" />
          </div>
        ) : runsQuery.error ? (
          <Alert variant="destructive">
            <AlertTitle>蒸馏记录加载失败</AlertTitle>
            <AlertDescription className="mt-1 space-y-2">
              <p>
                {sanitizeCredentialError(
                  runsQuery.error,
                  undefined,
                  "无法读取蒸馏执行历史，请检查守护进程连接。",
                )}
              </p>
              <Button
                type="button"
                variant="outline"
                size="xs"
                onClick={() => void runsQuery.refetch()}
              >
                <RefreshCwIcon className="size-3" aria-hidden="true" />
                重新加载
              </Button>
            </AlertDescription>
          </Alert>
        ) : runs.length === 0 ? (
          <Empty className="rounded-xl border border-dashed border-border py-8">
            <EmptyHeader>
              <EmptyMedia variant="icon">
                <HistoryIcon className="size-4" aria-hidden="true" />
              </EmptyMedia>
              <EmptyTitle className="text-xs">暂无规则蒸馏历史记录</EmptyTitle>
              <EmptyDescription className="text-xs">
                点击上方按钮可立即触发日/周/月任意层级的规则蒸馏。
              </EmptyDescription>
            </EmptyHeader>
          </Empty>
        ) : (
          <ul className="space-y-2.5">
            {runs.map((run) => {
              const tierMeta = getDistillationTierMeta(run.tier);
              const statusMeta = getDistillationStatusMeta(run.status);
              const canRollback =
                run.rollbackAvailable && run.rolledBackAt === null;

              return (
                <li
                  key={run.id}
                  className="rounded-xl border border-border bg-card p-3.5 transition-colors hover:bg-muted/20"
                >
                  <div className="flex flex-wrap items-start justify-between gap-2.5">
                    <div className="min-w-0 flex-1 space-y-1.5">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <Badge
                          variant="outline"
                          className={cn(
                            "h-5 rounded-sm px-1.5 text-[10px]",
                            tierMeta.badgeClass,
                          )}
                        >
                          {tierMeta.label}
                        </Badge>
                        <Badge
                          variant="outline"
                          className={cn(
                            "h-5 rounded-sm px-1.5 text-[10px]",
                            statusMeta.badgeClass,
                          )}
                        >
                          {statusMeta.label}
                        </Badge>
                        <code className="rounded bg-muted px-1.5 py-0.5 font-mono text-[10px] text-foreground">
                          {run.id}
                        </code>
                        {run.rolledBackAt && (
                          <Badge
                            variant="secondary"
                            className="h-5 rounded-sm px-1.5 text-[10px] text-muted-foreground"
                          >
                            已回滚 · {formatDateTimeLabel(run.rolledBackAt)}
                          </Badge>
                        )}
                      </div>

                      <p className="text-xs leading-relaxed text-foreground">
                        {run.summary}
                      </p>

                      <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] tabular-nums text-muted-foreground">
                        <span>分析 {run.recordsAnalyzed} 封</span>
                        <span>新增规则 {run.rulesCreated}</span>
                        <span>停用规则 {run.rulesDisabled}</span>
                        <span>入队提案 {run.proposalsQueued}</span>
                        <span className="inline-flex items-center gap-1">
                          <ClockIcon className="size-3" aria-hidden="true" />
                          {formatDateTimeLabel(run.createdAt)}
                        </span>
                      </div>
                    </div>

                    {canRollback && (
                      <Button
                        type="button"
                        variant="outline"
                        size="xs"
                        onClick={() => setRollbackTarget(run)}
                        aria-label={`一键回滚批次：${run.id}`}
                        className="h-7 shrink-0 gap-1 border-amber-500/35 px-2 text-xs text-amber-900 hover:bg-amber-500/10 dark:text-amber-200"
                      >
                        <RotateCcwIcon className="size-3" aria-hidden="true" />
                        一键回滚
                      </Button>
                    )}
                  </div>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      <DistillationRollbackDialog
        target={rollbackTarget}
        onClose={() => setRollbackTarget(null)}
        onRolledBack={(run, result) => {
          setLastRollbackSummary({ runId: run.id, result });
        }}
      />
    </div>
  );
}
