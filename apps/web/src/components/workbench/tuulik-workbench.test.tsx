import { QueryClient } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import { THEME_STORAGE_KEY } from "@/lib/theme";
import {
  BrowserMockTransport,
  DEFAULT_MOCK_ACCOUNTS,
  DEFAULT_MOCK_AI_ROUTING,
  DEFAULT_MOCK_APPROVALS,
  DEFAULT_MOCK_CATEGORIES,
  DEFAULT_MOCK_CREDENTIALS,
  DEFAULT_MOCK_DAEMON_STATUS,
  type TuulikTransport,
} from "@/services/transport";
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

function renderWorkbench(transport: TuulikTransport = new BrowserMockTransport()) {
  const queryClient = createTestQueryClient();
  return render(
    <AppProviders
      queryClient={queryClient}
      transport={transport}
      defaultThemePreference="light"
    >
      <TuulikWorkbench />
    </AppProviders>,
  );
}

describe("TuulikWorkbench Phase 1B Shell", () => {
  const originalInnerWidth = window.innerWidth;

  beforeEach(() => {
    window.localStorage.clear();
    document.documentElement.classList.remove("dark");
    Object.defineProperty(window, "innerWidth", {
      writable: true,
      configurable: true,
      value: 1440,
    });
  });

  afterEach(() => {
    Object.defineProperty(window, "innerWidth", {
      writable: true,
      configurable: true,
      value: originalInnerWidth,
    });
  });

  it("renders sidebar accounts (with screen-reader sync status), AI categories, semantic list, and status bar metrics", async () => {
    renderWorkbench();

    // Sidebar accounts & categories
    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    expect(await within(nav).findByText("个人主邮箱")).toBeInTheDocument();
    expect(within(nav).getByText("工程团队")).toBeInTheDocument();
    expect(within(nav).getAllByText("IDLE 保活").length).toBeGreaterThan(0);
    expect(within(nav).getByText("同步中")).toBeInTheDocument();
    expect(within(nav).getByRole("button", { name: /验证码与安全告警/ })).toBeInTheDocument();
    expect(within(nav).getByRole("button", { name: /代码与协作动态/ })).toBeInTheDocument();
    expect(within(nav).getByRole("button", { name: /营销推广/ })).toBeInTheDocument();

    // Urgency badges (Instant / Digest / Silent)
    expect(within(nav).getAllByText("Instant").length).toBeGreaterThan(0);
    expect(within(nav).getAllByText("Digest").length).toBeGreaterThan(0);
    expect(within(nav).getAllByText("Silent").length).toBeGreaterThan(0);

    // Semantic list (no listbox/option nested-interactive violation) and aria-current on active message button
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
    const messageList = screen.getByRole("list", { name: "邮件会话列表" });
    const activeMessageBtn = within(messageList).getByRole("button", { current: true });
    expect(activeMessageBtn).toHaveTextContent("登录校验验证码 849216");

    // Pending approvals entry & badge
    expect(screen.getByRole("button", { name: /待审批提案队列/ })).toBeInTheDocument();

    // Bottom status bar daemon & AI routing indicators
    const statusBar = screen.getByLabelText("守护进程与 AI 路由状态条");
    expect(within(statusBar).getByText("守护进程在线")).toBeInTheDocument();
    expect(within(statusBar).getByText("v0.1.0-phase1")).toBeInTheDocument();
    expect(within(statusBar).getByText("28.4 MB RSS")).toBeInTheDocument();
    expect(within(statusBar).getByText("L0 74.2%")).toBeInTheDocument();
    expect(within(statusBar).getByText(/418 次调用/)).toBeInTheDocument();
  });

  it("renders right reading pane with remote-image blocked banner and strict least-privilege sandboxed iframe", async () => {
    renderWorkbench();

    await screen.findByText("个人主邮箱");

    // Remote image blocked security banner
    const banner = screen.getByLabelText("远程图片已阻断提示");
    expect(banner).toHaveTextContent("已默认阻断远程图片与 1×1 追踪像素");
    expect(within(banner).getByRole("button", { name: "加载远程图片" })).toBeInTheDocument();

    // Strict least-privilege <iframe sandbox="" ... />
    const iframe = screen.getByTitle(/安全沙盒邮件正文：/);
    expect(iframe.tagName).toBe("IFRAME");
    expect(iframe.getAttribute("sandbox")).toBe("");
    expect(iframe.getAttribute("sandbox")).not.toContain("allow-scripts");
    expect(iframe.getAttribute("sandbox")).not.toContain("allow-same-origin");
    expect(iframe.getAttribute("srcdoc")).toContain("849216");
    expect(iframe.getAttribute("srcdoc")).toContain("base-uri 'none'");
    expect(iframe.getAttribute("srcdoc")).toContain("form-action 'none'");
  });

  it("supports category/search filtering via user.type and prunes hidden batch selections across filter transitions", async () => {
    const user = userEvent.setup();
    renderWorkbench();

    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    await within(nav).findByRole("button", { name: /营销推广/ });

    // Enter batch mode in Unified Inbox and select all 6 visible messages
    await user.click(screen.getByRole("button", { name: "批量选择" }));
    const batchBar = screen.getByRole("region", { name: "批量操作栏" });
    const selectAllCheckbox = within(batchBar).getByRole("checkbox", {
      name: "全选当前列表邮件",
    });
    await user.click(selectAllCheckbox);
    expect(within(batchBar).getByText("已选 6 封")).toBeInTheDocument();

    // Switching to another category must clear hidden selections ("what you see is what you act on")
    await user.click(within(nav).getByRole("button", { name: /营销推广/ }));
    expect(screen.getByRole("heading", { level: 1, name: "营销推广" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { level: 2, name: /双十二云主机限时/ })).toBeInTheDocument();
    expect(within(batchBar).getByText("已选 0 封")).toBeInTheDocument();

    // Select the 1 visible promo message, then filter it away via user.type in search input
    await user.click(
      within(batchBar).getByRole("checkbox", { name: "全选当前列表邮件" }),
    );
    expect(within(batchBar).getByText("已选 1 封")).toBeInTheDocument();

    const searchInput = screen.getByRole("searchbox", { name: "搜索邮件列表" });
    // Focus directly in jsdom where all elements default to rect (0,0,0,0) and react-resizable-panels'
    // window pointerdown hit-test intercepts pointer clicks at (0,0).
    act(() => {
      searchInput.focus();
    });
    await user.type(searchInput, "nomatch-xyz-999", { skipClick: true });
    expect(searchInput).toHaveValue("nomatch-xyz-999");
    expect(within(batchBar).getByText("已选 0 封")).toBeInTheDocument();
    expect(await screen.findByText("当前筛选下没有匹配的预览邮件")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "返回合并收件箱" }));
    expect(screen.getByRole("heading", { level: 1, name: "合并收件箱" })).toBeInTheDocument();
    expect(within(batchBar).getByText("已选 0 封")).toBeInTheDocument();
  });

  it("opens Pending Approvals sheet and AI Engine sheet with live DTO data", async () => {
    const user = userEvent.setup();
    renderWorkbench();

    await screen.findByText("待审批提案队列");

    // Open Batched Approval Review Center (verifies camelCase enums and nullable scheduledWindow)
    await user.click(screen.getByRole("button", { name: /待审批提案队列/ }));
    expect(
      await screen.findByText(/永久清理 90 天前已读营销邮件/),
    ).toBeInTheDocument();
    expect(screen.getByText("影响 148 项")).toBeInTheDocument();
    expect(screen.getByText("MCP 客户端")).toBeInTheDocument();
    expect(screen.getByText("计划窗：待分配审阅窗口")).toBeInTheDocument();

    // Close via Escape, then open AI Engine panel
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: /AI 引擎与规则蒸馏/ }));
    expect(
      await screen.findByText("L1 DecisionSlot · System 1 快速决策"),
    ).toBeInTheDocument();
    expect(
      screen.getByText("L2 GenerativeSlot · System 2 生成式模型"),
    ).toBeInTheDocument();
    expect(screen.getByText("近 30 天 L0 本地规则拦截率")).toBeInTheDocument();

    // Close via Escape, then open Settings > Credentials sheet from sidebar
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: /设置/ }));
    expect(await screen.findByRole("tab", { name: "凭据管理" })).toBeInTheDocument();
    expect(await screen.findByRole("heading", { level: 3, name: "已配置凭据" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { level: 3, name: "新增加密凭据" })).toBeInTheDocument();
    expect(await screen.findByText("个人主邮箱 OAuth 令牌")).toBeInTheDocument();

    // Switch to Appearance tab, close sheet, reopen -> controlled Tabs resets cleanly to default "凭据管理"
    await user.click(screen.getByRole("tab", { name: "外观与偏好" }));
    expect(await screen.findByText("界面主题")).toBeInTheDocument();
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: /设置/ }));
    expect(await screen.findByRole("heading", { level: 3, name: "已配置凭据" })).toBeInTheDocument();
  });

  it("handles Cmd/Ctrl+K with IME/modifier/repeat guards and toggles light/dark theme", async () => {
    const user = userEvent.setup();
    renderWorkbench();

    await screen.findByText("个人主邮箱");
    expect(document.documentElement.classList.contains("dark")).toBe(false);

    // Direct theme toggle button
    await user.click(screen.getByRole("button", { name: "切换为深色主题" }));
    expect(document.documentElement.classList.contains("dark")).toBe(true);
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe("dark");

    // Guarded chords must NOT open command palette
    fireEvent.keyDown(window, { key: "k", metaKey: true, shiftKey: true });
    expect(
      screen.queryByPlaceholderText("输入命令、邮箱账号或 AI 分类..."),
    ).not.toBeInTheDocument();

    fireEvent.keyDown(window, { key: "k", metaKey: true, altKey: true });
    expect(
      screen.queryByPlaceholderText("输入命令、邮箱账号或 AI 分类..."),
    ).not.toBeInTheDocument();

    fireEvent.keyDown(window, { key: "k", ctrlKey: true, isComposing: true });
    expect(
      screen.queryByPlaceholderText("输入命令、邮箱账号或 AI 分类..."),
    ).not.toBeInTheDocument();

    fireEvent.keyDown(window, { key: "k", metaKey: true, repeat: true });
    expect(
      screen.queryByPlaceholderText("输入命令、邮箱账号或 AI 分类..."),
    ).not.toBeInTheDocument();

    // Ctrl+K opens command palette cleanly
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    expect(
      await screen.findByPlaceholderText("输入命令、邮箱账号或 AI 分类..."),
    ).toBeInTheDocument();

    // Toggle theme back to light from command palette
    await user.click(screen.getByText("切换为浅色主题"));
    await waitFor(() => {
      expect(document.documentElement.classList.contains("dark")).toBe(false);
    });

    // Open Settings > Credentials from command palette
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    await user.click(await screen.findByText("打开设置与凭据管理"));
    expect(await screen.findByRole("tab", { name: "凭据管理" })).toBeInTheDocument();
  });

  it("renders camelCase authExpired sync status cleanly in sidebar", async () => {
    const baseAccount = DEFAULT_MOCK_ACCOUNTS[0];
    expect(baseAccount).toBeDefined();
    if (!baseAccount) {
      throw new Error("Expected DEFAULT_MOCK_ACCOUNTS[0]");
    }
    const transport = new BrowserMockTransport({
      accounts: [
        {
          ...baseAccount,
          syncStatus: "authExpired",
        },
      ],
    });

    renderWorkbench(transport);
    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    expect(await within(nav).findByText("需重新授权")).toBeInTheDocument();
  });

  it("shows Phase 2 placeholder instead of hardcoded fake emails when running on Tauri transport", async () => {
    const tauriTransport: TuulikTransport = {
      mode: "tauri",
      getDaemonStatus: vi.fn().mockResolvedValue(DEFAULT_MOCK_DAEMON_STATUS),
      listAccounts: vi.fn().mockResolvedValue(DEFAULT_MOCK_ACCOUNTS),
      listCategories: vi.fn().mockResolvedValue(DEFAULT_MOCK_CATEGORIES),
      listPendingApprovals: vi.fn().mockResolvedValue(DEFAULT_MOCK_APPROVALS),
      getAiRoutingStatus: vi.fn().mockResolvedValue(DEFAULT_MOCK_AI_ROUTING),
      listCredentials: vi.fn().mockResolvedValue(DEFAULT_MOCK_CREDENTIALS),
      saveCredential: vi.fn().mockResolvedValue(DEFAULT_MOCK_CREDENTIALS[0]),
      deleteCredential: vi.fn().mockResolvedValue({ deleted: true }),
    };

    renderWorkbench(tauriTransport);

    expect(await screen.findByText("等待 Phase 2 邮件引擎接入")).toBeInTheDocument();
    expect(screen.queryByText(/登录校验验证码 849216/)).not.toBeInTheDocument();
    expect(screen.getByText("Tauri IPC")).toBeInTheDocument();
  });

  it("switches between message list and reading pane on narrow mobile viewports", async () => {
    const user = userEvent.setup();
    Object.defineProperty(window, "innerWidth", {
      writable: true,
      configurable: true,
      value: 390,
    });

    renderWorkbench();

    await screen.findByRole("list", { name: "邮件会话列表" });
    expect(screen.queryByTitle(/安全沙盒邮件正文：/)).not.toBeInTheDocument();

    // Clicking a message navigates to the reading pane with a back button
    await user.click(screen.getByRole("button", { name: /登录校验验证码 849216/ }));
    expect(await screen.findByTitle(/安全沙盒邮件正文：/)).toBeInTheDocument();

    // Clicking back returns to the list pane
    await user.click(screen.getByRole("button", { name: "返回列表" }));
    expect(await screen.findByRole("list", { name: "邮件会话列表" })).toBeInTheDocument();
  });

  it("displays Loading skeletons while queries are pending without React act warnings", async () => {
    const neverResolving = new Promise<never>(() => {});
    const pendingTransport: TuulikTransport = {
      mode: "browser-mock",
      getDaemonStatus: () => neverResolving,
      listAccounts: () => neverResolving,
      listCategories: () => neverResolving,
      listPendingApprovals: () => neverResolving,
      getAiRoutingStatus: () => neverResolving,
      listCredentials: () => neverResolving,
      saveCredential: () => neverResolving,
      deleteCredential: () => neverResolving,
    };

    renderWorkbench(pendingTransport);

    await act(async () => {
      await Promise.resolve();
    });

    expect(screen.getByLabelText("邮件列表加载中")).toBeInTheDocument();
    expect(screen.getByLabelText("账号列表加载中")).toBeInTheDocument();
    expect(screen.getByText("守护进程连接中")).toBeInTheDocument();
  });

  it("displays Error state, guards stale status bar metrics, and retries via query invalidation", async () => {
    const user = userEvent.setup();
    const listAccounts = vi.fn().mockRejectedValue(new Error("IPC socket timeout"));
    const failingTransport: TuulikTransport = {
      mode: "tauri",
      getDaemonStatus: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      listAccounts,
      listCategories: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      listPendingApprovals: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      getAiRoutingStatus: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      listCredentials: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      saveCredential: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      deleteCredential: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
    };

    renderWorkbench(failingTransport);

    expect(await screen.findByText("无法读取守护进程数据")).toBeInTheDocument();
    expect(screen.getByText("IPC socket timeout")).toBeInTheDocument();

    const statusBar = screen.getByLabelText("守护进程与 AI 路由状态条");
    expect(within(statusBar).getByText("守护进程连接异常")).toBeInTheDocument();
    expect(within(statusBar).getByText("AI 路由异常")).toBeInTheDocument();
    expect(within(statusBar).queryByText(/待审批/)).not.toBeInTheDocument();

    const callsBeforeRetry = listAccounts.mock.calls.length;
    await user.click(screen.getByRole("button", { name: "重试连接" }));

    await waitFor(() => {
      expect(listAccounts.mock.calls.length).toBeGreaterThan(callsBeforeRetry);
    });
  });
});
