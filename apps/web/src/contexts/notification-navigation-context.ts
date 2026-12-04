import { createContext, useContext } from "react";
import type { NotificationNavigationEvent } from "@/services/transport";

export type NotificationNavigationListener = (
  event: NotificationNavigationEvent,
) => void;

export interface NotificationNavigationContextValue {
  peekPendingNavigation: () => NotificationNavigationEvent | null;
  subscribeNavigation: (listener: NotificationNavigationListener) => () => void;
}

export const NotificationNavigationContext =
  createContext<NotificationNavigationContextValue>({
    peekPendingNavigation: () => null,
    subscribeNavigation: () => () => {},
  });

export function useNotificationNavigation(): NotificationNavigationContextValue {
  return useContext(NotificationNavigationContext);
}
