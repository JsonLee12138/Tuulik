import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type PointerEvent as ReactPointerEvent,
} from "react";

export const MESSAGE_LIST_WIDTH_STORAGE_KEY =
  "tuulik.workbench.messageListWidthPx";
export const MESSAGE_LIST_DEFAULT_WIDTH_PX = 320;
export const MESSAGE_LIST_MIN_WIDTH_PX = 280;
export const MESSAGE_LIST_NARROW_MIN_WIDTH_PX = 200;
export const MESSAGE_LIST_MAX_WIDTH_PX = 640;
export const READING_PANE_MIN_WIDTH_PX = 340;
export const SPLIT_HANDLE_WIDTH_PX = 1;

export function isNarrowDesktopSplitWidth(containerWidthPx: number): boolean {
  return (
    Number.isFinite(containerWidthPx) &&
    containerWidthPx > 0 &&
    containerWidthPx <
      MESSAGE_LIST_MIN_WIDTH_PX + READING_PANE_MIN_WIDTH_PX + SPLIT_HANDLE_WIDTH_PX
  );
}

export function getMinMessageListWidth(containerWidthPx = 0): number {
  if (!isNarrowDesktopSplitWidth(containerWidthPx)) {
    return MESSAGE_LIST_MIN_WIDTH_PX;
  }
  const available = Math.max(0, containerWidthPx - SPLIT_HANDLE_WIDTH_PX);
  return Math.min(
    MESSAGE_LIST_MIN_WIDTH_PX,
    Math.max(MESSAGE_LIST_NARROW_MIN_WIDTH_PX, Math.floor(available * 0.42)),
  );
}

export function getMaxMessageListWidth(containerWidthPx: number): number {
  if (!Number.isFinite(containerWidthPx) || containerWidthPx <= 0) {
    return MESSAGE_LIST_MAX_WIDTH_PX;
  }
  if (isNarrowDesktopSplitWidth(containerWidthPx)) {
    return getMinMessageListWidth(containerWidthPx);
  }
  const availableMax = Math.floor(
    containerWidthPx - READING_PANE_MIN_WIDTH_PX - SPLIT_HANDLE_WIDTH_PX,
  );
  return Math.max(
    MESSAGE_LIST_MIN_WIDTH_PX,
    Math.min(MESSAGE_LIST_MAX_WIDTH_PX, availableMax),
  );
}

export function clampMessageListWidth(
  requestedPx: number,
  containerWidthPx = 0,
): number {
  if (!Number.isFinite(requestedPx)) {
    return MESSAGE_LIST_DEFAULT_WIDTH_PX;
  }
  const minAllowed = getMinMessageListWidth(containerWidthPx);
  const maxAllowed = getMaxMessageListWidth(containerWidthPx);
  return Math.min(
    maxAllowed,
    Math.max(minAllowed, Math.round(requestedPx)),
  );
}

export function readStoredMessageListWidth(): number {
  if (typeof window === "undefined") {
    return MESSAGE_LIST_DEFAULT_WIDTH_PX;
  }
  try {
    const raw = window.localStorage.getItem(MESSAGE_LIST_WIDTH_STORAGE_KEY);
    if (!raw) {
      return MESSAGE_LIST_DEFAULT_WIDTH_PX;
    }
    const parsed = Number(raw);
    if (!Number.isFinite(parsed)) {
      return MESSAGE_LIST_DEFAULT_WIDTH_PX;
    }
    return clampMessageListWidth(parsed);
  } catch {
    return MESSAGE_LIST_DEFAULT_WIDTH_PX;
  }
}

export function saveStoredMessageListWidth(widthPx: number): void {
  if (typeof window === "undefined") {
    return;
  }
  try {
    const clamped = clampMessageListWidth(widthPx);
    window.localStorage.setItem(
      MESSAGE_LIST_WIDTH_STORAGE_KEY,
      String(clamped),
    );
  } catch {
    // Ignore restricted storage environments.
  }
}

export function computeSplitWidths(params: {
  viewportWidthPx: number;
  sidebarWidthPx: number;
  preferredListWidthPx: number;
}): {
  containerWidthPx: number;
  messageListWidthPx: number;
  readingPaneWidthPx: number;
} {
  const containerWidthPx = Math.max(
    0,
    params.viewportWidthPx - params.sidebarWidthPx,
  );
  const messageListWidthPx = clampMessageListWidth(
    params.preferredListWidthPx,
    containerWidthPx,
  );
  const readingPaneWidthPx = Math.max(
    0,
    containerWidthPx - messageListWidthPx - SPLIT_HANDLE_WIDTH_PX,
  );
  return {
    containerWidthPx,
    messageListWidthPx,
    readingPaneWidthPx,
  };
}

