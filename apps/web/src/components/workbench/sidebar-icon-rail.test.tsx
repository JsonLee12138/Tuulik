import { QueryClient } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import { BrowserMockTransport } from "@/services/transport";
import { TuulikWorkbench } from "./tuulik-workbench";
import {
  MESSAGE_LIST_DEFAULT_WIDTH_PX,
  MESSAGE_LIST_MAX_WIDTH_PX,
  MESSAGE_LIST_MIN_WIDTH_PX,
  MESSAGE_LIST_WIDTH_STORAGE_KEY,
} from "./workbench-split-layout";

function createTestQueryClient() {
  return new QueryClient({
    defaultOptions: {
      queries: {
        retry: false,
        gcTime: 0,
      },
    },
  });
}

function mockMatchMediaForWidth(width: number) {
  const isMobile = width < 768;
  window.matchMedia = vi.fn().mockImplementation((query: string) => ({
    matches: query.includes("max-width: 767px") ? isMobile : false,
    media: query,
    onchange: null,
    addListener: vi.fn(),
    removeListener: vi.fn(),
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
    dispatchEvent: vi.fn(),
  }));
}

describe("SidebarNav desktop collapsible icon rail vs mobile offcanvas drawer", () => {
  const originalInnerWidth = window.innerWidth;
  const originalMatchMedia = window.matchMedia;

  beforeEach(() => {
    window.localStorage.clear();
  });

  afterEach(() => {
    Object.defineProperty(window, "innerWidth", {
      writable: true,
      configurable: true,
      value: originalInnerWidth,
    });
    window.matchMedia = originalMatchMedia;
  });

  it("collapses desktop sidebar to icon rail while preserving accessible names and navigation actions", async () => {
    Object.defineProperty(window, "innerWidth", {
      writable: true,
      configurable: true,
      value: 1440,
    });
    mockMatchMediaForWidth(1440);

    const user = userEvent.setup();
    const onNavigateToSettings = vi.fn();
    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={new BrowserMockTransport()}
        defaultThemePreference="light"
      >
        <TuulikWorkbench onNavigateToSettings={onNavigateToSettings} />
      </AppProviders>,
    );

    const sidebarSlot = document.querySelector('[data-slot="sidebar"]');
    expect(sidebarSlot).not.toBeNull();
    expect(sidebarSlot).toHaveAttribute("data-state", "expanded");
    expect(sidebarSlot).toHaveAttribute("data-collapsible", "");

    // Trigger collapse via SidebarTrigger
    await user.click(screen.getByRole("button", { name: "展开或折叠侧边栏" }));

    expect(sidebarSlot).toHaveAttribute("data-state", "collapsed");
    expect(sidebarSlot).toHaveAttribute("data-collapsible", "icon");

    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });

    // Primary labels stay in the accessibility tree via sr-only for all 5 root folders + add account
    expect(
      within(nav).getByRole("button", { name: /^全部邮件/ }),
    ).toBeInTheDocument();
    expect(within(nav).getByRole("button", { name: /^已加星标/ })).toBeInTheDocument();
    expect(within(nav).getByRole("button", { name: /^已归档/ })).toBeInTheDocument();
    expect(within(nav).getByRole("button", { name: /^垃圾信箱/ })).toBeInTheDocument();
    expect(within(nav).getByRole("button", { name: /^回收站/ })).toBeInTheDocument();
    expect(
      within(nav).getByRole("button", { name: /添加账号/ }),
    ).toBeInTheDocument();

    // Collapsed icon rail hides sub-menus and accordion chevron toggles
    expect(nav.querySelector("[data-folder-sub]")).toBeNull();
    expect(nav.querySelector("[data-folder-toggle]")).toBeNull();
    expect(
      within(nav).getByRole("button", { name: /配置风铃通知策略/ }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /待审批提案队列/ }),
    ).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /AI 引擎与规则蒸馏/ })).toBeNull();
    expect(screen.queryByRole("button", { name: /规则与 AI 记忆/ })).toBeNull();
    expect(screen.getByRole("button", { name: /^设置$/ })).toBeInTheDocument();

    // Removed hints/badges stay absent whether collapsed or expanded
    expect(screen.queryByText("凭据 · 策略")).not.toBeInTheDocument();
    expect(screen.queryByText("Review")).not.toBeInTheDocument();

    // Clicking collapsed icon-rail folder switches active folder
    await user.click(within(nav).getByRole("button", { name: /^已归档/ }));
    expect(
      await screen.findByRole("heading", { level: 1, name: "已归档" }),
    ).toBeInTheDocument();

    // Clicking collapsed Settings icon navigates to /settings?tab=general
    await user.click(screen.getByRole("button", { name: /^设置$/ }));
    expect(onNavigateToSettings).toHaveBeenCalledWith("general");

    // Expanding again shows "+ 新增" category action while keeping removed footer labels absent
    await user.click(screen.getByRole("button", { name: "展开或折叠侧边栏" }));
    expect(sidebarSlot).toHaveAttribute("data-state", "expanded");
    expect(screen.queryByText("凭据 · 策略")).not.toBeInTheDocument();
    expect(screen.queryByText("Review")).not.toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "新增 AI 分类" }),
    ).toBeInTheDocument();
  });

  it("keeps mobile sidebar as an offcanvas Sheet drawer rather than desktop icon rail", async () => {
    Object.defineProperty(window, "innerWidth", {
      writable: true,
      configurable: true,
      value: 390,
    });
    mockMatchMediaForWidth(390);

    const user = userEvent.setup();
    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={new BrowserMockTransport()}
        defaultThemePreference="light"
      >
        <TuulikWorkbench />
      </AppProviders>,
    );

    // Desktop sidebar wrapper should not render on mobile viewport
    await waitFor(() => {
      expect(document.querySelector('[data-collapsible="icon"]')).toBeNull();
    });

    // Opening mobile drawer mounts Sheet with data-mobile="true"
    await user.click(screen.getByRole("button", { name: "展开或折叠侧边栏" }));
    const mobileSheet = await waitFor(() => {
      const el = document.querySelector('[data-mobile="true"]');
      expect(el).not.toBeNull();
      return el as HTMLElement;
    });
    expect(
      within(mobileSheet).getByRole("button", { name: /^已加星标/ }),
    ).toBeInTheDocument();
  });

  it("keeps middle message list column width fixed across sidebar collapse/expand and supports dragging split handle", async () => {
    Object.defineProperty(window, "innerWidth", {
      writable: true,
      configurable: true,
      value: 1440,
    });
    mockMatchMediaForWidth(1440);

    const user = userEvent.setup();
    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={new BrowserMockTransport()}
        defaultThemePreference="light"
      >
        <TuulikWorkbench />
      </AppProviders>,
    );

    const middleCol = screen.getByTestId("message-list-column");
    const readingCol = screen.getByTestId("reading-pane-column");
    const handle = screen.getByTestId("workbench-split-handle");
    const sidebarSlot = document.querySelector('[data-slot="sidebar"]');

    expect(middleCol.className).toContain("shrink-0");
    expect(readingCol.className).toContain("flex-1");
    expect(readingCol.className).toContain("min-w-0");
    expect(middleCol.style.width).toBe(`${MESSAGE_LIST_DEFAULT_WIDTH_PX}px`);

    // Drag handle +90px -> disables pointer events on reading pane column during drag, persists 510px
    expect(readingCol.className).not.toContain("pointer-events-none");
    fireEvent.pointerDown(handle, { clientX: 500, button: 0, pointerId: 1 });
    expect(readingCol.className).toContain("pointer-events-none");
    fireEvent.pointerMove(window, { clientX: 590 });
    fireEvent.pointerUp(window, { clientX: 590 });
    expect(readingCol.className).not.toContain("pointer-events-none");
    expect(middleCol.style.width).toBe(`${MESSAGE_LIST_DEFAULT_WIDTH_PX + 90}px`);
    expect(window.localStorage.getItem(MESSAGE_LIST_WIDTH_STORAGE_KEY)).toBe(
      String(MESSAGE_LIST_DEFAULT_WIDTH_PX + 90),
    );

    // Window blur fallback also releases drag shield cleanly
    fireEvent.pointerDown(handle, { clientX: 590, button: 0, pointerId: 2 });
    expect(readingCol.className).toContain("pointer-events-none");
    fireEvent.blur(window);
    expect(readingCol.className).not.toContain("pointer-events-none");

    // Collapse sidebar -> middle column pixel width stays strictly identical
    await user.click(screen.getByRole("button", { name: "展开或折叠侧边栏" }));
    expect(sidebarSlot).toHaveAttribute("data-state", "collapsed");
    expect(middleCol.style.width).toBe(`${MESSAGE_LIST_DEFAULT_WIDTH_PX + 90}px`);

    // Expand sidebar -> middle column pixel width still stays strictly identical
    await user.click(screen.getByRole("button", { name: "展开或折叠侧边栏" }));
    expect(sidebarSlot).toHaveAttribute("data-state", "expanded");
    expect(middleCol.style.width).toBe(`${MESSAGE_LIST_DEFAULT_WIDTH_PX + 90}px`);

    // Drag clamping to [min, max]
    fireEvent.pointerDown(handle, { clientX: 600, button: 0 });
    fireEvent.pointerMove(window, { clientX: 1400 });
    fireEvent.pointerUp(window, { clientX: 1400 });
    expect(middleCol.style.width).toBe(`${MESSAGE_LIST_MAX_WIDTH_PX}px`);

    fireEvent.pointerDown(handle, { clientX: 600, button: 0 });
    fireEvent.pointerMove(window, { clientX: 50 });
    fireEvent.pointerUp(window, { clientX: 50 });
    expect(middleCol.style.width).toBe(`${MESSAGE_LIST_MIN_WIDTH_PX}px`);

    // Keyboard resize (ArrowRight / ArrowLeft / End / Home) and dblClick reset
    handle.focus();
    fireEvent.keyDown(handle, { key: "ArrowRight" });
    expect(middleCol.style.width).toBe(`${MESSAGE_LIST_MIN_WIDTH_PX + 16}px`);
    fireEvent.keyDown(handle, { key: "ArrowLeft" });
    expect(middleCol.style.width).toBe(`${MESSAGE_LIST_MIN_WIDTH_PX}px`);
    fireEvent.keyDown(handle, { key: "End" });
    expect(middleCol.style.width).toBe(`${MESSAGE_LIST_MAX_WIDTH_PX}px`);
    fireEvent.keyDown(handle, { key: "Home" });
    expect(middleCol.style.width).toBe(`${MESSAGE_LIST_MIN_WIDTH_PX}px`);
    fireEvent.doubleClick(handle);
    expect(middleCol.style.width).toBe(`${MESSAGE_LIST_DEFAULT_WIDTH_PX}px`);
  });

  it("opens edit/delete context menu when right-clicking a collapsed sidebar category", async () => {
    Object.defineProperty(window, "innerWidth", {
      writable: true,
      configurable: true,
      value: 1440,
    });
    mockMatchMediaForWidth(1440);

    const user = userEvent.setup();
    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={new BrowserMockTransport()}
        defaultThemePreference="light"
      >
        <TuulikWorkbench />
      </AppProviders>,
    );

    await user.click(screen.getByRole("button", { name: "展开或折叠侧边栏" }));
    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    const categoryBtn = await within(nav).findByRole("button", {
      name: /核心工作往来/,
    });

    fireEvent.contextMenu(categoryBtn);
    const editMenuItem = await screen.findByRole("menuitem", {
      name: "编辑当前分类",
    });
    expect(
      screen.getByRole("menuitem", { name: "删除当前分类" }),
    ).toBeInTheDocument();

    await user.click(editMenuItem);
    expect(
      await screen.findByRole("dialog", { name: /编辑 AI 分类/ }),
    ).toBeInTheDocument();
  });
});
