import { QueryClient } from "@tanstack/react-query";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import { SidebarProvider } from "@/components/ui/sidebar";
import {
  BrowserMockTransport,
  DEFAULT_MOCK_CATEGORIES,
  type MessageSummary,
  type UnsubscribeSenderResult,
} from "@/services/transport";
import { CategoryCleanupBar } from "./category-cleanup-bar";
import { MessageListPane } from "./message-list-pane";
import { ReadingPane } from "./reading-pane";

function createDeferredPromise<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const SAMPLE_MESSAGES: MessageSummary[] = [
  {
    id: "msg-newsletter-rust-05",
    accountId: "acc-gmail-primary",
    threadId: "thr-rust-05",
    fromName: "Rust Weekly",
    fromEmail: "weekly@rust-lang.org",
    subject: "This Week in Rust #681",
    snippet: "Release notes and community highlights",
    categoryId: "newsletter",
    urgency: "digest",
    folderRole: "inbox",
    isRead: false,
    isStarred: false,
    hasAttachments: false,
    receivedAt: "2026-12-03T10:00:00Z",
  },
  {
    id: "msg-newsletter-tanstack-11",
    accountId: "acc-gmail-primary",
    threadId: "thr-tanstack-11",
    fromName: "TanStack",
    fromEmail: "news@tanstack.com",
    subject: "TanStack Query v5 release",
    snippet: "Router and query improvements",
    categoryId: "newsletter",
    urgency: "digest",
    folderRole: "inbox",
    isRead: false,
    isStarred: false,
    hasAttachments: false,
    receivedAt: "2026-12-03T09:00:00Z",
  },
];

const CATEGORIES_BY_ID = new Map(
  DEFAULT_MOCK_CATEGORIES.map((category) => [category.id, category]),
);

function createTestQueryClient() {
  return new QueryClient({
    defaultOptions: {
      queries: { retry: false, gcTime: 0 },
    },
  });
}

