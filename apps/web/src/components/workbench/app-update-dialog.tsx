import { useEffect, useMemo, useState, type ReactNode } from "react";
import { useQueryClient } from "@tanstack/react-query";
import {
  ArrowRightIcon,
  CheckIcon,
  CopyIcon,
  DownloadIcon,
  ExternalLinkIcon,
} from "@animateicons/react/lucide";
import { AlertTriangleIcon, RefreshCwIcon, SparklesIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Progress } from "@/components/ui/progress";
import { ScrollArea } from "@/components/ui/scroll-area";
import { toast } from "@/components/ui/toast";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import { requestExternalLinkAction } from "@/lib/external-link-preference";
import { formatBytes, formatDateTimeLabel } from "@/lib/format";
import {
  applyReadyAppUpdateAction,
  bindAppUpdateDesktopEvents,
  cancelAppUpdateDownloadAction,
  checkForAppUpdatesAction,
  closeAppUpdateDialog,
  skipAvailableUpdateVersionAction,
  startAppUpdateDownloadAction,
  useAppUpdateStore,
} from "@/services/queries/app-update";
import type { AppUpdateCheckDto } from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";

function renderInlineMarkdownCode(text: string): ReactNode[] {
  const parts = text.split(/(`[^`]+`)/g);
  return parts.map((part, idx) => {
    if (part.startsWith("`") && part.endsWith("`") && part.length >= 2) {
      return (
        <code
          key={idx}
          className="rounded bg-muted px-1 py-0.5 font-mono text-[11px] text-foreground"
        >
          {part.slice(1, -1)}
        </code>
      );
    }
    return <span key={idx}>{part}</span>;
  });
}

function ReleaseNotesView({ notes, emptyLabel }: { notes: string; emptyLabel: string }) {
  const lines = useMemo(() => {
    return notes
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter((line) => line.length > 0);
  }, [notes]);

  if (lines.length === 0) {
    return <p className="text-xs text-muted-foreground">{emptyLabel}</p>;
  }

  return (
    <div className="space-y-1.5 text-xs leading-relaxed text-foreground/90">
      {lines.map((line, index) => {
        if (line.startsWith("### ") || line.startsWith("## ") || line.startsWith("# ")) {
          const heading = line.replace(/^#{1,3}\s+/, "");
          return (
            <h4
              key={index}
              className="pt-1 text-xs font-semibold tracking-tight text-foreground first:pt-0"
            >
              {heading}
            </h4>
          );
        }
        if (line.startsWith("- ") || line.startsWith("* ")) {
          const item = line.slice(2).trim();
          return (
            <div key={index} className="flex items-start gap-2 pl-1">
              <span
                className="mt-1.5 size-1 shrink-0 rounded-full bg-muted-foreground/70"
                aria-hidden="true"
              />
              <p className="min-w-0 flex-1">{renderInlineMarkdownCode(item)}</p>
            </div>
          );
        }
        return (
          <p key={index} className="text-muted-foreground">
            {renderInlineMarkdownCode(line)}
          </p>
        );
      })}
    </div>
  );
}

function ReleaseSummaryHeader({
  info,
}: {
  info: AppUpdateCheckDto;
}) {
  const { t } = useTranslation(["dialogs", "settings"]);
  const installKindLabel = t(`settings:general.updates.installKinds.${info.installKind}`, {
    defaultValue: info.installKind,
  });

  return (
    <div className="space-y-2 rounded-lg border border-border bg-muted/35 p-3.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-1.5 font-mono text-sm font-semibold tabular-nums">
          <span className="text-muted-foreground">v{info.currentVersion}</span>
          <ArrowRightIcon size={14} className="text-muted-foreground" aria-hidden="true" />
          <span className="text-foreground">v{info.latestVersion}</span>
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          <Badge
            variant={info.isPrerelease ? "secondary" : "default"}
            className="h-5 rounded-sm px-1.5 text-[10px]"
          >
            {info.isPrerelease
              ? t("dialogs:appUpdate.betaBadge")
              : t("dialogs:appUpdate.stableBadge")}
          </Badge>
          {info.usedFallback && (
            <Badge variant="outline" className="h-5 rounded-sm px-1.5 text-[10px]">
              {t("dialogs:appUpdate.fallbackBadge")}
            </Badge>
          )}
          <Badge variant="outline" className="h-5 rounded-sm px-1.5 text-[10px]">
            {installKindLabel}
          </Badge>
        </div>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-muted-foreground tabular-nums">
        {info.asset ? (
          <span className="truncate font-mono">{info.asset.filename}</span>
        ) : (
          <span className="truncate">{t("dialogs:appUpdate.descriptionManual")}</span>
        )}
        <div className="flex shrink-0 items-center gap-2">
          {info.asset && <span>{formatBytes(info.asset.size)}</span>}
          {info.publishedAt && (
            <span>
              {t("dialogs:appUpdate.publishedAt", {
                date: formatDateTimeLabel(info.publishedAt),
              })}
            </span>
          )}
        </div>
      </div>
    </div>
  );
}

export function AppUpdateDialog() {
  const { t } = useTranslation(["dialogs", "settings"]);
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  const snapshot = useAppUpdateStore();
  const { dialogOpen, uiState } = snapshot;
  const [copiedCommand, setCopiedCommand] = useState(false);

  const downloadAnim = useAnimatedIcon({ initial: false, hover: true });
  const copyAnim = useAnimatedIcon({ initial: false, hover: true });
  const externalAnim = useAnimatedIcon({ initial: false, hover: true });

  const activeInfo =
    uiState.phase === "idle"
      ? snapshot.availableUpdate
      : uiState.phase === "checking"
        ? uiState.previousInfo
        : uiState.info;

  const dialogTitle = (() => {
    switch (uiState.phase) {
      case "checking":
        return t("dialogs:appUpdate.titleChecking");
      case "upToDate":
        return t("dialogs:appUpdate.titleUpToDate");
      case "downloading":
        return t("dialogs:appUpdate.titleDownloading");
      case "readyToInstall":
        return t("dialogs:appUpdate.titleReady");
      case "installing":
        return t("dialogs:appUpdate.titleInstalling");
      case "error":
        return t("dialogs:appUpdate.titleError");
      default:
        return t("dialogs:appUpdate.titleAvailable");
    }
  })();

  const handleCopyCommand = async (command: string) => {
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(command);
      }
      setCopiedCommand(true);
      toast.add({
        type: "success",
        title: t("dialogs:appUpdate.toasts.commandCopied"),
      });
      setTimeout(() => setCopiedCommand(false), 1800);
    } catch {
      // Fallback toast suppressed if clipboard unavailable.
    }
  };

  const handleOpenRelease = (url: string | null | undefined) => {
    const target = url?.trim() || "https://github.com/JsonLee12138/Tuulik/releases";
    requestExternalLinkAction(target);
  };

  return (
    <Dialog
      open={dialogOpen}
      onOpenChange={(nextOpen) => {
        if (!nextOpen) {
          closeAppUpdateDialog();
        }
      }}
    >
      <DialogContent className="sm:max-w-lg">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2 text-base">
            <SparklesIcon className="size-4 text-primary" aria-hidden="true" />
            <span>{dialogTitle}</span>
          </DialogTitle>
          <DialogDescription className="text-xs">
            {uiState.phase === "upToDate"
              ? t("dialogs:appUpdate.descriptionUpToDate", {
                  version: uiState.info.currentVersion,
                })
              : uiState.phase === "checking"
                ? t("dialogs:appUpdate.checkingStatus")
                : activeInfo && !activeInfo.canSelfUpdate
                  ? t("dialogs:appUpdate.descriptionManual")
                  : t("dialogs:appUpdate.descriptionAvailable")}
          </DialogDescription>
        </DialogHeader>

        <DialogBody className="space-y-4">
          {uiState.phase === "checking" && (
            <div className="flex items-center gap-3 rounded-lg border border-border bg-muted/30 p-4 text-xs text-muted-foreground">
              <RefreshCwIcon className="size-4 animate-spin" aria-hidden="true" />
              <span>{t("dialogs:appUpdate.checkingStatus")}</span>
            </div>
          )}

          {uiState.phase === "error" && (
            <Alert variant="destructive">
              <AlertTriangleIcon className="size-4" aria-hidden="true" />
              <AlertTitle className="text-xs font-semibold">
                {t("dialogs:appUpdate.titleError")}
              </AlertTitle>
              <AlertDescription className="text-xs">
                {uiState.message}
              </AlertDescription>
            </Alert>
          )}

          {activeInfo && uiState.phase !== "upToDate" && uiState.phase !== "checking" && (
            <ReleaseSummaryHeader info={activeInfo} />
          )}

          {uiState.phase === "downloading" && (
            <div className="space-y-2 rounded-lg border border-border bg-background p-3.5">
              <div className="flex items-center justify-between gap-2 text-xs">
                <span className="font-medium text-foreground">
                  {t("dialogs:appUpdate.downloadingStatus")}
                </span>
                <span className="font-mono text-muted-foreground tabular-nums">
                  {formatBytes(uiState.downloadedBytes)} /{" "}
                  {formatBytes(uiState.totalBytes)} ({uiState.percent}%)
                </span>
              </div>
              <Progress value={uiState.percent} />
            </div>
          )}

          {uiState.phase === "readyToInstall" && (
            <div className="flex items-center gap-2.5 rounded-lg border border-emerald-500/30 bg-emerald-500/8 px-3.5 py-2.5 text-xs text-emerald-950 dark:border-emerald-400/30 dark:bg-emerald-400/10 dark:text-emerald-100">
              <CheckIcon size={15} className="shrink-0 text-emerald-600 dark:text-emerald-300" />
              <span>{t("dialogs:appUpdate.readyStatus")}</span>
            </div>
          )}

          {uiState.phase === "installing" && (
            <div className="rounded-lg border border-border bg-muted/30 px-3.5 py-2.5 text-xs text-muted-foreground">
              {t("dialogs:appUpdate.installingStatus")}
            </div>
          )}

          {activeInfo &&
            uiState.phase !== "upToDate" &&
            uiState.phase !== "checking" && (
              <div className="space-y-1.5">
                <p className="text-[11px] font-medium text-muted-foreground">
                  {t("dialogs:appUpdate.changelogTitle")}
                </p>
                <ScrollArea className="h-44 rounded-lg border border-border bg-muted/20 p-3">
                  <ReleaseNotesView
                    notes={activeInfo.notes}
                    emptyLabel={t("dialogs:appUpdate.changelogEmpty")}
                  />
                </ScrollArea>
              </div>
            )}

          {activeInfo &&
            !activeInfo.canSelfUpdate &&
            activeInfo.upgradeCommand.trim().length > 0 &&
            uiState.phase === "available" && (
              <div className="space-y-1.5">
                <p className="text-[11px] font-medium text-muted-foreground">
                  {t("dialogs:appUpdate.upgradeCommandLabel")}
                </p>
                <pre className="overflow-x-auto rounded-lg border border-border bg-muted/40 px-3 py-2 font-mono text-[11px] text-foreground">
                  {activeInfo.upgradeCommand}
                </pre>
              </div>
            )}
        </DialogBody>

        <DialogFooter className="flex-wrap justify-between gap-2">
          {uiState.phase === "available" && (
            <>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                onClick={() => {
                  void skipAvailableUpdateVersionAction(
                    transport,
                    queryClient,
                    uiState.info.latestVersion,
                  ).then(() => {
                    toast.add({
                      type: "info",
                      title: t("dialogs:appUpdate.toasts.skipped", {
                        version: uiState.info.latestVersion,
                      }),
                    });
                  });
                }}
              >
                {t("dialogs:appUpdate.actions.skipVersion")}
              </Button>
              <div className="flex flex-wrap items-center gap-2">
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={closeAppUpdateDialog}
                >
                  {t("dialogs:appUpdate.actions.later")}
                </Button>
                {uiState.info.canSelfUpdate ? (
                  <Button
                    type="button"
                    size="sm"
                    {...downloadAnim.getTriggerProps({
                      onClick: () => {
                        void startAppUpdateDownloadAction(transport);
                      },
                    })}
                  >
                    <DownloadIcon {...downloadAnim.iconProps} size={14} />
                    <span>{t("dialogs:appUpdate.actions.downloadAndUpdate")}</span>
                  </Button>
                ) : (
                  <>
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      {...externalAnim.getTriggerProps({
                        onClick: () => handleOpenRelease(uiState.info.releaseUrl),
                      })}
                    >
                      <ExternalLinkIcon {...externalAnim.iconProps} size={14} />
                      <span>{t("dialogs:appUpdate.actions.openRelease")}</span>
                    </Button>
                    {uiState.info.upgradeCommand.trim().length > 0 && (
                      <Button
                        type="button"
                        size="sm"
                        {...copyAnim.getTriggerProps({
                          onClick: () =>
                            void handleCopyCommand(uiState.info.upgradeCommand),
                        })}
                      >
                        {copiedCommand ? (
                          <CheckIcon size={14} />
                        ) : (
                          <CopyIcon {...copyAnim.iconProps} size={14} />
                        )}
                        <span>
                          {copiedCommand
                            ? t("dialogs:appUpdate.actions.copiedCommand")
                            : t("dialogs:appUpdate.actions.copyCommand")}
                        </span>
                      </Button>
                    )}
                  </>
                )}
              </div>
            </>
          )}

          {uiState.phase === "downloading" && (
            <div className="ml-auto flex items-center gap-2">
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => void cancelAppUpdateDownloadAction(transport)}
              >
                {t("dialogs:appUpdate.actions.cancelDownload")}
              </Button>
              <Button type="button" size="sm" onClick={closeAppUpdateDialog}>
                {t("dialogs:appUpdate.actions.continueInBackground")}
              </Button>
            </div>
          )}

          {uiState.phase === "readyToInstall" && (
            <div className="ml-auto flex items-center gap-2">
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={closeAppUpdateDialog}
              >
                {t("dialogs:appUpdate.actions.later")}
              </Button>
              <Button
                type="button"
                size="sm"
                onClick={() => void applyReadyAppUpdateAction(transport)}
              >
                {t("dialogs:appUpdate.actions.restartAndInstall")}
              </Button>
            </div>
          )}

          {uiState.phase === "installing" && (
            <Button
              type="button"
              size="sm"
              loading
              className="ml-auto"
              loadingText={t("dialogs:appUpdate.actions.restartAndInstall")}
            >
              {t("dialogs:appUpdate.actions.restartAndInstall")}
            </Button>
          )}

          {uiState.phase === "error" && (
            <div className="ml-auto flex items-center gap-2">
              <Button
                type="button"
                variant="outline"
                size="sm"
                {...externalAnim.getTriggerProps({
                  onClick: () => handleOpenRelease(uiState.info?.releaseUrl),
                })}
              >
                <ExternalLinkIcon {...externalAnim.iconProps} size={14} />
                <span>{t("dialogs:appUpdate.actions.openRelease")}</span>
              </Button>
              <Button
                type="button"
                size="sm"
                onClick={() => {
                  if (uiState.retryAction === "download") {
                    void startAppUpdateDownloadAction(transport);
                  } else if (uiState.retryAction === "apply") {
                    void applyReadyAppUpdateAction(transport);
                  } else {
                    void checkForAppUpdatesAction(transport, queryClient, {
                      openDialog: true,
                    });
                  }
                }}
              >
                {t("dialogs:appUpdate.actions.retry")}
              </Button>
            </div>
          )}

          {(uiState.phase === "idle" ||
            uiState.phase === "checking" ||
            uiState.phase === "upToDate") && (
            <div className="ml-auto flex items-center gap-2">
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={closeAppUpdateDialog}
              >
                {t("dialogs:appUpdate.actions.close")}
              </Button>
              <Button
                type="button"
                size="sm"
                loading={uiState.phase === "checking"}
                onClick={() => {
                  void checkForAppUpdatesAction(transport, queryClient, {
                    openDialog: true,
                  });
                }}
              >
                <RefreshCwIcon
                  className="size-3.5"
                  data-icon="inline-start"
                  aria-hidden="true"
                />
                <span>{t("dialogs:appUpdate.actions.checkAgain")}</span>
              </Button>
            </div>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export function GlobalAppUpdateDialogHost() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  useEffect(() => {
    return bindAppUpdateDesktopEvents(transport, queryClient);
  }, [transport, queryClient]);

  return <AppUpdateDialog />;
}
