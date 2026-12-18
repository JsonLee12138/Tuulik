import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import { DownloadIcon, Trash2Icon, XIcon } from "@animateicons/react/lucide";
import {
  AlertTriangleIcon,
  CheckCircle2Icon,
  CpuIcon,
  InfoIcon,
  Loader2Icon,
  RefreshCwIcon,
  SparklesIcon,
  TerminalIcon,
} from "lucide-react";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { AnimatedIconButton } from "@/components/settings/animated-icon-button";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import {
  subscribeLocalLlmDownloadProgress,
  type LocalLlmDownloadProgressEvent,
} from "@/hooks/use-daemon-events";
import { PlusIcon as AnimatedPlusIcon } from "@/lib/animated-icons";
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
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { toast } from "@/components/ui/toast";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useLocalAiTools } from "@/services/queries/ai-settings";
import { tuulikQueryKeys } from "@/services/queries/workbench";
import { useTuulikTransport } from "@/services/transport/context";
import {
  AI_CLI_PRESET_OPTIONS,
  GENERATIVE_PROVIDER_OPTIONS,
} from "@/lib/format";
import type {
  AiCliPreset,
  CredentialSummary,
  GenerativeProvider,
  GenerativeSlotConfig,
  LocalLlmMirrorSource,
  LocalLlmRuntimeStatus,
  LocalLlmTier,
} from "@/services/transport";
import { AiModelCombobox } from "./ai-model-combobox";
import { CredentialReferenceSelect } from "./credential-reference-select";
import { ProviderRadioGroup } from "./provider-radio-group";
import { SlotProbeBar, type SlotProbeState } from "./slot-probe-bar";

export const LOCAL_LLM_ENDPOINT = "http://127.0.0.1:18422/v1";

export const LOCAL_LLM_TIER_SPECS: ReadonlyArray<{
  tier: LocalLlmTier;
  modelId: string;
  recommended?: boolean;
}> = [
  { tier: "lite", modelId: "qwen3.5-0.8b-q8_0" },
  { tier: "balanced", modelId: "qwen3.5-2b-q4_k_m", recommended: true },
  { tier: "pro", modelId: "qwen3.5-4b-q4_k_m" },
];

export function localLlmTierFromModelId(
  modelId: string,
): LocalLlmTier | null {
  const normalized = modelId.trim().toLowerCase();
  const hit = LOCAL_LLM_TIER_SPECS.find((spec) => spec.modelId === normalized);
  return hit ? hit.tier : null;
}

export function isLocalLlmModelInstalled(
  status: LocalLlmRuntimeStatus | undefined,
  modelId: string,
): boolean {
  if (!status?.installed || status.installedTiers.length === 0) {
    return false;
  }
  const tier = localLlmTierFromModelId(modelId);
  return tier !== null && status.installedTiers.includes(tier);
}

function formatLocalLlmBytes(bytes: number | null | undefined): string {
  if (!bytes || bytes <= 0) {
    return "0 MB";
  }
  const mb = bytes / (1024 * 1024);
  if (mb >= 1024) {
    return `${(mb / 1024).toFixed(2)} GB`;
  }
  return `${Math.round(mb)} MB`;
}

export interface GenerativeSlotCardProps {
  baseId: string;
  slot: GenerativeSlotConfig;
  credentials: CredentialSummary[];
  probe: SlotProbeState;
  hasUnsavedSlotChanges: boolean;
  localLlmStatus?: LocalLlmRuntimeStatus;
  inlineApiKey?: string;
  onInlineApiKeyChange?: (value: string) => void;
  onChange: (next: GenerativeSlotConfig, invalidateProbe?: boolean) => void;
  onProbe: () => void;
  onOpenCredentialsTab?: () => void;
  onLocalLlmReady?: (modelId: string) => void;
}

function isCliModelFlag(raw: string): boolean {
  const trimmed = raw.trim();
  const lower = trimmed.toLowerCase();
  return (
    trimmed === "-m" ||
    trimmed.startsWith("-m=") ||
    lower === "--model" ||
    lower.startsWith("--model=")
  );
}

