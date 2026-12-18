import { useMemo, useRef, useState } from "react";
import {
  PencilIcon,
  SaveIcon,
  SparklesIcon,
} from "@animateicons/react/lucide";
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
  SparklesIcon as StaticSparklesIcon,
  UserCheckIcon,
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
  useUpdateUserProfilePrompt,
} from "@/services/queries/analytics";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import type {
  DistillationRunSummary,
  DistillationTier,
  RollbackDistillationRunResult,
} from "@/services/transport";
import { DistillationRollbackDialog } from "./distillation-rollback-dialog";
import {
  LexicalPromptEditor,
  type LexicalPromptEditorHandle,
} from "./lexical-prompt-editor";
import { estimateProfileTokens } from "@/components/workbench/lexical/editor-theme";

type WindowOptionDays = 7 | 30 | 90;

const WINDOW_OPTION_DAYS: readonly WindowOptionDays[] = [7, 30, 90];

const DISTILL_TRIGGER_TIERS: readonly DistillationTier[] = [
  "daily",
  "weekly",
  "monthly",
];

const MAX_PROFILE_TOKENS = 500;
const MAX_PROFILE_CHARS = 4_000;

function computeSharePercent(part: number, total: number): number {
  if (!Number.isFinite(part) || !Number.isFinite(total) || total <= 0 || part <= 0) {
    return 0;
  }
  return Math.min(100, Math.round((part / total) * 1000) / 10);
}

