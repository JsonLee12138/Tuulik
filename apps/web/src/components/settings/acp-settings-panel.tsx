import { useMemo, useState, type FormEvent } from "react";
import { CopyIcon, KeyRoundIcon, PlugZapIcon, SendIcon } from "@animateicons/react/lucide";
import {
  AlertTriangleIcon,
  BotIcon,
  CheckCircle2Icon,
  ChevronDownIcon,
  InfoIcon,
  Loader2Icon,
  RefreshCwIcon,
  RotateCcwIcon,
  ShieldAlertIcon,
  TerminalIcon,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { AnimatedIconButton } from "@/components/settings/animated-icon-button";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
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
  useLaunchAiCliLogin,
  useListAcpModels,
  useLocalAiTools,
  useProbeAcpConnection,
  useSaveAcpConfig,
  useSendAcpTestEvent,
} from "@/services/queries/ai-settings";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import type {
  AcpAgentPreset,
  AcpConfig,
  AcpPermissionPolicy,
  DetectedLocalTool,
  ProbeAcpConnectionResult,
  SendAcpTestEventResult,
} from "@/services/transport";
import { AiModelCombobox } from "./ai-model-combobox";

interface AcpKnownDefaults {
  command: string;
  args: string[];
}

const ACP_KNOWN_DEFAULTS = new Map<string, AcpKnownDefaults>(
  Object.entries({
    agy: { command: "agy", args: ["acp"] },
    codex: { command: "codex-acp", args: [] },
    claude: { command: "claude-agent-acp", args: [] },
    grok: { command: "grok", args: ["--acp"] },
  }),
);

const ACP_PERMISSION_ORDER: ReadonlyArray<AcpPermissionPolicy> = [
  "denyAll",
  "allowReadOnly",
  "allowAll",
];

function cloneAcpConfig(cfg: AcpConfig): AcpConfig {
  return {
    ...cfg,
    args: [...cfg.args],
    model: cfg.model ?? null,
    permissionPolicy: cfg.permissionPolicy ?? "denyAll",
  };
}

function areAcpConfigsEqual(a: AcpConfig, b: AcpConfig): boolean {
  return JSON.stringify(cloneAcpConfig(a)) === JSON.stringify(cloneAcpConfig(b));
}

