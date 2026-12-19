import {
  Outlet,
  RouterProvider,
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
} from "@tanstack/react-router";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { AppProviders } from "@/components/providers";
import { NotificationNavigationProvider } from "@/contexts/notification-navigation";
import { useDaemonEvents, type DaemonEventListener } from "@/hooks/use-daemon-events";
import { setAutoLoadRemoteImages } from "@/lib/remote-images-preference";
import { i18n } from "@/lib/i18n";
import {
  BrowserMockTransport,
  DEFAULT_MOCK_ACCOUNTS,
  type DaemonEventPayload,
  type TuulikTransport,
} from "@/services/transport";
import { TuulikWorkbench } from "./tuulik-workbench";
import { createTestQueryClient } from "@/test/render";

function queryHtml(root: ParentNode, selector: string): HTMLElement {
  const el = root.querySelector(selector);

  if (!(el instanceof HTMLElement)) {
    throw new Error(`Expected HTMLElement matching selector: ${selector}`);
  }

  return el;
}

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

describe("TuulikWorkbench Folder Sync & Lazy Pull", () => {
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

  it("JSO-453: renders icon-only toolbar sync button, computes scope-aware isSyncing, guards clicks, and updates via accountStateChanged immediately", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const syncSpy = vi.spyOn(transport, "triggerAccountSync");

    let emitDaemon!: (evt: { payload: DaemonEventPayload }) => void;

    const mockListenDaemon: DaemonEventListener = vi.fn(async (_name, handler) => {
      emitDaemon = handler;

      return () => {};
    });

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
      <AppProviders queryClient={queryClient} transport={transport} defaultThemePreference="light">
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
    expect(await screen.findByText("连接邮局服务器超时，请检查网络后重试")).toBeInTheDocument();
    expect(
      await screen.findByText("邮件同步暂时不可用，请检查网络或邮箱设置后重试"),
    ).toBeInTheDocument();
    expect(await screen.findByText("Connected to Gmail folder")).toBeInTheDocument();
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
    const trashSub = queryHtml(nav, '[data-folder-sub="trash"]');
    await user.click(queryHtml(trashSub, '[data-account-id="acc-gmail-personal"]'));
    const loadOlderBtn = await screen.findByRole("button", { name: "加载更早邮件" });
    await user.click(loadOlderBtn);
    await waitFor(() => {
      expect(syncSpy).toHaveBeenCalledWith({
        accountId: "acc-gmail-personal",
        folderRole: "trash",
        fetchOlder: true,
      });
    });

    // Dynamic x18n switching to English updates folders, categories, All Mail terminology, and toolbar sync aria-label
    await act(async () => {
      await i18n.changeLanguage("en");
    });
    expect(await within(nav).findByRole("button", { name: /^Trash/ })).toBeInTheDocument();
    expect(within(nav).getByRole("button", { name: /^All Mail/ })).toBeInTheDocument();
    expect(within(nav).getByRole("button", { name: /^Spam/ })).toBeInTheDocument();
    expect(within(nav).getByRole("button", { name: /Verification/ })).toBeInTheDocument();
    expect(screen.queryByText(/Unified Inbox/i)).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Sync mail" })).toBeInTheDocument();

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
    expect(await screen.findByRole("heading", { level: 1, name: "垃圾信箱" })).toBeInTheDocument();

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
    expect(await within(listRegion).findByText("BrowserMock 异步懒加载邮件")).toBeInTheDocument();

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
});
