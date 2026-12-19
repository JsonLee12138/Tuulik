import { QueryClient } from "@tanstack/react-query";
import { StrictMode } from "react";
import {
  RouterProvider,
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  Outlet,
} from "@tanstack/react-router";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { AppProviders } from "@/components/providers";
import {
  NotificationNavigationProvider,
  type NotificationEventListener,
} from "@/contexts/notification-navigation";
import { useBatchTriage } from "@/hooks/use-batch-triage";
import {
  resetBatchTriageStoreForTests,
  useDaemonEvents,
  type DaemonEventListener,
} from "@/hooks/use-daemon-events";
import { setAutoLoadRemoteImages } from "@/lib/remote-images-preference";
import { tuulikQueryKeys, useAccounts } from "@/services/queries/workbench";
import {
  BrowserMockTransport,
  type AccountSummary,
  type DaemonEventPayload,
  type ListMessagesResult,
  type NotificationNavigationEvent,
  type TuulikTransport,
} from "@/services/transport";
import { GlobalApprovalDialogHost } from "./approval-confirm-dialog";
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

describe("TuulikWorkbench Events, Notifications & Approvals", () => {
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
    resetBatchTriageStoreForTests();
    Object.defineProperty(window, "innerWidth", {
      writable: true,
      configurable: true,
      value: originalInnerWidth,
    });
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

  it("navigates from /settings to / on notification event and guards selectedMessageId while list is loading", async () => {
    let resolveDelayedList!: (res: ListMessagesResult) => void;
    const baseTransport = new BrowserMockTransport();

    const listSpy = vi.spyOn(baseTransport, "listMessages").mockImplementation((input) => {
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
        <NotificationNavigationProvider enableEventListener listenFn={mockListen}>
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
    expect(await screen.findByRole("heading", { level: 1, name: "国内通知" })).toBeInTheDocument();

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
    transport.getOsNotificationPermissionStatus = vi.fn().mockResolvedValue("unsupported");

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

    expect(window.localStorage.getItem("tuulik.notificationPermissionGuideSeen")).toBeNull();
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

    const mockListenNav: NotificationEventListener = vi.fn(async (_name, handler) => {
      emitNotification = handler;

      return () => {};
    });

    let emitDaemon!: (evt: { payload: DaemonEventPayload }) => void;

    const mockListenDaemon: DaemonEventListener = vi.fn(async (_name, handler) => {
      emitDaemon = handler;

      return () => {};
    });

    function WorkbenchWithDaemonToast() {
      useDaemonEvents({
        enabled: true,
        listenFn: mockListenDaemon,
      });

      return <TuulikWorkbench />;
    }

    const rootRoute = createRootRoute({
      component: () => (
        <NotificationNavigationProvider enableEventListener listenFn={mockListenNav}>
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
    expect(await screen.findByText("验证码快捷复制已过期，已为你打开原邮件")).toBeInTheDocument();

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
      expect(screen.queryByRole("dialog", { name: "未读邮件速览" })).not.toBeInTheDocument();
    });
    expect(
      await screen.findByRole("heading", {
        level: 2,
        name: "双十二云主机限时 1.5 折，新老同享续费礼包",
      }),
    ).toBeInTheDocument();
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

    const consumeSpy = vi.spyOn(transport, "consumePendingApprovalReview").mockResolvedValue(null);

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
    expect(await within(dialog).findByText("永久删除 2 封促销邮件")).toBeInTheDocument();
    expect(dialog.textContent).not.toMatch(/MCP 客户端|CleanupGuard|pending_batch_review/);
    expect(consumeSpy.mock.calls.length).toBeGreaterThanOrEqual(2);
  });

  it("hydrates running batch triage progress immediately on mount without waiting for a new event", async () => {
    const transport = new BrowserMockTransport();
    vi.spyOn(transport, "getBatchTriageStatus").mockResolvedValue({
      running: true,
      jobId: "triage-active-1",
      scope: "unread",
      processed: 42,
      total: 120,
      succeeded: 41,
      failed: 1,
    });

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <TuulikWorkbench />
      </AppProviders>,
    );

    expect(await screen.findByText(/AI 正在分类 42 \/ 120 封邮件/)).toBeInTheDocument();
    expect(screen.getByText("42/120")).toBeInTheDocument();
  });

  it("attributes authExpired daemon events strictly by accountId and labels provider when emails match", async () => {
    const sharedAccounts: AccountSummary[] = [
      {
        id: "acc-gmail-1",
        email: "lijunsong2@gmail.com",
        displayName: "Gmail",
        providerId: "gmail",
        syncStatus: "idle",
        unreadCount: 0,
        lastSyncAt: null,
      },
      {
        id: "acc-outlook-1",
        email: "lijunsong2@gmail.com",
        displayName: "Outlook",
        providerId: "outlook",
        syncStatus: "idle",
        unreadCount: 0,
        lastSyncAt: null,
      },
    ];

    const transport = new BrowserMockTransport({ accounts: sharedAccounts });

    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    queryClient.setQueryData(tuulikQueryKeys.accounts(), sharedAccounts);

    let capturedHandler: Parameters<DaemonEventListener>[1] | undefined;

    const mockListen: DaemonEventListener = async (_eventName, handler) => {
      capturedHandler = handler;

      return () => {};
    };

    function DaemonEventsHarness() {
      useAccounts();
      useDaemonEvents({ enabled: true, listenFn: mockListen });

      return null;
    }

    render(
      <AppProviders queryClient={queryClient} transport={transport} defaultThemePreference="light">
        <DaemonEventsHarness />
      </AppProviders>,
    );

    await waitFor(() => {
      expect(capturedHandler).toBeDefined();
    });

    act(() => {
      capturedHandler?.({
        payload: {
          event: "authExpired",
          accountId: "acc-gmail-1",
          email: "lijunsong2@gmail.com",
          providerId: "gmail",
          reason: "token revoked",
        },
      });
    });

    const updated = queryClient.getQueryData<AccountSummary[]>(tuulikQueryKeys.accounts());
    expect(updated?.find((a) => a.id === "acc-gmail-1")?.syncStatus).toBe("authExpired");
    expect(updated?.find((a) => a.id === "acc-outlook-1")?.syncStatus).toBe("idle");
    expect(await screen.findByText("lijunsong2@gmail.com (Gmail) 登录已过期")).toBeInTheDocument();
  });

  it("shows warning toast with error reason instead of success when batch triage finishes with failures", async () => {
    const transport = new BrowserMockTransport();
    let capturedHandler: Parameters<DaemonEventListener>[1] | undefined;

    const mockListen: DaemonEventListener = async (_eventName, handler) => {
      capturedHandler = handler;

      return () => {};
    };

    function DaemonEventsHarness() {
      useBatchTriage();
      useDaemonEvents({ enabled: true, listenFn: mockListen });

      return null;
    }

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <DaemonEventsHarness />
      </AppProviders>,
    );

    await waitFor(() => {
      expect(capturedHandler).toBeDefined();
    });

    act(() => {
      capturedHandler?.({
        payload: {
          event: "batchTriageProgress",
          jobId: "triage-partial-1",
          processed: 10,
          total: 10,
          succeeded: 2,
          failed: 8,
          done: true,
          cancelled: false,
          error: "provider output truncated (length, reasoning_only=true)",
        },
      });
    });

    expect(await screen.findByText("AI 批量分类部分失败")).toBeInTheDocument();
    expect(await screen.findByText(/原因：provider output truncated/)).toBeInTheDocument();
    expect(screen.queryByText("AI 批量分类完成")).not.toBeInTheDocument();
  });
});
