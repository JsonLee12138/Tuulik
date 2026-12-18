import { useId, useMemo, useRef, useState, type FormEvent } from "react";
import { useQuery } from "@tanstack/react-query";
import {
  LayersIcon,
  Loader2Icon,
  RefreshCwIcon,
  RotateCcwIcon,
  ShieldAlertIcon,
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
import { Progress } from "@/components/ui/progress";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import { Switch } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import { toast } from "@/components/ui/toast";
import {
  formatDecisionProviderLabel,
  formatHitRate,
  formatTokenCount,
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
  useSaveCredential,
} from "@/services/queries/credentials";
import { tuulikQueryKeys } from "@/services/queries/workbench";
import { useTuulikTransport } from "@/services/transport/context";
import type {
  AiEngineConfig,
  AiRoutingStatus,
  AiSlotKind,
  DecisionSlotConfig,
  GenerativeSlotConfig,
  LocalLlmRuntimeStatus,
} from "@/services/transport";
import { DecisionSlotCard } from "./decision-slot-card";
import {
  GenerativeSlotCard,
  LOCAL_LLM_ENDPOINT,
  isLocalLlmModelInstalled,
  localLlmTierFromModelId,
} from "./generative-slot-card";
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
  const { t, i18n } = useTranslation("settings");
  const baseId = useId();
  const transport = useTuulikTransport();
  const aiConfigQuery = useAiConfig();
  const credentialsQuery = useCredentials();
  const { saveCredential, isPending: isSavingCredential } = useSaveCredential();
  const saveAiConfigMutation = useSaveAiConfig();
  const probeAiSlotMutation = useProbeAiSlot();

  const [draft, setDraft] = useState<AiEngineConfig | null>(null);
  const [promptTouched, setPromptTouched] = useState(false);
  const [decisionInlineApiKey, setDecisionInlineApiKey] = useState("");
  const [generativeInlineApiKey, setGenerativeInlineApiKey] = useState("");
  const [saveError, setSaveError] = useState<string | null>(null);

  const [decisionProbe, setDecisionProbe] = useState<SlotProbeState>(IDLE_PROBE_STATE);
  const [generativeProbe, setGenerativeProbe] =
    useState<SlotProbeState>(IDLE_PROBE_STATE);
  const decisionProbeSeqRef = useRef(0);
  const generativeProbeSeqRef = useRef(0);

  const serverConfig = aiConfigQuery.data;
  const activeConfig = draft ?? serverConfig ?? null;

  const localLlmStatusQuery = useQuery<LocalLlmRuntimeStatus>({
    queryKey: tuulikQueryKeys.localLlmRuntimeStatus(),
    queryFn: () =>
      transport.getLocalLlmRuntimeStatus
        ? transport.getLocalLlmRuntimeStatus()
        : Promise.resolve({
            installed: false,
            running: false,
            downloading: false,
            activeTier: null,
            installedTiers: [],
            downloadingTier: null,
            endpoint: "http://127.0.0.1:18422/v1",
            modelName: "",
            diskBytes: 0,
            runtimeReady: false,
            lastError: null,
            progressStage: null,
            progressPercent: null,
            downloadedBytes: null,
            totalBytes: null,
          }),
    enabled: activeConfig?.generativeSlot.provider === "localLlm",
    staleTime: 10_000,
    refetchInterval: (query) => (query.state.data?.downloading ? 1500 : false),
  });

  const selectedLocalLlmTier =
    activeConfig?.generativeSlot.provider === "localLlm"
      ? localLlmTierFromModelId(activeConfig.generativeSlot.model)
      : null;
  const isSelectedLocalLlmInstalled =
    activeConfig?.generativeSlot.provider !== "localLlm" ||
    isLocalLlmModelInstalled(
      localLlmStatusQuery.data,
      activeConfig.generativeSlot.model,
    );
  const needsLocalLlmActivation = Boolean(
    activeConfig?.generativeSlot.provider === "localLlm" &&
      isSelectedLocalLlmInstalled &&
      selectedLocalLlmTier !== null &&
      localLlmStatusQuery.data?.activeTier !== selectedLocalLlmTier,
  );
  const isUninstalledLocalLlm = !isSelectedLocalLlmInstalled;
  const isGenerativeSlotChanged =
    Boolean(activeConfig && serverConfig) &&
    JSON.stringify(activeConfig?.generativeSlot) !==
      JSON.stringify(serverConfig?.generativeSlot);
  const isLocalLlmPresetReady = !(
    isUninstalledLocalLlm &&
    (serverConfig?.generativeSlot.provider !== "localLlm" ||
      isGenerativeSlotChanged)
  );
  const hasInlineKeyChanges =
    decisionInlineApiKey.trim().length > 0 ||
    generativeInlineApiKey.trim().length > 0;
  const isDirty = Boolean(
    hasInlineKeyChanges ||
      needsLocalLlmActivation ||
      (draft && serverConfig && !areConfigsEqual(draft, serverConfig)),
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
      return a.label.localeCompare(b.label, i18n.language);
    });
  }, [credentialsQuery.data, i18n.language]);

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
    setPromptTouched(false);
    setDecisionInlineApiKey("");
    setGenerativeInlineApiKey("");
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
    if (
      slot === "generative" &&
      (hasUnsavedGenerativeProbeConfig || needsLocalLlmActivation)
    ) {
      return;
    }

    const seqRef = slot === "decision" ? decisionProbeSeqRef : generativeProbeSeqRef;
    const setProbeState = slot === "decision" ? setDecisionProbe : setGenerativeProbe;
    const modelOverride =
      slot === "decision"
        ? activeConfig.decisionSlot.model.trim() || null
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
          t("ai.probeErrorFallback"),
        ),
      });
    }
  };

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (
      !activeConfig ||
      saveAiConfigMutation.isPending ||
      isSavingCredential ||
      !isLocalLlmPresetReady
    ) {
      return;
    }

    setSaveError(null);
    try {
      let decisionCredId = activeConfig.decisionSlot.credentialId || null;
      const trimmedDecisionKey = decisionInlineApiKey.trim();
      if (trimmedDecisionKey.length > 0 && activeConfig.decisionSlot.provider === "jevApi") {
        const existingCred = decisionCredId
          ? (credentialsQuery.data ?? []).find((c) => c.id === decisionCredId)
          : undefined;
        const targetId =
          existingCred?.id ?? `ai.decision.${activeConfig.decisionSlot.provider}`;
        const savedCred = await saveCredential({
          id: targetId,
          label: existingCred?.label ?? `Decision · ${activeConfig.decisionSlot.provider}`,
          kind: "aiApiKey",
          accountOrProvider: activeConfig.decisionSlot.provider,
          secret: trimmedDecisionKey,
        });
        decisionCredId = savedCred.id;
      }

      let generativeCredId = activeConfig.generativeSlot.credentialId || null;
      const trimmedGenerativeKey = generativeInlineApiKey.trim();
      if (
        trimmedGenerativeKey.length > 0 &&
        activeConfig.generativeSlot.provider !== "aiCli" &&
        activeConfig.generativeSlot.provider !== "ollama" &&
        activeConfig.generativeSlot.provider !== "localLlm"
      ) {
        const existingGenCred = generativeCredId
          ? (credentialsQuery.data ?? []).find((c) => c.id === generativeCredId)
          : undefined;
        const targetGenId =
          existingGenCred?.id ??
          `ai.${activeConfig.generativeSlot.provider}.generative`;
        const savedGenCred = await saveCredential({
          id: targetGenId,
          label:
            existingGenCred?.label ??
            `${activeConfig.generativeSlot.provider} API Key`,
          kind: "aiApiKey",
          accountOrProvider: activeConfig.generativeSlot.provider,
          secret: trimmedGenerativeKey,
        });
        generativeCredId = savedGenCred.id;
      }

      await saveAiConfigMutation.mutateAsync({
        decisionSlot: {
          ...activeConfig.decisionSlot,
          endpoint: activeConfig.decisionSlot.endpoint.trim(),
          model: activeConfig.decisionSlot.model.trim(),
          credentialId: decisionCredId,
          confidenceThreshold: clampThreshold(
            activeConfig.decisionSlot.confidenceThreshold,
          ),
        },
        generativeSlot: {
          ...activeConfig.generativeSlot,
          endpoint: activeConfig.generativeSlot.endpoint.trim(),
          model: activeConfig.generativeSlot.model.trim(),
          credentialId: generativeCredId,
          cliCommand: activeConfig.generativeSlot.cliCommand?.trim() || null,
          cliExtraArgs: activeConfig.generativeSlot.cliExtraArgs
            .map((item) => item.trim())
            .filter(Boolean),
        },
        globalPreferencePrompt: (promptTouched
          ? activeConfig.globalPreferencePrompt
          : (serverConfig?.globalPreferencePrompt ??
            activeConfig.globalPreferencePrompt)
        ).slice(0, MAX_GLOBAL_PREFERENCE_PROMPT_CHARS),
        otpBypassSilent: activeConfig.otpBypassSilent,
      });
      setDraft(null);
      setPromptTouched(false);
      setDecisionInlineApiKey("");
      setGenerativeInlineApiKey("");
      toast.add({
        type: "success",
        title: t("ai.toastSavedTitle"),
        description: t("ai.toastSavedDescription"),
      });
    } catch (error) {
      setSaveError(
        sanitizeCredentialError(error, undefined, t("ai.saveErrorFallback")),
      );
    }
  };

  if (aiConfigQuery.isLoading) {
    return (
      <div className="space-y-4" role="status" aria-label={t("ai.loadingLabel")}>
        <Skeleton className="h-20 w-full rounded-xl" />
        <Skeleton className="h-56 w-full rounded-xl" />
        <Skeleton className="h-56 w-full rounded-xl" />
      </div>
    );
  }

  if (aiConfigQuery.error || !activeConfig) {
    return (
      <Alert variant="destructive">
        <AlertTitle>{t("ai.loadErrorTitle")}</AlertTitle>
        <AlertDescription className="mt-1 space-y-2">
          <p>
            {sanitizeCredentialError(
              aiConfigQuery.error,
              undefined,
              t("ai.loadErrorFallback"),
            )}
          </p>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => void aiConfigQuery.refetch()}
          >
            <RefreshCwIcon className="size-3.5" aria-hidden="true" />
            {t("common.reload")}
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
                {t("ai.hitRateTitle")}
              </CardTitle>
              <span className="text-xs font-semibold tabular-nums text-foreground">
                {t("ai.hitRateSummary", {
                  rate: formatHitRate(aiRoutingStatus.l0HitRate30d),
                  calls: aiRoutingStatus.aiCalls30d,
                  tokens: formatTokenCount(aiRoutingStatus.totalTokens30d ?? 0),
                })}
              </span>
            </div>
          </CardHeader>
          <CardContent className="space-y-1.5 px-4 py-0">
            <Progress
              value={hitRatePercent}
              aria-label={t("ai.hitRateTitle")}
            />
            <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-muted-foreground">
              <span>
                {t("ai.activeRoute", {
                  decision: formatDecisionProviderLabel(
                    aiRoutingStatus.decisionProvider,
                  ),
                  generative: aiRoutingStatus.generativeProvider,
                })}
              </span>
              <span className="tabular-nums">
                {t("ai.tokenBreakdown", {
                  prompt: formatTokenCount(aiRoutingStatus.promptTokens30d ?? 0),
                  completion: formatTokenCount(
                    aiRoutingStatus.completionTokens30d ?? 0,
                  ),
                })}
              </span>
            </div>
          </CardContent>
        </Card>
      )}

      {saveError && (
        <Alert variant="destructive">
          <AlertTitle>{t("ai.saveErrorTitle")}</AlertTitle>
          <AlertDescription>{saveError}</AlertDescription>
        </Alert>
      )}

      <DecisionSlotCard
        baseId={baseId}
        slot={activeConfig.decisionSlot}
        credentials={sortedCredentials}
        probe={decisionProbe}
        hasUnsavedSlotChanges={
          hasUnsavedDecisionProbeConfig || decisionInlineApiKey.trim().length > 0
        }
        inlineApiKey={decisionInlineApiKey}
        onInlineApiKeyChange={setDecisionInlineApiKey}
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
        localLlmStatus={localLlmStatusQuery.data}
        hasUnsavedSlotChanges={
          hasUnsavedGenerativeProbeConfig ||
          generativeInlineApiKey.trim().length > 0 ||
          needsLocalLlmActivation
        }
        inlineApiKey={generativeInlineApiKey}
        onInlineApiKeyChange={setGenerativeInlineApiKey}
        onChange={(nextSlot, shouldInvalidateProbe) => {
          if (shouldInvalidateProbe) {
            invalidateSlotProbe("generative");
          }
          updateDraft((prev) => ({ ...prev, generativeSlot: nextSlot }));
        }}
        onProbe={() => void handleProbeSlot("generative")}
        onOpenCredentialsTab={onOpenCredentialsTab}
        onLocalLlmReady={(modelId) => {
          if (activeConfig?.generativeSlot.provider === "localLlm") {
            invalidateSlotProbe("generative");
            updateDraft((prev) => ({
              ...prev,
              generativeSlot: {
                ...prev.generativeSlot,
                provider: "localLlm",
                endpoint: LOCAL_LLM_ENDPOINT,
                model: modelId,
                credentialId: null,
                cliPreset: null,
                cliCommand: null,
                cliExtraArgs: [],
              },
            }));
          }
        }}
      />

      <Card className="gap-3.5 py-4 shadow-none">
        <CardHeader className="px-4 py-0">
          <CardTitle className="text-sm font-semibold">
            {t("ai.globalCardTitle")}
          </CardTitle>
          <CardDescription className="text-xs">
            {t("ai.globalCardDescription")}
          </CardDescription>
        </CardHeader>

        <CardContent className="space-y-3.5 px-4 py-0">
          <div className="space-y-1.5">
            <div className="flex items-center justify-between gap-2">
              <label
                htmlFor={globalPromptId}
                className="block text-xs font-medium text-foreground"
              >
                {t("ai.globalPromptLabel")}
              </label>
              <span
                aria-label={t("ai.globalPromptCountAria")}
                className="text-[11px] tabular-nums text-muted-foreground"
              >
                {activeConfig.globalPreferencePrompt.length} /{" "}
                {MAX_GLOBAL_PREFERENCE_PROMPT_CHARS}
              </span>
            </div>
            <Textarea
              id={globalPromptId}
              aria-label={t("ai.globalPromptLabel")}
              maxLength={MAX_GLOBAL_PREFERENCE_PROMPT_CHARS}
              value={activeConfig.globalPreferencePrompt}
              onChange={(event) => {
                const value = event.target.value;
                setPromptTouched(true);
                updateDraft((prev) => ({
                  ...prev,
                  globalPreferencePrompt: value,
                }));
              }}
              rows={3}
              placeholder={t("ai.globalPromptPlaceholder")}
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
                {t("ai.otpBypassLabel")}
              </label>
              <p className="text-[11px] leading-relaxed text-muted-foreground">
                {t("ai.otpBypassDescription")}
              </p>
            </div>
            <Switch
              id={otpBypassSilentId}
              aria-label={t("ai.otpBypassLabel")}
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
              {t("common.unsavedChanges")}
            </Badge>
          ) : (
            <span className="text-muted-foreground">{t("ai.savedStatus")}</span>
          )}
        </div>
        <div className="flex items-center gap-2">
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={!isDirty || saveAiConfigMutation.isPending || isSavingCredential}
            onClick={handleReset}
            className="h-8 gap-1.5 text-xs"
          >
            <RotateCcwIcon className="size-3.5" aria-hidden="true" />
            {t("common.resetChanges")}
          </Button>
          <Button
            type="submit"
            size="sm"
            disabled={
              !isDirty ||
              !isLocalLlmPresetReady ||
              saveAiConfigMutation.isPending ||
              isSavingCredential
            }
            className="h-8 gap-1.5 text-xs"
          >
            {saveAiConfigMutation.isPending || isSavingCredential ? (
              <>
                <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
                {t("common.saving")}
              </>
            ) : (
              t("ai.saveButton")
            )}
          </Button>
        </div>
      </div>
    </form>
  );
}
