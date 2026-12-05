import { useEffect, useRef } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { toast } from "@/components/ui/toast";
import { formatDaemonNotificationDescription } from "@/lib/format";
import { getQuickReplyToastContent } from "@/lib/quick-reply-copy";
import { tuulikQueryKeys } from "@/services/queries/workbench";
import {
  isTauriRuntime,
  type AccountSummary,
  type DaemonEventPayload,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";

export const DAEMON_EVENT_NAME = "tuulik://daemon-event";
export const DAEMON_EVENT_THROTTLE_MS = 250;

export type DaemonEventListener = (
  eventName: string,
  handler: (event: { payload: DaemonEventPayload }) => void,
) => Promise<UnlistenFn>;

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
  const enabled =
    options.enabled ?? (transport.mode === "tauri" || isTauriRuntime());
  const throttleMs = options.throttleMs ?? DAEMON_EVENT_THROTTLE_MS;
  const listenFn = options.listenFn ?? listen;

  const pendingRef = useRef<PendingInvalidations>({ ...EMPTY_PENDING });
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    if (!enabled) {
      return;
    }

    let disposed = false;
    let unlisten: UnlistenFn | null = null;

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
      }
      scheduleFlush();
    };

    void listenFn<DaemonEventPayload>(DAEMON_EVENT_NAME, (event) => {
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
  }, [enabled, listenFn, queryClient, throttleMs]);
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
