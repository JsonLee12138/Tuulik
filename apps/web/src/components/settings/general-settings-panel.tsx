import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useId, useState, type ReactNode } from "react";
import {
  BellIcon,
  ChevronRightIcon,
  CircleQuestionMarkIcon,
  CompassIcon,
  CopyIcon,
  DatabaseBackupIcon,
  ExternalLinkIcon,
  ImageIcon,
  LanguagesIcon,
  MoonIcon,
  PowerIcon,
  SunIcon,
  SunMoonIcon,
  TerminalIcon,
  Volume2Icon,
  VolumeXIcon,
} from "@animateicons/react/lucide";
import {
  AlertTriangleIcon,
  CheckCircle2Icon,
  LaptopIcon,
  Link2Icon,
  RefreshCwIcon,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { SoftwareUpdateCard } from "@/components/settings/software-update-card";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { Skeleton } from "@/components/ui/skeleton";
import { Spinner } from "@/components/ui/spinner";
import { Switch } from "@/components/ui/switch";
import { toast } from "@/components/ui/toast";
import { type AnimatedIconProps, useAnimatedIcon } from "@/hooks/use-animated-icon";
import { useBreezePullSoundPreference } from "@/lib/breeze-chime-sound";
import {
  useExternalLinkActionPreference,
  type ExternalLinkActionPreference,
} from "@/lib/external-link-preference";
import { readLanguagePreference, setAppLanguage, type LanguagePreference } from "@/lib/i18n";
import { requestOnboardingTourReplay, useOnboardingTourStatus } from "@/lib/onboarding-tour";
import { useAutoLoadRemoteImages } from "@/lib/remote-images-preference";
import { useTheme, type ThemePreference } from "@/lib/theme";
import { cn } from "@/lib/utils";
import { useAutostartStatus, useSetAutostartEnabled } from "@/services/queries/autostart";
import {
  useCliInstallStatus,
  useInstallCliCommand,
  useUninstallCliCommand,
} from "@/services/queries/cli-install";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import { useResetMessageCache } from "@/services/queries/messages";
import { useTuulikTransport } from "@/services/transport/context";

function getPlatformDisplayName(platform: string, unknownLabel: string): string {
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

function PreferenceOptionButton({
  isActive,
  label,
  description,
  onClick,
  renderIcon,
}: {
  isActive: boolean;
  label: string;
  description: string;
  onClick: () => void;
  renderIcon: (iconProps: AnimatedIconProps) => ReactNode;
}) {
  const anim = useAnimatedIcon({ initial: true, hover: true });

  return (
    <button
      type="button"
      aria-pressed={isActive}
      onClick={onClick}
      {...anim.triggerProps}
      className={cn(
        "flex flex-col items-start gap-1 rounded-lg border p-3 text-left transition-colors focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none",
        isActive
          ? "border-foreground bg-muted/60 text-foreground"
          : "border-border/80 bg-background text-muted-foreground hover:bg-muted/35 hover:text-foreground",
      )}
    >
      <div className="flex w-full items-center justify-between gap-1.5 text-xs font-medium text-foreground">
        <span className="flex items-center gap-1.5">
          {renderIcon(anim.iconProps)}
          <span>{label}</span>
        </span>
        {isActive && (
          <CheckCircle2Icon className="size-3.5 shrink-0 text-foreground" aria-hidden="true" />
        )}
      </div>
      <p className="text-[11px] leading-snug text-muted-foreground">{description}</p>
    </button>
  );
}

export interface GeneralSettingsPanelProps {
  onStartOnboardingTour?: () => void;
}

export function GeneralSettingsPanel({ onStartOnboardingTour }: GeneralSettingsPanelProps = {}) {
  const { t } = useTranslation(["common", "settings"]);
  const { preference, setPreference } = useTheme();

  const [languagePreference, setLanguagePreference] = useState<LanguagePreference>(() =>
    readLanguagePreference(),
  );

  const breezeSwitchId = useId();
  const remoteImagesSwitchId = useId();
  const autostartSwitchId = useId();

  const tourIcon = useAnimatedIcon({ initial: true, hover: true });

  const [autostartDetailsOpen, setAutostartDetailsOpen] = useState(false);
  const [cliDetailsOpen, setCliDetailsOpen] = useState(false);

  const themeOptions: ReadonlyArray<{
    value: ThemePreference;
    label: string;
    description: string;
    icon: "system" | "light" | "dark";
  }> = [
    {
      value: "system",
      label: t("settings:general.theme.options.system.label"),
      description: t("settings:general.theme.options.system.description"),
      icon: "system",
    },
    {
      value: "light",
      label: t("settings:general.theme.options.light.label"),
      description: t("settings:general.theme.options.light.description"),
      icon: "light",
    },
    {
      value: "dark",
      label: t("settings:general.theme.options.dark.label"),
      description: t("settings:general.theme.options.dark.description"),
      icon: "dark",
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
    {
      value: "ja",
      label: t("common:language.options.ja.label"),
      description: t("common:language.options.ja.description"),
    },
    {
      value: "ko",
      label: t("common:language.options.ko.label"),
      description: t("common:language.options.ko.description"),
    },
  ];

  const [breezeSoundEnabled, setBreezeSoundEnabled] = useBreezePullSoundPreference();
  const [autoLoadRemoteImages, setAutoLoadRemoteImages] = useAutoLoadRemoteImages();
  const [externalLinkAction, setExternalLinkAction] = useExternalLinkActionPreference();
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  const maskOtpSwitchId = useId();
  const diagnosticsSwitchId = useId();

  const privacyQuery = useQuery({
    queryKey: ["privacy-settings"],
    queryFn: async () =>
      transport.getPrivacySettings
        ? transport.getPrivacySettings()
        : { maskOtpInDisplay: false, diagnosticsEnabled: true },
  });

  const maskOtpInDisplay = privacyQuery.data?.maskOtpInDisplay ?? false;
  const diagnosticsEnabled = privacyQuery.data?.diagnosticsEnabled ?? true;

  const handleToggleMaskOtp = async (checked: boolean) => {
    if (!transport.savePrivacySettings) {
      return;
    }

    try {
      await transport.savePrivacySettings({
        maskOtpInDisplay: checked,
        diagnosticsEnabled,
      });
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ["privacy-settings"] }),
        queryClient.invalidateQueries({ queryKey: ["messages"] }),
        queryClient.invalidateQueries({ queryKey: ["message-detail"] }),
        queryClient.invalidateQueries({ queryKey: ["thread-messages"] }),
      ]);
      toast.add({
        type: "success",
        title: checked ? "已开启验证码显示脱敏（仅复制可获取真实值）" : "已关闭验证码显示脱敏",
      });
    } catch {
      toast.add({ type: "error", title: "保存验证码脱敏设置失败" });
    }
  };

  const handleToggleDiagnostics = async (checked: boolean) => {
    if (!transport.savePrivacySettings) {
      return;
    }

    try {
      await transport.savePrivacySettings({
        maskOtpInDisplay,
        diagnosticsEnabled: checked,
      });
      await queryClient.invalidateQueries({ queryKey: ["privacy-settings"] });
      toast.add({
        type: "success",
        title: checked ? "已开启匿名诊断与崩溃报告" : "已关闭匿名诊断与崩溃报告",
      });
    } catch {
      toast.add({ type: "error", title: "保存诊断上报设置失败" });
    }
  };

  const externalLinkOptions: ReadonlyArray<{
    value: ExternalLinkActionPreference;
    label: string;
    description: string;
    icon: "ask" | "open" | "copy";
  }> = [
    {
      value: "ask",
      label: t("settings:general.externalLinks.options.ask.label"),
      description: t("settings:general.externalLinks.options.ask.description"),
      icon: "ask",
    },
    {
      value: "open",
      label: t("settings:general.externalLinks.options.open.label"),
      description: t("settings:general.externalLinks.options.open.description"),
      icon: "open",
    },
    {
      value: "copy",
      label: t("settings:general.externalLinks.options.copy.label"),
      description: t("settings:general.externalLinks.options.copy.description"),
      icon: "copy",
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
  const cliActionPending = installCliMutation.isPending || uninstallCliMutation.isPending;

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
      {/* 1. Software Updates */}
      <SoftwareUpdateCard />

      {/* 2. Appearance, Language & Interaction */}
      <Card className="gap-4 py-4 shadow-none">
        <CardHeader className="px-4 py-0 sm:px-5">
          <div className="flex items-center gap-2">
            <SunIcon className="size-4 text-foreground" aria-hidden="true" />
            <CardTitle className="text-sm font-semibold">
              {t("settings:general.sections.appearance")}
            </CardTitle>
          </div>
          <CardDescription className="text-xs">
            {t("settings:general.sections.appearanceDesc")}
          </CardDescription>
        </CardHeader>

        <CardContent className="divide-y divide-border/60 px-4 py-0 sm:px-5">
          {/* Theme */}
          <div className="space-y-2.5 pb-4">
            <div className="space-y-0.5">
              <div className="text-xs font-medium text-foreground">
                {t("settings:general.theme.title")}
              </div>
              <p className="text-[11px] text-muted-foreground">
                {t("settings:general.theme.description")}
              </p>
            </div>
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
              {themeOptions.map((option) => (
                <PreferenceOptionButton
                  key={option.value}
                  isActive={preference === option.value}
                  label={option.label}
                  description={option.description}
                  onClick={() => setPreference(option.value)}
                  renderIcon={(iconProps) =>
                    option.icon === "system" ? (
                      <SunMoonIcon size={14} className="size-3.5 shrink-0" {...iconProps} />
                    ) : option.icon === "light" ? (
                      <SunIcon size={14} className="size-3.5 shrink-0" {...iconProps} />
                    ) : (
                      <MoonIcon size={14} className="size-3.5 shrink-0" {...iconProps} />
                    )
                  }
                />
              ))}
            </div>
          </div>

          {/* Language */}
          <div className="space-y-2.5 py-4">
            <div className="space-y-0.5">
              <div className="flex items-center gap-1.5 text-xs font-medium text-foreground">
                <LanguagesIcon className="size-3.5 text-muted-foreground" aria-hidden="true" />
                <span>{t("common:language.cardTitle")}</span>
              </div>
              <p className="text-[11px] text-muted-foreground">
                {t("common:language.cardDescription")}
              </p>
            </div>
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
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
                      "flex flex-col items-start gap-1 rounded-lg border p-3 text-left transition-colors focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none",
                      isActive
                        ? "border-foreground bg-muted/60 text-foreground"
                        : "border-border/80 bg-background text-muted-foreground hover:bg-muted/35 hover:text-foreground",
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
            </div>
          </div>

          {/* Breeze sound feedback (full-row clickable label) */}
          <label
            htmlFor={breezeSwitchId}
            className="flex cursor-pointer items-center justify-between gap-4 py-3.5 transition-colors hover:bg-muted/25 -mx-2 px-2 rounded-md"
          >
            <div className="min-w-0 space-y-0.5">
              <div className="flex items-center gap-1.5">
                {breezeSoundEnabled ? (
                  <Volume2Icon className="size-3.5 text-foreground" aria-hidden="true" />
                ) : (
                  <VolumeXIcon className="size-3.5 text-muted-foreground" aria-hidden="true" />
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
              id={breezeSwitchId}
              aria-label={t("settings:general.interaction.breezeSoundTitle")}
              checked={breezeSoundEnabled}
              onCheckedChange={(checked) => setBreezeSoundEnabled(Boolean(checked))}
            />
          </label>

          {/* Onboarding Tour */}
          <div className="flex flex-wrap items-center justify-between gap-3 pt-3.5">
            <div className="min-w-0 space-y-0.5">
              <div className="flex items-center gap-2">
                <BellIcon className="size-3.5 text-muted-foreground" aria-hidden="true" />
                <span className="text-xs font-medium text-foreground">
                  {t("settings:general.onboarding.title")}
                </span>
                <Badge
                  variant={onboardingTourStatus === "completed" ? "default" : "secondary"}
                  className="h-4.5 rounded-sm px-1.5 text-[10px]"
                >
                  {onboardingTourStatus === "completed"
                    ? t("settings:general.onboarding.statusCompleted")
                    : onboardingTourStatus === "skipped"
                      ? t("settings:general.onboarding.statusSkipped")
                      : t("settings:general.onboarding.statusUnseen")}
                </Badge>
              </div>
              <p className="text-[11px] text-muted-foreground">
                {t("settings:general.onboarding.actionDescription")}
              </p>
            </div>
            <Button
              type="button"
              variant="outline"
              size="xs"
              {...tourIcon.triggerProps}
              onClick={() => {
                requestOnboardingTourReplay();
                onStartOnboardingTour?.();
              }}
            >
              <CompassIcon size={14} className="size-3.5" {...tourIcon.iconProps} />
              <span>
                {onboardingTourStatus === "unseen"
                  ? t("settings:general.onboarding.startButton")
                  : t("settings:general.onboarding.replayButton")}
              </span>
            </Button>
          </div>
        </CardContent>
      </Card>

      {/* 3. Reading Privacy & External Links */}
      <Card className="gap-4 py-4 shadow-none">
        <CardHeader className="px-4 py-0 sm:px-5">
          <div className="flex items-center gap-2">
            <ImageIcon className="size-4 text-foreground" aria-hidden="true" />
            <CardTitle className="text-sm font-semibold">
              {t("settings:general.sections.privacy")}
            </CardTitle>
          </div>
          <CardDescription className="text-xs">
            {t("settings:general.sections.privacyDesc")}
          </CardDescription>
        </CardHeader>

        <CardContent className="divide-y divide-border/60 px-4 py-0 sm:px-5">
          {/* Remote images */}
          <label
            htmlFor={remoteImagesSwitchId}
            className="flex cursor-pointer items-center justify-between gap-4 pb-3.5 transition-colors hover:bg-muted/25 -mx-2 px-2 rounded-md"
          >
            <div className="min-w-0 space-y-0.5">
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-xs font-medium text-foreground">
                  {t("settings:general.remoteImages.toggleTitle")}
                </span>
                <Badge
                  variant={autoLoadRemoteImages ? "default" : "secondary"}
                  className="h-4.5 rounded-sm px-1.5 text-[10px]"
                >
                  {autoLoadRemoteImages
                    ? t("settings:general.remoteImages.enabledBadge")
                    : t("settings:general.remoteImages.disabledBadge")}
                </Badge>
              </div>
              <p className="text-[11px] text-muted-foreground">
                {t("settings:general.remoteImages.toggleDescription")}
              </p>
            </div>
            <Switch
              id={remoteImagesSwitchId}
              aria-label={t("settings:general.remoteImages.switchAria")}
              checked={autoLoadRemoteImages}
              onCheckedChange={(checked) => setAutoLoadRemoteImages(Boolean(checked))}
            />
          </label>

          {/* OTP Display Masking */}
          <label
            htmlFor={maskOtpSwitchId}
            className="flex cursor-pointer items-center justify-between gap-4 py-3.5 transition-colors hover:bg-muted/25 -mx-2 px-2 rounded-md"
          >
            <div className="min-w-0 space-y-0.5">
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-xs font-medium text-foreground">显示时脱敏验证码</span>
                <Badge
                  variant={maskOtpInDisplay ? "default" : "secondary"}
                  className="h-4.5 rounded-sm px-1.5 text-[10px]"
                >
                  {maskOtpInDisplay ? "已脱敏" : "默认显示"}
                </Badge>
              </div>
              <p className="text-[11px] text-muted-foreground">
                开启后列表、阅读页、翻译、通知与小助手回显均显示
                ••••••，仅点击「复制验证码」可获取真实值。
              </p>
            </div>
            <Switch
              id={maskOtpSwitchId}
              aria-label="显示时脱敏验证码"
              checked={maskOtpInDisplay}
              onCheckedChange={(checked) => void handleToggleMaskOtp(Boolean(checked))}
            />
          </label>

          {/* Anonymous Diagnostics & Crash Reporting */}
          <label
            htmlFor={diagnosticsSwitchId}
            className="flex cursor-pointer items-center justify-between gap-4 py-3.5 transition-colors hover:bg-muted/25 -mx-2 px-2 rounded-md"
          >
            <div className="min-w-0 space-y-0.5">
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-xs font-medium text-foreground">发送匿名诊断与崩溃报告</span>
                <Badge
                  variant={diagnosticsEnabled ? "default" : "secondary"}
                  className="h-4.5 rounded-sm px-1.5 text-[10px]"
                >
                  {diagnosticsEnabled ? "已开启" : "已关闭"}
                </Badge>
              </div>
              <p className="text-[11px] text-muted-foreground">
                仅上报脱敏后的崩溃堆栈与白名单结构错误码，绝不上报邮件正文、主题、邮箱地址、验证码或密钥。
              </p>
            </div>
            <Switch
              id={diagnosticsSwitchId}
              aria-label="发送匿名诊断与崩溃报告"
              checked={diagnosticsEnabled}
              onCheckedChange={(checked) => void handleToggleDiagnostics(Boolean(checked))}
            />
          </label>

          {/* External Link Click Behavior */}
          <div className="space-y-2.5 pt-4">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="space-y-0.5">
                <div className="flex items-center gap-1.5 text-xs font-medium text-foreground">
                  <Link2Icon className="size-3.5 text-muted-foreground" aria-hidden="true" />
                  <span>{t("settings:general.externalLinks.title")}</span>
                </div>
                <p className="text-[11px] text-muted-foreground">
                  {t("settings:general.externalLinks.description")}
                </p>
              </div>
              <Badge
                variant={externalLinkAction === "ask" ? "secondary" : "default"}
                className="h-5 rounded-sm px-1.5 text-[11px]"
              >
                {t(`settings:general.externalLinks.badges.${externalLinkAction}`)}
              </Badge>
            </div>
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
              {externalLinkOptions.map((option) => (
                <PreferenceOptionButton
                  key={option.value}
                  isActive={externalLinkAction === option.value}
                  label={option.label}
                  description={option.description}
                  onClick={() => setExternalLinkAction(option.value)}
                  renderIcon={(iconProps) =>
                    option.icon === "ask" ? (
                      <CircleQuestionMarkIcon
                        size={14}
                        className="size-3.5 shrink-0"
                        {...iconProps}
                      />
                    ) : option.icon === "open" ? (
                      <ExternalLinkIcon size={14} className="size-3.5 shrink-0" {...iconProps} />
                    ) : (
                      <CopyIcon size={14} className="size-3.5 shrink-0" {...iconProps} />
                    )
                  }
                />
              ))}
            </div>
          </div>
        </CardContent>
      </Card>

      {/* 4. System Integration & Maintenance */}
      <Card className="gap-4 py-4 shadow-none">
        <CardHeader className="px-4 py-0 sm:px-5">
          <div className="flex items-center gap-2">
            <PowerIcon className="size-4 text-foreground" aria-hidden="true" />
            <CardTitle className="text-sm font-semibold">
              {t("settings:general.sections.system")}
            </CardTitle>
          </div>
          <CardDescription className="text-xs">
            {t("settings:general.sections.systemDesc")}
          </CardDescription>
        </CardHeader>

        <CardContent className="divide-y divide-border/60 px-4 py-0 sm:px-5">
          {/* Autostart */}
          <div className="space-y-3 pb-4">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <span className="text-xs font-semibold text-foreground">
                  {t("settings:general.autostart.title")}
                </span>
                {status && (
                  <Badge
                    variant={status.enabled ? "default" : "secondary"}
                    className="h-4.5 rounded-sm px-1.5 text-[10px]"
                  >
                    {!status.supported
                      ? t("settings:general.autostart.unsupported")
                      : status.enabled
                        ? t("settings:general.autostart.enabled")
                        : t("settings:general.autostart.disabled")}
                  </Badge>
                )}
              </div>
            </div>

            {autostartQuery.isLoading ? (
              <div
                className="space-y-2"
                role="status"
                aria-label={t("settings:general.autostart.loadingLabel")}
              >
                <Skeleton className="h-10 w-full rounded-md" />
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
                <label
                  htmlFor={autostartSwitchId}
                  className={cn(
                    "flex items-center justify-between gap-4 -mx-2 px-2 py-1.5 rounded-md transition-colors",
                    status.supported ? "cursor-pointer hover:bg-muted/25" : "opacity-80",
                  )}
                >
                  <div className="min-w-0 space-y-0.5">
                    <div className="flex items-center gap-2">
                      <span className="text-xs font-medium text-foreground">
                        {t("settings:general.autostart.toggleTitle")}
                      </span>
                      {setAutostartMutation.isPending && (
                        <Spinner
                          className="size-3.5 text-muted-foreground"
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
                    id={autostartSwitchId}
                    aria-label={t("settings:general.autostart.switchAria")}
                    checked={status.enabled}
                    disabled={!status.supported || setAutostartMutation.isPending}
                    onCheckedChange={(checked) => void handleToggleAutostart(Boolean(checked))}
                  />
                </label>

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

                <Collapsible
                  open={autostartDetailsOpen}
                  onOpenChange={setAutostartDetailsOpen}
                  className="space-y-2"
                >
                  <CollapsibleTrigger className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px] text-muted-foreground transition-colors hover:bg-muted hover:text-foreground">
                    <ChevronRightIcon
                      className={cn(
                        "size-3 transition-transform duration-150",
                        autostartDetailsOpen && "rotate-90",
                      )}
                      aria-hidden="true"
                    />
                    <span>
                      {autostartDetailsOpen
                        ? t("settings:general.sections.hideTechnicalDetails")
                        : t("settings:general.sections.technicalDetails")}
                    </span>
                  </CollapsibleTrigger>
                  <CollapsibleContent>
                    <dl className="grid grid-cols-1 gap-2 rounded-lg bg-muted/35 p-3 text-xs sm:grid-cols-3">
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
                            className="rounded bg-background/80 px-1.5 py-0.5 font-mono text-[11px] text-foreground"
                          >
                            {status.target || "-"}
                          </code>
                        </dd>
                      </div>
                    </dl>
                  </CollapsibleContent>
                </Collapsible>
              </>
            )}
          </div>

          {/* Command-Line Tool Registration */}
          <div className="space-y-3 py-4">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <TerminalIcon className="size-3.5 text-muted-foreground" aria-hidden="true" />
                <span className="text-xs font-semibold text-foreground">
                  {t("settings:general.cliInstall.title")}
                </span>
                {cliStatus && (
                  <Badge
                    variant={cliStatus.installed ? "default" : "secondary"}
                    className="h-4.5 rounded-sm px-1.5 text-[10px]"
                  >
                    {!cliStatus.supported
                      ? t("settings:general.cliInstall.unsupported")
                      : cliStatus.installed
                        ? t("settings:general.cliInstall.installed")
                        : t("settings:general.cliInstall.notInstalled")}
                  </Badge>
                )}
              </div>
            </div>

            {cliInstallQuery.isLoading ? (
              <div
                className="space-y-2"
                role="status"
                aria-label={t("settings:general.cliInstall.loadingLabel")}
              >
                <Skeleton className="h-10 w-full rounded-md" />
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
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <div className="min-w-0 space-y-0.5">
                    <span className="text-xs font-medium text-foreground">
                      {t("settings:general.cliInstall.commandTitle", {
                        command: cliStatus.commandName,
                      })}
                    </span>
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
                          loading={installCliMutation.isPending}
                          loadingText={t("settings:general.cliInstall.installingButton")}
                          disabled={!cliStatus.supported || cliActionPending}
                          onClick={() => void handleInstallCli()}
                        >
                          {t("settings:general.cliInstall.reinstallButton")}
                        </Button>
                        <Button
                          type="button"
                          variant="destructive"
                          size="xs"
                          loading={uninstallCliMutation.isPending}
                          loadingText={t("settings:general.cliInstall.uninstallingButton")}
                          disabled={cliActionPending}
                          onClick={() => void handleUninstallCli()}
                        >
                          {t("settings:general.cliInstall.uninstallButton")}
                        </Button>
                      </>
                    ) : (
                      <Button
                        type="button"
                        size="xs"
                        loading={installCliMutation.isPending}
                        loadingText={t("settings:general.cliInstall.installingButton")}
                        disabled={!cliStatus.supported || cliActionPending}
                        onClick={() => void handleInstallCli()}
                      >
                        {t("settings:general.cliInstall.installButton")}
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
                            dir: parentDirOf(cliStatus.installPath ?? cliStatus.targetPath),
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

                <Collapsible
                  open={cliDetailsOpen}
                  onOpenChange={setCliDetailsOpen}
                  className="space-y-2"
                >
                  <CollapsibleTrigger className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px] text-muted-foreground transition-colors hover:bg-muted hover:text-foreground">
                    <ChevronRightIcon
                      className={cn(
                        "size-3 transition-transform duration-150",
                        cliDetailsOpen && "rotate-90",
                      )}
                      aria-hidden="true"
                    />
                    <span>
                      {cliDetailsOpen
                        ? t("settings:general.sections.hideTechnicalDetails")
                        : t("settings:general.sections.technicalDetails")}
                    </span>
                  </CollapsibleTrigger>
                  <CollapsibleContent>
                    <dl className="grid grid-cols-1 gap-2 rounded-lg bg-muted/35 p-3 text-xs sm:grid-cols-3">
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
                          <code className="rounded bg-background/80 px-1.5 py-0.5 font-mono text-[11px] text-foreground">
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
                            className="rounded bg-background/80 px-1.5 py-0.5 font-mono text-[11px] text-foreground"
                          >
                            {cliStatus.installPath ?? (cliStatus.targetPath || "-")}
                          </code>
                        </dd>
                      </div>
                    </dl>
                  </CollapsibleContent>
                </Collapsible>
              </>
            )}
          </div>

          {/* Local Message Render Cache */}
          <div className="flex flex-wrap items-center justify-between gap-3 pt-4">
            <div className="min-w-0 space-y-0.5">
              <div className="flex items-center gap-1.5">
                <DatabaseBackupIcon className="size-3.5 text-muted-foreground" aria-hidden="true" />
                <span className="text-xs font-medium text-foreground">
                  {t("settings:general.messageCache.actionTitle")}
                </span>
              </div>
              <p className="text-[11px] text-muted-foreground">
                {t("settings:general.messageCache.actionDescription")}
              </p>
            </div>
            <Button
              type="button"
              variant="outline"
              size="xs"
              loading={resetMessageCacheMutation.isPending}
              onClick={() => setCacheResetConfirmOpen(true)}
            >
              <RefreshCwIcon className="size-3.5" data-icon="inline-start" aria-hidden="true" />
              <span>{t("settings:general.messageCache.triggerButton")}</span>
            </Button>
          </div>
        </CardContent>
      </Card>

      <AlertDialog
        open={cacheResetConfirmOpen}
        onOpenChange={(open) => {
          if (!resetMessageCacheMutation.isPending) {
            setCacheResetConfirmOpen(open);
          }
        }}
      >
        <AlertDialogContent className="sm:max-w-md">
          <AlertDialogHeader>
            <AlertDialogTitle className="flex items-center gap-2 text-base">
              <DatabaseBackupIcon className="size-4 text-primary" aria-hidden="true" />
              <span>{t("settings:general.messageCache.confirmTitle")}</span>
            </AlertDialogTitle>
            <AlertDialogDescription className="text-xs leading-relaxed">
              {t("settings:general.messageCache.confirmDescription")}{" "}
              {t("settings:general.messageCache.confirmPreservedNote")}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel disabled={resetMessageCacheMutation.isPending}>
              {t("settings:general.messageCache.cancelButton")}
            </AlertDialogCancel>
            <AlertDialogAction
              loading={resetMessageCacheMutation.isPending}
              onClick={() => void handleConfirmResetMessageCache()}
            >
              {t("settings:general.messageCache.confirmButton")}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  );
}
