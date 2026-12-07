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
import type { AiSlotKind } from "@/services/transport";

export interface AiModelComboboxProps {
  id: string;
  ariaLabel: string;
  slot: AiSlotKind;
  provider: string;
  endpoint: string;
  credentialId: string | null;
  inlineApiKey?: string;
  value: string;
  placeholder: string;
  disabled?: boolean;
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
  value,
  placeholder,
  disabled = false,
  onChange,
}: AiModelComboboxProps) {
  const { t } = useTranslation("settings");
  const listModelsMutation = useListAiModels();
  const [remoteResult, setRemoteResult] = useState<{
    signature: string;
    models: string[];
    error: string | null;
  } | null>(null);
  const lastFetchedSignatureRef = useRef<string | null>(null);
  const requestSeqRef = useRef(0);

  const trimmedEndpoint = endpoint.trim();
  const trimmedApiKey = inlineApiKey?.trim() || "";
  const hasAuthMaterial =
    Boolean(credentialId) || trimmedApiKey.length > 0 || !PROVIDER_REQUIRES_KEY.has(provider);
  const canFetch = !disabled && provider !== "disabled" && provider !== "aiCli" && trimmedEndpoint.length > 0 && hasAuthMaterial;

  const requestSignature = JSON.stringify([
    slot,
    provider,
    trimmedEndpoint,
    credentialId ?? "",
    trimmedApiKey,
  ]);

  const remoteModels = useMemo(
    () => (canFetch && remoteResult?.signature === requestSignature ? remoteResult.models : []),
    [canFetch, remoteResult, requestSignature],
  );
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
      const result = await listModelsMutation.mutateAsync({
        slot,
        provider,
        endpoint: trimmedEndpoint,
        credentialId,
        apiKey: trimmedApiKey.length > 0 ? trimmedApiKey : null,
      });
      if (requestSeqRef.current !== requestSeq) {
        return;
      }
      setRemoteResult({
        signature: requestSignature,
        models: result.models,
        error: null,
      });
    } catch (error) {
      if (requestSeqRef.current !== requestSeq) {
        return;
      }
      setRemoteResult({
        signature: requestSignature,
        models: [],
        error: force
          ? error instanceof Error
            ? error.message
            : t("ai.models.emptyHint")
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

  const comboboxItems = useMemo(() => {
    const trimmedCurrent = value.trim();
    const merged = trimmedCurrent ? [trimmedCurrent, ...remoteModels] : [...remoteModels];
    return Array.from(new Set(merged));
  }, [remoteModels, value]);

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
              {comboboxItems.map((modelId) => (
                <ComboboxItem key={modelId} value={modelId} className="font-mono text-xs">
                  {modelId}
                </ComboboxItem>
              ))}
            </ComboboxList>
            <ComboboxEmpty className="px-2 py-2 text-xs">
              {listModelsMutation.isPending
                ? t("ai.models.loadingLabel")
                : t("ai.models.emptyHint")}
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
                disabled={!canFetch || listModelsMutation.isPending}
                aria-label={t("ai.models.refreshTooltip")}
                onClick={() => void fetchModels(true)}
                className="shrink-0"
              />
            }
          >
            <RefreshCwIcon
              className={
                listModelsMutation.isPending ? "size-3.5 animate-spin" : "size-3.5"
              }
              aria-hidden="true"
            />
          </TooltipTrigger>
          <TooltipContent>{t("ai.models.refreshTooltip")}</TooltipContent>
        </Tooltip>
      </div>

      {listModelsMutation.isPending ? (
        <p className="text-[11px] text-muted-foreground">{t("ai.models.loadingLabel")}</p>
      ) : fetchError ? (
        <p className="text-[11px] text-destructive">{fetchError}</p>
      ) : remoteModels.length > 0 ? (
        <p className="text-[11px] text-muted-foreground">
          {t("ai.models.countHint", { count: remoteModels.length })}
        </p>
      ) : canFetch ? (
        <p className="text-[11px] text-muted-foreground">{t("ai.models.emptyHint")}</p>
      ) : null}
    </div>
  );
}
