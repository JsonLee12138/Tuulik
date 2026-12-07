import { ActivityIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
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
import { DECISION_PROVIDER_OPTIONS } from "@/lib/format";
import type {
  CredentialSummary,
  DecisionProvider,
  DecisionSlotConfig,
} from "@/services/transport";
import { AiModelCombobox } from "./ai-model-combobox";
import { CredentialReferenceSelect } from "./credential-reference-select";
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
  const isDecisionActive = slot.enabled && slot.provider !== "disabled";
  const selectedCredential = credentials.find(
    (item) => item.id === slot.credentialId,
  );
  const supportsInlineApiKey = isDecisionActive && slot.provider === "jevApi";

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
    provider: `${baseId}-decision-provider`,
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
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div className="space-y-1.5">
            <label
              htmlFor={ids.provider}
              className="block text-xs font-medium text-foreground"
            >
              {t("ai.decision.providerLabel")}
            </label>
            <Select
              value={slot.provider}
              onValueChange={(nextValue) => {
                if (!nextValue) {
                  return;
                }
                const provider = nextValue as DecisionProvider;
                onChange(
                  {
                    ...slot,
                    provider,
                    enabled: provider !== "disabled",
                  },
                  true,
                );
              }}
            >
              <SelectTrigger
                id={ids.provider}
                aria-label={t("ai.decision.providerAria")}
                className="h-8 w-full min-w-0 text-xs"
              >
                <SelectValue>{getProviderLabel(slot.provider)}</SelectValue>
              </SelectTrigger>
              <SelectContent>
                {DECISION_PROVIDER_OPTIONS.map((option) => (
                  <SelectItem key={option.value} value={option.value}>
                    {getProviderLabel(option.value)}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>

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
        </div>

        {supportsInlineApiKey && onInlineApiKeyChange && (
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