export function AnalyticsDistillationPanel() {
  const { t, i18n } = useTranslation("settings");
  const [windowDays, setWindowDays] = useState<WindowOptionDays>(30);

  const getWindowLabel = (days: WindowOptionDays) => {
    switch (days) {
      case 7:
        return t("analytics.windows.days7");
      case 30:
        return t("analytics.windows.days30");
      case 90:
        return t("analytics.windows.days90");
    }
  };

  const getTriggerLabel = (tier: DistillationTier) => {
    switch (tier) {
      case "daily":
        return t("analytics.triggers.daily");
      case "weekly":
        return t("analytics.triggers.weekly");
      case "monthly":
        return t("analytics.triggers.monthly");
    }
  };

  const getTierLabel = (tier: string) => {
    switch (tier) {
      case "daily":
        return t("analytics.tiers.daily");
      case "weekly":
        return t("analytics.tiers.weekly");
      case "monthly":
        return t("analytics.tiers.monthly");
      default:
        return tier;
    }
  };

  const getStatusLabel = (status: string) => {
    switch (status) {
      case "running":
        return t("analytics.statuses.running");
      case "completed":
        return t("analytics.statuses.completed");
      case "failed":
        return t("analytics.statuses.failed");
      default:
        return status;
    }
  };
  const [runningTier, setRunningTier] = useState<DistillationTier | null>(null);
  const [rollbackTarget, setRollbackTarget] =
    useState<DistillationRunSummary | null>(null);
  const [lastRollbackSummary, setLastRollbackSummary] = useState<{
    runId: string;
    result: RollbackDistillationRunResult;
  } | null>(null);
  const [triggerError, setTriggerError] = useState<string | null>(null);
  const [isEditingProfile, setIsEditingProfile] = useState(false);
  const [draftMarkdown, setDraftMarkdown] = useState("");
  const [editSessionKey, setEditSessionKey] = useState(0);
  const [saveProfileError, setSaveProfileError] = useState<string | null>(null);
  const promptEditorRef = useRef<LexicalPromptEditorHandle | null>(null);

  const statsQuery = useAnalysisStats(windowDays);
  const runsQuery = useDistillationRuns(20);
  const runDistillationMutation = useRunDistillation();
  const updateProfileMutation = useUpdateUserProfilePrompt();
  const inFlightRef = useRef(false);

  const liveDraftTokens = useMemo(
    () => estimateProfileTokens(draftMarkdown.trim()),
    [draftMarkdown],
  );
  const isOverCharLimit = draftMarkdown.trim().length > MAX_PROFILE_CHARS;

  const handleRunDistillation = async (tier: DistillationTier) => {
    if (runDistillationMutation.isPending || runningTier !== null || inFlightRef.current) {
      return;
    }
    inFlightRef.current = true;
    setRunningTier(tier);
    setTriggerError(null);
    const tierLabel = getTierLabel(tier);
    const locale = i18n.resolvedLanguage ?? i18n.language;
    try {
      const run = await runDistillationMutation.mutateAsync({ tier, locale });
      toast.add({
        type: "success",
        title: t("analytics.toastTierCompleted", { tier: tierLabel }),
        description: run.summary,
      });
    } catch (error) {
      setTriggerError(
        sanitizeCredentialError(
          error,
          undefined,
          t("analytics.triggerErrorFallback", { tier: tierLabel }),
        ),
      );
    } finally {
      inFlightRef.current = false;
      setRunningTier(null);
    }
  };

  const handleOpenProfileEditor = (initialText: string) => {
    setDraftMarkdown(initialText);
    setSaveProfileError(null);
    setEditSessionKey((prev) => prev + 1);
    setIsEditingProfile(true);
  };

  const handleCancelProfileEdit = () => {
    setIsEditingProfile(false);
    setSaveProfileError(null);
    setDraftMarkdown("");
  };

  const handleSaveProfile = async () => {
    if (updateProfileMutation.isPending) {
      return;
    }
    const latestMarkdown =
      promptEditorRef.current?.getMarkdown() ?? draftMarkdown;
    const trimmed = latestMarkdown.trim();
    if (trimmed.length > MAX_PROFILE_CHARS) {
      setSaveProfileError(
        t("analytics.profileOverCharError", { limit: MAX_PROFILE_CHARS }),
      );
      return;
    }

    setSaveProfileError(null);
    try {
      const result = await updateProfileMutation.mutateAsync({
        promptText: trimmed,
      });
      setIsEditingProfile(false);
      setDraftMarkdown("");
      toast.add({
        type: "success",
        title: t("analytics.profileSaveSuccessTitle"),
        description: result.activeProfile
          ? t("analytics.profileSaveSuccessDescription", {
              version: result.activeProfile.version,
            })
          : t("analytics.profileClearedSuccessDescription"),
      });
    } catch (error) {
      setSaveProfileError(
        sanitizeCredentialError(
          error,
          undefined,
          t("queryErrors.userProfileUpdateFailed"),
        ),
      );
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
      <section aria-label={t("analytics.ledgerTitle")} className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <BarChart3Icon
              className="size-4 text-muted-foreground"
              aria-hidden="true"
            />
            <h3 className="text-sm font-semibold text-foreground">
              {t("analytics.ledgerTitle")}
            </h3>
          </div>

          <div
            role="radiogroup"
            aria-label={t("analytics.windowAriaLabel")}
            onKeyDown={(event) => {
              handleRadioGroupKeyDown(
                event,
                WINDOW_OPTION_DAYS,
                WINDOW_OPTION_DAYS.indexOf(windowDays),
                setWindowDays,
              );
            }}
            className="inline-flex items-center rounded-lg border border-border bg-muted/40 p-0.5"
          >
            {WINDOW_OPTION_DAYS.map((days) => {
              const isSelected = windowDays === days;
              return (
                <button
                  key={days}
                  type="button"
                  role="radio"
                  aria-checked={isSelected}
                  tabIndex={isSelected ? 0 : -1}
                  onClick={() => setWindowDays(days)}
                  className={cn(
                    "rounded-md px-2.5 py-1 text-xs transition-colors focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:outline-none",
                    isSelected
                      ? "bg-background font-medium text-foreground shadow-xs"
                      : "text-muted-foreground hover:text-foreground",
                  )}
                >
                  {getWindowLabel(days)}
                </button>
              );
            })}
          </div>
        </div>

        {statsQuery.isLoading ? (
          <div
            className="space-y-3"
            role="status"
            aria-label={t("analytics.statsLoadingLabel")}
          >
            <Skeleton className="h-24 w-full rounded-xl" />
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
              <Skeleton className="h-20 rounded-xl" />
              <Skeleton className="h-20 rounded-xl" />
            </div>
          </div>
        ) : statsQuery.error || !stats ? (
          <Alert variant="destructive">
            <AlertTitle>{t("analytics.statsErrorTitle")}</AlertTitle>
            <AlertDescription className="mt-1 space-y-2">
              <p>
                {sanitizeCredentialError(
                  statsQuery.error,
                  undefined,
                  t("analytics.statsErrorFallback"),
                )}
              </p>
              <Button
                type="button"
                variant="outline"
                size="xs"
                onClick={() => void statsQuery.refetch()}
              >
                <RefreshCwIcon className="size-3" aria-hidden="true" />
                {t("common.reload")}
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
                    {t("analytics.l0HitRateWindow", { days: stats.windowDays })}
                  </CardTitle>
                  <span className="text-sm font-semibold tabular-nums text-foreground">
                    {formatHitRate(stats.l0HitRate)}
                  </span>
                </div>
                <Progress
                  value={hitRateToPercent(stats.l0HitRate)}
                  aria-label={t("analytics.l0HitRateAria")}
                  className="gap-1"
                />
              </CardHeader>

              <CardContent className="space-y-2.5 px-4 py-0 text-xs">
                <div
                  aria-label={t("analytics.layeredShareAria")}
                  className="flex h-2.5 w-full overflow-hidden rounded-full bg-muted"
                >
                  {l0Share > 0 && (
                    <div
                      title={t("analytics.l0ShareTooltip", { share: l0Share })}
                      className="h-full bg-emerald-500"
                      style={{ width: `${l0Share}%` }}
                    />
                  )}
                  {l1Share > 0 && (
                    <div
                      title={t("analytics.l1ShareTooltip", { share: l1Share })}
                      className="h-full bg-sky-500"
                      style={{ width: `${l1Share}%` }}
                    />
                  )}
                  {l2Share > 0 && (
                    <div
                      title={t("analytics.l2ShareTooltip", { share: l2Share })}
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
                      {t("analytics.l0Label")}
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
                      {t("analytics.l1Label")}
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
                      {t("analytics.l2Label")}
                    </span>
                    <span className="font-medium tabular-nums text-foreground">
                      {formatTokenCount(stats.l2LlmCalls)} ({l2Share}%)
                    </span>
                  </div>
                </div>
              </CardContent>
            </Card>

            {/* Token Consumption, Savings & Telemetry Metrics */}
            <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-3">
              <Card className="gap-1.5 py-3.5 shadow-none">
                <CardHeader className="px-4 py-0">
                  <CardTitle className="flex items-center gap-1.5 text-xs font-medium text-muted-foreground">
                    <CoinsIcon className="size-3.5" aria-hidden="true" />
                    {t("analytics.tokensConsumedTitle")}
                  </CardTitle>
                </CardHeader>
                <CardContent className="space-y-1 px-4 py-0">
                  <p className="text-xl font-semibold tabular-nums text-foreground">
                    {formatTokenCount(
                      stats.totalPromptTokens + stats.totalCompletionTokens,
                    )}
                  </p>
                  <p className="text-[11px] tabular-nums text-muted-foreground">
                    {t("analytics.tokenBreakdown", {
                      prompt: formatTokenCount(stats.totalPromptTokens),
                      completion: formatTokenCount(stats.totalCompletionTokens),
                    })}
                  </p>
                </CardContent>
              </Card>

              <Card className="gap-1.5 py-3.5 shadow-none">
                <CardHeader className="px-4 py-0">
                  <CardTitle className="flex items-center gap-1.5 text-xs font-medium text-muted-foreground">
                    <CoinsIcon className="size-3.5" aria-hidden="true" />
                    {t("analytics.tokensSavedTitle")}
                  </CardTitle>
                </CardHeader>
                <CardContent className="space-y-1 px-4 py-0">
                  <p className="text-xl font-semibold tabular-nums text-foreground">
                    {formatTokenCount(stats.estimatedTokensSaved)}
                  </p>
                  <p className="text-[11px] tabular-nums text-muted-foreground">
                    {t("analytics.tokensSavedSubtitle", {
                      hits: formatTokenCount(stats.l0RuleHits),
                    })}
                  </p>
                </CardContent>
              </Card>

              <Card className="gap-1.5 py-3.5 shadow-none">
                <CardHeader className="px-4 py-0">
                  <CardTitle className="flex items-center gap-1.5 text-xs font-medium text-muted-foreground">
                    <ActivityIcon className="size-3.5" aria-hidden="true" />
                    {t("analytics.throughputTitle")}
                  </CardTitle>
                </CardHeader>
                <CardContent className="space-y-1 px-4 py-0">
                  <p className="text-xl font-semibold tabular-nums text-foreground">
                    {t("analytics.throughputValue", {
                      analyzed: formatTokenCount(stats.totalAnalyzed),
                      latency: formatLatencyMs(stats.avgLatencyMs),
                    })}
                  </p>
                  <p className="text-[11px] tabular-nums text-muted-foreground">
                    {t("analytics.feedbackBreakdown", {
                      marks: formatTokenCount(stats.userMarks),
                      corrected: formatTokenCount(stats.correctedCount),
                    })}
                  </p>
                </CardContent>
              </Card>
            </div>
          </div>
        )}
      </section>

      <Separator />

      {/* 2. Active Monthly User Profile Prompt */}
      <section aria-label={t("analytics.profileTitle")} className="space-y-3">
        <div className="flex items-center gap-2">
          <UserCheckIcon
            className="size-4 text-muted-foreground"
            aria-hidden="true"
          />
          <h3 className="text-sm font-semibold text-foreground">
            {t("analytics.profileTitle")}
          </h3>
        </div>

        {runsQuery.isLoading ? (
          <Skeleton className="h-28 w-full rounded-xl" />
        ) : runsQuery.error ? (
          <Alert variant="destructive">
            <AlertTitle>{t("analytics.profileErrorTitle")}</AlertTitle>
            <AlertDescription className="text-xs">
              {sanitizeCredentialError(
                runsQuery.error,
                undefined,
                t("analytics.profileErrorFallback"),
              )}
            </AlertDescription>
          </Alert>
        ) : !activeProfile && !isEditingProfile ? (
          <Empty className="rounded-xl border border-dashed border-border py-7">
            <EmptyHeader>
              <EmptyMedia variant="icon">
                <StaticSparklesIcon className="size-4" aria-hidden="true" />
              </EmptyMedia>
              <EmptyTitle className="text-xs">
                {t("analytics.profileEmptyTitle")}
              </EmptyTitle>
              <EmptyDescription className="text-xs">
                {t("analytics.profileEmptyDescription")}
              </EmptyDescription>
            </EmptyHeader>
            <EmptyContent className="flex flex-wrap items-center justify-center gap-2">
              <AnimatedIconButton
                type="button"
                variant="outline"
                size="xs"
                disabled={
                  runDistillationMutation.isPending || runningTier !== null
                }
                onClick={() => void handleRunDistillation("monthly")}
                className="gap-1.5 text-xs"
                renderIcon={(iconProps) =>
                  runningTier === "monthly" ? (
                    <Loader2Icon
                      className="size-3 animate-spin"
                      aria-hidden="true"
                    />
                  ) : (
                    <SparklesIcon size={12} className="size-3" {...iconProps} />
                  )
                }
              >
                {t("analytics.triggers.monthly")}
              </AnimatedIconButton>
              <AnimatedIconButton
                type="button"
                variant="default"
                size="xs"
                disabled={
                  runDistillationMutation.isPending || runningTier !== null
                }
                onClick={() => handleOpenProfileEditor("")}
                className="gap-1.5 text-xs"
                renderIcon={(iconProps) => (
                  <PencilIcon size={12} className="size-3" {...iconProps} />
                )}
              >
                {t("analytics.profileCreateManualButton")}
              </AnimatedIconButton>
            </EmptyContent>
          </Empty>
        ) : (
          <Card className="gap-2.5 py-3.5 shadow-none">
            <CardHeader className="gap-1.5 px-4 py-0">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex flex-wrap items-center gap-1.5">
                  {activeProfile && (
                    <Badge
                      variant="secondary"
                      className="h-5 rounded-sm px-1.5 text-[11px]"
                    >
                      v{activeProfile.version}
                    </Badge>
                  )}
                  <Badge
                    variant="outline"
                    className={cn(
                      "h-5 rounded-sm px-1.5 text-[10px] tabular-nums",
                      (isEditingProfile
                        ? liveDraftTokens
                        : (activeProfile?.tokenCount ?? 0)) <= MAX_PROFILE_TOKENS
                        ? "border-emerald-500/30 bg-emerald-500/10 text-emerald-800 dark:text-emerald-200"
                        : "border-destructive/40 bg-destructive/10 text-destructive",
                    )}
                  >
                    {isEditingProfile
                      ? liveDraftTokens
                      : (activeProfile?.tokenCount ?? 0)}{" "}
                    / {MAX_PROFILE_TOKENS} Token{" "}
                    {(isEditingProfile
                      ? liveDraftTokens
                      : (activeProfile?.tokenCount ?? 0)) <= MAX_PROFILE_TOKENS
                      ? t("analytics.profileCompliant")
                      : t("analytics.profileExceeded")}
                  </Badge>
                  {activeProfile && (
                    <Badge
                      variant="outline"
                      className="h-5 rounded-sm px-1.5 text-[10px]"
                    >
                      {activeProfile.sourceRunId
                        ? t("analytics.profileDistilledBadge")
                        : t("analytics.profileManualBadge")}
                    </Badge>
                  )}
                </div>
                <div className="flex flex-wrap items-center gap-2">
                  {activeProfile && (
                    <span className="text-[11px] tabular-nums text-muted-foreground">
                      {t("analytics.profileUpdatedAt", {
                        time: formatDateTimeLabel(activeProfile.createdAt),
                      })}
                    </span>
                  )}
                  {!isEditingProfile && activeProfile && (
                    <AnimatedIconButton
                      type="button"
                      variant="outline"
                      size="xs"
                      disabled={
                        runDistillationMutation.isPending ||
                        runningTier !== null
                      }
                      onClick={() =>
                        handleOpenProfileEditor(activeProfile.promptText)
                      }
                      className="h-6.5 gap-1 px-2 text-[11px]"
                      renderIcon={(iconProps) => (
                        <PencilIcon size={12} className="size-3" {...iconProps} />
                      )}
                    >
                      {t("analytics.profileEditButton")}
                    </AnimatedIconButton>
                  )}
                </div>
              </div>
              <CardDescription className="space-y-0.5 text-[11px]">
                {activeProfile && (
                  <div>
                    {t("analytics.profileSourceRun")}
                    <code className="rounded bg-muted px-1 py-0.5 font-mono text-[10px] text-foreground">
                      {activeProfile.sourceRunId ??
                        t("analytics.profileManualInit")}
                    </code>
                  </div>
                )}
                <p className="text-[11px] text-muted-foreground">
                  {t("analytics.profilePriorityNote")}
                </p>
              </CardDescription>
            </CardHeader>
            <CardContent className="space-y-3 px-4 py-0">
              {isEditingProfile ? (
                <>
                  {saveProfileError && (
                    <Alert variant="destructive" className="py-2">
                      <AlertTriangleIcon className="size-4" aria-hidden="true" />
                      <AlertTitle className="text-xs font-semibold">
                        {t("analytics.profileSaveErrorTitle")}
                      </AlertTitle>
                      <AlertDescription className="text-xs">
                        {saveProfileError}
                      </AlertDescription>
                    </Alert>
                  )}

                  <LexicalPromptEditor
                    key={editSessionKey}
                    editorKey={editSessionKey}
                    editorRef={promptEditorRef}
                    initialMarkdown={draftMarkdown}
                    ariaLabel={t("analytics.profileEditorLabel")}
                    autoFocus
                    placeholder={t("analytics.profileEditorPlaceholder")}
                    disabled={updateProfileMutation.isPending}
                    onChange={(nextMd) => {
                      setDraftMarkdown(nextMd);
                      if (saveProfileError) {
                        setSaveProfileError(null);
                      }
                    }}
                    onSubmitShortcut={() => void handleSaveProfile()}
                  />

                  {liveDraftTokens > MAX_PROFILE_TOKENS && !isOverCharLimit && (
                    <p className="flex items-center gap-1.5 text-[11px] text-amber-700 dark:text-amber-300">
                      <AlertTriangleIcon
                        className="size-3.5 shrink-0"
                        aria-hidden="true"
                      />
                      <span>
                        {t("analytics.profileOverTokenWarning", {
                          tokens: liveDraftTokens,
                          limit: MAX_PROFILE_TOKENS,
                        })}
                      </span>
                    </p>
                  )}

                  {isOverCharLimit && (
                    <p className="text-[11px] text-destructive">
                      {t("analytics.profileOverCharError", {
                        limit: MAX_PROFILE_CHARS,
                      })}
                    </p>
                  )}

                  <div className="flex flex-wrap items-center justify-end gap-2">
                    <Button
                      type="button"
                      variant="ghost"
                      size="xs"
                      disabled={updateProfileMutation.isPending}
                      onClick={handleCancelProfileEdit}
                      className="h-7 px-2.5 text-xs"
                    >
                      {t("analytics.profileCancelButton")}
                    </Button>
                    <AnimatedIconButton
                      type="button"
                      size="xs"
                      disabled={
                        updateProfileMutation.isPending || isOverCharLimit
                      }
                      onClick={() => void handleSaveProfile()}
                      className="h-7 gap-1 px-2.5 text-xs"
                      renderIcon={(iconProps) =>
                        updateProfileMutation.isPending ? (
                          <Loader2Icon
                            className="size-3 animate-spin"
                            aria-hidden="true"
                          />
                        ) : (
                          <SaveIcon size={12} className="size-3" {...iconProps} />
                        )
                      }
                    >
                      {updateProfileMutation.isPending
                        ? t("analytics.profileSavingButton")
                        : t("analytics.profileSaveButton")}
                    </AnimatedIconButton>
                  </div>
                </>
              ) : (
                <pre className="whitespace-pre-wrap break-words rounded-lg border border-border/70 bg-muted/30 p-3 font-sans text-xs leading-relaxed text-foreground">
                  {activeProfile?.promptText ?? ""}
                </pre>
              )}
            </CardContent>
          </Card>
        )}
      </section>

      <Separator />

      {/* 3. Distillation Runs Review & One-Click Rollback */}
      <section aria-label={t("analytics.runsSectionAria")} className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <HistoryIcon
              className="size-4 text-muted-foreground"
              aria-hidden="true"
            />
            <h3 className="text-sm font-semibold text-foreground">
              {t("analytics.runsTitle")}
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
            {t("common.refresh")}
          </Button>
        </div>

        {/* Manual Trigger Buttons */}
        <div className="flex flex-wrap items-center gap-1.5">
          {DISTILL_TRIGGER_TIERS.map((tier) => {
            const isThisRunning = runningTier === tier;
            return (
              <AnimatedIconButton
                key={tier}
                type="button"
                variant="outline"
                size="xs"
                disabled={
                  runDistillationMutation.isPending || runningTier !== null
                }
                onClick={() => void handleRunDistillation(tier)}
                className="h-7.5 gap-1.5 px-2.5 text-xs"
                renderIcon={(iconProps) =>
                  isThisRunning ? (
                    <Loader2Icon
                      className="size-3 animate-spin"
                      aria-hidden="true"
                    />
                  ) : (
                    <SparklesIcon size={12} className="size-3" {...iconProps} />
                  )
                }
              >
                <span>
                  {isThisRunning ? t("analytics.runningButton") : getTriggerLabel(tier)}
                </span>
              </AnimatedIconButton>
            );
          })}
        </div>

        {triggerError && (
          <Alert variant="destructive" className="py-2.5">
            <AlertTriangleIcon className="size-4" aria-hidden="true" />
            <AlertTitle className="text-xs font-semibold">
              {t("analytics.triggerErrorTitle")}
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
              {t("analytics.rollbackSuccessTitle", {
                runId: lastRollbackSummary.runId,
              })}
            </AlertTitle>
            <AlertDescription className="text-xs text-emerald-900/90 dark:text-emerald-100/90">
              {t("analytics.rollbackSuccessDescription", {
                count: lastRollbackSummary.result.restoredRulesCount,
                profileNote:
                  lastRollbackSummary.result.restoredProfileVersion !== null
                    ? t("analytics.rollbackProfileNote", {
                        version: lastRollbackSummary.result.restoredProfileVersion,
                      })
                    : "",
              })}
            </AlertDescription>
          </Alert>
        )}

        {runsQuery.isLoading ? (
          <div
            className="space-y-2.5"
            role="status"
            aria-label={t("analytics.runsLoadingLabel")}
          >
            <Skeleton className="h-24 w-full rounded-xl" />
            <Skeleton className="h-24 w-full rounded-xl" />
          </div>
        ) : runsQuery.error ? (
          <Alert variant="destructive">
            <AlertTitle>{t("analytics.runsErrorTitle")}</AlertTitle>
            <AlertDescription className="mt-1 space-y-2">
              <p>
                {sanitizeCredentialError(
                  runsQuery.error,
                  undefined,
                  t("analytics.runsErrorFallback"),
                )}
              </p>
              <Button
                type="button"
                variant="outline"
                size="xs"
                onClick={() => void runsQuery.refetch()}
              >
                <RefreshCwIcon className="size-3" aria-hidden="true" />
                {t("common.reload")}
              </Button>
            </AlertDescription>
          </Alert>
        ) : runs.length === 0 ? (
          <Empty className="rounded-xl border border-dashed border-border py-8">
            <EmptyHeader>
              <EmptyMedia variant="icon">
                <HistoryIcon className="size-4" aria-hidden="true" />
              </EmptyMedia>
              <EmptyTitle className="text-xs">
                {t("analytics.runsEmptyTitle")}
              </EmptyTitle>
              <EmptyDescription className="text-xs">
                {t("analytics.runsEmptyDescription")}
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
                          {getTierLabel(run.tier)}
                        </Badge>
                        <Badge
                          variant="outline"
                          className={cn(
                            "h-5 rounded-sm px-1.5 text-[10px]",
                            statusMeta.badgeClass,
                          )}
                        >
                          {getStatusLabel(run.status)}
                        </Badge>
                        <code className="rounded bg-muted px-1.5 py-0.5 font-mono text-[10px] text-foreground">
                          {run.id}
                        </code>
                        {run.rolledBackAt && (
                          <Badge
                            variant="secondary"
                            className="h-5 rounded-sm px-1.5 text-[10px] text-muted-foreground"
                          >
                            {t("analytics.rolledBackBadge", {
                              time: formatDateTimeLabel(run.rolledBackAt),
                            })}
                          </Badge>
                        )}
                      </div>

                      <p className="text-xs leading-relaxed text-foreground">
                        {run.summary}
                      </p>

                      <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] tabular-nums text-muted-foreground">
                        <span>
                          {t("analytics.runAnalyzed", { count: run.recordsAnalyzed })}
                        </span>
                        <span>
                          {t("analytics.runRulesCreated", {
                            count: run.rulesCreated,
                          })}
                        </span>
                        <span>
                          {t("analytics.runRulesDisabled", {
                            count: run.rulesDisabled,
                          })}
                        </span>
                        <span>
                          {t("analytics.runProposalsQueued", {
                            count: run.proposalsQueued,
                          })}
                        </span>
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
                        aria-label={t("analytics.rollbackAria", { id: run.id })}
                        className="h-7 shrink-0 gap-1 border-amber-500/35 px-2 text-xs text-amber-900 hover:bg-amber-500/10 dark:text-amber-200"
                      >
                        <RotateCcwIcon className="size-3" aria-hidden="true" />
                        {t("analytics.rollbackButton")}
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
