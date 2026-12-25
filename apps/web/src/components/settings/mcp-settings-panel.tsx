import { useState } from "react";
import { CopyIcon, DownloadIcon, Trash2Icon } from "@animateicons/react/lucide";
import {
  BlocksIcon,
  CheckCircle2Icon,
  ChevronDownIcon,
  FolderCogIcon,
  Loader2Icon,
  PlugIcon,
  RefreshCwIcon,
  TerminalIcon,
  TriangleAlertIcon,
  WrenchIcon,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { AnimatedIconButton } from "@/components/settings/animated-icon-button";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import { toast } from "@/components/ui/toast";
import { buildMcpSetupPrompt } from "@/lib/mcp-prompt";
import { cn } from "@/lib/utils";
import { useCliInstallStatus, useInstallCliCommand } from "@/services/queries/cli-install";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import {
  useInstallMcpIntegration,
  useMcpIntegrations,
  useUninstallMcpIntegration,
} from "@/services/queries/mcp-integrations";
import type {
  McpIntegrationItem,
  McpIntegrationMode,
  McpToolInfo,
  McpToolTier,
} from "@/services/transport";
import { useQueryClient } from "@tanstack/react-query";
import { tuulikQueryKeys } from "@/services/queries/workbench";

const MODE_ORDER: ReadonlyArray<McpIntegrationMode> = ["plugin", "mcpAndSkill", "mcpConfig"];

const TOOL_TIER_ORDER: ReadonlyArray<McpToolTier> = [
  "l1ReadOnly",
  "l2ReversibleWrite",
  "l3HighRiskApproval",
];

interface ModeGroupCopy {
  title: string;
  description: string;
  badge: string;
}

interface ToolTierCopy {
  badge: string;
  title: string;
  description: string;
}

export function McpSettingsPanel() {
  const { t } = useTranslation("settings");
  const queryClient = useQueryClient();

  function getModeGroupCopy(mode: McpIntegrationMode): ModeGroupCopy {
    switch (mode) {
      case "plugin":
        return {
          title: t("mcp.groups.plugin.title"),
          description: t("mcp.groups.plugin.description"),
          badge: t("mcp.modes.plugin"),
        };
      case "mcpAndSkill":
        return {
          title: t("mcp.groups.mcpAndSkill.title"),
          description: t("mcp.groups.mcpAndSkill.description"),
          badge: t("mcp.modes.mcpAndSkill"),
        };
      case "mcpConfig":
        return {
          title: t("mcp.groups.mcpConfig.title"),
          description: t("mcp.groups.mcpConfig.description"),
          badge: t("mcp.modes.mcpConfig"),
        };
    }
  }

  const integrationsQuery = useMcpIntegrations();
  const cliStatusQuery = useCliInstallStatus();
  const installCliMutation = useInstallCliCommand();
  const installMutation = useInstallMcpIntegration();
  const uninstallMutation = useUninstallMcpIntegration();
  const [busyClientId, setBusyClientId] = useState<string | null>(null);
  const [toolsExpanded, setToolsExpanded] = useState(false);

  function getToolTierCopy(tier: McpToolTier): ToolTierCopy {
    switch (tier) {
      case "l1ReadOnly":
        return {
          badge: t("mcp.tools.tiers.l1ReadOnly.badge"),
          title: t("mcp.tools.tiers.l1ReadOnly.title"),
          description: t("mcp.tools.tiers.l1ReadOnly.description"),
        };
      case "l2ReversibleWrite":
        return {
          badge: t("mcp.tools.tiers.l2ReversibleWrite.badge"),
          title: t("mcp.tools.tiers.l2ReversibleWrite.title"),
          description: t("mcp.tools.tiers.l2ReversibleWrite.description"),
        };
      case "l3HighRiskApproval":
        return {
          badge: t("mcp.tools.tiers.l3HighRiskApproval.badge"),
          title: t("mcp.tools.tiers.l3HighRiskApproval.title"),
          description: t("mcp.tools.tiers.l3HighRiskApproval.description"),
        };
    }
  }

  function getToolDescription(tool: McpToolInfo): string {
    switch (tool.name) {
      case "list_accounts":
        return t("mcp.tools.items.list_accounts");
      case "list_categories":
        return t("mcp.tools.items.list_categories");
      case "search_messages":
        return t("mcp.tools.items.search_messages");
      case "get_message":
        return t("mcp.tools.items.get_message");
      case "get_digest_summary":
        return t("mcp.tools.items.get_digest_summary");
      case "list_rules":
        return t("mcp.tools.items.list_rules");
      case "get_analysis_stats":
        return t("mcp.tools.items.get_analysis_stats");
      case "plan_cleanup":
        return t("mcp.tools.items.plan_cleanup");
      case "list_pending_approvals":
        return t("mcp.tools.items.list_pending_approvals");
      case "create_category":
        return t("mcp.tools.items.create_category");
      case "classify_messages":
        return t("mcp.tools.items.classify_messages");
      case "mark_rule":
        return t("mcp.tools.items.mark_rule");
      case "archive_messages":
        return t("mcp.tools.items.archive_messages");
      case "trash_messages":
        return t("mcp.tools.items.trash_messages");
      case "update_category":
        return t("mcp.tools.items.update_category");
      case "delete_category":
        return t("mcp.tools.items.delete_category");
      case "expunge_messages":
        return t("mcp.tools.items.expunge_messages");
      case "bulk_cross_category_delete":
        return t("mcp.tools.items.bulk_cross_category_delete");
      case "high_risk_unsubscribe":
        return t("mcp.tools.items.high_risk_unsubscribe");
      case "send_email":
        return t("mcp.tools.items.send_email");
      default:
        return tool.description;
    }
  }

  const data = integrationsQuery.data ?? null;
  const cliInstalled = cliStatusQuery.data?.installed ?? data?.cliInstalled ?? false;

  const mcpCommand =
    (cliStatusQuery.data?.inPath ? data?.cliCommandName : cliStatusQuery.data?.installPath) ||
    data?.cliCommandName ||
    "tuulik";

  async function handleInstallCli() {
    try {
      await installCliMutation.mutateAsync();
      await queryClient.invalidateQueries({
        queryKey: tuulikQueryKeys.mcpIntegrations(),
      });
      toast.add({
        type: "success",
        title: t("mcp.toasts.cliInstalled"),
      });
    } catch (error) {
      toast.add({
        type: "error",
        title: sanitizeCredentialError(error),
      });
    }
  }

  async function handleInstallClient(item: McpIntegrationItem) {
    setBusyClientId(item.id);

    try {
      const updated = await installMutation.mutateAsync(item.id);
      toast.add({
        type: "success",
        title: t("mcp.toasts.installed", {
          name: updated.name,
        }),
      });
    } catch (error) {
      toast.add({
        type: "error",
        title: sanitizeCredentialError(error),
      });
    } finally {
      setBusyClientId(null);
    }
  }

  async function handleUninstallClient(item: McpIntegrationItem) {
    setBusyClientId(item.id);

    try {
      const updated = await uninstallMutation.mutateAsync(item.id);
      toast.add({
        type: "success",
        title: t("mcp.toasts.uninstalled", {
          name: updated.name,
        }),
      });
    } catch (error) {
      toast.add({
        type: "error",
        title: sanitizeCredentialError(error),
      });
    } finally {
      setBusyClientId(null);
    }
  }

  async function handleCopyCommand(commandPreview: string) {
    try {
      await navigator.clipboard.writeText(commandPreview);
      toast.add({
        type: "success",
        title: t("mcp.toasts.commandCopied"),
      });
    } catch {
      toast.add({
        type: "error",
        title: t("mcp.toasts.copyFailed"),
      });
    }
  }

  async function handleCopySetupPrompt() {
    const prompt = buildMcpSetupPrompt(mcpCommand, {
      intro: t("mcp.prompt.intro"),
      serverName: t("mcp.prompt.serverName"),
      transport: t("mcp.prompt.transport"),
      command: t("mcp.prompt.command"),
      args: t("mcp.prompt.args"),
      jsonHeading: t("mcp.prompt.jsonHeading"),
    });

    try {
      await navigator.clipboard.writeText(prompt);
      toast.add({
        type: "success",
        title: t("mcp.toasts.promptCopied"),
      });
    } catch {
      toast.add({
        type: "error",
        title: t("mcp.toasts.copyFailed"),
      });
    }
  }

  if (integrationsQuery.isLoading && !data) {
    return (
      <div className="space-y-4">
        <Skeleton className="h-32 w-full rounded-xl" />
        <Skeleton className="h-48 w-full rounded-xl" />
      </div>
    );
  }

  if (integrationsQuery.error && !data) {
    return (
      <Alert variant="destructive">
        <TriangleAlertIcon className="size-4" />
        <AlertTitle>{t("mcp.errors.loadTitle")}</AlertTitle>
        <AlertDescription className="flex flex-col gap-3">
          <span>{sanitizeCredentialError(integrationsQuery.error)}</span>
          <div>
            <Button
              variant="outline"
              size="sm"
              onClick={() => {
                void integrationsQuery.refetch();
              }}
            >
              {t("mcp.actions.retry")}
            </Button>
          </div>
        </AlertDescription>
      </Alert>
    );
  }

  const allItems = data?.items ?? [];
  const visibleItems = allItems.filter((item) => item.detected || item.installed);
  const tools = data?.tools ?? [];
  const installedCount = visibleItems.filter((item) => item.installed).length;
  const detectedCount = visibleItems.filter((item) => item.detected).length;

  return (
    <div className="space-y-6">
      <Card>
        <CardHeader className="flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between">
          <div className="space-y-1.5">
            <div className="flex flex-wrap items-center gap-2">
              <PlugIcon className="size-4 text-primary" />
              <CardTitle className="text-base">{t("mcp.overview.title")}</CardTitle>
              <Badge variant="secondary">
                {t("mcp.overview.installedBadge", {
                  installed: installedCount,
                  total: visibleItems.length,
                })}
              </Badge>
              <Badge variant="outline">
                {t("mcp.overview.detectedBadge", {
                  count: detectedCount,
                })}
              </Badge>
            </div>
            <CardDescription>{t("mcp.overview.description")}</CardDescription>
          </div>
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={integrationsQuery.isFetching}
            onClick={() => {
              void integrationsQuery.refetch();
            }}
          >
            {integrationsQuery.isFetching ? (
              <Loader2Icon className="mr-1.5 size-3.5 animate-spin" />
            ) : (
              <RefreshCwIcon className="mr-1.5 size-3.5" />
            )}
            {t("mcp.actions.refresh")}
          </Button>
        </CardHeader>
        <CardContent className="space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border bg-muted/30 px-3 py-2.5 text-xs">
            <div className="flex items-center gap-2">
              <TerminalIcon className="size-4 text-muted-foreground" />
              <span className="font-medium text-foreground">{t("mcp.overview.commandLabel")}</span>
              <code className="rounded bg-background px-1.5 py-0.5 font-mono text-foreground">
                {`${data?.cliCommandName ?? "tuulik"} mcp`}
              </code>
              {data?.platform && (
                <Badge variant="outline" className="text-[11px] uppercase">
                  {data.platform}
                </Badge>
              )}
            </div>
            <div className="flex flex-wrap items-center gap-1.5">
              <AnimatedIconButton
                type="button"
                variant="ghost"
                size="sm"
                className="h-7 px-2 text-xs"
                onClick={() => {
                  void handleCopyCommand(`${data?.cliCommandName ?? "tuulik"} mcp`);
                }}
                renderIcon={(iconProps) => (
                  <CopyIcon size={12} className="mr-1 size-3" {...iconProps} />
                )}
              >
                {t("mcp.actions.copyCommand")}
              </AnimatedIconButton>
              <AnimatedIconButton
                type="button"
                data-testid="mcp-copy-prompt-btn"
                variant="outline"
                size="sm"
                className="h-7 px-2.5 text-xs"
                onClick={() => {
                  void handleCopySetupPrompt();
                }}
                renderIcon={(iconProps) => (
                  <CopyIcon size={12} className="mr-1 size-3" {...iconProps} />
                )}
              >
                {t("mcp.actions.copyPrompt")}
              </AnimatedIconButton>
            </div>
          </div>

          {!cliInstalled && (
            <Alert>
              <TriangleAlertIcon className="size-4" />
              <AlertTitle>
                {t("mcp.cliWarning.title", {
                  command: data?.cliCommandName ?? "tuulik",
                })}
              </AlertTitle>
              <AlertDescription className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
                <span>
                  {t("mcp.cliWarning.description", {
                    command: data?.cliCommandName ?? "tuulik",
                  })}
                </span>
                <AnimatedIconButton
                  type="button"
                  size="sm"
                  disabled={installCliMutation.isPending}
                  onClick={() => {
                    void handleInstallCli();
                  }}
                  renderIcon={(iconProps) =>
                    installCliMutation.isPending ? (
                      <Loader2Icon className="mr-1.5 size-3.5 animate-spin" />
                    ) : (
                      <DownloadIcon size={14} className="mr-1.5 size-3.5" {...iconProps} />
                    )
                  }
                >
                  {t("mcp.actions.installCli")}
                </AnimatedIconButton>
              </AlertDescription>
            </Alert>
          )}
        </CardContent>
      </Card>

      {tools.length > 0 && (
        <Card>
          <CardHeader className="p-0">
            <button
              type="button"
              data-testid="mcp-tools-toggle"
              aria-expanded={toolsExpanded}
              aria-controls="mcp-tools-catalog-panel"
              onClick={() => setToolsExpanded((prev) => !prev)}
              className="flex w-full items-start justify-between gap-3 rounded-xl px-6 py-4 text-left transition-colors hover:bg-muted/30 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
            >
              <div className="space-y-1.5">
                <div className="flex flex-wrap items-center gap-2">
                  <WrenchIcon className="size-4 text-primary" />
                  <span className="text-sm font-semibold text-foreground">
                    {t("mcp.tools.title")}
                  </span>
                  <Badge variant="secondary" className="text-[11px]">
                    {t("mcp.tools.countBadge", { count: tools.length })}
                  </Badge>
                  {TOOL_TIER_ORDER.map((tier) => {
                    const count = tools.filter((tool) => tool.tier === tier).length;

                    if (count === 0) {
                      return null;
                    }

                    const tierCopy = getToolTierCopy(tier);

                    return (
                      <Badge key={tier} variant="outline" className="text-[11px] font-normal">
                        {`${tierCopy.badge} · ${count}`}
                      </Badge>
                    );
                  })}
                </div>
                <p className="text-xs text-muted-foreground">{t("mcp.tools.description")}</p>
              </div>
              <span className="inline-flex shrink-0 items-center gap-1 pt-0.5 text-xs font-medium text-muted-foreground">
                {toolsExpanded ? t("mcp.tools.collapse") : t("mcp.tools.expand")}
                <ChevronDownIcon
                  className={cn(
                    "size-4 transition-transform duration-200",
                    toolsExpanded && "rotate-180",
                  )}
                />
              </span>
            </button>
          </CardHeader>

          {toolsExpanded && (
            <CardContent id="mcp-tools-catalog-panel" className="space-y-5 border-t pt-4">
              {TOOL_TIER_ORDER.map((tier) => {
                const tierTools = tools.filter((tool) => tool.tier === tier);

                if (tierTools.length === 0) {
                  return null;
                }

                const tierCopy = getToolTierCopy(tier);

                return (
                  <div key={tier} className="space-y-2.5">
                    <div className="flex flex-wrap items-center gap-2">
                      <Badge
                        variant={tier === "l3HighRiskApproval" ? "destructive" : "secondary"}
                        className="text-[11px]"
                      >
                        {tierCopy.badge}
                      </Badge>
                      <span className="text-xs font-semibold text-foreground">
                        {tierCopy.title}
                      </span>
                      <span className="text-xs text-muted-foreground">{tierCopy.description}</span>
                    </div>
                    <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                      {tierTools.map((tool) => (
                        <div
                          key={tool.name}
                          className="flex flex-col gap-1 rounded-md border bg-muted/20 px-3 py-2"
                        >
                          <code className="font-mono text-xs font-medium text-foreground">
                            {tool.name}
                          </code>
                          <p className="text-[11px] leading-relaxed text-muted-foreground">
                            {getToolDescription(tool)}
                          </p>
                        </div>
                      ))}
                    </div>
                  </div>
                );
              })}
            </CardContent>
          )}
        </Card>
      )}

      {visibleItems.length === 0 ? (
        <Card className="shadow-none">
          <CardContent className="flex flex-col items-start justify-between gap-3 py-5 sm:flex-row sm:items-center">
            <div className="space-y-1">
              <p className="text-sm font-medium text-foreground">{t("mcp.empty.title")}</p>
              <p className="text-xs text-muted-foreground">{t("mcp.empty.description")}</p>
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <AnimatedIconButton
                type="button"
                variant="outline"
                size="sm"
                onClick={() => {
                  void handleCopySetupPrompt();
                }}
                renderIcon={(iconProps) => (
                  <CopyIcon size={14} className="mr-1.5 size-3.5" {...iconProps} />
                )}
              >
                {t("mcp.actions.copyPrompt")}
              </AnimatedIconButton>
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={integrationsQuery.isFetching}
                onClick={() => {
                  void integrationsQuery.refetch();
                }}
              >
                {integrationsQuery.isFetching ? (
                  <Loader2Icon className="mr-1.5 size-3.5 animate-spin" />
                ) : (
                  <RefreshCwIcon className="mr-1.5 size-3.5" />
                )}
                {t("mcp.actions.refresh")}
              </Button>
            </div>
          </CardContent>
        </Card>
      ) : (
        MODE_ORDER.map((mode) => {
          const groupItems = visibleItems.filter((item) => item.mode === mode);

          if (groupItems.length === 0) {
            return null;
          }

          const groupCopy = getModeGroupCopy(mode);

          return (
            <section key={mode} className="space-y-3">
              <div className="space-y-0.5 px-1">
                <div className="flex items-center gap-2">
                  <BlocksIcon className="size-4 text-primary" />
                  <h2 className="text-sm font-semibold text-foreground">{groupCopy.title}</h2>
                  <Badge variant="secondary" className="text-[11px]">
                    {groupItems.length}
                  </Badge>
                </div>
                <p className="text-xs text-muted-foreground">{groupCopy.description}</p>
              </div>

              <div className="grid grid-cols-1 gap-3 lg:grid-cols-2">
                {groupItems.map((item) => {
                  const isBusy =
                    busyClientId === item.id ||
                    (installMutation.isPending && installMutation.variables === item.id) ||
                    (uninstallMutation.isPending && uninstallMutation.variables === item.id);

                  return (
                    <Card
                      key={item.id}
                      data-testid={`mcp-client-${item.id}`}
                      className="flex flex-col justify-between"
                    >
                      <CardHeader className="pb-2">
                        <div className="flex items-start justify-between gap-2">
                          <div className="space-y-1">
                            <CardTitle className="text-sm font-semibold">{item.name}</CardTitle>
                            <div className="flex flex-wrap items-center gap-1.5">
                              <Badge variant="outline" className="text-[11px]">
                                {groupCopy.badge}
                              </Badge>
                              {item.detected ? (
                                <Badge variant="secondary" className="text-[11px]">
                                  {t("mcp.badges.detected")}
                                </Badge>
                              ) : (
                                <Badge
                                  variant="outline"
                                  className="text-[11px] text-muted-foreground"
                                >
                                  {t("mcp.badges.notDetected")}
                                </Badge>
                              )}
                              {item.installed && (
                                <Badge className="gap-1 bg-emerald-600/15 text-[11px] text-emerald-700 hover:bg-emerald-600/15 dark:text-emerald-300">
                                  <CheckCircle2Icon className="size-3" />
                                  {t("mcp.badges.installed")}
                                </Badge>
                              )}
                            </div>
                          </div>
                        </div>
                      </CardHeader>

                      <CardContent className="space-y-3 pt-1">
                        <div className="space-y-1.5 rounded-md border bg-muted/20 p-2.5 text-[11px]">
                          <div className="flex items-start gap-1.5 text-muted-foreground">
                            <FolderCogIcon className="mt-0.5 size-3.5 shrink-0" />
                            <div className="min-w-0 flex-1 space-y-1">
                              <div>
                                <span className="font-medium text-foreground">
                                  {t("mcp.fields.configPath")}:{" "}
                                </span>
                                <span className="break-all font-mono">{item.configPath}</span>
                              </div>
                              {item.pluginPath && (
                                <div>
                                  <span className="font-medium text-foreground">
                                    {t("mcp.fields.pluginPath")}:{" "}
                                  </span>
                                  <span className="break-all font-mono">{item.pluginPath}</span>
                                </div>
                              )}
                            </div>
                          </div>
                        </div>

                        <div className="flex flex-wrap items-center justify-end gap-2">
                          {item.installed && (
                            <AnimatedIconButton
                              type="button"
                              variant="outline"
                              size="sm"
                              disabled={isBusy}
                              onClick={() => {
                                void handleUninstallClient(item);
                              }}
                              renderIcon={(iconProps) =>
                                isBusy ? (
                                  <Loader2Icon className="mr-1.5 size-3.5 animate-spin" />
                                ) : (
                                  <Trash2Icon
                                    size={14}
                                    className="mr-1.5 size-3.5"
                                    {...iconProps}
                                  />
                                )
                              }
                            >
                              {t("mcp.actions.uninstall")}
                            </AnimatedIconButton>
                          )}
                          <AnimatedIconButton
                            type="button"
                            variant={item.installed ? "outline" : "default"}
                            size="sm"
                            disabled={isBusy}
                            onClick={() => {
                              void handleInstallClient(item);
                            }}
                            renderIcon={(iconProps) =>
                              isBusy ? (
                                <Loader2Icon className="mr-1.5 size-3.5 animate-spin" />
                              ) : (
                                <DownloadIcon
                                  size={14}
                                  className="mr-1.5 size-3.5"
                                  {...iconProps}
                                />
                              )
                            }
                          >
                            {item.installed
                              ? t("mcp.actions.reinstall")
                              : item.mode === "plugin"
                                ? t("mcp.actions.installPlugin")
                                : item.mode === "mcpAndSkill"
                                  ? t("mcp.actions.installMcpAndSkill")
                                  : t("mcp.actions.installMcp")}
                          </AnimatedIconButton>
                        </div>
                      </CardContent>
                    </Card>
                  );
                })}
              </div>
            </section>
          );
        })
      )}
    </div>
  );
}
