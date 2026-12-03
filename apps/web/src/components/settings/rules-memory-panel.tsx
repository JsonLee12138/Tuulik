import { useMemo, useState } from "react";
import {
  ArrowRightIcon,
  BrainCircuitIcon,
  CalendarClockIcon,
  LayersIcon,
  Loader2Icon,
  RefreshCwIcon,
  Trash2Icon,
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
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import { toast } from "@/components/ui/toast";
import {
  formatDateTimeLabel,
  formatScheduleLabel,
  getCategoryDotClass,
  getHardRuleMatchTypeLabel,
  getHardRuleSourceLabel,
  getUrgencyMeta,
} from "@/lib/format";
import { cn } from "@/lib/utils";
import { useDeleteRule, useRules } from "@/services/queries/ai-settings";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import { useCategories } from "@/services/queries/workbench";
import type {
  CorrectionMemorySummary,
  DaemonStatus,
  HardRuleSummary,
} from "@/services/transport";

export interface RulesMemoryPanelProps {
  daemonStatus?: DaemonStatus;
}

export function RulesMemoryPanel({ daemonStatus }: RulesMemoryPanelProps) {
  const rulesQuery = useRules();
  const categoriesQuery = useCategories();
  const deleteRuleMutation = useDeleteRule();
  const [deletingArtifactId, setDeletingArtifactId] = useState<string | null>(null);

  const categoriesById = useMemo(
    () => new Map((categoriesQuery.data ?? []).map((cat) => [cat.id, cat])),
    [categoriesQuery.data],
  );

  const handleDeleteRule = async (rule: HardRuleSummary) => {
    if (deletingArtifactId) {
      return;
    }
    setDeletingArtifactId(rule.id);
    try {
      const result = await deleteRuleMutation.mutateAsync({ ruleId: rule.id });
      if (result.deleted) {
        toast.add({
          type: "success",
          title: "已撤销 L0 本地硬规则",
          description: `已移除「${getHardRuleMatchTypeLabel(rule.matchType)}：${rule.matchValue}」。`,
        });
      } else {
        toast.add({
          type: "info",
          title: "规则已不存在",
          description: "该规则可能已被移除，列表已刷新。",
        });
      }
    } catch (error) {
      toast.add({
        type: "error",
        title: "撤销规则失败",
        description: sanitizeCredentialError(
          error,
          undefined,
          "无法撤销该规则，请稍后重试。",
        ),
      });
    } finally {
      setDeletingArtifactId(null);
    }
  };

  const handleDeleteMemory = async (memory: CorrectionMemorySummary) => {
    if (deletingArtifactId) {
      return;
    }
    setDeletingArtifactId(memory.id);
    try {
      const result = await deleteRuleMutation.mutateAsync({ ruleId: memory.id });
      if (result.deleted) {
        toast.add({
          type: "success",
          title: "已撤销 AI 语义纠错记忆",
          description: `已移除「${memory.senderDomain} · ${memory.subjectPattern}」。`,
        });
      } else {
        toast.add({
          type: "info",
          title: "语义记忆已不存在",
          description: "该语义记忆可能已被移除，列表已刷新。",
        });
      }
    } catch (error) {
      toast.add({
        type: "error",
        title: "撤销语义记忆失败",
        description: sanitizeCredentialError(
          error,
          undefined,
          "无法撤销该语义纠错记忆，请稍后重试。",
        ),
      });
    } finally {
      setDeletingArtifactId(null);
    }
  };

  if (rulesQuery.isLoading) {
    return (
      <div className="space-y-4" role="status" aria-label="规则与 AI 记忆加载中">
        <Skeleton className="h-28 w-full rounded-xl" />
        <Skeleton className="h-28 w-full rounded-xl" />
        <Skeleton className="h-28 w-full rounded-xl" />
      </div>
    );
  }

  if (rulesQuery.error || !rulesQuery.data) {
    return (
      <Alert variant="destructive">
        <AlertTitle>规则与 AI 记忆读取失败</AlertTitle>
        <AlertDescription className="mt-1 space-y-2">
          <p>
            {sanitizeCredentialError(
              rulesQuery.error,
              undefined,
              "无法读取本地硬规则与语义纠错记忆，请检查守护进程连接。",
            )}
          </p>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => void rulesQuery.refetch()}
          >
            <RefreshCwIcon className="size-3.5" aria-hidden="true" />
            重新加载
          </Button>
        </AlertDescription>
      </Alert>
    );
  }

  const { hardRules, correctionMemories } = rulesQuery.data;

  return (
    <div className="space-y-5">
      {/* L0 Local Hard Rules */}
      <section aria-label="L0 本地硬规则" className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <LayersIcon className="size-4 text-muted-foreground" aria-hidden="true" />
            <h3 className="text-sm font-semibold text-foreground">
              L0 本地硬规则
            </h3>
            <Badge variant="secondary" className="h-5 rounded-full px-2 text-[11px] tabular-nums">
              {hardRules.length}
            </Badge>
          </div>

          <Button
            type="button"
            variant="ghost"
            size="xs"
            disabled={rulesQuery.isFetching}
            onClick={() => void rulesQuery.refetch()}
            className="h-7 gap-1 px-2 text-xs text-muted-foreground hover:text-foreground"
          >
            <RefreshCwIcon
              className={cn("size-3", rulesQuery.isFetching && "animate-spin")}
              aria-hidden="true"
            />
            刷新
          </Button>
        </div>

        {hardRules.length === 0 ? (
          <Empty className="rounded-xl border border-dashed border-border py-8">
            <EmptyHeader>
              <EmptyMedia variant="icon">
                <LayersIcon className="size-4" aria-hidden="true" />
              </EmptyMedia>
              <EmptyTitle className="text-xs">暂无 L0 本地硬规则</EmptyTitle>
              <EmptyDescription className="text-xs">
                在阅读邮件时点击「调整分类 / 提醒方式」并选择按发件人或域名固定，即可生成 0 Token 本地极速规则。
              </EmptyDescription>
            </EmptyHeader>
          </Empty>
        ) : (
          <ul className="space-y-2.5">
            {hardRules.map((rule) => {
              const category = categoriesById.get(rule.targetCategoryId);
              const urgencyMeta = rule.targetUrgency
                ? getUrgencyMeta(rule.targetUrgency)
                : null;
              const isDeleting = deletingArtifactId === rule.id;

              return (
                <li
                  key={rule.id}
                  className="rounded-xl border border-border bg-card p-3.5 transition-colors hover:bg-muted/25"
                >
                  <div className="flex flex-wrap items-start justify-between gap-2.5">
                    <div className="min-w-0 flex-1 space-y-1.5">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <Badge
                          variant="outline"
                          className="h-5 rounded-sm px-1.5 text-[10px]"
                        >
                          {getHardRuleMatchTypeLabel(rule.matchType)}
                        </Badge>
                        <code className="max-w-full truncate rounded bg-muted px-1.5 py-0.5 font-mono text-xs text-foreground">
                          {rule.matchValue}
                        </code>
                        {!rule.enabled && (
                          <Badge
                            variant="secondary"
                            className="h-5 rounded-sm px-1.5 text-[10px] text-muted-foreground"
                          >
                            已停用
                          </Badge>
                        )}
                      </div>

                      <div className="flex flex-wrap items-center gap-2 text-xs">
                        <span className="inline-flex items-center gap-1.5 font-medium text-foreground">
                          <span
                            aria-hidden="true"
                            className={cn(
                              "size-2 rounded-full",
                              getCategoryDotClass(category?.colorToken ?? "slate"),
                            )}
                          />
                          {category?.name ?? rule.targetCategoryId}
                        </span>

                        {urgencyMeta ? (
                          <Badge
                            variant="outline"
                            className={cn(
                              "h-4.5 rounded-sm px-1.5 text-[10px]",
                              urgencyMeta.badgeClass,
                            )}
                          >
                            {urgencyMeta.shortLabel} · {urgencyMeta.zhLabel}
                          </Badge>
                        ) : (
                          <Badge
                            variant="outline"
                            className="h-4.5 rounded-sm px-1.5 text-[10px] text-muted-foreground"
                          >
                            跟随分类默认
                          </Badge>
                        )}

                        <Badge
                          variant="secondary"
                          className="h-4.5 rounded-sm px-1.5 text-[10px]"
                        >
                          {getHardRuleSourceLabel(rule.source)}
                        </Badge>
                      </div>

                      <div className="flex flex-wrap items-center gap-3 text-[11px] text-muted-foreground tabular-nums">
                        <span>命中 {rule.hitCount} 次</span>
                        <span>创建于 {formatDateTimeLabel(rule.createdAt)}</span>
                      </div>
                    </div>

                    <Button
                      type="button"
                      variant="outline"
                      size="xs"
                      disabled={isDeleting || deletingArtifactId !== null}
                      onClick={() => void handleDeleteRule(rule)}
                      aria-label={`撤销规则：${rule.matchValue}`}
                      className="h-7 shrink-0 gap-1 border-destructive/30 px-2 text-xs text-destructive hover:bg-destructive/10 hover:text-destructive"
                    >
                      {isDeleting ? (
                        <Loader2Icon className="size-3 animate-spin" aria-hidden="true" />
                      ) : (
                        <Trash2Icon className="size-3" aria-hidden="true" />
                      )}
                      撤销删除
                    </Button>
                  </div>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      <Separator />

      {/* AI Semantic Correction Memories */}
      <section aria-label="AI 语义纠错记忆" className="space-y-3">
        <div className="flex items-center gap-2">
          <BrainCircuitIcon
            className="size-4 text-muted-foreground"
            aria-hidden="true"
          />
          <h3 className="text-sm font-semibold text-foreground">
            AI 语义纠错记忆
          </h3>
          <Badge variant="secondary" className="h-5 rounded-full px-2 text-[11px] tabular-nums">
            {correctionMemories.length}
          </Badge>
        </div>

        {correctionMemories.length === 0 ? (
          <Empty className="rounded-xl border border-dashed border-border py-8">
            <EmptyHeader>
              <EmptyMedia variant="icon">
                <BrainCircuitIcon className="size-4" aria-hidden="true" />
              </EmptyMedia>
              <EmptyTitle className="text-xs">暂无 AI 语义纠错记忆</EmptyTitle>
              <EmptyDescription className="text-xs">
                针对多用途发件人（如平台通知），在分类标记浮层中选择「教给 AI 记住此类语义」即可让模型按主题内容精准区分。
              </EmptyDescription>
            </EmptyHeader>
          </Empty>
        ) : (
          <ul className="space-y-2.5">
            {correctionMemories.map((memory) => {
              const originalCategoryLabel = memory.originalCategoryId
                ? (categoriesById.get(memory.originalCategoryId)?.name ??
                  memory.originalCategoryId)
                : "未分类";
              const correctedCat = categoriesById.get(memory.correctedCategoryId);
              const urgencyMeta = memory.correctedUrgency
                ? getUrgencyMeta(memory.correctedUrgency)
                : null;
              const isDeleting = deletingArtifactId === memory.id;

              return (
                <li
                  key={memory.id}
                  className="space-y-2 rounded-xl border border-border bg-card p-3.5 transition-colors hover:bg-muted/25"
                >
                  <div className="flex flex-wrap items-start justify-between gap-2.5">
                    <div className="min-w-0 flex-1 space-y-2">
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <div className="flex min-w-0 flex-wrap items-center gap-1.5 text-xs">
                          <Badge
                            variant="outline"
                            className="h-5 rounded-sm px-1.5 font-mono text-[10px]"
                          >
                            {memory.senderDomain}
                          </Badge>
                          <span className="truncate font-medium text-foreground">
                            {memory.subjectPattern}
                          </span>
                        </div>
                        <span className="shrink-0 text-[11px] tabular-nums text-muted-foreground">
                          {formatDateTimeLabel(memory.createdAt)}
                        </span>
                      </div>

                      <div className="flex flex-wrap items-center gap-1.5 text-xs">
                        <span className="text-muted-foreground">
                          {originalCategoryLabel}
                        </span>
                        <ArrowRightIcon
                          className="size-3 text-muted-foreground"
                          aria-hidden="true"
                        />
                        <span className="inline-flex items-center gap-1 font-medium text-foreground">
                          <span
                            aria-hidden="true"
                            className={cn(
                              "size-2 rounded-full",
                              getCategoryDotClass(correctedCat?.colorToken ?? "slate"),
                            )}
                          />
                          {correctedCat?.name ?? memory.correctedCategoryId}
                        </span>
                        {urgencyMeta ? (
                          <Badge
                            variant="outline"
                            className={cn(
                              "h-4.5 rounded-sm px-1.5 text-[10px]",
                              urgencyMeta.badgeClass,
                            )}
                          >
                            {urgencyMeta.shortLabel} · {urgencyMeta.zhLabel}
                          </Badge>
                        ) : (
                          <Badge
                            variant="outline"
                            className="h-4.5 rounded-sm px-1.5 text-[10px] text-muted-foreground"
                          >
                            跟随分类默认
                          </Badge>
                        )}
                      </div>

                      {memory.userNote && memory.userNote.trim().length > 0 && (
                        <p className="rounded-md bg-muted/50 px-2.5 py-1.5 text-xs leading-relaxed text-muted-foreground">
                          「{memory.userNote}」
                        </p>
                      )}
                    </div>

                    <Button
                      type="button"
                      variant="outline"
                      size="xs"
                      disabled={isDeleting || deletingArtifactId !== null}
                      onClick={() => void handleDeleteMemory(memory)}
                      aria-label={`撤销语义记忆：${memory.subjectPattern}`}
                      className="h-7 shrink-0 gap-1 border-destructive/30 px-2 text-xs text-destructive hover:bg-destructive/10 hover:text-destructive"
                    >
                      {isDeleting ? (
                        <Loader2Icon className="size-3 animate-spin" aria-hidden="true" />
                      ) : (
                        <Trash2Icon className="size-3" aria-hidden="true" />
                      )}
                      撤销删除
                    </Button>
                  </div>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      {/* Multi-tier Distillation Schedule Info */}
      <Card className="gap-2.5 bg-muted/25 py-3.5 shadow-none">
        <CardHeader className="px-4 py-0">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <CardTitle className="flex items-center gap-1.5 text-xs font-semibold">
              <CalendarClockIcon
                className="size-3.5 text-muted-foreground"
                aria-hidden="true"
              />
              多层次规则蒸馏调度
            </CardTitle>
            <span className="text-xs font-medium tabular-nums text-foreground">
              下次调度：{formatScheduleLabel(daemonStatus?.nextDistillationAt ?? null)}
            </span>
          </div>
          <CardDescription className="text-[11px]">
            每日 03:00 零 Token 统计固化高频发件人 · 每周日 04:00 淘汰高纠错规则 · 每月 1 日 04:30 提炼用户画像（均由 tuulik-daemon 离线执行）。
          </CardDescription>
        </CardHeader>
        <CardContent className="px-4 py-0" />
      </Card>
    </div>
  );
}
