import { StrictMode } from "react";
import { QueryClient } from "@tanstack/react-query";
import {
  RouterProvider,
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  Outlet,
} from "@tanstack/react-router";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import {
  NotificationNavigationProvider,
  type NotificationEventListener,
} from "@/contexts/notification-navigation";
import {
  useDaemonEvents,
  type DaemonEventListener,
} from "@/hooks/use-daemon-events";
import { THEME_STORAGE_KEY } from "@/lib/theme";
import { setAutoLoadRemoteImages } from "@/lib/remote-images-preference";
import { i18n } from "@/lib/i18n";
import { useCreateAccount } from "@/services/queries/accounts";
import { tuulikQueryKeys } from "@/services/queries/workbench";
import {
  BrowserMockTransport,
  DEFAULT_MOCK_ACCOUNTS,
  DEFAULT_MOCK_AI_ROUTING,
  DEFAULT_MOCK_APPROVALS,
  DEFAULT_MOCK_CATEGORIES,
  DEFAULT_MOCK_CREDENTIALS,
  DEFAULT_MOCK_DAEMON_STATUS,
  type DaemonEventPayload,
  type ListMessagesResult,
  type NotificationNavigationEvent,
  type TuulikTransport,
} from "@/services/transport";
import { GlobalApprovalDialogHost } from "./approval-confirm-dialog";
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

function renderWorkbench(
  transport: TuulikTransport = new BrowserMockTransport(),
  onNavigateToSettings?: (tab: string) => void,
) {
  const queryClient = createTestQueryClient();
  return render(
    <AppProviders
      queryClient={queryClient}
      transport={transport}
      defaultThemePreference="light"
    >
      <TuulikWorkbench onNavigateToSettings={onNavigateToSettings} />
    </AppProviders>,
  );
}

