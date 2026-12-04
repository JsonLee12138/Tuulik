import { createContext, useContext } from "react";
import type { NotificationNavigationEvent } from "@/services/transport";

export type NotificationNavigationListener = (
  event: NotificationNavigationEvent,
) => void;

export interface NotificationNavigationContextValue {
  consumePendingNavigation: () => NotificationNavigationEvent | null;
  subscribeNavigation: (listener: NotificationNavigationListener) => () => void;
}

export const NotificationNavigationContext =
  createContext<NotificationNavigationContextValue>({
    consumePendingNavigation: () => null,
    subscribeNavigation: () => () => {},
  });

export function useNotificationNavigation(): NotificationNavigationContextValue {
  return useContext(NotificationNavigationContext);
}
