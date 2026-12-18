import { useEffect, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  DownloadIcon,
  Trash2Icon,
  XIcon,
} from "@animateicons/react/lucide";
import {
  ActivityIcon,
  AlertTriangleIcon,
  Loader2Icon,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { AnimatedIconButton } from "@/components/settings/animated-icon-button";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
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
import { Switch } from "@/components/ui/switch";
import { toast } from "@/components/ui/toast";
import {
  subscribeLayaDownloadProgress,
  type LayaDownloadProgressEvent,
} from "@/hooks/use-daemon-events";
import { DECISION_PROVIDER_OPTIONS } from "@/lib/format";
import { tuulikQueryKeys } from "@/services/queries/workbench";
import type {
  CredentialSummary,
  DecisionProvider,
  DecisionSlotConfig,
  LayaMirrorSource,
  LayaModelVariant,
  LayaRuntimeStatus,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import { AiModelCombobox } from "./ai-model-combobox";
import { CredentialReferenceSelect } from "./credential-reference-select";
import { ProviderRadioGroup } from "./provider-radio-group";
import { SlotProbeBar, type SlotProbeState } from "./slot-probe-bar";

function clampThreshold(value: number): number {
  if (!Number.isFinite(value)) {
    return 0.75;
  }
  return Math.round(Math.min(1, Math.max(0, value)) * 100) / 100;
}

export interface DecisionSlotCardProps {
  baseId: string;
  slot: DecisionSlotConfig;
  credentials: CredentialSummary[];
  probe: SlotProbeState;
  hasUnsavedSlotChanges: boolean;
  inlineApiKey?: string;
  onInlineApiKeyChange?: (value: string) => void;
  onChange: (next: DecisionSlotConfig, invalidateProbe?: boolean) => void;
  onProbe: () => void;
  onOpenCredentialsTab?: () => void;
}

function formatLayaBytes(bytes: number): string {
  if (bytes >= 1_000_000_000) {
    return `${(bytes / 1_000_000_000).toFixed(2)} GB`;
  }
  if (bytes >= 1_000_000) {
    return `${(bytes / 1_000_000).toFixed(1)} MB`;
  }
  if (bytes >= 1_000) {
    return `${Math.round(bytes / 1_000)} KB`;
  }
  return `${bytes} B`;
}

export function DecisionSlotCard({
  baseId,
  slot,
  credentials,
  probe,
  hasUnsavedSlotChanges,
  inlineApiKey = "",
  onInlineApiKeyChange,
  onChange,
  onProbe,
  onOpenCredentialsTab,
}: DecisionSlotCardProps) {
  const { t } = useTranslation("settings");
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  const isDecisionActive = slot.enabled && slot.provider !== "disabled";
  const selectedCredential = credentials.find(
    (item) => item.id === slot.credentialId,
  );
  const supportsInlineApiKey = isDecisionActive && slot.provider === "jevApi";

  const [variantOverride, setSelectedVariant] =
    useState<LayaModelVariant | null>(null);
  const [selectedMirror, setSelectedMirror] =
    useState<LayaMirrorSource>("hfMirror");
  const [downloadProgress, setDownloadProgress] =
    useState<LayaDownloadProgressEvent | null>(null);
  const [lastFailureMessage, setLastFailureMessage] = useState<string | null>(
    null,
  );

  const layaStatusQuery = useQuery<LayaRuntimeStatus>({
    queryKey: tuulikQueryKeys.layaRuntimeStatus(),
    queryFn: () =>
      transport.getLayaRuntimeStatus
        ? transport.getLayaRuntimeStatus()
        : Promise.resolve({
            installed: false,
            running: false,
            downloading: false,
            variant: null,
            endpoint: "http://127.0.0.1:18421",
            modelName: "laya-multilingual-onnx-int8",
            diskBytes: 0,
            ortReady: false,
            lastError: null,
            progressStage: null,
            progressPercent: null,
            downloadedBytes: null,
            totalBytes: null,
          }),
    enabled: slot.provider === "layaLocal",
    staleTime: 10_000,
    refetchInterval: (query) =>
      query.state.data?.downloading || downloadProgress !== null ? 1500 : false,
  });

  const selectedVariant: LayaModelVariant =
    variantOverride ?? layaStatusQuery.data?.variant ?? "int8";

  useEffect(() => {
    return subscribeLayaDownloadProgress((evt) => {
      if (evt.done) {
        setDownloadProgress(null);
        void Promise.all([
          queryClient.invalidateQueries({
            queryKey: tuulikQueryKeys.layaRuntimeStatus(),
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
            title: t("ai.decision.layaRuntime.toastErrorTitle"),
            description: evt.error,
          });
        } else if (evt.stage === "cancelled") {
          setLastFailureMessage(null);
          toast.add({
            type: "info",
            title: t("ai.decision.layaRuntime.toastCancelled"),
          });
        } else {
          setLastFailureMessage(null);
          toast.add({
            type: "success",
            title: t("ai.decision.layaRuntime.toastReadyTitle"),
            description: t("ai.decision.layaRuntime.toastReadyDesc"),
          });
        }
      } else {
        setLastFailureMessage(null);
        setDownloadProgress(evt);
      }
    });
  }, [queryClient, t]);

  const downloadMutation = useMutation({
    mutationFn: async () => {
      if (!transport.downloadLayaModel) {
        throw new Error(t("ai.decision.layaRuntime.unsupported"));
      }
      return transport.downloadLayaModel({
        variant: selectedVariant,
        mirror: selectedMirror,
      });
    },
    onSuccess: (res) => {
      if (res.started) {
        setLastFailureMessage(null);
        setDownloadProgress({
          stage: "runtime",
          downloadedBytes: 0,
          totalBytes: null,
          percent: 1,
          done: false,
          error: null,
        });
        void queryClient.invalidateQueries({
          queryKey: tuulikQueryKeys.layaRuntimeStatus(),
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
        title: t("ai.decision.layaRuntime.toastErrorTitle"),
        description: message,
      });
    },
  });

  const cancelDownloadMutation = useMutation({
    mutationFn: async () => {
      if (!transport.cancelLayaDownload) {
        return { cancelled: false };
      }
      return transport.cancelLayaDownload();
    },
    onSuccess: async (res) => {
      setDownloadProgress(null);
      await queryClient.invalidateQueries({
        queryKey: tuulikQueryKeys.layaRuntimeStatus(),
      });
      toast.add({
        type: "info",
        title: res.cancelled
          ? t("ai.decision.layaRuntime.toastCancelling")
          : t("ai.decision.layaRuntime.toastCancelNone"),
      });
    },
    onError: (err) => {
      const message = err instanceof Error ? err.message : String(err);
      toast.add({
        type: "error",
        title: t("ai.decision.layaRuntime.toastErrorTitle"),
        description: message,
      });
    },
  });

  const deleteModelMutation = useMutation({
    mutationFn: async () => {
      if (!transport.deleteLayaModel) {
        return { deleted: false };
      }
      return transport.deleteLayaModel();
    },
    onSuccess: async (res) => {
      setLastFailureMessage(null);
      await Promise.all([
        queryClient.invalidateQueries({
          queryKey: tuulikQueryKeys.layaRuntimeStatus(),
        }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.aiConfig() }),
      ]);
      if (res.deleted) {
        toast.add({
          type: "info",
          title: t("ai.decision.layaRuntime.toastDeleted"),
        });
      }
    },
    onError: (err) => {
      const message = err instanceof Error ? err.message : String(err);
      toast.add({
        type: "error",
        title: t("ai.decision.layaRuntime.toastErrorTitle"),
        description: message,
      });
    },
  });

  const layaStatus = layaStatusQuery.data;
  const polledProgress: LayaDownloadProgressEvent | null =
    layaStatus?.downloading
      ? {
          stage: layaStatus.progressStage ?? "runtime",
          downloadedBytes: layaStatus.downloadedBytes ?? 0,
          totalBytes: layaStatus.totalBytes ?? null,
          percent: layaStatus.progressPercent ?? 1,
          done: false,
          error: null,
        }
      : null;
  const effectiveProgress =
    downloadProgress &&
    (layaStatus?.downloading !== false ||
      (layaStatus?.lastError === null && !layaStatus?.installed))
      ? downloadProgress
      : polledProgress;
  const isDownloadingLaya =
    Boolean(effectiveProgress) || Boolean(layaStatus?.downloading);
  const effectiveLayaError =
    !isDownloadingLaya
      ? (lastFailureMessage ?? layaStatus?.lastError ?? null)
      : null;

  const getProviderLabel = (provider: DecisionProvider) => {
    switch (provider) {
      case "layaLocal":
        return t("ai.decision.providers.layaLocal");
      case "jevApi":
        return t("ai.decision.providers.jevApi");
      case "disabled":
        return t("ai.decision.providers.disabled");
    }
  };

  const ids = {
    enabled: `${baseId}-decision-enabled`,
    endpoint: `${baseId}-decision-endpoint`,
    model: `${baseId}-decision-model`,
    credential: `${baseId}-decision-credential`,
    inlineApiKey: `${baseId}-decision-inline-key`,
    thresholdRange: `${baseId}-decision-threshold-range`,
    thresholdNumber: `${baseId}-decision-threshold-number`,
  };

  return (
    <Card className="gap-3.5 py-4 shadow-none">
      <CardHeader className="px-4 py-0">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="space-y-0.5">
            <CardTitle className="flex items-center gap-2 text-sm font-semibold">
              <ActivityIcon
                className="size-4 text-muted-foreground"
                aria-hidden="true"
              />
              {t("ai.decision.title")}
            </CardTitle>
            <CardDescription className="text-xs">
              {t("ai.decision.description")}
            </CardDescription>
          </div>
          <div className="flex items-center gap-2">
            <label htmlFor={ids.enabled} className="text-xs text-muted-foreground">
              {isDecisionActive ? t("ai.decision.enabled") : t("ai.decision.disabled")}
            </label>
            <Switch
              id={ids.enabled}
              aria-label={t("ai.decision.switchAria")}
              checked={isDecisionActive}
              onCheckedChange={(checked) =>
                onChange(
                  {
                    ...slot,
                    enabled: checked,
                    provider:
                      checked && slot.provider === "disabled"
                        ? "layaLocal"
                        : slot.provider,
                  },
                  true,
                )
              }
            />
          </div>
        </div>
      </CardHeader>

      <CardContent className="space-y-3.5 px-4 py-0">
        <ProviderRadioGroup<DecisionProvider>
          label={t("ai.decision.providerLabel")}
          ariaLabel={t("ai.decision.providerAria")}
          value={slot.provider}
          disabled={!isDecisionActive}
          columnsClassName="grid-cols-1 sm:grid-cols-2"
          options={DECISION_PROVIDER_OPTIONS.filter(
            (option) => option.value !== "disabled",
          ).map((option) => ({
            value: option.value,
            label: getProviderLabel(option.value),
            description: t(`ai.decision.providerHints.${option.value}`),
          }))}
          onChange={(provider) =>
            onChange(
              {
                ...slot,
                provider,
                enabled: true,
              },
              true,
            )
          }
        />

        {supportsInlineApiKey && onInlineApiKeyChange ? (
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <CredentialReferenceSelect
              id={ids.credential}
              ariaLabel={t("ai.decision.credentialAria")}
              value={slot.credentialId}
              disabled={!isDecisionActive}
              emptyOptionLabel={t("ai.decision.credentialEmpty")}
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
                aria-label={t("ai.decision.inlineApiKeyAria")}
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
            ariaLabel={t("ai.decision.credentialAria")}
            value={slot.credentialId}
            disabled={!isDecisionActive}
            emptyOptionLabel={t("ai.decision.credentialEmpty")}
            credentials={credentials}
            onChange={(nextCredentialId) =>
              onChange({ ...slot, credentialId: nextCredentialId }, true)
            }
            onOpenCredentialsTab={onOpenCredentialsTab}
          />
        )}

        {slot.provider === "layaLocal" && (
          <div className="space-y-2.5 rounded-lg border border-border bg-muted/25 p-3">
            <div className="flex flex-wrap items-start justify-between gap-2">
              <div className="space-y-0.5">
                <p className="text-xs font-semibold text-foreground">
                  {t("ai.decision.layaRuntime.title")}
                </p>
                <p className="text-[11px] leading-relaxed text-muted-foreground">
                  {t("ai.decision.layaRuntime.description")}
                </p>
              </div>
              <Badge
                variant={
                  layaStatus?.running
                    ? "default"
                    : layaStatus?.installed
                      ? "secondary"
                      : "outline"
                }
                className="shrink-0 text-[10px]"
              >
                {layaStatus?.running
                  ? t("ai.decision.layaRuntime.statusRunning")
                  : layaStatus?.installed
                    ? t("ai.decision.layaRuntime.statusInstalled")
                    : t("ai.decision.layaRuntime.statusNotInstalled")}
              </Badge>
            </div>

            <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
              <div className="space-y-1">
                <span className="block text-[11px] font-medium text-foreground">
                  {t("ai.decision.layaRuntime.variantLabel")}
                </span>
                <Select
                  value={selectedVariant}
                  disabled={isDownloadingLaya}
                  onValueChange={(next) => {
                    if (next === "int8" || next === "fp32") {
                      setSelectedVariant(next);
                    }
                  }}
                >
                  <SelectTrigger className="h-8 w-full min-w-0 bg-background text-xs">
                    <SelectValue>
                      {t(`ai.decision.layaRuntime.variants.${selectedVariant}`)}
                    </SelectValue>
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value="int8">
                      {t("ai.decision.layaRuntime.variants.int8")}
                    </SelectItem>
                    <SelectItem value="fp32">
                      {t("ai.decision.layaRuntime.variants.fp32")}
                    </SelectItem>
                  </SelectContent>
                </Select>
              </div>

              <div className="space-y-1">
                <span className="block text-[11px] font-medium text-foreground">
                  {t("ai.decision.layaRuntime.mirrorLabel")}
                </span>
                <Select
                  value={selectedMirror}
                  disabled={isDownloadingLaya}
                  onValueChange={(next) => {
                    if (next === "huggingFace" || next === "hfMirror") {
                      setSelectedMirror(next);
                    }
                  }}
                >
                  <SelectTrigger className="h-8 w-full min-w-0 bg-background text-xs">
                    <SelectValue>
                      {t(`ai.decision.layaRuntime.mirrors.${selectedMirror}`)}
                    </SelectValue>
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value="huggingFace">
                      {t("ai.decision.layaRuntime.mirrors.huggingFace")}
                    </SelectItem>
                    <SelectItem value="hfMirror">
                      {t("ai.decision.layaRuntime.mirrors.hfMirror")}
                    </SelectItem>
                  </SelectContent>
                </Select>
              </div>
            </div>

            {effectiveProgress && (
              <div className="space-y-1">
                <div className="flex items-center justify-between gap-2 text-[11px] text-muted-foreground">
                  <span className="truncate">
                    {t("ai.decision.layaRuntime.progressLabel", {
                      stage: t(
                        `ai.decision.layaRuntime.stages.${effectiveProgress.stage}`,
                        { defaultValue: effectiveProgress.stage },
                      ),
                      percent: effectiveProgress.percent,
                    })}
                  </span>
                  <span className="shrink-0 tabular-nums">
                    {effectiveProgress.totalBytes &&
                    effectiveProgress.totalBytes > 0
                      ? `${formatLayaBytes(effectiveProgress.downloadedBytes)} / ${formatLayaBytes(effectiveProgress.totalBytes)} (${effectiveProgress.percent}%)`
                      : `${effectiveProgress.percent}%`}
                  </span>
                </div>
                <div className="h-1.5 w-full overflow-hidden rounded-full bg-muted">
                  <div
                    className="h-full rounded-full bg-primary transition-all"
                    style={{ width: `${effectiveProgress.percent}%` }}
                  />
                </div>
              </div>
            )}

            {effectiveLayaError && (
              <Alert variant="destructive" className="py-2">
                <AlertTriangleIcon className="size-3.5" aria-hidden="true" />
                <AlertTitle className="text-xs">
                  {t("ai.decision.layaRuntime.errorAlertTitle")}
                </AlertTitle>
                <AlertDescription className="space-y-0.5 text-[11px]">
                  <p className="break-all">{effectiveLayaError}</p>
                  <p className="text-muted-foreground">
                    {t("ai.decision.layaRuntime.errorHint")}
                  </p>
                </AlertDescription>
              </Alert>
            )}

            <div className="flex flex-wrap items-center gap-2">
              <AnimatedIconButton
                type="button"
                size="xs"
                disabled={isDownloadingLaya || downloadMutation.isPending}
                onClick={() => downloadMutation.mutate()}
                className="h-7 gap-1.5 px-2.5 text-[11px]"
                renderIcon={(iconProps) =>
                  isDownloadingLaya || downloadMutation.isPending ? (
                    <Loader2Icon
                      className="size-3 animate-spin"
                      aria-hidden="true"
                    />
                  ) : (
                    <DownloadIcon size={12} className="size-3" {...iconProps} />
                  )
                }
              >
                <span>
                  {isDownloadingLaya
                    ? t("ai.decision.layaRuntime.downloadingButton")
                    : layaStatus?.installed
                      ? t("ai.decision.layaRuntime.redownload")
                      : t("ai.decision.layaRuntime.downloadAndConfigure")}
                </span>
              </AnimatedIconButton>

              {isDownloadingLaya && (
                <AnimatedIconButton
                  type="button"
                  variant="outline"
                  size="xs"
                  disabled={cancelDownloadMutation.isPending}
                  onClick={() => cancelDownloadMutation.mutate()}
                  className="h-7 gap-1 px-2 text-[11px]"
                  renderIcon={(iconProps) => (
                    <XIcon size={12} className="size-3" {...iconProps} />
                  )}
                >
                  <span>{t("ai.decision.layaRuntime.cancelDownload")}</span>
                </AnimatedIconButton>
              )}

              {layaStatus?.installed && !isDownloadingLaya && (
                <AnimatedIconButton
                  type="button"
                  variant="ghost"
                  size="xs"
                  disabled={deleteModelMutation.isPending}
                  onClick={() => deleteModelMutation.mutate()}
                  className="ml-auto h-7 gap-1 px-2 text-[11px] text-destructive hover:bg-destructive/10 hover:text-destructive"
                  renderIcon={(iconProps) => (
                    <Trash2Icon size={12} className="size-3" {...iconProps} />
                  )}
                >
                  <span>{t("ai.decision.layaRuntime.deleteModel")}</span>
                </AnimatedIconButton>
              )}
            </div>
          </div>
        )}

        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div className="space-y-1.5">
            <label
              htmlFor={ids.endpoint}
              className="block text-xs font-medium text-foreground"
            >
              {t("ai.decision.endpointLabel")}
            </label>
            <Input
              id={ids.endpoint}
              aria-label={t("ai.decision.endpointAria")}
              value={slot.endpoint}
              disabled={!isDecisionActive}
              onChange={(event) =>
                onChange({ ...slot, endpoint: event.target.value }, true)
              }
              placeholder="http://127.0.0.1:18420/v1"
              spellCheck={false}
              className="text-xs"
            />
          </div>

          <div className="space-y-1.5">
            <label
              htmlFor={ids.model}
              className="block text-xs font-medium text-foreground"
            >
              {t("ai.decision.modelLabel")}
            </label>
            <AiModelCombobox
              id={ids.model}
              ariaLabel={t("ai.decision.modelAria")}
              slot="decision"
              provider={slot.provider}
              endpoint={slot.endpoint}
              credentialId={slot.credentialId}
              inlineApiKey={inlineApiKey}
              value={slot.model}
              placeholder="laya-triage-1.5b-q4"
              disabled={!isDecisionActive}
              onChange={(model) => onChange({ ...slot, model }, false)}
            />
          </div>
        </div>

        <div className="space-y-1.5">
          <div className="flex items-center justify-between gap-2">
            <label
              htmlFor={ids.thresholdNumber}
              className="text-xs font-medium text-foreground"
            >
              {t("ai.decision.thresholdLabel")}
            </label>
            <span className="text-xs font-semibold tabular-nums text-foreground">
              {slot.confidenceThreshold.toFixed(2)}
            </span>
          </div>
          <div className="flex items-center gap-3">
            <input
              id={ids.thresholdRange}
              type="range"
              min={0}
              max={1}
              step={0.05}
              disabled={!isDecisionActive}
              aria-label={t("ai.decision.thresholdSliderAria")}
              value={slot.confidenceThreshold}
              onChange={(event) =>
                onChange(
                  {
                    ...slot,
                    confidenceThreshold: clampThreshold(Number(event.target.value)),
                  },
                  false,
                )
              }
              className="h-2 flex-1 cursor-pointer accent-foreground disabled:cursor-not-allowed disabled:opacity-50"
            />
            <Input
              id={ids.thresholdNumber}
              type="number"
              min={0}
              max={1}
              step={0.05}
              disabled={!isDecisionActive}
              aria-label={t("ai.decision.thresholdNumberAria")}
              value={slot.confidenceThreshold}
              onChange={(event) => {
                const parsed = Number(event.target.value);
                if (!Number.isNaN(parsed)) {
                  onChange(
                    { ...slot, confidenceThreshold: clampThreshold(parsed) },
                    false,
                  );
                }
              }}
              className="h-8 w-20 text-right text-xs tabular-nums"
            />
          </div>
        </div>

        <SlotProbeBar
          slot="decision"
          buttonAriaLabel={t("ai.decision.probeButtonAria")}
          probe={probe}
          selectedModel={slot.model}
          hasUnsavedSlotChanges={hasUnsavedSlotChanges}
          allowModelSelection
          onProbe={onProbe}
          onSelectModel={(model) => onChange({ ...slot, model }, false)}
        />
      </CardContent>
    </Card>
  );
}
