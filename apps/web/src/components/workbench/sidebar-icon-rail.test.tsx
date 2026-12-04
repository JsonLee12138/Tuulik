import { QueryClient } from "@tanstack/react-query";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import { BrowserMockTransport } from "@/services/transport";
import { TuulikWorkbench } from "./tuulik-workbench";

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

    // Primary labels stay in the accessibility tree via sr-only
    expect(
      within(nav).getByRole("button", { name: /合并收件箱/ }),
    ).toBeInTheDocument();
    expect(within(nav).getByRole("button", { name: /已归档/ })).toBeInTheDocument();
    expect(
      within(nav).getByRole("button", { name: /添加账号/ }),
    ).toBeInTheDocument();
    expect(
      within(nav).getByRole("button", { name: /配置风铃通知策略/ }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /待审批提案队列/ }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /AI 引擎与规则蒸馏/ }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /规则与 AI 记忆/ }),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^设置$/ })).toBeInTheDocument();

    // Expanded-only subtitle/badges are unmounted when collapsed
    expect(screen.queryByText("凭据 · 策略")).not.toBeInTheDocument();
    expect(screen.queryByText("Review")).not.toBeInTheDocument();

    // Clicking collapsed icon-rail folder switches active folder
    await user.click(within(nav).getByRole("button", { name: /已归档/ }));
    expect(
      await screen.findByRole("heading", { level: 1, name: "已归档" }),
    ).toBeInTheDocument();

    // Clicking collapsed Settings icon navigates to /settings?tab=general
    await user.click(screen.getByRole("button", { name: /^设置$/ }));
    expect(onNavigateToSettings).toHaveBeenCalledWith("general");

    // Expanding again restores expanded state and secondary badges
    await user.click(screen.getByRole("button", { name: "展开或折叠侧边栏" }));
    expect(sidebarSlot).toHaveAttribute("data-state", "expanded");
    expect(screen.getByText("凭据 · 策略")).toBeInTheDocument();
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
      within(mobileSheet).getByRole("button", { name: /系统文件夹|已加星标/ }),
    ).toBeInTheDocument();
  });
});
