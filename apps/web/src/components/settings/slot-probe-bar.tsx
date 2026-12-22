import { useState } from "react";
import { CopyIcon, KeyRoundIcon, ZapIcon } from "@animateicons/react/lucide";
import {
  CheckCircle2Icon,
  InfoIcon,
  Loader2Icon,
  RefreshCwIcon,
  TerminalIcon,
  XCircleIcon,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { AnimatedIconButton } from "@/components/settings/animated-icon-button";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { toast } from "@/components/ui/toast";
import { formatLatencyMs } from "@/lib/format";
import { isString } from "@/lib/utils";
import type { AiProbeResult, AiSlotKind } from "@/services/transport";

export interface SlotProbeState {
  status: "idle" | "probing" | "done" | "error";
  result: AiProbeResult | null;
  error: string | null;
}

export interface SlotProbeBarProps {
  slot: AiSlotKind;
  buttonAriaLabel: string;
  probe: SlotProbeState;
  selectedModel: string;
  hasUnsavedSlotChanges: boolean;
  probeDisabled?: boolean;
  allowModelSelection?: boolean;
  isLaunchingCliLogin?: boolean;
  onProbe: () => void;
  onSelectModel?: (model: string) => void;
  onLaunchCliLogin?: (authMethodId: string | null) => void;
}

export function SlotProbeBar({
  slot,
  buttonAriaLabel,
  probe,
  selectedModel,
  hasUnsavedSlotChanges,
  probeDisabled = false,
  allowModelSelection = true,
  isLaunchingCliLogin = false,
  onProbe,
  onSelectModel,
  onLaunchCliLogin,
}: SlotProbeBarProps) {
  const { t } = useTranslation("settings");
  const [selectedAuthMethodId, setSelectedAuthMethodId] = useState<string | null>(null);
  const isProbing = probe.status === "probing";

  const authMethods = probe.result?.authMethods ?? [];

  const effectiveAuthMethodId =
    selectedAuthMethodId && authMethods.some((m) => m.id === selectedAuthMethodId)
      ? selectedAuthMethodId
      : (authMethods[0]?.id ?? "");

  const handleCopyCommand = async (cmd: string) => {
    try {
      await navigator.clipboard.writeText(cmd);
      toast.add({
        type: "success",
        title: t("ai.probe.commandCopiedTitle"),
      });
    } catch {
      toast.add({
        type: "error",
        title: t("ai.probe.commandCopyFailedTitle"),
      });
    }
  };

  return (
    <div className="space-y-2 rounded-lg border border-border bg-muted/25 p-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-xs text-muted-foreground">{t("ai.probe.title")}</span>
        <AnimatedIconButton
          type="button"
          variant="outline"
          size="xs"
          disabled={isProbing || hasUnsavedSlotChanges || probeDisabled}
          onClick={onProbe}
          aria-label={buttonAriaLabel}
          className="h-7 gap-1.5 px-2.5 text-xs"
          renderIcon={(iconProps) =>
            isProbing ? (
              <Loader2Icon className="size-3 animate-spin" aria-hidden="true" />
            ) : (
              <ZapIcon size={12} className="size-3" {...iconProps} />
            )
          }
        >
          {isProbing ? t("ai.probe.probingButton") : t("ai.probe.probeButton")}
        </AnimatedIconButton>
      </div>

      {hasUnsavedSlotChanges && (
        <p
          role="status"
          className="flex items-center gap-1.5 rounded-md border border-amber-500/35 bg-amber-500/10 px-2.5 py-1.5 text-[11px] text-amber-900 dark:border-amber-400/30 dark:bg-amber-400/10 dark:text-amber-200"
        >
          <InfoIcon className="size-3.5 shrink-0" aria-hidden="true" />
          <span>{t("ai.probe.unsavedNotice")}</span>
        </p>
      )}

      {probe.status === "probing" && (
        <div
          role="status"
          aria-live="polite"
          className="flex items-center gap-2 text-xs text-muted-foreground"
        >
          <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
          <span>
            {t("ai.probe.probingStatus", {
              slot: slot === "decision" ? "System 1" : "System 2",
            })}
          </span>
        </div>
      )}

      {probe.status === "error" && (
        <div
          role="alert"
          className="flex items-start gap-2 rounded-md border border-destructive/30 bg-destructive/5 px-2.5 py-2 text-xs text-destructive"
        >
          <XCircleIcon className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
          <span>{probe.error ?? t("ai.probe.errorFallback")}</span>
        </div>
      )}

      {probe.status === "done" && probe.result && (
        <div
          role="status"
          aria-live="polite"
          className={
            probe.result.ok
              ? "space-y-2 rounded-md border border-emerald-500/30 bg-emerald-500/8 px-3 py-2 text-xs text-emerald-950 dark:border-emerald-400/25 dark:bg-emerald-400/10 dark:text-emerald-100"
              : "space-y-2 rounded-md border border-destructive/35 bg-destructive/8 px-3 py-2 text-xs text-destructive"
          }
        >
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="flex flex-wrap items-center gap-1.5 font-medium">
              {probe.result.ok ? (
                <CheckCircle2Icon className="size-3.5 shrink-0" aria-hidden="true" />
              ) : (
                <XCircleIcon className="size-3.5 shrink-0" aria-hidden="true" />
              )}
              <span>
                {probe.result.ok ? t("ai.probe.okLabel") : t("ai.probe.unavailableLabel")}
              </span>
              {probe.result.model && (
                <span className="font-mono text-[11px] opacity-80">({probe.result.model})</span>
              )}
              {(probe.result.authStatus === "authenticated" ||
                probe.result.authStatus === "unauthenticated") && (
                <Badge
                  variant={probe.result.authStatus === "authenticated" ? "default" : "secondary"}
                  className="h-5 rounded-sm px-1.5 text-[10px]"
                >
                  {probe.result.authStatus === "authenticated"
                    ? t("ai.probe.authAuthenticatedBadge")
                    : t("ai.probe.authUnauthenticatedBadge")}
                </Badge>
              )}
            </span>
            <Badge
              variant="outline"
              className="h-5 rounded-sm bg-background/70 px-1.5 font-mono text-[11px] tabular-nums"
            >
              {formatLatencyMs(probe.result.latencyMs)}
            </Badge>
          </div>

          <p className="text-[11px] leading-relaxed opacity-90">{probe.result.message}</p>

          {probe.result.authStatus === "unauthenticated" && onLaunchCliLogin && (
            <div
              data-testid="cli-auth-action-panel"
              className="space-y-2 rounded-md border border-border/80 bg-background/90 p-2.5 text-foreground"
            >
              {authMethods.length > 0 && (
                <div className="flex flex-wrap items-center gap-2">
                  <div className="min-w-40 flex-1">
                    <Select
                      value={effectiveAuthMethodId}
                      disabled={isLaunchingCliLogin}
                      onValueChange={(next) => {
                        if (isString(next) && next.length > 0) {
                          setSelectedAuthMethodId(next);
                        }
                      }}
                    >
                      <SelectTrigger
                        size="sm"
                        aria-label={t("ai.probe.authMethodLabel")}
                        className="h-7 w-full text-xs"
                      >
                        <SelectValue>
                          {authMethods.find((m) => m.id === effectiveAuthMethodId)?.name ??
                            effectiveAuthMethodId}
                        </SelectValue>
                      </SelectTrigger>
                      <SelectContent>
                        {authMethods.map((method) => (
                          <SelectItem key={method.id} value={method.id}>
                            {method.name}
                          </SelectItem>
                        ))}
                      </SelectContent>
                    </Select>
                  </div>
                  <AnimatedIconButton
                    type="button"
                    variant="secondary"
                    size="xs"
                    disabled={!effectiveAuthMethodId || isLaunchingCliLogin}
                    onClick={() => onLaunchCliLogin(effectiveAuthMethodId)}
                    className="h-7 shrink-0 gap-1.5 px-2.5 text-xs"
                    renderIcon={(iconProps) =>
                      isLaunchingCliLogin ? (
                        <Loader2Icon className="size-3 animate-spin" aria-hidden="true" />
                      ) : (
                        <KeyRoundIcon size={12} className="size-3" {...iconProps} />
                      )
                    }
                  >
                    {isLaunchingCliLogin
                      ? t("ai.probe.loggingInButton")
                      : t("ai.probe.startLoginButton")}
                  </AnimatedIconButton>
                </div>
              )}

              {probe.result.loginCommand && (
                <div className="space-y-1.5">
                  <p className="text-[11px] text-muted-foreground">
                    {t("ai.probe.terminalLoginHint")}
                  </p>
                  <div className="flex flex-wrap items-center gap-1.5">
                    <code className="rounded bg-muted px-2 py-1 font-mono text-[11px] text-foreground">
                      {probe.result.loginCommand}
                    </code>
                    <Button
                      type="button"
                      variant="secondary"
                      size="xs"
                      disabled={isLaunchingCliLogin}
                      onClick={() => onLaunchCliLogin(null)}
                      className="h-7 gap-1 px-2 text-[11px]"
                    >
                      {isLaunchingCliLogin ? (
                        <Loader2Icon className="size-3 animate-spin" aria-hidden="true" />
                      ) : (
                        <TerminalIcon className="size-3" aria-hidden="true" />
                      )}
                      <span>{t("ai.probe.openTerminalLoginButton")}</span>
                    </Button>
                    <AnimatedIconButton
                      type="button"
                      variant="outline"
                      size="xs"
                      onClick={() => void handleCopyCommand(probe.result?.loginCommand ?? "")}
                      className="h-7 gap-1 px-2 text-[11px]"
                      renderIcon={(iconProps) => (
                        <CopyIcon size={12} className="size-3" {...iconProps} />
                      )}
                    >
                      {t("ai.probe.copyLoginCommandButton")}
                    </AnimatedIconButton>
                    <Button
                      type="button"
                      variant="ghost"
                      size="xs"
                      disabled={isProbing || hasUnsavedSlotChanges}
                      onClick={onProbe}
                      className="h-7 gap-1 px-2 text-[11px]"
                    >
                      <RefreshCwIcon className="size-3" aria-hidden="true" />
                      <span>{t("ai.probe.recheckButton")}</span>
                    </Button>
                  </div>
                </div>
              )}
            </div>
          )}

          {probe.result.availableModels.length > 0 && (
            <div className="space-y-1 pt-0.5">
              <span className="block text-[11px] font-medium opacity-80">
                {allowModelSelection
                  ? t("ai.probe.discoveredModels")
                  : t("ai.probe.discoveredCliTargets")}
              </span>
              <div className="flex flex-wrap items-center gap-1.5">
                {probe.result.availableModels.map((modelName) => {
                  if (!allowModelSelection || !onSelectModel) {
                    return (
                      <Badge
                        key={modelName}
                        variant="secondary"
                        className="h-5 rounded-md px-2 font-mono text-[11px]"
                      >
                        {modelName}
                      </Badge>
                    );
                  }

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
      )}
    </div>
  );
}