describe("Phase 3B/4A RFC 8058 Unsubscribe & Silent Behavior Telemetry", () => {
  it("silently reports opened behavior once per message across re-renders and swallows telemetry failures", async () => {
    const transport = new BrowserMockTransport();
    const behaviorSpy = vi
      .spyOn(transport, "recordMessageBehavior")
      .mockRejectedValueOnce(new Error("telemetry write blocked"))
      .mockResolvedValue({ recorded: true });

    const queryClient = createTestQueryClient();
    const onToggleRead = vi.fn();

    const { rerender } = render(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-otp-aliyun-01"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={onToggleRead}
        />
      </AppProviders>,
    );

    await screen.findByRole("heading", {
      level: 2,
      name: /登录校验验证码 849216/,
    });

    await waitFor(() => {
      expect(behaviorSpy).toHaveBeenCalledTimes(1);
    });
    expect(behaviorSpy).toHaveBeenCalledWith({
      messageId: "msg-otp-aliyun-01",
      action: "opened",
    });

    // Silent error: no alert/toast rendered and reader stays functional
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();

    // Re-rendering with same messageId must NOT re-report
    rerender(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-otp-aliyun-01"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={onToggleRead}
        />
      </AppProviders>,
    );
    expect(behaviorSpy).toHaveBeenCalledTimes(1);

    // Switching to another message reports once for the new message
    rerender(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-newsletter-rust-05"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={onToggleRead}
        />
      </AppProviders>,
    );

    await waitFor(() => {
      expect(behaviorSpy).toHaveBeenCalledTimes(2);
    });
    expect(behaviorSpy).toHaveBeenLastCalledWith({
      messageId: "msg-newsletter-rust-05",
      action: "opened",
    });
  });

  it("handles all 4 unsubscribe outcomes and strictly blocks non-mailto URIs", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport({
      unsubscribeResults: {
        "msg-work-contract-03": {
          status: "mailtoRequired",
          method: "mailto",
          target: "javascript:alert(1)",
          message: "恶意或非法协议降级测试",
        },
        "msg-collab-github-02": {
          status: "failed",
          method: "none",
          target: null,
          message: "远端退订端点返回 503",
        },
      },
    });
    const queryClient = createTestQueryClient();

    const { rerender } = render(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-newsletter-rust-05"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={vi.fn()}
        />
      </AppProviders>,
    );

    await screen.findByRole("heading", {
      level: 2,
      name: /This Week in Rust #681/,
    });
    await user.click(screen.getByRole("button", { name: "退订发件人" }));
    expect(
      await screen.findByText("已通过 RFC 8058 一键退订"),
    ).toBeInTheDocument();

    // 2. Valid mailtoRequired -> safe mailto: link
    rerender(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-newsletter-tanstack-11"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={vi.fn()}
        />
      </AppProviders>,
    );
    await screen.findByRole("heading", {
      level: 2,
      name: /TanStack Query v5/,
    });
    await user.click(screen.getByRole("button", { name: "退订发件人" }));
    const mailtoLink = await screen.findByRole("link", {
      name: "打开邮件客户端退订",
    });
    expect(mailtoLink.getAttribute("href")).toMatch(/^mailto:unsubscribe@tanstack\.com/);

    // 3. Unsafe protocol in mailtoRequired -> blocked, NO anchor rendered
    rerender(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-work-contract-03"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={vi.fn()}
        />
      </AppProviders>,
    );
    await screen.findByRole("heading", {
      level: 2,
      name: /Phase 2 前后端契约锁定/,
    });
    await user.click(screen.getByRole("button", { name: "退订发件人" }));
    expect(
      await screen.findByText(/已拦截不安全的退订协议/),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("link", { name: "打开邮件客户端退订" }),
    ).not.toBeInTheDocument();

    // 4. Unsupported outcome
    rerender(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-otp-aliyun-01"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={vi.fn()}
        />
      </AppProviders>,
    );
    await screen.findByRole("heading", {
      level: 2,
      name: /登录校验验证码 849216/,
    });
    await user.click(screen.getByRole("button", { name: "退订发件人" }));
    expect(await screen.findByText("不支持自动退订")).toBeInTheDocument();

    // 5. Failed outcome + retry
    rerender(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-collab-github-02"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={vi.fn()}
        />
      </AppProviders>,
    );
    await screen.findByRole("heading", {
      level: 2,
      name: /PR #48: Implement IMAP sync engine/,
    });
    await user.click(screen.getByRole("button", { name: "退订发件人" }));
    expect(await screen.findByText("退订未能完成")).toBeInTheDocument();
    expect(screen.getByText("远端退订端点返回 503")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "重试退订" })).toBeInTheDocument();
  });

  it("drops stale slow unsubscribe responses across target switches in ReadingPane, CategoryCleanupBar, and MessageListPane", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const slowA = createDeferredPromise<UnsubscribeSenderResult>();
    const fastB = createDeferredPromise<UnsubscribeSenderResult>();

    vi.spyOn(transport, "unsubscribeSender").mockImplementation(({ messageId }) =>
      messageId === "msg-newsletter-rust-05" ? slowA.promise : fastB.promise,
    );

    const queryClient = createTestQueryClient();

    // 1. ReadingPane target switch guard
    const readerView = render(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-newsletter-rust-05"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={vi.fn()}
        />
      </AppProviders>,
    );

    await screen.findByRole("heading", { level: 2, name: /This Week in Rust #681/ });
    const unsubBtnA = screen.getByRole("button", { name: "退订发件人" });
    await user.click(unsubBtnA);
    expect(unsubBtnA).toBeDisabled();

    readerView.rerender(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-newsletter-tanstack-11"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={vi.fn()}
        />
      </AppProviders>,
    );

    await screen.findByRole("heading", { level: 2, name: /TanStack Query v5/ });
    const unsubBtnB = screen.getByRole("button", { name: "退订发件人" });
    expect(unsubBtnB).toBeEnabled();

    await user.click(unsubBtnB);
    await act(async () => {
      fastB.resolve({
        status: "unsubscribed",
        method: "rfc8058OneClick",
        target: null,
        message: "TARGET_B_COMPLETED",
      });
    });
    expect(await screen.findByText("TARGET_B_COMPLETED")).toBeInTheDocument();

    // Late slow response from A arrives after switching to B -> must be discarded
    await act(async () => {
      slowA.resolve({
        status: "failed",
        method: "none",
        target: null,
        message: "STALE_A_FAILURE",
      });
    });
    expect(screen.getByText("TARGET_B_COMPLETED")).toBeInTheDocument();
    expect(screen.queryByText("STALE_A_FAILURE")).not.toBeInTheDocument();
    readerView.unmount();

    // 2. CategoryCleanupBar & MessageListPane batch bar target switch guards
    const slowBarA = createDeferredPromise<UnsubscribeSenderResult>();
    const barClient = createTestQueryClient();
    vi.spyOn(transport, "unsubscribeSender").mockImplementation(() => slowBarA.promise);

    const barView = render(
      <AppProviders
        queryClient={barClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <CategoryCleanupBar
          activeAccount={null}
          activeCategory={null}
          selectedIds={new Set(["msg-newsletter-rust-05"])}
          activeMessageId="msg-newsletter-rust-05"
          onRequestCleanup={vi.fn()}
        />
      </AppProviders>,
    );
    await user.click(screen.getByRole("button", { name: "批量清理与退订" }));
    const quickUnsubBtn = screen.getByRole("button", { name: "快捷退订" });
    await user.click(quickUnsubBtn);
    expect(quickUnsubBtn).toBeDisabled();

    barView.rerender(
      <AppProviders
        queryClient={barClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <CategoryCleanupBar
          activeAccount={null}
          activeCategory={null}
          selectedIds={new Set(["msg-newsletter-tanstack-11"])}
          activeMessageId="msg-newsletter-tanstack-11"
          onRequestCleanup={vi.fn()}
        />
      </AppProviders>,
    );
    expect(screen.getByRole("button", { name: "快捷退订" })).toBeEnabled();

    await act(async () => {
      slowBarA.resolve({
        status: "failed",
        method: "none",
        target: null,
        message: "STALE_BAR_A_ERROR",
      });
    });
    expect(screen.queryByText("STALE_BAR_A_ERROR")).not.toBeInTheDocument();
    barView.unmount();

    const slowListA = createDeferredPromise<UnsubscribeSenderResult>();
    const listClient = createTestQueryClient();
    vi.spyOn(transport, "unsubscribeSender").mockImplementation(() => slowListA.promise);

    const listProps = {
      messages: SAMPLE_MESSAGES,
      totalCount: 2,
      hasMore: false,
      isFetchingNextPage: false,
      selectedMessageId: null,
      activeAccount: null,
      activeCategory: null,
      unreadOnly: false,
      categoriesById: CATEGORIES_BY_ID,
      searchQuery: "",
      batchMode: true,
      isLoading: false,
      isSyncing: false,
      error: null,
      syncError: null,
      onSearchChange: vi.fn(),
      onToggleUnreadOnly: vi.fn(),
      onSelectMessage: vi.fn(),
      onToggleMessageRead: vi.fn(),
      onLoadMore: vi.fn(),
      onSync: vi.fn(),
      onToggleBatchMode: vi.fn(),
      onToggleMessageSelection: vi.fn(),
      onToggleSelectAllVisible: vi.fn(),
      onClearFilters: vi.fn(),
      onRetry: vi.fn(),
      onOpenApprovals: vi.fn(),
      onOpenAddAccount: vi.fn(),
      onRequestCleanup: vi.fn(),
    };

    const listView = render(
      <AppProviders
        queryClient={listClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <SidebarProvider>
          <MessageListPane
            {...listProps}
            selectedIds={new Set(["msg-newsletter-rust-05"])}
          />
        </SidebarProvider>
      </AppProviders>,
    );

    const batchBar = screen.getByRole("region", { name: "批量操作栏" });
    const batchUnsubBtn = within(batchBar).getByRole("button", {
      name: "退订发件人",
    });
    await user.click(batchUnsubBtn);
    expect(batchUnsubBtn).toBeDisabled();

    listView.rerender(
      <AppProviders
        queryClient={listClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <SidebarProvider>
          <MessageListPane
            {...listProps}
            selectedIds={new Set(["msg-newsletter-tanstack-11"])}
          />
        </SidebarProvider>
      </AppProviders>,
    );

    expect(
      within(screen.getByRole("region", { name: "批量操作栏" })).getByRole(
        "button",
        { name: "退订发件人" },
      ),
    ).toBeEnabled();

    await act(async () => {
      slowListA.resolve({
        status: "failed",
        method: "none",
        target: null,
        message: "STALE_LIST_A_ERROR",
      });
    });
    expect(screen.queryByText("STALE_LIST_A_ERROR")).not.toBeInTheDocument();
  });

  it("renders UnsubscribeResultBanner in English when locale is en", async () => {
    const { UnsubscribeResultBanner } = await import("./unsubscribe-result-banner");
    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={new BrowserMockTransport()}
        defaultThemePreference="light"
        defaultLanguage="en"
      >
        <UnsubscribeResultBanner
          result={{
            status: "unsubscribed",
            method: "rfc8058OneClick",
            target: null,
            message: "Unsubscribed cleanly",
          }}
          error={null}
          onDismiss={vi.fn()}
        />
      </AppProviders>,
    );
    expect(
      await screen.findByText("Unsubscribed via RFC 8058 One-Click"),
    ).toBeInTheDocument();
  });
});