export function GenerativeSlotCard({
  baseId,
  slot,
  credentials,
  probe,
  hasUnsavedSlotChanges,
  localLlmStatus,
  inlineApiKey = "",
  onInlineApiKeyChange,
  onChange,
  onProbe,
  onOpenCredentialsTab,
  onLocalLlmReady,
}: GenerativeSlotCardProps) {
  const { t } = useTranslation("settings");
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  const [newCliArg, setNewCliArg] = useState("");
  const [cliArgError, setCliArgError] = useState<string | null>(null);
  const [selectedMirror, setSelectedMirror] =
    useState<LocalLlmMirrorSource>("modelScope");
  const [downloadProgress, setDownloadProgress] =
    useState<LocalLlmDownloadProgressEvent | null>(null);
  const [lastFailureMessage, setLastFailureMessage] = useState<string | null>(
    null,
  );
  const lastNotifiedDownloadRef = useRef<string | null>(null);

  const localToolsQuery = useLocalAiTools();
  const isAiCli = slot.provider === "aiCli";
  const isLocalLlm = slot.provider === "localLlm";
  const selectedCredential = credentials.find(
    (item) => item.id === slot.credentialId,
  );
  const supportsInlineApiKey =
    !isAiCli && !isLocalLlm && slot.provider !== "ollama";

  useEffect(() => {
    if (
      downloadProgress !== null &&
      localLlmStatus &&
      !localLlmStatus.downloading &&
      localLlmStatus.installed &&
      localLlmStatus.modelName &&
      lastNotifiedDownloadRef.current !== localLlmStatus.modelName
    ) {
      lastNotifiedDownloadRef.current = localLlmStatus.modelName;
      onLocalLlmReady?.(localLlmStatus.modelName);
    }
  }, [downloadProgress, localLlmStatus, onLocalLlmReady]);

  useEffect(() => {
    return subscribeLocalLlmDownloadProgress((evt) => {
      if (evt.done) {
        setDownloadProgress(null);
        void Promise.all([
          queryClient.invalidateQueries({
            queryKey: tuulikQueryKeys.localLlmRuntimeStatus(),
          }),
          queryClient.invalidateQueries({
            queryKey: tuulikQueryKeys.aiConfig(),
          }),
          queryClient.invalidateQueries({
            queryKey: tuulikQueryKeys.aiRoutingStatus(),
          }),
        ]);
        if (evt.error) {
          setLastFailureMessage(evt.error);
          toast.add({
            type: "error",
            timeout: 10_000,
            title: t("ai.generative.localLlm.toastErrorTitle"),
            description: evt.error,
          });
        } else if (evt.stage === "cancelled") {
          setLastFailureMessage(null);
          toast.add({
            type: "info",
            title: t("ai.generative.localLlm.toastCancelled"),
          });
        } else {
          setLastFailureMessage(null);
          if (evt.tier) {
            lastNotifiedDownloadRef.current = evt.tier;
            onLocalLlmReady?.(evt.tier);
          }
          toast.add({
            type: "success",
            title: t("ai.generative.localLlm.toastReadyTitle"),
            description: t("ai.generative.localLlm.toastReadyDesc"),
          });
        }
      } else {
        setLastFailureMessage(null);
        setDownloadProgress(evt);
      }
    });
  }, [onLocalLlmReady, queryClient, t]);

  const downloadMutation = useMutation({
    mutationFn: async (tier: LocalLlmTier) => {
      if (!transport.downloadLocalLlm) {
        throw new Error(t("ai.generative.localLlm.unsupported"));
      }
      return transport.downloadLocalLlm({
        tier,
        mirror: selectedMirror,
      });
    },
    onSuccess: (res, tier) => {
      if (res.started) {
        const spec = LOCAL_LLM_TIER_SPECS.find((s) => s.tier === tier);
        lastNotifiedDownloadRef.current = null;
        setLastFailureMessage(null);
        setDownloadProgress({
          tier: spec?.modelId ?? "",
          stage: "preparing",
          downloadedBytes: 0,
          totalBytes: null,
          percent: 1,
          done: false,
          error: null,
        });
        void queryClient.invalidateQueries({
          queryKey: tuulikQueryKeys.localLlmRuntimeStatus(),
        });
      } else {
        toast.add({
          type: "info",
          title: res.message,
        });
      }
    },
    onError: (err) => {
      const message = err instanceof Error ? err.message : String(err);
      setDownloadProgress(null);
      setLastFailureMessage(message);
      toast.add({
        type: "error",
        timeout: 10_000,
        title: t("ai.generative.localLlm.toastErrorTitle"),
        description: message,
      });
    },
  });

  const cancelDownloadMutation = useMutation({
    mutationFn: async () => {
      if (!transport.cancelLocalLlmDownload) {
        return { cancelled: false };
      }
      return transport.cancelLocalLlmDownload();
    },
    onSuccess: async (res) => {
      setDownloadProgress(null);
      await queryClient.invalidateQueries({
        queryKey: tuulikQueryKeys.localLlmRuntimeStatus(),
      });
      toast.add({
        type: "info",
        title: res.cancelled
          ? t("ai.generative.localLlm.toastCancelling")
          : t("ai.generative.localLlm.toastCancelNone"),
      });
    },
    onError: (err) => {
      const message = err instanceof Error ? err.message : String(err);
      toast.add({
        type: "error",
        title: t("ai.generative.localLlm.toastErrorTitle"),
        description: message,
      });
    },
  });

  const deleteTierMutation = useMutation({
    mutationFn: async (tier: LocalLlmTier | null) => {
      if (!transport.deleteLocalLlm) {
        return { deleted: false };
      }
      return transport.deleteLocalLlm({ tier });
    },
    onSuccess: async (res) => {
      setLastFailureMessage(null);
      await Promise.all([
        queryClient.invalidateQueries({
          queryKey: tuulikQueryKeys.localLlmRuntimeStatus(),
        }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.aiConfig() }),
        queryClient.invalidateQueries({
          queryKey: tuulikQueryKeys.aiRoutingStatus(),
        }),
      ]);
      if (res.deleted) {
        toast.add({
          type: "info",
          title: t("ai.generative.localLlm.toastDeleted"),
        });
      }
    },
    onError: (err) => {
      const message = err instanceof Error ? err.message : String(err);
      toast.add({
        type: "error",
        title: t("ai.generative.localLlm.toastErrorTitle"),
        description: message,
      });
    },
  });

  const polledProgress: LocalLlmDownloadProgressEvent | null =
    localLlmStatus?.downloading
      ? {
          tier: localLlmStatus.downloadingTier ?? "",
          stage: localLlmStatus.progressStage ?? "model",
          downloadedBytes: localLlmStatus.downloadedBytes ?? 0,
          totalBytes: localLlmStatus.totalBytes ?? null,
          percent: localLlmStatus.progressPercent ?? 1,
          done: false,
          error: null,
        }
      : null;
  const isDownloadProgressStale =
    downloadProgress !== null &&
    localLlmStatus !== undefined &&
    !localLlmStatus.downloading &&
    (localLlmStatus.lastError !== null ||
      isLocalLlmModelInstalled(localLlmStatus, downloadProgress.tier));
  const effectiveProgress =
    downloadProgress && !isDownloadProgressStale
      ? downloadProgress
      : polledProgress;
  const isDownloadingLocalLlm =
    Boolean(effectiveProgress) || Boolean(localLlmStatus?.downloading);
  const effectiveLocalLlmError = !isDownloadingLocalLlm
    ? (lastFailureMessage ?? localLlmStatus?.lastError ?? null)
    : null;
  const isSelectedLocalLlmInstalled = isLocalLlm
    ? isLocalLlmModelInstalled(localLlmStatus, slot.model)
    : true;
  const selectedLocalLlmTier = isLocalLlm
    ? localLlmTierFromModelId(slot.model)
    : null;
  const needsLocalLlmActivation =
    isLocalLlm &&
    isSelectedLocalLlmInstalled &&
    selectedLocalLlmTier !== null &&
    localLlmStatus?.activeTier !== selectedLocalLlmTier;

  const detectedCliTools = useMemo(
    () => localToolsQuery.data?.cliTools ?? [],
    [localToolsQuery.data?.cliTools],
  );

  const cliPresetOptions = useMemo(() => {
    const items = detectedCliTools.map((tool) => ({
      value: tool.specId,
      label: tool.version
        ? `${tool.displayName} (${tool.version})`
        : tool.displayName,
      defaultCommand:
        tool.defaultCommand ??
        AI_CLI_PRESET_OPTIONS.find((item) => item.value === tool.specId)
          ?.defaultCommand ??
        tool.specId,
    }));
    const active = slot.cliPreset;
    if (
      active &&
      active !== "custom" &&
      !items.some((item) => item.value === active)
    ) {
      const fallbackCmd =
        AI_CLI_PRESET_OPTIONS.find((item) => item.value === active)
          ?.defaultCommand ?? active;
      items.push({
        value: active,
        label: `${active} (${t("ai.generative.notDetected")})`,
        defaultCommand: fallbackCmd,
      });
    }
    items.push({
      value: "custom",
      label: t("ai.generative.cliPresets.custom"),
      defaultCommand: "",
    });
    return items;
  }, [detectedCliTools, slot.cliPreset, t]);

  const getProviderLabel = (provider: GenerativeProvider) => {
    switch (provider) {
      case "openai":
        return t("ai.generative.providers.openai");
      case "anthropic":
        return t("ai.generative.providers.anthropic");
      case "openaiCompatible":
        return t("ai.generative.providers.openaiCompatible");
      case "ollama":
        return t("ai.generative.providers.ollama");
      case "localLlm":
        return t("ai.generative.providers.localLlm");
      case "aiCli":
        return t("ai.generative.providers.aiCli");
    }
  };

  const ids = {
    endpoint: `${baseId}-gen-endpoint`,
    model: `${baseId}-gen-model`,
    credential: `${baseId}-gen-credential`,
    inlineApiKey: `${baseId}-gen-inline-key`,
    cliPreset: `${baseId}-gen-cli-preset`,
    cliCommand: `${baseId}-gen-cli-command`,
    cliArgInput: `${baseId}-gen-cli-arg`,
    localLlmMirror: `${baseId}-gen-local-mirror`,
  };

  const handleProviderChange = (provider: GenerativeProvider) => {
    const nextSlot: GenerativeSlotConfig = {
      ...slot,
      provider,
    };
    if (provider === "aiCli") {
      const firstDetected = detectedCliTools[0]?.specId;
      const preset = nextSlot.cliPreset ?? firstDetected ?? "custom";
      const defaultCmd =
        cliPresetOptions.find((item) => item.value === preset)?.defaultCommand ??
        "";
      nextSlot.cliPreset = preset;
      nextSlot.cliCommand = nextSlot.cliCommand || defaultCmd || null;
      if (slot.provider !== "aiCli") {
        nextSlot.model = "";
      }
    } else if (provider === "localLlm") {
      nextSlot.endpoint = LOCAL_LLM_ENDPOINT;
      nextSlot.credentialId = null;
      nextSlot.cliPreset = null;
      nextSlot.cliCommand = null;
      nextSlot.cliExtraArgs = [];
      const activeTier =
        localLlmStatus?.activeTier ?? localLlmStatus?.installedTiers[0] ?? null;
      const activeSpec = LOCAL_LLM_TIER_SPECS.find(
        (item) => item.tier === activeTier,
      );
      nextSlot.model = activeSpec?.modelId ?? "qwen3.5-2b-q4_k_m";
    } else if (slot.provider === "localLlm") {
      if (nextSlot.endpoint === LOCAL_LLM_ENDPOINT) {
        switch (provider) {
          case "openai":
            nextSlot.endpoint = "https://api.openai.com/v1";
            break;
          case "anthropic":
            nextSlot.endpoint = "https://api.anthropic.com/v1";
            break;
          case "ollama":
            nextSlot.endpoint = "http://127.0.0.1:11434/v1";
            break;
          case "openaiCompatible":
            nextSlot.endpoint = "";
            break;
        }
      }
      if (localLlmTierFromModelId(slot.model) !== null) {
        nextSlot.model = provider === "openai" ? "gpt-4.1-mini" : "";
      }
    }
    onChange(nextSlot, true);
  };

  const handleCliPresetChange = (preset: AiCliPreset) => {
    const prevDefault = cliPresetOptions.find(
      (item) => item.value === slot.cliPreset,
    )?.defaultCommand;
    const nextDefault =
      cliPresetOptions.find((item) => item.value === preset)?.defaultCommand ??
      "";
    const currentCmd = slot.cliCommand?.trim() ?? "";
    const shouldReplaceCommand =
      preset !== "custom" && (currentCmd.length === 0 || currentCmd === prevDefault);

    onChange(
      {
        ...slot,
        cliPreset: preset,
        cliCommand: shouldReplaceCommand ? nextDefault || null : slot.cliCommand,
      },
      true,
    );
  };

  const handleAddCliArg = () => {
    const trimmed = newCliArg.trim();
    if (!trimmed) {
      return;
    }
    if (isCliModelFlag(trimmed)) {
      setCliArgError(t("ai.generative.cliExtraArgModelForbidden"));
      return;
    }
    setCliArgError(null);
    onChange(
      {
        ...slot,
        cliExtraArgs: [...slot.cliExtraArgs, trimmed],
      },
      true,
    );
    setNewCliArg("");
  };

  const handleCliArgKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Enter") {
      event.preventDefault();
      handleAddCliArg();
    }
  };

  const handleRemoveCliArg = (indexToRemove: number) => {
    onChange(
      {
        ...slot,
        cliExtraArgs: slot.cliExtraArgs.filter((_, idx) => idx !== indexToRemove),
      },
      true,
    );
  };

  return (
    <Card className="gap-3.5 py-4 shadow-none">
      <CardHeader className="px-4 py-0">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="space-y-0.5">
            <CardTitle className="flex items-center gap-2 text-sm font-semibold">
              <SparklesIcon
                className="size-4 text-muted-foreground"
                aria-hidden="true"
              />
              {t("ai.generative.title")}
            </CardTitle>
            <CardDescription className="text-xs">
              {t("ai.generative.description")}
            </CardDescription>
          </div>
          {isAiCli && (
            <Badge variant="outline" className="rounded-sm text-[11px]">
              {t("ai.generative.cliBadge")}
            </Badge>
          )}
        </div>
      </CardHeader>

      <CardContent className="space-y-3.5 px-4 py-0">
        <ProviderRadioGroup<GenerativeProvider>
          label={t("ai.generative.providerLabel")}
          ariaLabel={t("ai.generative.providerAria")}
          value={slot.provider}
          columnsClassName="grid-cols-1 sm:grid-cols-2 lg:grid-cols-3"
          options={GENERATIVE_PROVIDER_OPTIONS.map((option) => ({
            value: option.value,
            label: getProviderLabel(option.value),
            description: t(`ai.generative.providerHints.${option.value}`),
          }))}
          onChange={handleProviderChange}
        />

        {isLocalLlm ? (
          <div className="space-y-1.5">
            <label
              htmlFor={ids.localLlmMirror}
              className="block text-xs font-medium text-foreground"
            >
              {t("ai.generative.localLlm.mirrorLabel")}
            </label>
            <Select
              value={selectedMirror}
              disabled={isDownloadingLocalLlm}
              onValueChange={(next) => {
                if (
                  next === "modelScope" ||
                  next === "hfMirror" ||
                  next === "huggingFace"
                ) {
                  setSelectedMirror(next);
                }
              }}
            >
              <SelectTrigger
                id={ids.localLlmMirror}
                aria-label={t("ai.generative.localLlm.mirrorLabel")}
                className="h-8 w-full min-w-0 text-xs"
              >
                <SelectValue>
                  {t(`ai.generative.localLlm.mirrors.${selectedMirror}`)}
                </SelectValue>
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="modelScope">
                  {t("ai.generative.localLlm.mirrors.modelScope")}
                </SelectItem>
                <SelectItem value="hfMirror">
                  {t("ai.generative.localLlm.mirrors.hfMirror")}
                </SelectItem>
                <SelectItem value="huggingFace">
                  {t("ai.generative.localLlm.mirrors.huggingFace")}
                </SelectItem>
              </SelectContent>
            </Select>
          </div>
        ) : isAiCli ? null : supportsInlineApiKey && onInlineApiKeyChange ? (
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <CredentialReferenceSelect
              id={ids.credential}
              ariaLabel={t("ai.generative.credentialAria")}
              value={slot.credentialId}
              emptyOptionLabel={t("ai.generative.credentialEmpty")}
              credentials={credentials}
              onChange={(nextCredentialId) =>
                onChange({ ...slot, credentialId: nextCredentialId }, true)
              }
              onOpenCredentialsTab={onOpenCredentialsTab}
            />
            <div className="space-y-1.5">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <label
                  htmlFor={ids.inlineApiKey}
                  className="block text-xs font-medium text-foreground"
                >
                  {t("ai.inlineApiKey.label")}
                </label>
                {selectedCredential?.maskedPreview && (
                  <code className="rounded border border-border/70 bg-muted/40 px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground">
                    {selectedCredential.maskedPreview}
                  </code>
                )}
              </div>
              <Input
                id={ids.inlineApiKey}
                type="password"
                aria-label={t("ai.generative.inlineApiKeyAria")}
                value={inlineApiKey}
                autoComplete="off"
                onChange={(event) => onInlineApiKeyChange(event.currentTarget.value)}
                placeholder={
                  selectedCredential?.configured
                    ? t("ai.inlineApiKey.rotatePlaceholder")
                    : t("ai.inlineApiKey.enterPlaceholder")
                }
                className="h-8 font-mono text-xs"
              />
            </div>
          </div>
        ) : (
          <CredentialReferenceSelect
            id={ids.credential}
            ariaLabel={t("ai.generative.credentialAria")}
            value={slot.credentialId}
            emptyOptionLabel={t("ai.generative.credentialEmpty")}
            credentials={credentials}
            onChange={(nextCredentialId) =>
              onChange({ ...slot, credentialId: nextCredentialId }, true)
            }
            onOpenCredentialsTab={onOpenCredentialsTab}
          />
        )}

        {isLocalLlm ? (
          <div className="space-y-3 rounded-lg border border-border bg-muted/25 p-3">
            <div className="flex flex-wrap items-start justify-between gap-2">
              <div className="space-y-0.5">
                <p className="flex items-center gap-1.5 text-xs font-semibold text-foreground">
                  <CpuIcon className="size-3.5 text-muted-foreground" aria-hidden="true" />
                  <span>{t("ai.generative.localLlm.title")}</span>
                </p>
                <p className="text-[11px] leading-relaxed text-muted-foreground">
                  {t("ai.generative.localLlm.description")}
                </p>
              </div>
              <div className="flex flex-wrap items-center gap-1.5">
                {localLlmStatus && localLlmStatus.diskBytes > 0 && (
                  <Badge variant="outline" className="text-[10px] tabular-nums">
                    {t("ai.generative.localLlm.diskUsage", {
                      size: formatLocalLlmBytes(localLlmStatus.diskBytes),
                    })}
                  </Badge>
                )}
                <Badge
                  variant={
                    localLlmStatus?.running
                      ? "default"
                      : localLlmStatus?.installed
                        ? "secondary"
                        : "outline"
                  }
                  className="shrink-0 text-[10px]"
                >
                  {localLlmStatus?.running
                    ? t("ai.generative.localLlm.statusRunning")
                    : localLlmStatus?.installed
                      ? t("ai.generative.localLlm.statusSleeping")
                      : t("ai.generative.localLlm.statusNotInstalled")}
                </Badge>
              </div>
            </div>

            {!isSelectedLocalLlmInstalled ? (
              <p
                role="status"
                className="flex items-start gap-1.5 rounded-md border border-amber-500/35 bg-amber-500/10 px-2.5 py-2 text-[11px] leading-relaxed text-amber-900 dark:border-amber-400/30 dark:bg-amber-400/10 dark:text-amber-200"
              >
                <InfoIcon className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
                <span>{t("ai.generative.localLlm.mustDownloadNotice")}</span>
              </p>
            ) : needsLocalLlmActivation ? (
              <p
                role="status"
                className="flex items-start gap-1.5 rounded-md border border-amber-500/35 bg-amber-500/10 px-2.5 py-2 text-[11px] leading-relaxed text-amber-900 dark:border-amber-400/30 dark:bg-amber-400/10 dark:text-amber-200"
              >
                <InfoIcon className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
                <span>{t("ai.generative.localLlm.pendingSaveNotice")}</span>
              </p>
            ) : null}

            {effectiveProgress && (
              <div className="space-y-1.5 rounded-md border border-border/70 bg-background/80 p-2.5">
                <div className="flex items-center justify-between gap-2 text-[11px] text-muted-foreground">
                  <span className="truncate">
                    {t("ai.generative.localLlm.progressLabel", {
                      stage: t(
                        `ai.generative.localLlm.stages.${effectiveProgress.stage}`,
                        { defaultValue: effectiveProgress.stage },
                      ),
                      percent: effectiveProgress.percent,
                    })}
                  </span>
                  <div className="flex shrink-0 items-center gap-2">
                    <span className="tabular-nums">
                      {effectiveProgress.totalBytes &&
                      effectiveProgress.totalBytes > 0
                        ? `${formatLocalLlmBytes(effectiveProgress.downloadedBytes)} / ${formatLocalLlmBytes(effectiveProgress.totalBytes)} (${effectiveProgress.percent}%)`
                        : `${effectiveProgress.percent}%`}
                    </span>
                    <AnimatedIconButton
                      type="button"
                      variant="outline"
                      size="xs"
                      disabled={cancelDownloadMutation.isPending}
                      onClick={() => cancelDownloadMutation.mutate()}
                      className="h-6 gap-1 px-2 text-[11px]"
                      renderIcon={(iconProps) => (
                        <XIcon size={12} className="size-3" {...iconProps} />
                      )}
                    >
                      <span>{t("ai.generative.localLlm.cancelDownload")}</span>
                    </AnimatedIconButton>
                  </div>
                </div>
                <div className="h-1.5 w-full overflow-hidden rounded-full bg-muted">
                  <div
                    className="h-full rounded-full bg-primary transition-all"
                    style={{ width: `${effectiveProgress.percent}%` }}
                  />
                </div>
              </div>
            )}

            {effectiveLocalLlmError && (
              <Alert variant="destructive" className="py-2">
                <AlertTriangleIcon className="size-3.5" aria-hidden="true" />
                <AlertTitle className="text-xs">
                  {t("ai.generative.localLlm.errorAlertTitle")}
                </AlertTitle>
                <AlertDescription className="space-y-0.5 text-[11px]">
                  <p className="break-all">{effectiveLocalLlmError}</p>
                  <p className="text-muted-foreground">
                    {t("ai.generative.localLlm.errorHint")}
                  </p>
                </AlertDescription>
              </Alert>
            )}

            <div className="grid grid-cols-1 gap-2.5 md:grid-cols-3">
              {LOCAL_LLM_TIER_SPECS.map((spec) => {
                const isInstalled = Boolean(
                  localLlmStatus?.installed &&
                    localLlmStatus.installedTiers.includes(spec.tier),
                );
                const isActive = Boolean(
                  isInstalled && localLlmStatus?.activeTier === spec.tier,
                );
                const isSelectedDraft = Boolean(
                  isInstalled &&
                    !isActive &&
                    slot.model.trim().toLowerCase() === spec.modelId,
                );
                const isDownloadingThis =
                  isDownloadingLocalLlm &&
                  (localLlmStatus?.downloadingTier === spec.tier ||
                    effectiveProgress?.tier === spec.modelId);

                return (
                  <div
                    key={spec.tier}
                    data-testid={`local-llm-tier-${spec.tier}`}
                    className={
                      isActive || isSelectedDraft
                        ? "flex flex-col justify-between gap-2.5 rounded-lg border border-primary/60 bg-background p-3"
                        : "flex flex-col justify-between gap-2.5 rounded-lg border border-border bg-background/80 p-3"
                    }
                  >
                    <div className="space-y-2">
                      <div className="flex flex-wrap items-start justify-between gap-1.5">
                        <div className="space-y-0.5">
                          <div className="flex flex-wrap items-center gap-1.5">
                            <span className="text-xs font-semibold text-foreground">
                              {t(`ai.generative.localLlm.tiers.${spec.tier}.name`)}
                            </span>
                            {spec.recommended && (
                              <Badge variant="secondary" className="h-4 px-1.5 text-[10px]">
                                {t("ai.generative.localLlm.recommendedBadge")}
                              </Badge>
                            )}
                          </div>
                          <p className="font-mono text-[10px] text-muted-foreground">
                            {t(`ai.generative.localLlm.tiers.${spec.tier}.modelLabel`)}
                          </p>
                        </div>

                        <Badge
                          variant={
                            isActive
                              ? "default"
                              : isInstalled
                                ? "secondary"
                                : "outline"
                          }
                          className="h-5 gap-1 px-1.5 text-[10px]"
                        >
                          {isActive && (
                            <CheckCircle2Icon className="size-2.5" aria-hidden="true" />
                          )}
                          <span>
                            {isActive
                              ? t("ai.generative.localLlm.activeBadge")
                              : isSelectedDraft
                                ? t("ai.generative.localLlm.pendingSaveBadge")
                                : isInstalled
                                  ? t("ai.generative.localLlm.installedBadge")
                                  : t("ai.generative.localLlm.notInstalledBadge")}
                          </span>
                        </Badge>
                      </div>

                      <div className="flex flex-wrap gap-1.5 text-[10px] text-muted-foreground">
                        <span className="rounded border border-border/70 bg-muted/40 px-1.5 py-0.5 tabular-nums">
                          {t(`ai.generative.localLlm.tiers.${spec.tier}.sizeLabel`)}
                        </span>
                        <span className="rounded border border-border/70 bg-muted/40 px-1.5 py-0.5">
                          {t(`ai.generative.localLlm.tiers.${spec.tier}.ramLabel`)}
                        </span>
                      </div>

                      <div className="space-y-1 text-[11px] leading-relaxed">
                        <p className="text-emerald-700 dark:text-emerald-300">
                          + {t(`ai.generative.localLlm.tiers.${spec.tier}.pros`)}
                        </p>
                        <p className="text-muted-foreground">
                          - {t(`ai.generative.localLlm.tiers.${spec.tier}.cons`)}
                        </p>
                      </div>
                    </div>

                    <div className="flex flex-wrap items-center gap-1.5 pt-1">
                      {!isInstalled ? (
                        <AnimatedIconButton
                          type="button"
                          size="xs"
                          disabled={
                            isDownloadingLocalLlm || downloadMutation.isPending
                          }
                          onClick={() => downloadMutation.mutate(spec.tier)}
                          aria-label={`${t("ai.generative.localLlm.downloadModel")} ${t(`ai.generative.localLlm.tiers.${spec.tier}.name`)}`}
                          className="h-7 flex-1 gap-1.5 px-2.5 text-[11px]"
                          renderIcon={(iconProps) =>
                            isDownloadingThis ? (
                              <Loader2Icon
                                className="size-3 animate-spin"
                                aria-hidden="true"
                              />
                            ) : (
                              <DownloadIcon
                                size={12}
                                className="size-3"
                                {...iconProps}
                              />
                            )
                          }
                        >
                          <span>
                            {isDownloadingThis
                              ? t("ai.generative.localLlm.downloadingButton")
                              : t("ai.generative.localLlm.downloadModel")}
                          </span>
                        </AnimatedIconButton>
                      ) : (
                        <>
                          {!isActive && !isSelectedDraft && (
                            <Button
                              type="button"
                              variant="outline"
                              size="xs"
                              onClick={() =>
                                onChange(
                                  {
                                    ...slot,
                                    provider: "localLlm",
                                    endpoint: LOCAL_LLM_ENDPOINT,
                                    model: spec.modelId,
                                    credentialId: null,
                                  },
                                  true,
                                )
                              }
                              className="h-7 flex-1 px-2 text-[11px]"
                            >
                              {t("ai.generative.localLlm.switchTier")}
                            </Button>
                          )}
                          <AnimatedIconButton
                            type="button"
                            variant="ghost"
                            size="xs"
                            disabled={
                              deleteTierMutation.isPending ||
                              isDownloadingLocalLlm
                            }
                            onClick={() => deleteTierMutation.mutate(spec.tier)}
                            aria-label={`${t("ai.generative.localLlm.deleteTier")} ${t(`ai.generative.localLlm.tiers.${spec.tier}.name`)}`}
                            className="ml-auto h-7 gap-1 px-2 text-[11px] text-destructive hover:bg-destructive/10 hover:text-destructive"
                            renderIcon={(iconProps) => (
                              <Trash2Icon
                                size={12}
                                className="size-3"
                                {...iconProps}
                              />
                            )}
                          >
                            <span>{t("ai.generative.localLlm.deleteTier")}</span>
                          </AnimatedIconButton>
                        </>
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          </div>
        ) : isAiCli ? (
          <div className="space-y-3">
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <div className="space-y-1.5">
                <div className="flex items-center justify-between gap-2">
                  <label
                    htmlFor={ids.cliPreset}
                    className="block text-xs font-medium text-foreground"
                  >
                    {t("ai.generative.cliPresetLabel")}
                  </label>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-xs"
                    aria-label={t("ai.generative.redetectCliAria")}
                    disabled={localToolsQuery.isFetching}
                    onClick={() => void localToolsQuery.refetch()}
                    className="size-5 text-muted-foreground hover:text-foreground"
                  >
                    <RefreshCwIcon
                      className={
                        localToolsQuery.isFetching
                          ? "size-3 animate-spin"
                          : "size-3"
                      }
                      aria-hidden="true"
                    />
                  </Button>
                </div>
                <Select
                  value={slot.cliPreset ?? "custom"}
                  onValueChange={(nextValue) => {
                    if (nextValue) {
                      handleCliPresetChange(nextValue as AiCliPreset);
                    }
                  }}
                >
                  <SelectTrigger
                    id={ids.cliPreset}
                    aria-label={t("ai.generative.cliPresetAria")}
                    className="h-8 w-full min-w-0 text-xs"
                  >
                    <SelectValue>
                      {cliPresetOptions.find(
                        (option) =>
                          option.value === (slot.cliPreset ?? "custom"),
                      )?.label ?? slot.cliPreset}
                    </SelectValue>
                  </SelectTrigger>
                  <SelectContent>
                    {cliPresetOptions.map((option) => (
                      <SelectItem key={option.value} value={option.value}>
                        {option.label}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>

              <div className="space-y-1.5">
                <label
                  htmlFor={ids.cliCommand}
                  className="block text-xs font-medium text-foreground"
                >
                  {t("ai.generative.cliCommandLabel")}
                </label>
                <Input
                  id={ids.cliCommand}
                  aria-label={t("ai.generative.cliCommandAria")}
                  value={slot.cliCommand ?? ""}
                  onChange={(event) =>
                    onChange(
                      { ...slot, cliCommand: event.target.value || null },
                      true,
                    )
                  }
                  placeholder={t("ai.generative.cliCommandPlaceholder")}
                  spellCheck={false}
                  className="font-mono text-xs"
                />
              </div>
            </div>

            <div className="space-y-1.5">
              <label
                htmlFor={ids.cliArgInput}
                className="flex items-center gap-1.5 text-xs font-medium text-foreground"
              >
                <TerminalIcon
                  className="size-3.5 text-muted-foreground"
                  aria-hidden="true"
                />
                {t("ai.generative.cliExtraArgsLabel")}
              </label>
              <div className="flex items-center gap-2">
                <Input
                  id={ids.cliArgInput}
                  aria-label={t("ai.generative.cliExtraArgAria")}
                  value={newCliArg}
                  onChange={(event) => {
                    setNewCliArg(event.target.value);
                    if (cliArgError) {
                      setCliArgError(null);
                    }
                  }}
                  onKeyDown={handleCliArgKeyDown}
                  placeholder={t("ai.generative.cliExtraArgPlaceholder")}
                  spellCheck={false}
                  className="font-mono text-xs"
                />
                <AnimatedIconButton
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={handleAddCliArg}
                  disabled={newCliArg.trim().length === 0}
                  className="h-8 shrink-0 gap-1 px-2.5 text-xs"
                  renderIcon={(iconProps) => (
                    <AnimatedPlusIcon size={14} className="size-3.5" {...iconProps} />
                  )}
                >
                  {t("ai.generative.addArgButton")}
                </AnimatedIconButton>
              </div>

              {cliArgError && (
                <p role="alert" className="text-[11px] text-destructive">
                  {cliArgError}
                </p>
              )}

              {slot.cliExtraArgs.length > 0 ? (
                <div className="flex flex-wrap items-center gap-1.5 pt-1">
                  {slot.cliExtraArgs.map((arg, index) => (
                    <Badge
                      key={`${arg}-${index}`}
                      variant="secondary"
                      className="h-6 gap-1 rounded-md px-2 font-mono text-[11px]"
                    >
                      <span>{arg}</span>
                      <RemoveArgChipButton
                        ariaLabel={t("ai.generative.removeArgAria", { arg })}
                        onRemove={() => handleRemoveCliArg(index)}
                      />
                    </Badge>
                  ))}
                </div>
              ) : (
                <p className="text-[11px] text-muted-foreground">
                  {t("ai.generative.noExtraArgs")}
                </p>
              )}
            </div>

            <div className="space-y-1.5">
              <label
                htmlFor={ids.model}
                className="block text-xs font-medium text-foreground"
              >
                {t("ai.generative.modelLabel")}
              </label>
              <AiModelCombobox
                id={ids.model}
                ariaLabel={t("ai.generative.modelAria")}
                slot="generative"
                provider={slot.provider}
                endpoint=""
                credentialId={null}
                cliPreset={slot.cliPreset}
                cliCommand={slot.cliCommand}
                allowEmpty
                value={slot.model}
                placeholder={t("ai.generative.cliModelPlaceholder")}
                onChange={(model) => onChange({ ...slot, model }, false)}
              />
            </div>
          </div>
        ) : (
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div className="space-y-1.5">
              <label
                htmlFor={ids.endpoint}
                className="block text-xs font-medium text-foreground"
              >
                {t("ai.generative.endpointLabel")}
              </label>
              <Input
                id={ids.endpoint}
                aria-label={t("ai.generative.endpointAria")}
                value={slot.endpoint}
                onChange={(event) =>
                  onChange({ ...slot, endpoint: event.target.value }, true)
                }
                placeholder={
                  slot.provider === "ollama"
                    ? "http://127.0.0.1:11434/v1"
                    : "https://api.openai.com/v1"
                }
                spellCheck={false}
                className="text-xs"
              />
            </div>

            <div className="space-y-1.5">
              <label
                htmlFor={ids.model}
                className="block text-xs font-medium text-foreground"
              >
                {t("ai.generative.modelLabel")}
              </label>
              <AiModelCombobox
                id={ids.model}
                ariaLabel={t("ai.generative.modelAria")}
                slot="generative"
                provider={slot.provider}
                endpoint={slot.endpoint}
                credentialId={slot.credentialId}
                inlineApiKey={inlineApiKey}
                value={slot.model}
                placeholder="gpt-4.1-mini"
                onChange={(model) => onChange({ ...slot, model }, false)}
              />
            </div>
          </div>
        )}

        <SlotProbeBar
          slot="generative"
          buttonAriaLabel={t("ai.generative.probeButtonAria")}
          probe={probe}
          selectedModel={slot.model}
          hasUnsavedSlotChanges={hasUnsavedSlotChanges}
          probeDisabled={isLocalLlm && !isSelectedLocalLlmInstalled}
          allowModelSelection={!isLocalLlm}
          onProbe={onProbe}
          onSelectModel={(model) => onChange({ ...slot, model }, false)}
        />
      </CardContent>
    </Card>
  );
}

function RemoveArgChipButton({
  ariaLabel,
  onRemove,
}: {
  ariaLabel: string;
  onRemove: () => void;
}) {
  const xAnim = useAnimatedIcon({ initial: true, hover: true });

  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <button
            type="button"
            aria-label={ariaLabel}
            onClick={onRemove}
            {...xAnim.triggerProps}
            className="rounded-xs text-muted-foreground hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
          />
        }
      >
        <XIcon size={12} className="size-3" {...xAnim.iconProps} />
      </TooltipTrigger>
      <TooltipContent>{ariaLabel}</TooltipContent>
    </Tooltip>
  );
}
