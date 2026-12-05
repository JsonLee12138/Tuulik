import { QueryClient } from "@tanstack/react-query";
import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import { NotificationNavigationProvider } from "@/contexts/notification-navigation";
import {
  useDaemonEvents,
  type DaemonEventListener,
} from "@/hooks/use-daemon-events";
import { formatQuickReplyError, getQuickReplyToastContent } from "@/lib/quick-reply-copy";
import { tuulikQueryKeys } from "@/services/queries/workbench";
import {
  BrowserMockTransport,
  DEFAULT_MOCK_CATEGORIES,
  createDefaultMockMessages,
  type DaemonEventPayload,
} from "@/services/transport";
import { ReadingPane } from "./reading-pane";
import { TuulikWorkbench } from "./tuulik-workbench";

const CATEGORIES_BY_ID = new Map(
  DEFAULT_MOCK_CATEGORIES.map((category) => [category.id, category]),
);

const FORBIDDEN_JARGON =
  /535|553|SmtpScopeInsufficient|SmtpUncertain|UIDVALIDITY|uncertain|idempotency_key|XOAUTH2|AUTH PLAIN/i;

function createTestQueryClient() {
  return new QueryClient({
    defaultOptions: {
      queries: { retry: false, gcTime: 0 },
      mutations: { retry: false },
    },
  });
}

