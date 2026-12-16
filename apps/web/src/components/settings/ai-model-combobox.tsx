import { useEffect, useMemo, useRef, useState } from "react";
import { RefreshCwIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import {
  Combobox,
  ComboboxContent,
  ComboboxEmpty,
  ComboboxInput,
  ComboboxItem,
  ComboboxList,
} from "@/components/ui/combobox";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useListAiModels } from "@/services/queries/ai-settings";
import type {
  AiCliPreset,
  AiModelOption,
  AiSlotKind,
  ListAiModelsResult,
} from "@/services/transport/types";

export interface AiModelComboboxProps {
  id: string;
  ariaLabel: string;
  slot: AiSlotKind;
  provider: string;
  endpoint: string;
  credentialId: string | null;
  inlineApiKey?: string;
  cliPreset?: AiCliPreset | null;
  cliCommand?: string | null;
  allowEmpty?: boolean;
  value: string;
  placeholder: string;
  disabled?: boolean;
  fetchModelsOverride?: () => Promise<ListAiModelsResult>;
  fetchSignatureOverride?: string;
  canFetchOverride?: boolean;
  isLoadingOverride?: boolean;
  onChange: (nextModel: string) => void;
}

const PROVIDER_REQUIRES_KEY = new Set(["jevApi", "openai", "anthropic", "openaiCompatible"]);

