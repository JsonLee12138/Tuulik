import { ActivityIcon, ChevronDownIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { DECISION_PROVIDER_OPTIONS } from "@/lib/format";
import type {
  CredentialSummary,
  DecisionProvider,
  DecisionSlotConfig,
} from "@/services/transport";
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
  onChange,
  onProbe,
  onOpenCredentialsTab,
}: DecisionSlotCardProps) {
  const { t } = useTranslation("settings");
  const isDecisionActive = slot.enabled && slot.provider !== "disabled";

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
            <div className="relative">
              <select
                id={ids.provider}
                aria-label={t("ai.decision.providerAria")}
                value={slot.provider}
                onChange={(event) => {
                  const provider = event.target.value as DecisionProvider;
                  onChange(
                    {
                      ...slot,
                      provider,
                      enabled: provider !== "disabled",
                    },
                    true,
                  );
                }}
                className="h-8 w-full min-w-0 appearance-none rounded-lg border border-input bg-transparent py-1 pr-8 pl-2.5 text-xs text-foreground transition-colors outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 dark:bg-input/30"
              >
                {DECISION_PROVIDER_OPTIONS.map((option) => (
                  <option key={option.value} value={option.value}>
                    {getProviderLabel(option.value)}
                  </option>
                ))}
              </select>
              <ChevronDownIcon
                className="pointer-events-none absolute top-1/2 right-2.5 size-3.5 -translate-y-1/2 text-muted-foreground"
                aria-hidden="true"
              />
            </div>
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
            <Input
              id={ids.model}
              aria-label={t("ai.decision.modelAria")}
              value={slot.model}
              disabled={!isDecisionActive}
              onChange={(event) =>
                onChange({ ...slot, model: event.target.value }, false)
              }
              placeholder="laya-triage-1.5b-q4"
              spellCheck={false}
              className="text-xs"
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
