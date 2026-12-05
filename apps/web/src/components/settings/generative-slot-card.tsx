import { useState, type KeyboardEvent } from "react";
import {
  ChevronDownIcon,
  PlusIcon,
  SparklesIcon,
  TerminalIcon,
  XIcon,
} from "lucide-react";
import { useTranslation } from "react-i18next";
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
  AI_CLI_PRESET_OPTIONS,
  GENERATIVE_PROVIDER_OPTIONS,
} from "@/lib/format";
import type {
  AiCliPreset,
  CredentialSummary,
  GenerativeProvider,
  GenerativeSlotConfig,
} from "@/services/transport";
import { CredentialReferenceSelect } from "./credential-reference-select";
import { SlotProbeBar, type SlotProbeState } from "./slot-probe-bar";

export interface GenerativeSlotCardProps {
  baseId: string;
  slot: GenerativeSlotConfig;
  credentials: CredentialSummary[];
  probe: SlotProbeState;
  hasUnsavedSlotChanges: boolean;
  onChange: (next: GenerativeSlotConfig, invalidateProbe?: boolean) => void;
  onProbe: () => void;
  onOpenCredentialsTab?: () => void;
}

export function GenerativeSlotCard({
  baseId,
  slot,
  credentials,
  probe,
  hasUnsavedSlotChanges,
  onChange,
  onProbe,
  onOpenCredentialsTab,
}: GenerativeSlotCardProps) {
  const { t } = useTranslation("settings");
  const [newCliArg, setNewCliArg] = useState("");
  const isAiCli = slot.provider === "aiCli";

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
      case "aiCli":
        return t("ai.generative.providers.aiCli");
    }
  };

  const ids = {
    provider: `${baseId}-gen-provider`,
    endpoint: `${baseId}-gen-endpoint`,
    model: `${baseId}-gen-model`,
    credential: `${baseId}-gen-credential`,
    cliPreset: `${baseId}-gen-cli-preset`,
    cliCommand: `${baseId}-gen-cli-command`,
    cliArgInput: `${baseId}-gen-cli-arg`,
  };

  const handleProviderChange = (provider: GenerativeProvider) => {
    const nextSlot: GenerativeSlotConfig = {
      ...slot,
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
    onChange(nextSlot, true);
  };

  const handleCliPresetChange = (preset: AiCliPreset) => {
    const prevDefault = AI_CLI_PRESET_OPTIONS.find(
      (item) => item.value === slot.cliPreset,
    )?.defaultCommand;
    const nextDefault =
      AI_CLI_PRESET_OPTIONS.find((item) => item.value === preset)?.defaultCommand ??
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
          <Badge variant="outline" className="rounded-sm text-[11px]">
            {isAiCli ? t("ai.generative.cliBadge") : t("ai.generative.apiBadge")}
          </Badge>
        </div>
      </CardHeader>

      <CardContent className="space-y-3.5 px-4 py-0">
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div className="space-y-1.5">
            <label
              htmlFor={ids.provider}
              className="block text-xs font-medium text-foreground"
            >
              {t("ai.generative.providerLabel")}
            </label>
            <div className="relative">
              <select
                id={ids.provider}
                aria-label={t("ai.generative.providerAria")}
                value={slot.provider}
                onChange={(event) =>
                  handleProviderChange(event.target.value as GenerativeProvider)
                }
                className="h-8 w-full min-w-0 appearance-none rounded-lg border border-input bg-transparent py-1 pr-8 pl-2.5 text-xs text-foreground transition-colors outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 dark:bg-input/30"
              >
                {GENERATIVE_PROVIDER_OPTIONS.map((option) => (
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

          {isAiCli ? (
            <div className="space-y-1.5">
              <label
                htmlFor={ids.cliPreset}
                className="block text-xs font-medium text-foreground"
              >
                {t("ai.generative.cliPresetLabel")}
              </label>
              <div className="relative">
                <select
                  id={ids.cliPreset}
                  aria-label={t("ai.generative.cliPresetAria")}
                  value={slot.cliPreset ?? "custom"}
                  onChange={(event) =>
                    handleCliPresetChange(event.target.value as AiCliPreset)
                  }
                  className="h-8 w-full min-w-0 appearance-none rounded-lg border border-input bg-transparent py-1 pr-8 pl-2.5 text-xs text-foreground transition-colors outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 dark:bg-input/30"
                >
                  {AI_CLI_PRESET_OPTIONS.map((option) => (
                    <option key={option.value} value={option.value}>
                      {option.value === "custom"
                        ? t("ai.generative.cliPresets.custom")
                        : option.label}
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
        </div>

        {isAiCli ? (
          <div className="space-y-3">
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
                  onChange={(event) => setNewCliArg(event.target.value)}
                  onKeyDown={handleCliArgKeyDown}
                  placeholder={t("ai.generative.cliExtraArgPlaceholder")}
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
                  {t("ai.generative.addArgButton")}
                </Button>
              </div>

              {slot.cliExtraArgs.length > 0 ? (
                <div className="flex flex-wrap items-center gap-1.5 pt-1">
                  {slot.cliExtraArgs.map((arg, index) => (
                    <Badge
                      key={`${arg}-${index}`}
                      variant="secondary"
                      className="h-6 gap-1 rounded-md px-2 font-mono text-[11px]"
                    >
                      <span>{arg}</span>
                      <button
                        type="button"
                        aria-label={t("ai.generative.removeArgAria", { arg })}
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
                  {t("ai.generative.noExtraArgs")}
                </p>
              )}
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
              <Input
                id={ids.model}
                aria-label={t("ai.generative.modelAria")}
                value={slot.model}
                onChange={(event) =>
                  onChange({ ...slot, model: event.target.value }, false)
                }
                placeholder="gpt-4.1-mini"
                spellCheck={false}
                className="text-xs"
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
          allowModelSelection={!isAiCli}
          onProbe={onProbe}
          onSelectModel={
            isAiCli ? undefined : (model) => onChange({ ...slot, model }, false)
          }
        />
      </CardContent>
    </Card>
  );
}
