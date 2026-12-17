import {
  useState,
} from "react";
import {
  AlertTriangleIcon,
  BellIcon,
  CheckCircle2Icon,
  CompassIcon,
  CopyIcon,
  DatabaseBackupIcon,
  ExternalLinkIcon,
  HelpCircleIcon,
  ImageIcon,
  LanguagesIcon,
  LaptopIcon,
  Link2Icon,
  Loader2Icon,
  MoonIcon,
  PowerIcon,
  RefreshCwIcon,
  SunIcon,
  SunMoonIcon,
  TerminalIcon,
  Volume2Icon,
  VolumeXIcon,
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
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Skeleton } from "@/components/ui/skeleton";
import { Switch } from "@/components/ui/switch";
import { toast } from "@/components/ui/toast";
import { useBreezePullSoundPreference } from "@/lib/breeze-chime-sound";
import {
  requestOnboardingTourReplay,
  useOnboardingTourStatus,
} from "@/lib/onboarding-tour";
import {
  useExternalLinkActionPreference,
  type ExternalLinkActionPreference,
} from "@/lib/external-link-preference";
import { useAutoLoadRemoteImages } from "@/lib/remote-images-preference";
import {
  readLanguagePreference,
  setAppLanguage,
  type LanguagePreference,
} from "@/lib/i18n";
import { useTheme, type ThemePreference } from "@/lib/theme";
import { cn } from "@/lib/utils";
import {
  useAutostartStatus,
  useSetAutostartEnabled,
} from "@/services/queries/autostart";
import {
  useCliInstallStatus,
  useInstallCliCommand,
  useUninstallCliCommand,
} from "@/services/queries/cli-install";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import { useResetMessageCache } from "@/services/queries/messages";

function getPlatformDisplayName(
  platform: string,
  unknownLabel: string,
): string {
  const normalized = platform.trim().toLowerCase();
  switch (normalized) {
    case "macos":
    case "darwin":
      return "macOS";
    case "linux":
      return "Linux";
    case "windows":
      return "Windows";
    default:
      return platform || unknownLabel;
  }
}

function parentDirOf(filePath: string): string {
  const slashIdx = Math.max(filePath.lastIndexOf("/"), filePath.lastIndexOf("\\"));
  if (slashIdx <= 0) {
    return filePath;
  }
  return filePath.slice(0, slashIdx);
}

export interface GeneralSettingsPanelProps {
  onStartOnboardingTour?: () => void;
}

