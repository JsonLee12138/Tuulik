import { useCallback, useEffect, useMemo, useRef, type ReactNode } from "react";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { useOptionalRouter } from "@/hooks/use-optional-router";
import { isTauriRuntime, type NotificationNavigationEvent } from "@/services/transport";
import { requestReauthorizeAccount } from "@/hooks/use-daemon-events";
import { useTuulikTransport } from "@/services/transport/context";
import {
  NotificationNavigationContext,
  type NavigateToMessageTarget,
  type NotificationNavigationContextValue,
  type NotificationNavigationListener,
} from "./notification-navigation-context";

const NOTIFICATION_NAVIGATE_EVENT = "tuulik://notification-navigate";
const MAX_SEEN_NOTIFICATION_IDS = 256;

export type NotificationEventListener = (
  eventName: string,
  handler: (event: { payload: NotificationNavigationEvent }) => void,
) => Promise<UnlistenFn>;

export interface NotificationNavigationProviderProps {
  children: ReactNode;
  enableEventListener?: boolean;
  listenFn?: NotificationEventListener;
}

export function NotificationNavigationProvider({
  children,
  enableEventListener,
  listenFn = listen,
}: NotificationNavigationProviderProps) {
  const transport = useTuulikTransport();
  const maybeRouter = useOptionalRouter();

  const pendingRef = useRef<NotificationNavigationEvent | null>(null);
  const listenersRef = useRef<Set<NotificationNavigationListener>>(new Set());
  const seenIdsRef = useRef<Set<string>>(new Set());
  const jumpSeqRef = useRef(0);

  const routerRef = useRef(maybeRouter);
  useEffect(() => {
    routerRef.current = maybeRouter;
  }, [maybeRouter]);

  const recordSeenId = useCallback((notificationId: string): boolean => {
    if (seenIdsRef.current.has(notificationId)) {
      return false;
    }

    if (seenIdsRef.current.size >= MAX_SEEN_NOTIFICATION_IDS) {
      const oldest = seenIdsRef.current.values().next().value;

      if (oldest !== undefined) {
        seenIdsRef.current.delete(oldest);
      }
    }

    seenIdsRef.current.add(notificationId);

    return true;
  }, []);

  const dispatchNavigation = useCallback(
    (event: NotificationNavigationEvent | null | undefined) => {
      if (!event?.notificationId || !recordSeenId(event.notificationId)) {
        return;
      }

      if (event.target.actionIntent === "reauthorizeAccount" && event.target.accountId) {
        requestReauthorizeAccount(event.target.accountId);

        return;
      }

      const router = routerRef.current;
      const pathname = router?.state?.location?.pathname;
      const isAtRoot = !pathname || pathname === "/";

      if (isAtRoot && listenersRef.current.size > 0) {
        for (const listener of listenersRef.current) {
          listener(event);
        }

        return;
      }

      pendingRef.current = event;

      if (router?.navigate && !isAtRoot) {
        void router.navigate({ to: "/" });
      }
    },
    [recordSeenId],
  );

  const peekPendingNavigation = useCallback(() => pendingRef.current, []);

  const subscribeNavigation = useCallback((listener: NotificationNavigationListener) => {
    listenersRef.current.add(listener);
    let active = true;

    if (pendingRef.current) {
      queueMicrotask(() => {
        if (!active) {
          return;
        }

        const pending = pendingRef.current;

        if (pending) {
          pendingRef.current = null;
          listener(pending);
        }
      });
    }

    return () => {
      active = false;
      listenersRef.current.delete(listener);
    };
  }, []);

  useEffect(() => {
    let disposed = false;
    let unlisten: UnlistenFn | null = null;

    // 1. Cold-start / Zero-WebView reconstruction: consume any pending target once.
    void transport
      .consumePendingNotificationTarget()
      .then((event) => {
        if (!disposed && event) {
          dispatchNavigation(event);
        }
      })
      .catch(() => {
        // Ignore transient transport errors during initial mount.
      });

    // 2. Live warm-window click events emitted by `tuulik-app`.
    const shouldListen = enableEventListener ?? (transport.mode === "tauri" || isTauriRuntime());

    if (shouldListen) {
      void listenFn(NOTIFICATION_NAVIGATE_EVENT, (event) => {
        if (disposed || !event?.payload) {
          return;
        }

        // Clear Rust's pending slot so a future Zero-WebView rebuild will not
        // re-consume an event already delivered to the open window.
        void transport.consumePendingNotificationTarget().catch(() => {});
        dispatchNavigation(event.payload);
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
    }

    return () => {
      disposed = true;

      if (unlisten) {
        unlisten();
      }
    };
  }, [dispatchNavigation, enableEventListener, listenFn, transport]);

  const navigateToMessage = useCallback(
    (target: NavigateToMessageTarget) => {
      const messageId = target.messageId.trim();

      if (!messageId) {
        return;
      }

      dispatchNavigation({
        notificationId: `in-app-jump:${Date.now()}:${++jumpSeqRef.current}`,
        target: {
          kind: "message",
          messageId,
          accountId: target.accountId ?? null,
          folderRole: target.folderRole ?? null,
          categoryId: null,
          actionIntent: "openMessage",
        },
      });
    },
    [dispatchNavigation],
  );

  const value = useMemo<NotificationNavigationContextValue>(
    () => ({
      peekPendingNavigation,
      subscribeNavigation,
      navigateToMessage,
    }),
    [navigateToMessage, peekPendingNavigation, subscribeNavigation],
  );

  return (
    <NotificationNavigationContext.Provider value={value}>
      {children}
    </NotificationNavigationContext.Provider>
  );
}
