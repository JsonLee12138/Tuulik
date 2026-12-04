import { useId, useState, type FormEvent, type KeyboardEvent } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  BellRingIcon,
  ClockIcon,
  Loader2Icon,
  MoonIcon,
  PlusIcon,
  RefreshCwIcon,
  RotateCcwIcon,
  ShieldCheckIcon,
  XIcon,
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
import { Input } from "@/components/ui/input";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import { Switch } from "@/components/ui/switch";
import { toast } from "@/components/ui/toast";
import { cn } from "@/lib/utils";
import {
  useNotificationPolicy,
  useSaveNotificationPolicy,
} from "@/services/queries/ai-settings";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import { tuulikQueryKeys } from "@/services/queries/workbench";
import type {
  DigestDeliveryMode,
  NotificationPolicy,
  OsNotificationPermissionStatus,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";

const DIGEST_DELIVERY_MODE_OPTIONS: ReadonlyArray<{
  value: DigestDeliveryMode;
  label: string;
  description: string;
}> = [
  {
    value: "nativeThreadStack",
    label: "系统分组展开",
    description:
      "按邮箱账号分组叠放最近 5 封邮件，可逐封点击查看或快速回复；超出时附带汇总卡片。",
  },
  {
    value: "singleSummaryCard",
    label: "单条摘要抽屉",
    description:
      "每次仅发送一条合并提醒，点击后在应用内速览抽屉中查看全部邮件。",
  },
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
      setIntervalError("合并摘要间隔需为 1 至 1440 之间的整数分钟");
      return;
    }
    const parsed = parseIntervalInput(raw);
    if (parsed === null) {
      setIntervalError("合并摘要间隔需为 1 至 1440 之间的整数分钟");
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
      setFixedTimeError("请使用 24 小时制 HH:mm 格式（例如 09:00 或 18:30）");
      return;
    }
    if (
      !activePolicy.digestFixedTimes.includes(trimmed) &&
      activePolicy.digestFixedTimes.length >= MAX_FIXED_TIMES_COUNT
    ) {
      setFixedTimeError(`固定推送时间点最多支持 ${MAX_FIXED_TIMES_COUNT} 个`);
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
      setIntervalError("合并摘要间隔需为 1 至 1440 之间的整数分钟");
      hasError = true;
    } else {
      setIntervalError(null);
    }

    const normalizedTimes = Array.from(
      new Set(activePolicy.digestFixedTimes.map((t) => t.trim()).filter(Boolean)),
    ).sort();
    if (normalizedTimes.length > MAX_FIXED_TIMES_COUNT) {
      setFixedTimeError(`固定推送时间点最多支持 ${MAX_FIXED_TIMES_COUNT} 个`);
      hasError = true;
    }

    // Always validate quiet hours time format even when quiet hours are toggled off (aligns with Rust dto_phase3.rs).
    if (
      !isValidTime24h(activePolicy.quietHoursStart) ||
      !isValidTime24h(activePolicy.quietHoursEnd)
    ) {
      setQuietHoursError("请填写有效的免打扰起止时间（24 小时制 HH:mm）");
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
        title: "风铃通知策略已保存",
        description: "合并摘要周期、免打扰时段与验证码穿透规则已生效。",
      });
    } catch (error) {
      setSaveError(
        sanitizeCredentialError(
          error,
          undefined,
          "保存风铃通知策略失败，请稍后重试",
        ),
      );
    }
  };

  if (policyQuery.isLoading) {
    return (
      <div className="space-y-4" role="status" aria-label="风铃通知策略加载中">
        <Skeleton className="h-44 w-full rounded-xl" />
        <Skeleton className="h-36 w-full rounded-xl" />
        <Skeleton className="h-32 w-full rounded-xl" />
      </div>
    );
  }

  if (policyQuery.error || !activePolicy) {
    return (
      <Alert variant="destructive">
        <AlertTitle>风铃通知策略读取失败</AlertTitle>
        <AlertDescription className="mt-1 space-y-2">
          <p>
            {sanitizeCredentialError(
              policyQuery.error,
              undefined,
              "无法读取通知策略，请稍后重试。",
            )}
          </p>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => void policyQuery.refetch()}
          >
            <RefreshCwIcon className="size-3.5" aria-hidden="true" />
            重新加载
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
    <form onSubmit={handleSubmit} noValidate className="space-y-4">
      {saveError && (
        <Alert variant="destructive">
          <AlertTitle>保存通知策略失败</AlertTitle>
          <AlertDescription>{saveError}</AlertDescription>
        </Alert>
      )}

      {/* OS System Notification Permission Status & Guide */}
      {permissionStatusQuery.data && (
        <Card className="gap-2.5 py-3.5 shadow-none">
          <CardHeader className="px-4 py-0">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <CardTitle className="flex items-center gap-2 text-sm font-semibold">
                <BellRingIcon
                  className="size-4 text-muted-foreground"
                  aria-hidden="true"
                />
                系统通知权限与点击直达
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
                  ? "已开启"
                  : permissionStatusQuery.data === "denied"
                    ? "系统设置中未允许"
                    : permissionStatusQuery.data === "unsupported"
                      ? "未通过应用包运行"
                      : "待授权"}
              </Badge>
            </div>
            <CardDescription className="text-xs">
              {permissionStatusQuery.data === "granted"
                ? "收到即时邮件或风铃摘要时将弹出桌面通知，点击通知即可置前主窗口并直达目标邮件。"
                : permissionStatusQuery.data === "denied"
                  ? "当前系统已拦截 Tuulik 通知。请前往「系统设置 → 通知 → Tuulik」允许通知，拒绝后不会重复弹窗打扰。"
                  : permissionStatusQuery.data === "unsupported"
                    ? "当前未通过桌面应用包运行，仅提供基础提醒。"
                    : "首次使用可点击下方按钮请求系统通知权限；点击系统通知可直达对应邮箱与邮件。"}
            </CardDescription>
          </CardHeader>
          {permissionStatusQuery.data === "unsupported" && (
            <CardContent className="px-4 py-0">
              <Alert className="border-amber-500/35 bg-amber-500/10 py-2.5 text-amber-950 dark:text-amber-100">
                <AlertTitle className="text-xs font-semibold">
                  系统通知图标与点击打开暂不可用
                </AlertTitle>
                <AlertDescription className="text-xs text-amber-900/90 dark:text-amber-100/85">
                  当前未通过桌面应用包运行，系统通知图标展示与点击通知打开窗口暂不可用。请从桌面已安装的
                  Tuulik 应用或开发应用包启动。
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
                {requestPermissionMutation.isPending ? "请求中..." : "允许系统通知"}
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
            Digest 合并摘要节奏
          </CardTitle>
          <CardDescription className="text-xs">
            非秒达邮件将按间隔或固定时间点汇总为一条克制的摘要提醒，减少打断。
          </CardDescription>
        </CardHeader>

        <CardContent className="space-y-4 px-4 py-0">
          <div className="space-y-2">
            <label
              htmlFor={ids.interval}
              className="block text-xs font-medium text-foreground"
            >
              合并摘要间隔（分钟）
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
                      {minutes} 分钟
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
                  aria-label="自定义合并摘要间隔（分钟）"
                  aria-invalid={Boolean(intervalError)}
                  aria-describedby={intervalError ? ids.intervalErr : undefined}
                  value={displayedInterval}
                  onChange={(event) => handleIntervalTextChange(event.target.value)}
                  className="h-7.5 w-24 text-right text-xs tabular-nums"
                />
                <span className="text-xs text-muted-foreground">分钟</span>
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
                合并通知展示方式
              </span>
              <p className="text-[11px] leading-relaxed text-muted-foreground">
                选择收到多封非即时邮件时系统通知的呈现形式。
              </p>
            </div>
            <div
              role="radiogroup"
              aria-label="合并通知展示方式"
              className="grid grid-cols-1 gap-2 sm:grid-cols-2"
            >
              {DIGEST_DELIVERY_MODE_OPTIONS.map((option) => {
                const selected = activePolicy.digestDeliveryMode === option.value;
                return (
                  <button
                    key={option.value}
                    type="button"
                    role="radio"
                    aria-checked={selected}
                    onClick={() =>
                      updateDraft((prev) => ({
                        ...prev,
                        digestDeliveryMode: option.value,
                      }))
                    }
                    className={cn(
                      "flex flex-col items-start gap-1 rounded-lg border px-3 py-2.5 text-left transition-colors focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none",
                      selected
                        ? "border-foreground/50 bg-secondary/70"
                        : "border-border bg-background hover:bg-muted/50",
                    )}
                  >
                    <span className="text-xs font-medium text-foreground">
                      {option.label}
                    </span>
                    <span className="text-[11px] leading-relaxed text-muted-foreground">
                      {option.description}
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
                固定摘要推送时间点（24 小时制 HH:mm）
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
                aria-label="新增固定推送时间点"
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
                placeholder="例如 20:30"
                className="h-8 max-w-44 font-mono text-xs tabular-nums"
              />
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={handleAddFixedTime}
                disabled={newFixedTime.trim().length === 0}
                className="h-8 gap-1 px-2.5 text-xs"
              >
                <PlusIcon className="size-3.5" aria-hidden="true" />
                添加时间点
              </Button>
            </div>

            {fixedTimeError && (
              <p id={ids.fixedTimeErr} role="alert" className="text-xs text-destructive">
                {fixedTimeError}
              </p>
            )}

            {activePolicy.digestFixedTimes.length > 0 ? (
              <div
                aria-label="已配置的固定推送时间点"
                className="flex flex-wrap items-center gap-1.5 pt-1"
              >
                {activePolicy.digestFixedTimes.map((timeStr) => (
                  <Badge
                    key={timeStr}
                    variant="secondary"
                    className="h-6 gap-1.5 rounded-md px-2 font-mono text-xs tabular-nums"
                  >
                    <span>{timeStr}</span>
                    <button
                      type="button"
                      aria-label={`移除推送时间 ${timeStr}`}
                      onClick={() => handleRemoveFixedTime(timeStr)}
                      className="rounded-xs text-muted-foreground hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
                    >
                      <XIcon className="size-3" aria-hidden="true" />
                    </button>
                  </Badge>
                ))}
              </div>
            ) : (
              <p className="rounded-md border border-dashed border-border px-3 py-2 text-xs text-muted-foreground">
                暂未设置固定时间点，将完全按上方合并间隔周期推送摘要。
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
                免打扰时段
              </CardTitle>
              <CardDescription className="text-xs">
                夜间或专注时段暂缓所有常规桌面通知，结束后自动补发汇总摘要。
              </CardDescription>
            </div>
            <Switch
              id={ids.quietEnabled}
              aria-label="启用免打扰时段"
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
                开始时间
              </label>
              <Input
                id={ids.quietStart}
                type="time"
                aria-label="免打扰开始时间"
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
              <label
                htmlFor={ids.quietEnd}
                className="block text-xs font-medium text-foreground"
              >
                结束时间
              </label>
              <Input
                id={ids.quietEnd}
                type="time"
                aria-label="免打扰结束时间"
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
            <ShieldCheckIcon
              className="size-4 text-muted-foreground"
              aria-hidden="true"
            />
            验证码穿透保护
          </CardTitle>
        </CardHeader>

        <CardContent className="space-y-3.5 px-4 py-0">
          <div className="flex items-start justify-between gap-3">
            <div className="min-w-0 space-y-0.5">
              <label
                htmlFor={ids.otpQuiet}
                className="block text-xs font-medium text-foreground"
              >
                验证码穿透免打扰时段
              </label>
              <p className="text-[11px] leading-relaxed text-muted-foreground">
                在免打扰时段内，登录校验码与金融风控验证码仍立刻触发系统通知。
              </p>
            </div>
            <Switch
              id={ids.otpQuiet}
              aria-label="验证码穿透免打扰时段"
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
                验证码穿透静默策略
              </label>
              <p className="text-[11px] leading-relaxed text-muted-foreground">
                即使发件人或目标分类默认设为静默，一次性验证码仍强制保持 Instant 秒达。
              </p>
            </div>
            <Switch
              id={ids.otpSilent}
              aria-label="验证码穿透静默策略"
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
              有未保存更改
            </Badge>
          ) : (
            <span className="text-muted-foreground">通知策略已同步生效</span>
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
            重置更改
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
                正在保存...
              </>
            ) : (
              "保存通知策略"
            )}
          </Button>
        </div>
      </div>
    </form>
  );
}