export function GeneralSettingsPanel({
  onStartOnboardingTour,
}: GeneralSettingsPanelProps = {}) {
  const { t } = useTranslation(["common", "settings"]);
  const { preference, setPreference } = useTheme();
  const [languagePreference, setLanguagePreference] = useState<LanguagePreference>(
    () => readLanguagePreference(),
  );
  const themeOptions: ReadonlyArray<{
    value: ThemePreference;
    label: string;
    description: string;
    icon: typeof SunMoonIcon;
  }> = [
    {
      value: "system",
      label: t("settings:general.theme.options.system.label"),
      description: t("settings:general.theme.options.system.description"),
      icon: SunMoonIcon,
    },
    {
      value: "light",
      label: t("settings:general.theme.options.light.label"),
      description: t("settings:general.theme.options.light.description"),
      icon: SunIcon,
    },
    {
      value: "dark",
      label: t("settings:general.theme.options.dark.label"),
      description: t("settings:general.theme.options.dark.description"),
      icon: MoonIcon,
    },
  ];
  const languageOptions: ReadonlyArray<{
    value: LanguagePreference;
    label: string;
    description: string;
  }> = [
    {
      value: "system",
      label: t("common:language.options.system.label"),
      description: t("common:language.options.system.description"),
    },
    {
      value: "zh-CN",
      label: t("common:language.options.zhCN.label"),
      description: t("common:language.options.zhCN.description"),
    },
    {
      value: "en",
      label: t("common:language.options.en.label"),
      description: t("common:language.options.en.description"),
    },
  ];
  const [breezeSoundEnabled, setBreezeSoundEnabled] =
    useBreezePullSoundPreference();
  const [autoLoadRemoteImages, setAutoLoadRemoteImages] =
    useAutoLoadRemoteImages();
  const [externalLinkAction, setExternalLinkAction] =
    useExternalLinkActionPreference();
  const externalLinkOptions: ReadonlyArray<{
    value: ExternalLinkActionPreference;
    label: string;
    description: string;
    icon: typeof Link2Icon;
  }> = [
    {
      value: "ask",
      label: t("settings:general.externalLinks.options.ask.label"),
      description: t("settings:general.externalLinks.options.ask.description"),
      icon: HelpCircleIcon,
    },
    {
      value: "open",
      label: t("settings:general.externalLinks.options.open.label"),
      description: t("settings:general.externalLinks.options.open.description"),
      icon: ExternalLinkIcon,
    },
    {
      value: "copy",
      label: t("settings:general.externalLinks.options.copy.label"),
      description: t("settings:general.externalLinks.options.copy.description"),
      icon: CopyIcon,
    },
  ];
  const [onboardingTourStatus] = useOnboardingTourStatus();
  const autostartQuery = useAutostartStatus();
  const setAutostartMutation = useSetAutostartEnabled();
  const cliInstallQuery = useCliInstallStatus();
  const installCliMutation = useInstallCliCommand();
  const uninstallCliMutation = useUninstallCliCommand();
  const resetMessageCacheMutation = useResetMessageCache();
  const [cacheResetConfirmOpen, setCacheResetConfirmOpen] = useState(false);

  const handleConfirmResetMessageCache = async () => {
    if (resetMessageCacheMutation.isPending) {
      return;
    }
    try {
      const result = await resetMessageCacheMutation.mutateAsync({});
      setCacheResetConfirmOpen(false);
      toast.add({
        type: "success",
        title: t("settings:general.messageCache.toastSuccessTitle"),
        description: t("settings:general.messageCache.toastSuccessDesc", {
          count: result.clearedCheckpoints,
        }),
      });
    } catch (error) {
      toast.add({
        type: "error",
        title: t("settings:general.messageCache.toastErrorTitle"),
        description: sanitizeCredentialError(
          error,
          undefined,
          t("settings:general.messageCache.toastErrorFallback"),
        ),
      });
    }
  };

  const status = autostartQuery.data;
  const cliStatus = cliInstallQuery.data;
  const cliActionPending =
    installCliMutation.isPending || uninstallCliMutation.isPending;

  const handleInstallCli = async () => {
    if (!cliStatus?.supported || cliActionPending) {
      return;
    }
    uninstallCliMutation.reset();
    try {
      const updated = await installCliMutation.mutateAsync();
      toast.add({
        type: updated.inPath ? "success" : "warning",
        title: t("settings:general.cliInstall.toastInstalledTitle"),
        description: t("settings:general.cliInstall.toastInstalledDesc", {
          command: updated.commandName,
          path: updated.installPath ?? updated.targetPath,
        }),
      });
    } catch (error) {
      toast.add({
        type: "error",
        title: t("settings:general.cliInstall.saveErrorTitle"),
        description: sanitizeCredentialError(
          error,
          undefined,
          t("settings:general.cliInstall.saveErrorFallback"),
        ),
      });
    }
  };

  const handleUninstallCli = async () => {
    if (cliActionPending) {
      return;
    }
    installCliMutation.reset();
    try {
      const updated = await uninstallCliMutation.mutateAsync();
      toast.add({
        type: "success",
        title: t("settings:general.cliInstall.toastUninstalledTitle"),
        description: t("settings:general.cliInstall.toastUninstalledDesc", {
          command: updated.commandName,
        }),
      });
    } catch (error) {
      toast.add({
        type: "error",
        title: t("settings:general.cliInstall.saveErrorTitle"),
        description: sanitizeCredentialError(
          error,
          undefined,
          t("settings:general.cliInstall.saveErrorFallback"),
        ),
      });
    }
  };

  const handleToggleAutostart = async (nextEnabled: boolean) => {
    if (!status?.supported || setAutostartMutation.isPending) {
      return;
    }
    try {
      const updated = await setAutostartMutation.mutateAsync({ enabled: nextEnabled });
      toast.add({
        type: updated.requiresApproval ? "warning" : "success",
        title: updated.enabled
          ? t("settings:general.autostart.toastEnabled")
          : t("settings:general.autostart.toastDisabled"),
        description: updated.requiresApproval
          ? t("settings:general.autostart.toastApprovalDesc")
          : t("settings:general.autostart.toastSyncedDesc", {
              platform: getPlatformDisplayName(
                updated.platform,
                t("settings:general.autostart.unknownPlatform"),
              ),
            }),
      });
    } catch (error) {
      toast.add({
        type: "error",
        title: t("settings:general.autostart.saveErrorTitle"),
        description: sanitizeCredentialError(
          error,
          undefined,
          t("settings:general.autostart.toastErrorDesc"),
        ),
      });
    }
  };

  return (
    <div className="space-y-5">
      {/* Autostart Configuration */}
      <Card className="gap-4 py-4 shadow-none">
        <CardHeader className="px-4 py-0 sm:px-5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <PowerIcon className="size-4 text-foreground" aria-hidden="true" />
              <CardTitle className="text-sm font-semibold">
                {t("settings:general.autostart.title")}
              </CardTitle>
            </div>
            {status && (
              <Badge
                variant={status.enabled ? "default" : "secondary"}
                className="h-5 rounded-sm px-1.5 text-[11px]"
              >
                {!status.supported
                  ? t("settings:general.autostart.unsupported")
                  : status.enabled
                    ? t("settings:general.autostart.enabled")
                    : t("settings:general.autostart.disabled")}
              </Badge>
            )}
          </div>
          <CardDescription className="text-xs">
            {t("settings:general.autostart.description")}
          </CardDescription>
        </CardHeader>

        <CardContent className="space-y-4 px-4 py-0 sm:px-5">
          {autostartQuery.isLoading ? (
            <div
              className="space-y-2.5"
              role="status"
              aria-label={t("settings:general.autostart.loadingLabel")}
            >
              <Skeleton className="h-12 w-full rounded-lg" />
              <Skeleton className="h-16 w-full rounded-lg" />
            </div>
          ) : autostartQuery.error || !status ? (
            <Alert variant="destructive">
              <AlertTriangleIcon className="size-4" aria-hidden="true" />
              <AlertTitle className="text-xs font-semibold">
                {t("settings:general.autostart.loadErrorTitle")}
              </AlertTitle>
              <AlertDescription className="mt-1 space-y-2 text-xs">
                <p>
                  {sanitizeCredentialError(
                    autostartQuery.error,
                    undefined,
                    t("settings:general.autostart.loadErrorFallback"),
                  )}
                </p>
                <Button
                  type="button"
                  variant="outline"
                  size="xs"
                  onClick={() => void autostartQuery.refetch()}
                >
                  <RefreshCwIcon className="size-3" aria-hidden="true" />
                  {t("settings:general.autostart.retryRead")}
                </Button>
              </AlertDescription>
            </Alert>
          ) : (
            <>
              <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border bg-muted/30 px-3.5 py-3">
                <div className="min-w-0 space-y-0.5">
                  <div className="flex items-center gap-2">
                    <span className="text-xs font-medium text-foreground">
                      {t("settings:general.autostart.toggleTitle")}
                    </span>
                    {setAutostartMutation.isPending && (
                      <Loader2Icon
                        className="size-3.5 animate-spin text-muted-foreground"
                        aria-label={t("settings:general.autostart.applyingLabel")}
                      />
                    )}
                  </div>
                  <p className="text-[11px] text-muted-foreground">
                    {status.supported
                      ? t("settings:general.autostart.toggleSupportedDesc")
                      : t("settings:general.autostart.toggleUnsupportedDesc")}
                  </p>
                </div>

                <Switch
                  aria-label={t("settings:general.autostart.switchAria")}
                  checked={status.enabled}
                  disabled={!status.supported || setAutostartMutation.isPending}
                  onCheckedChange={(checked) => void handleToggleAutostart(Boolean(checked))}
                />
              </div>

              {setAutostartMutation.error && (
                <Alert variant="destructive" className="py-2.5">
                  <AlertTriangleIcon className="size-4" aria-hidden="true" />
                  <AlertTitle className="text-xs font-semibold">
                    {t("settings:general.autostart.saveErrorTitle")}
                  </AlertTitle>
                  <AlertDescription className="text-xs">
                    {sanitizeCredentialError(
                      setAutostartMutation.error,
                      undefined,
                      t("settings:general.autostart.saveErrorFallback"),
                    )}
                  </AlertDescription>
                </Alert>
              )}

              {status.requiresApproval && (
                <Alert className="border-amber-500/35 bg-amber-500/8 py-2.5 text-amber-950 dark:border-amber-400/30 dark:bg-amber-400/10 dark:text-amber-100">
                  <AlertTriangleIcon
                    className="size-4 text-amber-600 dark:text-amber-300"
                    aria-hidden="true"
                  />
                  <AlertTitle className="text-xs font-semibold">
                    {t("settings:general.autostart.approvalTitle")}
                  </AlertTitle>
                  <AlertDescription className="text-xs text-amber-900/90 dark:text-amber-100/90">
                    {t("settings:general.autostart.approvalDescription")}
                  </AlertDescription>
                </Alert>
              )}

              <dl className="grid grid-cols-1 gap-2 rounded-lg border border-border/80 bg-background p-3 text-xs sm:grid-cols-3">
                <div className="space-y-0.5">
                  <dt className="flex items-center gap-1 text-[11px] text-muted-foreground">
                    <LaptopIcon className="size-3" aria-hidden="true" />
                    {t("settings:general.autostart.platformLabel")}
                  </dt>
                  <dd className="font-medium text-foreground">
                    {getPlatformDisplayName(
                      status.platform,
                      t("settings:general.autostart.unknownPlatform"),
                    )}
                  </dd>
                </div>
                <div className="space-y-0.5">
                  <dt className="text-[11px] text-muted-foreground">
                    {t("settings:general.autostart.methodLabel")}
                  </dt>
                  <dd className="font-medium text-foreground">
                    {status.method || t("settings:general.autostart.unspecifiedMethod")}
                  </dd>
                </div>
                <div className="space-y-0.5">
                  <dt className="text-[11px] text-muted-foreground">
                    {t("settings:general.autostart.targetLabel")}
                  </dt>
                  <dd className="min-w-0 truncate">
                    <code
                      title={status.target}
                      className="rounded bg-muted px-1.5 py-0.5 font-mono text-[11px] text-foreground"
                    >
                      {status.target || "-"}
                    </code>
                  </dd>
                </div>
              </dl>
            </>
          )}
        </CardContent>
      </Card>

      {/* Command-Line Tool Registration */}
      <Card className="gap-4 py-4 shadow-none">
        <CardHeader className="px-4 py-0 sm:px-5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <TerminalIcon className="size-4 text-foreground" aria-hidden="true" />
              <CardTitle className="text-sm font-semibold">
                {t("settings:general.cliInstall.title")}
              </CardTitle>
            </div>
            {cliStatus && (
              <Badge
                variant={cliStatus.installed ? "default" : "secondary"}
                className="h-5 rounded-sm px-1.5 text-[11px]"
              >
                {!cliStatus.supported
                  ? t("settings:general.cliInstall.unsupported")
                  : cliStatus.installed
                    ? t("settings:general.cliInstall.installed")
                    : t("settings:general.cliInstall.notInstalled")}
              </Badge>
            )}
          </div>
          <CardDescription className="text-xs">
            {t("settings:general.cliInstall.description")}
          </CardDescription>
        </CardHeader>

        <CardContent className="space-y-4 px-4 py-0 sm:px-5">
          {cliInstallQuery.isLoading ? (
            <div
              className="space-y-2.5"
              role="status"
              aria-label={t("settings:general.cliInstall.loadingLabel")}
            >
              <Skeleton className="h-12 w-full rounded-lg" />
              <Skeleton className="h-16 w-full rounded-lg" />
            </div>
          ) : cliInstallQuery.error || !cliStatus ? (
            <Alert variant="destructive">
              <AlertTriangleIcon className="size-4" aria-hidden="true" />
              <AlertTitle className="text-xs font-semibold">
                {t("settings:general.cliInstall.loadErrorTitle")}
              </AlertTitle>
              <AlertDescription className="mt-1 space-y-2 text-xs">
                <p>
                  {sanitizeCredentialError(
                    cliInstallQuery.error,
                    undefined,
                    t("settings:general.cliInstall.loadErrorFallback"),
                  )}
                </p>
                <Button
                  type="button"
                  variant="outline"
                  size="xs"
                  onClick={() => void cliInstallQuery.refetch()}
                >
                  <RefreshCwIcon className="size-3" aria-hidden="true" />
                  {t("settings:general.cliInstall.retryRead")}
                </Button>
              </AlertDescription>
            </Alert>
          ) : (
            <>
              <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border bg-muted/30 px-3.5 py-3">
                <div className="min-w-0 space-y-0.5">
                  <div className="flex items-center gap-2">
                    <span className="text-xs font-medium text-foreground">
                      {t("settings:general.cliInstall.commandTitle", {
                        command: cliStatus.commandName,
                      })}
                    </span>
                    {cliActionPending && (
                      <Loader2Icon
                        className="size-3.5 animate-spin text-muted-foreground"
                        aria-hidden="true"
                      />
                    )}
                  </div>
                  <p className="text-[11px] text-muted-foreground">
                    {!cliStatus.supported
                      ? t("settings:general.cliInstall.unsupportedDesc")
                      : cliStatus.installed
                        ? t("settings:general.cliInstall.installedDesc", {
                            command: cliStatus.commandName,
                          })
                        : t("settings:general.cliInstall.notInstalledDesc", {
                            command: cliStatus.commandName,
                          })}
                  </p>
                </div>

                <div className="flex shrink-0 items-center gap-2">
                  {cliStatus.installed ? (
                    <>
                      <Button
                        type="button"
                        variant="outline"
                        size="xs"
                        disabled={!cliStatus.supported || cliActionPending}
                        onClick={() => void handleInstallCli()}
                      >
                        {installCliMutation.isPending
                          ? t("settings:general.cliInstall.installingButton")
                          : t("settings:general.cliInstall.reinstallButton")}
                      </Button>
                      <Button
                        type="button"
                        variant="destructive"
                        size="xs"
                        disabled={cliActionPending}
                        onClick={() => void handleUninstallCli()}
                      >
                        {uninstallCliMutation.isPending
                          ? t("settings:general.cliInstall.uninstallingButton")
                          : t("settings:general.cliInstall.uninstallButton")}
                      </Button>
                    </>
                  ) : (
                    <Button
                      type="button"
                      size="xs"
                      disabled={!cliStatus.supported || cliActionPending}
                      onClick={() => void handleInstallCli()}
                    >
                      {installCliMutation.isPending
                        ? t("settings:general.cliInstall.installingButton")
                        : t("settings:general.cliInstall.installButton")}
                    </Button>
                  )}
                </div>
              </div>

              {(installCliMutation.error || uninstallCliMutation.error) && (
                <Alert variant="destructive" className="py-2.5">
                  <AlertTriangleIcon className="size-4" aria-hidden="true" />
                  <AlertTitle className="text-xs font-semibold">
                    {t("settings:general.cliInstall.saveErrorTitle")}
                  </AlertTitle>
                  <AlertDescription className="text-xs">
                    {sanitizeCredentialError(
                      installCliMutation.error ?? uninstallCliMutation.error,
                      undefined,
                      t("settings:general.cliInstall.saveErrorFallback"),
                    )}
                  </AlertDescription>
                </Alert>
              )}

              {cliStatus.installed && !cliStatus.inPath && (
                <Alert className="border-amber-500/35 bg-amber-500/8 py-2.5 text-amber-950 dark:border-amber-400/30 dark:bg-amber-400/10 dark:text-amber-100">
                  <AlertTriangleIcon
                    className="size-4 text-amber-600 dark:text-amber-300"
                    aria-hidden="true"
                  />
                  <AlertTitle className="text-xs font-semibold">
                    {t("settings:general.cliInstall.pathWarningTitle")}
                  </AlertTitle>
                  <AlertDescription className="text-xs text-amber-900/90 dark:text-amber-100/90">
                    {cliStatus.platform === "windows"
                      ? t("settings:general.cliInstall.pathWarningWindows")
                      : t("settings:general.cliInstall.pathWarningUnix", {
                          dir: parentDirOf(
                            cliStatus.installPath ?? cliStatus.targetPath,
                          ),
                        })}
                  </AlertDescription>
                </Alert>
              )}

              {cliStatus.shadowedBy && (
                <Alert className="border-amber-500/35 bg-amber-500/8 py-2.5 text-amber-950 dark:border-amber-400/30 dark:bg-amber-400/10 dark:text-amber-100">
                  <AlertTriangleIcon
                    className="size-4 text-amber-600 dark:text-amber-300"
                    aria-hidden="true"
                  />
                  <AlertTitle className="text-xs font-semibold">
                    {t("settings:general.cliInstall.shadowWarningTitle")}
                  </AlertTitle>
                  <AlertDescription className="text-xs text-amber-900/90 dark:text-amber-100/90">
                    {t("settings:general.cliInstall.shadowWarningDesc", {
                      path: cliStatus.shadowedBy,
                      command: cliStatus.commandName,
                    })}
                  </AlertDescription>
                </Alert>
              )}

              <dl className="grid grid-cols-1 gap-2 rounded-lg border border-border/80 bg-background p-3 text-xs sm:grid-cols-3">
                <div className="space-y-0.5">
                  <dt className="flex items-center gap-1 text-[11px] text-muted-foreground">
                    <LaptopIcon className="size-3" aria-hidden="true" />
                    {t("settings:general.cliInstall.platformLabel")}
                  </dt>
                  <dd className="font-medium text-foreground">
                    {getPlatformDisplayName(
                      cliStatus.platform,
                      t("settings:general.autostart.unknownPlatform"),
                    )}
                  </dd>
                </div>
                <div className="space-y-0.5">
                  <dt className="text-[11px] text-muted-foreground">
                    {t("settings:general.cliInstall.commandLabel")}
                  </dt>
                  <dd className="font-medium text-foreground">
                    <code className="rounded bg-muted px-1.5 py-0.5 font-mono text-[11px] text-foreground">
                      {cliStatus.commandName}
                    </code>
                  </dd>
                </div>
                <div className="space-y-0.5">
                  <dt className="text-[11px] text-muted-foreground">
                    {t("settings:general.cliInstall.targetLabel")}
                  </dt>
                  <dd className="min-w-0 truncate">
                    <code
                      title={cliStatus.installPath ?? cliStatus.targetPath}
                      className="rounded bg-muted px-1.5 py-0.5 font-mono text-[11px] text-foreground"
                    >
                      {cliStatus.installPath ?? (cliStatus.targetPath || "-")}
                    </code>
                  </dd>
                </div>
              </dl>
            </>
          )}
        </CardContent>
      </Card>

      {/* Onboarding & Guided Tour */}
      <Card className="gap-4 py-4 shadow-none">
        <CardHeader className="px-4 py-0 sm:px-5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <CompassIcon className="size-4 text-foreground" aria-hidden="true" />
              <CardTitle className="text-sm font-semibold">
                {t("settings:general.onboarding.title")}
              </CardTitle>
            </div>
            <Badge
              variant={
                onboardingTourStatus === "completed" ? "default" : "secondary"
              }
              className="h-5 rounded-sm px-1.5 text-[11px]"
            >
              {onboardingTourStatus === "completed"
                ? t("settings:general.onboarding.statusCompleted")
                : onboardingTourStatus === "skipped"
                  ? t("settings:general.onboarding.statusSkipped")
                  : t("settings:general.onboarding.statusUnseen")}
            </Badge>
          </div>
          <CardDescription className="text-xs">
            {t("settings:general.onboarding.description")}
          </CardDescription>
        </CardHeader>
        <CardContent className="px-4 py-0 sm:px-5">
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border bg-muted/30 px-3.5 py-3">
            <div className="min-w-0 space-y-0.5">
              <span className="text-xs font-medium text-foreground">
                {t("settings:general.onboarding.actionTitle")}
              </span>
              <p className="text-[11px] text-muted-foreground">
                {t("settings:general.onboarding.actionDescription")}
              </p>
            </div>
            <Button
              type="button"
              variant="outline"
              size="xs"
              onClick={() => {
                requestOnboardingTourReplay();
                onStartOnboardingTour?.();
              }}
            >
              <CompassIcon className="size-3.5" aria-hidden="true" />
              <span>
                {onboardingTourStatus === "unseen"
                  ? t("settings:general.onboarding.startButton")
                  : t("settings:general.onboarding.replayButton")}
              </span>
            </Button>
          </div>
        </CardContent>
      </Card>

      {/* Interaction & Sound Feedback */}
      <Card className="gap-4 py-4 shadow-none">
        <CardHeader className="px-4 py-0 sm:px-5">
          <div className="flex items-center gap-2">
            <BellIcon className="size-4 text-foreground" aria-hidden="true" />
            <CardTitle className="text-sm font-semibold">
              {t("settings:general.interaction.title")}
            </CardTitle>
          </div>
          <CardDescription className="text-xs">
            {t("settings:general.interaction.description")}
          </CardDescription>
        </CardHeader>
        <CardContent className="px-4 py-0 sm:px-5">
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border bg-muted/30 px-3.5 py-3">
            <div className="min-w-0 space-y-0.5">
              <div className="flex items-center gap-2">
                {breezeSoundEnabled ? (
                  <Volume2Icon className="size-3.5 text-foreground" aria-hidden="true" />
                ) : (
                  <VolumeXIcon
                    className="size-3.5 text-muted-foreground"
                    aria-hidden="true"
                  />
                )}
                <span className="text-xs font-medium text-foreground">
                  {t("settings:general.interaction.breezeSoundTitle")}
                </span>
              </div>
              <p className="text-[11px] text-muted-foreground">
                {t("settings:general.interaction.breezeSoundDescription")}
              </p>
            </div>
            <Switch
              aria-label={t("settings:general.interaction.breezeSoundTitle")}
              checked={breezeSoundEnabled}
              onCheckedChange={(checked) => setBreezeSoundEnabled(Boolean(checked))}
            />
          </div>
        </CardContent>
      </Card>

      {/* Appearance & Theme */}
      <Card className="gap-4 py-4 shadow-none">
        <CardHeader className="px-4 py-0 sm:px-5">
          <CardTitle className="text-sm font-semibold">
            {t("settings:general.theme.title")}
          </CardTitle>
          <CardDescription className="text-xs">
            {t("settings:general.theme.description")}
          </CardDescription>
        </CardHeader>
        <CardContent className="grid grid-cols-1 gap-2.5 px-4 py-0 sm:grid-cols-3 sm:px-5">
          {themeOptions.map((option) => {
            const Icon = option.icon;
            const isActive = preference === option.value;
            return (
              <button
                key={option.value}
                type="button"
                aria-pressed={isActive}
                onClick={() => setPreference(option.value)}
                className={cn(
                  "flex flex-col items-start gap-1.5 rounded-lg border p-3.5 text-left transition-colors focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none",
                  isActive
                    ? "border-foreground bg-muted/60 text-foreground"
                    : "border-border bg-background text-muted-foreground hover:bg-muted/35 hover:text-foreground",
                )}
              >
                <div className="flex w-full items-center justify-between gap-1.5 text-xs font-medium text-foreground">
                  <span className="flex items-center gap-1.5">
                    <Icon className="size-3.5 shrink-0" aria-hidden="true" />
                    <span>{option.label}</span>
                  </span>
                  {isActive && (
                    <CheckCircle2Icon className="size-3.5 shrink-0 text-foreground" aria-hidden="true" />
                  )}
                </div>
                <p className="text-[11px] leading-snug text-muted-foreground">
                  {option.description}
                </p>
              </button>
            );
          })}
        </CardContent>
      </Card>

      {/* Reading Privacy / Remote Images */}
      <Card className="gap-4 py-4 shadow-none">
        <CardHeader className="px-4 py-0 sm:px-5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <ImageIcon className="size-4 text-foreground" aria-hidden="true" />
              <CardTitle className="text-sm font-semibold">
                {t("settings:general.remoteImages.title")}
              </CardTitle>
            </div>
            <Badge
              variant={autoLoadRemoteImages ? "default" : "secondary"}
              className="h-5 rounded-sm px-1.5 text-[11px]"
            >
              {autoLoadRemoteImages
                ? t("settings:general.remoteImages.enabledBadge")
                : t("settings:general.remoteImages.disabledBadge")}
            </Badge>
          </div>
          <CardDescription className="text-xs">
            {t("settings:general.remoteImages.description")}
          </CardDescription>
        </CardHeader>
        <CardContent className="px-4 py-0 sm:px-5">
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border bg-muted/30 px-3.5 py-3">
            <div className="min-w-0 space-y-0.5">
              <span className="text-xs font-medium text-foreground">
                {t("settings:general.remoteImages.toggleTitle")}
              </span>
              <p className="text-[11px] text-muted-foreground">
                {t("settings:general.remoteImages.toggleDescription")}
              </p>
            </div>
            <Switch
              aria-label={t("settings:general.remoteImages.switchAria")}
              checked={autoLoadRemoteImages}
              onCheckedChange={(checked) => setAutoLoadRemoteImages(Boolean(checked))}
            />
          </div>
        </CardContent>
      </Card>

      {/* External Link Click Behavior */}
      <Card className="gap-4 py-4 shadow-none">
        <CardHeader className="px-4 py-0 sm:px-5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <Link2Icon className="size-4 text-foreground" aria-hidden="true" />
              <CardTitle className="text-sm font-semibold">
                {t("settings:general.externalLinks.title")}
              </CardTitle>
            </div>
            <Badge
              variant={externalLinkAction === "ask" ? "secondary" : "default"}
              className="h-5 rounded-sm px-1.5 text-[11px]"
            >
              {t(`settings:general.externalLinks.badges.${externalLinkAction}`)}
            </Badge>
          </div>
          <CardDescription className="text-xs">
            {t("settings:general.externalLinks.description")}
          </CardDescription>
        </CardHeader>
        <CardContent className="grid grid-cols-1 gap-2.5 px-4 py-0 sm:grid-cols-3 sm:px-5">
          {externalLinkOptions.map((option) => {
            const Icon = option.icon;
            const isActive = externalLinkAction === option.value;
            return (
              <button
                key={option.value}
                type="button"
                aria-pressed={isActive}
                onClick={() => setExternalLinkAction(option.value)}
                className={cn(
                  "flex flex-col items-start gap-1.5 rounded-lg border p-3.5 text-left transition-colors focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none",
                  isActive
                    ? "border-foreground bg-muted/60 text-foreground"
                    : "border-border bg-background text-muted-foreground hover:bg-muted/35 hover:text-foreground",
                )}
              >
                <div className="flex w-full items-center justify-between gap-1.5 text-xs font-medium text-foreground">
                  <span className="flex items-center gap-1.5">
                    <Icon className="size-3.5 shrink-0" aria-hidden="true" />
                    <span>{option.label}</span>
                  </span>
                  {isActive && (
                    <CheckCircle2Icon
                      className="size-3.5 shrink-0 text-foreground"
                      aria-hidden="true"
                    />
                  )}
                </div>
                <p className="text-[11px] leading-snug text-muted-foreground">
                  {option.description}
                </p>
              </button>
            );
          })}
        </CardContent>
      </Card>

      {/* Local Message Render Cache */}
      <Card className="gap-4 py-4 shadow-none">
        <CardHeader className="px-4 py-0 sm:px-5">
          <div className="flex items-center gap-2">
            <DatabaseBackupIcon
              className="size-4 text-foreground"
              aria-hidden="true"
            />
            <CardTitle className="text-sm font-semibold">
              {t("settings:general.messageCache.title")}
            </CardTitle>
          </div>
          <CardDescription className="text-xs">
            {t("settings:general.messageCache.description")}
          </CardDescription>
        </CardHeader>
        <CardContent className="px-4 py-0 sm:px-5">
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border bg-muted/30 px-3.5 py-3">
            <div className="min-w-0 space-y-0.5">
              <span className="text-xs font-medium text-foreground">
                {t("settings:general.messageCache.actionTitle")}
              </span>
              <p className="text-[11px] text-muted-foreground">
                {t("settings:general.messageCache.actionDescription")}
              </p>
            </div>
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={resetMessageCacheMutation.isPending}
              onClick={() => setCacheResetConfirmOpen(true)}
            >
              {resetMessageCacheMutation.isPending ? (
                <Loader2Icon
                  className="size-3.5 animate-spin"
                  aria-hidden="true"
                />
              ) : (
                <RefreshCwIcon className="size-3.5" aria-hidden="true" />
              )}
              <span>{t("settings:general.messageCache.triggerButton")}</span>
            </Button>
          </div>
        </CardContent>
      </Card>

      <Dialog
        open={cacheResetConfirmOpen}
        onOpenChange={(open) => {
          if (!resetMessageCacheMutation.isPending) {
            setCacheResetConfirmOpen(open);
          }
        }}
      >
        <DialogContent className="sm:max-w-md">
          <DialogHeader>
            <DialogTitle className="flex items-center gap-2 text-base">
              <DatabaseBackupIcon
                className="size-4 text-primary"
                aria-hidden="true"
              />
              <span>{t("settings:general.messageCache.confirmTitle")}</span>
            </DialogTitle>
            <DialogDescription className="text-xs">
              {t("settings:general.messageCache.confirmDescription")}
            </DialogDescription>
          </DialogHeader>
          <DialogBody className="text-xs leading-relaxed text-muted-foreground">
            {t("settings:general.messageCache.confirmPreservedNote")}
          </DialogBody>
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              disabled={resetMessageCacheMutation.isPending}
              onClick={() => setCacheResetConfirmOpen(false)}
            >
              {t("settings:general.messageCache.cancelButton")}
            </Button>
            <Button
              type="button"
              disabled={resetMessageCacheMutation.isPending}
              onClick={() => void handleConfirmResetMessageCache()}
            >
              {resetMessageCacheMutation.isPending && (
                <Loader2Icon
                  className="size-3.5 animate-spin"
                  aria-hidden="true"
                />
              )}
              <span>{t("settings:general.messageCache.confirmButton")}</span>
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {/* Interface Language */}
      <Card className="gap-4 py-4 shadow-none">
        <CardHeader className="px-4 py-0 sm:px-5">
          <div className="flex items-center gap-2">
            <LanguagesIcon className="size-4 text-foreground" aria-hidden="true" />
            <CardTitle className="text-sm font-semibold">
              {t("common:language.cardTitle")}
            </CardTitle>
          </div>
          <CardDescription className="text-xs">
            {t("common:language.cardDescription")}
          </CardDescription>
        </CardHeader>
        <CardContent className="grid grid-cols-1 gap-2.5 px-4 py-0 sm:grid-cols-3 sm:px-5">
          {languageOptions.map((option) => {
            const isActive = languagePreference === option.value;
            return (
              <button
                key={option.value}
                type="button"
                aria-pressed={isActive}
                onClick={() => {
                  setAppLanguage(option.value);
                  setLanguagePreference(option.value);
                }}
                className={cn(
                  "flex flex-col items-start gap-1.5 rounded-lg border p-3.5 text-left transition-colors focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none",
                  isActive
                    ? "border-foreground bg-muted/60 text-foreground"
                    : "border-border bg-background text-muted-foreground hover:bg-muted/35 hover:text-foreground",
                )}
              >
                <div className="flex w-full items-center justify-between gap-1.5 text-xs font-medium text-foreground">
                  <span>{option.label}</span>
                  {isActive && (
                    <CheckCircle2Icon
                      className="size-3.5 shrink-0 text-foreground"
                      aria-hidden="true"
                    />
                  )}
                </div>
                <p className="text-[11px] leading-snug text-muted-foreground">
                  {option.description}
                </p>
              </button>
            );
          })}
        </CardContent>
      </Card>
    </div>
  );
}
