import { useMemo, useState } from "react";
import { Trash2Icon } from "@animateicons/react/lucide";
import {
  ArrowRightIcon,
  BrainCircuitIcon,
  CalendarClockIcon,
  LayersIcon,
  Loader2Icon,
  RefreshCwIcon,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { AnimatedIconButton } from "@/components/settings/animated-icon-button";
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
  getUrgencyMeta,
} from "@/lib/format";
import { getLocalizedCategoryName } from "@/lib/i18n-labels";
import { cn } from "@/lib/utils";
import { RecentAuditLogsCard } from "./recent-audit-logs-card";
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
  const { t } = useTranslation("settings");
  const rulesQuery = useRules();
  const categoriesQuery = useCategories();
  const deleteRuleMutation = useDeleteRule();
  const [deletingArtifactId, setDeletingArtifactId] = useState<string | null>(null);

  const getMatchTypeLabel = (matchType: string) => {
    switch (matchType) {
      case "sender":
        return t("rules.matchTypes.sender");
      case "domain":
        return t("rules.matchTypes.domain");
      case "listId":
        return t("rules.matchTypes.listId");
      case "subjectKeyword":
        return t("rules.matchTypes.subjectKeyword");
      default:
        return matchType;
    }
  };

  const getSourceLabel = (source: string) => {
    switch (source) {
      case "userMark":
        return t("rules.sources.userMark");
      case "dailyDistill":
        return t("rules.sources.dailyDistill");
      case "weeklyDistill":
        return t("rules.sources.weeklyDistill");
      case "monthlyDistill":
        return t("rules.sources.monthlyDistill");
      case "mcpClient":
        return t("rules.sources.mcpClient");
      default:
        return source;
    }
  };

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
          title: t("rules.toastRuleDeletedTitle"),
          description: t("rules.toastRuleDeletedDescription", {
            type: getMatchTypeLabel(rule.matchType),
            value: rule.matchValue,
          }),
        });
      } else {
        toast.add({
          type: "info",
          title: t("rules.toastRuleMissingTitle"),
          description: t("rules.toastRuleMissingDescription"),
        });
      }
    } catch (error) {
      toast.add({
        type: "error",
        title: t("rules.toastRuleDeleteErrorTitle"),
        description: sanitizeCredentialError(
          error,
          undefined,
          t("rules.toastRuleDeleteErrorFallback"),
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
          title: t("rules.toastMemoryDeletedTitle"),
          description: t("rules.toastMemoryDeletedDescription", {
            domain: memory.senderDomain,
            pattern: memory.subjectPattern,
          }),
        });
      } else {
        toast.add({
          type: "info",
          title: t("rules.toastMemoryMissingTitle"),
          description: t("rules.toastMemoryMissingDescription"),
        });
      }
    } catch (error) {
      toast.add({
        type: "error",
        title: t("rules.toastMemoryDeleteErrorTitle"),
        description: sanitizeCredentialError(
          error,
          undefined,
          t("rules.toastMemoryDeleteErrorFallback"),
        ),
      });
    } finally {
      setDeletingArtifactId(null);
    }
  };

  if (rulesQuery.isLoading) {
    return (
      <div className="space-y-4" role="status" aria-label={t("rules.loadingLabel")}>
        <Skeleton className="h-28 w-full rounded-xl" />
        <Skeleton className="h-28 w-full rounded-xl" />
        <Skeleton className="h-28 w-full rounded-xl" />
      </div>
    );
  }

  if (rulesQuery.error || !rulesQuery.data) {
    return (
      <Alert variant="destructive">
        <AlertTitle>{t("rules.loadErrorTitle")}</AlertTitle>
        <AlertDescription className="mt-1 space-y-2">
          <p>
            {sanitizeCredentialError(
              rulesQuery.error,
              undefined,
              t("rules.loadErrorFallback"),
            )}
          </p>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => void rulesQuery.refetch()}
          >
            <RefreshCwIcon className="size-3.5" aria-hidden="true" />
            {t("common.reload")}
          </Button>
        </AlertDescription>
      </Alert>
    );
  }

  const { hardRules, correctionMemories } = rulesQuery.data;

  return (
    <div className="space-y-5">
      {/* L0 Local Hard Rules */}
      <section aria-label={t("rules.hardRulesTitle")} className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <LayersIcon className="size-4 text-muted-foreground" aria-hidden="true" />
            <h3 className="text-sm font-semibold text-foreground">
              {t("rules.hardRulesTitle")}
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
            {t("common.refresh")}
          </Button>
        </div>

        {hardRules.length === 0 ? (
          <Empty className="rounded-xl border border-dashed border-border py-8">
            <EmptyHeader>
              <EmptyMedia variant="icon">
                <LayersIcon className="size-4" aria-hidden="true" />
              </EmptyMedia>
              <EmptyTitle className="text-xs">
                {t("rules.hardRulesEmptyTitle")}
              </EmptyTitle>
              <EmptyDescription className="text-xs">
                {t("rules.hardRulesEmptyDescription")}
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
                          {getMatchTypeLabel(rule.matchType)}
                        </Badge>
                        <code className="max-w-full truncate rounded bg-muted px-1.5 py-0.5 font-mono text-xs text-foreground">
                          {rule.matchValue}
                        </code>
                        {!rule.enabled && (
                          <Badge
                            variant="secondary"
                            className="h-5 rounded-sm px-1.5 text-[10px] text-muted-foreground"
                          >
                            {t("rules.disabledBadge")}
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
                          {getLocalizedCategoryName(
                            category?.id ?? rule.targetCategoryId,
                            category?.name,
                          )}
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
                            {t("rules.followCategoryDefault")}
                          </Badge>
                        )}

                        <Badge
                          variant="secondary"
                          className="h-4.5 rounded-sm px-1.5 text-[10px]"
                        >
                          {getSourceLabel(rule.source)}
                        </Badge>
                      </div>

                      <div className="flex flex-wrap items-center gap-3 text-[11px] text-muted-foreground tabular-nums">
                        <span>{t("rules.hitCount", { count: rule.hitCount })}</span>
                        <span>
                          {t("rules.createdAt", {
                            time: formatDateTimeLabel(rule.createdAt),
                          })}
                        </span>
                      </div>
                    </div>

                    <AnimatedIconButton
                      type="button"
                      variant="outline"
                      size="xs"
                      disabled={isDeleting || deletingArtifactId !== null}
                      onClick={() => void handleDeleteRule(rule)}
                      aria-label={t("rules.revokeRuleAria", {
                        value: rule.matchValue,
                      })}
                      className="h-7 shrink-0 gap-1 border-destructive/30 px-2 text-xs text-destructive hover:bg-destructive/10 hover:text-destructive"
                      renderIcon={(iconProps) =>
                        isDeleting ? (
                          <Loader2Icon className="size-3 animate-spin" aria-hidden="true" />
                        ) : (
                          <Trash2Icon size={12} className="size-3" {...iconProps} />
                        )
                      }
                    >
                      {t("rules.revokeButton")}
                    </AnimatedIconButton>
                  </div>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      <Separator />

      {/* AI Semantic Correction Memories */}
      <section aria-label={t("rules.memoriesTitle")} className="space-y-3">
        <div className="flex items-center gap-2">
          <BrainCircuitIcon
            className="size-4 text-muted-foreground"
            aria-hidden="true"
          />
          <h3 className="text-sm font-semibold text-foreground">
            {t("rules.memoriesTitle")}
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
              <EmptyTitle className="text-xs">
                {t("rules.memoriesEmptyTitle")}
              </EmptyTitle>
              <EmptyDescription className="text-xs">
                {t("rules.memoriesEmptyDescription")}
              </EmptyDescription>
            </EmptyHeader>
          </Empty>
        ) : (
          <ul className="space-y-2.5">
            {correctionMemories.map((memory) => {
              const originalCat = memory.originalCategoryId
                ? categoriesById.get(memory.originalCategoryId)
                : undefined;
              const originalCategoryLabel = memory.originalCategoryId
                ? getLocalizedCategoryName(
                    originalCat?.id ?? memory.originalCategoryId,
                    originalCat?.name,
                  )
                : t("rules.uncategorized");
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
                          {getLocalizedCategoryName(
                            correctedCat?.id ?? memory.correctedCategoryId,
                            correctedCat?.name,
                          )}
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
                            {t("rules.followCategoryDefault")}
                          </Badge>
                        )}
                      </div>

                      {memory.userNote && memory.userNote.trim().length > 0 && (
                        <p className="rounded-md bg-muted/50 px-2.5 py-1.5 text-xs leading-relaxed text-muted-foreground">
                          「{memory.userNote}」
                        </p>
                      )}
                    </div>

                    <AnimatedIconButton
                      type="button"
                      variant="outline"
                      size="xs"
                      disabled={isDeleting || deletingArtifactId !== null}
                      onClick={() => void handleDeleteMemory(memory)}
                      aria-label={t("rules.revokeMemoryAria", {
                        pattern: memory.subjectPattern,
                      })}
                      className="h-7 shrink-0 gap-1 border-destructive/30 px-2 text-xs text-destructive hover:bg-destructive/10 hover:text-destructive"
                      renderIcon={(iconProps) =>
                        isDeleting ? (
                          <Loader2Icon className="size-3 animate-spin" aria-hidden="true" />
                        ) : (
                          <Trash2Icon size={12} className="size-3" {...iconProps} />
                        )
                      }
                    >
                      {t("rules.revokeButton")}
                    </AnimatedIconButton>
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
              {t("rules.scheduleTitle")}
            </CardTitle>
            <span className="text-xs font-medium tabular-nums text-foreground">
              {t("rules.nextSchedule", {
                time: formatScheduleLabel(daemonStatus?.nextDistillationAt ?? null),
              })}
            </span>
          </div>
          <CardDescription className="text-[11px]">
            {t("rules.scheduleDescription")}
          </CardDescription>
        </CardHeader>
        <CardContent className="px-4 py-0" />
      </Card>

      {/* Recent Audit Logs & One-Click Undo */}
      <RecentAuditLogsCard />
    </div>
  );
}