describe("TuulikWorkbench Phase 2 All Mail & Sandbox", () => {
  const originalInnerWidth = window.innerWidth;

  beforeEach(() => {
    window.localStorage.clear();
    setAutoLoadRemoteImages(true);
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

  it("renders sidebar accounts, AI categories, real list_messages inbox, and status bar metrics", async () => {
    renderWorkbench();

    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    expect(await within(nav).findByText("个人主邮箱")).toBeInTheDocument();
    expect(within(nav).getByText("工程团队")).toBeInTheDocument();
    expect(within(nav).getAllByText("已连接").length).toBeGreaterThan(0);
    expect(within(nav).queryByText(/IDLE/)).not.toBeInTheDocument();
    expect(within(nav).getByText("同步中")).toBeInTheDocument();
    expect(within(nav).getByRole("button", { name: "添加账号" })).toBeInTheDocument();

    expect(within(nav).getAllByText("Instant").length).toBeGreaterThan(0);
    expect(within(nav).getAllByText("Digest").length).toBeGreaterThan(0);
    expect(within(nav).getAllByText("Silent").length).toBeGreaterThan(0);

    // Semantic list driven by list_messages (page size 40 loads all 14 mock inbox items on page 1)
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
    const messageList = await screen.findByRole("list", { name: "邮件会话列表" });
    const activeMessageBtn = within(messageList).getByRole("button", { current: true });
    expect(activeMessageBtn).toHaveTextContent("登录校验验证码 849216");
    expect(screen.queryByRole("button", { name: "加载更多邮件" })).not.toBeInTheDocument();

    // Status bar metrics: no daemon online / RSS / IPC jargon in healthy state
    const statusBar = screen.getByLabelText("工作台状态条");
    expect(within(statusBar).queryByText("守护进程在线")).not.toBeInTheDocument();
    expect(within(statusBar).queryByText(/RSS/)).not.toBeInTheDocument();
    expect(within(statusBar).getByText("v0.2.0-phase2")).toBeInTheDocument();
    expect(within(statusBar).getByText("L0 74.2%")).toBeInTheDocument();

    // Regression: no internal implementation jargon rendered to users in workbench UI chrome
    const listHeader = screen.getByRole("region", { name: "邮件列表" }).querySelector("header");
    expect(listHeader).not.toBeNull();
    expect(within(listHeader as HTMLElement).queryByText(/SQLite|FTS5/)).not.toBeInTheDocument();
    expect(screen.getByPlaceholderText("搜索发件人、主题或正文")).toBeInTheDocument();
    const readerRegion = screen.getByRole("region", { name: "邮件阅读区" });
    expect(within(readerRegion).queryByText(/sandbox=|no-referrer|tuulik-mail:\/\/|清洗流|零脚本渲染|Browser Mock/)).not.toBeInTheDocument();
    expect(within(nav).queryByText(/守护进程|Daemon|IPC|SQLite|FTS5|Tauri|Rust|WebView/)).not.toBeInTheDocument();
    expect(within(statusBar).queryByText(/守护进程|Daemon|IPC|RSS|Tauri|Browser Mock/)).not.toBeInTheDocument();
  });

  it("supports account, category, unread-only filtering, and pagination load more", async () => {
    const user = userEvent.setup();
    renderWorkbench();

    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    await within(nav).findByText("个人主邮箱");
    await screen.findByRole("list", { name: "邮件会话列表" });

    // Page size 40 loads all 14 default mock items immediately without extra manual clicks
    expect(
      screen.getByText(/Security advisory summary: zero critical vulnerabilities/),
    ).toBeInTheDocument();

    // Filter by single account ("国内通知" -> acc-qq-archive)
    await user.click(within(nav).getByRole("button", { name: /国内通知/ }));
    expect(await screen.findByRole("heading", { level: 1, name: "国内通知" })).toBeInTheDocument();
    const qqList = await screen.findByRole("list", { name: "邮件会话列表" });
    expect(
      await within(qqList).findByText(/QQ 邮箱已成功开启 IMAP\/SMTP 客户端授权服务/),
    ).toBeInTheDocument();
    expect(within(qqList).getByText(/双十二云主机限时 1\.5 折/)).toBeInTheDocument();

    // Toggle "仅未读" -> hides read promo message
    const unreadToggle = screen.getByRole("button", { name: "仅未读" });
    await user.click(unreadToggle);
    expect(unreadToggle).toHaveAttribute("aria-pressed", "true");
    await waitFor(() => {
      const currentList = screen.getByRole("list", { name: "邮件会话列表" });
      expect(
        within(currentList).queryByText(/双十二云主机限时 1\.5 折/),
      ).not.toBeInTheDocument();
      expect(
        within(currentList).getByText(/QQ 邮箱已成功开启 IMAP\/SMTP 客户端授权服务/),
      ).toBeInTheDocument();
    });

    // Clear filters -> returns to All Mail (all accounts inbox)
    await user.click(screen.getByRole("button", { name: "清除筛选" }));
    expect(
      await screen.findByRole("heading", { level: 1, name: "全部邮件" }),
    ).toBeInTheDocument();
  });

  it("auto-marks unread message as read on selection and supports manual read/unread toggle & manual sync", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport({
      accounts: DEFAULT_MOCK_ACCOUNTS.map((account) => ({
        ...account,
        syncStatus: "idle" as const,
      })),
    });
    const markReadSpy = vi.spyOn(transport, "markMessageRead");
    const syncSpy = vi.spyOn(transport, "triggerAccountSync");

    renderWorkbench(transport);

    const list = await screen.findByRole("list", { name: "邮件会话列表" });

    // Click unread message #2 -> automatically invokes mark_message_read({ isRead: true })
    await user.click(within(list).getByText(/PR #48: Implement IMAP sync engine/));

    await waitFor(() => {
      expect(markReadSpy).toHaveBeenCalledWith({
        messageId: "msg-collab-github-02",
        isRead: true,
      });
    });

    // Toggle back to unread from reading pane header
    const markUnreadBtn = await screen.findByRole("button", { name: "标为未读" });
    await user.click(markUnreadBtn);
    await waitFor(() => {
      expect(markReadSpy).toHaveBeenCalledWith({
        messageId: "msg-collab-github-02",
        isRead: false,
      });
    });

    // Trigger manual sync from icon-only toolbar button (no fake completion toast before daemon event)
    await user.click(screen.getByRole("button", { name: "同步邮件" }));
    await waitFor(() => {
      expect(syncSpy).toHaveBeenCalledWith({});
    });
    expect(screen.queryByText("邮件同步完成")).not.toBeInTheDocument();
  });

  it("opens Cmd/Ctrl+K search, finds a message via FTS5, and opens it in ReadingPane", async () => {
    const user = userEvent.setup();
    renderWorkbench();

    await screen.findByRole("list", { name: "邮件会话列表" });

    // Guarded chords must NOT open command palette
    fireEvent.keyDown(window, { key: "k", metaKey: true, shiftKey: true });
    expect(
      screen.queryByPlaceholderText(
        "输入关键词全文检索邮件，或输入命令、账号、分类...",
      ),
    ).not.toBeInTheDocument();

    // Ctrl+K opens command palette
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    const paletteInput = await screen.findByPlaceholderText(
      "输入关键词全文检索邮件，或输入命令、账号、分类...",
    );

    await user.type(paletteInput, "Cloudflare");
    const dialog = screen.getByRole("dialog");
    const hit = await within(dialog).findByText(/Monthly invoice #CF-2026-1203/);
    await user.click(hit);

    // Palette closes and reading pane displays the selected message
    await waitFor(() => {
      expect(
        screen.getByRole("heading", {
          level: 2,
          name: /Monthly invoice #CF-2026-1203/,
        }),
      ).toBeInTheDocument();
    });
  });

  it("opens AddAccountDialog from sidebar, detects 163 RFC 2971, adds account, and refreshes list", async () => {
    const user = userEvent.setup();
    renderWorkbench();

    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    await within(nav).findByText("个人主邮箱");

    await user.click(within(nav).getByRole("button", { name: "添加账号" }));
    const emailInput = await screen.findByLabelText("邮箱地址");
    await user.type(emailInput, "demo@163.com");
    await waitFor(
      () => {
        expect(screen.getByLabelText("账号显示名称")).toHaveValue("网易 163 邮箱");
      },
      { timeout: 4000 },
    );
    expect(screen.queryByText("RFC 2971 ID 兼容")).not.toBeInTheDocument();

    await user.type(screen.getByLabelText("客户端授权码"), "AUTH163CODE9988");
    await user.click(screen.getByRole("button", { name: "确认添加并同步" }));

    expect(await within(nav).findByText(/demo@163\.com/)).toBeInTheDocument();
  });

  it("renders right reading pane with remote-image blocked banner and strict least-privilege sandboxed iframe", async () => {
    setAutoLoadRemoteImages(false);
    const user = userEvent.setup();
    renderWorkbench();

    const banner = await screen.findByLabelText("远程图片防追踪提示");
    expect(banner).toHaveTextContent("已阻断 2 张远程图片（防追踪）");
    expect(within(banner).getByRole("button", { name: "加载远程图片" })).toBeInTheDocument();

    const iframe = screen.getByTitle(/邮件正文：/);
    expect(iframe.tagName).toBe("IFRAME");
    expect(iframe.getAttribute("sandbox")).toBe("");
    expect(iframe.getAttribute("referrerpolicy")).toBe("no-referrer");
    expect(iframe.getAttribute("srcdoc")).toContain("849216");
    expect(iframe.getAttribute("srcdoc")).toContain("base-uri 'none'");
    expect(iframe.getAttribute("srcdoc")).toContain("form-action 'none'");

    await user.click(within(banner).getByRole("button", { name: "加载远程图片" }));
    expect(screen.getByLabelText("远程图片防追踪提示")).toHaveTextContent(
      "已仅对当前邮件临时允许加载 2 张远程图片",
    );
  });

  it("prunes hidden batch selections across category/search transitions and toggles theme", async () => {
    const user = userEvent.setup();
    renderWorkbench();

    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    await within(nav).findByRole("button", { name: /营销推广/ });
    await screen.findByRole("list", { name: "邮件会话列表" });

    // Theme toggle
    expect(document.documentElement.classList.contains("dark")).toBe(false);
    await user.click(screen.getByRole("button", { name: "切换为深色主题" }));
    expect(document.documentElement.classList.contains("dark")).toBe(true);
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe("dark");

    // Batch select all 14 visible messages on page 1
    await user.click(screen.getByRole("button", { name: "批量选择" }));
    const batchBar = screen.getByRole("region", { name: "批量操作栏" });
    await user.click(within(batchBar).getByRole("checkbox", { name: "全选当前列表邮件" }));
    expect(within(batchBar).getByText("已选 14 封")).toBeInTheDocument();

    // Switching to promo category prunes hidden selections
    await user.click(within(nav).getByRole("button", { name: /营销推广/ }));
    expect(await screen.findByRole("heading", { level: 1, name: "营销推广" })).toBeInTheDocument();
    expect(within(batchBar).getByText("已选 0 封")).toBeInTheDocument();

    const searchInput = screen.getByRole("searchbox", { name: "搜索邮件列表" });
    act(() => {
      searchInput.focus();
    });
    await user.type(searchInput, "nomatch-xyz-999", { skipClick: true });
    expect(await screen.findByText("当前筛选下没有匹配的邮件")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "返回全部邮件" }));
    expect(await screen.findByRole("heading", { level: 1, name: "全部邮件" })).toBeInTheDocument();
  });

  it("opens global ApprovalConfirmDialog from StatusBar fallback and navigates to /settings tabs", async () => {
    const user = userEvent.setup();
    const onNavigateToSettings = vi.fn();
    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={new BrowserMockTransport()}
        defaultThemePreference="light"
      >
        <>
          <TuulikWorkbench onNavigateToSettings={onNavigateToSettings} />
          <GlobalApprovalDialogHost />
        </>
      </AppProviders>,
    );

    const statusBar = await screen.findByLabelText("工作台状态条");
    const statusBarApprovalBtn = await within(statusBar).findByRole("button", {
      name: /待审批/,
    });
    expect(screen.getAllByRole("button", { name: /待审批/ })).toHaveLength(1);

    await user.click(statusBarApprovalBtn);
    const dialog = await screen.findByRole("dialog", { name: "待审批" });
    expect(
      await within(dialog).findByText(/永久清理 90 天前已读营销邮件/),
    ).toBeInTheDocument();
    expect(within(dialog).getByText("影响 148 项")).toBeInTheDocument();

    await user.click(within(dialog).getByRole("button", { name: "Close" }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog", { name: "待审批" })).toBeNull();
    });
    expect(
      screen.queryByRole("button", { name: /AI 引擎与规则蒸馏/ }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: /规则与 AI 记忆/ }),
    ).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: /设置/ }));
    expect(onNavigateToSettings).toHaveBeenCalledWith("general");
  });

  it("renders camelCase authExpired sync status cleanly in sidebar", async () => {
    const baseAccount = DEFAULT_MOCK_ACCOUNTS[0];
    expect(baseAccount).toBeDefined();
    if (!baseAccount) {
      throw new Error("Expected DEFAULT_MOCK_ACCOUNTS[0]");
    }
    const transport = new BrowserMockTransport({
      accounts: [{ ...baseAccount, syncStatus: "authExpired" }],
    });

    renderWorkbench(transport);
    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    expect(await within(nav).findByText("需重新授权")).toBeInTheDocument();
  });

  it("switches between message list and reading pane on narrow mobile viewports", async () => {
    const user = userEvent.setup();
    Object.defineProperty(window, "innerWidth", {
      writable: true,
      configurable: true,
      value: 390,
    });

    renderWorkbench();

    const mobileList = await screen.findByRole("list", { name: "邮件会话列表" });
    expect(screen.queryByTitle(/邮件正文：/)).not.toBeInTheDocument();

    await user.click(within(mobileList).getByText(/登录校验验证码 849216/));
    expect(await screen.findByTitle(/邮件正文：/)).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "返回列表" }));
    expect(await screen.findByRole("list", { name: "邮件会话列表" })).toBeInTheDocument();
  });

  it("displays Loading skeletons while queries are pending", async () => {
    const neverResolving = new Promise<never>(() => {});
    const pendingTransport: TuulikTransport = {
      mode: "browser-mock",
      getDaemonStatus: () => neverResolving,
      listAccounts: () => neverResolving,
      listCategories: () => neverResolving,
      createCategory: () => neverResolving,
      updateCategory: () => neverResolving,
      deleteCategory: () => neverResolving,
      listPendingApprovals: () => neverResolving,
      getAiRoutingStatus: () => neverResolving,
      listCredentials: () => neverResolving,
      saveCredential: () => neverResolving,
      deleteCredential: () => neverResolving,
      copyCredentialSecret: () => neverResolving,
      detectMailProvider: () => neverResolving,
      createAccount: () => neverResolving,
      triggerAccountSync: () => neverResolving,
      listMessages: () => neverResolving,
      searchMessages: () => neverResolving,
      getMessageDetail: () => neverResolving,
      markMessageRead: () => neverResolving,
      getAiConfig: () => neverResolving,
      saveAiConfig: () => neverResolving,
      probeAiSlot: () => neverResolving,
      listAiModels: () => neverResolving,
      getAcpConfig: () => neverResolving,
      saveAcpConfig: () => neverResolving,
      probeAcpConnection: () => neverResolving,
      authenticateAcpAgent: () => neverResolving,
      listRules: () => neverResolving,
      markMessageTriage: () => neverResolving,
      deleteRule: () => neverResolving,
      getNotificationPolicy: () => neverResolving,
      saveNotificationPolicy: () => neverResolving,
      recordMessageBehavior: () => neverResolving,
      getAnalysisStats: () => neverResolving,
      listDistillationRuns: () => neverResolving,
      runDistillation: () => neverResolving,
      rollbackDistillationRun: () => neverResolving,
      updateUserProfilePrompt: () => neverResolving,
      planCleanup: () => neverResolving,
      executeCleanup: () => neverResolving,
      resolveApprovalBatch: () => neverResolving,
      unsubscribeSender: () => neverResolving,
      getFolderCounts: () => neverResolving,
      setMessageStarred: () => neverResolving,
      restoreMessages: () => neverResolving,
      reportSpam: () => neverResolving,
      markNotSpam: () => neverResolving,
      testAccountConnection: () => neverResolving,
      startOAuthLogin: () => neverResolving,
      deleteAccount: () => neverResolving,
      getAutostartStatus: () => neverResolving,
      setAutostartEnabled: () => neverResolving,
      consumePendingNotificationTarget: () => neverResolving,
      getOsNotificationPermissionStatus: () => neverResolving,
      requestOsNotificationPermission: () => neverResolving,
      openOsNotificationSettings: () => neverResolving,
      sendQuickReply: () => neverResolving,
      listDigestBatchMessages: () => neverResolving,
      getOutboundReply: () => neverResolving,
      listFolderSyncStates: () => neverResolving,
      copyMessageOtp: () => neverResolving,
      getApprovalPolicy: () => neverResolving,
      saveApprovalPolicy: () => neverResolving,
      listAuditLogs: () => neverResolving,
      undoAuditAction: () => neverResolving,
      getCliInstallStatus: () => neverResolving,
      installCliCommand: () => neverResolving,
      uninstallCliCommand: () => neverResolving,
      consumePendingApprovalReview: () => neverResolving,
    };

    renderWorkbench(pendingTransport);

    await act(async () => {
      await Promise.resolve();
    });

    expect(screen.getByLabelText("邮件列表加载中")).toBeInTheDocument();
    expect(screen.getByLabelText("账号列表加载中")).toBeInTheDocument();
    expect(screen.queryByText("守护进程连接中")).not.toBeInTheDocument();
  });

  it("displays Error state, guards stale status bar metrics, and retries via query invalidation", async () => {
    const user = userEvent.setup();
    const listAccounts = vi.fn().mockRejectedValue(new Error("IPC socket timeout"));
    const failingTransport: TuulikTransport = {
      mode: "tauri",
      getDaemonStatus: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      listAccounts,
      listCategories: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      createCategory: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      updateCategory: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      deleteCategory: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      listPendingApprovals: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      getAiRoutingStatus: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      listCredentials: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      saveCredential: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      deleteCredential: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      copyCredentialSecret: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      detectMailProvider: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      createAccount: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      triggerAccountSync: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      listMessages: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      searchMessages: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      getMessageDetail: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      markMessageRead: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      getAiConfig: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      saveAiConfig: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      probeAiSlot: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      listAiModels: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      getAcpConfig: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      saveAcpConfig: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      probeAcpConnection: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      authenticateAcpAgent: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      listRules: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      markMessageTriage: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      deleteRule: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      getNotificationPolicy: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      saveNotificationPolicy: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      recordMessageBehavior: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      getAnalysisStats: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      listDistillationRuns: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      runDistillation: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      rollbackDistillationRun: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      updateUserProfilePrompt: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      planCleanup: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      executeCleanup: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      resolveApprovalBatch: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      unsubscribeSender: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      getFolderCounts: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      setMessageStarred: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      restoreMessages: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      reportSpam: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      markNotSpam: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      testAccountConnection: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      startOAuthLogin: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      deleteAccount: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      getAutostartStatus: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      setAutostartEnabled: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      consumePendingNotificationTarget: vi.fn().mockResolvedValue(null),
      getOsNotificationPermissionStatus: vi.fn().mockResolvedValue("unsupported"),
      requestOsNotificationPermission: vi.fn().mockResolvedValue("unsupported"),
      openOsNotificationSettings: vi.fn().mockResolvedValue({ opened: false }),
      sendQuickReply: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      listDigestBatchMessages: vi
        .fn()
        .mockRejectedValue(new Error("IPC socket timeout")),
      getOutboundReply: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      listFolderSyncStates: vi
        .fn()
        .mockRejectedValue(new Error("IPC socket timeout")),
      copyMessageOtp: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      getApprovalPolicy: vi
        .fn()
        .mockRejectedValue(new Error("IPC socket timeout")),
      saveApprovalPolicy: vi
        .fn()
        .mockRejectedValue(new Error("IPC socket timeout")),
      listAuditLogs: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      undoAuditAction: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      getCliInstallStatus: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      installCliCommand: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      uninstallCliCommand: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      consumePendingApprovalReview: vi.fn().mockResolvedValue(null),
    };

    renderWorkbench(failingTransport);

    expect(await screen.findByText("暂时无法读取邮件列表")).toBeInTheDocument();
    expect(
      screen.getByText("连接邮局服务器超时，请检查网络后重试"),
    ).toBeInTheDocument();
    expect(document.body.textContent).not.toContain("IPC");
    expect(document.body.textContent).not.toContain("TimedOut");
    expect(
      screen.getByRole("region", { name: "邮件列表" }).querySelector('[data-slot="alert"]'),
    ).toBeNull();

    const statusBar = screen.getByLabelText("工作台状态条");
    expect(within(statusBar).getByText("后台同步服务暂时不可用")).toBeInTheDocument();
    expect(within(statusBar).getByText("AI 服务异常")).toBeInTheDocument();
    expect(within(statusBar).queryByText(/待审批/)).not.toBeInTheDocument();

    const callsBeforeRetry = listAccounts.mock.calls.length;
    await user.click(screen.getByRole("button", { name: "重试连接" }));

    await waitFor(() => {
      expect(listAccounts.mock.calls.length).toBeGreaterThan(callsBeforeRetry);
    });
  });

  it("renders Tauri transport inbox directly via list_messages & shows empty state when inbox is empty", async () => {
    const tauriTransport: TuulikTransport = {
      mode: "tauri",
      getDaemonStatus: vi.fn().mockResolvedValue(DEFAULT_MOCK_DAEMON_STATUS),
      listAccounts: vi.fn().mockResolvedValue(DEFAULT_MOCK_ACCOUNTS),
      listCategories: vi.fn().mockResolvedValue(DEFAULT_MOCK_CATEGORIES),
      createCategory: vi.fn(),
      updateCategory: vi.fn(),
      deleteCategory: vi.fn(),
      listPendingApprovals: vi.fn().mockResolvedValue(DEFAULT_MOCK_APPROVALS),
      getAiRoutingStatus: vi.fn().mockResolvedValue(DEFAULT_MOCK_AI_ROUTING),
      listCredentials: vi.fn().mockResolvedValue(DEFAULT_MOCK_CREDENTIALS),
      saveCredential: vi.fn().mockResolvedValue(DEFAULT_MOCK_CREDENTIALS[0]),
      deleteCredential: vi.fn().mockResolvedValue({ deleted: true }),
      copyCredentialSecret: vi.fn().mockResolvedValue({ copied: true, maskedPreview: "••••" }),
      detectMailProvider: vi.fn(),
      createAccount: vi.fn(),
      triggerAccountSync: vi.fn().mockResolvedValue({
        syncedAccounts: 4,
        fetchedMessages: 0,
        errors: [],
      }),
      listMessages: vi.fn().mockResolvedValue({
        items: [],
        total: 0,
        hasMore: false,
      }),
      searchMessages: vi.fn().mockResolvedValue([]),
      getMessageDetail: vi.fn(),
      markMessageRead: vi.fn().mockResolvedValue({ updated: true }),
      getAiConfig: vi.fn(),
      saveAiConfig: vi.fn(),
      probeAiSlot: vi.fn(),
      listAiModels: vi.fn().mockResolvedValue({ models: [], latencyMs: 0 }),
      getAcpConfig: vi.fn(),
      saveAcpConfig: vi.fn(),
      probeAcpConnection: vi.fn(),
      authenticateAcpAgent: vi.fn(),
      listRules: vi.fn(),
      markMessageTriage: vi.fn(),
      deleteRule: vi.fn(),
      getNotificationPolicy: vi.fn(),
      saveNotificationPolicy: vi.fn(),
      recordMessageBehavior: vi.fn().mockResolvedValue({ recorded: true }),
      getAnalysisStats: vi.fn(),
      listDistillationRuns: vi.fn(),
      runDistillation: vi.fn(),
      rollbackDistillationRun: vi.fn(),
      updateUserProfilePrompt: vi.fn(),
      planCleanup: vi.fn(),
      executeCleanup: vi.fn(),
      resolveApprovalBatch: vi.fn(),
      unsubscribeSender: vi.fn(),
      getFolderCounts: vi.fn().mockResolvedValue({
        inboxUnread: 0,
        inboxTotal: 0,
        starredTotal: 0,
        archiveTotal: 0,
        spamTotal: 0,
        trashTotal: 0,
      }),
      setMessageStarred: vi.fn().mockResolvedValue({ updatedCount: 0 }),
      restoreMessages: vi.fn(),
      reportSpam: vi.fn(),
      markNotSpam: vi.fn(),
      testAccountConnection: vi.fn(),
      startOAuthLogin: vi.fn(),
      deleteAccount: vi.fn(),
      getAutostartStatus: vi.fn(),
      setAutostartEnabled: vi.fn(),
      consumePendingNotificationTarget: vi.fn().mockResolvedValue(null),
      getOsNotificationPermissionStatus: vi.fn().mockResolvedValue("unsupported"),
      requestOsNotificationPermission: vi.fn().mockResolvedValue("unsupported"),
      openOsNotificationSettings: vi.fn().mockResolvedValue({ opened: false }),
      sendQuickReply: vi.fn(),
      listDigestBatchMessages: vi.fn().mockResolvedValue({
        batchId: "b-1",
        items: [],
      }),
      getOutboundReply: vi.fn().mockResolvedValue(null),
      listFolderSyncStates: vi.fn().mockResolvedValue({ states: [] }),
      copyMessageOtp: vi.fn().mockResolvedValue({
        copied: false,
        nativeNoticeSent: false,
        fallbackToastRequired: false,
      }),
      getApprovalPolicy: vi.fn(),
      saveApprovalPolicy: vi.fn(),
      listAuditLogs: vi.fn().mockResolvedValue({ items: [] }),
      undoAuditAction: vi.fn(),
      getCliInstallStatus: vi.fn(),
      installCliCommand: vi.fn(),
      uninstallCliCommand: vi.fn(),
      consumePendingApprovalReview: vi.fn().mockResolvedValue(null),
    };

    renderWorkbench(tauriTransport);

    expect(await screen.findByText("收件箱暂时为空")).toBeInTheDocument();
    expect(screen.queryByText("Tauri IPC")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "添加邮箱账号" })).toBeInTheDocument();
  });

  it("R4: shows loading skeleton instead of flashing empty state while inline FTS5 search is in flight", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    let resolveSearch!: (hits: []) => void;
    const searchSpy = vi.spyOn(transport, "searchMessages").mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveSearch = resolve;
        }),
    );

    renderWorkbench(transport);
    await screen.findByRole("list", { name: "邮件会话列表" });

    const searchInput = screen.getByRole("searchbox", { name: "搜索邮件列表" });
    act(() => {
      searchInput.focus();
    });
    await user.type(searchInput, "pending-fts5-query", { skipClick: true });

    await waitFor(() => {
      expect(searchSpy).toHaveBeenCalledWith(
        expect.objectContaining({ query: "pending-fts5-query" }),
      );
    });

    // While searchMessages is pending, must display loading skeleton and NEVER flash empty state
    expect(screen.getByLabelText("邮件列表加载中")).toBeInTheDocument();
    expect(screen.queryByText("当前筛选下没有匹配的邮件")).not.toBeInTheDocument();

    // Once resolved with [], cleanly displays empty state
    act(() => {
      resolveSearch([]);
    });
    expect(await screen.findByText("当前筛选下没有匹配的邮件")).toBeInTheDocument();
  });

  it("R5: renders raw Tauri string rejections cleanly and redacts embedded secret tokens", async () => {
    const rawSecret = "ghp_supersecrettoken998877";
    const transport = new BrowserMockTransport();
    vi.spyOn(transport, "listMessages").mockRejectedValue(
      `IPC daemon auth failed: token=${rawSecret} on socket`,
    );

    renderWorkbench(transport);

    expect(await screen.findByText("暂时无法读取邮件列表")).toBeInTheDocument();
    expect(
      screen.getByText("邮箱登录凭证已失效，请在设置中重新授权或更新密码"),
    ).toBeInTheDocument();
    expect(document.body.textContent).not.toContain(rawSecret);
    expect(document.body.textContent).not.toContain("IPC");
    expect(document.body.textContent).not.toContain("daemon");
  });

  it("Nit #2: moves DOM focus on ArrowDown/ArrowUp in message list while ignoring row action buttons", async () => {
    renderWorkbench();

    const list = await screen.findByRole("list", { name: "邮件会话列表" });
    const rowButtons = list.querySelectorAll<HTMLButtonElement>(
      'button[data-message-item-button="true"]',
    );
    expect(rowButtons.length).toBeGreaterThanOrEqual(2);

    const firstRowBtn = rowButtons[0]!;
    const secondRowBtn = rowButtons[1]!;

    // Pressing ArrowDown on the first message button selects & focuses the second message button
    act(() => {
      firstRowBtn.focus();
    });
    fireEvent.keyDown(firstRowBtn, { key: "ArrowDown" });
    await waitFor(() => {
      expect(document.activeElement).toBe(secondRowBtn);
    });

    // Pressing ArrowUp on a row's toggle-read button must NOT hijack focus/selection
    const toggleButtons = list.querySelectorAll<HTMLButtonElement>(
      'button[data-row-action="toggle-read"]',
    );
    const secondToggleBtn = toggleButtons[1]!;
    act(() => {
      secondToggleBtn.focus();
    });
    fireEvent.keyDown(secondToggleBtn, { key: "ArrowUp" });
    expect(document.activeElement).toBe(secondToggleBtn);
  });

  it("navigates to notification policy, rules, analytics, and credentials settings tabs from CommandPalette", async () => {
    const user = userEvent.setup();
    const onNavigateToSettings = vi.fn();
    renderWorkbench(new BrowserMockTransport(), onNavigateToSettings);

    await screen.findByRole("list", { name: "邮件会话列表" });

    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    await user.click(await screen.findByText("打开风铃通知策略"));
    expect(onNavigateToSettings).toHaveBeenLastCalledWith("notifications");

    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    await user.click(await screen.findByText("管理 L0 规则与 AI 记忆"));
    expect(onNavigateToSettings).toHaveBeenLastCalledWith("rules");

    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    await user.click(await screen.findByText("查看分析台账与蒸馏面板"));
    expect(onNavigateToSettings).toHaveBeenLastCalledWith("analytics");

    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    await user.click(await screen.findByText("打开设置与凭据管理"));
    expect(onNavigateToSettings).toHaveBeenLastCalledWith("credentials");
  });

  it("invalidates messages and categories when useCreateAccount succeeds", async () => {
    const transport = new BrowserMockTransport();
    const queryClient = createTestQueryClient();
    const invalidateSpy = vi.spyOn(queryClient, "invalidateQueries");

    let triggerCreate!: ReturnType<typeof useCreateAccount>["createAccount"];
    function Harness() {
      const { createAccount } = useCreateAccount();
      triggerCreate = createAccount;
      return null;
    }

    render(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <Harness />
      </AppProviders>,
    );

    await act(async () => {
      await triggerCreate({
        email: "newbox@163.com",
        displayName: "New Box",
        authMode: "appPassword",
        secret: "AUTH163PASS9999",
      });
    });

    expect(invalidateSpy).toHaveBeenCalledWith({
      queryKey: tuulikQueryKeys.messages(),
    });
    expect(invalidateSpy).toHaveBeenCalledWith({
      queryKey: tuulikQueryKeys.categories(),
    });
    expect(invalidateSpy).toHaveBeenCalledWith({
      queryKey: tuulikQueryKeys.accounts(),
    });
    expect(invalidateSpy).toHaveBeenCalledWith({
      queryKey: tuulikQueryKeys.folderCountsAll(),
    });
  });

  it("renders fromEmail fallback when fromName is null in list and reading pane", async () => {
    const transport = new BrowserMockTransport({
      messages: [
        {
          id: "msg-null-sender",
          accountId: DEFAULT_MOCK_ACCOUNTS[0]!.id,
          threadId: "thr-null-sender",
          fromName: null,
          fromEmail: "noreply@alerts.example.com",
          toEmails: ["alex.chen@gmail.com"],
          ccEmails: [],
          subject: "Sender Display Fallback Subject",
          categoryId: "work",
          urgency: "instant",
          folderRole: "inbox",
          isRead: false,
          isStarred: false,
          receivedAt: "2026-12-04T08:00:00Z",
          bodyText: "Body without display name",
          sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-null-sender",
          hasRemoteImages: false,
          remoteImageCount: 0,
          attachments: [],
        },
      ],
    });

    renderWorkbench(transport);

    const list = await screen.findByRole("list", { name: "邮件会话列表" });
    expect(within(list).getByText("noreply@alerts.example.com")).toBeInTheDocument();
    expect(screen.queryByText(/^null$/i)).not.toBeInTheDocument();

    const reader = await screen.findByLabelText("邮件阅读区");
    expect(
      await within(reader).findByText("noreply@alerts.example.com"),
    ).toBeInTheDocument();
  });

  it("navigates from /settings to / on notification event and guards selectedMessageId while list is loading", async () => {
    let resolveDelayedList!: (res: ListMessagesResult) => void;
    const baseTransport = new BrowserMockTransport();
    const listSpy = vi
      .spyOn(baseTransport, "listMessages")
      .mockImplementation((input) => {
        if (input?.accountId === "acc-qq-archive") {
          return new Promise<ListMessagesResult>((resolve) => {
            resolveDelayedList = resolve;
          });
        }
        return BrowserMockTransport.prototype.listMessages.call(baseTransport, input);
      });

    let emitNotification!: (evt: { payload: NotificationNavigationEvent }) => void;
    const mockListen: NotificationEventListener = vi.fn(async (_name, handler) => {
      emitNotification = handler;
      return () => {};
    });

    const rootRoute = createRootRoute({
      component: () => (
        <NotificationNavigationProvider
          enableEventListener
          listenFn={mockListen}
        >
          <Outlet />
        </NotificationNavigationProvider>
      ),
    });
    const indexRoute = createRoute({
      getParentRoute: () => rootRoute,
      path: "/",
      component: () => <TuulikWorkbench />,
    });
    const settingsRoute = createRoute({
      getParentRoute: () => rootRoute,
      path: "/settings",
      component: () => <div>设置中心占位页</div>,
    });
    const router = createRouter({
      routeTree: rootRoute.addChildren([indexRoute, settingsRoute]),
      history: createMemoryHistory({ initialEntries: ["/settings"] }),
    });

    const queryClient = createTestQueryClient();
    render(
      <AppProviders
        queryClient={queryClient}
        transport={baseTransport}
        defaultThemePreference="light"
      >
        <RouterProvider router={router} />
      </AppProviders>,
    );

    expect(await screen.findByText("设置中心占位页")).toBeInTheDocument();
    await waitFor(() => {
      expect(mockListen).toHaveBeenCalledTimes(1);
    });

    act(() => {
      emitNotification({
        payload: {
          notificationId: "notif-deep-1",
          target: {
            kind: "message",
            accountId: "acc-qq-archive",
            folderRole: "inbox",
            categoryId: "work",
            messageId: "msg-promo-cloud-07",
          },
        },
      });
    });

    // Automatically navigates back to "/" and switches to target account
    expect(
      await screen.findByRole("heading", { level: 1, name: "国内通知" }),
    ).toBeInTheDocument();

    // While target list is still loading, ReadingPane must already focus target message
    // (never overwritten by fallback first message)
    expect(
      await screen.findByRole("heading", {
        level: 2,
        name: "双十二云主机限时 1.5 折，新老同享续费礼包",
      }),
    ).toBeInTheDocument();
    expect(listSpy).toHaveBeenCalled();

    // Even after delayed list resolves with a different top message, selectedMessageId stays guarded
    act(() => {
      resolveDelayedList({
        items: [
          {
            id: "msg-other-top",
            accountId: "acc-qq-archive",
            threadId: "thr-other",
            fromName: "Other Sender",
            fromEmail: "other@qq.com",
            subject: "First Item Should Not Override DeepLink",
            snippet: "First",
            categoryId: "work",
            urgency: "digest",
            folderRole: "inbox",
            isRead: false,
            isStarred: false,
            hasAttachments: false,
            receivedAt: "2026-12-04T09:00:00Z",
          },
        ],
        total: 1,
        hasMore: false,
      });
    });

    await waitFor(() => {
      expect(
        screen.getByRole("heading", {
          level: 2,
          name: "双十二云主机限时 1.5 折，新老同享续费礼包",
        }),
      ).toBeInTheDocument();
    });
  });

  it("throttles useDaemonEvents cache invalidations over a 250ms window", async () => {
    vi.useFakeTimers();
    try {
      const transport = new BrowserMockTransport();
      const queryClient = createTestQueryClient();
      const invalidateSpy = vi.spyOn(queryClient, "invalidateQueries");

      let emitDaemonEvent!: (evt: { payload: DaemonEventPayload }) => void;
      const mockListen: DaemonEventListener = vi.fn(async (_name, handler) => {
        emitDaemonEvent = handler;
        return () => {};
      });

      function Harness() {
        useDaemonEvents({
          enabled: true,
          throttleMs: 250,
          listenFn: mockListen,
        });
        return null;
      }

      render(
        <AppProviders
          queryClient={queryClient}
          transport={transport}
          defaultThemePreference="light"
        >
          <Harness />
        </AppProviders>,
      );

      await act(async () => {
        await Promise.resolve();
      });

      act(() => {
        emitDaemonEvent({
          payload: {
            event: "mailArrived",
            accountId: "acc-1",
            folder: "INBOX",
            newCount: 1,
            expungedCount: 0,
            uidValidityReset: false,
            syncedAtEpoch: 1_796_363_333,
          },
        });
        emitDaemonEvent({
          payload: {
            event: "mailArrived",
            accountId: "acc-1",
            folder: "INBOX",
            newCount: 2,
            expungedCount: 0,
            uidValidityReset: false,
            syncedAtEpoch: 1_796_363_334,
          },
        });
      });

      expect(invalidateSpy).not.toHaveBeenCalled();

      await act(async () => {
        vi.advanceTimersByTime(250);
      });

      expect(invalidateSpy).toHaveBeenCalledWith({
        queryKey: tuulikQueryKeys.messages(),
      });
      expect(invalidateSpy).toHaveBeenCalledWith({
        queryKey: tuulikQueryKeys.folderCountsAll(),
      });
      expect(invalidateSpy).toHaveBeenCalledTimes(5);
    } finally {
      vi.useRealTimers();
    }
  });

  it("preserves notification deep-link under StrictMode and does not persist unsupported OS guide flag", async () => {
    window.localStorage.removeItem("tuulik.notificationPermissionGuideSeen");
    const transport = new BrowserMockTransport();
    Object.defineProperty(transport, "mode", { value: "tauri" });
    transport.consumePendingNotificationTarget = vi.fn().mockResolvedValue({
      notificationId: "notif-strict-1",
      target: {
        kind: "message",
        accountId: "acc-qq-archive",
        folderRole: "inbox",
        categoryId: "work",
        messageId: "msg-promo-cloud-07",
      },
    });
    transport.getOsNotificationPermissionStatus = vi
      .fn()
      .mockResolvedValue("unsupported");

    const rootRoute = createRootRoute({
      component: () => (
        <NotificationNavigationProvider enableEventListener={false}>
          <Outlet />
        </NotificationNavigationProvider>
      ),
    });
    const indexRoute = createRoute({
      getParentRoute: () => rootRoute,
      path: "/",
      component: () => <TuulikWorkbench />,
    });
    const settingsRoute = createRoute({
      getParentRoute: () => rootRoute,
      path: "/settings",
      component: () => <div>设置页</div>,
    });
    const router = createRouter({
      routeTree: rootRoute.addChildren([indexRoute, settingsRoute]),
      history: createMemoryHistory({ initialEntries: ["/settings"] }),
    });

    render(
      <StrictMode>
        <AppProviders
          queryClient={createTestQueryClient()}
          transport={transport}
          defaultThemePreference="light"
        >
          <RouterProvider router={router} />
        </AppProviders>
      </StrictMode>,
    );

    expect(
      await screen.findByRole("heading", {
        level: 2,
        name: "双十二云主机限时 1.5 折，新老同享续费礼包",
      }),
    ).toBeInTheDocument();

    const unsupportedBanner = await screen.findByRole("status", {
      name: "系统通知运行环境提示",
    });
    expect(unsupportedBanner).toBeInTheDocument();
    const bannerText = unsupportedBanner.textContent ?? "";
    expect(bannerText).toContain("系统通知图标与点击打开暂不可用");
    expect(bannerText).toContain("桌面已安装的 Tuulik 应用或开发应用包");
    for (const jargon of [
      "NSBundle",
      "Bundle ID",
      "osascript",
      "Script Editor",
      "Target",
      "lsregister",
    ]) {
      expect(bannerText).not.toContain(jargon);
    }

    expect(
      window.localStorage.getItem("tuulik.notificationPermissionGuideSeen"),
    ).toBeNull();
  });

  it("opens 未读邮件速览 drawer on OpenDigestBatch deep-link, jumps to message, and renders NotificationToast without jargon", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport({
      digestBatches: {
        "digbatch-101": [
          {
            id: "buf-1",
            messageId: "msg-promo-cloud-07",
            accountId: "acc-qq-archive",
            categoryId: "work",
            categoryName: "国内通知",
            fromEmail: "pm@company.com",
            subject: "双十二云主机限时 1.5 折，新老同享续费礼包",
            aiSummary: "请查收本次合并邮件中的云主机续费通知。",
            enqueuedAt: 1_796_363_300,
            replyCapable: true,
          },
          {
            id: "buf-2",
            messageId: "msg-other-noreply",
            accountId: "acc-gmail-personal",
            categoryId: "finance",
            categoryName: "账单",
            fromEmail: "noreply@bank.example",
            subject: "月度电子对账单",
            aiSummary: "本月账单已生成。",
            enqueuedAt: 1_796_363_200,
            replyCapable: false,
          },
        ],
      },
    });
    const listBatchSpy = vi.spyOn(transport, "listDigestBatchMessages");

    let emitNotification!: (evt: { payload: NotificationNavigationEvent }) => void;
    const mockListenNav: NotificationEventListener = vi.fn(
      async (_name, handler) => {
        emitNotification = handler;
        return () => {};
      },
    );

    let emitDaemon!: (evt: { payload: DaemonEventPayload }) => void;
    const mockListenDaemon: DaemonEventListener = vi.fn(
      async (_name, handler) => {
        emitDaemon = handler;
        return () => {};
      },
    );

    function WorkbenchWithDaemonToast() {
      useDaemonEvents({
        enabled: true,
        listenFn: mockListenDaemon,
      });
      return <TuulikWorkbench />;
    }

    const rootRoute = createRootRoute({
      component: () => (
        <NotificationNavigationProvider
          enableEventListener
          listenFn={mockListenNav}
        >
          <Outlet />
        </NotificationNavigationProvider>
      ),
    });
    const indexRoute = createRoute({
      getParentRoute: () => rootRoute,
      path: "/",
      component: () => <WorkbenchWithDaemonToast />,
    });
    const router = createRouter({
      routeTree: rootRoute.addChildren([indexRoute]),
      history: createMemoryHistory({ initialEntries: ["/"] }),
    });

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <RouterProvider router={router} />
      </AppProviders>,
    );

    await waitFor(() => {
      expect(mockListenNav).toHaveBeenCalledTimes(1);
      expect(mockListenDaemon).toHaveBeenCalledTimes(1);
    });

    // 1. NotificationToast event displays friendly Chinese toast
    act(() => {
      emitDaemon({
        payload: {
          event: "notificationToast",
          kind: "info",
          title: "验证码快捷复制已失效",
          description: "验证码快捷复制已过期，已为你打开原邮件",
        },
      });
    });
    expect(
      await screen.findByText("验证码快捷复制已过期，已为你打开原邮件"),
    ).toBeInTheDocument();

    // 2. OpenDigestBatch deep-link opens the drawer and loads items
    act(() => {
      emitNotification({
        payload: {
          notificationId: "notif-batch-101",
          target: {
            kind: "digest",
            accountId: null,
            folderRole: "inbox",
            categoryId: null,
            messageId: null,
            actionIntent: "openDigestBatch",
            digestBatchId: "digbatch-101",
          },
        },
      });
    });

    const dialog = await screen.findByRole("dialog", { name: "未读邮件速览" });
    expect(within(dialog).getByText("未读邮件速览")).toBeInTheDocument();
    expect(listBatchSpy).toHaveBeenCalledWith({ batchId: "digbatch-101" });
    expect(
      await within(dialog).findByText("请查收本次合并邮件中的云主机续费通知。"),
    ).toBeInTheDocument();
    expect(within(dialog).getByText("月度电子对账单")).toBeInTheDocument();

    // Verify zero developer jargon in drawer UI
    const drawerText = dialog.textContent ?? "";
    for (const jargon of [
      "G1",
      "G2",
      "Digest",
      "IPC",
      "OTP",
      "Cache",
      "NativeThreadStack",
      "Bundle ID",
      "macOS",
      "WinRT",
    ]) {
      expect(drawerText).not.toContain(jargon);
    }

    // Only replyCapable item has 查看并回复 button
    const replyButtons = within(dialog).getAllByRole("button", {
      name: "查看并回复",
    });
    expect(replyButtons).toHaveLength(1);
    const replyButton = replyButtons[0];
    if (!replyButton) {
      throw new Error("Expected 查看并回复 button");
    }

    await user.click(replyButton);
    await waitFor(() => {
      expect(
        screen.queryByRole("dialog", { name: "未读邮件速览" }),
      ).not.toBeInTheDocument();
    });
    expect(
      await screen.findByRole("heading", {
        level: 2,
        name: "双十二云主机限时 1.5 折，新老同享续费礼包",
      }),
    ).toBeInTheDocument();
  });

  it("JSO-453: renders icon-only toolbar sync button, computes scope-aware isSyncing, guards clicks, and updates via accountStateChanged immediately", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const syncSpy = vi.spyOn(transport, "triggerAccountSync");

    let emitDaemon!: (evt: { payload: DaemonEventPayload }) => void;
    const mockListenDaemon: DaemonEventListener = vi.fn(
      async (_name, handler) => {
        emitDaemon = handler;
        return () => {};
      },
    );

    function WorkbenchWithEvents() {
      useDaemonEvents({
        enabled: true,
        listenFn: mockListenDaemon,
      });
      return <TuulikWorkbench />;
    }

    const queryClient = createTestQueryClient();
    const rootRoute = createRootRoute({
      component: () => (
        <NotificationNavigationProvider enableEventListener={false}>
          <Outlet />
        </NotificationNavigationProvider>
      ),
    });
    const indexRoute = createRoute({
      getParentRoute: () => rootRoute,
      path: "/",
      component: () => <WorkbenchWithEvents />,
    });
    const router = createRouter({
      routeTree: rootRoute.addChildren([indexRoute]),
      history: createMemoryHistory({ initialEntries: ["/"] }),
    });

    render(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <RouterProvider router={router} />
      </AppProviders>,
    );

    await waitFor(() => {
      expect(mockListenDaemon).toHaveBeenCalledTimes(1);
    });

    // Unified inbox includes acc-feishu-work (syncing) -> icon-only button is busy & aria-disabled, no visible text span
    const syncingBtn = await screen.findByRole("button", { name: "正在同步邮件" });
    expect(syncingBtn).toHaveAttribute("aria-busy", "true");
    expect(syncingBtn).toHaveAttribute("aria-disabled", "true");
    expect(syncingBtn.textContent).toBe("");
    await user.click(syncingBtn);
    expect(syncSpy).not.toHaveBeenCalled();

    // Switching to idle account acc-gmail-personal makes scoped isSyncing false
    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    await user.click(within(nav).getByRole("button", { name: /个人主邮箱/ }));
    const idleBtn = await screen.findByRole("button", { name: "同步邮件" });
    expect(idleBtn).toHaveAttribute("aria-busy", "false");
    expect(idleBtn).toHaveAttribute("aria-disabled", "false");
    expect(idleBtn.textContent).toBe("");

    // Emit accountStateChanged -> immediately sets acc-gmail-personal to syncing via setQueryData
    act(() => {
      emitDaemon({
        payload: {
          event: "accountStateChanged",
          accountId: "acc-gmail-personal",
          email: "alex.chen@gmail.com",
          state: "syncing",
          syncStatus: "syncing",
          lastSyncAt: "2026-12-03T15:00:00+08:00",
          lastError: null,
        },
      });
    });

    const liveSyncingBtn = await screen.findByRole("button", {
      name: "正在同步邮件",
    });
    expect(liveSyncingBtn).toHaveAttribute("aria-busy", "true");
    expect(liveSyncingBtn).toHaveAttribute("aria-disabled", "true");

    // Emit completion + notificationToast with raw technical jargon -> returns idle cleanly & sanitizes toast
    act(() => {
      emitDaemon({
        payload: {
          event: "accountStateChanged",
          accountId: "acc-gmail-personal",
          email: "alex.chen@gmail.com",
          state: "idle",
          syncStatus: "idle",
          lastSyncAt: "2026-12-03T15:01:00+08:00",
          lastError: null,
        },
      });
      emitDaemon({
        payload: {
          event: "notificationToast",
          kind: "warning",
          title: "同步状态提醒",
          description: "Daemon IPC TimedOut stage=fetch",
        },
      });
      emitDaemon({
        payload: {
          event: "notificationToast",
          kind: "error",
          title: "未捕获通道异常",
          description: "Rust panic in tokio worker api_key=sk-live999",
        },
      });
      emitDaemon({
        payload: {
          event: "notificationToast",
          kind: "info",
          title: "常规通知",
          description: "Connected to Gmail folder",
        },
      });
    });

    const idleAgainBtn = await screen.findByRole("button", { name: "同步邮件" });
    expect(idleAgainBtn).toHaveAttribute("aria-busy", "false");
    expect(
      await screen.findByText("连接邮局服务器超时，请检查网络后重试"),
    ).toBeInTheDocument();
    expect(
      await screen.findByText("邮件同步暂时不可用，请检查网络或邮箱设置后重试"),
    ).toBeInTheDocument();
    expect(
      await screen.findByText("Connected to Gmail folder"),
    ).toBeInTheDocument();
    expect(document.body.textContent).not.toContain("tokio");
    expect(document.body.textContent).not.toContain("sk-live999");
  });

  it("JSO-453: keeps cached list visible on background query error and renders zero inline sidebar error bars", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport({
      accounts: DEFAULT_MOCK_ACCOUNTS.map((account, index) =>
        index === 0
          ? {
              ...account,
              syncStatus: "error" as const,
              lastError: "Daemon IPC TimedOut stage=imap_fetch",
            }
          : { ...account, syncStatus: "idle" as const },
      ),
    });

    const baseListMessages = transport.listMessages.bind(transport);
    let failRefetch = false;
    vi.spyOn(transport, "listMessages").mockImplementation(async (input) => {
      if (failRefetch) {
        throw new Error("Daemon IPC TimedOut on socket");
      }
      return baseListMessages(input);
    });

    renderWorkbench(transport);

    const listRegion = await screen.findByRole("region", { name: "邮件列表" });
    expect(
      await within(listRegion).findByText("登录校验验证码 849216（5 分钟内有效）"),
    ).toBeInTheDocument();

    // Sidebar displays concise status badge instead of raw technical lastError banner
    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    expect(within(nav).getByText("连接异常")).toBeInTheDocument();
    expect(nav.textContent).not.toContain("IPC");
    expect(nav.textContent).not.toContain("TimedOut");
    expect(nav.querySelector('[role="alert"]')).toBeNull();

    // Even if refresh list query rejects while cached rows exist, cached rows remain rendered without destructive error block
    failRefetch = true;
    await user.click(screen.getByRole("button", { name: "仅未读" }));
    expect(
      within(listRegion).queryByRole("heading", { name: "暂时无法读取邮件列表" }),
    ).not.toBeInTheDocument();
    expect(listRegion.querySelector('[data-slot="alert"]')).toBeNull();
  });

  it("JSO-453: lazy-pulls secondary folders once per scope, paginates older remote mail, and supports en locale switching", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport({
      accounts: DEFAULT_MOCK_ACCOUNTS.map((a) => ({
        ...a,
        syncStatus: "idle" as const,
      })),
      folderSyncStates: [
        {
          accountId: "acc-gmail-personal",
          folderRole: "spam",
          initialSyncCompleted: false,
          hasMoreRemote: true,
          backfillOldestUid: null,
        },
        {
          accountId: "acc-gmail-personal",
          folderRole: "trash",
          initialSyncCompleted: true,
          hasMoreRemote: true,
          backfillOldestUid: 1200,
        },
      ],
    });
    const syncSpy = vi.spyOn(transport, "triggerAccountSync");

    renderWorkbench(transport);
    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });

    // Entering Spam with !initialSyncCompleted triggers one lazy pull
    await user.click(within(nav).getByRole("button", { name: /^垃圾信箱/ }));
    await waitFor(() => {
      expect(syncSpy).toHaveBeenCalledWith({
        folderRole: "spam",
        fetchOlder: false,
      });
    });

    // Re-visiting Spam does not duplicate initial pull, and Trash with hasMoreRemote shows Load Older button
    syncSpy.mockClear();
    await user.click(within(nav).getByRole("button", { name: /^全部邮件/ }));
    await user.click(within(nav).getByRole("button", { name: /^垃圾信箱/ }));
    expect(syncSpy).not.toHaveBeenCalled();

    await user.click(within(nav).getByRole("button", { name: "展开 回收站 账号列表" }));
    const trashSub = nav.querySelector('[data-folder-sub="trash"]') as HTMLElement;
    await user.click(
      trashSub.querySelector('[data-account-id="acc-gmail-personal"]') as HTMLElement,
    );
    const loadOlderBtn = await screen.findByRole("button", { name: "加载更早邮件" });
    await user.click(loadOlderBtn);
    await waitFor(() => {
      expect(syncSpy).toHaveBeenCalledWith({
        accountId: "acc-gmail-personal",
        folderRole: "trash",
        fetchOlder: true,
      });
    });

    // Dynamic x18n switching to English updates folders, categories, and toolbar sync aria-label
    await act(async () => {
      await i18n.changeLanguage("en");
    });
    expect(
      await within(nav).findByRole("button", { name: /^Trash/ }),
    ).toBeInTheDocument();
    expect(within(nav).getByRole("button", { name: /^Spam/ })).toBeInTheDocument();
    expect(
      within(nav).getByRole("button", { name: /Verification/ }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Sync mail" }),
    ).toBeInTheDocument();

    await act(async () => {
      await i18n.changeLanguage("zh-CN");
    });
  });

  it("JSO-453: passes folderRole on manual secondary folder sync and guards failed fetchOlder against scroll retry loops", async () => {
    const user = userEvent.setup();
    const spamMessages = Array.from({ length: 18 }, (_, index) => ({
      id: `msg-spam-${index + 1}`,
      accountId: "acc-gmail-personal",
      threadId: `thread-spam-${index + 1}`,
      categoryId: "spam",
      fromName: "Bulk Sender",
      fromEmail: `spam-${index + 1}@example.invalid`,
      toEmails: ["alex.chen@gmail.com"],
      ccEmails: [],
      subject: `垃圾邮件测试条目 ${index + 1}`,
      bodyText: "正文内容",
      sanitizedHtmlUrl: "about:blank",
      hasRemoteImages: false,
      remoteImageCount: 0,
      attachments: [],
      receivedAt: `2026-12-03T10:${String(59 - index).padStart(2, "0")}:00+08:00`,
      urgency: "silent" as const,
      isRead: true,
      folderRole: "spam" as const,
      isStarred: false,
    }));

    const transport = new BrowserMockTransport({
      accounts: DEFAULT_MOCK_ACCOUNTS.map((a) => ({
        ...a,
        syncStatus: "idle" as const,
      })),
      spamMessages,
      folderSyncStates: [
        {
          accountId: "acc-gmail-personal",
          folderRole: "spam",
          initialSyncCompleted: true,
          hasMoreRemote: true,
          backfillOldestUid: 500,
        },
      ],
    });

    const baseTrigger = transport.triggerAccountSync.bind(transport);
    let failOlderOnce = true;
    const syncSpy = vi
      .spyOn(transport, "triggerAccountSync")
      .mockImplementation(async (input = {}) => {
        if (input.fetchOlder && failOlderOnce) {
          failOlderOnce = false;
          throw new Error("Daemon IPC TimedOut stage=fetch_older");
        }
        return baseTrigger(input);
      });

    renderWorkbench(transport);
    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    await user.click(within(nav).getByRole("button", { name: /^垃圾信箱/ }));
    expect(
      await screen.findByRole("heading", { level: 1, name: "垃圾信箱" }),
    ).toBeInTheDocument();

    // Clicking top-bar sync in secondary folder passes folderRole: "spam", fetchOlder: false
    await user.click(screen.getByRole("button", { name: "同步邮件" }));
    await waitFor(() => {
      expect(syncSpy).toHaveBeenCalledWith({
        folderRole: "spam",
        fetchOlder: false,
      });
    });

    // Scroll to bottom -> auto fetchOlder fails once and NEVER enters an infinite retry loop
    syncSpy.mockClear();
    const scroller = screen.getByTestId("message-list-scroll");
    act(() => {
      Object.defineProperty(scroller, "scrollTop", {
        value: 1400,
        writable: true,
        configurable: true,
      });
      fireEvent.scroll(scroller);
    });

    const retryOlderBtn = await screen.findByRole("button", {
      name: "重试加载更早邮件",
    });
    expect(retryOlderBtn).toBeInTheDocument();

    await act(async () => {
      await new Promise((r) => setTimeout(r, 80));
    });
    expect(syncSpy).toHaveBeenCalledTimes(1);
    expect(syncSpy).toHaveBeenCalledWith({
      accountId: "acc-gmail-personal",
      folderRole: "spam",
      fetchOlder: true,
    });

    // Manual retry succeeds cleanly
    await user.click(retryOlderBtn);
    await waitFor(() => {
      expect(syncSpy).toHaveBeenCalledTimes(2);
    });
  });

  it("prevents fixed shrink-0 list column overflow on narrow desktop split and caps cleanup/batch bar heights", async () => {
    const user = userEvent.setup();
    const originalResizeObserver = globalThis.ResizeObserver;
    const resizeCallbacks: ResizeObserverCallback[] = [];
    globalThis.ResizeObserver = class MockResizeObserver {
      constructor(cb: ResizeObserverCallback) {
        resizeCallbacks.push(cb);
      }
      observe() {}
      unobserve() {}
      disconnect() {}
    };

    try {
      renderWorkbench();

      await screen.findByRole("list", { name: "邮件会话列表" });
      const splitContainer = screen.getByTestId("workbench-split-layout");
      const listCol = screen.getByTestId("message-list-column");
      const readerCol = screen.getByTestId("reading-pane-column");

      // Normal desktop keeps shrink-0 on list column and min-w-0 flex-1 on reading pane
      expect(listCol.className).toContain("shrink-0");
      expect(readerCol.className).toContain("min-w-0");
      expect(readerCol.className).toContain("flex-1");

      // Simulate narrow desktop split (e.g. 768px window with 264px expanded sidebar => 504px)
      act(() => {
        for (const cb of resizeCallbacks) {
          cb(
            [
              {
                target: splitContainer,
                contentRect: { width: 504, height: 700 } as DOMRectReadOnly,
              } as unknown as ResizeObserverEntry,
            ],
            {} as ResizeObserver,
          );
        }
      });

      expect(listCol.className).not.toContain("shrink-0");
      expect(listCol.className).toContain("shrink");
      expect(listCol.style.width).toBe("211px");

      // Cleanup bar is hidden in unified inbox; select an AI category first
      expect(
        screen.queryByRole("region", { name: "分类批量清理工具栏" }),
      ).not.toBeInTheDocument();
      const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
      await user.click(within(nav).getByRole("button", { name: /营销推广/ }));
      await screen.findByRole("heading", { level: 1, name: "营销推广" });

      const cleanupBar = screen.getByRole("region", { name: "分类批量清理工具栏" });
      await user.click(within(cleanupBar).getByRole("button", { name: "批量清理与退订" }));
      const expandedCleanup = cleanupBar.querySelector(".max-h-\\[34svh\\]");
      expect(expandedCleanup).not.toBeNull();
      expect(expandedCleanup!.className).toContain("overflow-y-auto");

      await user.click(screen.getByRole("button", { name: "批量选择" }));
      const batchBar = screen.getByRole("region", { name: "批量操作栏" });
      expect(batchBar.className).toContain("max-h-[24svh]");
      expect(batchBar.className).toContain("overflow-y-auto");
      expect(batchBar.className).toContain("min-w-0");
    } finally {
      globalThis.ResizeObserver = originalResizeObserver;
    }
  });

  it("renders 5 single-open accordion folder trees with default All Mail expansion, ProviderIcon, and O(1) per-account counts", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const folderCountsSpy = vi.spyOn(transport, "getFolderCounts");
    renderWorkbench(transport);

    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    await within(nav).findByText("个人主邮箱");
    await screen.findByRole("list", { name: "邮件会话列表" });

    // No duplicate "合并收件箱" or "Unified Inbox" copy in navigation or list header chrome
    expect(within(nav).queryByText(/合并收件箱/)).not.toBeInTheDocument();
    expect(within(nav).queryByText(/Unified Inbox/i)).not.toBeInTheDocument();
    const listHeader = screen
      .getByRole("region", { name: "邮件列表" })
      .querySelector("header") as HTMLElement;
    expect(within(listHeader).queryByText(/合并收件箱/)).not.toBeInTheDocument();
    expect(within(listHeader).queryByText(/Unified Inbox/i)).not.toBeInTheDocument();

    // Exactly 5 folder trees; only "inbox" ("全部邮件") is expanded initially
    const rootButtons = nav.querySelectorAll('[data-slot="sidebar-menu-button"][data-folder-role]');
    expect(Array.from(rootButtons).map((el) => el.getAttribute("data-folder-role"))).toEqual([
      "inbox",
      "starred",
      "archive",
      "spam",
      "trash",
    ]);

    const inboxToggle = within(nav).getByRole("button", { name: "收起 全部邮件 账号列表" });
    const archiveToggle = within(nav).getByRole("button", { name: "展开 已归档 账号列表" });
    expect(inboxToggle).toHaveAttribute("aria-expanded", "true");
    expect(archiveToggle).toHaveAttribute("aria-expanded", "false");
    expect(nav.querySelector('[data-folder-sub="inbox"]')).not.toBeNull();
    expect(nav.querySelector('[data-folder-sub="archive"]')).toBeNull();

    // JSO-468: Folder row shares one unified surface container with transparent, non-penetrating chevron toggle
    const inboxRow = nav.querySelector('[data-folder-row="inbox"]') as HTMLElement;
    const archiveRow = nav.querySelector('[data-folder-row="archive"]') as HTMLElement;
    expect(inboxRow).not.toBeNull();
    expect(inboxRow).toHaveAttribute("data-active", "true");
    expect(inboxRow.contains(inboxToggle)).toBe(true);
    expect(inboxRow.contains(nav.querySelector('[data-folder-role="inbox"]'))).toBe(true);
    expect(archiveRow).toHaveAttribute("data-active", "false");
    expect(archiveRow.contains(archiveToggle)).toBe(true);
    expect(inboxToggle.className).toContain("bg-transparent");
    expect(inboxToggle.className).not.toContain("hover:bg-sidebar-accent");
    expect(inboxToggle.className).not.toContain("bg-muted");
    expect(archiveToggle.className).toContain("bg-transparent");
    expect(archiveToggle.className).not.toContain("hover:bg-sidebar-accent");

    // ProviderIcon SVG and per-account counts under expanded "全部邮件"
    const inboxSub = nav.querySelector('[data-folder-sub="inbox"]') as HTMLElement;
    expect(inboxSub.querySelector('[data-provider-icon="gmail"]')).not.toBeNull();
    expect(inboxSub.querySelector('[data-provider-icon="feishu"]')).not.toBeNull();
    expect(inboxSub.querySelector('[data-provider-icon="netease_163"]')).not.toBeNull();
    expect(inboxSub.querySelector('[data-provider-icon="qq"]')).not.toBeNull();

    const gmailInboxItem = inboxSub.querySelector('[data-account-id="acc-gmail-personal"]') as HTMLElement;
    expect(gmailInboxItem.querySelector('[data-account-folder-count]')).toHaveTextContent("3");
    const qqInboxItem = inboxSub.querySelector('[data-account-id="acc-qq-archive"]') as HTMLElement;
    expect(qqInboxItem.querySelector('[data-account-folder-count]')).toHaveTextContent("1");

    // Clicking Archive chevron expands Archive and automatically collapses Inbox (single-open accordion)
    // without switching the active folder selection (no click penetration)
    await user.click(archiveToggle);
    expect(within(nav).getByRole("button", { name: "展开 全部邮件 账号列表" })).toHaveAttribute(
      "aria-expanded",
      "false",
    );
    expect(within(nav).getByRole("button", { name: "收起 已归档 账号列表" })).toHaveAttribute(
      "aria-expanded",
      "true",
    );
    expect(nav.querySelector('[data-folder-sub="inbox"]')).toBeNull();
    const archiveSub = nav.querySelector('[data-folder-sub="archive"]') as HTMLElement;
    expect(archiveSub).not.toBeNull();
    expect(inboxRow).toHaveAttribute("data-active", "true");
    expect(archiveRow).toHaveAttribute("data-active", "false");

    // Active heading is still 全部邮件 until user clicks Archive root or sub-account
    expect(
      screen.getByRole("heading", { level: 1, name: "全部邮件" }),
    ).toBeInTheDocument();

    // Archive per-account unread counts default to 0, and switching to total mode reveals O(1) totals (gmail: 1, qq: 0)
    expect(
      (archiveSub.querySelector('[data-account-id="acc-gmail-personal"]') as HTMLElement)
        .querySelector('[data-account-folder-count]'),
    ).toHaveTextContent("0");
    const countToggle = screen.getByRole("button", { name: /当前显示未读数/ });
    await user.click(countToggle);
    expect(
      (archiveSub.querySelector('[data-account-id="acc-gmail-personal"]') as HTMLElement)
        .querySelector('[data-account-folder-count]'),
    ).toHaveTextContent("1");
    expect(
      (archiveSub.querySelector('[data-account-id="acc-qq-archive"]') as HTMLElement)
        .querySelector('[data-account-folder-count]'),
    ).toHaveTextContent("0");
    await user.click(countToggle);

    // Clicking sub-account under Archive filters to (archive, acc-gmail-personal)
    await user.click(
      archiveSub.querySelector('[data-account-id="acc-gmail-personal"]') as HTMLElement,
    );
    const listRegion = screen.getByRole("region", { name: "邮件列表" });
    expect(
      await within(listRegion).findByRole("heading", { level: 1, name: "个人主邮箱 · 已归档" }),
    ).toBeInTheDocument();
    expect(
      await within(listRegion).findByText("Apple Developer Program Annual Renewal Receipt"),
    ).toBeInTheDocument();

    // Switching to an AI category then clicking 全部邮件 root clears both selectedAccountId and selectedCategoryId
    await user.click(within(nav).getByRole("button", { name: /营销推广/ }));
    expect(
      await within(listRegion).findByRole("heading", { level: 1, name: "营销推广" }),
    ).toBeInTheDocument();

    await user.click(within(nav).getByRole("button", { name: /^全部邮件/ }));
    expect(
      await within(listRegion).findByRole("heading", { level: 1, name: "全部邮件" }),
    ).toBeInTheDocument();
    expect(
      await within(listRegion).findByText("登录校验验证码 849216（5 分钟内有效）"),
    ).toBeInTheDocument();

    // O(1) guarantee: getFolderCounts is never called N*M times across account switches
    expect(folderCountsSpy).toHaveBeenCalledTimes(1);
    expect(folderCountsSpy).toHaveBeenCalledWith({});
  });

  it("displays All Mail instead of Unified Inbox in English locale", async () => {
    await act(async () => {
      await i18n.changeLanguage("en");
    });
    try {
      renderWorkbench();
      expect(
        await screen.findByRole("heading", { level: 1, name: "All Mail" }),
      ).toBeInTheDocument();
      const nav = screen.getByRole("navigation", { name: "Tuulik navigation" });
      expect(within(nav).getByRole("button", { name: /^All Mail/ })).toBeInTheDocument();
      expect(screen.queryByText(/Unified Inbox/i)).not.toBeInTheDocument();
    } finally {
      await act(async () => {
        await i18n.changeLanguage("zh-CN");
      });
    }
  });

  it("persists collapsed none accordion state in localStorage across remounts", async () => {
    const user = userEvent.setup();
    const { unmount } = renderWorkbench();

    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    const collapseInbox = await within(nav).findByRole("button", {
      name: "收起 全部邮件 账号列表",
    });
    await user.click(collapseInbox);
    expect(window.localStorage.getItem("tuulik.sidebarExpandedFolder")).toBe("none");
    expect(nav.querySelector("[data-folder-sub]")).toBeNull();

    unmount();
    renderWorkbench();
    const remountedNav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    expect(
      await within(remountedNav).findByRole("button", {
        name: "展开 全部邮件 账号列表",
      }),
    ).toHaveAttribute("aria-expanded", "false");
    expect(remountedNav.querySelector("[data-folder-sub]")).toBeNull();
  });

  it("JSO-467: shows skeleton without Empty flash on unsynced secondary folder, preserves loading across switches, bypasses 250ms throttle, and waits for active refetch before settling", async () => {
    const user = userEvent.setup();
    const accounts = [
      {
        ...DEFAULT_MOCK_ACCOUNTS[0]!,
        syncStatus: "idle" as const,
      },
    ];
    let spamCompleted = false;
    let spamItems: NonNullable<
      NonNullable<ConstructorParameters<typeof BrowserMockTransport>[0]>["spamMessages"]
    > = [];
    let deferRefetch = false;
    let resolveListRefetch: (() => void) | null = null;
    let resolveStatesRefetch: (() => void) | null = null;

    const transport = new BrowserMockTransport({
      accounts,
      spamMessages: [],
      folderSyncStates: [
        {
          accountId: "acc-gmail-personal",
          folderRole: "spam",
          initialSyncCompleted: false,
          hasMoreRemote: false,
          backfillOldestUid: null,
        },
      ],
    });
    const baseListMessages = transport.listMessages.bind(transport);
    vi.spyOn(transport, "listMessages").mockImplementation(async (input = {}) => {
      if (input.folderRole === "spam") {
        if (deferRefetch) {
          await new Promise<void>((resolve) => {
            resolveListRefetch = resolve;
          });
        }
        return {
          items: spamItems.map((m) => ({
            id: m.id,
            accountId: m.accountId,
            threadId: m.threadId,
            fromName: m.fromName,
            fromEmail: m.fromEmail,
            subject: m.subject,
            snippet: m.bodyText,
            categoryId: m.categoryId,
            urgency: m.urgency,
            folderRole: m.folderRole,
            isRead: m.isRead,
            isStarred: m.isStarred,
            hasAttachments: false,
            receivedAt: m.receivedAt,
          })),
          total: spamItems.length,
          hasMore: false,
          nextCursor: null,
        };
      }
      return baseListMessages(input);
    });
    vi.spyOn(transport, "listFolderSyncStates").mockImplementation(async () => {
      if (deferRefetch) {
        await new Promise<void>((resolve) => {
          resolveStatesRefetch = resolve;
        });
      }
      return {
        states: [
          {
            accountId: "acc-gmail-personal",
            folderRole: "spam",
            initialSyncCompleted: spamCompleted,
            hasMoreRemote: false,
            backfillOldestUid: null,
          },
        ],
      };
    });
    const syncSpy = vi.spyOn(transport, "triggerAccountSync").mockResolvedValue({
      syncedAccounts: 0,
      fetchedMessages: 0,
      errors: [],
      acceptedAccounts: ["acc-gmail-personal"],
      inProgressAccounts: [],
    });

    let emitDaemon!: (evt: { payload: DaemonEventPayload }) => void;
    const mockListenDaemon: DaemonEventListener = vi.fn(async (_name, handler) => {
      emitDaemon = handler;
      return () => {};
    });

    function Harness() {
      useDaemonEvents({
        enabled: true,
        throttleMs: 250,
        listenFn: mockListenDaemon,
      });
      return <TuulikWorkbench />;
    }

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <Harness />
      </AppProviders>,
    );

    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    await within(nav).findByText("个人主邮箱");
    await waitFor(() => {
      expect(mockListenDaemon).toHaveBeenCalledTimes(1);
    });

    // Enter unsynced Spam -> shows cloud-sync loading skeleton, NEVER Empty
    await user.click(within(nav).getByRole("button", { name: /^垃圾信箱/ }));
    await waitFor(() => {
      expect(syncSpy).toHaveBeenCalledWith({
        accountId: "acc-gmail-personal",
        folderRole: "spam",
        fetchOlder: false,
      });
    });
    expect(await screen.findByTestId("folder-lazy-sync-loading")).toBeInTheDocument();
    expect(screen.getByText("正在从云端同步该文件夹邮件…")).toBeInTheDocument();
    expect(screen.queryByText("垃圾信箱暂无邮件")).not.toBeInTheDocument();

    await act(async () => {
      await i18n.changeLanguage("en");
    });
    expect(
      screen.getByText("Syncing messages for this folder from the cloud…"),
    ).toBeInTheDocument();
    await act(async () => {
      await i18n.changeLanguage("zh-CN");
    });

    // Switch away to All Mail and back -> preserves in-flight loading without re-triggering
    syncSpy.mockClear();
    await user.click(within(nav).getByRole("button", { name: /^全部邮件/ }));
    await user.click(within(nav).getByRole("button", { name: /^垃圾信箱/ }));
    expect(syncSpy).not.toHaveBeenCalled();
    expect(screen.getByTestId("folder-lazy-sync-loading")).toBeInTheDocument();

    // Emit Completed while active refetch Promises are still deferred -> loading MUST stay visible (no Empty flash)
    spamCompleted = true;
    spamItems = [
      {
        id: "msg-spam-lazy-1",
        accountId: "acc-gmail-personal",
        threadId: "thr-spam-lazy-1",
        categoryId: "spam",
        fromName: "Promo",
        fromEmail: "promo@example.invalid",
        toEmails: ["alex.chen@gmail.com"],
        ccEmails: [],
        subject: "云端懒加载垃圾邮件",
        bodyText: "正文",
        sanitizedHtmlUrl: "about:blank",
        hasRemoteImages: false,
        remoteImageCount: 0,
        attachments: [],
        receivedAt: "2026-12-05T10:00:00+08:00",
        urgency: "silent",
        isRead: true,
        folderRole: "spam",
        isStarred: false,
      },
    ];
    deferRefetch = true;
    act(() => {
      emitDaemon({
        payload: {
          event: "folderSyncStateChanged",
          accountId: "acc-gmail-personal",
          folderRole: "spam",
          phase: "completed",
          error: null,
        },
      });
    });

    // Immediate invalidation bypassed 250ms throttle and triggered active refetch
    await waitFor(() => {
      expect(resolveListRefetch).not.toBeNull();
      expect(resolveStatesRefetch).not.toBeNull();
    });
    expect(screen.getByTestId("folder-lazy-sync-loading")).toBeInTheDocument();
    expect(screen.queryByText("垃圾信箱暂无邮件")).not.toBeInTheDocument();

    // Resolve active refetches -> loading exits cleanly and displays the newly fetched message
    deferRefetch = false;
    await act(async () => {
      resolveListRefetch?.();
      resolveStatesRefetch?.();
    });
    expect(await screen.findByText("云端懒加载垃圾邮件")).toBeInTheDocument();
    expect(screen.queryByTestId("folder-lazy-sync-loading")).not.toBeInTheDocument();
  });

  it("JSO-467: renders true Empty when settled with 0 messages, sanitized retryable error on Failed (zh-CN & en), and multi-account partial loading banner", async () => {
    const user = userEvent.setup();
    const accounts = [
      { ...DEFAULT_MOCK_ACCOUNTS[0]!, syncStatus: "idle" as const },
      { ...DEFAULT_MOCK_ACCOUNTS[1]!, syncStatus: "idle" as const },
    ];
    let archiveItems: NonNullable<
      NonNullable<ConstructorParameters<typeof BrowserMockTransport>[0]>["archivedMessages"]
    > = [];
    const completedSet = new Set<string>();

    const transport = new BrowserMockTransport({
      accounts,
      archivedMessages: [],
      spamMessages: [],
      folderSyncStates: [
        {
          accountId: "acc-gmail-personal",
          folderRole: "archive",
          initialSyncCompleted: false,
          hasMoreRemote: false,
          backfillOldestUid: null,
        },
        {
          accountId: "acc-feishu-work",
          folderRole: "archive",
          initialSyncCompleted: false,
          hasMoreRemote: false,
          backfillOldestUid: null,
        },
        {
          accountId: "acc-gmail-personal",
          folderRole: "spam",
          initialSyncCompleted: false,
          hasMoreRemote: false,
          backfillOldestUid: null,
        },
        {
          accountId: "acc-feishu-work",
          folderRole: "spam",
          initialSyncCompleted: false,
          hasMoreRemote: false,
          backfillOldestUid: null,
        },
      ],
    });
    const baseListMessages = transport.listMessages.bind(transport);
    vi.spyOn(transport, "listMessages").mockImplementation(async (input = {}) => {
      if (input.folderRole === "archive") {
        return {
          items: archiveItems.map((m) => ({
            id: m.id,
            accountId: m.accountId,
            threadId: m.threadId,
            fromName: m.fromName,
            fromEmail: m.fromEmail,
            subject: m.subject,
            snippet: m.bodyText,
            categoryId: m.categoryId,
            urgency: m.urgency,
            folderRole: m.folderRole,
            isRead: m.isRead,
            isStarred: m.isStarred,
            hasAttachments: false,
            receivedAt: m.receivedAt,
          })),
          total: archiveItems.length,
          hasMore: false,
          nextCursor: null,
        };
      }
      if (input.folderRole === "spam") {
        return { items: [], total: 0, hasMore: false, nextCursor: null };
      }
      return baseListMessages(input);
    });
    vi.spyOn(transport, "listFolderSyncStates").mockImplementation(async () => ({
      states: [
        {
          accountId: "acc-gmail-personal",
          folderRole: "archive",
          initialSyncCompleted: completedSet.has("acc-gmail-personal:archive"),
          hasMoreRemote: false,
          backfillOldestUid: null,
        },
        {
          accountId: "acc-feishu-work",
          folderRole: "archive",
          initialSyncCompleted: completedSet.has("acc-feishu-work:archive"),
          hasMoreRemote: false,
          backfillOldestUid: null,
        },
        {
          accountId: "acc-gmail-personal",
          folderRole: "spam",
          initialSyncCompleted: completedSet.has("acc-gmail-personal:spam"),
          hasMoreRemote: false,
          backfillOldestUid: null,
        },
        {
          accountId: "acc-feishu-work",
          folderRole: "spam",
          initialSyncCompleted: completedSet.has("acc-feishu-work:spam"),
          hasMoreRemote: false,
          backfillOldestUid: null,
        },
      ],
    }));
    const syncSpy = vi.spyOn(transport, "triggerAccountSync").mockResolvedValue({
      syncedAccounts: 0,
      fetchedMessages: 0,
      errors: [],
      acceptedAccounts: ["acc-gmail-personal", "acc-feishu-work"],
      inProgressAccounts: [],
    });

    let emitDaemon!: (evt: { payload: DaemonEventPayload }) => void;
    const mockListenDaemon: DaemonEventListener = vi.fn(async (_name, handler) => {
      emitDaemon = handler;
      return () => {};
    });

    function Harness() {
      useDaemonEvents({ enabled: true, listenFn: mockListenDaemon });
      return <TuulikWorkbench />;
    }

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <Harness />
      </AppProviders>,
    );

    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    await within(nav).findByText("个人主邮箱");
    await waitFor(() => {
      expect(mockListenDaemon).toHaveBeenCalledTimes(1);
    });

    // 1. Multi-account Archive: acc-gmail-personal finishes with 1 message while acc-feishu-work is still loading
    await user.click(within(nav).getByRole("button", { name: /^已归档/ }));
    expect(await screen.findByTestId("folder-lazy-sync-loading")).toBeInTheDocument();

    completedSet.add("acc-gmail-personal:archive");
    archiveItems = [
      {
        id: "msg-arch-partial-1",
        accountId: "acc-gmail-personal",
        threadId: "thr-arch-1",
        categoryId: "work",
        fromName: "Receipt",
        fromEmail: "receipt@example.com",
        toEmails: ["alex.chen@gmail.com"],
        ccEmails: [],
        subject: "首账号已就绪归档邮件",
        bodyText: "正文",
        sanitizedHtmlUrl: "about:blank",
        hasRemoteImages: false,
        remoteImageCount: 0,
        attachments: [],
        receivedAt: "2026-12-05T09:00:00+08:00",
        urgency: "digest",
        isRead: true,
        folderRole: "archive",
        isStarred: false,
      },
    ];
    act(() => {
      emitDaemon({
        payload: {
          event: "folderSyncStateChanged",
          accountId: "acc-gmail-personal",
          folderRole: "archive",
          phase: "completed",
          error: null,
        },
      });
    });

    expect(await screen.findByText("首账号已就绪归档邮件")).toBeInTheDocument();
    expect(screen.getByTestId("folder-lazy-sync-banner")).toHaveTextContent(
      "部分账号仍在从云端加载该文件夹邮件…",
    );

    // Verify English partial-loading banner copy
    await act(async () => {
      await i18n.changeLanguage("en");
    });
    expect(screen.getByTestId("folder-lazy-sync-banner")).toHaveTextContent(
      "Some accounts are still syncing this folder from the cloud…",
    );
    await act(async () => {
      await i18n.changeLanguage("zh-CN");
    });

    // Remaining account completes -> top loading banner disappears
    completedSet.add("acc-feishu-work:archive");
    act(() => {
      emitDaemon({
        payload: {
          event: "folderSyncStateChanged",
          accountId: "acc-feishu-work",
          folderRole: "archive",
          phase: "completed",
          error: null,
        },
      });
    });
    await waitFor(() => {
      expect(screen.queryByTestId("folder-lazy-sync-banner")).not.toBeInTheDocument();
    });

    // 2. Spam failure -> sanitized Chinese/English error + retry button (no raw stack/credentials)
    syncSpy.mockClear();
    await user.click(within(nav).getByRole("button", { name: /^垃圾信箱/ }));
    expect(await screen.findByTestId("folder-lazy-sync-loading")).toBeInTheDocument();

    act(() => {
      emitDaemon({
        payload: {
          event: "folderSyncStateChanged",
          accountId: "acc-gmail-personal",
          folderRole: "spam",
          phase: "failed",
          error: "IMAP TimedOut tokio worker secret=hunter2",
        },
      });
      emitDaemon({
        payload: {
          event: "folderSyncStateChanged",
          accountId: "acc-feishu-work",
          folderRole: "spam",
          phase: "completed",
          error: null,
        },
      });
    });

    expect(await screen.findByText("云端邮件拉取失败")).toBeInTheDocument();
    expect(document.body.textContent).not.toContain("tokio");
    expect(document.body.textContent).not.toContain("hunter2");
    expect(document.body.textContent).not.toContain("IMAP");

    // Verify English error + retry copy
    await act(async () => {
      await i18n.changeLanguage("en");
    });
    expect(screen.getByText("Unable to load folder messages")).toBeInTheDocument();
    const retryBtnEn = screen.getByRole("button", { name: "Retry loading" });
    await act(async () => {
      await i18n.changeLanguage("zh-CN");
    });

    // Click Retry -> re-triggers sync & enters loading, then settles into true Empty when 0 messages
    await user.click(screen.getByRole("button", { name: "重试加载" }));
    expect(retryBtnEn).not.toBeInTheDocument();
    expect(syncSpy).toHaveBeenCalledTimes(2);
    expect(await screen.findByTestId("folder-lazy-sync-loading")).toBeInTheDocument();

    completedSet.add("acc-gmail-personal:spam");
    completedSet.add("acc-feishu-work:spam");
    act(() => {
      emitDaemon({
        payload: {
          event: "folderSyncStateChanged",
          accountId: "acc-gmail-personal",
          folderRole: "spam",
          phase: "completed",
          error: null,
        },
      });
      emitDaemon({
        payload: {
          event: "folderSyncStateChanged",
          accountId: "acc-feishu-work",
          folderRole: "spam",
          phase: "completed",
          error: null,
        },
      });
    });

    expect(await screen.findByText("垃圾信箱暂无邮件")).toBeInTheDocument();
  });

  it("JSO-467: releases loading via 25s safety timeout and clears timers on unmount", async () => {
    vi.useFakeTimers();
    try {
      const transport = new BrowserMockTransport({
        accounts: [{ ...DEFAULT_MOCK_ACCOUNTS[0]!, syncStatus: "idle" as const }],
        archivedMessages: [],
        folderSyncStates: [
          {
            accountId: "acc-gmail-personal",
            folderRole: "archive",
            initialSyncCompleted: false,
            hasMoreRemote: false,
            backfillOldestUid: null,
          },
        ],
      });
      vi.spyOn(transport, "triggerAccountSync").mockResolvedValue({
        syncedAccounts: 0,
        fetchedMessages: 0,
        errors: [],
        acceptedAccounts: ["acc-gmail-personal"],
        inProgressAccounts: [],
      });

      const { unmount } = renderWorkbench(transport);
      await act(async () => {
        await vi.advanceTimersByTimeAsync(20);
      });

      const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
      fireEvent.click(within(nav).getByRole("button", { name: /^已归档/ }));
      await act(async () => {
        await vi.advanceTimersByTimeAsync(20);
      });

      expect(screen.getByTestId("folder-lazy-sync-loading")).toBeInTheDocument();

      await act(async () => {
        await vi.advanceTimersByTimeAsync(24_900);
      });
      expect(screen.getByTestId("folder-lazy-sync-loading")).toBeInTheDocument();

      await act(async () => {
        await vi.advanceTimersByTimeAsync(200);
      });
      expect(screen.queryByTestId("folder-lazy-sync-loading")).not.toBeInTheDocument();
      expect(screen.getByText("暂无已归档邮件")).toBeInTheDocument();

      unmount();
    } finally {
      vi.useRealTimers();
    }
  });

  it("JSO-467: keeps fetchOlder spinner active until FolderSyncStateChanged completed + active refetch finishes, and supports BrowserMockTransport async folder sync", async () => {
    const user = userEvent.setup();
    const trashMessages = Array.from({ length: 18 }, (_, index) => ({
      id: `msg-trash-page1-${index + 1}`,
      accountId: "acc-gmail-personal",
      threadId: `thr-trash-p1-${index + 1}`,
      categoryId: "work",
      fromName: "System",
      fromEmail: "sys@example.com",
      toEmails: ["alex.chen@gmail.com"],
      ccEmails: [],
      subject: `回收站分页邮件 ${index + 1}`,
      bodyText: "正文",
      sanitizedHtmlUrl: "about:blank",
      hasRemoteImages: false,
      remoteImageCount: 0,
      attachments: [],
      receivedAt: `2026-12-03T10:${String(59 - index).padStart(2, "0")}:00+08:00`,
      urgency: "silent" as const,
      isRead: true,
      folderRole: "trash" as const,
      isStarred: false,
    }));

    const transport = new BrowserMockTransport({
      accounts: [{ ...DEFAULT_MOCK_ACCOUNTS[0]!, syncStatus: "idle" as const }],
      trashedMessages: trashMessages,
      folderSyncStates: [
        {
          accountId: "acc-gmail-personal",
          folderRole: "spam",
          initialSyncCompleted: false,
          hasMoreRemote: false,
          backfillOldestUid: null,
        },
        {
          accountId: "acc-gmail-personal",
          folderRole: "trash",
          initialSyncCompleted: true,
          hasMoreRemote: true,
          backfillOldestUid: 500,
        },
      ],
      folderSyncDelayMs: 25,
      folderSyncLazyMessages: {
        "acc-gmail-personal:spam": [
          {
            id: "msg-mock-async-spam-1",
            accountId: "acc-gmail-personal",
            threadId: "thr-mock-spam-1",
            categoryId: "spam",
            fromName: "Mock Cloud",
            fromEmail: "cloud@example.invalid",
            toEmails: ["alex.chen@gmail.com"],
            ccEmails: [],
            subject: "BrowserMock 异步懒加载邮件",
            bodyText: "内容",
            sanitizedHtmlUrl: "about:blank",
            hasRemoteImages: false,
            remoteImageCount: 0,
            attachments: [],
            receivedAt: "2026-12-05T11:00:00+08:00",
            urgency: "silent",
            isRead: true,
            folderRole: "spam",
            isStarred: false,
          },
        ],
      },
    });

    function MockDaemonHarness() {
      useDaemonEvents();
      return <TuulikWorkbench />;
    }

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <MockDaemonHarness />
      </AppProviders>,
    );

    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    await within(nav).findByText("个人主邮箱");

    // 1. BrowserMockTransport async folder sync emits Started -> Completed and delivers lazy message
    await user.click(within(nav).getByRole("button", { name: /^垃圾信箱/ }));
    const listRegion = screen.getByRole("region", { name: "邮件列表" });
    expect(
      await within(listRegion).findByText("BrowserMock 异步懒加载邮件"),
    ).toBeInTheDocument();

    // 2. Switch to Trash and defer completion for fetchOlder -> spinner stays visible until Completed
    const baseTrigger = transport.triggerAccountSync.bind(transport);
    vi.spyOn(transport, "triggerAccountSync").mockImplementation(async (input = {}) => {
      if (input.fetchOlder) {
        transport.emitDaemonEvent({
          event: "folderSyncStateChanged",
          accountId: "acc-gmail-personal",
          folderRole: "trash",
          phase: "started",
          error: null,
        });
        return {
          syncedAccounts: 0,
          fetchedMessages: 0,
          errors: [],
          acceptedAccounts: ["acc-gmail-personal"],
          inProgressAccounts: [],
        };
      }
      return baseTrigger(input);
    });

    await user.click(within(nav).getByRole("button", { name: /^回收站/ }));
    const loadOlderBtn = await screen.findByRole("button", { name: "加载更早邮件" });
    await user.click(loadOlderBtn);

    // Trigger resolved, yet spinner MUST stay visible while waiting for FolderSyncStateChanged(completed)
    expect(await screen.findByText("正在从服务器加载更早邮件...")).toBeInTheDocument();

    // Check en copy while spinner is visible
    await act(async () => {
      await i18n.changeLanguage("en");
    });
    expect(screen.getByText("Loading earlier messages from server...")).toBeInTheDocument();
    await act(async () => {
      await i18n.changeLanguage("zh-CN");
    });

    // Emit Completed -> active refetch runs and spinner collapses cleanly
    act(() => {
      transport.emitDaemonEvent({
        event: "folderSyncStateChanged",
        accountId: "acc-gmail-personal",
        folderRole: "trash",
        phase: "completed",
        error: null,
      });
    });

    await waitFor(() => {
      expect(screen.queryByText("正在从服务器加载更早邮件...")).not.toBeInTheDocument();
    });
  });

  it("JSO-467: ignores excluded authExpired account errors in multi-account all-scope lazy sync", async () => {
    const user = userEvent.setup();
    const accounts = [
      { ...DEFAULT_MOCK_ACCOUNTS[0]!, syncStatus: "idle" as const },
      { ...DEFAULT_MOCK_ACCOUNTS[1]!, syncStatus: "idle" as const },
      { ...DEFAULT_MOCK_ACCOUNTS[2]!, syncStatus: "authExpired" as const },
    ];
    const completedSet = new Set<string>();
    const transport = new BrowserMockTransport({
      accounts,
      spamMessages: [],
      folderSyncStates: accounts.map((acc) => ({
        accountId: acc.id,
        folderRole: "spam" as const,
        initialSyncCompleted: false,
        hasMoreRemote: false,
        backfillOldestUid: null,
      })),
    });
    vi.spyOn(transport, "listFolderSyncStates").mockImplementation(async () => ({
      states: accounts.map((acc) => ({
        accountId: acc.id,
        folderRole: "spam" as const,
        initialSyncCompleted: completedSet.has(acc.id),
        hasMoreRemote: false,
        backfillOldestUid: null,
      })),
    }));

    let emitDaemon!: (evt: { payload: DaemonEventPayload }) => void;
    const mockListenDaemon: DaemonEventListener = vi.fn(async (_name, handler) => {
      emitDaemon = handler;
      return () => {};
    });

    vi.spyOn(transport, "triggerAccountSync").mockImplementation(async () => {
      emitDaemon({
        payload: {
          event: "folderSyncStateChanged",
          accountId: "acc-163-personal",
          folderRole: "spam",
          phase: "failed",
          error: "账号授权已过期或凭据无效，请重新登录后继续同步",
        },
      });
      return {
        syncedAccounts: 0,
        fetchedMessages: 0,
        errors: [
          {
            accountId: "acc-163-personal",
            message: "账号授权已过期或凭据无效，请重新登录后继续同步",
          },
        ],
        acceptedAccounts: ["acc-gmail-personal", "acc-feishu-work"],
        inProgressAccounts: [],
      };
    });

    function Harness() {
      useDaemonEvents({ enabled: true, listenFn: mockListenDaemon });
      return <TuulikWorkbench />;
    }

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <Harness />
      </AppProviders>,
    );

    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    await within(nav).findByText("个人主邮箱");
    await waitFor(() => {
      expect(mockListenDaemon).toHaveBeenCalledTimes(1);
    });

    await user.click(within(nav).getByRole("button", { name: /^垃圾信箱/ }));
    expect(await screen.findByTestId("folder-lazy-sync-loading")).toBeInTheDocument();

    completedSet.add("acc-gmail-personal");
    completedSet.add("acc-feishu-work");
    act(() => {
      emitDaemon({
        payload: {
          event: "folderSyncStateChanged",
          accountId: "acc-gmail-personal",
          folderRole: "spam",
          phase: "completed",
          error: null,
        },
      });
      emitDaemon({
        payload: {
          event: "folderSyncStateChanged",
          accountId: "acc-feishu-work",
          folderRole: "spam",
          phase: "completed",
          error: null,
        },
      });
    });

    expect(await screen.findByText("垃圾信箱暂无邮件")).toBeInTheDocument();
    expect(screen.queryByText("云端邮件拉取失败")).not.toBeInTheDocument();
  });

  it("JSO-467: settles synchronous triggerAccountSync completions immediately without waiting for 25s timeout", async () => {
    const user = userEvent.setup();
    let spamSynced = false;
    const transport = new BrowserMockTransport({
      accounts: [{ ...DEFAULT_MOCK_ACCOUNTS[0]!, syncStatus: "idle" as const }],
      spamMessages: [],
      folderSyncStates: [
        {
          accountId: "acc-gmail-personal",
          folderRole: "spam",
          initialSyncCompleted: false,
          hasMoreRemote: false,
          backfillOldestUid: null,
        },
      ],
    });
    vi.spyOn(transport, "listFolderSyncStates").mockImplementation(async () => ({
      states: [
        {
          accountId: "acc-gmail-personal",
          folderRole: "spam",
          initialSyncCompleted: spamSynced,
          hasMoreRemote: false,
          backfillOldestUid: null,
        },
      ],
    }));
    vi.spyOn(transport, "triggerAccountSync").mockImplementation(async () => {
      spamSynced = true;
      return {
        syncedAccounts: 1,
        fetchedMessages: 0,
        errors: [],
      };
    });

    renderWorkbench(transport);

    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    await within(nav).findByText("个人主邮箱");
    await user.click(within(nav).getByRole("button", { name: /^垃圾信箱/ }));

    expect(await screen.findByText("垃圾信箱暂无邮件")).toBeInTheDocument();
    expect(screen.queryByTestId("folder-lazy-sync-loading")).not.toBeInTheDocument();
  });

  it("JSO-393: opens ApprovalConfirmDialog upon approvalReviewRequested event or pending wake on mount", async () => {
    const transport = new BrowserMockTransport({
      pendingApprovals: [
        {
          id: "prop-wake-1",
          kind: "expungeMessages",
          title: "永久删除 2 封促销邮件",
          affectedCount: 2,
          source: "mcpClient",
          scheduledWindow: "09:30",
          createdAt: "2026-12-07T09:30:00Z",
        },
      ],
    });
    const consumeSpy = vi
      .spyOn(transport, "consumePendingApprovalReview")
      .mockResolvedValue(null);

    let emitDaemon!: (evt: { payload: DaemonEventPayload }) => void;
    const mockListenDaemon: DaemonEventListener = vi.fn(async (_name, handler) => {
      emitDaemon = handler;
      return () => {};
    });

    function Harness() {
      useDaemonEvents({ enabled: true, listenFn: mockListenDaemon });
      return (
        <>
          <TuulikWorkbench />
          <GlobalApprovalDialogHost />
        </>
      );
    }

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <Harness />
      </AppProviders>,
    );

    await waitFor(() => {
      expect(mockListenDaemon).toHaveBeenCalledTimes(1);
    });

    act(() => {
      emitDaemon({
        payload: {
          event: "approvalReviewRequested",
          trigger: "scheduledWindow",
          proposalIds: ["prop-wake-1"],
          pendingCount: 1,
          urgent: false,
        },
      });
    });

    const dialog = await screen.findByRole("dialog", { name: "待审批" });
    expect(
      await within(dialog).findByText("永久删除 2 封促销邮件"),
    ).toBeInTheDocument();
    expect(dialog.textContent).not.toMatch(/MCP 客户端|CleanupGuard|pending_batch_review/);
    expect(consumeSpy.mock.calls.length).toBeGreaterThanOrEqual(2);
  });

  it("cycles sidebar theme toggle across 3 states (light -> dark -> system) and opens settings from OS notification toast", async () => {
    window.localStorage.clear();
    const user = userEvent.setup();
    const transport = new BrowserMockTransport({
      osNotificationPermissionStatus: "denied",
    });
    (transport as { mode: "tauri" | "browser-mock" }).mode = "tauri";
    const openOsSettingsSpy = vi
      .spyOn(transport, "openOsNotificationSettings")
      .mockResolvedValue({ opened: false });
    const onNavigateToSettings = vi.fn();

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
        defaultLanguage="zh-CN"
      >
        <TuulikWorkbench onNavigateToSettings={onNavigateToSettings} />
      </AppProviders>,
    );

    // 1. OS notification denied toast exposes "去设置" action and falls back to notifications settings
    const openSettingsAction = await screen.findByRole("button", { name: "去设置" });
    await user.click(openSettingsAction);
    await waitFor(() => {
      expect(openOsSettingsSpy).toHaveBeenCalledTimes(1);
      expect(onNavigateToSettings).toHaveBeenCalledWith("notifications");
    });

    // 2. Sidebar theme toggle cycles light -> dark -> system -> light
    const toDarkBtn = screen.getByRole("button", { name: "切换为深色主题" });
    await user.click(toDarkBtn);
    const toSystemBtn = await screen.findByRole("button", {
      name: "切换为跟随系统主题",
    });
    await user.click(toSystemBtn);
    const toLightBtn = await screen.findByRole("button", {
      name: "切换为浅色主题",
    });
    await user.click(toLightBtn);
    expect(
      await screen.findByRole("button", { name: "切换为深色主题" }),
    ).toBeInTheDocument();
  });

  it("renders collapsible AI batch triage in sidebar footer and dispatches unclassified vs all triage", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const triageSpy = vi.spyOn(transport, "triageAllMessages").mockResolvedValue({
      started: false,
      jobId: null,
      total: 0,
      aiConfigured: true,
      message: "收件箱邮件均已分类",
    });

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
        defaultLanguage="zh-CN"
      >
        <TuulikWorkbench onNavigateToSettings={vi.fn()} />
      </AppProviders>,
    );

    const toggleBtn = await screen.findByRole("button", { name: /AI 一键分类/ });
    expect(toggleBtn).toHaveAttribute("aria-expanded", "false");

    await user.click(toggleBtn);
    expect(toggleBtn).toHaveAttribute("aria-expanded", "true");

    const unclassifiedBtn = await screen.findByRole("button", {
      name: "仅分类未分类邮件",
    });
    const unreadBtn = screen.getByRole("button", {
      name: "仅分类未读邮件",
    });
    const allBtn = screen.getByRole("button", {
      name: "重新分类全部邮件",
    });
    expect(unreadBtn).toBeInTheDocument();
    expect(allBtn).toBeInTheDocument();

    await user.click(unclassifiedBtn);
    await waitFor(() => {
      expect(triageSpy).toHaveBeenCalledWith({
        accountId: undefined,
        scope: "unclassified",
        includeAlreadyTriaged: false,
      });
    });

    await user.click(unreadBtn);
    await waitFor(() => {
      expect(triageSpy).toHaveBeenCalledWith({
        accountId: undefined,
        scope: "unread",
        includeAlreadyTriaged: false,
      });
    });

    await user.click(allBtn);
    await waitFor(() => {
      expect(triageSpy).toHaveBeenCalledWith({
        accountId: undefined,
        scope: "all",
        includeAlreadyTriaged: true,
      });
    });
  });

  it("shows toast feedback when clicking cancel on active batch AI triage", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    vi.spyOn(transport, "triageAllMessages").mockResolvedValue({
      started: true,
      jobId: "job-cancel-test",
      total: 12,
      aiConfigured: true,
      message: "已启动后台 AI 分类",
    });
    const cancelSpy = vi
      .spyOn(transport, "cancelBatchTriage")
      .mockResolvedValue({ cancelled: true });

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
        defaultLanguage="zh-CN"
      >
        <TuulikWorkbench onNavigateToSettings={vi.fn()} />
      </AppProviders>,
    );

    await user.click(await screen.findByRole("button", { name: /AI 一键分类/ }));
    await user.click(
      await screen.findByRole("button", { name: "仅分类未分类邮件" }),
    );

    const cancelBtn = await screen.findByRole("button", { name: "取消" });
    await user.click(cancelBtn);

    await waitFor(() => {
      expect(cancelSpy).toHaveBeenCalledTimes(1);
    });
    expect(await screen.findByText("已取消批量 AI 分类")).toBeInTheDocument();
  });
});
