import { StrictMode } from "react";
import {
  Outlet,
  RouterProvider,
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  useNavigate,
} from "@tanstack/react-router";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { AppProviders } from "@/components/providers";
import { SettingsPage } from "@/components/settings/settings-page";
import { parseSettingsTab } from "@/components/settings/settings-tabs";
import type { DataRecord } from "@/lib/utils";
import {
  clearPendingOnboardingTourReplay,
  ONBOARDING_TOUR_STORAGE_KEY,
  requestOnboardingTourReplay,
  setOnboardingTourStatus,
} from "@/lib/onboarding-tour";
import { BrowserMockTransport } from "@/services/transport";
import { TuulikWorkbench } from "./tuulik-workbench";
import { createTestQueryClient } from "@/test/render";

function renderTourWorkbench(options?: {
  autoStartOnboardingTour?: boolean;
  transport?: BrowserMockTransport;
}) {
  const queryClient = createTestQueryClient();
  const transport = options?.transport ?? new BrowserMockTransport();

  return render(
    <AppProviders queryClient={queryClient} transport={transport} defaultThemePreference="light">
      <TuulikWorkbench autoStartOnboardingTour={options?.autoStartOnboardingTour ?? true} />
    </AppProviders>,
  );
}

describe("Onboarding Tour (driver.js)", () => {
  const originalInnerWidth = window.innerWidth;

  beforeEach(() => {
    window.localStorage.clear();
    clearPendingOnboardingTourReplay();
    document.cookie = "sidebar_state=; path=/; max-age=0";
    Object.defineProperty(window, "innerWidth", {
      writable: true,
      configurable: true,
      value: 1440,
    });
  });

  afterEach(() => {
    clearPendingOnboardingTourReplay();

    for (const el of document.querySelectorAll(".driver-layer, .driver-popover")) {
      el.remove();
    }

    document.body.classList.remove(
      "driver-active",
      "driver-fade",
      "driver-simple",
      "driver-no-scroll",
    );
    Object.defineProperty(window, "innerWidth", {
      writable: true,
      configurable: true,
      value: originalInnerWidth,
    });
  });

  it("auto-starts on first launch with welcome card, renders Skip on every step, and advances without validation", async () => {
    const user = userEvent.setup();
    const view = renderTourWorkbench();

    const firstDialog = await screen.findByRole("dialog");
    expect(firstDialog).toHaveClass("driver-popover", "tuulik-tour-popover");
    expect(within(firstDialog).getByText("欢迎使用 Tuulik（风铃）")).toBeInTheDocument();
    expect(within(firstDialog).getByText("1 / 6")).toBeInTheDocument();
    expect(within(firstDialog).getByRole("button", { name: "跳过引导" })).toBeInTheDocument();

    const expectedTitles = [
      "连接你的邮箱账号",
      "风铃智能分类与分级提醒",
      "一键 AI 智能整理",
      "全局命令面板 ⌘K",
      "设置中心与随时重温",
    ];

    for (let i = 0; i < expectedTitles.length; i++) {
      const dialog = screen.getByRole("dialog");
      const nextBtn = within(dialog).getByRole("button", { name: "下一步" });
      await user.click(nextBtn);

      const updatedDialog = await screen.findByRole("dialog");
      expect(within(updatedDialog).getByText(expectedTitles[i]!)).toBeInTheDocument();
      expect(within(updatedDialog).getByText(`${i + 2} / 6`)).toBeInTheDocument();
      // Every single step including the last must show the Skip button
      expect(within(updatedDialog).getByRole("button", { name: "跳过引导" })).toBeInTheDocument();
      expect(updatedDialog.textContent).not.toMatch(
        /守护进程|Daemon|IPC|SQLite|FTS5|Tauri|Rust|WebView|Browser Mock/,
      );
    }

    // Complete tour on the final step
    const finalDialog = screen.getByRole("dialog");
    await user.click(within(finalDialog).getByRole("button", { name: "完成引导" }));

    await waitFor(() => {
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    });
    expect(window.localStorage.getItem(ONBOARDING_TOUR_STORAGE_KEY)).toBe("completed");

    // Remounting must NOT auto-start again
    view.unmount();
    renderTourWorkbench();
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("allows skipping directly on step 1 and prevents auto-start on remount", async () => {
    const user = userEvent.setup();
    const view1 = renderTourWorkbench();
    const welcomeDialog = await screen.findByRole("dialog");
    await user.click(within(welcomeDialog).getByRole("button", { name: "跳过引导" }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    });
    expect(window.localStorage.getItem(ONBOARDING_TOUR_STORAGE_KEY)).toBe("skipped");
    view1.unmount();

    const viewAfterSkip = renderTourWorkbench();
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    viewAfterSkip.unmount();
  });

  it.each([
    { label: "middle step", stepsToAdvance: 2, progressText: "3 / 6" },
    { label: "final step", stepsToAdvance: 5, progressText: "6 / 6" },
  ])(
    "allows skipping directly on the $label without validation",
    async ({ stepsToAdvance, progressText }) => {
      const user = userEvent.setup();
      const view = renderTourWorkbench();

      for (let i = 0; i < stepsToAdvance; i++) {
        const dialog = await screen.findByRole("dialog");
        expect(within(dialog).getByText(`${i + 1} / 6`)).toBeInTheDocument();
        await user.click(within(dialog).getByRole("button", { name: "下一步" }));
      }

      const targetDialog = await screen.findByRole("dialog");
      expect(await within(targetDialog).findByText(progressText)).toBeInTheDocument();
      await user.click(within(targetDialog).getByRole("button", { name: "跳过引导" }));
      await waitFor(() => {
        expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
      });
      expect(window.localStorage.getItem(ONBOARDING_TOUR_STORAGE_KEY)).toBe("skipped");
      view.unmount();
    },
  );

  it("blocks Gmail single-key shortcuts while tour is active and auto-expands collapsed sidebar", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const cleanupSpy = vi.spyOn(transport, "executeCleanup");
    const starSpy = vi.spyOn(transport, "setMessageStarred");

    const view = renderTourWorkbench({ transport });
    await screen.findByRole("list", { name: "邮件会话列表" });

    const tourDialog = await screen.findByRole("dialog");
    expect(tourDialog).toBeInTheDocument();

    // Press Gmail shortcuts 'e' and 's' while tour popover is open -> must be blocked
    await user.keyboard("es");
    expect(cleanupSpy).not.toHaveBeenCalled();
    expect(starSpy).not.toHaveBeenCalled();

    // Advance to step 2 so sidebar target is checked
    await user.click(within(tourDialog).getByRole("button", { name: "下一步" }));
    const step2Dialog = await screen.findByRole("dialog");
    expect(within(step2Dialog).getByText("连接你的邮箱账号")).toBeInTheDocument();

    // Skip tour, collapse sidebar manually, then trigger replay -> sidebar auto-expands
    await user.click(within(step2Dialog).getByRole("button", { name: "跳过引导" }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    });

    const toggleSidebarBtn = screen.getByRole("button", {
      name: "展开或折叠侧边栏",
    });

    await user.click(toggleSidebarBtn);

    const sidebarWrapper = document.querySelector('[data-slot="sidebar"]');
    expect(sidebarWrapper).toHaveAttribute("data-state", "collapsed");

    act(() => {
      requestOnboardingTourReplay();
    });

    const replayedDialog = await screen.findByRole("dialog");
    expect(within(replayedDialog).getByText("欢迎使用 Tuulik（风铃）")).toBeInTheDocument();
    await waitFor(() => {
      expect(sidebarWrapper).toHaveAttribute("data-state", "expanded");
    });

    view.unmount();
  });

  it("auto-starts cleanly under React StrictMode, preserves Skip across Next and Previous, and replays from Settings", async () => {
    const user = userEvent.setup();

    const strictView = render(
      <StrictMode>
        <AppProviders
          queryClient={createTestQueryClient()}
          transport={new BrowserMockTransport()}
          defaultThemePreference="light"
        >
          <TuulikWorkbench autoStartOnboardingTour={true} />
        </AppProviders>
      </StrictMode>,
    );

    const welcomeDialog = await screen.findByRole("dialog");
    expect(within(welcomeDialog).getByText("欢迎使用 Tuulik（风铃）")).toBeInTheDocument();
    expect(within(welcomeDialog).getByRole("button", { name: "跳过引导" })).toBeInTheDocument();

    await user.click(within(welcomeDialog).getByRole("button", { name: "下一步" }));
    const step2Dialog = await screen.findByRole("dialog");
    expect(within(step2Dialog).getByText("连接你的邮箱账号")).toBeInTheDocument();
    expect(within(step2Dialog).getByRole("button", { name: "跳过引导" })).toBeInTheDocument();

    await user.click(within(step2Dialog).getByRole("button", { name: "上一步" }));
    const backDialog = await screen.findByRole("dialog");
    expect(within(backDialog).getByText("欢迎使用 Tuulik（风铃）")).toBeInTheDocument();
    expect(within(backDialog).getByRole("button", { name: "跳过引导" })).toBeInTheDocument();
    strictView.unmount();

    // Also verify Settings -> General replay under StrictMode
    window.localStorage.clear();
    setOnboardingTourStatus("completed");

    const rootRoute = createRootRoute({
      component: () => <Outlet />,
    });

    const indexRoute = createRoute({
      getParentRoute: () => rootRoute,
      path: "/",
      component: function StrictWorkbenchRoute() {
        const navigate = useNavigate();

        return (
          <TuulikWorkbench
            autoStartOnboardingTour={false}
            onNavigateToSettings={(tab) => {
              void navigate({ to: "/settings", search: { tab } });
            }}
          />
        );
      },
    });

    const settingsRoute = createRoute({
      getParentRoute: () => rootRoute,
      path: "/settings",
      validateSearch: (search: DataRecord) => ({
        tab: parseSettingsTab(search.tab),
      }),
      component: function StrictSettingsRoute() {
        const { tab } = settingsRoute.useSearch();
        const navigate = useNavigate();

        return (
          <SettingsPage
            activeTab={tab}
            onTabChange={(nextTab) => {
              void navigate({
                to: "/settings",
                search: { tab: nextTab },
                replace: true,
              });
            }}
            onReturnToInbox={() => {
              void navigate({ to: "/" });
            }}
          />
        );
      },
    });

    const router = createRouter({
      routeTree: rootRoute.addChildren([indexRoute, settingsRoute]),
      history: createMemoryHistory({ initialEntries: ["/settings?tab=general"] }),
    });

    const strictRouterView = render(
      <StrictMode>
        <AppProviders
          queryClient={createTestQueryClient()}
          transport={new BrowserMockTransport()}
          defaultThemePreference="light"
        >
          <RouterProvider router={router} />
        </AppProviders>
      </StrictMode>,
    );

    await user.click(await screen.findByRole("button", { name: "重新查看引导" }));
    const replayedDialog = await screen.findByRole("dialog");
    expect(within(replayedDialog).getByText("欢迎使用 Tuulik（风铃）")).toBeInTheDocument();
    strictRouterView.unmount();
  });
});
