export const MESSAGE_LIST_WIDTH_STORAGE_KEY =
  "tuulik.workbench.messageListWidthPx";
export const MESSAGE_LIST_DEFAULT_WIDTH_PX = 420;
export const MESSAGE_LIST_MIN_WIDTH_PX = 280;
export const MESSAGE_LIST_MAX_WIDTH_PX = 640;
export const READING_PANE_MIN_WIDTH_PX = 340;
export const SPLIT_HANDLE_WIDTH_PX = 1;

export function getMaxMessageListWidth(containerWidthPx: number): number {
  if (!Number.isFinite(containerWidthPx) || containerWidthPx <= 0) {
    return MESSAGE_LIST_MAX_WIDTH_PX;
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
  const maxAllowed = getMaxMessageListWidth(containerWidthPx);
  return Math.min(
    maxAllowed,
    Math.max(MESSAGE_LIST_MIN_WIDTH_PX, Math.round(requestedPx)),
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
