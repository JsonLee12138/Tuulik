import { useEffect, useRef } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { useOptionalRouter } from "@/hooks/use-optional-router";
import { toast } from "@/components/ui/toast";
import { formatDaemonNotificationDescription, getProviderLabel } from "@/lib/format";
import { getQuickReplyToastContent } from "@/lib/quick-reply-copy";
import { i18n } from "@/lib/i18n";
import { invalidateApprovalRelatedQueries } from "@/services/queries/cleanup";
import { tuulikQueryKeys } from "@/services/queries/workbench";
import {
  isTauriRuntime,
  type AccountSummary,
  type ApprovalReviewWakePayload,
  type DaemonEventPayload,
  type FolderSyncPhase,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";

const DAEMON_EVENT_NAME = "tuulik://daemon-event";
const APPROVALS_RESOLVED_EVENT_NAME = "tuulik://approvals-resolved";
const ASSISTANT_STREAM_EVENT_NAME = "tuulik://assistant-stream";
const DAEMON_EVENT_THROTTLE_MS = 250;

export type AssistantStreamListener = (
  payload: import("@/services/transport").AssistantStreamEventPayload,
) => void;

const assistantStreamListeners = new Set<AssistantStreamListener>();
let assistantUnlistenPromise: Promise<UnlistenFn> | null = null;

/**
 * Subscribe to real-time Orca assistant stream events (`tuulik://assistant-stream`).
 */
export function subscribeAssistantStream(listener: AssistantStreamListener): () => void {
  assistantStreamListeners.add(listener);

  if (isTauriRuntime() && assistantUnlistenPromise === null) {
    assistantUnlistenPromise = listen<import("@/services/transport").AssistantStreamEventPayload>(
      ASSISTANT_STREAM_EVENT_NAME,
      (event) => {
        for (const cb of Array.from(assistantStreamListeners)) {
          cb(event.payload);
        }
      },
    );
  }

  return () => {
    assistantStreamListeners.delete(listener);
  };
}

export type DaemonEventListener = (
  eventName: string,
  handler: (event: { payload: DaemonEventPayload }) => void,
) => Promise<UnlistenFn>;

export interface FolderSyncEventNotification {
  accountId: string;
  folderRole: string;
  phase: FolderSyncPhase;
  error: string | null;
}

export type FolderSyncSettledListener = (event: FolderSyncEventNotification) => void;

const folderSyncListeners = new Set<FolderSyncSettledListener>();

/**
 * Subscribe to folder-level sync lifecycle events (`started`, `completed` after
 * active query invalidations finish, or `failed`) bridged from the singleton
 * daemon listener without opening duplicate Tauri event channels.
 */
export function subscribeFolderSyncSettled(listener: FolderSyncSettledListener): () => void {
  folderSyncListeners.add(listener);

  return () => {
    folderSyncListeners.delete(listener);
  };
}

function notifyFolderSyncListeners(event: FolderSyncEventNotification): void {
  for (const listener of Array.from(folderSyncListeners)) {
    listener(event);
  }
}

export type ApprovalReviewRequestedListener = (wake: ApprovalReviewWakePayload) => void;

const approvalReviewListeners = new Set<ApprovalReviewRequestedListener>();
let pendingApprovalReviewWake: ApprovalReviewWakePayload | null = null;
const openApprovalDialogListeners = new Set<() => void>();

/**
 * Subscribe to `approvalReviewRequested` wakes bridged from the desktop/daemon
 * event bus so the global confirmation modal opens immediately on any route.
 */
export function subscribeApprovalReviewRequested(
  listener: ApprovalReviewRequestedListener,
): () => void {
  approvalReviewListeners.add(listener);

  return () => {
    approvalReviewListeners.delete(listener);
  };
}

/**
 * Subscribe to imperative open requests for the global approval modal (e.g.
 * clicking the conditional pending-approval indicator in the StatusBar).
 */
export function subscribeOpenApprovalDialog(listener: () => void): () => void {
  openApprovalDialogListeners.add(listener);

  return () => {
    openApprovalDialogListeners.delete(listener);
  };
}

/**
 * Open the global approval confirmation modal from anywhere in the app.
 */
export function requestOpenApprovalDialog(): void {
  for (const listener of Array.from(openApprovalDialogListeners)) {
    listener();
  }
}

/**
 * Consume a pending approval review wake latched while the workbench route was
 * unmounted (for instance while the user was viewing `/settings`).
 */
export function consumePendingApprovalReviewWake(): ApprovalReviewWakePayload | null {
  const wake = pendingApprovalReviewWake;
  pendingApprovalReviewWake = null;

  return wake;
}

function notifyApprovalReviewListeners(wake: ApprovalReviewWakePayload): void {
  for (const listener of Array.from(approvalReviewListeners)) {
    listener(wake);
  }
}

interface OAuthUrlReadyEvent {
  sessionId: string;
  providerId: string;
  authUrl: string;
}

export type OAuthUrlReadyListener = (event: OAuthUrlReadyEvent) => void;

const oauthUrlReadyListeners = new Set<OAuthUrlReadyListener>();

export function subscribeOAuthUrlReady(listener: OAuthUrlReadyListener): () => void {
  oauthUrlReadyListeners.add(listener);

  return () => {
    oauthUrlReadyListeners.delete(listener);
  };
}

function notifyOAuthUrlReadyListeners(event: OAuthUrlReadyEvent): void {
  for (const listener of Array.from(oauthUrlReadyListeners)) {
    listener(event);
  }
}

export interface ReauthorizeAccountRequestPayload {
  accountId: string;
  reason?: string | null;
}

export type ReauthorizeAccountListener = (req: ReauthorizeAccountRequestPayload) => void;

const reauthorizeListeners = new Set<ReauthorizeAccountListener>();
let pendingReauthorizeRequest: ReauthorizeAccountRequestPayload | null = null;

export function subscribeReauthorizeAccountRequested(
  listener: ReauthorizeAccountListener,
): () => void {
  reauthorizeListeners.add(listener);

  return () => {
    reauthorizeListeners.delete(listener);
  };
}

export function consumePendingReauthorizeRequest(): ReauthorizeAccountRequestPayload | null {
  const next = pendingReauthorizeRequest;
  pendingReauthorizeRequest = null;

  return next;
}

export interface BatchTriageProgressEvent {
  jobId: string;
  processed: number;
  total: number;
  succeeded: number;
  failed: number;
  done: boolean;
  cancelled: boolean;
  error: string | null;
}

export type BatchTriageProgressListener = (event: BatchTriageProgressEvent) => void;

const batchTriageListeners = new Set<BatchTriageProgressListener>();
let activeBatchTriageSnapshot: BatchTriageProgressEvent | null = null;
const handledBatchTriageTerminalJobs = new Set<string>();

export function getBatchTriageProgressSnapshot(): BatchTriageProgressEvent | null {
  return activeBatchTriageSnapshot ? { ...activeBatchTriageSnapshot } : null;
}

export function setBatchTriageProgressSnapshot(event: BatchTriageProgressEvent | null): void {
  if (!event || event.done) {
    activeBatchTriageSnapshot = null;
  } else {
    activeBatchTriageSnapshot = { ...event };
  }
}

export function claimBatchTriageTerminalToast(jobId: string): boolean {
  if (!jobId) {
    return true;
  }

  if (handledBatchTriageTerminalJobs.has(jobId)) {
    return false;
  }

  handledBatchTriageTerminalJobs.add(jobId);

  if (handledBatchTriageTerminalJobs.size > 32) {
    const first = handledBatchTriageTerminalJobs.values().next().value;

    if (first) {
      handledBatchTriageTerminalJobs.delete(first);
    }
  }

  return true;
}

export function resetBatchTriageStoreForTests(): void {
  activeBatchTriageSnapshot = null;
  handledBatchTriageTerminalJobs.clear();
}

export function subscribeBatchTriageProgress(listener: BatchTriageProgressListener): () => void {
  batchTriageListeners.add(listener);

  return () => {
    batchTriageListeners.delete(listener);
  };
}

function notifyBatchTriageListeners(event: BatchTriageProgressEvent): void {
  setBatchTriageProgressSnapshot(event);

  for (const listener of Array.from(batchTriageListeners)) {
    listener(event);
  }
}

export interface LayaDownloadProgressEvent {
  stage: string;
  downloadedBytes: number;
  totalBytes: number | null;
  percent: number;
  done: boolean;
  error: string | null;
}

export type LayaDownloadProgressListener = (event: LayaDownloadProgressEvent) => void;

const layaDownloadListeners = new Set<LayaDownloadProgressListener>();

export function subscribeLayaDownloadProgress(listener: LayaDownloadProgressListener): () => void {
  layaDownloadListeners.add(listener);

  return () => {
    layaDownloadListeners.delete(listener);
  };
}

function notifyLayaDownloadListeners(event: LayaDownloadProgressEvent): void {
  for (const listener of Array.from(layaDownloadListeners)) {
    listener(event);
  }
}

export interface LocalLlmDownloadProgressEvent {
  tier: string;
  stage: string;
  downloadedBytes: number;
  totalBytes: number | null;
  percent: number;
  done: boolean;
  error: string | null;
}

export type LocalLlmDownloadProgressListener = (event: LocalLlmDownloadProgressEvent) => void;

const localLlmDownloadListeners = new Set<LocalLlmDownloadProgressListener>();

export function subscribeLocalLlmDownloadProgress(
  listener: LocalLlmDownloadProgressListener,
): () => void {
  localLlmDownloadListeners.add(listener);

  return () => {
    localLlmDownloadListeners.delete(listener);
  };
}

function notifyLocalLlmDownloadListeners(event: LocalLlmDownloadProgressEvent): void {
  for (const listener of Array.from(localLlmDownloadListeners)) {
    listener(event);
  }
}

export function requestReauthorizeAccount(accountId: string, reason?: string | null): void {
  const payload: ReauthorizeAccountRequestPayload = { accountId, reason };

  if (reauthorizeListeners.size > 0) {
    for (const listener of Array.from(reauthorizeListeners)) {
      listener(payload);
    }
  } else {
    pendingReauthorizeRequest = payload;
  }
}

interface PendingInvalidations {
  all: boolean;
  accounts: boolean;
  categories: boolean;
  folderCounts: boolean;
  folderSyncStates: boolean;
  daemonStatus: boolean;
  messages: boolean;
}

const EMPTY_PENDING: PendingInvalidations = {
  all: false,
  accounts: false,
  categories: false,
  folderCounts: false,
  folderSyncStates: false,
  daemonStatus: false,
  messages: false,
};

type ApprovalsResolvedListener = (eventName: string, handler: () => void) => Promise<UnlistenFn>;

export interface UseDaemonEventsOptions {
  enabled?: boolean;
  throttleMs?: number;
  listenFn?: DaemonEventListener;
  approvalsResolvedListenFn?: ApprovalsResolvedListener;
}

/**
 * Globally subscribes to `tuulik://daemon-event` from `tuulik-app` and
 * invalidates affected TanStack Query caches on a 250ms throttle window,
 * keeping `/`, `/settings`, and unified inbox counts fresh in real time.
 */
export function useDaemonEvents(options: UseDaemonEventsOptions = {}): void {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  const maybeRouter = useOptionalRouter();
  const routerRef = useRef(maybeRouter);

  useEffect(() => {
    routerRef.current = maybeRouter;
  }, [maybeRouter]);
  const hasMockSubscriber = transport.subscribeDaemonEvents !== undefined;

  const enabled =
    options.enabled ?? (transport.mode === "tauri" || isTauriRuntime() || hasMockSubscriber);

  const throttleMs = options.throttleMs ?? DAEMON_EVENT_THROTTLE_MS;
  const customListenFn = options.listenFn;
  const customApprovalsResolvedListenFn = options.approvalsResolvedListenFn;

  const pendingRef = useRef<PendingInvalidations>({ ...EMPTY_PENDING });
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    if (!enabled) {
      return;
    }

    let disposed = false;
    let unlisten: UnlistenFn | null = null;
    let unlistenApprovalsResolved: UnlistenFn | null = null;

    if (transport.getBatchTriageStatus) {
      void transport
        .getBatchTriageStatus()
        .then((status) => {
          if (disposed) {
            return;
          }

          if (status.running && status.jobId) {
            notifyBatchTriageListeners({
              jobId: status.jobId,
              processed: status.processed,
              total: status.total,
              succeeded: status.succeeded,
              failed: status.failed,
              done: false,
              cancelled: false,
              error: null,
            });
          } else {
            setBatchTriageProgressSnapshot(null);
          }
        })
        .catch(() => {});
    }

    const listenFn: DaemonEventListener =
      customListenFn ??
      (transport.mode === "tauri" || isTauriRuntime()
        ? listen
        : async (_eventName, handler) => {
            if (!transport.subscribeDaemonEvents) {
              return () => {};
            }

            return await transport.subscribeDaemonEvents(handler);
          });

    const flushInvalidations = () => {
      timerRef.current = null;
      const pending = pendingRef.current;
      pendingRef.current = { ...EMPTY_PENDING };

      if (pending.all) {
        void queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.all });

        return;
      }

      const tasks: Promise<void>[] = [];

      if (pending.accounts) {
        tasks.push(queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.accounts() }));
      }

      if (pending.categories) {
        tasks.push(queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.categories() }));
      }

      if (pending.folderCounts) {
        tasks.push(
          queryClient.invalidateQueries({
            queryKey: tuulikQueryKeys.folderCountsAll(),
          }),
        );
      }

      if (pending.folderSyncStates) {
        tasks.push(
          queryClient.invalidateQueries({
            queryKey: tuulikQueryKeys.folderSyncStatesAll(),
          }),
        );
      }

      if (pending.daemonStatus) {
        tasks.push(
          queryClient.invalidateQueries({
            queryKey: tuulikQueryKeys.daemonStatus(),
          }),
        );
      }

      if (pending.messages) {
        tasks.push(queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.messages() }));
      }

      if (tasks.length > 0) {
        void Promise.all(tasks);
      }
    };

    const scheduleFlush = () => {
      if (timerRef.current !== null) {
        return;
      }

      timerRef.current = setTimeout(flushInvalidations, throttleMs);
    };

    const handlePayload = (payload: DaemonEventPayload) => {
      switch (payload.event) {
        case "mailArrived":
          pendingRef.current.accounts = true;
          pendingRef.current.categories = true;
          pendingRef.current.folderCounts = true;
          pendingRef.current.daemonStatus = true;
          pendingRef.current.messages = true;

          if (payload.folder.trim().toUpperCase() !== "INBOX") {
            pendingRef.current.folderSyncStates = true;
          }

          break;
        case "accountStateChanged":
          queryClient.setQueryData<AccountSummary[]>(tuulikQueryKeys.accounts(), (previous) => {
            if (!previous) {
              return previous;
            }

            let changed = false;

            const next = previous.map((account) => {
              if (account.id !== payload.accountId) {
                return account;
              }

              changed = true;

              return {
                ...account,
                syncStatus: payload.syncStatus,
                lastSyncAt: payload.lastSyncAt ?? account.lastSyncAt,
                lastError: payload.lastError,
              };
            });

            return changed ? next : previous;
          });
          pendingRef.current.accounts = true;
          pendingRef.current.daemonStatus = true;

          if (payload.syncStatus !== "syncing") {
            pendingRef.current.folderSyncStates = true;
          }

          break;
        case "authExpired": {
          const cachedAccounts = queryClient.getQueryData<AccountSummary[]>(
            tuulikQueryKeys.accounts(),
          );

          const matchedAccount = cachedAccounts?.find((acc) => acc.id === payload.accountId);
          const providerId = payload.providerId ?? matchedAccount?.providerId;

          const emailLabel = providerId
            ? `${payload.email} (${getProviderLabel(providerId)})`
            : payload.email;

          queryClient.setQueryData<AccountSummary[]>(tuulikQueryKeys.accounts(), (previous) => {
            if (!previous) {
              return previous;
            }

            let changed = false;

            const next = previous.map((account) => {
              if (account.id !== payload.accountId) {
                return account;
              }

              changed = true;

              return {
                ...account,
                syncStatus: "authExpired" as const,
                lastError: payload.reason,
              };
            });

            return changed ? next : previous;
          });
          pendingRef.current.accounts = true;
          pendingRef.current.daemonStatus = true;
          toast.add({
            id: `auth-expired-${payload.accountId}`,
            type: "error",
            timeout: 12_000,
            title: i18n.t("dialogs:reauthorize.toastTitle", {
              email: emailLabel,
            }),
            description: formatDaemonNotificationDescription("error", payload.reason),
            actionProps: {
              children: i18n.t("dialogs:reauthorize.toastAction"),
              onClick: () => {
                requestReauthorizeAccount(payload.accountId, payload.reason);
              },
            },
          });
          break;
        }

        case "resyncRequired":
          pendingRef.current.all = true;
          break;
        case "quickReplyResult":
          pendingRef.current.messages = true;
          pendingRef.current.folderCounts = true;
          toast.add({
            id: `quick-reply-${payload.replyId}`,
            ...getQuickReplyToastContent({
              status: payload.status,
              recipientEmail: payload.recipientEmail,
              errorMessage: payload.errorMessage,
            }),
          });
          break;
        case "notificationToast": {
          const toastType = normalizeDaemonToastType(payload.kind);
          toast.add({
            type: toastType,
            title: payload.title,
            description: formatDaemonNotificationDescription(toastType, payload.description),
          });

          return;
        }

        case "approvalReviewRequested": {
          const wake: ApprovalReviewWakePayload = {
            trigger: payload.trigger,
            proposalIds: payload.proposalIds,
            pendingCount: payload.pendingCount,
            urgent: payload.urgent,
          };

          void Promise.all([
            queryClient.invalidateQueries({
              queryKey: tuulikQueryKeys.pendingApprovals(),
            }),
            queryClient.invalidateQueries({
              queryKey: tuulikQueryKeys.daemonStatus(),
            }),
          ]);
          void transport.consumePendingApprovalReview?.().catch(() => {});

          if (approvalReviewListeners.size > 0) {
            notifyApprovalReviewListeners(wake);
          } else {
            pendingApprovalReviewWake = wake;
          }

          return;
        }

        case "oauthUrlReady":
          notifyOAuthUrlReadyListeners({
            sessionId: payload.sessionId,
            providerId: payload.providerId,
            authUrl: payload.authUrl,
          });

          return;
        case "batchTriageProgress":
          notifyBatchTriageListeners({
            jobId: payload.jobId,
            processed: payload.processed,
            total: payload.total,
            succeeded: payload.succeeded,
            failed: payload.failed,
            done: payload.done,
            cancelled: payload.cancelled,
            error: payload.error,
          });

          if (payload.done || payload.processed % 5 === 0) {
            pendingRef.current.messages = true;
            pendingRef.current.categories = true;

            if (payload.done) {
              pendingRef.current.daemonStatus = true;
              void queryClient.invalidateQueries({
                queryKey: tuulikQueryKeys.aiRoutingStatus(),
              });
            }

            scheduleFlush();
          }

          return;
        case "layaDownloadProgress":
          notifyLayaDownloadListeners({
            stage: payload.stage,
            downloadedBytes: payload.downloadedBytes,
            totalBytes: payload.totalBytes,
            percent: payload.percent,
            done: payload.done,
            error: payload.error,
          });

          if (payload.done) {
            void Promise.all([
              queryClient.invalidateQueries({
                queryKey: tuulikQueryKeys.layaRuntimeStatus(),
              }),
              queryClient.invalidateQueries({
                queryKey: tuulikQueryKeys.aiConfig(),
              }),
              queryClient.invalidateQueries({
                queryKey: tuulikQueryKeys.aiRoutingStatus(),
              }),
            ]);
          }

          return;
        case "localLlmDownloadProgress":
          notifyLocalLlmDownloadListeners({
            tier: payload.tier,
            stage: payload.stage,
            downloadedBytes: payload.downloadedBytes,
            totalBytes: payload.totalBytes,
            percent: payload.percent,
            done: payload.done,
            error: payload.error,
          });

          if (payload.done) {
            void Promise.all([
              queryClient.invalidateQueries({
                queryKey: tuulikQueryKeys.localLlmRuntimeStatus(),
              }),
              queryClient.invalidateQueries({
                queryKey: tuulikQueryKeys.aiConfig(),
              }),
              queryClient.invalidateQueries({
                queryKey: tuulikQueryKeys.aiRoutingStatus(),
              }),
            ]);
          }

          return;
        case "folderSyncStateChanged": {
          const eventNotification: FolderSyncEventNotification = {
            accountId: payload.accountId,
            folderRole: payload.folderRole,
            phase: payload.phase,
            error: payload.error,
          };

          if (payload.phase === "started") {
            notifyFolderSyncListeners(eventNotification);

            return;
          }

          if (payload.phase === "failed") {
            notifyFolderSyncListeners(eventNotification);

            return;
          }

          // Bypass the 250ms throttle and wait until all active caches finish
          // refetching so callers never drop loading before fresh rows render.
          void (async () => {
            try {
              await Promise.all([
                queryClient.invalidateQueries({
                  queryKey: tuulikQueryKeys.messages(),
                  refetchType: "active",
                }),
                queryClient.invalidateQueries({
                  queryKey: tuulikQueryKeys.folderSyncStatesAll(),
                  refetchType: "active",
                }),
                queryClient.invalidateQueries({
                  queryKey: tuulikQueryKeys.folderCountsAll(),
                  refetchType: "active",
                }),
                queryClient.invalidateQueries({
                  queryKey: ["thread-messages"],
                  refetchType: "active",
                }),
              ]);
            } finally {
              if (!disposed) {
                notifyFolderSyncListeners(eventNotification);
              }
            }
          })();

          return;
        }
      }

      scheduleFlush();
    };

    void listenFn(DAEMON_EVENT_NAME, (event) => {
      if (disposed || !event?.payload) {
        return;
      }

      handlePayload(event.payload);
    })
      .then((fn) => {
        if (disposed) {
          fn();
        } else {
          unlisten = fn;
        }
      })
      .catch(() => {
        // Non-Tauri or test contexts without event bus degrade silently.
      });

    const approvalsResolvedListenFn: ApprovalsResolvedListener | null =
      customApprovalsResolvedListenFn ??
      (customListenFn === undefined && (transport.mode === "tauri" || isTauriRuntime())
        ? (eventName, handler) => listen(eventName, () => handler())
        : null);

    if (approvalsResolvedListenFn) {
      void approvalsResolvedListenFn(APPROVALS_RESOLVED_EVENT_NAME, () => {
        if (disposed) {
          return;
        }

        void invalidateApprovalRelatedQueries(queryClient);
      })
        .then((fn) => {
          if (disposed) {
            fn();
          } else {
            unlistenApprovalsResolved = fn;
          }
        })
        .catch(() => {
          // Non-Tauri or test contexts without event bus degrade silently.
        });
    }

    return () => {
      disposed = true;

      if (timerRef.current !== null) {
        clearTimeout(timerRef.current);
        timerRef.current = null;
      }

      pendingRef.current = { ...EMPTY_PENDING };

      if (unlisten) {
        unlisten();
      }

      if (unlistenApprovalsResolved) {
        unlistenApprovalsResolved();
      }
    };
  }, [
    customApprovalsResolvedListenFn,
    customListenFn,
    enabled,
    queryClient,
    throttleMs,
    transport,
  ]);
}

function normalizeDaemonToastType(kind: string): "success" | "info" | "warning" | "error" {
  switch (kind) {
    case "success":
    case "info":
    case "warning":
    case "error":
      return kind;
    default:
      return "info";
  }
}
