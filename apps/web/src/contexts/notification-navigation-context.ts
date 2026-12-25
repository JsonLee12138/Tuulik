import { createContext, useContext } from "react";
import type { NotificationNavigationEvent } from "@/services/transport";

export type NotificationNavigationListener = (event: NotificationNavigationEvent) => void;

export interface NavigateToMessageTarget {
  messageId: string;
  accountId?: string | null;
  folderRole?: string | null;
}

export interface NotificationNavigationContextValue {
  peekPendingNavigation: () => NotificationNavigationEvent | null;
  subscribeNavigation: (listener: NotificationNavigationListener) => () => void;
  navigateToMessage: (target: NavigateToMessageTarget) => void;
}

export const NotificationNavigationContext = createContext<NotificationNavigationContextValue>({
  peekPendingNavigation: () => null,
  subscribeNavigation: () => () => {},
  navigateToMessage: () => {},
});

export function useNotificationNavigation(): NotificationNavigationContextValue {
  return useContext(NotificationNavigationContext);
}
