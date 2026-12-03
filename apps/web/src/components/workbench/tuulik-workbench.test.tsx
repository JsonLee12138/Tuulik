import { QueryClient } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import {
  BrowserMockTransport,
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
  beforeEach(() => {
    window.localStorage.clear();
    document.documentElement.classList.remove("dark");
  });

  it("renders sidebar accounts, AI categories with Urgency badges, approvals entry, and status bar metrics", async () => {
    renderWorkbench();

    // Sidebar accounts & categories
    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    expect(await within(nav).findByText("个人主邮箱")).toBeInTheDocument();
    expect(within(nav).getByText("工程团队")).toBeInTheDocument();
    expect(within(nav).getByRole("button", { name: /验证码与安全告警/ })).toBeInTheDocument();
    expect(within(nav).getByRole("button", { name: /代码与协作动态/ })).toBeInTheDocument();
    expect(within(nav).getByRole("button", { name: /营销推广/ })).toBeInTheDocument();

    // Urgency badges (Instant / Digest / Silent)
    expect(within(nav).getAllByText("Instant").length).toBeGreaterThan(0);
    expect(within(nav).getAllByText("Digest").length).toBeGreaterThan(0);
    expect(within(nav).getAllByText("Silent").length).toBeGreaterThan(0);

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
  });

  it("supports category/search filtering, empty state recovery, and batch selection toggle", async () => {
    const user = userEvent.setup();
    renderWorkbench();

    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    const promoCategoryBtn = await within(nav).findByRole("button", { name: /营销推广/ });

    // Filter by category
    await user.click(promoCategoryBtn);
    expect(screen.getByRole("heading", { level: 1, name: "营销推广" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { level: 2, name: /双十二云主机限时/ })).toBeInTheDocument();

    // Toggle batch selection mode
    await user.click(screen.getByRole("button", { name: "批量选择" }));
    const batchBar = screen.getByRole("region", { name: "批量操作栏" });
    expect(within(batchBar).getByText("已选 0 封")).toBeInTheDocument();

    const selectAllCheckbox = within(batchBar).getByRole("checkbox", {
      name: "全选当前列表邮件",
    });
    await user.click(selectAllCheckbox);
    expect(within(batchBar).getByText("已选 1 封")).toBeInTheDocument();

    // Search with no match triggers Empty state and clears back cleanly
    const searchInput = screen.getByRole("searchbox", { name: "搜索邮件列表" });
    fireEvent.change(searchInput, { target: { value: "nomatch-xyz-999" } });
    expect(searchInput).toHaveValue("nomatch-xyz-999");
    expect(await screen.findByText("当前筛选下没有匹配的预览邮件")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "返回合并收件箱" }));
    expect(screen.getByRole("heading", { level: 1, name: "合并收件箱" })).toBeInTheDocument();
  });

  it("opens Pending Approvals sheet and AI Engine sheet with live DTO data", async () => {
    const user = userEvent.setup();
    renderWorkbench();

    await screen.findByText("待审批提案队列");

    // Open Batched Approval Review Center
    await user.click(screen.getByRole("button", { name: /待审批提案队列/ }));
    expect(
      await screen.findByText(/永久清理 90 天前已读营销邮件/),
    ).toBeInTheDocument();
    expect(screen.getByText("影响 148 项")).toBeInTheDocument();
    expect(screen.getByText("mcp:orca-agent")).toBeInTheDocument();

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
  });

  it("opens Command Palette on Cmd+K / Ctrl+K and toggles light/dark theme", async () => {
    const user = userEvent.setup();
    renderWorkbench();

    await screen.findByText("个人主邮箱");
    expect(document.documentElement.classList.contains("dark")).toBe(false);

    // Direct theme toggle button
    await user.click(screen.getByRole("button", { name: "切换为深色主题" }));
    expect(document.documentElement.classList.contains("dark")).toBe(true);
    expect(window.localStorage.getItem("tuulik.theme.preference")).toBe("dark");

    // Open command palette via Cmd+K
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    expect(
      await screen.findByPlaceholderText("输入命令、邮箱账号或 AI 分类..."),
    ).toBeInTheDocument();

    // Toggle theme back to light from command palette
    await user.click(screen.getByText("切换为浅色主题"));
    await waitFor(() => {
      expect(document.documentElement.classList.contains("dark")).toBe(false);
    });
  });

  it("displays Loading skeletons while queries are pending", () => {
    const neverResolving = new Promise<never>(() => {});
    const pendingTransport: TuulikTransport = {
      mode: "browser-mock",
      getDaemonStatus: () => neverResolving,
      listAccounts: () => neverResolving,
      listCategories: () => neverResolving,
      listPendingApprovals: () => neverResolving,
      getAiRoutingStatus: () => neverResolving,
    };

    renderWorkbench(pendingTransport);

    expect(screen.getByLabelText("邮件列表加载中")).toBeInTheDocument();
    expect(screen.getByLabelText("账号列表加载中")).toBeInTheDocument();
    expect(screen.getByText("守护进程连接中")).toBeInTheDocument();
  });

  it("displays Error state and retries transport calls cleanly", async () => {
    const user = userEvent.setup();
    const listAccounts = vi.fn().mockRejectedValue(new Error("IPC socket timeout"));
    const failingTransport: TuulikTransport = {
      mode: "tauri",
      getDaemonStatus: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      listAccounts,
      listCategories: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      listPendingApprovals: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      getAiRoutingStatus: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
    };

    renderWorkbench(failingTransport);

    expect(await screen.findByText("无法读取守护进程数据")).toBeInTheDocument();
    expect(screen.getByText("IPC socket timeout")).toBeInTheDocument();
    expect(screen.getByText("守护进程连接异常")).toBeInTheDocument();

    const callsBeforeRetry = listAccounts.mock.calls.length;
    await user.click(screen.getByRole("button", { name: "重试连接" }));

    await waitFor(() => {
      expect(listAccounts.mock.calls.length).toBeGreaterThan(callsBeforeRetry);
    });
  });
});
