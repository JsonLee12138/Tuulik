import { useId } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { DownloadIcon } from "@animateicons/react/lucide";
import { AlertTriangleIcon, RefreshCwIcon } from "lucide-react";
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
import { Skeleton } from "@/components/ui/skeleton";
import { Switch } from "@/components/ui/switch";
import { toast } from "@/components/ui/toast";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import { formatRelativeTime } from "@/lib/format";
import {
  checkForAppUpdatesAction,
  openAppUpdateDialog,
  useAppUpdateStore,
  useSaveUpdateSettings,
  useUpdateSettings,
} from "@/services/queries/app-update";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import { tuulikQueryKeys } from "@/services/queries/workbench";
import type { DaemonStatus } from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";

export function SoftwareUpdateCard() {
  const { t } = useTranslation("settings");
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  const cachedDaemonVersion = queryClient.getQueryData<DaemonStatus>(
    tuulikQueryKeys.daemonStatus(),
  )?.daemonVersion;
  const settingsQuery = useUpdateSettings();
  const saveMutation = useSaveUpdateSettings();
  const updateSnapshot = useAppUpdateStore();
  const autoCheckId = useId();
  const includeBetaId = useId();

  const isChecking = updateSnapshot.uiState.phase === "checking";
  const viewIcon = useAnimatedIcon({ initial: true, hover: true });

  const settings = settingsQuery.data;
  const activeUpdate = updateSnapshot.availableUpdate;
  const currentVersion =
    activeUpdate?.currentVersion ??
    (updateSnapshot.uiState.phase === "upToDate"
      ? updateSnapshot.uiState.info.currentVersion
      : undefined) ??
    cachedDaemonVersion ??
    "1.3.0";

  const installKind =
    activeUpdate?.installKind ??
    (updateSnapshot.uiState.phase === "upToDate"
      ? updateSnapshot.uiState.info.installKind
      : undefined);

  const lastCheckedLabel = settings?.lastCheckedAtSecs
    ? t("general.updates.lastChecked", {
        time: formatRelativeTime(
          new Date(settings.lastCheckedAtSecs * 1000).toISOString(),
        ),
      })
    : t("general.updates.neverChecked");

  const handleToggleAutoCheck = async (next: boolean) => {
    if (saveMutation.isPending) {
      return;
    }
    try {
      await saveMutation.mutateAsync({ autoCheck: next });
      toast.add({
        type: "success",
        title: next
          ? t("general.updates.toastAutoCheckEnabled")
          : t("general.updates.toastAutoCheckDisabled"),
      });
    } catch (error) {
      toast.add({
        type: "error",
        title: t("general.updates.saveErrorTitle"),
        description: sanitizeCredentialError(
          error,
          undefined,
          t("general.updates.saveErrorFallback"),
        ),
      });
    }
  };

  const handleToggleBeta = async (next: boolean) => {
    if (saveMutation.isPending) {
      return;
    }
    try {
      await saveMutation.mutateAsync({ includeBeta: next });
      toast.add({
        type: "success",
        title: next
          ? t("general.updates.toastBetaEnabled")
          : t("general.updates.toastBetaDisabled"),
      });
    } catch (error) {
      toast.add({
        type: "error",
        title: t("general.updates.saveErrorTitle"),
        description: sanitizeCredentialError(
          error,
          undefined,
          t("general.updates.saveErrorFallback"),
        ),
      });
    }
  };

  const handleCheckNow = async () => {
    if (isChecking) {
      return;
    }
    const result = await checkForAppUpdatesAction(transport, queryClient, {
      includeBeta: settings?.includeBeta,
      openDialog: false,
    });
    if (!result) {
      openAppUpdateDialog();
      return;
    }
    if (result.updateAvailable) {
      openAppUpdateDialog();
    } else {
      toast.add({
        type: "success",
        title: t("general.updates.toastUpToDateTitle"),
        description: t("general.updates.toastUpToDateDesc", {
          version: result.currentVersion,
        }),
      });
    }
  };

  return (
    <Card className="gap-4 py-4 shadow-none">
      <CardHeader className="px-4 py-0 sm:px-5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <DownloadIcon
              size={16}
              className="size-4 text-foreground"
              aria-hidden="true"
              isAnimated={false}
            />
            <CardTitle className="text-sm font-semibold">
              {t("general.updates.title")}
            </CardTitle>
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            {installKind && (
              <Badge variant="outline" className="h-5 rounded-sm px-1.5 text-[11px]">
                {t(`general.updates.installKinds.${installKind}`, {
                  defaultValue: installKind,
                })}
              </Badge>
            )}
            <Badge
              variant={activeUpdate ? "default" : "secondary"}
              className="h-5 rounded-sm px-1.5 text-[11px] tabular-nums"
            >
              {updateSnapshot.uiState.phase === "downloading"
                ? t("general.updates.downloadingBadge", {
                    percent: updateSnapshot.uiState.percent,
                  })
                : updateSnapshot.uiState.phase === "readyToInstall"
                  ? t("general.updates.readyBadge")
                  : activeUpdate
                    ? t("general.updates.availableBadge", {
                        version: activeUpdate.latestVersion,
                      })
                    : t("general.updates.upToDateBadge")}
            </Badge>
          </div>
        </div>
        <CardDescription className="text-xs">
          {t("general.updates.description")}
        </CardDescription>
      </CardHeader>

      <CardContent className="space-y-3 px-4 py-0 sm:px-5">
        {settingsQuery.isLoading ? (
          <div
            className="space-y-2.5"
            role="status"
            aria-label={t("general.updates.loadingLabel")}
          >
            <Skeleton className="h-12 w-full rounded-lg" />
            <Skeleton className="h-20 w-full rounded-lg" />
          </div>
        ) : (
          <>
            <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg bg-muted/35 px-3.5 py-3">
              <div className="min-w-0 space-y-0.5">
                <p className="text-xs font-medium text-foreground tabular-nums">
                  {t("general.updates.currentVersion", { version: currentVersion })}
                </p>
                <p className="text-[11px] text-muted-foreground tabular-nums">
                  {lastCheckedLabel}
                  {settings?.skippedVersion ? (
                    <>
                      {" · "}
                      <span>
                        {t("general.updates.skippedNote", {
                          version: settings.skippedVersion,
                        })}
                      </span>
                      {" "}
                      <button
                        type="button"
                        onClick={() =>
                          void saveMutation.mutateAsync({ clearSkippedVersion: true })
                        }
                        className="font-medium text-primary underline-offset-2 hover:underline"
                      >
                        {t("general.updates.clearSkipped")}
                      </button>
                    </>
                  ) : null}
                </p>
              </div>

              <div className="flex shrink-0 items-center gap-2">
                {activeUpdate && (
                  <Button
                    type="button"
                    size="xs"
                    onClick={openAppUpdateDialog}
                    {...viewIcon.triggerProps}
                  >
                    <DownloadIcon {...viewIcon.iconProps} size={13} />
                    <span>
                      {t("general.updates.viewUpdateButton", {
                        version: activeUpdate.latestVersion,
                      })}
                    </span>
                  </Button>
                )}
                <Button
                  type="button"
                  variant={activeUpdate ? "outline" : "default"}
                  size="xs"
                  loading={isChecking}
                  loadingText={t("general.updates.checkingButton")}
                  onClick={() => void handleCheckNow()}
                >
                  <RefreshCwIcon
                    className="size-3.5"
                    data-icon="inline-start"
                    aria-hidden="true"
                  />
                  <span>{t("general.updates.checkButton")}</span>
                </Button>
              </div>
            </div>

            {saveMutation.error && (
              <Alert variant="destructive" className="py-2.5">
                <AlertTriangleIcon className="size-4" aria-hidden="true" />
                <AlertTitle className="text-xs font-semibold">
                  {t("general.updates.saveErrorTitle")}
                </AlertTitle>
                <AlertDescription className="text-xs">
                  {sanitizeCredentialError(
                    saveMutation.error,
                    undefined,
                    t("general.updates.saveErrorFallback"),
                  )}
                </AlertDescription>
              </Alert>
            )}

            <div className="divide-y divide-border/70 rounded-lg bg-muted/20">
              <label
                htmlFor={autoCheckId}
                className="flex cursor-pointer items-center justify-between gap-3 px-3.5 py-2.5 transition-colors hover:bg-muted/35"
              >
                <div className="min-w-0 space-y-0.5">
                  <span className="block text-xs font-medium text-foreground">
                    {t("general.updates.autoCheckTitle")}
                  </span>
                  <span className="block text-[11px] text-muted-foreground">
                    {t("general.updates.autoCheckDesc")}
                  </span>
                </div>
                <Switch
                  id={autoCheckId}
                  aria-label={t("general.updates.autoCheckTitle")}
                  checked={settings?.autoCheck ?? true}
                  disabled={saveMutation.isPending}
                  onCheckedChange={(checked) =>
                    void handleToggleAutoCheck(Boolean(checked))
                  }
                />
              </label>

              <label
                htmlFor={includeBetaId}
                className="flex cursor-pointer items-center justify-between gap-3 px-3.5 py-2.5 transition-colors hover:bg-muted/35"
              >
                <div className="min-w-0 space-y-0.5">
                  <span className="block text-xs font-medium text-foreground">
                    {t("general.updates.includeBetaTitle")}
                  </span>
                  <span className="block text-[11px] text-muted-foreground">
                    {t("general.updates.includeBetaDesc")}
                  </span>
                </div>
                <Switch
                  id={includeBetaId}
                  aria-label={t("general.updates.includeBetaTitle")}
                  checked={settings?.includeBeta ?? false}
                  disabled={saveMutation.isPending}
                  onCheckedChange={(checked) =>
                    void handleToggleBeta(Boolean(checked))
                  }
                />
              </label>
            </div>
          </>
        )}
      </CardContent>
    </Card>
  );
}
