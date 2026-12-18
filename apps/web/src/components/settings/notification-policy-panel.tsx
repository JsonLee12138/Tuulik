import { useId, useState, type FormEvent, type KeyboardEvent } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { XIcon } from "@animateicons/react/lucide";
import {
  BellRingIcon,
  ClockIcon,
  Loader2Icon,
  MoonIcon,
  RefreshCwIcon,
  RotateCcwIcon,
  ShieldCheckIcon,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { AnimatedIconButton } from "@/components/settings/animated-icon-button";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import { PlusIcon as AnimatedPlusIcon } from "@/lib/animated-icons";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import { Switch } from "@/components/ui/switch";
import { toast } from "@/components/ui/toast";
import { cn } from "@/lib/utils";
import { useNotificationPolicy, useSaveNotificationPolicy } from "@/services/queries/ai-settings";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import { tuulikQueryKeys } from "@/services/queries/workbench";
import type {
  DigestDeliveryMode,
  NotificationPolicy,
  OsNotificationPermissionStatus,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";

const DIGEST_DELIVERY_MODE_VALUES: readonly DigestDeliveryMode[] = [
  "nativeThreadStack",
  "singleSummaryCard",
];

const INTERVAL_PRESETS = [15, 30, 60, 120] as const;
const MIN_DIGEST_INTERVAL_MINUTES = 1;
const MAX_DIGEST_INTERVAL_MINUTES = 1440;
const MAX_FIXED_TIMES_COUNT = 24;
const TIME_24H_REGEX = /^([01]\d|2[0-3]):([0-5]\d)$/;

function clonePolicy(policy: NotificationPolicy): NotificationPolicy {
  return {
    ...policy,
    digestFixedTimes: [...policy.digestFixedTimes],
  };
}

function arePoliciesEqual(a: NotificationPolicy, b: NotificationPolicy): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function isValidTime24h(value: string): boolean {
  return TIME_24H_REGEX.test(value.trim());
}

function parseIntervalInput(raw: string): number | null {
  const trimmed = raw.trim();

  if (!/^\d+$/.test(trimmed)) {
    return null;
  }

  const parsed = Number(trimmed);

  if (
    !Number.isInteger(parsed) ||
    parsed < MIN_DIGEST_INTERVAL_MINUTES ||
    parsed > MAX_DIGEST_INTERVAL_MINUTES
  ) {
    return null;
  }

  return parsed;
}

export function NotificationPolicyPanel() {
  const { t } = useTranslation("settings");
  const baseId = useId();
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  const policyQuery = useNotificationPolicy();
  const savePolicyMutation = useSaveNotificationPolicy();

  const permissionStatusQuery = useQuery<OsNotificationPermissionStatus>({
    queryKey: [...tuulikQueryKeys.notificationPolicy(), "os-permission"],
    queryFn: () => transport.getOsNotificationPermissionStatus(),
    staleTime: 30_000,
  });

  const requestPermissionMutation = useMutation({
    mutationFn: () => transport.requestOsNotificationPermission(),
    onSuccess: (nextStatus) => {
      queryClient.setQueryData(
        [...tuulikQueryKeys.notificationPolicy(), "os-permission"],
        nextStatus,
      );
    },
  });

  const [draft, setDraft] = useState<NotificationPolicy | null>(null);
  const [intervalInput, setIntervalInput] = useState<string | null>(null);
  const [newFixedTime, setNewFixedTime] = useState("");
  const [fixedTimeError, setFixedTimeError] = useState<string | null>(null);
  const [intervalError, setIntervalError] = useState<string | null>(null);
  const [quietHoursError, setQuietHoursError] = useState<string | null>(null);
  const [saveError, setSaveError] = useState<string | null>(null);

  const serverPolicy = policyQuery.data;
  const activePolicy = draft ?? serverPolicy ?? null;

  const displayedInterval =
    intervalInput ?? (activePolicy ? String(activePolicy.digestIntervalMinutes) : "");

  const isDirty = Boolean(
    serverPolicy &&
    ((draft && !arePoliciesEqual(draft, serverPolicy)) ||
      (intervalInput !== null &&
        intervalInput.trim() !== String(serverPolicy.digestIntervalMinutes))),
  );

  const updateDraft = (updater: (prev: NotificationPolicy) => NotificationPolicy) => {
    if (!activePolicy) {
      return;
    }

    setSaveError(null);
    setDraft(updater(clonePolicy(activePolicy)));
  };

  const handleReset = () => {
    setDraft(null);
    setIntervalInput(null);
    setNewFixedTime("");
    setFixedTimeError(null);
    setIntervalError(null);
    setQuietHoursError(null);
    setSaveError(null);
  };

  const handleIntervalPreset = (minutes: number) => {
    setIntervalInput(String(minutes));
    setIntervalError(null);
    updateDraft((prev) => ({
      ...prev,
      digestIntervalMinutes: minutes,
    }));
  };

  const handleIntervalTextChange = (raw: string) => {
    setIntervalInput(raw);
    setSaveError(null);

    if (raw.trim().length === 0) {
      setIntervalError(t("notifications.intervalError"));

      return;
    }

    const parsed = parseIntervalInput(raw);

    if (parsed === null) {
      setIntervalError(t("notifications.intervalError"));

      return;
    }

    setIntervalError(null);
    updateDraft((prev) => ({
      ...prev,
      digestIntervalMinutes: parsed,
    }));
  };

  const handleAddFixedTime = () => {
    if (!activePolicy) {
      return;
    }

    const trimmed = newFixedTime.trim();

    if (!isValidTime24h(trimmed)) {
      setFixedTimeError(t("notifications.fixedTimeFormatError"));

      return;
    }

    if (
      !activePolicy.digestFixedTimes.includes(trimmed) &&
      activePolicy.digestFixedTimes.length >= MAX_FIXED_TIMES_COUNT
    ) {
      setFixedTimeError(t("notifications.fixedTimeLimitError", { max: MAX_FIXED_TIMES_COUNT }));

      return;
    }

    setFixedTimeError(null);
    updateDraft((prev) => {
      const uniqueSorted = Array.from(new Set([...prev.digestFixedTimes, trimmed])).sort();

      return {
        ...prev,
        digestFixedTimes: uniqueSorted,
      };
    });
    setNewFixedTime("");
  };

  const handleFixedTimeKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Enter") {
      event.preventDefault();
      handleAddFixedTime();
    }
  };

  const handleRemoveFixedTime = (timeToRemove: string) => {
    setFixedTimeError(null);
    updateDraft((prev) => ({
      ...prev,
      digestFixedTimes: prev.digestFixedTimes.filter((item) => item !== timeToRemove),
    }));
  };

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();

    if (!activePolicy || savePolicyMutation.isPending) {
      return;
    }

    let hasError = false;
    const parsedInterval = parseIntervalInput(displayedInterval);

    if (parsedInterval === null) {
      setIntervalError(t("notifications.intervalError"));
      hasError = true;
    } else {
      setIntervalError(null);
    }

    const normalizedTimes = Array.from(
      new Set(activePolicy.digestFixedTimes.map((item) => item.trim()).filter(Boolean)),
    ).sort();

    if (normalizedTimes.length > MAX_FIXED_TIMES_COUNT) {
      setFixedTimeError(t("notifications.fixedTimeLimitError", { max: MAX_FIXED_TIMES_COUNT }));
      hasError = true;
    }

    // Always validate quiet hours time format even when quiet hours are toggled off (aligns with Rust bell/dto.rs).
    if (
      !isValidTime24h(activePolicy.quietHoursStart) ||
      !isValidTime24h(activePolicy.quietHoursEnd)
    ) {
      setQuietHoursError(t("notifications.quietHoursError"));
      hasError = true;
    } else {
      setQuietHoursError(null);
    }

    if (hasError || parsedInterval === null) {
      return;
    }

    setSaveError(null);

    try {
      await savePolicyMutation.mutateAsync({
        digestIntervalMinutes: parsedInterval,
        digestFixedTimes: normalizedTimes,
        quietHoursEnabled: activePolicy.quietHoursEnabled,
        quietHoursStart: activePolicy.quietHoursStart.trim(),
        quietHoursEnd: activePolicy.quietHoursEnd.trim(),
        otpBypassQuietHours: activePolicy.otpBypassQuietHours,
        otpBypassSilent: activePolicy.otpBypassSilent,
        digestDeliveryMode: activePolicy.digestDeliveryMode,
      });
      setDraft(null);
      setIntervalInput(null);
      toast.add({
        type: "success",
        title: t("notifications.toastSavedTitle"),
        description: t("notifications.toastSavedDescription"),
      });
    } catch (error) {
      setSaveError(sanitizeCredentialError(error, undefined, t("notifications.saveErrorFallback")));
    }
  };

  if (policyQuery.isLoading) {
    return (
      <div className="space-y-4" role="status" aria-label={t("notifications.loadingLabel")}>
        <Skeleton className="h-44 w-full rounded-xl" />
        <Skeleton className="h-36 w-full rounded-xl" />
        <Skeleton className="h-32 w-full rounded-xl" />
      </div>
    );
  }

  if (policyQuery.error || !activePolicy) {
    return (
      <Alert variant="destructive">
        <AlertTitle>{t("notifications.loadErrorTitle")}</AlertTitle>
        <AlertDescription className="mt-1 space-y-2">
          <p>
            {sanitizeCredentialError(
              policyQuery.error,
              undefined,
              t("notifications.loadErrorFallback"),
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
    interval: `${baseId}-digest-interval`,
    intervalErr: `${baseId}-digest-interval-error`,
    fixedTime: `${baseId}-fixed-time`,
    fixedTimeErr: `${baseId}-fixed-time-error`,
    quietEnabled: `${baseId}-quiet-enabled`,
    quietStart: `${baseId}-quiet-start`,
    quietEnd: `${baseId}-quiet-end`,
    quietHoursErr: `${baseId}-quiet-hours-error`,
    otpQuiet: `${baseId}-otp-quiet`,
    otpSilent: `${baseId}-otp-silent`,
  };

  return (
    <div className="space-y-4">
      <form onSubmit={handleSubmit} noValidate className="space-y-4">
        {saveError && (
          <Alert variant="destructive">
            <AlertTitle>{t("notifications.saveErrorTitle")}</AlertTitle>
            <AlertDescription>{saveError}</AlertDescription>
          </Alert>
        )}

        {/* OS System Notification Permission Status & Guide */}
        {permissionStatusQuery.data && (
          <Card className="gap-2.5 py-3.5 shadow-none">
            <CardHeader className="px-4 py-0">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <CardTitle className="flex items-center gap-2 text-sm font-semibold">
                  <BellRingIcon className="size-4 text-muted-foreground" aria-hidden="true" />
                  {t("notifications.osPermission.title")}
                </CardTitle>
                <Badge
                  variant="outline"
                  className={cn(
                    "text-[11px]",
                    permissionStatusQuery.data === "granted"
                      ? "border-emerald-500/35 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300"
                      : permissionStatusQuery.data === "denied" ||
                          permissionStatusQuery.data === "unsupported"
                        ? "border-amber-500/40 bg-amber-500/10 text-amber-800 dark:text-amber-200"
                        : "border-border bg-muted text-muted-foreground",
                  )}
                >
                  {permissionStatusQuery.data === "granted"
                    ? t("notifications.osPermission.grantedBadge")
                    : permissionStatusQuery.data === "denied"
                      ? t("notifications.osPermission.deniedBadge")
                      : permissionStatusQuery.data === "unsupported"
                        ? t("notifications.osPermission.unsupportedBadge")
                        : t("notifications.osPermission.pendingBadge")}
                </Badge>
              </div>
              <CardDescription className="text-xs">
                {permissionStatusQuery.data === "granted"
                  ? t("notifications.osPermission.grantedDesc")
                  : permissionStatusQuery.data === "denied"
                    ? t("notifications.osPermission.deniedDesc")
                    : permissionStatusQuery.data === "unsupported"
                      ? t("notifications.osPermission.unsupportedDesc")
                      : t("notifications.osPermission.pendingDesc")}
              </CardDescription>
            </CardHeader>
            {permissionStatusQuery.data === "unsupported" && (
              <CardContent className="px-4 py-0">
                <Alert className="border-amber-500/35 bg-amber-500/10 py-2.5 text-amber-950 dark:text-amber-100">
                  <AlertTitle className="text-xs font-semibold">
                    {t("notifications.osPermission.unsupportedAlertTitle")}
                  </AlertTitle>
                  <AlertDescription className="text-xs text-amber-900/90 dark:text-amber-100/85">
                    {t("notifications.osPermission.unsupportedAlertDesc")}
                  </AlertDescription>
                </Alert>
              </CardContent>
            )}
            {permissionStatusQuery.data === "notDetermined" && (
              <CardContent className="px-4 py-0">
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={requestPermissionMutation.isPending}
                  onClick={() => void requestPermissionMutation.mutateAsync()}
                  className="h-8 gap-1.5 text-xs"
                >
                  {requestPermissionMutation.isPending
                    ? t("notifications.osPermission.requesting")
                    : t("notifications.osPermission.allowButton")}
                </Button>
              </CardContent>
            )}
          </Card>
        )}

        {/* Digest Interval & Fixed Times */}
        <Card className="gap-3.5 py-4 shadow-none">
          <CardHeader className="px-4 py-0">
            <CardTitle className="flex items-center gap-2 text-sm font-semibold">
              <BellRingIcon className="size-4 text-muted-foreground" aria-hidden="true" />
              {t("notifications.digest.title")}
            </CardTitle>
            <CardDescription className="text-xs">
              {t("notifications.digest.description")}
            </CardDescription>
          </CardHeader>

          <CardContent className="space-y-4 px-4 py-0">
            <div className="space-y-2">
              <label htmlFor={ids.interval} className="block text-xs font-medium text-foreground">
                {t("notifications.digest.intervalLabel")}
              </label>
              <div className="flex flex-wrap items-center gap-2">
                <div className="flex flex-wrap items-center gap-1.5">
                  {INTERVAL_PRESETS.map((minutes) => {
                    const isActive = displayedInterval.trim() === String(minutes);

                    return (
                      <Button
                        key={minutes}
                        type="button"
                        variant={isActive ? "secondary" : "outline"}
                        size="xs"
                        aria-pressed={isActive}
                        onClick={() => handleIntervalPreset(minutes)}
                        className={cn(
                          "h-7 px-2.5 text-xs tabular-nums",
                          isActive && "border-foreground/50 font-semibold",
                        )}
                      >
                        {t("notifications.digest.presetMinutes", { minutes })}
                      </Button>
                    );
                  })}
                </div>

                <div className="flex items-center gap-1.5">
                  <Input
                    id={ids.interval}
                    type="number"
                    min={MIN_DIGEST_INTERVAL_MINUTES}
                    max={MAX_DIGEST_INTERVAL_MINUTES}
                    step={1}
                    aria-label={t("notifications.digest.customIntervalAria")}
                    aria-invalid={Boolean(intervalError)}
                    aria-describedby={intervalError ? ids.intervalErr : undefined}
                    value={displayedInterval}
                    onChange={(event) => handleIntervalTextChange(event.target.value)}
                    className="h-7.5 w-24 text-right text-xs tabular-nums"
                  />
                  <span className="text-xs text-muted-foreground">
                    {t("notifications.digest.minutesUnit")}
                  </span>
                </div>
              </div>
              {intervalError && (
                <p id={ids.intervalErr} role="alert" className="text-xs text-destructive">
                  {intervalError}
                </p>
              )}
            </div>

            <Separator />

            {/* Digest Delivery Mode */}
            <div className="space-y-2">
              <div className="space-y-0.5">
                <span className="block text-xs font-medium text-foreground">
                  {t("notifications.digest.deliveryModeLabel")}
                </span>
                <p className="text-[11px] leading-relaxed text-muted-foreground">
                  {t("notifications.digest.deliveryModeDescription")}
                </p>
              </div>
              <div
                role="radiogroup"
                aria-label={t("notifications.digest.deliveryModeLabel")}
                className="grid grid-cols-1 gap-2 sm:grid-cols-2"
              >
                {DIGEST_DELIVERY_MODE_VALUES.map((mode) => {
                  const selected = activePolicy.digestDeliveryMode === mode;

                  const modeLabel =
                    mode === "nativeThreadStack"
                      ? t("notifications.digest.modes.nativeThreadStack.label")
                      : t("notifications.digest.modes.singleSummaryCard.label");

                  const modeDescription =
                    mode === "nativeThreadStack"
                      ? t("notifications.digest.modes.nativeThreadStack.description")
                      : t("notifications.digest.modes.singleSummaryCard.description");

                  return (
                    <button
                      key={mode}
                      type="button"
                      role="radio"
                      aria-checked={selected}
                      onClick={() =>
                        updateDraft((prev) => ({
                          ...prev,
                          digestDeliveryMode: mode,
                        }))
                      }
                      className={cn(
                        "flex flex-col items-start gap-1 rounded-lg border px-3 py-2.5 text-left transition-colors focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none",
                        selected
                          ? "border-foreground/50 bg-secondary/70"
                          : "border-border bg-background hover:bg-muted/50",
                      )}
                    >
                      <span className="text-xs font-medium text-foreground">{modeLabel}</span>
                      <span className="text-[11px] leading-relaxed text-muted-foreground">
                        {modeDescription}
                      </span>
                    </button>
                  );
                })}
              </div>
            </div>

            <Separator />

            {/* Fixed Push Time Slots */}
            <div className="space-y-2">
              <div className="flex items-center justify-between gap-2">
                <label
                  htmlFor={ids.fixedTime}
                  className="flex items-center gap-1.5 text-xs font-medium text-foreground"
                >
                  <ClockIcon className="size-3.5 text-muted-foreground" aria-hidden="true" />
                  {t("notifications.digest.fixedTimesLabel")}
                </label>
                <span className="text-[11px] tabular-nums text-muted-foreground">
                  {activePolicy.digestFixedTimes.length} / {MAX_FIXED_TIMES_COUNT}
                </span>
              </div>
              <div className="flex items-center gap-2">
                <Input
                  id={ids.fixedTime}
                  type="text"
                  inputMode="numeric"
                  aria-label={t("notifications.digest.fixedTimesInputAria")}
                  aria-invalid={Boolean(fixedTimeError)}
                  aria-describedby={fixedTimeError ? ids.fixedTimeErr : undefined}
                  value={newFixedTime}
                  onChange={(event) => {
                    setNewFixedTime(event.target.value);

                    if (fixedTimeError) {
                      setFixedTimeError(null);
                    }
                  }}
                  onKeyDown={handleFixedTimeKeyDown}
                  placeholder={t("notifications.digest.fixedTimesPlaceholder")}
                  className="h-8 max-w-44 font-mono text-xs tabular-nums"
                />
                <AnimatedIconButton
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={handleAddFixedTime}
                  disabled={newFixedTime.trim().length === 0}
                  className="h-8 gap-1 px-2.5 text-xs"
                  renderIcon={(iconProps) => (
                    <AnimatedPlusIcon size={14} className="size-3.5" {...iconProps} />
                  )}
                >
                  {t("notifications.digest.addTimeButton")}
                </AnimatedIconButton>
              </div>

              {fixedTimeError && (
                <p id={ids.fixedTimeErr} role="alert" className="text-xs text-destructive">
                  {fixedTimeError}
                </p>
              )}

              {activePolicy.digestFixedTimes.length > 0 ? (
                <div
                  aria-label={t("notifications.digest.fixedTimesListAria")}
                  className="flex flex-wrap items-center gap-1.5 pt-1"
                >
                  {activePolicy.digestFixedTimes.map((timeStr) => (
                    <Badge
                      key={timeStr}
                      variant="secondary"
                      className="h-6 gap-1.5 rounded-md px-2 font-mono text-xs tabular-nums"
                    >
                      <span>{timeStr}</span>
                      <RemoveFixedTimeChipButton
                        ariaLabel={t("notifications.digest.removeTimeAria", {
                          time: timeStr,
                        })}
                        onRemove={() => handleRemoveFixedTime(timeStr)}
                      />
                    </Badge>
                  ))}
                </div>
              ) : (
                <p className="rounded-md border border-dashed border-border px-3 py-2 text-xs text-muted-foreground">
                  {t("notifications.digest.noFixedTimes")}
                </p>
              )}
            </div>
          </CardContent>
        </Card>

        {/* Quiet Hours */}
        <Card className="gap-3.5 py-4 shadow-none">
          <CardHeader className="px-4 py-0">
            <div className="flex items-center justify-between gap-2">
              <div className="space-y-0.5">
                <CardTitle className="flex items-center gap-2 text-sm font-semibold">
                  <MoonIcon className="size-4 text-muted-foreground" aria-hidden="true" />
                  {t("notifications.quietHours.title")}
                </CardTitle>
                <CardDescription className="text-xs">
                  {t("notifications.quietHours.description")}
                </CardDescription>
              </div>
              <Switch
                id={ids.quietEnabled}
                aria-label={t("notifications.quietHours.switchAria")}
                checked={activePolicy.quietHoursEnabled}
                onCheckedChange={(checked) => {
                  setQuietHoursError(null);
                  updateDraft((prev) => ({
                    ...prev,
                    quietHoursEnabled: checked,
                  }));
                }}
              />
            </div>
          </CardHeader>

          <CardContent className="space-y-2.5 px-4 py-0">
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <div className="space-y-1.5">
                <label
                  htmlFor={ids.quietStart}
                  className="block text-xs font-medium text-foreground"
                >
                  {t("notifications.quietHours.startLabel")}
                </label>
                <Input
                  id={ids.quietStart}
                  type="time"
                  aria-label={t("notifications.quietHours.startAria")}
                  aria-invalid={Boolean(quietHoursError)}
                  aria-describedby={quietHoursError ? ids.quietHoursErr : undefined}
                  disabled={!activePolicy.quietHoursEnabled}
                  value={activePolicy.quietHoursStart}
                  onChange={(event) => {
                    setQuietHoursError(null);
                    const value = event.target.value;
                    updateDraft((prev) => ({
                      ...prev,
                      quietHoursStart: value,
                    }));
                  }}
                  className="font-mono text-xs tabular-nums"
                />
              </div>

              <div className="space-y-1.5">
                <label htmlFor={ids.quietEnd} className="block text-xs font-medium text-foreground">
                  {t("notifications.quietHours.endLabel")}
                </label>
                <Input
                  id={ids.quietEnd}
                  type="time"
                  aria-label={t("notifications.quietHours.endAria")}
                  aria-invalid={Boolean(quietHoursError)}
                  aria-describedby={quietHoursError ? ids.quietHoursErr : undefined}
                  disabled={!activePolicy.quietHoursEnabled}
                  value={activePolicy.quietHoursEnd}
                  onChange={(event) => {
                    setQuietHoursError(null);
                    const value = event.target.value;
                    updateDraft((prev) => ({
                      ...prev,
                      quietHoursEnd: value,
                    }));
                  }}
                  className="font-mono text-xs tabular-nums"
                />
              </div>
            </div>

            {quietHoursError && (
              <p id={ids.quietHoursErr} role="alert" className="text-xs text-destructive">
                {quietHoursError}
              </p>
            )}
          </CardContent>
        </Card>

        {/* OTP Bypass Safety Switches */}
        <Card className="gap-3 py-4 shadow-none">
          <CardHeader className="px-4 py-0">
            <CardTitle className="flex items-center gap-2 text-sm font-semibold">
              <ShieldCheckIcon className="size-4 text-muted-foreground" aria-hidden="true" />
              {t("notifications.otp.title")}
            </CardTitle>
          </CardHeader>

          <CardContent className="space-y-3.5 px-4 py-0">
            <div className="flex items-start justify-between gap-3">
              <div className="min-w-0 space-y-0.5">
                <label htmlFor={ids.otpQuiet} className="block text-xs font-medium text-foreground">
                  {t("notifications.otp.bypassQuietLabel")}
                </label>
                <p className="text-[11px] leading-relaxed text-muted-foreground">
                  {t("notifications.otp.bypassQuietDescription")}
                </p>
              </div>
              <Switch
                id={ids.otpQuiet}
                aria-label={t("notifications.otp.bypassQuietLabel")}
                checked={activePolicy.otpBypassQuietHours}
                onCheckedChange={(checked) =>
                  updateDraft((prev) => ({
                    ...prev,
                    otpBypassQuietHours: checked,
                  }))
                }
              />
            </div>

            <Separator />

            <div className="flex items-start justify-between gap-3">
              <div className="min-w-0 space-y-0.5">
                <label
                  htmlFor={ids.otpSilent}
                  className="block text-xs font-medium text-foreground"
                >
                  {t("notifications.otp.bypassSilentLabel")}
                </label>
                <p className="text-[11px] leading-relaxed text-muted-foreground">
                  {t("notifications.otp.bypassSilentDescription")}
                </p>
              </div>
              <Switch
                id={ids.otpSilent}
                aria-label={t("notifications.otp.bypassSilentLabel")}
                checked={activePolicy.otpBypassSilent}
                onCheckedChange={(checked) =>
                  updateDraft((prev) => ({
                    ...prev,
                    otpBypassSilent: checked,
                  }))
                }
              />
            </div>
          </CardContent>
        </Card>

        {/* Save Action Bar */}
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-border bg-muted/35 px-4 py-3">
          <div className="text-xs">
            {isDirty ? (
              <Badge
                variant="outline"
                className="border-amber-500/40 bg-amber-500/10 text-amber-800 dark:border-amber-400/35 dark:text-amber-200"
              >
                {t("common.unsavedChanges")}
              </Badge>
            ) : (
              <span className="text-muted-foreground">{t("notifications.savedStatus")}</span>
            )}
          </div>
          <div className="flex items-center gap-2">
            <Button
              type="button"
              variant="ghost"
              size="sm"
              disabled={!isDirty || savePolicyMutation.isPending}
              onClick={handleReset}
              className="h-8 gap-1.5 text-xs"
            >
              <RotateCcwIcon className="size-3.5" aria-hidden="true" />
              {t("common.resetChanges")}
            </Button>
            <Button
              type="submit"
              size="sm"
              disabled={!isDirty || savePolicyMutation.isPending}
              className="h-8 gap-1.5 text-xs"
            >
              {savePolicyMutation.isPending ? (
                <>
                  <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
                  {t("common.saving")}
                </>
              ) : (
                t("notifications.saveButton")
              )}
            </Button>
          </div>
        </div>
      </form>
    </div>
  );
}

function RemoveFixedTimeChipButton({
  ariaLabel,
  onRemove,
}: {
  ariaLabel: string;
  onRemove: () => void;
}) {
  const xAnim = useAnimatedIcon({ initial: true, hover: true });

  return (
    <button
      type="button"
      aria-label={ariaLabel}
      onClick={onRemove}
      {...xAnim.triggerProps}
      className="rounded-xs text-muted-foreground hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
    >
      <XIcon size={12} className="size-3" {...xAnim.iconProps} />
    </button>
  );
}
