import { useId, useMemo, useRef, useState, type FormEvent } from "react";
import {
  LayersIcon,
  Loader2Icon,
  RefreshCwIcon,
  RotateCcwIcon,
  ShieldAlertIcon,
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
import { Progress } from "@/components/ui/progress";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import { Switch } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import { toast } from "@/components/ui/toast";
import { formatHitRate, hitRateToPercent } from "@/lib/format";
import {
  useAiConfig,
  useProbeAiSlot,
  useSaveAiConfig,
} from "@/services/queries/ai-settings";
import {
  sanitizeCredentialError,
  useCredentials,
} from "@/services/queries/credentials";
import type {
  AiEngineConfig,
  AiRoutingStatus,
  AiSlotKind,
  DecisionSlotConfig,
  GenerativeSlotConfig,
} from "@/services/transport";
import { DecisionSlotCard } from "./decision-slot-card";
import { GenerativeSlotCard } from "./generative-slot-card";
import type { SlotProbeState } from "./slot-probe-bar";

const MAX_GLOBAL_PREFERENCE_PROMPT_CHARS = 4000;

const IDLE_PROBE_STATE: SlotProbeState = {
  status: "idle",
  result: null,
  error: null,
};

export interface AiEnginePanelProps {
  aiRoutingStatus?: AiRoutingStatus;
  onOpenCredentialsTab?: () => void;
}

function cloneConfig(config: AiEngineConfig): AiEngineConfig {
  return {
    decisionSlot: { ...config.decisionSlot },
    generativeSlot: {
      ...config.generativeSlot,
      cliExtraArgs: [...config.generativeSlot.cliExtraArgs],
    },
    globalPreferencePrompt: config.globalPreferencePrompt,
    otpBypassSilent: config.otpBypassSilent,
  };
}

function areConfigsEqual(a: AiEngineConfig, b: AiEngineConfig): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function clampThreshold(value: number): number {
  if (!Number.isFinite(value)) {
    return 0.75;
  }
  return Math.round(Math.min(1, Math.max(0, value)) * 100) / 100;
}

function normalizeOptionalString(value: string | null): string | null {
  const trimmed = value?.trim() ?? "";
  return trimmed.length > 0 ? trimmed : null;
}

function hasUnsavedDecisionSlotProbeChanges(
  draftSlot: DecisionSlotConfig,
  serverSlot: DecisionSlotConfig,
): boolean {
  return (
    draftSlot.enabled !== serverSlot.enabled ||
    draftSlot.provider !== serverSlot.provider ||
    draftSlot.endpoint.trim() !== serverSlot.endpoint.trim() ||
    normalizeOptionalString(draftSlot.credentialId) !==
      normalizeOptionalString(serverSlot.credentialId)
  );
}

function hasUnsavedGenerativeSlotProbeChanges(
  draftSlot: GenerativeSlotConfig,
  serverSlot: GenerativeSlotConfig,
): boolean {
  const draftArgs = draftSlot.cliExtraArgs.map((item) => item.trim()).filter(Boolean);
  const serverArgs = serverSlot.cliExtraArgs.map((item) => item.trim()).filter(Boolean);
  const argsChanged =
    draftArgs.length !== serverArgs.length ||
    draftArgs.some((arg, idx) => arg !== serverArgs[idx]);

  return (
    draftSlot.provider !== serverSlot.provider ||
    draftSlot.endpoint.trim() !== serverSlot.endpoint.trim() ||
    normalizeOptionalString(draftSlot.credentialId) !==
      normalizeOptionalString(serverSlot.credentialId) ||
    draftSlot.cliPreset !== serverSlot.cliPreset ||
    normalizeOptionalString(draftSlot.cliCommand) !==
      normalizeOptionalString(serverSlot.cliCommand) ||
    argsChanged
  );
}

export function AiEnginePanel({
  aiRoutingStatus,
  onOpenCredentialsTab,
}: AiEnginePanelProps) {
  const baseId = useId();
  const aiConfigQuery = useAiConfig();
  const credentialsQuery = useCredentials();
  const saveAiConfigMutation = useSaveAiConfig();
  const probeAiSlotMutation = useProbeAiSlot();

  const [draft, setDraft] = useState<AiEngineConfig | null>(null);
  const [saveError, setSaveError] = useState<string | null>(null);

  const [decisionProbe, setDecisionProbe] = useState<SlotProbeState>(IDLE_PROBE_STATE);
  const [generativeProbe, setGenerativeProbe] =
    useState<SlotProbeState>(IDLE_PROBE_STATE);
  const decisionProbeSeqRef = useRef(0);
  const generativeProbeSeqRef = useRef(0);

  const serverConfig = aiConfigQuery.data;
  const activeConfig = draft ?? serverConfig ?? null;
  const isDirty = Boolean(
    draft && serverConfig && !areConfigsEqual(draft, serverConfig),
  );

  const hasUnsavedDecisionProbeConfig = Boolean(
    draft &&
      serverConfig &&
      hasUnsavedDecisionSlotProbeChanges(draft.decisionSlot, serverConfig.decisionSlot),
  );

  const hasUnsavedGenerativeProbeConfig = Boolean(
    draft &&
      serverConfig &&
      hasUnsavedGenerativeSlotProbeChanges(
        draft.generativeSlot,
        serverConfig.generativeSlot,
      ),
  );

  const sortedCredentials = useMemo(() => {
    const items = credentialsQuery.data ?? [];
    return [...items].sort((a, b) => {
      if (a.kind === "aiApiKey" && b.kind !== "aiApiKey") {
        return -1;
      }
      if (a.kind !== "aiApiKey" && b.kind === "aiApiKey") {
        return 1;
      }
      return a.label.localeCompare(b.label, "zh-CN");
    });
  }, [credentialsQuery.data]);

  const invalidateSlotProbe = (slot: AiSlotKind) => {
    if (slot === "decision") {
      decisionProbeSeqRef.current += 1;
      setDecisionProbe(IDLE_PROBE_STATE);
    } else {
      generativeProbeSeqRef.current += 1;
      setGenerativeProbe(IDLE_PROBE_STATE);
    }
  };

  const updateDraft = (updater: (prev: AiEngineConfig) => AiEngineConfig) => {
    if (!activeConfig) {
      return;
    }
    setSaveError(null);
    setDraft(updater(cloneConfig(activeConfig)));
  };

  const handleReset = () => {
    setDraft(null);
    setSaveError(null);
    invalidateSlotProbe("decision");
    invalidateSlotProbe("generative");
  };

  const handleProbeSlot = async (slot: AiSlotKind) => {
    if (!activeConfig) {
      return;
    }
    if (slot === "decision" && hasUnsavedDecisionProbeConfig) {
      return;
    }
    if (slot === "generative" && hasUnsavedGenerativeProbeConfig) {
      return;
    }

    const seqRef = slot === "decision" ? decisionProbeSeqRef : generativeProbeSeqRef;
    const setProbeState = slot === "decision" ? setDecisionProbe : setGenerativeProbe;
    const modelOverride =
      slot === "decision"
        ? activeConfig.decisionSlot.model.trim() || null
        : activeConfig.generativeSlot.provider === "aiCli"
          ? null
          : activeConfig.generativeSlot.model.trim() || null;

    const seq = seqRef.current + 1;
    seqRef.current = seq;
    setProbeState({ status: "probing", result: null, error: null });

    try {
      const result = await probeAiSlotMutation.mutateAsync({
        slot,
        modelOverride,
      });
      if (seqRef.current !== seq) {
        return;
      }
      setProbeState({ status: "done", result, error: null });
    } catch (error) {
      if (seqRef.current !== seq) {
        return;
      }
      setProbeState({
        status: "error",
        result: null,
        error: sanitizeCredentialError(
          error,
          undefined,
          "槽位连通性测试失败，请检查配置后重试",
        ),
      });
    }
  };

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!activeConfig || saveAiConfigMutation.isPending) {
      return;
    }

    setSaveError(null);
    try {
      await saveAiConfigMutation.mutateAsync({
        decisionSlot: {
          ...activeConfig.decisionSlot,
          endpoint: activeConfig.decisionSlot.endpoint.trim(),
          model: activeConfig.decisionSlot.model.trim(),
          credentialId: activeConfig.decisionSlot.credentialId || null,
          confidenceThreshold: clampThreshold(
            activeConfig.decisionSlot.confidenceThreshold,
          ),
        },
        generativeSlot: {
          ...activeConfig.generativeSlot,
          endpoint: activeConfig.generativeSlot.endpoint.trim(),
          model: activeConfig.generativeSlot.model.trim(),
          credentialId: activeConfig.generativeSlot.credentialId || null,
          cliCommand: activeConfig.generativeSlot.cliCommand?.trim() || null,
          cliExtraArgs: activeConfig.generativeSlot.cliExtraArgs
            .map((item) => item.trim())
            .filter(Boolean),
        },
        globalPreferencePrompt: activeConfig.globalPreferencePrompt.slice(
          0,
          MAX_GLOBAL_PREFERENCE_PROMPT_CHARS,
        ),
        otpBypassSilent: activeConfig.otpBypassSilent,
      });
      setDraft(null);
      toast.add({
        type: "success",
        title: "AI 引擎配置已保存",
        description: "双槽位路由参数与全局偏好已同步至本地守护进程。",
      });
    } catch (error) {
      setSaveError(
        sanitizeCredentialError(error, undefined, "保存 AI 引擎配置失败，请稍后重试"),
      );
    }
  };

  if (aiConfigQuery.isLoading) {
    return (
      <div className="space-y-4" role="status" aria-label="AI 引擎配置加载中">
        <Skeleton className="h-20 w-full rounded-xl" />
        <Skeleton className="h-56 w-full rounded-xl" />
        <Skeleton className="h-56 w-full rounded-xl" />
      </div>
    );
  }

  if (aiConfigQuery.error || !activeConfig) {
    return (
      <Alert variant="destructive">
        <AlertTitle>AI 引擎配置读取失败</AlertTitle>
        <AlertDescription className="mt-1 space-y-2">
          <p>
            {sanitizeCredentialError(
              aiConfigQuery.error,
              undefined,
              "无法读取本地 AI 引擎配置，请检查守护进程连接。",
            )}
          </p>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => void aiConfigQuery.refetch()}
          >
            <RefreshCwIcon className="size-3.5" aria-hidden="true" />
            重新加载
          </Button>
        </AlertDescription>
      </Alert>
    );
  }

  const hitRatePercent = aiRoutingStatus
    ? Math.round(hitRateToPercent(aiRoutingStatus.l0HitRate30d))
    : 0;
  const globalPromptId = `${baseId}-global-prompt`;
  const otpBypassSilentId = `${baseId}-otp-bypass-silent`;

  return (
    <form onSubmit={handleSubmit} className="space-y-4">
      {aiRoutingStatus && (
        <Card className="gap-2.5 bg-muted/30 py-3.5 shadow-none">
          <CardHeader className="px-4 py-0">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <CardTitle className="flex items-center gap-1.5 text-xs font-medium text-foreground">
                <LayersIcon
                  className="size-3.5 text-muted-foreground"
                  aria-hidden="true"
                />
                近 30 天 L0 本地规则拦截率
              </CardTitle>
              <span className="text-xs font-semibold tabular-nums text-foreground">
                {formatHitRate(aiRoutingStatus.l0HitRate30d)} · AI 调用{" "}
                {aiRoutingStatus.aiCalls30d} 次
              </span>
            </div>
          </CardHeader>
          <CardContent className="space-y-1.5 px-4 py-0">
            <Progress
              value={hitRatePercent}
              aria-label="近 30 天 L0 本地规则拦截率"
            />
            <p className="text-[11px] text-muted-foreground">
              当前生效路由：{aiRoutingStatus.decisionProvider} /{" "}
              {aiRoutingStatus.generativeProvider}
            </p>
          </CardContent>
        </Card>
      )}

      {saveError && (
        <Alert variant="destructive">
          <AlertTitle>保存配置失败</AlertTitle>
          <AlertDescription>{saveError}</AlertDescription>
        </Alert>
      )}

      <DecisionSlotCard
        baseId={baseId}
        slot={activeConfig.decisionSlot}
        credentials={sortedCredentials}
        probe={decisionProbe}
        hasUnsavedSlotChanges={hasUnsavedDecisionProbeConfig}
        onChange={(nextSlot, shouldInvalidateProbe) => {
          if (shouldInvalidateProbe) {
            invalidateSlotProbe("decision");
          }
          updateDraft((prev) => ({ ...prev, decisionSlot: nextSlot }));
        }}
        onProbe={() => void handleProbeSlot("decision")}
        onOpenCredentialsTab={onOpenCredentialsTab}
      />

      <GenerativeSlotCard
        baseId={baseId}
        slot={activeConfig.generativeSlot}
        credentials={sortedCredentials}
        probe={generativeProbe}
        hasUnsavedSlotChanges={hasUnsavedGenerativeProbeConfig}
        onChange={(nextSlot, shouldInvalidateProbe) => {
          if (shouldInvalidateProbe) {
            invalidateSlotProbe("generative");
          }
          updateDraft((prev) => ({ ...prev, generativeSlot: nextSlot }));
        }}
        onProbe={() => void handleProbeSlot("generative")}
        onOpenCredentialsTab={onOpenCredentialsTab}
      />

      <Card className="gap-3.5 py-4 shadow-none">
        <CardHeader className="px-4 py-0">
          <CardTitle className="text-sm font-semibold">
            全局偏好提示词与安全护栏
          </CardTitle>
          <CardDescription className="text-xs">
            偏好文本原样透传给 Rust 侧{" "}
            <code className="font-mono text-[11px]">crates/tuulik-ai</code>{" "}
            引擎使用，前端不执行任何 Prompt 拼接。
          </CardDescription>
        </CardHeader>

        <CardContent className="space-y-3.5 px-4 py-0">
          <div className="space-y-1.5">
            <div className="flex items-center justify-between gap-2">
              <label
                htmlFor={globalPromptId}
                className="block text-xs font-medium text-foreground"
              >
                全局分类与提醒偏好说明
              </label>
              <span
                aria-label="全局偏好提示词字数"
                className="text-[11px] tabular-nums text-muted-foreground"
              >
                {activeConfig.globalPreferencePrompt.length} /{" "}
                {MAX_GLOBAL_PREFERENCE_PROMPT_CHARS}
              </span>
            </div>
            <Textarea
              id={globalPromptId}
              aria-label="全局分类与提醒偏好说明"
              maxLength={MAX_GLOBAL_PREFERENCE_PROMPT_CHARS}
              value={activeConfig.globalPreferencePrompt}
              onChange={(event) => {
                const value = event.target.value;
                updateDraft((prev) => ({
                  ...prev,
                  globalPreferencePrompt: value,
                }));
              }}
              rows={3}
              placeholder="例如：银行账单与发票统一归入财务；来自核心团队的 PR 评审保持 Digest 摘要；促销推广默认静默。"
              className="text-xs leading-relaxed"
            />
          </div>

          <Separator />

          <div className="flex items-start justify-between gap-3">
            <div className="min-w-0 space-y-0.5">
              <label
                htmlFor={otpBypassSilentId}
                className="flex items-center gap-1.5 text-xs font-medium text-foreground"
              >
                <ShieldAlertIcon
                  className="size-3.5 text-rose-600 dark:text-rose-400"
                  aria-hidden="true"
                />
                一次性验证码穿透静默策略
              </label>
              <p className="text-[11px] leading-relaxed text-muted-foreground">
                开启后，即使来源发件人或目标分类设为静默，登录与安全验证码仍保持 Instant 秒达提醒。
              </p>
            </div>
            <Switch
              id={otpBypassSilentId}
              aria-label="一次性验证码穿透静默策略"
              checked={activeConfig.otpBypassSilent}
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

      <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-border bg-muted/35 px-4 py-3">
        <div className="flex items-center gap-2 text-xs">
          {isDirty ? (
            <Badge
              variant="outline"
              className="border-amber-500/40 bg-amber-500/10 text-amber-800 dark:border-amber-400/35 dark:text-amber-200"
            >
              有未保存更改
            </Badge>
          ) : (
            <span className="text-muted-foreground">当前配置已与守护进程同步</span>
          )}
        </div>
        <div className="flex items-center gap-2">
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={!isDirty || saveAiConfigMutation.isPending}
            onClick={handleReset}
            className="h-8 gap-1.5 text-xs"
          >
            <RotateCcwIcon className="size-3.5" aria-hidden="true" />
            重置更改
          </Button>
          <Button
            type="submit"
            size="sm"
            disabled={!isDirty || saveAiConfigMutation.isPending}
            className="h-8 gap-1.5 text-xs"
          >
            {saveAiConfigMutation.isPending ? (
              <>
                <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
                正在保存...
              </>
            ) : (
              "保存 AI 配置"
            )}
          </Button>
        </div>
      </div>
    </form>
  );
}
