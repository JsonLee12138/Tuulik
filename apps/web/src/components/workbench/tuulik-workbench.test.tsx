import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { AppProviders } from "@/components/providers";
import { setAutoLoadRemoteImages } from "@/lib/remote-images-preference";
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
  createDefaultMockMessages,
  type TuulikTransport,
} from "@/services/transport";
import { TuulikWorkbench } from "./tuulik-workbench";
import { createTestQueryClient } from "@/test/render";

function renderWorkbench(
  transport: TuulikTransport = new BrowserMockTransport(),
  onNavigateToSettings?: (tab: string) => void,
) {
  const queryClient = createTestQueryClient();

  return render(
    <AppProviders queryClient={queryClient} transport={transport} defaultThemePreference="light">
      <TuulikWorkbench onNavigateToSettings={onNavigateToSettings} />
    </AppProviders>,
  );
}

describe("TuulikWorkbench Core Interactions", () => {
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
      expect(within(currentList).queryByText(/双十二云主机限时 1\.5 折/)).not.toBeInTheDocument();
      expect(
        within(currentList).getByText(/QQ 邮箱已成功开启 IMAP\/SMTP 客户端授权服务/),
      ).toBeInTheDocument();
    });

    // Clear filters -> returns to All Mail (all accounts inbox)
    await user.click(screen.getByRole("button", { name: "清除筛选" }));
    expect(await screen.findByRole("heading", { level: 1, name: "全部邮件" })).toBeInTheDocument();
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
      screen.queryByPlaceholderText("输入关键词全文检索邮件，或输入命令、账号、分类..."),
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

  it("prunes hidden batch selections across category/search transitions", async () => {
    const user = userEvent.setup();
    renderWorkbench();

    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    await within(nav).findByRole("button", { name: /营销推广/ });
    await screen.findByRole("list", { name: "邮件会话列表" });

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
    await user.type(searchInput, "nomatch-xyz-999");
    expect(
      await screen.findByText("当前筛选下没有匹配的邮件", undefined, { timeout: 4000 }),
    ).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "返回全部邮件" }));
    expect(await screen.findByRole("heading", { level: 1, name: "全部邮件" })).toBeInTheDocument();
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
      listDigestBatchMessages: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      getOutboundReply: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      listFolderSyncStates: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      copyMessageOtp: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      getApprovalPolicy: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      saveApprovalPolicy: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      listAuditLogs: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      undoAuditAction: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      getCliInstallStatus: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      installCliCommand: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      uninstallCliCommand: vi.fn().mockRejectedValue(new Error("IPC socket timeout")),
      consumePendingApprovalReview: vi.fn().mockResolvedValue(null),
    };

    renderWorkbench(failingTransport);

    expect(await screen.findByText("暂时无法读取邮件列表")).toBeInTheDocument();
    expect(screen.getByText("连接邮局服务器超时，请检查网络后重试")).toBeInTheDocument();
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
      <AppProviders queryClient={queryClient} transport={transport} defaultThemePreference="light">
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
    expect(await within(reader).findByText("noreply@alerts.example.com")).toBeInTheDocument();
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
    await user.click(await screen.findByRole("button", { name: "仅分类未分类邮件" }));

    const cancelBtn = await screen.findByRole("button", { name: "取消" });
    await user.click(cancelBtn);

    await waitFor(() => {
      expect(cancelSpy).toHaveBeenCalledTimes(1);
    });
    expect(await screen.findByText("已取消批量 AI 分类")).toBeInTheDocument();
  });

  it("falls back to the first remaining message when the selected message is permanently deleted", async () => {
    const user = userEvent.setup();
    const initialMessages = createDefaultMockMessages().slice(0, 2);
    const [firstMsg, secondMsg] = initialMessages;
    let remaining = [...initialMessages];

    const transport = new BrowserMockTransport({ messages: remaining });
    vi.spyOn(transport, "listMessages").mockImplementation(async () => ({
      items: remaining.map(({ bodyText, sanitizedHtmlUrl: _html, attachments, ...summary }) => ({
        ...summary,
        snippet: bodyText.slice(0, 80),
        hasAttachments: attachments.length > 0,
      })),
      total: remaining.length,
      hasMore: false,
      nextCursor: undefined,
    }));
    vi.spyOn(transport, "getMessageDetail").mockImplementation(async ({ messageId }) => {
      const found = remaining.find((msg) => msg.id === messageId);

      if (!found) {
        throw new Error(`not found: message \`${messageId}\``);
      }

      return found;
    });

    const queryClient = createTestQueryClient();
    render(
      <AppProviders queryClient={queryClient} transport={transport} defaultThemePreference="light">
        <TuulikWorkbench onNavigateToSettings={vi.fn()} />
      </AppProviders>,
    );

    const secondRow = await screen.findByText(secondMsg!.subject);
    await user.click(secondRow);
    expect(
      await screen.findByRole("heading", { level: 2, name: secondMsg!.subject }),
    ).toBeInTheDocument();

    // Simulate external permanent deletion (expunge) of the selected message.
    remaining = [firstMsg!];
    await act(async () => {
      await queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.messages() });
    });

    expect(
      await screen.findByRole("heading", { level: 2, name: firstMsg!.subject }),
    ).toBeInTheDocument();
    expect(screen.queryByText("邮件详情加载失败")).toBeNull();
  });

  it("shows empty reading state when the last remaining message is permanently deleted", async () => {
    const [onlyMsg] = createDefaultMockMessages().slice(0, 1);
    let remaining = [onlyMsg!];

    const transport = new BrowserMockTransport({ messages: remaining });
    vi.spyOn(transport, "listMessages").mockImplementation(async () => ({
      items: remaining.map(({ bodyText, sanitizedHtmlUrl: _html, attachments, ...summary }) => ({
        ...summary,
        snippet: bodyText.slice(0, 80),
        hasAttachments: attachments.length > 0,
      })),
      total: remaining.length,
      hasMore: false,
      nextCursor: undefined,
    }));
    vi.spyOn(transport, "getMessageDetail").mockImplementation(async ({ messageId }) => {
      const found = remaining.find((msg) => msg.id === messageId);

      if (!found) {
        throw new Error(`not found: message \`${messageId}\``);
      }

      return found;
    });

    const queryClient = createTestQueryClient();
    render(
      <AppProviders queryClient={queryClient} transport={transport} defaultThemePreference="light">
        <TuulikWorkbench onNavigateToSettings={vi.fn()} />
      </AppProviders>,
    );

    expect(
      await screen.findByRole("heading", { level: 2, name: onlyMsg!.subject }),
    ).toBeInTheDocument();

    // Simulate external permanent deletion of the final message.
    remaining = [];
    await act(async () => {
      await queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.messages() });
    });

    expect(await screen.findByText("暂无可阅读邮件")).toBeInTheDocument();
    expect(screen.queryByText("邮件详情加载失败")).toBeNull();
  });
});