export function useWorkbenchSplitLayout(isMobile: boolean) {
  const splitContainerRef = useRef<HTMLDivElement | null>(null);
  const [splitContainerWidthPx, setSplitContainerWidthPx] = useState(0);
  const [preferredListWidthPx, setPreferredListWidthPx] = useState<number>(() =>
    readStoredMessageListWidth(),
  );
  const [isDraggingSplit, setIsDraggingSplit] = useState(false);
  const splitDragCleanupRef = useRef<(() => void) | null>(null);

  const effectiveListWidthPx = clampMessageListWidth(
    preferredListWidthPx,
    splitContainerWidthPx,
  );
  const minListWidthPx = getMinMessageListWidth(splitContainerWidthPx);
  const maxListWidthPx = getMaxMessageListWidth(splitContainerWidthPx);
  const isNarrowDesktopSplit = isNarrowDesktopSplitWidth(splitContainerWidthPx);

  useEffect(() => {
    const el = splitContainerRef.current;
    if (!el || isMobile) {
      return;
    }
    const updateWidth = (width: number) => {
      if (width > 0) {
        setSplitContainerWidthPx(Math.round(width));
      }
    };
    updateWidth(el.clientWidth || el.getBoundingClientRect().width);
    if (typeof ResizeObserver === "undefined") {
      return;
    }
    const observer = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (!entry) {
        return;
      }
      updateWidth(entry.contentRect.width);
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [isMobile]);

  useEffect(() => {
    return () => {
      splitDragCleanupRef.current?.();
    };
  }, []);

  const handleSplitPointerDown = useCallback(
    (event: ReactPointerEvent<HTMLDivElement>) => {
      if (event.button !== 0) {
        return;
      }
      event.preventDefault();
      splitDragCleanupRef.current?.();

      const handleEl = event.currentTarget;
      const pointerId = event.pointerId;
      try {
        handleEl.setPointerCapture?.(pointerId);
      } catch {
        // Ignore synthetic test events without an active pointer ID.
      }

      const startX = event.clientX;
      const startWidth = effectiveListWidthPx;
      const containerWidth =
        splitContainerRef.current?.clientWidth ||
        splitContainerRef.current?.getBoundingClientRect().width ||
        splitContainerWidthPx;
      let latestWidth = startWidth;

      const prevUserSelect = document.body.style.userSelect;
      const prevCursor = document.body.style.cursor;
      document.body.style.userSelect = "none";
      document.body.style.cursor = "col-resize";
      setIsDraggingSplit(true);

      const onPointerMove = (moveEvent: PointerEvent) => {
        if (isNarrowDesktopSplitWidth(containerWidth)) {
          return;
        }
        const nextWidth = clampMessageListWidth(
          startWidth + (moveEvent.clientX - startX),
          containerWidth,
        );
        latestWidth = nextWidth;
        setPreferredListWidthPx(nextWidth);
      };

      const finishDrag = () => {
        cleanup();
        if (!isNarrowDesktopSplitWidth(containerWidth)) {
          saveStoredMessageListWidth(latestWidth);
        }
      };

      const cleanup = () => {
        window.removeEventListener("pointermove", onPointerMove);
        window.removeEventListener("pointerup", finishDrag);
        window.removeEventListener("pointercancel", finishDrag);
        window.removeEventListener("blur", finishDrag);
        try {
          if (handleEl.hasPointerCapture?.(pointerId)) {
            handleEl.releasePointerCapture?.(pointerId);
          }
        } catch {
          // Ignore already-released or synthetic pointer IDs.
        }
        document.body.style.userSelect = prevUserSelect;
        document.body.style.cursor = prevCursor;
        setIsDraggingSplit(false);
        splitDragCleanupRef.current = null;
      };

      splitDragCleanupRef.current = cleanup;
      window.addEventListener("pointermove", onPointerMove);
      window.addEventListener("pointerup", finishDrag);
      window.addEventListener("pointercancel", finishDrag);
      window.addEventListener("blur", finishDrag);
    },
    [effectiveListWidthPx, splitContainerWidthPx],
  );

  const handleSplitKeyDown = useCallback(
    (event: ReactKeyboardEvent<HTMLDivElement>) => {
      const step = event.shiftKey ? 48 : 16;
      let nextWidth: number | null = null;
      if (event.key === "ArrowLeft") {
        nextWidth = clampMessageListWidth(
          effectiveListWidthPx - step,
          splitContainerWidthPx,
        );
      } else if (event.key === "ArrowRight") {
        nextWidth = clampMessageListWidth(
          effectiveListWidthPx + step,
          splitContainerWidthPx,
        );
      } else if (event.key === "Home") {
        nextWidth = minListWidthPx;
      } else if (event.key === "End") {
        nextWidth = maxListWidthPx;
      }
      if (nextWidth !== null) {
        event.preventDefault();
        if (!isNarrowDesktopSplit) {
          setPreferredListWidthPx(nextWidth);
          saveStoredMessageListWidth(nextWidth);
        }
      }
    },
    [
      effectiveListWidthPx,
      isNarrowDesktopSplit,
      maxListWidthPx,
      minListWidthPx,
      splitContainerWidthPx,
    ],
  );

  const handleSplitDoubleClick = useCallback(() => {
    if (isNarrowDesktopSplit) {
      return;
    }
    const resetWidth = clampMessageListWidth(
      MESSAGE_LIST_DEFAULT_WIDTH_PX,
      splitContainerWidthPx,
    );
    setPreferredListWidthPx(resetWidth);
    saveStoredMessageListWidth(resetWidth);
  }, [isNarrowDesktopSplit, splitContainerWidthPx]);

  return {
    splitContainerRef,
    effectiveListWidthPx,
    minListWidthPx,
    maxListWidthPx,
    isNarrowDesktopSplit,
    isDraggingSplit,
    handleSplitPointerDown,
    handleSplitKeyDown,
    handleSplitDoubleClick,
  };
}
