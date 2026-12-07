import { useId, useState, type FormEvent, type KeyboardEvent } from "react";
import {
  CalendarClockIcon,
  Loader2Icon,
  PlusIcon,
  RefreshCwIcon,
  RotateCcwIcon,
  ShieldCheckIcon,
  XIcon,
} from "lucide-react";
import { useTranslation } from "react-i18next";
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
import { Input } from "@/components/ui/input";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import { Switch } from "@/components/ui/switch";
import { toast } from "@/components/ui/toast";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import {
  useApprovalPolicy,
  useSaveApprovalPolicy,
} from "@/services/queries/cleanup";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import type {
  ApprovalPolicy,
  SaveApprovalPolicyInput,
} from "@/services/transport";

const MAX_REVIEW_WINDOWS = 8;
const MIN_THRESHOLD = 0;
const MAX_THRESHOLD = 100;
const MIN_COOLDOWN_MINUTES = 1;
const MAX_COOLDOWN_MINUTES = 1440;
const MIN_RETENTION_HOURS = 1;
const MAX_RETENTION_HOURS = 720;
const TIME_24H_REGEX = /^([01]\d|2[0-3]):([0-5]\d)$/;

interface ApprovalPolicyDraft {
  reviewWindows: string[];
  batchThreshold: string;
  thresholdCooldownMinutes: string;
  allowUrgentInteractive: boolean;
  urgentCooldownMinutes: string;
  retentionHours: string;
}

function toDraft(policy: ApprovalPolicy): ApprovalPolicyDraft {
  return {
    reviewWindows: [...policy.reviewWindows],
    batchThreshold: String(policy.batchThreshold),
    thresholdCooldownMinutes: String(
      Math.max(MIN_COOLDOWN_MINUTES, Math.round(policy.thresholdCooldownSecs / 60)),
    ),
    allowUrgentInteractive: policy.allowUrgentInteractive,
    urgentCooldownMinutes: String(
      Math.max(MIN_COOLDOWN_MINUTES, Math.round(policy.urgentCooldownSecs / 60)),
    ),
    retentionHours: String(
      Math.max(MIN_RETENTION_HOURS, Math.round(policy.proposalTtlSecs / 3600)),
    ),
  };
}

function areDraftsEqual(a: ApprovalPolicyDraft, b: ApprovalPolicyDraft): boolean {
  return (
    a.allowUrgentInteractive === b.allowUrgentInteractive &&
    a.batchThreshold.trim() === b.batchThreshold.trim() &&
    a.thresholdCooldownMinutes.trim() === b.thresholdCooldownMinutes.trim() &&
    a.urgentCooldownMinutes.trim() === b.urgentCooldownMinutes.trim() &&
    a.retentionHours.trim() === b.retentionHours.trim() &&
    a.reviewWindows.length === b.reviewWindows.length &&
    a.reviewWindows.every((win, idx) => win === b.reviewWindows[idx])
  );
}

function parseBoundedInt(raw: string, min: number, max: number): number | null {
  const trimmed = raw.trim();
  if (!/^\d+$/.test(trimmed)) {
    return null;
  }
  const value = Number.parseInt(trimmed, 10);
  if (!Number.isSafeInteger(value) || value < min || value > max) {
    return null;
  }
  return value;
}

