import { isImeComposingEvent } from "@/lib/ime";
import { useEffect, useRef } from "react";
import { shouldBlockGlobalShortcut } from "@/lib/keyboard-guard";
import type { FolderFilterRole } from "@/services/transport";

export interface UseGmailShortcutsOptions {
  targetMessageIds: string[];
  activeFolder: FolderFilterRole;
  disabled?: boolean;
  onArchive: (messageIds: string[]) => void;
  onTrash: (messageIds: string[]) => void;
  onReportSpam: (messageIds: string[]) => void;
  onToggleStar: (messageIds: string[]) => void;
  onMarkRead: (messageIds: string[]) => void;
  onMarkUnread: (messageIds: string[]) => void;
}

/**
 * Registers Gmail-style keyboard shortcuts on the active/selected workbench messages
 * while strictly disabling shortcuts inside editable fields, dialogs, popovers, and menus.
 */
export function useGmailShortcuts(options: UseGmailShortcutsOptions) {
  const latestRef = useRef(options);

  useEffect(() => {
    latestRef.current = options;
  });

  useEffect(() => {
    function handleKeyDown(event: KeyboardEvent) {
      const current = latestRef.current;

      if (
        current.disabled ||
        current.targetMessageIds.length === 0 ||
        event.defaultPrevented ||
        isImeComposingEvent(event) ||
        event.metaKey ||
        event.ctrlKey ||
        event.altKey
      ) {
        return;
      }

      if (shouldBlockGlobalShortcut(event.target)) {
        return;
      }

      const key = event.key;
      const lower = key.toLowerCase();
      const ids = current.targetMessageIds;

      if (!event.shiftKey && lower === "e") {
        if (
          current.activeFolder === "inbox" ||
          current.activeFolder === "starred" ||
          current.activeFolder === "all"
        ) {
          event.preventDefault();
          current.onArchive(ids);
        }

        return;
      }

      if (key === "#") {
        if (current.activeFolder !== "trash") {
          event.preventDefault();
          current.onTrash(ids);
        }

        return;
      }

      if (key === "!") {
        if (current.activeFolder !== "spam" && current.activeFolder !== "trash") {
          event.preventDefault();
          current.onReportSpam(ids);
        }

        return;
      }

      if (!event.shiftKey && lower === "s") {
        event.preventDefault();
        current.onToggleStar(ids);

        return;
      }

      if (event.shiftKey && lower === "i") {
        event.preventDefault();
        current.onMarkRead(ids);

        return;
      }

      if (event.shiftKey && lower === "u") {
        event.preventDefault();
        current.onMarkUnread(ids);
      }
    }

    window.addEventListener("keydown", handleKeyDown);

    return () => {
      window.removeEventListener("keydown", handleKeyDown);
    };
  }, []);
}
