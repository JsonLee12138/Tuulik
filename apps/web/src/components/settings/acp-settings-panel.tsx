import { useState, type FormEvent } from "react";
import {
  AlertTriangleIcon,
  BotIcon,
  CheckCircle2Icon,
  KeyRoundIcon,
  Loader2Icon,
  PlugZapIcon,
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
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import { Switch } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import { toast } from "@/components/ui/toast";
import { cn } from "@/lib/utils";
import {
  useAcpConfig,
  useAuthenticateAcpAgent,
  useProbeAcpConnection,
  useSaveAcpConfig,
} from "@/services/queries/ai-settings";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import type {
  AcpAgentPreset,
  AcpConfig,
  ProbeAcpConnectionResult,
} from "@/services/transport";

const ACP_PRESET_DEFAULTS: Record<
  AcpAgentPreset,
  { command: string; args: string[] }
> = {
  agy: { command: "agy", args: ["acp"] },
  codex: { command: "codex-acp", args: [] },
  claude: { command: "claude-code-acp", args: [] },
  grok: { command: "grok", args: ["--acp"] },
  custom: { command: "", args: [] },
};

const ACP_PRESET_ORDER: AcpAgentPreset[] = [
  "agy",
  "codex",
  "claude",
  "grok",
  "custom",
];

function cloneAcpConfig(cfg: AcpConfig): AcpConfig {
  return {
    ...cfg,
    args: [...cfg.args],
  };
}

function areAcpConfigsEqual(a: AcpConfig, b: AcpConfig): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

export function AcpSettingsPanel() {
  const { t } = useTranslation("settings");
  const acpQuery = useAcpConfig();
  const saveMutation = useSaveAcpConfig();
  const probeMutation = useProbeAcpConnection();
  const authenticateMutation = useAuthenticateAcpAgent();

  const [draft, setDraft] = useState<AcpConfig | null>(null);
  const [argsText, setArgsText] = useState<string | null>(null);
  const [selectedAuthMethodId, setSelectedAuthMethodId] = useState<string | null>(
    null,
  );
  const [saveError, setSaveError] = useState<string | null>(null);
  const [probeResult, setProbeResult] =
    useState<ProbeAcpConnectionResult | null>(null);
  const [probeError, setProbeError] = useState<string | null>(null);

  const serverConfig = acpQuery.data ?? null;
  const activeConfig = draft ?? serverConfig;
  const resolvedArgsInput =
    argsText ?? (activeConfig ? activeConfig.args.join(" ") : "");
  const availableAuthMethods =
    probeResult && probeResult.authMethods.length > 0
      ? probeResult.authMethods
      : activeConfig?.agentPreset === "agy"
        ? [{ id: "oauth-personal", name: "Log in with Google", description: null }]
        : [];
  const effectiveAuthMethodId =
    selectedAuthMethodId &&
    availableAuthMethods.some((m) => m.id === selectedAuthMethodId)
      ? selectedAuthMethodId
      : (availableAuthMethods[0]?.id ?? "");

  const getPresetLabel = (preset: AcpAgentPreset): string => {
    switch (preset) {
      case "agy":
        return t("acp.presets.agy");
      case "codex":
        return t("acp.presets.codex");
      case "claude":
        return t("acp.presets.claude");
      case "grok":
        return t("acp.presets.grok");
      case "custom":
        return t("acp.presets.custom");
    }
  };

  const isDirty = Boolean(
    draft && serverConfig && !areAcpConfigsEqual(draft, serverConfig),
  );

  const updateDraft = (updater: (prev: AcpConfig) => AcpConfig) => {
    if (!activeConfig) {
      return;
    }
    setSaveError(null);
    setProbeResult(null);
    setProbeError(null);
    setDraft(updater(cloneAcpConfig(activeConfig)));
  };

  const handlePresetChange = (preset: AcpAgentPreset) => {
    const defaults = ACP_PRESET_DEFAULTS[preset];
    setArgsText(defaults.args.join(" "));
    updateDraft((prev) => ({
      ...prev,
      agentPreset: preset,
      command: defaults.command || prev.command,
      args: [...defaults.args],
    }));
  };

  const handleArgsInputChange = (raw: string) => {
    setArgsText(raw);
    const parsedArgs = raw
      .split(/\s+/)
      .map((part) => part.trim())
      .filter(Boolean);
    updateDraft((prev) => ({
      ...prev,
      args: parsedArgs,
    }));
  };

  const handleReset = () => {
    setDraft(null);
    setArgsText(null);
    setSaveError(null);
    setProbeResult(null);
    setProbeError(null);
  };

  const handleProbe = async () => {
    if (!activeConfig || probeMutation.isPending) {
      return;
    }
    setProbeError(null);
    setProbeResult(null);
    try {
      const result = await probeMutation.mutateAsync({ config: activeConfig });
      setProbeResult(result);
    } catch (error) {
      setProbeError(
        sanitizeCredentialError(
          error,
          undefined,
          t("acp.probeErrorFallback"),
        ),
      );
    }
  };

  const handleAuthenticate = async () => {
    if (
      !activeConfig ||
      !effectiveAuthMethodId ||
      authenticateMutation.isPending
    ) {
      return;
    }
    try {
      const authResult = await authenticateMutation.mutateAsync({
        methodId: effectiveAuthMethodId,
        config: activeConfig,
      });
      if (authResult.ok && authResult.authenticated) {
        toast.add({
          type: "success",
          title: t("acp.loginSuccessTitle"),
          description: authResult.message,
        });
        await handleProbe();
      } else {
        toast.add({
          type: "error",
          title: t("acp.loginErrorTitle"),
          description: authResult.message,
        });
      }
    } catch (error) {
      toast.add({
        type: "error",
        title: t("acp.loginErrorTitle"),
        description: sanitizeCredentialError(
          error,
          undefined,
          t("acp.probeErrorFallback"),
        ),
      });
    }
  };

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!activeConfig || saveMutation.isPending) {
      return;
    }
    setSaveError(null);
    try {
      await saveMutation.mutateAsync({
        ...activeConfig,
        command: activeConfig.command.trim(),
        args: activeConfig.args.map((arg) => arg.trim()).filter(Boolean),
        workingDir: activeConfig.workingDir?.trim() || null,
        systemPrompt: activeConfig.systemPrompt,
      });
      setDraft(null);
      setArgsText(null);
      toast.add({
        type: "success",
        title: t("acp.toastSavedTitle"),
        description: t("acp.toastSavedDescription"),
      });
    } catch (error) {
      setSaveError(
        sanitizeCredentialError(
          error,
          undefined,
          t("acp.saveErrorFallback"),
        ),
      );
    }
  };

  if (acpQuery.isLoading) {
    return (
      <div className="space-y-4" role="status" aria-label={t("acp.loadingLabel")}>
        <Skeleton className="h-28 w-full rounded-xl" />
        <Skeleton className="h-44 w-full rounded-xl" />
      </div>
    );
  }

  if (acpQuery.error || !activeConfig) {
    return (
      <Alert variant="destructive">
        <AlertTriangleIcon className="size-4" aria-hidden="true" />
        <AlertTitle className="text-xs font-semibold">
          {t("acp.loadErrorTitle")}
        </AlertTitle>
        <AlertDescription className="mt-1 space-y-2 text-xs">
          <p>
            {sanitizeCredentialError(
              acpQuery.error,
              undefined,
              t("acp.loadErrorFallback"),
            )}
          </p>
          <Button
            type="button"
            variant="outline"
            size="xs"
            onClick={() => void acpQuery.refetch()}
          >
            {t("common.reload")}
          </Button>
        </AlertDescription>
      </Alert>
    );
  }

  return (
    <form onSubmit={(event) => void handleSubmit(event)} className="space-y-4">
      {saveError && (
        <Alert variant="destructive">
          <AlertTriangleIcon className="size-4" aria-hidden="true" />
          <AlertTitle className="text-xs font-semibold">
            {t("acp.saveErrorTitle")}
          </AlertTitle>
          <AlertDescription className="text-xs">{saveError}</AlertDescription>
        </Alert>
      )}

      {/* Enable + Agent Selection */}
      <Card className="gap-4 py-4 shadow-none">
        <CardHeader className="px-4 py-0 sm:px-5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <BotIcon className="size-4 text-foreground" aria-hidden="true" />
              <CardTitle className="text-sm font-semibold">
                {t("acp.title")}
              </CardTitle>
            </div>
            <Badge
              variant={activeConfig.enabled ? "default" : "secondary"}
              className="h-5 rounded-sm px-1.5 text-[11px]"
            >
              {activeConfig.enabled ? t("acp.enabled") : t("acp.disabled")}
            </Badge>
          </div>
          <CardDescription className="text-xs">
            {t("acp.description")}
          </CardDescription>
        </CardHeader>

        <CardContent className="space-y-4 px-4 py-0 sm:px-5">
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border bg-muted/30 px-3.5 py-3">
            <div className="min-w-0 space-y-0.5">
              <span className="text-xs font-medium text-foreground">
                {t("acp.enableSwitchTitle")}
              </span>
              <p className="text-[11px] text-muted-foreground">
                {t("acp.enableSwitchDescription")}
              </p>
            </div>
            <Switch
              aria-label={t("acp.enableSwitchAria")}
              checked={activeConfig.enabled}
              onCheckedChange={(checked) =>
                updateDraft((prev) => ({
                  ...prev,
                  enabled: Boolean(checked),
                }))
              }
            />
          </div>

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div className="space-y-1.5">
              <label
                htmlFor="acp-agent-preset"
                className="block text-xs font-medium text-foreground"
              >
                {t("acp.presetLabel")}
              </label>
              <Select
                value={activeConfig.agentPreset}
                onValueChange={(next) => {
                  if (next !== null) {
                    handlePresetChange(next as AcpAgentPreset);
                  }
                }}
              >
                <SelectTrigger
                  id="acp-agent-preset"
                  aria-label={t("acp.presetAria")}
                  className="h-8.5 w-full text-xs"
                >
                  <SelectValue>{getPresetLabel(activeConfig.agentPreset)}</SelectValue>
                </SelectTrigger>
                <SelectContent>
                  {ACP_PRESET_ORDER.map((preset) => (
                    <SelectItem key={preset} value={preset}>
                      {getPresetLabel(preset)}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>

            <div className="space-y-1.5">
              <label
                htmlFor="acp-command"
                className="block text-xs font-medium text-foreground"
              >
                {t("acp.commandLabel")}
              </label>
              <Input
                id="acp-command"
                aria-label={t("acp.commandAria")}
                value={activeConfig.command}
                onChange={(event) => {
                  const nextCmd = event.currentTarget.value;
                  updateDraft((prev) => ({ ...prev, command: nextCmd }));
                }}
                placeholder="agy"
                spellCheck={false}
                className="h-8.5 font-mono text-xs"
              />
            </div>
          </div>

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div className="space-y-1.5">
              <label
                htmlFor="acp-args"
                className="block text-xs font-medium text-foreground"
              >
                {t("acp.argsLabel")}
              </label>
              <Input
                id="acp-args"
                aria-label={t("acp.argsAria")}
                value={resolvedArgsInput}
                onChange={(event) =>
                  handleArgsInputChange(event.currentTarget.value)
                }
                placeholder="acp"
                spellCheck={false}
                className="h-8.5 font-mono text-xs"
              />
            </div>

            <div className="space-y-1.5">
              <label
                htmlFor="acp-working-dir"
                className="block text-xs font-medium text-foreground"
              >
                {t("acp.workingDirLabel")}
              </label>
              <Input
                id="acp-working-dir"
                aria-label={t("acp.workingDirAria")}
                value={activeConfig.workingDir ?? ""}
                onChange={(event) => {
                  const val = event.currentTarget.value;
                  updateDraft((prev) => ({
                    ...prev,
                    workingDir: val || null,
                  }));
                }}
                placeholder={t("acp.workingDirPlaceholder")}
                spellCheck={false}
                className="h-8.5 font-mono text-xs"
              />
            </div>
          </div>

          <div className="space-y-1.5">
            <label
              htmlFor="acp-system-prompt"
              className="block text-xs font-medium text-foreground"
            >
              {t("acp.systemPromptLabel")}
            </label>
            <Textarea
              id="acp-system-prompt"
              aria-label={t("acp.systemPromptAria")}
              rows={3}
              maxLength={4000}
              value={activeConfig.systemPrompt}
              onChange={(event) => {
                const val = event.currentTarget.value;
                updateDraft((prev) => ({ ...prev, systemPrompt: val }));
              }}
              placeholder={t("acp.systemPromptPlaceholder")}
              className="text-xs leading-relaxed"
            />
          </div>

          <div className="flex flex-wrap items-center gap-2 pt-1">
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={probeMutation.isPending}
              onClick={() => void handleProbe()}
              className="h-8 gap-1.5 text-xs"
            >
              {probeMutation.isPending ? (
                <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
              ) : (
                <PlugZapIcon className="size-3.5" aria-hidden="true" />
              )}
              {probeMutation.isPending ? t("acp.probing") : t("acp.probeButton")}
            </Button>

            {probeResult && (
              <div role="status" className="flex flex-wrap items-center gap-2 text-xs">
                <span
                  className={cn(
                    "inline-flex items-center gap-1.5",
                    probeResult.ok
                      ? "text-emerald-700 dark:text-emerald-300"
                      : "text-destructive",
                  )}
                >
                  {probeResult.ok ? (
                    <CheckCircle2Icon className="size-3.5 shrink-0" aria-hidden="true" />
                  ) : (
                    <AlertTriangleIcon className="size-3.5 shrink-0" aria-hidden="true" />
                  )}
                  <span>{probeResult.message}</span>
                </span>
                {probeResult.ok && (
                  <Badge
                    variant={probeResult.authenticated ? "default" : "secondary"}
                    className="h-5 rounded-sm px-1.5 text-[10px]"
                  >
                    {probeResult.authenticated
                      ? t("acp.authenticatedBadge")
                      : t("acp.unauthenticatedBadge")}
                  </Badge>
                )}
              </div>
            )}

            {probeError && (
              <span role="status" className="text-xs text-destructive">
                {probeError}
              </span>
            )}
          </div>

          {probeResult?.resolvedCommand && (
            <p className="text-[11px] text-muted-foreground">
              {t("acp.resolvedCommandLabel")}:{" "}
              <code className="rounded bg-muted px-1 py-0.5 font-mono text-[10px] text-foreground">
                {probeResult.resolvedCommand}
              </code>
            </p>
          )}

          {availableAuthMethods.length > 0 && (
            <div className="space-y-1.5 rounded-lg border border-border/80 bg-muted/25 p-3">
              <label
                htmlFor="acp-auth-method"
                className="block text-xs font-medium text-foreground"
              >
                {t("acp.authMethodLabel")}
              </label>
              <div className="flex flex-wrap items-center gap-2">
                <div className="min-w-44 flex-1">
                  <Select
                    value={effectiveAuthMethodId}
                    disabled={authenticateMutation.isPending}
                    onValueChange={(next) => {
                      if (next !== null) {
                        setSelectedAuthMethodId(next);
                      }
                    }}
                  >
                    <SelectTrigger
                      id="acp-auth-method"
                      aria-label={t("acp.authMethodAria")}
                      className="h-8 w-full text-xs"
                    >
                      <SelectValue>
                        {availableAuthMethods.find(
                          (m) => m.id === effectiveAuthMethodId,
                        )?.name ?? effectiveAuthMethodId}
                      </SelectValue>
                    </SelectTrigger>
                    <SelectContent>
                      {availableAuthMethods.map((method) => (
                        <SelectItem key={method.id} value={method.id}>
                          {method.name}
                        </SelectItem>
                      ))}
                    </SelectContent>
                  </Select>
                </div>
                <Button
                  type="button"
                  variant="secondary"
                  size="sm"
                  disabled={
                    !effectiveAuthMethodId || authenticateMutation.isPending
                  }
                  onClick={() => void handleAuthenticate()}
                  className="h-8 shrink-0 gap-1.5 text-xs"
                >
                  {authenticateMutation.isPending ? (
                    <Loader2Icon
                      className="size-3.5 animate-spin"
                      aria-hidden="true"
                    />
                  ) : (
                    <KeyRoundIcon className="size-3.5" aria-hidden="true" />
                  )}
                  {authenticateMutation.isPending
                    ? t("acp.loggingIn")
                    : t("acp.loginButton")}
                </Button>
              </div>
            </div>
          )}
        </CardContent>
      </Card>

      {/* Event Forwarding & OTP Privacy Guard */}
      <Card className="gap-4 py-4 shadow-none">
        <CardHeader className="px-4 py-0 sm:px-5">
          <CardTitle className="text-sm font-semibold">
            {t("acp.eventsTitle")}
          </CardTitle>
          <CardDescription className="text-xs">
            {t("acp.eventsDescription")}
          </CardDescription>
        </CardHeader>

        <CardContent className="space-y-3 px-4 py-0 sm:px-5">
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border bg-muted/30 px-3.5 py-2.5">
            <div className="min-w-0 space-y-0.5">
              <span className="text-xs font-medium text-foreground">
                {t("acp.forwardNotificationsLabel")}
              </span>
              <p className="text-[11px] text-muted-foreground">
                {t("acp.forwardNotificationsDesc")}
              </p>
            </div>
            <Switch
              aria-label={t("acp.forwardNotificationsLabel")}
              checked={activeConfig.forwardAnalyzedNotifications}
              onCheckedChange={(checked) =>
                updateDraft((prev) => ({
                  ...prev,
                  forwardAnalyzedNotifications: Boolean(checked),
                }))
              }
            />
          </div>

          <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border bg-muted/30 px-3.5 py-2.5">
            <div className="min-w-0 space-y-0.5">
              <span className="text-xs font-medium text-foreground">
                {t("acp.forwardUpdatesLabel")}
              </span>
              <p className="text-[11px] text-muted-foreground">
                {t("acp.forwardUpdatesDesc")}
              </p>
            </div>
            <Switch
              aria-label={t("acp.forwardUpdatesLabel")}
              checked={activeConfig.forwardEveryMessageUpdate}
              onCheckedChange={(checked) =>
                updateDraft((prev) => ({
                  ...prev,
                  forwardEveryMessageUpdate: Boolean(checked),
                }))
              }
            />
          </div>

          <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border bg-muted/30 px-3.5 py-2.5">
            <div className="min-w-0 space-y-0.5">
              <div className="flex items-center gap-1.5">
                <ShieldAlertIcon
                  className="size-3.5 text-rose-600 dark:text-rose-400"
                  aria-hidden="true"
                />
                <span className="text-xs font-medium text-foreground">
                  {t("acp.allowOtpLabel")}
                </span>
              </div>
              <p className="text-[11px] text-muted-foreground">
                {t("acp.allowOtpDesc")}
              </p>
            </div>
            <Switch
              aria-label={t("acp.allowOtpLabel")}
              checked={activeConfig.allowVerificationCodes}
              onCheckedChange={(checked) =>
                updateDraft((prev) => ({
                  ...prev,
                  allowVerificationCodes: Boolean(checked),
                }))
              }
            />
          </div>

          {activeConfig.allowVerificationCodes && (
            <Alert className="border-rose-500/35 bg-rose-500/8 py-2.5">
              <ShieldAlertIcon
                className="size-4 text-rose-600 dark:text-rose-400"
                aria-hidden="true"
              />
              <AlertTitle className="text-xs font-semibold">
                {t("acp.otpWarningTitle")}
              </AlertTitle>
              <AlertDescription className="text-xs">
                {t("acp.otpWarningDesc")}
              </AlertDescription>
            </Alert>
          )}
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
            <span className="text-muted-foreground">{t("acp.savedStatus")}</span>
          )}
        </div>
        <div className="flex items-center gap-2">
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={!isDirty || saveMutation.isPending}
            onClick={handleReset}
            className="h-8 gap-1.5 text-xs"
          >
            <RotateCcwIcon className="size-3.5" aria-hidden="true" />
            {t("common.resetChanges")}
          </Button>
          <Button
            type="submit"
            size="sm"
            disabled={!isDirty || saveMutation.isPending}
            className="h-8 gap-1.5 text-xs"
          >
            {saveMutation.isPending ? (
              <>
                <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
                {t("common.saving")}
              </>
            ) : (
              t("acp.saveButton")
            )}
          </Button>
        </div>
      </div>
    </form>
  );
}