export function ApprovalPolicyCard() {
  const { t } = useTranslation("settings");
  const baseId = useId();
  const policyQuery = useApprovalPolicy();
  const saveMutation = useSaveApprovalPolicy();

  const [draft, setDraft] = useState<ApprovalPolicyDraft | null>(null);
  const [newWindow, setNewWindow] = useState("");
  const [windowError, setWindowError] = useState<string | null>(null);
  const [thresholdError, setThresholdError] = useState<string | null>(null);
  const [thresholdCooldownError, setThresholdCooldownError] = useState<string | null>(
    null,
  );
  const [urgentCooldownError, setUrgentCooldownError] = useState<string | null>(null);
  const [retentionError, setRetentionError] = useState<string | null>(null);
  const [saveError, setSaveError] = useState<string | null>(null);

  const serverDraft = policyQuery.data ? toDraft(policyQuery.data) : null;
  const activeDraft = draft ?? serverDraft;
  const isDirty = Boolean(
    serverDraft && activeDraft && !areDraftsEqual(activeDraft, serverDraft),
  );

  const updateDraft = (
    updater: (prev: ApprovalPolicyDraft) => ApprovalPolicyDraft,
  ) => {
    if (!activeDraft) {
      return;
    }
    setSaveError(null);
    setDraft(updater(activeDraft));
  };

  const handleReset = () => {
    setDraft(null);
    setNewWindow("");
    setWindowError(null);
    setThresholdError(null);
    setThresholdCooldownError(null);
    setUrgentCooldownError(null);
    setRetentionError(null);
    setSaveError(null);
  };

  const handleAddWindow = () => {
    if (!activeDraft) {
      return;
    }
    const candidate = newWindow.trim();
    if (!TIME_24H_REGEX.test(candidate)) {
      setWindowError(t("notifications.approvalPolicy.windowFormatError"));
      return;
    }
    if (activeDraft.reviewWindows.includes(candidate)) {
      setNewWindow("");
      setWindowError(null);
      return;
    }
    if (activeDraft.reviewWindows.length >= MAX_REVIEW_WINDOWS) {
      setWindowError(
        t("notifications.approvalPolicy.windowLimitError", {
          max: MAX_REVIEW_WINDOWS,
        }),
      );
      return;
    }
    const nextWindows = [...activeDraft.reviewWindows, candidate].sort();
    setNewWindow("");
    setWindowError(null);
    updateDraft((prev) => ({
      ...prev,
      reviewWindows: nextWindows,
    }));
  };

  const handleWindowKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Enter") {
      event.preventDefault();
      handleAddWindow();
    }
  };

  const handleRemoveWindow = (target: string) => {
    setWindowError(null);
    updateDraft((prev) => ({
      ...prev,
      reviewWindows: prev.reviewWindows.filter((item) => item !== target),
    }));
  };

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!activeDraft) {
      return;
    }
    const batchThreshold = parseBoundedInt(
      activeDraft.batchThreshold,
      MIN_THRESHOLD,
      MAX_THRESHOLD,
    );
    const thresholdCooldownMins = parseBoundedInt(
      activeDraft.thresholdCooldownMinutes,
      MIN_COOLDOWN_MINUTES,
      MAX_COOLDOWN_MINUTES,
    );
    const urgentCooldownMins = parseBoundedInt(
      activeDraft.urgentCooldownMinutes,
      MIN_COOLDOWN_MINUTES,
      MAX_COOLDOWN_MINUTES,
    );
    const retentionHours = parseBoundedInt(
      activeDraft.retentionHours,
      MIN_RETENTION_HOURS,
      MAX_RETENTION_HOURS,
    );

    setThresholdError(
      batchThreshold === null
        ? t("notifications.approvalPolicy.thresholdError")
        : null,
    );
    setThresholdCooldownError(
      thresholdCooldownMins === null
        ? t("notifications.approvalPolicy.thresholdCooldownError")
        : null,
    );
    setUrgentCooldownError(
      urgentCooldownMins === null
        ? t("notifications.approvalPolicy.urgentCooldownError")
        : null,
    );
    setRetentionError(
      retentionHours === null
        ? t("notifications.approvalPolicy.retentionHoursError")
        : null,
    );

    if (
      batchThreshold === null ||
      thresholdCooldownMins === null ||
      urgentCooldownMins === null ||
      retentionHours === null
    ) {
      return;
    }

    const input: SaveApprovalPolicyInput = {
      reviewWindows: activeDraft.reviewWindows,
      batchThreshold,
      thresholdCooldownSecs: thresholdCooldownMins * 60,
      allowUrgentInteractive: activeDraft.allowUrgentInteractive,
      urgentCooldownSecs: urgentCooldownMins * 60,
      proposalTtlSecs: retentionHours * 3600,
    };

    try {
      await saveMutation.mutateAsync(input);
      setDraft(null);
      setWindowError(null);
      setSaveError(null);
      toast.add({
        type: "success",
        title: t("notifications.approvalPolicy.toastSavedTitle"),
        description: t("notifications.approvalPolicy.toastSavedDescription"),
      });
    } catch (error) {
      setSaveError(
        sanitizeCredentialError(
          error,
          undefined,
          t("notifications.approvalPolicy.saveErrorFallback"),
        ),
      );
    }
  };

  if (policyQuery.isLoading) {
    return (
      <Skeleton
        role="status"
        aria-label={t("notifications.approvalPolicy.loadingLabel")}
        className="h-56 w-full rounded-xl"
      />
    );
  }

  if (policyQuery.error || !activeDraft) {
    return (
      <Alert variant="destructive">
        <AlertTitle>{t("notifications.approvalPolicy.loadErrorTitle")}</AlertTitle>
        <AlertDescription className="mt-1 space-y-2">
          <p>
            {sanitizeCredentialError(
              policyQuery.error,
              undefined,
              t("notifications.approvalPolicy.loadErrorFallback"),
            )}
          </p>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => void policyQuery.refetch()}
          >
            <RefreshCwIcon className="size-3.5" aria-hidden="true" />
            {t("common.reload")}
          </Button>
        </AlertDescription>
      </Alert>
    );
  }

  const ids = {
    windowInput: `${baseId}-window-input`,
    windowErr: `${baseId}-window-err`,
    threshold: `${baseId}-threshold`,
    thresholdErr: `${baseId}-threshold-err`,
    thresholdCooldown: `${baseId}-threshold-cooldown`,
    thresholdCooldownErr: `${baseId}-threshold-cooldown-err`,
    allowUrgent: `${baseId}-allow-urgent`,
    urgentCooldown: `${baseId}-urgent-cooldown`,
    urgentCooldownErr: `${baseId}-urgent-cooldown-err`,
    retentionHours: `${baseId}-retention-hours`,
    retentionErr: `${baseId}-retention-err`,
  };

  return (
    <form onSubmit={(e) => void handleSubmit(e)} noValidate className="space-y-4">
      {saveError && (
        <Alert variant="destructive">
          <AlertTitle>{t("notifications.approvalPolicy.saveErrorTitle")}</AlertTitle>
          <AlertDescription>{saveError}</AlertDescription>
        </Alert>
      )}

      <Card className="gap-3.5 py-4 shadow-none">
        <CardHeader className="px-4 py-0">
          <CardTitle className="flex items-center gap-2 text-sm font-semibold">
            <CalendarClockIcon
              className="size-4 text-muted-foreground"
              aria-hidden="true"
            />
            {t("notifications.approvalPolicy.title")}
          </CardTitle>
          <CardDescription className="text-xs">
            {t("notifications.approvalPolicy.description")}
          </CardDescription>
        </CardHeader>

        <CardContent className="space-y-4 px-4 py-0">
          {/* Review Windows */}
          <div className="space-y-2">
            <label
              htmlFor={ids.windowInput}
              className="block text-xs font-medium text-foreground"
            >
              {t("notifications.approvalPolicy.reviewWindowsLabel")}
            </label>
            <p className="text-[11px] leading-relaxed text-muted-foreground">
              {t("notifications.approvalPolicy.reviewWindowsHint")}
            </p>
            <div className="flex items-center gap-2">
              <Input
                id={ids.windowInput}
                type="text"
                inputMode="numeric"
                placeholder={t("notifications.approvalPolicy.windowPlaceholder")}
                aria-label={t("notifications.approvalPolicy.windowInputAria")}
                aria-invalid={Boolean(windowError)}
                aria-describedby={windowError ? ids.windowErr : undefined}
                value={newWindow}
                onChange={(event) => {
                  setWindowError(null);
                  setNewWindow(event.target.value);
                }}
                onKeyDown={handleWindowKeyDown}
                className="h-7.5 w-28 text-xs tabular-nums"
              />
              <Button
                type="button"
                variant="outline"
                size="xs"
                onClick={handleAddWindow}
                className="h-7.5 gap-1 px-2.5 text-xs"
              >
                <PlusIcon className="size-3.5" aria-hidden="true" />
                {t("notifications.approvalPolicy.addWindowButton")}
              </Button>
            </div>
            {windowError && (
              <p id={ids.windowErr} role="alert" className="text-xs text-destructive">
                {windowError}
              </p>
            )}
            {activeDraft.reviewWindows.length > 0 ? (
              <ul
                aria-label={t("notifications.approvalPolicy.windowsListAria")}
                className="flex flex-wrap gap-1.5 pt-0.5"
              >
                {activeDraft.reviewWindows.map((win) => (
                  <li key={win}>
                    <span className="inline-flex items-center gap-1 rounded-full border border-border bg-muted/50 py-0.5 pr-1 pl-2.5 text-xs font-medium tabular-nums">
                      {win}
                      <Tooltip>
                        <TooltipTrigger
                          render={
                            <button
                              type="button"
                              aria-label={t(
                                "notifications.approvalPolicy.removeWindowAria",
                                { time: win },
                              )}
                              onClick={() => handleRemoveWindow(win)}
                              className="rounded-full p-0.5 text-muted-foreground transition-colors hover:bg-background hover:text-foreground"
                            />
                          }
                        >
                          <XIcon className="size-3" aria-hidden="true" />
                        </TooltipTrigger>
                        <TooltipContent>
                          {t("notifications.approvalPolicy.removeWindowAria", {
                            time: win,
                          })}
                        </TooltipContent>
                      </Tooltip>
                    </span>
                  </li>
                ))}
              </ul>
            ) : (
              <p className="text-[11px] text-muted-foreground">
                {t("notifications.approvalPolicy.noWindows")}
              </p>
            )}
          </div>

          <Separator />

          {/* Backlog threshold & cooldown */}
          <div className="grid gap-4 sm:grid-cols-2">
            <div className="space-y-1.5">
              <label
                htmlFor={ids.threshold}
                className="block text-xs font-medium text-foreground"
              >
                {t("notifications.approvalPolicy.batchThresholdLabel")}
              </label>
              <p className="text-[11px] leading-relaxed text-muted-foreground">
                {t("notifications.approvalPolicy.batchThresholdHint")}
              </p>
              <div className="flex items-center gap-1.5">
                <Input
                  id={ids.threshold}
                  type="number"
                  min={MIN_THRESHOLD}
                  max={MAX_THRESHOLD}
                  step={1}
                  aria-label={t("notifications.approvalPolicy.batchThresholdAria")}
                  aria-invalid={Boolean(thresholdError)}
                  aria-describedby={thresholdError ? ids.thresholdErr : undefined}
                  value={activeDraft.batchThreshold}
                  onChange={(event) => {
                    setThresholdError(null);
                    const nextVal = event.target.value;
                    updateDraft((prev) => ({
                      ...prev,
                      batchThreshold: nextVal,
                    }));
                  }}
                  className="h-7.5 w-24 text-right text-xs tabular-nums"
                />
                <span className="text-xs text-muted-foreground">
                  {t("notifications.approvalPolicy.batchThresholdUnit")}
                </span>
              </div>
              {thresholdError && (
                <p
                  id={ids.thresholdErr}
                  role="alert"
                  className="text-xs text-destructive"
                >
                  {thresholdError}
                </p>
              )}
            </div>

            <div className="space-y-1.5">
              <label
                htmlFor={ids.thresholdCooldown}
                className="block text-xs font-medium text-foreground"
              >
                {t("notifications.approvalPolicy.thresholdCooldownLabel")}
              </label>
              <p className="text-[11px] leading-relaxed text-muted-foreground">
                {t("notifications.approvalPolicy.thresholdCooldownHint")}
              </p>
              <div className="flex items-center gap-1.5">
                <Input
                  id={ids.thresholdCooldown}
                  type="number"
                  min={MIN_COOLDOWN_MINUTES}
                  max={MAX_COOLDOWN_MINUTES}
                  step={1}
                  aria-label={t("notifications.approvalPolicy.thresholdCooldownAria")}
                  aria-invalid={Boolean(thresholdCooldownError)}
                  aria-describedby={
                    thresholdCooldownError ? ids.thresholdCooldownErr : undefined
                  }
                  value={activeDraft.thresholdCooldownMinutes}
                  onChange={(event) => {
                    setThresholdCooldownError(null);
                    const nextVal = event.target.value;
                    updateDraft((prev) => ({
                      ...prev,
                      thresholdCooldownMinutes: nextVal,
                    }));
                  }}
                  className="h-7.5 w-24 text-right text-xs tabular-nums"
                />
                <span className="text-xs text-muted-foreground">
                  {t("notifications.approvalPolicy.minutesUnit")}
                </span>
              </div>
              {thresholdCooldownError && (
                <p
                  id={ids.thresholdCooldownErr}
                  role="alert"
                  className="text-xs text-destructive"
                >
                  {thresholdCooldownError}
                </p>
              )}
            </div>
          </div>

          <Separator />

          {/* Urgent interactive + expiry window */}
          <div className="space-y-3">
            <div className="flex items-start justify-between gap-3">
              <div className="min-w-0 space-y-0.5">
                <label
                  htmlFor={ids.allowUrgent}
                  className="flex items-center gap-1.5 text-xs font-medium text-foreground"
                >
                  <ShieldCheckIcon
                    className="size-3.5 text-muted-foreground"
                    aria-hidden="true"
                  />
                  {t("notifications.approvalPolicy.allowUrgentLabel")}
                </label>
                <p className="text-[11px] leading-relaxed text-muted-foreground">
                  {t("notifications.approvalPolicy.allowUrgentDescription")}
                </p>
              </div>
              <Switch
                id={ids.allowUrgent}
                aria-label={t("notifications.approvalPolicy.allowUrgentLabel")}
                checked={activeDraft.allowUrgentInteractive}
                onCheckedChange={(checked) =>
                  updateDraft((prev) => ({
                    ...prev,
                    allowUrgentInteractive: checked,
                  }))
                }
              />
            </div>

            <div className="grid gap-4 sm:grid-cols-2">
              <div className="space-y-1.5">
                <label
                  htmlFor={ids.urgentCooldown}
                  className="block text-xs font-medium text-foreground"
                >
                  {t("notifications.approvalPolicy.urgentCooldownLabel")}
                </label>
                <p className="text-[11px] leading-relaxed text-muted-foreground">
                  {t("notifications.approvalPolicy.urgentCooldownHint")}
                </p>
                <div className="flex items-center gap-1.5">
                  <Input
                    id={ids.urgentCooldown}
                    type="number"
                    min={MIN_COOLDOWN_MINUTES}
                    max={MAX_COOLDOWN_MINUTES}
                    step={1}
                    aria-label={t("notifications.approvalPolicy.urgentCooldownAria")}
                    aria-invalid={Boolean(urgentCooldownError)}
                    aria-describedby={
                      urgentCooldownError ? ids.urgentCooldownErr : undefined
                    }
                    value={activeDraft.urgentCooldownMinutes}
                    onChange={(event) => {
                      setUrgentCooldownError(null);
                      const nextVal = event.target.value;
                      updateDraft((prev) => ({
                        ...prev,
                        urgentCooldownMinutes: nextVal,
                      }));
                    }}
                    className="h-7.5 w-24 text-right text-xs tabular-nums"
                  />
                  <span className="text-xs text-muted-foreground">
                    {t("notifications.approvalPolicy.minutesUnit")}
                  </span>
                </div>
                {urgentCooldownError && (
                  <p
                    id={ids.urgentCooldownErr}
                    role="alert"
                    className="text-xs text-destructive"
                  >
                    {urgentCooldownError}
                  </p>
                )}
              </div>

              <div className="space-y-1.5">
                <label
                  htmlFor={ids.retentionHours}
                  className="block text-xs font-medium text-foreground"
                >
                  {t("notifications.approvalPolicy.retentionHoursLabel")}
                </label>
                <p className="text-[11px] leading-relaxed text-muted-foreground">
                  {t("notifications.approvalPolicy.retentionHoursHint")}
                </p>
                <div className="flex items-center gap-1.5">
                  <Input
                    id={ids.retentionHours}
                    type="number"
                    min={MIN_RETENTION_HOURS}
                    max={MAX_RETENTION_HOURS}
                    step={1}
                    aria-label={t("notifications.approvalPolicy.retentionHoursAria")}
                    aria-invalid={Boolean(retentionError)}
                    aria-describedby={retentionError ? ids.retentionErr : undefined}
                    value={activeDraft.retentionHours}
                    onChange={(event) => {
                      setRetentionError(null);
                      const nextVal = event.target.value;
                      updateDraft((prev) => ({
                        ...prev,
                        retentionHours: nextVal,
                      }));
                    }}
                    className="h-7.5 w-24 text-right text-xs tabular-nums"
                  />
                  <span className="text-xs text-muted-foreground">
                    {t("notifications.approvalPolicy.hoursUnit")}
                  </span>
                </div>
                {retentionError && (
                  <p
                    id={ids.retentionErr}
                    role="alert"
                    className="text-xs text-destructive"
                  >
                    {retentionError}
                  </p>
                )}
              </div>
            </div>
          </div>

          <Separator />

          <div className="flex flex-wrap items-center justify-between gap-2 pt-0.5">
            <div className="text-xs">
              {isDirty ? (
                <Badge
                  variant="outline"
                  className="border-amber-500/40 bg-amber-500/10 text-amber-800 dark:border-amber-400/35 dark:text-amber-200"
                >
                  {t("common.unsavedChanges")}
                </Badge>
              ) : (
                <span className="text-muted-foreground">
                  {t("notifications.approvalPolicy.savedStatus")}
                </span>
              )}
            </div>
            <div className="flex items-center gap-2">
              <Button
                type="button"
                variant="ghost"
                size="sm"
                disabled={!isDirty || saveMutation.isPending}
                onClick={handleReset}
                className="h-8 gap-1.5 text-xs"
              >
                <RotateCcwIcon className="size-3.5" aria-hidden="true" />
                {t("common.resetChanges")}
              </Button>
              <Button
                type="submit"
                size="sm"
                disabled={!isDirty || saveMutation.isPending}
                className="h-8 gap-1.5 text-xs"
              >
                {saveMutation.isPending ? (
                  <>
                    <Loader2Icon
                      className="size-3.5 animate-spin"
                      aria-hidden="true"
                    />
                    {t("common.saving")}
                  </>
                ) : (
                  t("notifications.approvalPolicy.saveButton")
                )}
              </Button>
            </div>
          </div>
        </CardContent>
      </Card>
    </form>
  );
}
