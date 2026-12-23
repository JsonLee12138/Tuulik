import { useSyncExternalStore } from "react";
import {
  queryOptions,
  useMutation,
  useQuery,
  useQueryClient,
  type QueryClient,
} from "@tanstack/react-query";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { toast } from "@/components/ui/toast";
import { i18n } from "@/lib/i18n";
import { isString } from "@/lib/utils";
import {
  isTauriRuntime,
  type AppUpdateApplyDto,
  type AppUpdateCheckDto,
  type AppUpdateProgressEventDto,
  type CheckForUpdatesInput,
  type SaveUpdateSettingsInput,
  type TuulikTransport,
  type UpdateSettingsDto,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import { sanitizeCredentialError } from "./credentials";
import { tuulikQueryKeys } from "./workbench";

const EVENT_UPDATE_AVAILABLE = "tuulik://update-available";
const EVENT_UPDATE_PROGRESS = "tuulik://update-progress";
const EVENT_OPEN_UPDATE_DIALOG = "tuulik://open-update-dialog";

type AppUpdateUiState =
  | { phase: "idle" }
  | { phase: "checking"; previousInfo: AppUpdateCheckDto | null }
  | { phase: "upToDate"; info: AppUpdateCheckDto }
  | { phase: "available"; info: AppUpdateCheckDto }
  | {
      phase: "downloading";
      info: AppUpdateCheckDto;
      downloadedBytes: number;
      totalBytes: number;
      percent: number;
    }
  | { phase: "readyToInstall"; info: AppUpdateCheckDto }
  | { phase: "installing"; info: AppUpdateCheckDto }
  | {
      phase: "error";
      message: string;
      info: AppUpdateCheckDto | null;
      retryAction: "check" | "download" | "apply";
    };

export interface AppUpdateStoreSnapshot {
  dialogOpen: boolean;
  uiState: AppUpdateUiState;
  availableUpdate: AppUpdateCheckDto | null;
  applyOutcome: AppUpdateApplyDto | null;
}

const DEFAULT_SNAPSHOT: AppUpdateStoreSnapshot = {
  dialogOpen: false,
  uiState: { phase: "idle" },
  availableUpdate: null,
  applyOutcome: null,
};

let currentSnapshot: AppUpdateStoreSnapshot = DEFAULT_SNAPSHOT;
const storeListeners = new Set<() => void>();

let activeUpdateToastId: string | null = null;
let activeUpdateToastPhase: "available" | "readyToInstall" | null = null;
let dismissedToastVersion: string | null = null;
let closingToastProgrammatically = false;

function closePersistentUpdateToast(): void {
  if (!activeUpdateToastId) {
    return;
  }

  const toastId = activeUpdateToastId;
  activeUpdateToastId = null;
  activeUpdateToastPhase = null;
  closingToastProgrammatically = true;

  try {
    toast.close(toastId);
  } finally {
    closingToastProgrammatically = false;
  }
}

function showPersistentUpdateToast(
  info: AppUpdateCheckDto,
  phase: "available" | "readyToInstall",
): void {
  if (
    !info.updateAvailable ||
    info.skippedByUser ||
    currentSnapshot.dialogOpen ||
    dismissedToastVersion === info.latestVersion
  ) {
    return;
  }

  const id = `app-update-available-${info.latestVersion}`;

  if (activeUpdateToastId === id && activeUpdateToastPhase === phase) {
    return;
  }

  if (activeUpdateToastId) {
    closePersistentUpdateToast();
  }

  const description =
    phase === "readyToInstall"
      ? i18n.t("dialogs:appUpdate.toasts.readyDescription")
      : i18n.t("dialogs:appUpdate.toasts.availableDescription", {
          currentVersion: info.currentVersion,
        });

  activeUpdateToastId = id;
  activeUpdateToastPhase = phase;
  toast.add({
    id,
    type: "info",
    timeout: 0,
    title: i18n.t("dialogs:appUpdate.toasts.availableTitle", { version: info.latestVersion }),
    description,
    actionProps: {
      children: i18n.t("dialogs:appUpdate.toasts.updateAction"),
      onClick: () => {
        closePersistentUpdateToast();
        openAppUpdateDialog();
      },
    },
    onClose: () => {
      if (!closingToastProgrammatically) {
        dismissedToastVersion = info.latestVersion;
      }

      if (activeUpdateToastId === id) {
        activeUpdateToastId = null;
        activeUpdateToastPhase = null;
      }
    },
  });
}

function setStoreSnapshot(updater: (prev: AppUpdateStoreSnapshot) => AppUpdateStoreSnapshot): void {
  currentSnapshot = updater(currentSnapshot);

  for (const listener of Array.from(storeListeners)) {
    listener();
  }
}

export function resetAppUpdateStoreForTests(): void {
  closePersistentUpdateToast();
  dismissedToastVersion = null;
  currentSnapshot = DEFAULT_SNAPSHOT;

  for (const listener of Array.from(storeListeners)) {
    listener();
  }
}

function subscribeStore(listener: () => void): () => void {
  storeListeners.add(listener);

  return () => {
    storeListeners.delete(listener);
  };
}

function getStoreSnapshot(): AppUpdateStoreSnapshot {
  return currentSnapshot;
}

export function useAppUpdateStore(): AppUpdateStoreSnapshot {
  return useSyncExternalStore(subscribeStore, getStoreSnapshot, getStoreSnapshot);
}

export function openAppUpdateDialog(): void {
  closePersistentUpdateToast();
  setStoreSnapshot((prev) => ({
    ...prev,
    dialogOpen: true,
  }));
}

export function closeAppUpdateDialog(): void {
  setStoreSnapshot((prev) => ({
    ...prev,
    dialogOpen: false,
  }));
}

export function applyUpdateProgressEvent(event: AppUpdateProgressEventDto): void {
  setStoreSnapshot((prev) => {
    const info =
      prev.uiState.phase === "idle" || prev.uiState.phase === "checking"
        ? prev.availableUpdate
        : prev.uiState.info;

    if (!info) {
      return prev;
    }

    if (event.phase === "ready") {
      return {
        ...prev,
        uiState: { phase: "readyToInstall", info },
      };
    }

    if (event.phase === "cancelled") {
      return {
        ...prev,
        uiState: { phase: "available", info },
      };
    }

    if (event.phase === "failed") {
      return {
        ...prev,
        uiState: {
          phase: "error",
          message: event.message ?? i18n.t("dialogs:appUpdate.errors.downloadFailed"),
          info,
          retryAction: "download",
        },
      };
    }

    return {
      ...prev,
      uiState: {
        phase: "downloading",
        info,
        downloadedBytes: event.downloadedBytes,
        totalBytes: event.totalBytes > 0 ? event.totalBytes : (info.asset?.size ?? 0),
        percent: event.percent,
      },
    };
  });
}

export function applyAvailableUpdateEvent(dto: AppUpdateCheckDto): void {
  let toastPhase: "available" | "readyToInstall" | null = null;

  setStoreSnapshot((prev) => {
    if (!dto.updateAvailable || dto.skippedByUser) {
      return prev;
    }

    if (
      prev.uiState.phase === "downloading" ||
      prev.uiState.phase === "readyToInstall" ||
      prev.uiState.phase === "installing"
    ) {
      return { ...prev, availableUpdate: dto };
    }

    toastPhase = "available";

    return {
      ...prev,
      availableUpdate: dto,
      uiState: { phase: "available", info: dto },
    };
  });

  if (toastPhase) {
    showPersistentUpdateToast(dto, toastPhase);
  }
}

export async function checkForAppUpdatesAction(
  transport: TuulikTransport,
  queryClient?: QueryClient,
  options: CheckForUpdatesInput & { openDialog?: boolean } = {},
): Promise<AppUpdateCheckDto | null> {
  if (!transport.checkForUpdates) {
    return null;
  }

  const previousInfo =
    currentSnapshot.uiState.phase === "idle" || currentSnapshot.uiState.phase === "checking"
      ? currentSnapshot.availableUpdate
      : currentSnapshot.uiState.info;

  setStoreSnapshot((prev) => ({
    ...prev,
    dialogOpen: options.openDialog ? true : prev.dialogOpen,
    uiState: { phase: "checking", previousInfo },
  }));

  try {
    const lang = options.lang ?? (i18n.resolvedLanguage || i18n.language || "en");

    const dto = await transport.checkForUpdates({
      includeBeta: options.includeBeta,
      lang,
    });

    if (queryClient) {
      await queryClient.invalidateQueries({
        queryKey: tuulikQueryKeys.updateSettings(),
      });
    }

    setStoreSnapshot((prev) => ({
      ...prev,
      availableUpdate: dto.updateAvailable && !dto.skippedByUser ? dto : null,
      uiState: dto.updateAvailable
        ? { phase: "available", info: dto }
        : { phase: "upToDate", info: dto },
    }));

    return dto;
  } catch (error) {
    const message = sanitizeCredentialError(
      error,
      undefined,
      i18n.t("dialogs:appUpdate.errors.checkFailed"),
    );

    setStoreSnapshot((prev) => ({
      ...prev,
      uiState: {
        phase: "error",
        message,
        info: previousInfo,
        retryAction: "check",
      },
    }));

    return null;
  }
}

export async function startAppUpdateDownloadAction(transport: TuulikTransport): Promise<void> {
  if (!transport.downloadAppUpdate) {
    return;
  }

  const info =
    currentSnapshot.uiState.phase === "idle" || currentSnapshot.uiState.phase === "checking"
      ? currentSnapshot.availableUpdate
      : currentSnapshot.uiState.info;

  if (!info) {
    return;
  }

  closePersistentUpdateToast();
  setStoreSnapshot((prev) => ({
    ...prev,
    uiState: {
      phase: "downloading",
      info,
      downloadedBytes: 0,
      totalBytes: info.asset?.size ?? 0,
      percent: 0,
    },
  }));

  try {
    await transport.downloadAppUpdate();
    setStoreSnapshot((prev) => {
      if (
        prev.uiState.phase === "available" &&
        prev.uiState.info.latestVersion === info.latestVersion
      ) {
        return prev;
      }

      return {
        ...prev,
        uiState: { phase: "readyToInstall", info },
      };
    });
  } catch (error) {
    const rawMsg = error instanceof Error ? error.message : isString(error) ? error : "";

    if (rawMsg.toLowerCase().includes("cancel")) {
      setStoreSnapshot((prev) => ({
        ...prev,
        uiState: { phase: "available", info },
      }));

      return;
    }

    setStoreSnapshot((prev) => ({
      ...prev,
      uiState: {
        phase: "error",
        message: sanitizeCredentialError(
          error,
          undefined,
          i18n.t("dialogs:appUpdate.errors.downloadFailed"),
        ),
        info,
        retryAction: "download",
      },
    }));
  }
}

export async function cancelAppUpdateDownloadAction(transport: TuulikTransport): Promise<void> {
  if (transport.cancelAppUpdateDownload) {
    await transport.cancelAppUpdateDownload();
  }

  setStoreSnapshot((prev) => {
    const info = prev.uiState.phase === "downloading" ? prev.uiState.info : prev.availableUpdate;

    if (!info) {
      return { ...prev, uiState: { phase: "idle" } };
    }

    return {
      ...prev,
      uiState: { phase: "available", info },
    };
  });
}

export async function applyReadyAppUpdateAction(
  transport: TuulikTransport,
): Promise<AppUpdateApplyDto | null> {
  if (!transport.applyAppUpdate) {
    return null;
  }

  const info =
    currentSnapshot.uiState.phase === "readyToInstall" || currentSnapshot.uiState.phase === "error"
      ? currentSnapshot.uiState.info
      : currentSnapshot.availableUpdate;

  if (!info) {
    return null;
  }

  setStoreSnapshot((prev) => ({
    ...prev,
    uiState: { phase: "installing", info },
  }));

  try {
    const outcome = await transport.applyAppUpdate();
    setStoreSnapshot((prev) => ({
      ...prev,
      applyOutcome: outcome,
      uiState:
        outcome.kind === "manualActionRequired"
          ? { phase: "available", info }
          : { phase: "installing", info },
    }));

    return outcome;
  } catch (error) {
    setStoreSnapshot((prev) => ({
      ...prev,
      uiState: {
        phase: "error",
        message: sanitizeCredentialError(
          error,
          undefined,
          i18n.t("dialogs:appUpdate.errors.applyFailed"),
        ),
        info,
        retryAction: "apply",
      },
    }));

    return null;
  }
}

export async function skipAvailableUpdateVersionAction(
  transport: TuulikTransport,
  queryClient: QueryClient,
  version: string,
): Promise<void> {
  if (!transport.skipUpdateVersion) {
    return;
  }

  const updated = await transport.skipUpdateVersion(version);
  closePersistentUpdateToast();
  queryClient.setQueryData<UpdateSettingsDto>(tuulikQueryKeys.updateSettings(), updated);
  setStoreSnapshot((prev) => ({
    ...prev,
    dialogOpen: false,
    availableUpdate: null,
    uiState: { phase: "idle" },
  }));
}

export function bindAppUpdateDesktopEvents(
  transport: TuulikTransport,
  queryClient: QueryClient,
): () => void {
  let cancelled = false;
  const unlisteners: UnlistenFn[] = [];

  if (transport.consumePendingUpdateEvent) {
    void transport
      .consumePendingUpdateEvent()
      .then((wake) => {
        if (cancelled) {
          return;
        }

        if (wake.availableUpdate && !wake.availableUpdate.skippedByUser) {
          if (
            wake.downloadedVersion &&
            wake.downloadedVersion === wake.availableUpdate.latestVersion
          ) {
            setStoreSnapshot((prev) => ({
              ...prev,
              availableUpdate: wake.availableUpdate,
              uiState: {
                phase: "readyToInstall",
                info: wake.availableUpdate!,
              },
              dialogOpen: wake.openDialog ? true : prev.dialogOpen,
            }));

            if (wake.openDialog) {
              closePersistentUpdateToast();
            } else {
              showPersistentUpdateToast(wake.availableUpdate, "readyToInstall");
            }
          } else {
            applyAvailableUpdateEvent(wake.availableUpdate);

            if (wake.openDialog) {
              openAppUpdateDialog();
            }
          }
        } else if (wake.openDialog) {
          void checkForAppUpdatesAction(transport, queryClient, {
            openDialog: true,
          });
        }
      })
      .catch(() => {
        // Ignore initial wake errors on unsupported/mock paths.
      });
  }

  if (isTauriRuntime()) {
    void Promise.all([
      listen<AppUpdateCheckDto>(EVENT_UPDATE_AVAILABLE, (event) => {
        applyAvailableUpdateEvent(event.payload);
      }),
      listen<AppUpdateProgressEventDto>(EVENT_UPDATE_PROGRESS, (event) => {
        applyUpdateProgressEvent(event.payload);
      }),
      listen<void>(EVENT_OPEN_UPDATE_DIALOG, () => {
        if (currentSnapshot.availableUpdate) {
          openAppUpdateDialog();
        } else {
          void checkForAppUpdatesAction(transport, queryClient, {
            openDialog: true,
          });
        }
      }),
    ])
      .then((fns) => {
        if (cancelled) {
          for (const fn of fns) {
            fn();
          }

          return;
        }

        unlisteners.push(...fns);
      })
      .catch(() => {
        // Ignore Tauri listener setup errors outside desktop WebView.
      });
  }

  return () => {
    cancelled = true;

    for (const unlisten of unlisteners) {
      unlisten();
    }
  };
}

function updateSettingsQueryOptions(transport: TuulikTransport) {
  return queryOptions<UpdateSettingsDto, Error>({
    queryKey: tuulikQueryKeys.updateSettings(),
    queryFn: () => {
      if (!transport.getUpdateSettings) {
        return Promise.resolve({
          autoCheck: true,
          includeBeta: false,
          skippedVersion: null,
          lastCheckedAtSecs: null,
          clientId: "mock",
        });
      }

      return transport.getUpdateSettings();
    },
    staleTime: 30_000,
  });
}

export function useUpdateSettings() {
  const transport = useTuulikTransport();

  return useQuery(updateSettingsQueryOptions(transport));
}

export function useSaveUpdateSettings() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<UpdateSettingsDto, Error, SaveUpdateSettingsInput>({
    mutationFn: async (input) => {
      if (!transport.saveUpdateSettings) {
        throw new Error("saveUpdateSettings is not available");
      }

      return transport.saveUpdateSettings(input);
    },
    onSuccess: (updated) => {
      queryClient.setQueryData<UpdateSettingsDto>(tuulikQueryKeys.updateSettings(), updated);
    },
  });
}
