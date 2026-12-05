import { beforeEach, describe, expect, it } from "vitest";
import {
  MESSAGE_LIST_DEFAULT_WIDTH_PX,
  MESSAGE_LIST_MAX_WIDTH_PX,
  MESSAGE_LIST_MIN_WIDTH_PX,
  MESSAGE_LIST_WIDTH_STORAGE_KEY,
  READING_PANE_MIN_WIDTH_PX,
  clampMessageListWidth,
  computeSplitWidths,
  readStoredMessageListWidth,
  saveStoredMessageListWidth,
} from "./workbench-split-layout";

describe("workbench-split-layout", () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  it("keeps middle message-list column strictly fixed when sidebar expands/collapses and absorbs delta in reading pane", () => {
    const expandedSidebarPx = 264; // 16.5rem
    const collapsedSidebarPx = 48; // 3rem
    const preferredListWidthPx = 430;

    const expanded = computeSplitWidths({
      viewportWidthPx: 1440,
      sidebarWidthPx: expandedSidebarPx,
      preferredListWidthPx,
    });
    const collapsed = computeSplitWidths({
      viewportWidthPx: 1440,
      sidebarWidthPx: collapsedSidebarPx,
      preferredListWidthPx,
    });

    expect(expanded.messageListWidthPx).toBe(preferredListWidthPx);
    expect(collapsed.messageListWidthPx).toBe(preferredListWidthPx);
    expect(collapsed.readingPaneWidthPx - expanded.readingPaneWidthPx).toBe(
      expandedSidebarPx - collapsedSidebarPx,
    );
  });

  it("clamps dragged widths within [minPx, maxPx] and protects reading pane minimum width on narrow viewports", () => {
    expect(clampMessageListWidth(100, 1200)).toBe(MESSAGE_LIST_MIN_WIDTH_PX);
    expect(clampMessageListWidth(900, 1200)).toBe(MESSAGE_LIST_MAX_WIDTH_PX);

    // Narrow 720px container -> leaves >= READING_PANE_MIN_WIDTH_PX for reading pane
    const narrowClamped = clampMessageListWidth(500, 720);
    expect(narrowClamped).toBe(720 - READING_PANE_MIN_WIDTH_PX - 1);
    expect(720 - narrowClamped - 1).toBeGreaterThanOrEqual(
      READING_PANE_MIN_WIDTH_PX,
    );
  });

  it("persists and restores clamped message-list width in localStorage", () => {
    expect(readStoredMessageListWidth()).toBe(MESSAGE_LIST_DEFAULT_WIDTH_PX);

    saveStoredMessageListWidth(488);
    expect(window.localStorage.getItem(MESSAGE_LIST_WIDTH_STORAGE_KEY)).toBe(
      "488",
    );
    expect(readStoredMessageListWidth()).toBe(488);

    // Corrupted storage falls back to default
    window.localStorage.setItem(MESSAGE_LIST_WIDTH_STORAGE_KEY, "not-a-number");
    expect(readStoredMessageListWidth()).toBe(MESSAGE_LIST_DEFAULT_WIDTH_PX);
  });

  it("yields message-list width proportionally on narrow desktop viewports with expanded sidebar so reading pane stays usable", () => {
    // 768px desktop window with 264px expanded sidebar => 504px container
    const narrow = computeSplitWidths({
      viewportWidthPx: 768,
      sidebarWidthPx: 264,
      preferredListWidthPx: 420,
    });

    expect(narrow.containerWidthPx).toBe(504);
    expect(narrow.messageListWidthPx).toBeLessThan(MESSAGE_LIST_MIN_WIDTH_PX);
    expect(narrow.messageListWidthPx).toBeGreaterThanOrEqual(200);
    expect(narrow.readingPaneWidthPx).toBeGreaterThanOrEqual(280);
  });

  it("exposes isNarrowDesktopSplitWidth helper for containers below 621px", async () => {
    const { isNarrowDesktopSplitWidth, getMinMessageListWidth } = await import(
      "./workbench-split-layout"
    );
    expect(isNarrowDesktopSplitWidth(504)).toBe(true);
    expect(isNarrowDesktopSplitWidth(621)).toBe(false);
    expect(getMinMessageListWidth(504)).toBe(211);
  });
});