export function AcpSettingsPanel() {
  const { t } = useTranslation("settings");
  const acpQuery = useAcpConfig();
  const localToolsQuery = useLocalAiTools();
  const saveMutation = useSaveAcpConfig();
  const probeMutation = useProbeAcpConnection();
  const authenticateMutation = useAuthenticateAcpAgent();
  const launchCliLoginMutation = useLaunchAiCliLogin();
  const listAcpModelsMutation = useListAcpModels();
  const sendTestEventMutation = useSendAcpTestEvent();

  const [draft, setDraft] = useState<AcpConfig | null>(null);
  const [argsText, setArgsText] = useState<string | null>(null);
  const [selectedAuthMethodId, setSelectedAuthMethodId] = useState<string | null>(null);
  const [advancedOpen, setAdvancedOpen] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [probeResult, setProbeResult] = useState<ProbeAcpConnectionResult | null>(null);
  const [probeError, setProbeError] = useState<string | null>(null);
  const [testEventResult, setTestEventResult] = useState<SendAcpTestEventResult | null>(null);
  const [testEventError, setTestEventError] = useState<string | null>(null);

  const serverConfig = acpQuery.data ?? null;
  const activeConfig = draft ?? serverConfig;
  const resolvedArgsInput = argsText ?? (activeConfig ? activeConfig.args.join(" ") : "");

  const detectedAgents = useMemo(
    () => localToolsQuery.data?.acpAgents ?? [],
    [localToolsQuery.data?.acpAgents],
  );

  const agentSelectOptions = useMemo(() => {
    const items: Array<{
      specId: string;
      label: string;
      detected?: DetectedLocalTool;
    }> = detectedAgents.map((agent) => ({
      specId: agent.specId,
      label:
        agent.status === "needsAdapter"
          ? `${agent.displayName} (${t("acp.needsAdapterBadge")})`
          : agent.version
            ? `${agent.displayName} (${agent.version})`
            : agent.displayName,
      detected: agent,
    }));

    const activePreset = activeConfig?.agentPreset;

    if (
      activePreset &&
      activePreset !== "custom" &&
      !items.some((item) => item.specId === activePreset)
    ) {
      items.push({
        specId: activePreset,
        label: `${activePreset} (${t("acp.notDetectedBadge")})`,
      });
    }

    items.push({
      specId: "custom",
      label: t("acp.presets.custom"),
    });

    return items;
  }, [activeConfig?.agentPreset, detectedAgents, t]);

  const selectedDetectedAgent = useMemo(
    () => detectedAgents.find((agent) => agent.specId === activeConfig?.agentPreset) ?? null,
    [activeConfig?.agentPreset, detectedAgents],
  );

  const availableAuthMethods = useMemo(
    () => (probeResult?.ok && !probeResult.authenticated ? probeResult.authMethods : []),
    [probeResult],
  );

  const effectiveAuthMethodId =
    selectedAuthMethodId && availableAuthMethods.some((m) => m.id === selectedAuthMethodId)
      ? selectedAuthMethodId
      : (availableAuthMethods[0]?.id ?? "");

  const isDirty = Boolean(draft && serverConfig && !areAcpConfigsEqual(draft, serverConfig));
  const showAdvanced = advancedOpen || activeConfig?.agentPreset === "custom";

  const getPermissionLabel = (policy: AcpPermissionPolicy): string => {
    switch (policy) {
      case "denyAll":
        return t("acp.permissions.denyAll");
      case "allowReadOnly":
        return t("acp.permissions.allowReadOnly");
      case "allowAll":
        return t("acp.permissions.allowAll");
    }
  };

  const updateDraft = (updater: (prev: AcpConfig) => AcpConfig) => {
    if (!activeConfig) {
      return;
    }

    setSaveError(null);
    setProbeResult(null);
    setProbeError(null);
    setTestEventResult(null);
    setTestEventError(null);
    setDraft(updater(cloneAcpConfig(activeConfig)));
  };

  const handlePresetChange = (preset: AcpAgentPreset) => {
    const matched = detectedAgents.find((agent) => agent.specId === preset);
    const known = ACP_KNOWN_DEFAULTS.get(preset);

    const nextCmd =
      preset === "custom"
        ? (activeConfig?.command ?? "")
        : (matched?.defaultCommand ?? known?.command ?? "");

    const nextArgs = preset === "custom" ? [] : [...(known?.args ?? [])];

    setArgsText(nextArgs.join(" "));
    updateDraft((prev) => ({
      ...prev,
      agentPreset: preset,
      command: nextCmd,
      args: nextArgs,
      model: preset === prev.agentPreset ? (prev.model ?? null) : null,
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
    setTestEventResult(null);
    setTestEventError(null);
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
      setProbeError(sanitizeCredentialError(error, undefined, t("acp.probeErrorFallback")));
    }
  };

  const handleSendTestEvent = async () => {
    if (!activeConfig || sendTestEventMutation.isPending) {
      return;
    }

    setTestEventError(null);
    setTestEventResult(null);

    try {
      const result = await sendTestEventMutation.mutateAsync({
        config: activeConfig,
      });

      setTestEventResult(result);
    } catch (error) {
      setTestEventError(sanitizeCredentialError(error, undefined, t("acp.probeErrorFallback")));
    }
  };

  const handleCopyHint = async (text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      toast.add({
        type: "success",
        title: t("acp.hintCopied"),
      });
    } catch {
      toast.add({
        type: "error",
        title: t("acp.hintCopyFailed"),
      });
    }
  };

  const handleLaunchTerminalLogin = async () => {
    if (!activeConfig || launchCliLoginMutation.isPending) {
      return;
    }

    try {
      const result = await launchCliLoginMutation.mutateAsync({
        specId: activeConfig.agentPreset,
        commandOverride: activeConfig.command.trim() || null,
        authMethodId: null,
      });

      if (result.ok && result.launchedTerminal) {
        toast.add({
          type: "info",
          title: t("ai.probe.loginLaunchedTitle"),
          description: result.message,
        });
      } else {
        toast.add({
          type: "error",
          title: t("acp.loginErrorTitle"),
          description: result.message,
        });
      }
    } catch (error) {
      toast.add({
        type: "error",
        title: t("acp.loginErrorTitle"),
        description: sanitizeCredentialError(error, undefined, t("acp.probeErrorFallback")),
      });
    }
  };

  const handleAuthenticate = async () => {
    if (!activeConfig || !effectiveAuthMethodId || authenticateMutation.isPending) {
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
        description: sanitizeCredentialError(error, undefined, t("acp.probeErrorFallback")),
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
        model: activeConfig.model?.trim() || null,
        permissionPolicy: activeConfig.permissionPolicy ?? "denyAll",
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
      setSaveError(sanitizeCredentialError(error, undefined, t("acp.saveErrorFallback")));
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
        <AlertTitle className="text-xs font-semibold">{t("acp.loadErrorTitle")}</AlertTitle>
        <AlertDescription className="mt-1 space-y-2 text-xs">
          <p>{sanitizeCredentialError(acpQuery.error, undefined, t("acp.loadErrorFallback"))}</p>
          <Button type="button" variant="outline" size="xs" onClick={() => void acpQuery.refetch()}>
            {t("common.reload")}
          </Button>
        </AlertDescription>
      </Alert>
    );
  }

  const canQueryModels =
    activeConfig.agentPreset !== "custom" || activeConfig.command.trim().length > 0;

  const acpModelSignature = JSON.stringify([
    "acp",
    activeConfig.agentPreset,
    activeConfig.command.trim(),
    activeConfig.args,
  ]);

  return (
    <form onSubmit={(event) => void handleSubmit(event)} className="space-y-4">
      {saveError && (
        <Alert variant="destructive">
          <AlertTriangleIcon className="size-4" aria-hidden="true" />
          <AlertTitle className="text-xs font-semibold">{t("acp.saveErrorTitle")}</AlertTitle>
          <AlertDescription className="text-xs">{saveError}</AlertDescription>
        </Alert>
      )}

      {/* Card 1: Agent Connection & Model */}
      <Card className="gap-4 py-4 shadow-none">
        <CardHeader className="px-4 py-0 sm:px-5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <BotIcon className="size-4 text-foreground" aria-hidden="true" />
              <CardTitle className="text-sm font-semibold">{t("acp.title")}</CardTitle>
            </div>
            <Badge
              variant={activeConfig.enabled ? "default" : "secondary"}
              className="h-5 rounded-sm px-1.5 text-[11px]"
            >
              {activeConfig.enabled ? t("acp.enabled") : t("acp.disabled")}
            </Badge>
          </div>
          <CardDescription className="text-xs">{t("acp.description")}</CardDescription>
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
              <div className="flex items-center justify-between gap-2">
                <label
                  htmlFor="acp-agent-preset"
                  className="block text-xs font-medium text-foreground"
                >
                  {t("acp.presetLabel")}
                </label>
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-xs"
                  aria-label={t("acp.redetectAgentsAria")}
                  disabled={localToolsQuery.isFetching}
                  onClick={() => void localToolsQuery.refetch()}
                  className="size-5 text-muted-foreground hover:text-foreground"
                >
                  <RefreshCwIcon
                    className={localToolsQuery.isFetching ? "size-3 animate-spin" : "size-3"}
                    aria-hidden="true"
                  />
                </Button>
              </div>
              <Select
                value={activeConfig.agentPreset}
                onValueChange={(next) => {
                  if (next !== null) {
                    handlePresetChange(next);
                  }
                }}
              >
                <SelectTrigger
                  id="acp-agent-preset"
                  aria-label={t("acp.presetAria")}
                  className="h-8.5 w-full text-xs"
                >
                  <SelectValue>
                    {agentSelectOptions.find((opt) => opt.specId === activeConfig.agentPreset)
                      ?.label ?? activeConfig.agentPreset}
                  </SelectValue>
                </SelectTrigger>
                <SelectContent>
                  {agentSelectOptions.map((option) => (
                    <SelectItem key={option.specId} value={option.specId}>
                      {option.label}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>

            <div className="space-y-1.5">
              <label htmlFor="acp-model" className="block text-xs font-medium text-foreground">
                {t("acp.modelLabel")}
              </label>
              <AiModelCombobox
                id="acp-model"
                ariaLabel={t("acp.modelAria")}
                slot="generative"
                provider="acp"
                endpoint=""
                credentialId={null}
                allowEmpty
                value={activeConfig.model ?? ""}
                placeholder={t("acp.modelPlaceholder")}
                fetchModelsOverride={() =>
                  listAcpModelsMutation.mutateAsync({ config: activeConfig })
                }
                fetchSignatureOverride={acpModelSignature}
                canFetchOverride={canQueryModels}
                isLoadingOverride={listAcpModelsMutation.isPending}
                onChange={(nextModel) =>
                  updateDraft((prev) => ({
                    ...prev,
                    model: nextModel.trim() ? nextModel : null,
                  }))
                }
              />
            </div>
          </div>

          {selectedDetectedAgent?.status === "needsAdapter" &&
            selectedDetectedAgent.adapterHint && (
              <Alert className="border-amber-500/35 bg-amber-500/8 py-2.5">
                <InfoIcon
                  className="size-4 text-amber-600 dark:text-amber-300"
                  aria-hidden="true"
                />
                <AlertTitle className="text-xs font-semibold">
                  {t("acp.adapterHintTitle")}
                </AlertTitle>
                <AlertDescription className="mt-1 flex flex-wrap items-center justify-between gap-2 text-xs">
                  <code className="rounded bg-background/80 px-1.5 py-0.5 font-mono text-[11px] text-foreground">
                    {selectedDetectedAgent.adapterHint}
                  </code>
                  <AnimatedIconButton
                    type="button"
                    variant="outline"
                    size="xs"
                    onClick={() => void handleCopyHint(selectedDetectedAgent.adapterHint ?? "")}
                    className="h-6 gap-1 text-[11px]"
                    renderIcon={(iconProps) => (
                      <CopyIcon size={12} className="size-3" {...iconProps} />
                    )}
                  >
                    {t("acp.copyHintButton")}
                  </AnimatedIconButton>
                </AlertDescription>
              </Alert>
            )}

          {activeConfig.agentPreset !== "custom" && (
            <div>
              <Button
                type="button"
                variant="ghost"
                size="xs"
                aria-expanded={showAdvanced}
                onClick={() => setAdvancedOpen((prev) => !prev)}
                className="h-7 gap-1 px-1.5 text-xs text-muted-foreground hover:text-foreground"
              >
                <ChevronDownIcon
                  className={cn(
                    "size-3.5 transition-transform duration-150",
                    showAdvanced && "rotate-180",
                  )}
                  aria-hidden="true"
                />
                {t("acp.advancedLaunchToggle")}
              </Button>
            </div>
          )}

          {showAdvanced && (
            <div className="space-y-3 rounded-lg border border-border/75 bg-muted/20 p-3">
              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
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

                <div className="space-y-1.5">
                  <label htmlFor="acp-args" className="block text-xs font-medium text-foreground">
                    {t("acp.argsLabel")}
                  </label>
                  <Input
                    id="acp-args"
                    aria-label={t("acp.argsAria")}
                    value={resolvedArgsInput}
                    onChange={(event) => handleArgsInputChange(event.currentTarget.value)}
                    placeholder="acp"
                    spellCheck={false}
                    className="h-8.5 font-mono text-xs"
                  />
                </div>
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
          )}

          <div className="flex flex-wrap items-center gap-2 pt-1">
            <AnimatedIconButton
              type="button"
              variant="outline"
              size="sm"
              disabled={probeMutation.isPending}
              onClick={() => void handleProbe()}
              className="h-8 gap-1.5 text-xs"
              renderIcon={(iconProps) =>
                probeMutation.isPending ? (
                  <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
                ) : (
                  <PlugZapIcon size={14} className="size-3.5" {...iconProps} />
                )
              }
            >
              {probeMutation.isPending ? t("acp.probing") : t("acp.probeButton")}
            </AnimatedIconButton>

            <AnimatedIconButton
              type="button"
              variant="secondary"
              size="sm"
              disabled={sendTestEventMutation.isPending}
              onClick={() => void handleSendTestEvent()}
              className="h-8 gap-1.5 text-xs"
              renderIcon={(iconProps) =>
                sendTestEventMutation.isPending ? (
                  <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
                ) : (
                  <SendIcon size={14} className="size-3.5" {...iconProps} />
                )
              }
            >
              {sendTestEventMutation.isPending
                ? t("acp.sendingTestEvent")
                : t("acp.sendTestEventButton")}
            </AnimatedIconButton>

            {probeResult && (
              <div role="status" className="flex flex-wrap items-center gap-2 text-xs">
                <span
                  className={cn(
                    "inline-flex items-center gap-1.5",
                    probeResult.ok ? "text-emerald-700 dark:text-emerald-300" : "text-destructive",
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

          {(testEventResult || testEventError) && (
            <div
              role="status"
              className="space-y-1.5 rounded-lg border border-border/80 bg-muted/25 p-3 text-xs"
            >
              {testEventError ? (
                <p className="text-destructive">{testEventError}</p>
              ) : (
                testEventResult && (
                  <>
                    <div className="flex items-center justify-between gap-2">
                      <span
                        className={cn(
                          "font-medium",
                          testEventResult.ok
                            ? "text-emerald-700 dark:text-emerald-300"
                            : "text-destructive",
                        )}
                      >
                        {testEventResult.message}
                      </span>
                      {testEventResult.latencyMs > 0 && (
                        <Badge variant="outline" className="font-mono text-[10px]">
                          {testEventResult.latencyMs} ms
                        </Badge>
                      )}
                    </div>
                    {testEventResult.outputText && (
                      <pre className="whitespace-pre-wrap rounded bg-background/80 p-2 font-mono text-[11px] text-foreground">
                        {testEventResult.outputText}
                      </pre>
                    )}
                  </>
                )
              )}
            </div>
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
                        {availableAuthMethods.find((m) => m.id === effectiveAuthMethodId)?.name ??
                          effectiveAuthMethodId}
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
                <AnimatedIconButton
                  type="button"
                  variant="secondary"
                  size="sm"
                  disabled={!effectiveAuthMethodId || authenticateMutation.isPending}
                  onClick={() => void handleAuthenticate()}
                  className="h-8 shrink-0 gap-1.5 text-xs"
                  renderIcon={(iconProps) =>
                    authenticateMutation.isPending ? (
                      <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
                    ) : (
                      <KeyRoundIcon size={14} className="size-3.5" {...iconProps} />
                    )
                  }
                >
                  {authenticateMutation.isPending ? t("acp.loggingIn") : t("acp.loginButton")}
                </AnimatedIconButton>
              </div>
            </div>
          )}
          {probeResult && !probeResult.authenticated && probeResult.loginCommand && (
            <div
              data-testid="acp-terminal-login-panel"
              className="space-y-1.5 rounded-lg border border-border/80 bg-muted/25 p-3"
            >
              <p className="text-[11px] text-muted-foreground">{t("acp.terminalLoginHint")}</p>
              <div className="flex flex-wrap items-center gap-2">
                <code className="rounded bg-background/80 px-2 py-1 font-mono text-[11px] text-foreground">
                  {probeResult.loginCommand}
                </code>
                <Button
                  type="button"
                  variant="secondary"
                  size="sm"
                  disabled={launchCliLoginMutation.isPending}
                  onClick={() => void handleLaunchTerminalLogin()}
                  className="h-7 gap-1.5 px-2.5 text-xs"
                >
                  {launchCliLoginMutation.isPending ? (
                    <Loader2Icon className="size-3 animate-spin" aria-hidden="true" />
                  ) : (
                    <TerminalIcon className="size-3.5" aria-hidden="true" />
                  )}
                  <span>{t("acp.openTerminalLoginButton")}</span>
                </Button>
                <AnimatedIconButton
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => void handleCopyHint(probeResult.loginCommand ?? "")}
                  className="h-7 gap-1 px-2 text-xs"
                  renderIcon={(iconProps) => (
                    <CopyIcon size={12} className="size-3" {...iconProps} />
                  )}
                >
                  {t("acp.copyHintButton")}
                </AnimatedIconButton>
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  disabled={probeMutation.isPending}
                  onClick={() => void handleProbe()}
                  className="h-7 gap-1 px-2 text-xs"
                >
                  <RefreshCwIcon className="size-3" aria-hidden="true" />
                  <span>{t("acp.recheckButton")}</span>
                </Button>
              </div>
            </div>
          )}
        </CardContent>
      </Card>

      {/* Card 2: Permission Policy, Forwarding & System Prompt */}
      <Card className="gap-4 py-4 shadow-none">
        <CardHeader className="px-4 py-0 sm:px-5">
          <CardTitle className="text-sm font-semibold">{t("acp.eventsTitle")}</CardTitle>
          <CardDescription className="text-xs">{t("acp.eventsDescription")}</CardDescription>
        </CardHeader>

        <CardContent className="space-y-3 px-4 py-0 sm:px-5">
          <div className="space-y-1.5 rounded-lg border border-border bg-muted/25 px-3.5 py-3">
            <div className="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
              <div className="space-y-0.5">
                <label
                  htmlFor="acp-permission-policy"
                  className="block text-xs font-medium text-foreground"
                >
                  {t("acp.permissionPolicyLabel")}
                </label>
                <p className="text-[11px] text-muted-foreground">{t("acp.permissionPolicyDesc")}</p>
              </div>
              <div className="sm:w-56">
                <Select
                  value={activeConfig.permissionPolicy ?? "denyAll"}
                  onValueChange={(next) => {
                    if (next === "denyAll" || next === "allowReadOnly" || next === "allowAll") {
                      updateDraft((prev) => ({
                        ...prev,
                        permissionPolicy: next,
                      }));
                    }
                  }}
                >
                  <SelectTrigger
                    id="acp-permission-policy"
                    aria-label={t("acp.permissionPolicyAria")}
                    className="h-8 w-full text-xs"
                  >
                    <SelectValue>
                      {getPermissionLabel(activeConfig.permissionPolicy ?? "denyAll")}
                    </SelectValue>
                  </SelectTrigger>
                  <SelectContent>
                    {ACP_PERMISSION_ORDER.map((policy) => (
                      <SelectItem key={policy} value={policy}>
                        {getPermissionLabel(policy)}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>
            </div>
          </div>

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
              <p className="text-[11px] text-muted-foreground">{t("acp.forwardUpdatesDesc")}</p>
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
              <p className="text-[11px] text-muted-foreground">{t("acp.allowOtpDesc")}</p>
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
              <AlertTitle className="text-xs font-semibold">{t("acp.otpWarningTitle")}</AlertTitle>
              <AlertDescription className="text-xs">{t("acp.otpWarningDesc")}</AlertDescription>
            </Alert>
          )}

          <div className="space-y-1.5 pt-1">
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
