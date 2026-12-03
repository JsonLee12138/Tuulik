import { useId, useMemo, useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import {
  ActivityIcon,
  CheckCircle2Icon,
  ChevronDownIcon,
  KeyRoundIcon,
  LayersIcon,
  Loader2Icon,
  PlusIcon,
  RefreshCwIcon,
  RotateCcwIcon,
  ShieldAlertIcon,
  SparklesIcon,
  TerminalIcon,
  XCircleIcon,
  XIcon,
  ZapIcon,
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
import { Progress } from "@/components/ui/progress";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import { Switch } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import { toast } from "@/components/ui/toast";
import {
  AI_CLI_PRESET_OPTIONS,
  DECISION_PROVIDER_OPTIONS,
  GENERATIVE_PROVIDER_OPTIONS,
  formatHitRate,
  formatLatencyMs,
  getCredentialKindLabel,
  hitRateToPercent,
} from "@/lib/format";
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
  AiCliPreset,
  AiEngineConfig,
  AiProbeResult,
  AiRoutingStatus,
  AiSlotKind,
  DecisionProvider,
  GenerativeProvider,
} from "@/services/transport";

export interface AiEnginePanelProps {
  aiRoutingStatus?: AiRoutingStatus;
  onOpenCredentialsTab?: () => void;
}

interface SlotProbeState {
  status: "idle" | "probing" | "done" | "error";
  result: AiProbeResult | null;
  error: string | null;
}

const IDLE_PROBE_STATE: SlotProbeState = {
  status: "idle",
  result: null,
  error: null,
};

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
  const [newCliArg, setNewCliArg] = useState("");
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
    setNewCliArg("");
    setSaveError(null);
    invalidateSlotProbe("decision");
    invalidateSlotProbe("generative");
  };

  const handleDecisionProviderChange = (provider: DecisionProvider) => {
    invalidateSlotProbe("decision");
    updateDraft((prev) => ({
      ...prev,
      decisionSlot: {
        ...prev.decisionSlot,
        provider,
        enabled: provider === "disabled" ? false : true,
      },
    }));
  };

  const handleGenerativeProviderChange = (provider: GenerativeProvider) => {
    invalidateSlotProbe("generative");
    updateDraft((prev) => {
      const nextSlot = {
        ...prev.generativeSlot,
        provider,
      };
      if (provider === "aiCli") {
        const preset = nextSlot.cliPreset ?? "agy";
        const defaultCmd =
          AI_CLI_PRESET_OPTIONS.find((item) => item.value === preset)
            ?.defaultCommand ?? "";
        nextSlot.cliPreset = preset;
        nextSlot.cliCommand = nextSlot.cliCommand || defaultCmd || null;
      }
      return {
        ...prev,
        generativeSlot: nextSlot,
      };
    });
  };

  const handleCliPresetChange = (preset: AiCliPreset) => {
    invalidateSlotProbe("generative");
    updateDraft((prev) => {
      const prevDefault = AI_CLI_PRESET_OPTIONS.find(
        (item) => item.value === prev.generativeSlot.cliPreset,
      )?.defaultCommand;
      const nextDefault =
        AI_CLI_PRESET_OPTIONS.find((item) => item.value === preset)?.defaultCommand ??
        "";
      const currentCmd = prev.generativeSlot.cliCommand?.trim() ?? "";
      const shouldReplaceCommand =
        preset !== "custom" && (currentCmd.length === 0 || currentCmd === prevDefault);
      return {
        ...prev,
        generativeSlot: {
          ...prev.generativeSlot,
          cliPreset: preset,
          cliCommand: shouldReplaceCommand
            ? nextDefault || null
            : prev.generativeSlot.cliCommand,
        },
      };
    });
  };

  const handleAddCliArg = () => {
    const trimmed = newCliArg.trim();
    if (!trimmed) {
      return;
    }
    updateDraft((prev) => ({
      ...prev,
      generativeSlot: {
        ...prev.generativeSlot,
        cliExtraArgs: [...prev.generativeSlot.cliExtraArgs, trimmed],
      },
    }));
    setNewCliArg("");
  };

  const handleCliArgKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Enter") {
      event.preventDefault();
      handleAddCliArg();
    }
  };

  const handleRemoveCliArg = (indexToRemove: number) => {
    updateDraft((prev) => ({
      ...prev,
      generativeSlot: {
        ...prev.generativeSlot,
        cliExtraArgs: prev.generativeSlot.cliExtraArgs.filter(
          (_, idx) => idx !== indexToRemove,
        ),
      },
    }));
  };

  const handleProbeSlot = async (slot: AiSlotKind) => {
    if (!activeConfig) {
      return;
    }
    const seqRef = slot === "decision" ? decisionProbeSeqRef : generativeProbeSeqRef;
    const setProbeState = slot === "decision" ? setDecisionProbe : setGenerativeProbe;
    const currentModel =
      slot === "decision"
        ? activeConfig.decisionSlot.model.trim()
        : activeConfig.generativeSlot.model.trim();

    const seq = seqRef.current + 1;
    seqRef.current = seq;
    setProbeState({ status: "probing", result: null, error: null });

    try {
      const result = await probeAiSlotMutation.mutateAsync({
        slot,
        modelOverride: currentModel.length > 0 ? currentModel : null,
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
        globalPreferencePrompt: activeConfig.globalPreferencePrompt,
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

  const decision = activeConfig.decisionSlot;
  const generative = activeConfig.generativeSlot;
  const isDecisionActive = decision.enabled && decision.provider !== "disabled";
  const hitRatePercent = aiRoutingStatus
    ? Math.round(hitRateToPercent(aiRoutingStatus.l0HitRate30d))
    : 0;

  const hasSavedDecisionCred =
    Boolean(decision.credentialId) &&
    !sortedCredentials.some((cred) => cred.id === decision.credentialId);
  const hasSavedGenCred =
    Boolean(generative.credentialId) &&
    !sortedCredentials.some((cred) => cred.id === generative.credentialId);

  const ids = {
    decisionEnabled: `${baseId}-decision-enabled`,
    decisionProvider: `${baseId}-decision-provider`,
    decisionEndpoint: `${baseId}-decision-endpoint`,
    decisionModel: `${baseId}-decision-model`,
    decisionCredential: `${baseId}-decision-credential`,
    decisionThresholdRange: `${baseId}-decision-threshold-range`,
    decisionThresholdNumber: `${baseId}-decision-threshold-number`,
    genProvider: `${baseId}-gen-provider`,
    genEndpoint: `${baseId}-gen-endpoint`,
    genModel: `${baseId}-gen-model`,
    genCredential: `${baseId}-gen-credential`,
    genCliPreset: `${baseId}-gen-cli-preset`,
    genCliCommand: `${baseId}-gen-cli-command`,
    genCliArgInput: `${baseId}-gen-cli-arg`,
    globalPrompt: `${baseId}-global-prompt`,
    otpBypassSilent: `${baseId}-otp-bypass-silent`,
  };

  return (
    <form onSubmit={handleSubmit} className="space-y-4">
      {/* Live L0 Hit-Rate & Routing Summary Strip */}
      {aiRoutingStatus && (
        <Card className="gap-2.5 bg-muted/30 py-3.5 shadow-none">
          <CardHeader className="px-4 py-0">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <CardTitle className="flex items-center gap-1.5 text-xs font-medium text-foreground">
                <LayersIcon className="size-3.5 text-muted-foreground" aria-hidden="true" />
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

      {/* System 1: DecisionSlot */}
      <Card className="gap-3.5 py-4 shadow-none">
        <CardHeader className="px-4 py-0">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="space-y-0.5">
              <CardTitle className="flex items-center gap-2 text-sm font-semibold">
                <ActivityIcon
                  className="size-4 text-muted-foreground"
                  aria-hidden="true"
                />
                L1 DecisionSlot · System 1 快速决策
              </CardTitle>
              <CardDescription className="text-xs">
                毫秒级结构化分类、实时性研判与置信度评分；本地 Laya 模式下正文不出本机。
              </CardDescription>
            </div>
            <div className="flex items-center gap-2">
              <label
                htmlFor={ids.decisionEnabled}
                className="text-xs text-muted-foreground"
              >
                {isDecisionActive ? "已启用" : "已关闭"}
              </label>
              <Switch
                id={ids.decisionEnabled}
                aria-label="启用 System 1 快速决策槽位"
                checked={isDecisionActive}
                onCheckedChange={(checked) => {
                  invalidateSlotProbe("decision");
                  updateDraft((prev) => ({
                    ...prev,
                    decisionSlot: {
                      ...prev.decisionSlot,
                      enabled: checked,
                      provider:
                        checked && prev.decisionSlot.provider === "disabled"
                          ? "layaLocal"
                          : prev.decisionSlot.provider,
                    },
                  }));
                }}
              />
            </div>
          </div>
        </CardHeader>

        <CardContent className="space-y-3.5 px-4 py-0">
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div className="space-y-1.5">
              <label
                htmlFor={ids.decisionProvider}
                className="block text-xs font-medium text-foreground"
              >
                决策提供方
              </label>
              <div className="relative">
                <select
                  id={ids.decisionProvider}
                  aria-label="System 1 决策提供方"
                  value={decision.provider}
                  onChange={(event) =>
                    handleDecisionProviderChange(
                      event.target.value as DecisionProvider,
                    )
                  }
                  className="h-8 w-full min-w-0 appearance-none rounded-lg border border-input bg-transparent py-1 pr-8 pl-2.5 text-xs text-foreground transition-colors outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 dark:bg-input/30"
                >
                  {DECISION_PROVIDER_OPTIONS.map((option) => (
                    <option key={option.value} value={option.value}>
                      {option.label}
                    </option>
                  ))}
                </select>
                <ChevronDownIcon
                  className="pointer-events-none absolute top-1/2 right-2.5 size-3.5 -translate-y-1/2 text-muted-foreground"
                  aria-hidden="true"
                />
              </div>
            </div>

            <div className="space-y-1.5">
              <div className="flex items-center justify-between gap-2">
                <label
                  htmlFor={ids.decisionCredential}
                  className="block text-xs font-medium text-foreground"
                >
                  关联凭据（仅引用 ID）
                </label>
                {onOpenCredentialsTab && (
                  <button
                    type="button"
                    onClick={onOpenCredentialsTab}
                    className="inline-flex items-center gap-1 text-[11px] text-muted-foreground underline-offset-2 hover:text-foreground hover:underline"
                  >
                    <KeyRoundIcon className="size-3" aria-hidden="true" />
                    管理凭据
                  </button>
                )}
              </div>
              <div className="relative">
                <select
                  id={ids.decisionCredential}
                  aria-label="System 1 关联凭据"
                  value={decision.credentialId ?? ""}
                  disabled={!isDecisionActive}
                  onChange={(event) =>
                    updateDraft((prev) => ({
                      ...prev,
                      decisionSlot: {
                        ...prev.decisionSlot,
                        credentialId: event.target.value || null,
                      },
                    }))
                  }
                  className="h-8 w-full min-w-0 appearance-none rounded-lg border border-input bg-transparent py-1 pr-8 pl-2.5 text-xs text-foreground transition-colors outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-50 dark:bg-input/30"
                >
                  <option value="">不关联凭据（本地免密钥）</option>
                  {hasSavedDecisionCred && decision.credentialId && (
                    <option value={decision.credentialId}>
                      {decision.credentialId}（已配置引用）
                    </option>
                  )}
                  {sortedCredentials.map((cred) => (
                    <option key={cred.id} value={cred.id}>
                      {cred.label} · {getCredentialKindLabel(cred.kind)} ({cred.id})
                    </option>
                  ))}
                </select>
                <ChevronDownIcon
                  className="pointer-events-none absolute top-1/2 right-2.5 size-3.5 -translate-y-1/2 text-muted-foreground"
                  aria-hidden="true"
                />
              </div>
            </div>
          </div>

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div className="space-y-1.5">
              <label
                htmlFor={ids.decisionEndpoint}
                className="block text-xs font-medium text-foreground"
              >
                服务端点
              </label>
              <Input
                id={ids.decisionEndpoint}
                aria-label="System 1 服务端点"
                value={decision.endpoint}
                disabled={!isDecisionActive}
                onChange={(event) => {
                  invalidateSlotProbe("decision");
                  const value = event.target.value;
                  updateDraft((prev) => ({
                    ...prev,
                    decisionSlot: { ...prev.decisionSlot, endpoint: value },
                  }));
                }}
                placeholder="http://127.0.0.1:18420/v1"
                spellCheck={false}
                className="text-xs"
              />
            </div>

            <div className="space-y-1.5">
              <label
                htmlFor={ids.decisionModel}
                className="block text-xs font-medium text-foreground"
              >
                模型标识
              </label>
              <Input
                id={ids.decisionModel}
                aria-label="System 1 模型标识"
                value={decision.model}
                disabled={!isDecisionActive}
                onChange={(event) => {
                  const value = event.target.value;
                  updateDraft((prev) => ({
                    ...prev,
                    decisionSlot: { ...prev.decisionSlot, model: value },
                  }));
                }}
                placeholder="laya-triage-1.5b-q4"
                spellCheck={false}
                className="text-xs"
              />
            </div>
          </div>

          {/* Confidence Threshold Slider + Numeric Input */}
          <div className="space-y-1.5">
            <div className="flex items-center justify-between gap-2">
              <label
                htmlFor={ids.decisionThresholdNumber}
                className="text-xs font-medium text-foreground"
              >
                置信度阈值（低于该值自动升级至 System 2）
              </label>
              <span className="text-xs font-semibold tabular-nums text-foreground">
                {decision.confidenceThreshold.toFixed(2)}
              </span>
            </div>
            <div className="flex items-center gap-3">
              <input
                id={ids.decisionThresholdRange}
                type="range"
                min={0}
                max={1}
                step={0.05}
                disabled={!isDecisionActive}
                aria-label="System 1 置信度阈值滑块"
                value={decision.confidenceThreshold}
                onChange={(event) => {
                  const next = clampThreshold(Number(event.target.value));
                  updateDraft((prev) => ({
                    ...prev,
                    decisionSlot: {
                      ...prev.decisionSlot,
                      confidenceThreshold: next,
                    },
                  }));
                }}
                className="h-2 flex-1 cursor-pointer accent-foreground disabled:cursor-not-allowed disabled:opacity-50"
              />
              <Input
                id={ids.decisionThresholdNumber}
                type="number"
                min={0}
                max={1}
                step={0.05}
                disabled={!isDecisionActive}
                aria-label="System 1 置信度阈值数值"
                value={decision.confidenceThreshold}
                onChange={(event) => {
                  const parsed = Number(event.target.value);
                  if (Number.isNaN(parsed)) {
                    return;
                  }
                  const next = clampThreshold(parsed);
                  updateDraft((prev) => ({
                    ...prev,
                    decisionSlot: {
                      ...prev.decisionSlot,
                      confidenceThreshold: next,
                    },
                  }));
                }}
                className="h-8 w-20 text-right text-xs tabular-nums"
              />
            </div>
          </div>

          {/* Decision Slot Probe Bar */}
          <div className="space-y-2 rounded-lg border border-border bg-muted/25 p-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="text-xs text-muted-foreground">
                连通性探针与延迟测速
              </span>
              <Button
                type="button"
                variant="outline"
                size="xs"
                disabled={decisionProbe.status === "probing"}
                onClick={() => void handleProbeSlot("decision")}
                aria-label="测试 System 1 连接与测速"
                className="h-7 gap-1.5 px-2.5 text-xs"
              >
                {decisionProbe.status === "probing" ? (
                  <>
                    <Loader2Icon className="size-3 animate-spin" aria-hidden="true" />
                    测速中...
                  </>
                ) : (
                  <>
                    <ZapIcon className="size-3" aria-hidden="true" />
                    测试连接与测速
                  </>
                )}
              </Button>
            </div>

            <ProbeResultView
              slot="decision"
              probe={decisionProbe}
              selectedModel={decision.model}
              onSelectModel={(model) =>
                updateDraft((prev) => ({
                  ...prev,
                  decisionSlot: { ...prev.decisionSlot, model },
                }))
              }
            />
          </div>
        </CardContent>
      </Card>

      {/* System 2: GenerativeSlot */}
      <Card className="gap-3.5 py-4 shadow-none">
        <CardHeader className="px-4 py-0">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="space-y-0.5">
              <CardTitle className="flex items-center gap-2 text-sm font-semibold">
                <SparklesIcon
                  className="size-4 text-muted-foreground"
                  aria-hidden="true"
                />
                L2 GenerativeSlot · System 2 生成式模型
              </CardTitle>
              <CardDescription className="text-xs">
                负责低置信度深度研判、语义纠错与蒸馏摘要；支持直连 API、Ollama 与桌面本地 AI CLI。
              </CardDescription>
            </div>
            <Badge variant="outline" className="rounded-sm text-[11px]">
              {generative.provider === "aiCli" ? "桌面 CLI 轨" : "直连 API 轨"}
            </Badge>
          </div>
        </CardHeader>

        <CardContent className="space-y-3.5 px-4 py-0">
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div className="space-y-1.5">
              <label
                htmlFor={ids.genProvider}
                className="block text-xs font-medium text-foreground"
              >
                生成式提供方
              </label>
              <div className="relative">
                <select
                  id={ids.genProvider}
                  aria-label="System 2 生成式提供方"
                  value={generative.provider}
                  onChange={(event) =>
                    handleGenerativeProviderChange(
                      event.target.value as GenerativeProvider,
                    )
                  }
                  className="h-8 w-full min-w-0 appearance-none rounded-lg border border-input bg-transparent py-1 pr-8 pl-2.5 text-xs text-foreground transition-colors outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 dark:bg-input/30"
                >
                  {GENERATIVE_PROVIDER_OPTIONS.map((option) => (
                    <option key={option.value} value={option.value}>
                      {option.label}
                    </option>
                  ))}
                </select>
                <ChevronDownIcon
                  className="pointer-events-none absolute top-1/2 right-2.5 size-3.5 -translate-y-1/2 text-muted-foreground"
                  aria-hidden="true"
                />
              </div>
            </div>

            {generative.provider === "aiCli" ? (
              <div className="space-y-1.5">
                <label
                  htmlFor={ids.genCliPreset}
                  className="block text-xs font-medium text-foreground"
                >
                  CLI 工具预设
                </label>
                <div className="relative">
                  <select
                    id={ids.genCliPreset}
                    aria-label="AI CLI 预设"
                    value={generative.cliPreset ?? "custom"}
                    onChange={(event) =>
                      handleCliPresetChange(event.target.value as AiCliPreset)
                    }
                    className="h-8 w-full min-w-0 appearance-none rounded-lg border border-input bg-transparent py-1 pr-8 pl-2.5 text-xs text-foreground transition-colors outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 dark:bg-input/30"
                  >
                    {AI_CLI_PRESET_OPTIONS.map((option) => (
                      <option key={option.value} value={option.value}>
                        {option.label}
                      </option>
                    ))}
                  </select>
                  <ChevronDownIcon
                    className="pointer-events-none absolute top-1/2 right-2.5 size-3.5 -translate-y-1/2 text-muted-foreground"
                    aria-hidden="true"
                  />
                </div>
              </div>
            ) : (
              <div className="space-y-1.5">
                <div className="flex items-center justify-between gap-2">
                  <label
                    htmlFor={ids.genCredential}
                    className="block text-xs font-medium text-foreground"
                  >
                    关联凭据（仅引用 ID）
                  </label>
                  {onOpenCredentialsTab && (
                    <button
                      type="button"
                      onClick={onOpenCredentialsTab}
                      className="inline-flex items-center gap-1 text-[11px] text-muted-foreground underline-offset-2 hover:text-foreground hover:underline"
                    >
                      <KeyRoundIcon className="size-3" aria-hidden="true" />
                      管理凭据
                    </button>
                  )}
                </div>
                <div className="relative">
                  <select
                    id={ids.genCredential}
                    aria-label="System 2 关联凭据"
                    value={generative.credentialId ?? ""}
                    onChange={(event) =>
                      updateDraft((prev) => ({
                        ...prev,
                        generativeSlot: {
                          ...prev.generativeSlot,
                          credentialId: event.target.value || null,
                        },
                      }))
                    }
                    className="h-8 w-full min-w-0 appearance-none rounded-lg border border-input bg-transparent py-1 pr-8 pl-2.5 text-xs text-foreground transition-colors outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 dark:bg-input/30"
                  >
                    <option value="">不关联凭据（Ollama / 本地免密钥）</option>
                    {hasSavedGenCred && generative.credentialId && (
                      <option value={generative.credentialId}>
                        {generative.credentialId}（已配置引用）
                      </option>
                    )}
                    {sortedCredentials.map((cred) => (
                      <option key={cred.id} value={cred.id}>
                        {cred.label} · {getCredentialKindLabel(cred.kind)} ({cred.id})
                      </option>
                    ))}
                  </select>
                  <ChevronDownIcon
                    className="pointer-events-none absolute top-1/2 right-2.5 size-3.5 -translate-y-1/2 text-muted-foreground"
                    aria-hidden="true"
                  />
                </div>
              </div>
            )}
          </div>

          {generative.provider === "aiCli" ? (
            <div className="space-y-3">
              <div className="space-y-1.5">
                <label
                  htmlFor={ids.genCliCommand}
                  className="block text-xs font-medium text-foreground"
                >
                  CLI 命令路径或名称
                </label>
                <Input
                  id={ids.genCliCommand}
                  aria-label="AI CLI 命令路径"
                  value={generative.cliCommand ?? ""}
                  onChange={(event) => {
                    invalidateSlotProbe("generative");
                    const value = event.target.value;
                    updateDraft((prev) => ({
                      ...prev,
                      generativeSlot: {
                        ...prev.generativeSlot,
                        cliCommand: value || null,
                      },
                    }));
                  }}
                  placeholder="例如 agy / codex / /usr/local/bin/my-ai-cli"
                  spellCheck={false}
                  className="font-mono text-xs"
                />
              </div>

              <div className="space-y-1.5">
                <label
                  htmlFor={ids.genCliArgInput}
                  className="flex items-center gap-1.5 text-xs font-medium text-foreground"
                >
                  <TerminalIcon className="size-3.5 text-muted-foreground" aria-hidden="true" />
                  附加命令行参数（按参数逐项传入，避免 Shell 拼接）
                </label>
                <div className="flex items-center gap-2">
                  <Input
                    id={ids.genCliArgInput}
                    aria-label="新增 CLI 附加参数"
                    value={newCliArg}
                    onChange={(event) => setNewCliArg(event.target.value)}
                    onKeyDown={handleCliArgKeyDown}
                    placeholder="例如 --model 或 --json，按回车添加"
                    spellCheck={false}
                    className="font-mono text-xs"
                  />
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    onClick={handleAddCliArg}
                    disabled={newCliArg.trim().length === 0}
                    className="h-8 shrink-0 gap-1 px-2.5 text-xs"
                  >
                    <PlusIcon className="size-3.5" aria-hidden="true" />
                    添加参数
                  </Button>
                </div>

                {generative.cliExtraArgs.length > 0 ? (
                  <div className="flex flex-wrap items-center gap-1.5 pt-1">
                    {generative.cliExtraArgs.map((arg, index) => (
                      <Badge
                        key={`${arg}-${index}`}
                        variant="secondary"
                        className="h-6 gap-1 rounded-md px-2 font-mono text-[11px]"
                      >
                        <span>{arg}</span>
                        <button
                          type="button"
                          aria-label={`移除参数 ${arg}`}
                          onClick={() => handleRemoveCliArg(index)}
                          className="rounded-xs text-muted-foreground hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
                        >
                          <XIcon className="size-3" aria-hidden="true" />
                        </button>
                      </Badge>
                    ))}
                  </div>
                ) : (
                  <p className="text-[11px] text-muted-foreground">
                    当前无附加参数；命令将由 Rust 端以安全参数数组方式拉起。
                  </p>
                )}
              </div>
            </div>
          ) : (
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <div className="space-y-1.5">
                <label
                  htmlFor={ids.genEndpoint}
                  className="block text-xs font-medium text-foreground"
                >
                  API 端点
                </label>
                <Input
                  id={ids.genEndpoint}
                  aria-label="System 2 API 端点"
                  value={generative.endpoint}
                  onChange={(event) => {
                    invalidateSlotProbe("generative");
                    const value = event.target.value;
                    updateDraft((prev) => ({
                      ...prev,
                      generativeSlot: { ...prev.generativeSlot, endpoint: value },
                    }));
                  }}
                  placeholder={
                    generative.provider === "ollama"
                      ? "http://127.0.0.1:11434/v1"
                      : "https://api.openai.com/v1"
                  }
                  spellCheck={false}
                  className="text-xs"
                />
              </div>

              <div className="space-y-1.5">
                <label
                  htmlFor={ids.genModel}
                  className="block text-xs font-medium text-foreground"
                >
                  模型标识
                </label>
                <Input
                  id={ids.genModel}
                  aria-label="System 2 模型标识"
                  value={generative.model}
                  onChange={(event) => {
                    const value = event.target.value;
                    updateDraft((prev) => ({
                      ...prev,
                      generativeSlot: { ...prev.generativeSlot, model: value },
                    }));
                  }}
                  placeholder="gpt-4.1-mini"
                  spellCheck={false}
                  className="text-xs"
                />
              </div>
            </div>
          )}

          {/* Generative Slot Probe Bar */}
          <div className="space-y-2 rounded-lg border border-border bg-muted/25 p-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="text-xs text-muted-foreground">
                连通性探针与延迟测速
              </span>
              <Button
                type="button"
                variant="outline"
                size="xs"
                disabled={generativeProbe.status === "probing"}
                onClick={() => void handleProbeSlot("generative")}
                aria-label="测试 System 2 连接与测速"
                className="h-7 gap-1.5 px-2.5 text-xs"
              >
                {generativeProbe.status === "probing" ? (
                  <>
                    <Loader2Icon className="size-3 animate-spin" aria-hidden="true" />
                    测速中...
                  </>
                ) : (
                  <>
                    <ZapIcon className="size-3" aria-hidden="true" />
                    测试连接与测速
                  </>
                )}
              </Button>
            </div>

            <ProbeResultView
              slot="generative"
              probe={generativeProbe}
              selectedModel={generative.model}
              onSelectModel={(model) =>
                updateDraft((prev) => ({
                  ...prev,
                  generativeSlot: { ...prev.generativeSlot, model },
                }))
              }
            />
          </div>
        </CardContent>
      </Card>

      {/* Global Preference Prompt & OTP Safety Toggle */}
      <Card className="gap-3.5 py-4 shadow-none">
        <CardHeader className="px-4 py-0">
          <CardTitle className="text-sm font-semibold">
            全局偏好提示词与安全护栏
          </CardTitle>
          <CardDescription className="text-xs">
            偏好文本原样透传给 Rust 侧 <code className="font-mono text-[11px]">crates/tuulik-ai</code> 引擎使用，前端不执行任何 Prompt 拼接。
          </CardDescription>
        </CardHeader>

        <CardContent className="space-y-3.5 px-4 py-0">
          <div className="space-y-1.5">
            <label
              htmlFor={ids.globalPrompt}
              className="block text-xs font-medium text-foreground"
            >
              全局分类与提醒偏好说明
            </label>
            <Textarea
              id={ids.globalPrompt}
              aria-label="全局分类与提醒偏好说明"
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
                htmlFor={ids.otpBypassSilent}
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
              id={ids.otpBypassSilent}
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

      {/* Save Action Bar */}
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

interface ProbeResultViewProps {
  slot: AiSlotKind;
  probe: SlotProbeState;
  selectedModel: string;
  onSelectModel: (model: string) => void;
}

function ProbeResultView({
  slot,
  probe,
  selectedModel,
  onSelectModel,
}: ProbeResultViewProps) {
  if (probe.status === "idle") {
    return null;
  }

  if (probe.status === "probing") {
    return (
      <div
        role="status"
        aria-live="polite"
        className="flex items-center gap-2 text-xs text-muted-foreground"
      >
        <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
        <span>正在检测 {slot === "decision" ? "System 1" : "System 2"} 槽位连通性与延迟...</span>
      </div>
    );
  }

  if (probe.status === "error" || !probe.result) {
    return (
      <div
        role="alert"
        className="flex items-start gap-2 rounded-md border border-destructive/30 bg-destructive/5 px-2.5 py-2 text-xs text-destructive"
      >
        <XCircleIcon className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
        <span>{probe.error ?? "测速失败"}</span>
      </div>
    );
  }

  const { result } = probe;
  return (
    <div
      role="status"
      aria-live="polite"
      className={
        result.ok
          ? "space-y-2 rounded-md border border-emerald-500/30 bg-emerald-500/8 px-3 py-2 text-xs text-emerald-950 dark:border-emerald-400/25 dark:bg-emerald-400/10 dark:text-emerald-100"
          : "space-y-1.5 rounded-md border border-destructive/35 bg-destructive/8 px-3 py-2 text-xs text-destructive"
      }
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="flex items-center gap-1.5 font-medium">
          {result.ok ? (
            <CheckCircle2Icon className="size-3.5 shrink-0" aria-hidden="true" />
          ) : (
            <XCircleIcon className="size-3.5 shrink-0" aria-hidden="true" />
          )}
          <span>{result.ok ? "连接正常" : "连接不可用"}</span>
          {result.model && (
            <span className="font-mono text-[11px] opacity-80">({result.model})</span>
          )}
        </span>
        <Badge
          variant="outline"
          className="h-5 rounded-sm bg-background/70 px-1.5 font-mono text-[11px] tabular-nums"
        >
          {formatLatencyMs(result.latencyMs)}
        </Badge>
      </div>

      <p className="text-[11px] leading-relaxed opacity-90">{result.message}</p>

      {result.availableModels.length > 0 && (
        <div className="space-y-1 pt-0.5">
          <span className="block text-[11px] font-medium opacity-80">
            探测到可用模型（点击快速选用）：
          </span>
          <div className="flex flex-wrap items-center gap-1.5">
            {result.availableModels.map((modelName) => {
              const isCurrent = selectedModel.trim() === modelName;
              return (
                <button
                  key={modelName}
                  type="button"
                  onClick={() => onSelectModel(modelName)}
                  className={
                    isCurrent
                      ? "rounded-md border border-foreground bg-foreground px-2 py-0.5 font-mono text-[11px] text-background transition-colors"
                      : "rounded-md border border-border bg-background/90 px-2 py-0.5 font-mono text-[11px] text-foreground transition-colors hover:bg-muted"
                  }
                >
                  {modelName}
                </button>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
}
