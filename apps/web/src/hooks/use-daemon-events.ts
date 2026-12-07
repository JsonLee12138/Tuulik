import { useEffect, useRef } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { useRouter } from "@tanstack/react-router";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { toast } from "@/components/ui/toast";
import { formatDaemonNotificationDescription } from "@/lib/format";
import { getQuickReplyToastContent } from "@/lib/quick-reply-copy";
import { tuulikQueryKeys } from "@/services/queries/workbench";
import {
  isTauriRuntime,
  type AccountSummary,
  type ApprovalReviewWakePayload,
  type DaemonEventPayload,
  type FolderSyncPhase,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";

export const DAEMON_EVENT_NAME = "tuulik://daemon-event";
export const DAEMON_EVENT_THROTTLE_MS = 250;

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

export type FolderSyncSettledListener = (
  event: FolderSyncEventNotification,
) => void;

const folderSyncListeners = new Set<FolderSyncSettledListener>();

/**
 * Subscribe to folder-level sync lifecycle events (`started`, `completed` after
 * active query invalidations finish, or `failed`) bridged from the singleton
 * daemon listener without opening duplicate Tauri event channels.
 */
export function subscribeFolderSyncSettled(
  listener: FolderSyncSettledListener,
): () => void {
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

export type ApprovalReviewRequestedListener = (
  wake: ApprovalReviewWakePayload,
) => void;

const approvalReviewListeners = new Set<ApprovalReviewRequestedListener>();
let pendingApprovalReviewWake: ApprovalReviewWakePayload | null = null;

/**
 * Subscribe to `approvalReviewRequested` wakes bridged from the desktop/daemon
 * event bus so an active workbench opens the batched review sheet immediately.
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

export interface UseDaemonEventsOptions {
  enabled?: boolean;
  throttleMs?: number;
  listenFn?: DaemonEventListener;
}

/**
 * Globally subscribes to `tuulik://daemon-event` from `tuulik-app` and
 * invalidates affected TanStack Query caches on a 250ms throttle window,
 * keeping `/`, `/settings`, and unified inbox counts fresh in real time.
 */
export function useDaemonEvents(options: UseDaemonEventsOptions = {}): void {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  const maybeRouter = useRouter({ warn: false }) as
    | ReturnType<typeof useRouter>
    | undefined;
  const routerRef = useRef(maybeRouter);

  useEffect(() => {
    routerRef.current = maybeRouter;
  }, [maybeRouter]);
  const hasMockSubscriber = typeof transport.subscribeDaemonEvents === "function";
  const enabled =
    options.enabled ??
    (transport.mode === "tauri" || isTauriRuntime() || hasMockSubscriber);
  const throttleMs = options.throttleMs ?? DAEMON_EVENT_THROTTLE_MS;
  const customListenFn = options.listenFn;

  const pendingRef = useRef<PendingInvalidations>({ ...EMPTY_PENDING });
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    if (!enabled) {
      return;
    }

    let disposed = false;
    let unlisten: UnlistenFn | null = null;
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
        tasks.push(
          queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.accounts() }),
        );
      }
      if (pending.categories) {
        tasks.push(
          queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.categories() }),
        );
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
        tasks.push(
          queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.messages() }),
        );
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
          queryClient.setQueryData<AccountSummary[]>(
            tuulikQueryKeys.accounts(),
            (previous) => {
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
            },
          );
          pendingRef.current.accounts = true;
          pendingRef.current.daemonStatus = true;
          if (payload.syncStatus !== "syncing") {
            pendingRef.current.folderSyncStates = true;
          }
          break;
        case "authExpired":
          queryClient.setQueryData<AccountSummary[]>(
            tuulikQueryKeys.accounts(),
            (previous) => {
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
            },
          );
          pendingRef.current.accounts = true;
          pendingRef.current.daemonStatus = true;
          break;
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
            description: formatDaemonNotificationDescription(
              toastType,
              payload.description,
            ),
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
            if (routerRef.current?.navigate) {
              void routerRef.current.navigate({ to: "/" });
            }
          }
          return;
        }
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
    };
  }, [customListenFn, enabled, queryClient, throttleMs, transport]);
}

function normalizeDaemonToastType(
  kind: string,
): "success" | "info" | "warning" | "error" {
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
