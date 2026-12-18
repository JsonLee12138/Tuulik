import { QueryClient } from "@tanstack/react-query";
import {
  Outlet,
  RouterProvider,
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  useNavigate,
} from "@tanstack/react-router";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import {
  BrowserMockTransport,
  DEFAULT_MOCK_ACCOUNTS,
  type TuulikTransport,
} from "@/services/transport";
import { SettingsPage } from "./settings-page";
import { parseSettingsTab } from "./settings-tabs";

function createTestQueryClient() {
  return new QueryClient({
    defaultOptions: {
      queries: { retry: false, gcTime: 0 },
    },
  });
}

function createSettingsTestRouter(initialEntry = "/settings") {
  const rootRoute = createRootRoute({
    component: () => <Outlet />,
  });

  const indexRoute = createRoute({
    getParentRoute: () => rootRoute,
    path: "/",
    component: () => <main>工作台主视图</main>,
  });

  const settingsRoute = createRoute({
    getParentRoute: () => rootRoute,
    path: "/settings",
    validateSearch: (search: Record<string, unknown>) => ({
      tab: parseSettingsTab(search.tab),
    }),
    component: function SettingsTestView() {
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

  const routeTree = rootRoute.addChildren([indexRoute, settingsRoute]);
  return createRouter({
    routeTree,
    history: createMemoryHistory({ initialEntries: [initialEntry] }),
  });
}

function renderSettingsRouter(
  initialEntry = "/settings",
  transport: TuulikTransport = new BrowserMockTransport(),
  queryClient: QueryClient = createTestQueryClient(),
) {
  const router = createSettingsTestRouter(initialEntry);
  const view = render(
    <AppProviders
      queryClient={queryClient}
      transport={transport}
      defaultThemePreference="light"
    >
      <RouterProvider router={router} />
    </AppProviders>,
  );
  return { ...view, router, queryClient, transport };
}

describe("Full-Page /settings Route & Panels (JSO-413)", () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  it("supports ?tab= persistence across all 7 tabs and falls back invalid tabs to general", async () => {
    const user = userEvent.setup();
    const { router } = renderSettingsRouter("/settings?tab=invalidTab");

    expect(
      await screen.findByRole("heading", { level: 1, name: "Tuulik 设置 · 通用与外观" }),
    ).toBeInTheDocument();
    expect(router.state.location.search).toEqual({ tab: "general" });

    const nav = screen.getByRole("navigation", { name: "设置菜单" });

    await user.click(within(nav).getByRole("button", { name: /邮箱账号/ }));
    expect(router.state.location.search).toEqual({ tab: "accounts" });
    expect(await screen.findByText("已连接邮箱账号")).toBeInTheDocument();

    await user.click(within(nav).getByRole("button", { name: /凭据管理/ }));
    expect(router.state.location.search).toEqual({ tab: "credentials" });
    expect(await screen.findByText("个人主邮箱 OAuth 令牌")).toBeInTheDocument();

    await user.click(within(nav).getByRole("button", { name: /AI 引擎/ }));
    expect(router.state.location.search).toEqual({ tab: "ai" });
    expect(await screen.findByText("决策模型")).toBeInTheDocument();

    await user.click(within(nav).getByRole("button", { name: /ACP 智能体/ }));
    expect(router.state.location.search).toEqual({ tab: "acp" });
    expect(
      await screen.findByText("ACP 外部智能体桥接 (Agent Client Protocol)"),
    ).toBeInTheDocument();

    await user.click(within(nav).getByRole("button", { name: /MCP 集成/ }));
    expect(router.state.location.search).toEqual({ tab: "mcp" });
    expect(
      await screen.findByText("外部 Agent MCP 与插件一键集成"),
    ).toBeInTheDocument();

    await user.click(within(nav).getByRole("button", { name: /风铃通知策略/ }));
    expect(router.state.location.search).toEqual({ tab: "notifications" });
    expect(await screen.findByText("Digest 合并摘要节奏")).toBeInTheDocument();

    await user.click(within(nav).getByRole("button", { name: /规则与 AI 记忆/ }));
    expect(router.state.location.search).toEqual({ tab: "rules" });
    expect(await screen.findByText("billing@cloudflare.com")).toBeInTheDocument();

    await user.click(within(nav).getByRole("button", { name: /分析与蒸馏/ }));
    expect(router.state.location.search).toEqual({ tab: "analytics" });
    expect(
      await screen.findByText("L0 本地硬规则拦截率（近 30 天）"),
    ).toBeInTheDocument();
  });

  it("handles General autostart loading, error+retry, switch persistence across remount, and requiresApproval alert", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport({
      autostartStatus: {
        enabled: false,
        supported: true,
        platform: "macos",
        method: "launchd (SMAppService / LaunchAgents)",
        target: "~/Library/LaunchAgents/dev.tuulik.daemon.plist",
        requiresApproval: true,
      },
    });
    const getSpy = vi.spyOn(transport, "getAutostartStatus");
    const setSpy = vi.spyOn(transport, "setAutostartEnabled");

    // 1. Loading & Error+Retry
    getSpy.mockRejectedValueOnce(new Error("launchd service unavailable"));
    const firstRender = renderSettingsRouter("/settings?tab=general", transport);

    expect(
      await screen.findByText("无法读取开机自启动状态"),
    ).toBeInTheDocument();
    expect(screen.getByText("launchd service unavailable")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "重试读取" }));

    const autostartSwitch = await screen.findByRole("switch", {
      name: "开机自启动",
    });
    expect(autostartSwitch).toHaveAttribute("aria-checked", "false");
    expect(screen.getByText("需要操作系统登录项审批")).toBeInTheDocument();
    const autostartCard = screen
      .getByText("开机自启动与后台同步")
      .closest('[data-slot="card"]') as HTMLElement;
    await user.click(
      within(autostartCard).getAllByRole("button", { name: "查看技术详情" })[0]!,
    );
    expect(within(autostartCard).getByText("macOS")).toBeInTheDocument();
    expect(
      screen.getByText("~/Library/LaunchAgents/dev.tuulik.daemon.plist"),
    ).toBeInTheDocument();

    // 2. Toggle switch on -> persists in BrowserMockTransport across fresh query client & remount
    await user.click(autostartSwitch);
    await waitFor(() => {
      expect(setSpy).toHaveBeenCalledWith({ enabled: true });
    });
    await waitFor(() => {
      expect(autostartSwitch).toHaveAttribute("aria-checked", "true");
    });
    expect(await screen.findByText("已开启开机自启动")).toBeInTheDocument();

    firstRender.unmount();

    renderSettingsRouter("/settings?tab=general", transport, createTestQueryClient());
    const remountedSwitch = await screen.findByRole("switch", {
      name: "开机自启动",
    });
    expect(remountedSwitch).toHaveAttribute("aria-checked", "true");
  });

  it("handles General CLI install card lifecycle, PATH guidance, shadow alert, and zh-CN/en labels without low-level jargon", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport({
      cliInstallStatus: {
        installed: false,
        inPath: false,
        supported: true,
        platform: "linux",
        channel: "dev",
        commandName: "tuulik-dev",
        installPath: null,
        targetPath: "/home/alex/.local/bin/tuulik-dev",
        shadowedBy: "/usr/bin/tuulik-dev",
        unavailableReason: null,
      },
    });
    const installSpy = vi.spyOn(transport, "installCliCommand");
    const uninstallSpy = vi.spyOn(transport, "uninstallCliCommand");

    renderSettingsRouter("/settings?tab=general", transport);

    expect(await screen.findByText("命令行工具")).toBeInTheDocument();
    expect(await screen.findByText("终端命令：tuulik-dev")).toBeInTheDocument();
    expect(
      screen.getByText("检测到同名命令优先级冲突"),
    ).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "安装命令行工具" }));
    await waitFor(() => {
      expect(installSpy).toHaveBeenCalledTimes(1);
    });
    expect(await screen.findByText("命令行工具已安装")).toBeInTheDocument();
    expect(
      screen.getByText("命令行目录尚未加入当前 PATH"),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/export PATH="\/home\/alex\/.local\/bin:\$PATH"/),
    ).toBeInTheDocument();

    // Language switch to en
    await user.click(screen.getByRole("button", { name: /English/ }));
    expect(await screen.findByText("Command-Line Tool")).toBeInTheDocument();
    expect(
      screen.getByText("CLI directory is not yet active in PATH"),
    ).toBeInTheDocument();

    // Switch back to zh-CN and uninstall
    await user.click(screen.getByRole("button", { name: /简体中文/ }));
    await user.click(await screen.findByRole("button", { name: "卸载" }));
    await waitFor(() => {
      expect(uninstallSpy).toHaveBeenCalledTimes(1);
    });
    expect(await screen.findByText("命令行工具已卸载")).toBeInTheDocument();
    expect(document.body.textContent).not.toMatch(
      /守护进程|tuulik-daemon|WebView|Tauri|Rust|CSP/,
    );
  });

  it("clears previous install/uninstall error alerts when invoking the opposite action", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport({
      cliInstallStatus: {
        installed: true,
        inPath: true,
        supported: true,
        platform: "macos",
        channel: "dev",
        commandName: "tuulik-dev",
        installPath: "/usr/local/bin/tuulik-dev",
        targetPath: "/usr/local/bin/tuulik-dev",
        shadowedBy: null,
        unavailableReason: null,
      },
    });
    vi.spyOn(transport, "uninstallCliCommand").mockRejectedValueOnce(
      new Error("permission denied"),
    );

    renderSettingsRouter("/settings?tab=general", transport);

    await user.click(await screen.findByRole("button", { name: "卸载" }));
    await waitFor(() => {
      expect(
        Array.from(document.querySelectorAll('[data-slot="alert-title"]')).some(
          (el) => el.textContent === "命令行工具操作失败",
        ),
      ).toBe(true);
    });

    await user.click(screen.getByRole("button", { name: "重新注册" }));
    await waitFor(() => {
      expect(
        Array.from(document.querySelectorAll('[data-slot="alert-title"]')).some(
          (el) => el.textContent === "命令行工具操作失败",
        ),
      ).toBe(false);
    });
  });

  it("displays connected accounts and deletes account with secondary confirmation dialog and query refresh", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const deleteSpy = vi.spyOn(transport, "deleteAccount");
    const { queryClient } = renderSettingsRouter("/settings?tab=accounts", transport);
    const invalidateSpy = vi.spyOn(queryClient, "invalidateQueries");

    const accountList = await screen.findByRole("list", {
      name: "已连接邮箱账号列表",
    });
    expect(within(accountList).getByText("个人主邮箱")).toBeInTheDocument();
    expect(within(accountList).getByText("alex.chen@gmail.com")).toBeInTheDocument();
    expect(within(accountList).getByText("国内通知")).toBeInTheDocument();
    expect(within(accountList).getByText("浏览器授权登录")).toBeInTheDocument();

    // Click Delete Account on 284910382@qq.com -> secondary confirmation dialog
    await user.click(
      screen.getByRole("button", { name: "删除账号：284910382@qq.com" }),
    );
    const confirmDialog = await screen.findByRole("alertdialog");
    expect(within(confirmDialog).getByText("确认删除邮箱账号")).toBeInTheDocument();

    // Cancel must not call deleteAccount
    await user.click(within(confirmDialog).getByRole("button", { name: "取消" }));
    expect(deleteSpy).not.toHaveBeenCalled();

    // Reopen and confirm deletion
    await user.click(
      screen.getByRole("button", { name: "删除账号：284910382@qq.com" }),
    );
    const secondDialog = await screen.findByRole("alertdialog");
    await user.click(
      within(secondDialog).getByRole("button", { name: "确认删除账号" }),
    );

    await waitFor(() => {
      expect(deleteSpy).toHaveBeenCalledWith({ accountId: "acc-qq-archive" });
    });
    await waitFor(() => {
      expect(within(accountList).queryByText("284910382@qq.com")).not.toBeInTheDocument();
    });
    expect(invalidateSpy).toHaveBeenCalledWith({
      queryKey: ["tuulik", "messages"],
    });
    expect(invalidateSpy).toHaveBeenCalledWith({
      queryKey: ["tuulik", "folder-counts"],
    });
  });

  it("returns to inbox on Esc when idle, and never hijacks Esc when dialog, popover, input, or textarea is active", async () => {
    const user = userEvent.setup();

    // 1. Open AddAccountDialog inside /settings?tab=accounts -> Esc closes dialog, stays on /settings
    const { router } = renderSettingsRouter("/settings?tab=accounts");
    await screen.findByText("已连接邮箱账号");

    await user.click(screen.getByRole("button", { name: "添加新账号" }));
    expect(await screen.findByRole("dialog")).toBeInTheDocument();

    await user.keyboard("{Escape}");
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    });
    expect(router.state.location.pathname).toBe("/settings");

    // 2. Focus an input on Credentials tab -> Esc must NOT navigate away
    const nav = screen.getByRole("navigation", { name: "设置菜单" });
    await user.click(within(nav).getByRole("button", { name: /凭据管理/ }));
    const credIdInput = await screen.findByLabelText("凭据标识（ID）");
    act(() => {
      credIdInput.focus();
    });
    fireEvent.keyDown(credIdInput, { key: "Escape" });
    expect(router.state.location.pathname).toBe("/settings");

    // 3. Focus a textarea and a select on AI Engine tab -> Esc must NOT navigate away
    await user.click(within(nav).getByRole("button", { name: /AI 引擎/ }));
    const promptTextarea = await screen.findByLabelText("全局分类与提醒偏好说明");
    act(() => {
      promptTextarea.focus();
    });
    fireEvent.keyDown(promptTextarea, { key: "Escape" });
    expect(router.state.location.pathname).toBe("/settings");

    const decisionCredentialSelect = screen.getByRole("combobox", {
      name: "System 1 关联凭据",
    });
    act(() => {
      decisionCredentialSelect.focus();
    });
    fireEvent.keyDown(decisionCredentialSelect, { key: "Escape" });
    expect(router.state.location.pathname).toBe("/settings");

    // 4. Focus a contentEditable region -> Esc must NOT navigate away
    const editableDiv = document.createElement("div");
    editableDiv.setAttribute("contenteditable", "true");
    editableDiv.tabIndex = 0;
    document.body.appendChild(editableDiv);
    try {
      act(() => {
        editableDiv.focus();
      });
      fireEvent.keyDown(editableDiv, { key: "Escape" });
      expect(router.state.location.pathname).toBe("/settings");
    } finally {
      editableDiv.remove();
    }

    // 5. Open popover-content sentinel -> Esc must NOT navigate away
    const popoverMarker = document.createElement("div");
    popoverMarker.setAttribute("data-slot", "popover-content");
    document.body.appendChild(popoverMarker);
    try {
      act(() => {
        (document.activeElement as HTMLElement | null)?.blur?.();
      });
      fireEvent.keyDown(window, { key: "Escape" });
      expect(router.state.location.pathname).toBe("/settings");
    } finally {
      popoverMarker.remove();
    }

    // 6. Idle focus -> Esc navigates cleanly back to "/"
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/");
    });
    expect(await screen.findByText("工作台主视图")).toBeInTheDocument();
  });

  it("defers getAiRoutingStatus and getDaemonStatus queries unless ai or rules tab is active", async () => {
    const transport = new BrowserMockTransport();
    const aiSpy = vi.spyOn(transport, "getAiRoutingStatus");
    const daemonSpy = vi.spyOn(transport, "getDaemonStatus");

    renderSettingsRouter("/settings?tab=general", transport);
    expect(
      await screen.findByText("开机自启动与后台同步"),
    ).toBeInTheDocument();
    expect(aiSpy).not.toHaveBeenCalled();
    expect(daemonSpy).not.toHaveBeenCalled();
    expect(document.body.textContent).not.toMatch(
      /守护进程|tuulik-daemon|WebView|Tauri|Rust|CSP/,
    );
  });

  it("renders breeze pull-refresh sound switch enabled by default and persists toggle in localStorage", async () => {
    const user = userEvent.setup();
    const firstRender = renderSettingsRouter("/settings?tab=general");

    const soundSwitch = await screen.findByRole("switch", {
      name: "下拉刷新风铃声效",
    });
    expect(soundSwitch).toHaveAttribute("aria-checked", "true");

    await user.click(soundSwitch);
    expect(soundSwitch).toHaveAttribute("aria-checked", "false");
    expect(window.localStorage.getItem("tuulik.breezePullSoundEnabled")).toBe(
      "false",
    );

    firstRender.unmount();

    renderSettingsRouter("/settings?tab=general");
    const remountedSwitch = await screen.findByRole("switch", {
      name: "下拉刷新风铃声效",
    });
    expect(remountedSwitch).toHaveAttribute("aria-checked", "false");
  });

  it("switches interface language between zh-CN and en, persists to localStorage, and updates document lang", async () => {
    const user = userEvent.setup();
    const firstRender = renderSettingsRouter("/settings?tab=general");

    expect(await screen.findByText("界面语言")).toBeInTheDocument();
    const systemButton = screen.getByRole("button", {
      name: /跟随系统.*自动匹配当前操作系统首选语言/,
    });
    const zhButton = screen.getByRole("button", { name: /简体中文/ });
    const enButton = screen.getByRole("button", { name: /English/ });
    expect(systemButton).toHaveAttribute("aria-pressed", "true");
    expect(zhButton).toHaveAttribute("aria-pressed", "false");
    expect(enButton).toHaveAttribute("aria-pressed", "false");
    expect(document.documentElement.lang).toBe("zh-CN");

    await user.click(enButton);
    expect(await screen.findByText("Interface Language")).toBeInTheDocument();
    expect(enButton).toHaveAttribute("aria-pressed", "true");
    expect(zhButton).toHaveAttribute("aria-pressed", "false");
    expect(window.localStorage.getItem("tuulik.locale")).toBe("en");
    expect(document.documentElement.lang).toBe("en");

    firstRender.unmount();
    const { setAppLanguage, readStoredLanguage } = await import("@/lib/i18n");
    expect(readStoredLanguage()).toBe("en");
    setAppLanguage(readStoredLanguage());

    renderSettingsRouter("/settings?tab=general");
    expect(await screen.findByText("Interface Language")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /English/ })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
  });

  it("binds accounts sync buttons to live syncStatus and omits fake completion toast", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport({
      accounts: [
        {
          ...DEFAULT_MOCK_ACCOUNTS[0]!,
          syncStatus: "idle",
        },
        {
          ...DEFAULT_MOCK_ACCOUNTS[1]!,
          syncStatus: "syncing",
        },
      ],
    });
    const syncSpy = vi.spyOn(transport, "triggerAccountSync");

    renderSettingsRouter("/settings?tab=accounts", transport);

    expect(await screen.findByText("已连接邮箱账号")).toBeInTheDocument();
    const syncAllBtn = await screen.findByRole("button", { name: "全部同步" });
    expect(syncAllBtn).toBeDisabled();

    const syncingRowBtn = screen.getByRole("button", {
      name: `立即同步：${DEFAULT_MOCK_ACCOUNTS[1]!.email}`,
    });
    expect(syncingRowBtn).toBeDisabled();

    const idleRowBtn = screen.getByRole("button", {
      name: `立即同步：${DEFAULT_MOCK_ACCOUNTS[0]!.email}`,
    });
    expect(idleRowBtn).not.toBeDisabled();
    await user.click(idleRowBtn);

    await waitFor(() => {
      expect(syncSpy).toHaveBeenCalledWith({
        accountId: DEFAULT_MOCK_ACCOUNTS[0]!.id,
      });
    });
    expect(screen.queryByText(/同步完成/)).not.toBeInTheDocument();
    expect(screen.queryByText(/新拉取 0 封/)).not.toBeInTheDocument();
  });

  it("switches settings page header, navigation labels, and tab descriptions between zh-CN and en", async () => {
    const { setAppLanguage } = await import("@/lib/i18n");
    try {
      setAppLanguage("en");
      renderSettingsRouter("/settings?tab=accounts");
      expect(
        await screen.findByRole("heading", { level: 1, name: /Tuulik Settings · Mail Accounts/ }),
      ).toBeInTheDocument();
      expect(screen.getByRole("button", { name: /Back to Inbox/ })).toBeInTheDocument();
      expect(screen.getByRole("navigation", { name: "Settings menu" })).toBeInTheDocument();
      expect(
        screen.getByText(/Check connected mailbox statuses/),
      ).toBeInTheDocument();
    } finally {
      setAppLanguage("zh-CN");
    }
  });

  it("renders scrollable desktop settings sidebar container and overflow-safe dialog/sheet primitives", async () => {
    renderSettingsRouter("/settings?tab=general");
    const nav = await screen.findByRole("navigation", { name: "设置菜单" });
    const aside = nav.closest("aside");
    expect(aside).not.toBeNull();
    expect(aside!.className).toContain("md:flex");
    expect(aside!.className).toContain("md:h-full");
    expect(aside!.className).toContain("md:min-h-0");
    expect(aside!.className).toContain("md:flex-col");
    expect(aside!.className).toContain("md:overflow-hidden");
    expect(nav.className).toContain("md:min-h-0");
    expect(nav.className).toContain("md:flex-1");
    expect(nav.className).toContain("md:overflow-y-auto");

    const { Dialog, DialogBody, DialogContent } = await import("@/components/ui/dialog");
    const { Sheet, SheetContent } = await import("@/components/ui/sheet");
    render(
      <>
        <Dialog open>
          <DialogContent>
            <DialogBody>Dialog body</DialogBody>
          </DialogContent>
        </Dialog>
        <Sheet open>
          <SheetContent>Sheet body</SheetContent>
        </Sheet>
      </>,
    );
    const dialogPopup = document.querySelector('[data-slot="dialog-content"]');
    const dialogBody = document.querySelector('[data-slot="dialog-body"]');
    const sheetPopup = document.querySelector('[data-slot="sheet-content"]');
    expect(dialogPopup?.className).toContain("max-h-[88svh]");
    expect(dialogPopup?.className).toContain("overflow-hidden");
    expect(dialogBody?.className).toContain("overflow-y-auto");
    expect(sheetPopup?.className).toContain("overflow-hidden");
  });

  it("lists external MCP integrations and supports install and uninstall in MCP tab", async () => {
    const user = userEvent.setup();
    renderSettingsRouter("/settings?tab=mcp");

    expect(
      await screen.findByText("外部 Agent MCP 与插件一键集成"),
    ).toBeInTheDocument();

    // Supported MCP Tools panel is collapsed by default and toggles open/closed
    const toolsToggle = screen.getByTestId("mcp-tools-toggle");
    expect(toolsToggle).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByText("list_accounts")).not.toBeInTheDocument();

    await user.click(toolsToggle);
    expect(toolsToggle).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByText("list_accounts")).toBeInTheDocument();
    expect(screen.getByText("classify_messages")).toBeInTheDocument();
    expect(screen.getByText("expunge_messages")).toBeInTheDocument();

    await user.click(toolsToggle);
    expect(toolsToggle).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByText("list_accounts")).not.toBeInTheDocument();

    const agyCard = await screen.findByTestId("mcp-client-agy");
    expect(within(agyCard).getByText("Antigravity CLI")).toBeInTheDocument();
    expect(screen.queryByTestId("mcp-client-cursor")).not.toBeInTheDocument();

    await user.click(within(agyCard).getByRole("button", { name: /安装 MCP 与技能/ }));
    expect(await within(agyCard).findByText("已集成")).toBeInTheDocument();

    await user.click(within(agyCard).getByRole("button", { name: /安全移除/ }));
    await waitFor(() => {
      expect(within(agyCard).queryByText("已集成")).not.toBeInTheDocument();
    });
  });
});