describe("QuickReplyComposer & quick-reply flow", () => {
  it("sanitizes raw technical errors into natural Chinese without leaking protocol jargon", () => {
    const scopeMsg = formatQuickReplyError("SMTP 535 SmtpScopeInsufficient: missing mail.send scope");
    expect(scopeMsg).toContain("当前邮箱授权暂不支持发信");
    expect(scopeMsg).not.toMatch(FORBIDDEN_JARGON);

    const uncertainMsg = formatQuickReplyError("SmtpUncertain after DATA EOF");
    expect(uncertainMsg).toContain("回复可能已发出");
    expect(uncertainMsg).not.toMatch(FORBIDDEN_JARGON);

    const authMsg = formatQuickReplyError("535 Authentication credentials invalid UIDVALIDITY");
    expect(authMsg).toContain("邮箱身份验证失败");
    expect(authMsg).not.toMatch(FORBIDDEN_JARGON);

    const toastSent = getQuickReplyToastContent({
      status: "sent",
      recipientEmail: "zhiyuan.lin@tuulik.dev",
    });
    expect(toastSent.type).toBe("success");
    expect(toastSent.description).toContain("zhiyuan.lin@tuulik.dev");

    const toastUncertain = getQuickReplyToastContent({
      status: "uncertain",
      recipientEmail: "zhiyuan.lin@tuulik.dev",
      errorMessage: "uncertain",
    });
    expect(toastUncertain.type).toBe("warning");
    expect(toastUncertain.description).not.toMatch(FORBIDDEN_JARGON);
  });

  it("sends a quick reply from ReadingPane, appends sent copy, and hides composer for sent mail", async () => {
    const user = userEvent.setup();
    const sentCopy = {
      ...createDefaultMockMessages()[0]!,
      id: "msg-sent-existing-01",
      folderRole: "sent" as const,
      subject: "Re: 已发出测试邮件",
    };
    const transport = new BrowserMockTransport({
      messages: [...createDefaultMockMessages(), sentCopy],
    });
    const sendSpy = vi.spyOn(transport, "sendQuickReply");
    const queryClient = createTestQueryClient();

    const { rerender } = render(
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

    const trigger = await screen.findByRole("button", {
      name: /快速回复 林致远/,
    });
    await user.click(trigger);

    const textarea = screen.getByLabelText("快速回复正文");
    expect(textarea).toHaveFocus();

    await user.type(textarea, "收到，今晚准时上线联调。");
    await user.click(screen.getByRole("button", { name: "发送回复" }));

    await waitFor(() => {
      expect(sendSpy).toHaveBeenCalledTimes(1);
    });
    expect(sendSpy.mock.calls[0]?.[0]).toMatchObject({
      parentMessageId: "msg-work-contract-03",
      bodyText: "收到，今晚准时上线联调。",
    });
    expect(sendSpy.mock.calls[0]?.[0]?.idempotencyKey).toBeTruthy();

    const sentResult = await sendSpy.mock.results[0]?.value;
    expect(sentResult?.sentMessageId).toBeTruthy();
    const sentDetail = await transport.getMessageDetail({
      messageId: sentResult!.sentMessageId!,
    });
    expect(sentDetail.folderRole).toBe("sent");
    expect(sentDetail.toEmails).toEqual(["zhiyuan.lin@tuulik.dev"]);

    expect(
      await screen.findByText(/已回复至 zhiyuan\.lin@tuulik\.dev/),
    ).toBeInTheDocument();

    // Sent folder message hides quick reply trigger
    rerender(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-sent-existing-01"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={vi.fn()}
        />
      </AppProviders>,
    );

    await screen.findByRole("heading", {
      level: 2,
      name: /Re: 已发出测试邮件/,
    });
    expect(screen.queryByRole("button", { name: /快速回复/ })).not.toBeInTheDocument();
  });

  it("preserves draft text and shows sanitized warning on failed or uncertain reply", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    vi.spyOn(transport, "sendQuickReply").mockResolvedValueOnce({
      replyId: "rep-uncertain-1",
      status: "uncertain",
      recipientEmail: "zhiyuan.lin@tuulik.dev",
      sentMessageId: null,
      rfcMessageId: null,
      errorMessage: "SmtpUncertain EOF",
    });

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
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

    await user.click(await screen.findByRole("button", { name: /快速回复/ }));
    const textarea = screen.getByLabelText("快速回复正文") as HTMLTextAreaElement;
    await user.type(textarea, "请帮忙再核对一份附件版本");
    await user.click(screen.getByRole("button", { name: "发送回复" }));

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("回复可能已发出，建议核对已发送邮件后再决定是否重发");
    expect(alert.textContent).not.toMatch(FORBIDDEN_JARGON);
    expect(textarea.value).toBe("请帮忙再核对一份附件版本");
    expect(screen.getByRole("button", { name: "确认后重发" })).toBeInTheDocument();
  });

  it("focuses composer on openQuickReply and prefills failed draft on retryFailedReply notification", async () => {
    const transport = new BrowserMockTransport({
      outboundReplies: [
        {
          replyId: "rep-fail-88",
          accountId: "acc-feishu-work",
          parentMessageId: "msg-work-contract-03",
          recipientEmail: "zhiyuan.lin@tuulik.dev",
          subject: "Re: Phase 2 前后端契约锁定与网易 163 联调清单",
          bodyText: "已补充好配置文件，请查收。",
          status: "failed",
          errorMessage: "535 SmtpScopeInsufficient idempotency_key=rep-fail-88",
          createdAt: 1_796_400_000,
        },
      ],
    });
    const getOutboundSpy = vi.spyOn(transport, "getOutboundReply");
    Object.defineProperty(transport, "mode", { value: "tauri" });
    transport.consumePendingNotificationTarget = vi.fn().mockResolvedValue({
      notificationId: "notif-retry-1",
      target: {
        kind: "message",
        accountId: "acc-feishu-work",
        folderRole: "inbox",
        categoryId: "work",
        messageId: "msg-work-contract-03",
        actionIntent: "retryFailedReply",
        failedReplyId: "rep-fail-88",
      },
    });

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <NotificationNavigationProvider enableEventListener={false}>
          <TuulikWorkbench />
        </NotificationNavigationProvider>
      </AppProviders>,
    );

    const textarea = (await screen.findByLabelText("快速回复正文")) as HTMLTextAreaElement;
    await waitFor(() => {
      expect(getOutboundSpy).toHaveBeenCalledWith({ replyId: "rep-fail-88" });
      expect(textarea.value).toBe("已补充好配置文件，请查收。");
    });

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("当前邮箱授权暂不支持发信");
    expect(alert.textContent).not.toMatch(FORBIDDEN_JARGON);

    // Pressing 'e' inside quick-reply textarea does NOT trigger Gmail archive shortcut
    const archiveSpy = vi.spyOn(transport, "executeCleanup");
    const user = userEvent.setup();
    await user.type(textarea, "e");
    expect(textarea.value).toBe("已补充好配置文件，请查收。e");
    expect(archiveSpy).not.toHaveBeenCalled();

    // Switching away to another message and revisiting the original message MUST NOT reload stale failed draft
    await user.click(
      await screen.findByText(/PR #48: Implement IMAP sync engine/),
    );
    expect(
      await screen.findByRole("heading", {
        level: 2,
        name: /PR #48: Implement IMAP sync engine/,
      }),
    ).toBeInTheDocument();

    await user.click(
      await screen.findByText(/Phase 2 前后端契约锁定与网易 163 联调清单/),
    );
    expect(
      await screen.findByRole("heading", {
        level: 2,
        name: /Phase 2 前后端契约锁定与网易 163 联调清单/,
      }),
    ).toBeInTheDocument();
    expect(getOutboundSpy).toHaveBeenCalledTimes(1);
    expect(screen.queryByLabelText("快速回复正文")).not.toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("handles quickReplyResult daemon events with sanitized Chinese toast and throttled invalidation", async () => {
    vi.useFakeTimers();
    try {
      let emitDaemonEvent: (event: { payload: DaemonEventPayload }) => void =
        () => {};
      const listen: DaemonEventListener = async (_eventName, handler) => {
        emitDaemonEvent = handler;
        return () => {};
      };

      const queryClient = createTestQueryClient();
      const invalidateSpy = vi.spyOn(queryClient, "invalidateQueries");
      const transport = new BrowserMockTransport();
      Object.defineProperty(transport, "mode", { value: "tauri" });

      function Harness() {
        useDaemonEvents({ listenFn: listen });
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

      act(() => {
        emitDaemonEvent({
          payload: {
            event: "quickReplyResult",
            replyId: "rep-ev-1",
            messageId: "msg-work-contract-03",
            accountId: "acc-feishu-work",
            recipientEmail: "zhiyuan.lin@tuulik.dev",
            status: "failed",
            errorMessage: "535 SmtpScopeInsufficient UIDVALIDITY",
          },
        });
      });

      expect(screen.getByText("快速回复发送失败")).toBeInTheDocument();
      expect(
        screen.getByText("当前邮箱授权暂不支持发信，请更新授权或使用应用专用密码"),
      ).toBeInTheDocument();
      expect(document.body.textContent).not.toMatch(FORBIDDEN_JARGON);

      await act(async () => {
        vi.advanceTimersByTime(250);
      });

      expect(invalidateSpy).toHaveBeenCalledWith({
        queryKey: tuulikQueryKeys.messages(),
      });
      expect(invalidateSpy).toHaveBeenCalledWith({
        queryKey: tuulikQueryKeys.folderCountsAll(),
      });
    } finally {
      vi.useRealTimers();
    }
  });

  it("opens target message and focuses QuickReplyComposer when clicking 查看并回复 in DigestBatchSheet", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport({
      digestBatches: {
        "batch-merge-1": [
          {
            id: "db-item-1",
            messageId: "msg-work-contract-03",
            accountId: "acc-feishu-work",
            categoryId: "work",
            categoryName: "工作协作",
            fromEmail: "zhiyuan.lin@tuulik.dev",
            subject: "Re: Phase 2 前后端契约锁定与网易 163 联调清单",
            aiSummary: "核对网易 163 与 iframe sandbox 隔离开关",
            enqueuedAt: 1_796_400_000,
            replyCapable: true,
          },
        ],
      },
    });
    Object.defineProperty(transport, "mode", { value: "tauri" });
    transport.consumePendingNotificationTarget = vi.fn().mockResolvedValue({
      notificationId: "notif-digest-batch-1",
      target: {
        kind: "digest",
        accountId: "acc-feishu-work",
        folderRole: "inbox",
        categoryId: null,
        messageId: null,
        actionIntent: "openDigestBatch",
        digestBatchId: "batch-merge-1",
      },
    });

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <NotificationNavigationProvider enableEventListener={false}>
          <TuulikWorkbench />
        </NotificationNavigationProvider>
      </AppProviders>,
    );

    const quickReplyBtn = await screen.findByRole("button", {
      name: "查看并回复",
    });
    await user.click(quickReplyBtn);

    expect(
      await screen.findByRole("heading", {
        level: 2,
        name: /Phase 2 前后端契约锁定与网易 163 联调清单/,
      }),
    ).toBeInTheDocument();

    const textarea = await screen.findByLabelText("快速回复正文");
    await waitFor(() => {
      expect(textarea).toHaveFocus();
    });
  });

  it("enforces max-h-[35svh] container, single-layer textarea scroll, shrink-0 footer, and en localization", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
        defaultLanguage="en"
      >
        <ReadingPane
          messageId="msg-work-contract-03"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={vi.fn()}
        />
      </AppProviders>,
    );

    const trigger = await screen.findByRole("button", {
      name: /Quick reply to/,
    });
    await user.click(trigger);

    const composerSection = screen.getByRole("region", {
      name: "Quick reply composer",
    });
    expect(composerSection.className).toContain("max-h-[35svh]");
    expect(composerSection.className).toContain("shrink-0");
    expect(composerSection.className).toContain("overflow-hidden");

    const textarea = screen.getByLabelText("Quick reply body");
    expect(textarea.className).toContain("min-h-12");
    expect(textarea.className).toContain("flex-1");
    expect(textarea.className).toContain("resize-none");
    expect(textarea.className).toContain("overflow-y-auto");

    const sendBtn = screen.getByRole("button", { name: "Send Reply" });
    expect(sendBtn.parentElement?.className).toContain("shrink-0");
  });
});