export function AiModelCombobox({
  id,
  ariaLabel,
  slot,
  provider,
  endpoint,
  credentialId,
  inlineApiKey,
  cliPreset = null,
  cliCommand = null,
  allowEmpty = false,
  value,
  placeholder,
  disabled = false,
  fetchModelsOverride,
  fetchSignatureOverride,
  canFetchOverride,
  isLoadingOverride = false,
  onChange,
}: AiModelComboboxProps) {
  const { t } = useTranslation("settings");
  const listModelsMutation = useListAiModels();
  const [remoteResult, setRemoteResult] = useState<{
    signature: string;
    models: AiModelOption[];
    note: string | null;
    error: string | null;
  } | null>(null);
  const lastFetchedSignatureRef = useRef<string | null>(null);
  const requestSeqRef = useRef(0);

  const isCli = provider === "aiCli" || Boolean(fetchModelsOverride);
  const isDiscoveryPending = listModelsMutation.isPending || isLoadingOverride;
  const trimmedEndpoint = endpoint.trim();
  const trimmedApiKey = inlineApiKey?.trim() || "";
  const trimmedCliCommand = cliCommand?.trim() || "";
  const effectiveCliPreset = cliPreset ?? "custom";
  const hasAuthMaterial =
    Boolean(credentialId) || trimmedApiKey.length > 0 || !PROVIDER_REQUIRES_KEY.has(provider);
  const canFetch = fetchModelsOverride
    ? !disabled && (canFetchOverride ?? true)
    : !disabled &&
      provider !== "disabled" &&
      (provider === "aiCli"
        ? effectiveCliPreset !== "custom" || trimmedCliCommand.length > 0
        : trimmedEndpoint.length > 0 && hasAuthMaterial);

  const requestSignature =
    fetchSignatureOverride ??
    JSON.stringify([
      slot,
      provider,
      provider === "aiCli" ? "cli://local" : trimmedEndpoint,
      provider === "aiCli" ? "" : credentialId ?? "",
      provider === "aiCli" ? "" : trimmedApiKey,
      provider === "aiCli" ? effectiveCliPreset : "",
      provider === "aiCli" ? trimmedCliCommand : "",
    ]);

  const remoteModelItems = useMemo(
    () => (canFetch && remoteResult?.signature === requestSignature ? remoteResult.models : []),
    [canFetch, remoteResult, requestSignature],
  );
  const remoteNote =
    canFetch && remoteResult?.signature === requestSignature ? remoteResult.note : null;
  const fetchError =
    canFetch && remoteResult?.signature === requestSignature ? remoteResult.error : null;

  const fetchModels = async (force = false) => {
    if (!canFetch) {
      return;
    }
    if (!force && lastFetchedSignatureRef.current === requestSignature) {
      return;
    }
    lastFetchedSignatureRef.current = requestSignature;
    const requestSeq = ++requestSeqRef.current;
    try {
      const result = fetchModelsOverride
        ? await fetchModelsOverride()
        : await listModelsMutation.mutateAsync({
            slot,
            provider,
            endpoint: provider === "aiCli" ? "cli://local" : trimmedEndpoint,
            credentialId: provider === "aiCli" ? null : credentialId,
            apiKey:
              provider === "aiCli"
                ? null
                : trimmedApiKey.length > 0
                  ? trimmedApiKey
                  : null,
            cliPreset: provider === "aiCli" ? effectiveCliPreset : null,
            cliCommand: provider === "aiCli" ? trimmedCliCommand || null : null,
          });
      if (requestSeqRef.current !== requestSeq) {
        return;
      }
      const normalizedItems: AiModelOption[] =
        result.modelItems && result.modelItems.length > 0
          ? result.modelItems
          : result.models.map((modelId) => ({ id: modelId, label: modelId }));
      setRemoteResult({
        signature: requestSignature,
        models: normalizedItems,
        note: result.note ?? null,
        error: null,
      });
    } catch (error) {
      if (requestSeqRef.current !== requestSeq) {
        return;
      }
      setRemoteResult({
        signature: requestSignature,
        models: [],
        note: null,
        error: force
          ? error instanceof Error
            ? error.message
            : t(isCli ? "ai.models.cliEmptyHint" : "ai.models.emptyHint")
          : null,
      });
    }
  };

  useEffect(() => {
    if (!canFetch) {
      requestSeqRef.current += 1;
      lastFetchedSignatureRef.current = null;
      return;
    }
    const timer = window.setTimeout(() => {
      void fetchModels(false);
    }, 450);
    return () => {
      requestSeqRef.current += 1;
      window.clearTimeout(timer);
    };
    // Intentionally keyed on normalized requestSignature + canFetch to avoid redundant calls while typing.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [canFetch, requestSignature]);

  const itemLabelMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const item of remoteModelItems) {
      if (!map.has(item.id)) {
        map.set(item.id, item.label);
      }
    }
    return map;
  }, [remoteModelItems]);

  const comboboxItems = useMemo(() => {
    const trimmedCurrent = value.trim();
    const remoteIds = remoteModelItems.map((item) => item.id);
    const merged = trimmedCurrent ? [trimmedCurrent, ...remoteIds] : remoteIds;
    return Array.from(new Set(merged));
  }, [remoteModelItems, value]);

  return (
    <div className="space-y-1">
      <div className="flex items-center gap-1.5">
        <Combobox
          items={comboboxItems}
          value={value.trim() ? value : null}
          inputValue={value}
          onValueChange={(nextValue) => {
            if (typeof nextValue === "string") {
              onChange(nextValue);
            } else if (nextValue === null && allowEmpty) {
              onChange("");
            }
          }}
          onInputValueChange={(nextInputValue, eventDetails) => {
            if (
              eventDetails.reason === "input-change" ||
              eventDetails.reason === "input-clear" ||
              eventDetails.reason === "clear-press"
            ) {
              onChange(nextInputValue);
            }
          }}
        >
          <ComboboxInput
            id={id}
            aria-label={ariaLabel}
            disabled={disabled}
            placeholder={placeholder}
            spellCheck={false}
            className="h-8 flex-1 text-xs"
            showTrigger
          />
          <ComboboxContent>
            <ComboboxList>
              {comboboxItems.map((modelId) => {
                const label = itemLabelMap.get(modelId);
                const showLabel = label && label !== modelId;
                return (
                  <ComboboxItem key={modelId} value={modelId} className="font-mono text-xs">
                    <span>{modelId}</span>
                    {showLabel && (
                      <span className="ml-1.5 font-sans text-[10px] text-muted-foreground">
                        ({label})
                      </span>
                    )}
                  </ComboboxItem>
                );
              })}
            </ComboboxList>
            <ComboboxEmpty className="px-2 py-2 text-xs">
              {isDiscoveryPending
                ? t("ai.models.loadingLabel")
                : t(isCli ? "ai.models.cliEmptyHint" : "ai.models.emptyHint")}
            </ComboboxEmpty>
          </ComboboxContent>
        </Combobox>

        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant="outline"
                size="icon-sm"
                disabled={!canFetch || isDiscoveryPending}
                aria-label={t(isCli ? "ai.models.cliRefreshTooltip" : "ai.models.refreshTooltip")}
                onClick={() => void fetchModels(true)}
                className="shrink-0"
              />
            }
          >
            <RefreshCwIcon
              className={
                isDiscoveryPending ? "size-3.5 animate-spin" : "size-3.5"
              }
              aria-hidden="true"
            />
          </TooltipTrigger>
          <TooltipContent>
            {t(isCli ? "ai.models.cliRefreshTooltip" : "ai.models.refreshTooltip")}
          </TooltipContent>
        </Tooltip>
      </div>

      {isDiscoveryPending ? (
        <p className="text-[11px] text-muted-foreground">{t("ai.models.loadingLabel")}</p>
      ) : fetchError ? (
        <p className="text-[11px] text-destructive">{fetchError}</p>
      ) : remoteNote ? (
        <p className="text-[11px] text-muted-foreground">{remoteNote}</p>
      ) : comboboxItems.length > 0 && remoteModelItems.length > 0 ? (
        <p className="text-[11px] text-muted-foreground">
          {t("ai.models.countHint", { count: remoteModelItems.length })}
        </p>
      ) : canFetch ? (
        <p className="text-[11px] text-muted-foreground">
          {t(isCli ? "ai.models.cliEmptyHint" : "ai.models.emptyHint")}
        </p>
      ) : null}
    </div>
  );
}
