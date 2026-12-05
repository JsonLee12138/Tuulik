import fs from "node:fs";
import path from "node:path";
import { QueryClient } from "@tanstack/react-query";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import { toast } from "@/components/ui/toast";
import {
  BrowserMockTransport,
  DEFAULT_MOCK_CATEGORIES,
  createDefaultMockMessages,
  type TuulikTransport,
} from "@/services/transport";
import { ReadingPane } from "./reading-pane";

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

function createTauriMockTransport(): TuulikTransport {
  const mock = new BrowserMockTransport();
  return {
    mode: "tauri",
    getDaemonStatus: () => mock.getDaemonStatus(),
    listAccounts: () => mock.listAccounts(),
    listCategories: () => mock.listCategories(),
    listPendingApprovals: () => mock.listPendingApprovals(),
    getAiRoutingStatus: () => mock.getAiRoutingStatus(),
    listCredentials: () => mock.listCredentials(),
    saveCredential: (input) => mock.saveCredential(input),
    deleteCredential: (input) => mock.deleteCredential(input),
    detectMailProvider: (input) => mock.detectMailProvider(input),
    createAccount: (input) => mock.createAccount(input),
    triggerAccountSync: (input) => mock.triggerAccountSync(input),
    listMessages: (input) => mock.listMessages(input),
    searchMessages: (input) => mock.searchMessages(input),
    getMessageDetail: (input) => mock.getMessageDetail(input),
    markMessageRead: (input) => mock.markMessageRead(input),
    getAiConfig: () => mock.getAiConfig(),
    saveAiConfig: (input) => mock.saveAiConfig(input),
    probeAiSlot: (input) => mock.probeAiSlot(input),
    listRules: () => mock.listRules(),
    markMessageTriage: (input) => mock.markMessageTriage(input),
    deleteRule: (input) => mock.deleteRule(input),
    getNotificationPolicy: () => mock.getNotificationPolicy(),
    saveNotificationPolicy: (input) => mock.saveNotificationPolicy(input),
    recordMessageBehavior: (input) => mock.recordMessageBehavior(input),
    getAnalysisStats: (input) => mock.getAnalysisStats(input),
    listDistillationRuns: (input) => mock.listDistillationRuns(input),
    runDistillation: (input) => mock.runDistillation(input),
    rollbackDistillationRun: (input) => mock.rollbackDistillationRun(input),
    planCleanup: (input) => mock.planCleanup(input),
    executeCleanup: (input) => mock.executeCleanup(input),
    resolveApprovalBatch: (input) => mock.resolveApprovalBatch(input),
    unsubscribeSender: (input) => mock.unsubscribeSender(input),
    getFolderCounts: (input) => mock.getFolderCounts(input),
    setMessageStarred: (input) => mock.setMessageStarred(input),
    restoreMessages: (input) => mock.restoreMessages(input),
    reportSpam: (input) => mock.reportSpam(input),
    markNotSpam: (input) => mock.markNotSpam(input),
    testAccountConnection: (input) => mock.testAccountConnection(input),
    startOAuthLogin: (input) => mock.startOAuthLogin(input),
    deleteAccount: (input) => mock.deleteAccount(input),
    getAutostartStatus: () => mock.getAutostartStatus(),
    setAutostartEnabled: (input) => mock.setAutostartEnabled(input),
    consumePendingNotificationTarget: () =>
      mock.consumePendingNotificationTarget(),
    getOsNotificationPermissionStatus: () =>
      mock.getOsNotificationPermissionStatus(),
    requestOsNotificationPermission: () =>
      mock.requestOsNotificationPermission(),
    sendQuickReply: (input) => mock.sendQuickReply(input),
    listDigestBatchMessages: (input) => mock.listDigestBatchMessages(input),
    getOutboundReply: (input) => mock.getOutboundReply(input),
    listFolderSyncStates: (input) => mock.listFolderSyncStates(input),
    copyMessageOtp: (input) => mock.copyMessageOtp(input),
  };
}

describe("ReadingPane (Phase 2 Sandboxed Reader)", () => {
  it("never uses dangerouslySetInnerHTML in ReadingPane source", () => {
    const sourcePath = path.resolve(import.meta.dirname, "reading-pane.tsx");
    const source = fs.readFileSync(sourcePath, "utf8");
    expect(source).not.toContain("dangerouslySetInnerHTML");
  });

  it("renders strict sandbox iframe with src and toggles remoteImages=1 per message in Tauri mode", async () => {
    const user = userEvent.setup();
    const transport = createTauriMockTransport();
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

    const banner = await screen.findByLabelText("远程图片防追踪提示");
    expect(banner).toHaveTextContent("已阻断 2 张远程图片（防追踪）");

    const iframe = screen.getByTitle(/邮件正文：登录校验验证码 849216/);
    expect(iframe.tagName).toBe("IFRAME");
    expect(iframe.getAttribute("sandbox")).toBe("");
    expect(iframe.getAttribute("referrerpolicy")).toBe("no-referrer");
    expect(iframe.getAttribute("src")).toBe(
      "tuulik-mail://localhost/messages/msg-otp-aliyun-01?theme=auto",
    );

    // Click "加载远程图片" -> appends remoteImages=1 while preserving theme=auto
    await user.click(within(banner).getByRole("button", { name: "加载远程图片" }));
    expect(iframe.getAttribute("src")).toBe(
      "tuulik-mail://localhost/messages/msg-otp-aliyun-01?theme=auto&remoteImages=1",
    );
    expect(screen.getByLabelText("远程图片防追踪提示")).toHaveTextContent(
      "已仅对当前邮件临时允许加载 2 张远程图片",
    );

    // Switching to another message must isolate consent (remains blocked by default)
    rerender(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-finance-cloudflare-04"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={onToggleRead}
        />
      </AppProviders>,
    );

    const secondBanner = await screen.findByLabelText("远程图片防追踪提示");
    expect(secondBanner).toHaveTextContent("已阻断 3 张远程图片（防追踪）");
    const secondIframe = screen.getByTitle(/Monthly invoice #CF-2026-1203/);
    expect(secondIframe.getAttribute("src")).toBe(
      "tuulik-mail://localhost/messages/msg-finance-cloudflare-04?locale=en",
    );
    expect(secondIframe.getAttribute("src")).not.toContain("remoteImages=1");
    expect(document.body.textContent).not.toMatch(
      /sandbox=|no-referrer|tuulik-mail:\/\/|清洗流|零脚本渲染|守护进程/,
    );
  });

  it("renders attachments, recipients, plain-text toggle, and safe srcDoc fallback in browser-mock mode", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport({
      messages: createDefaultMockMessages(),
    });
    const queryClient = createTestQueryClient();
    const onToggleRead = vi.fn();

    render(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-collab-github-02"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={onToggleRead}
        />
      </AppProviders>,
    );

    expect(
      await screen.findByRole("heading", {
        level: 2,
        name: /PR #48: Implement IMAP sync engine/,
      }),
    ).toBeInTheDocument();
    expect(screen.getByText(/收件人：alex@tuulik\.dev/)).toBeInTheDocument();
    expect(screen.getByText(/抄送：reviewers@tuulik\.dev/)).toBeInTheDocument();

    const attachments = screen.getByLabelText("邮件附件列表");
    expect(within(attachments).getByText("fts5-benchmark-report.pdf")).toBeInTheDocument();
    expect(within(attachments).getByText(/application\/pdf/)).toBeInTheDocument();

    // Browser-mock sandboxed iframe uses srcDoc with strict sandbox="" & no-referrer
    const iframe = screen.getByTitle(/邮件正文：/);
    expect(iframe.getAttribute("sandbox")).toBe("");
    expect(iframe.getAttribute("referrerpolicy")).toBe("no-referrer");
    expect(iframe.getAttribute("src")).toBeNull();
    expect(iframe.getAttribute("srcdoc")).toContain("script-src 'none'");

    // Switch to plain-text mode
    await user.click(screen.getByRole("button", { name: "纯文本" }));
    expect(screen.queryByTitle(/邮件正文：/)).not.toBeInTheDocument();
    expect(
      screen.getByText(/Implemented SQLite FTS5 trigram full-text indexing/),
    ).toBeInTheDocument();

    // Toggle read button calls callback
    await user.click(screen.getByRole("button", { name: "标为已读" }));
    expect(onToggleRead).toHaveBeenCalledWith("msg-collab-github-02", true);
    expect(screen.queryByRole("button", { name: "复制验证码" })).not.toBeInTheDocument();
  });

  it("renders OTP copy button only when hasOtp=true and shows 3s sanitized fallback toast without plaintext OTP", async () => {
    const user = userEvent.setup();
    const transport = createTauriMockTransport();
    const copySpy = vi.spyOn(transport, "copyMessageOtp");
    const toastSpy = vi.spyOn(toast, "add");
    const queryClient = createTestQueryClient();

    try {
      // 1. Fallback toast path when native OS notice is unavailable
      copySpy.mockResolvedValueOnce({
        copied: true,
        nativeNoticeSent: false,
        fallbackToastRequired: true,
      });

      render(
        <AppProviders
          queryClient={queryClient}
          transport={transport}
          defaultThemePreference="light"
          defaultLanguage="zh-CN"
        >
          <ReadingPane
            messageId="msg-otp-aliyun-01"
            categoriesById={CATEGORIES_BY_ID}
            onToggleRead={vi.fn()}
          />
        </AppProviders>,
      );

      const copyButton = await screen.findByRole("button", { name: "复制验证码" });
      await user.click(copyButton);

      expect(copySpy).toHaveBeenCalledWith({ messageId: "msg-otp-aliyun-01" });
      expect(toastSpy).toHaveBeenCalledWith({
        id: "tuulik-otp-copied-fallback-toast",
        type: "success",
        title: "已复制验证码",
        description: "验证码已复制到剪贴板，可直接粘贴",
        timeout: 3_000,
      });
      const fallbackToastTitle = await screen.findByText("已复制验证码");
      const toastContainer = fallbackToastTitle.closest("[data-slot='toast']");
      expect(toastContainer).not.toBeNull();
      expect(toastContainer?.textContent).not.toContain("849216");

      // 2. Native OS notice delivered -> skips redundant in-app fallback toast
      toastSpy.mockClear();
      copySpy.mockResolvedValueOnce({
        copied: true,
        nativeNoticeSent: true,
        fallbackToastRequired: false,
      });
      await user.click(copyButton);
      expect(toastSpy).not.toHaveBeenCalled();

      // 3. No OTP secret available -> info toast
      copySpy.mockResolvedValueOnce({
        copied: false,
        nativeNoticeSent: false,
        fallbackToastRequired: false,
      });
      await user.click(copyButton);
      expect(toastSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          id: "tuulik-otp-copied-fallback-toast",
          type: "info",
          title: "未找到可复制的验证码",
          timeout: 3_000,
        }),
      );

      // 4. Transport error -> error toast
      copySpy.mockRejectedValueOnce(new Error("clipboard locked"));
      await user.click(copyButton);
      expect(toastSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          id: "tuulik-otp-copied-fallback-toast",
          type: "error",
          title: "复制验证码失败",
          timeout: 3_000,
        }),
      );
    } finally {
      toastSpy.mockRestore();
    }
  });

  it("renders English OTP copy action label when locale is en", async () => {
    const transport = new BrowserMockTransport({
      messages: createDefaultMockMessages(),
    });
    const queryClient = createTestQueryClient();

    render(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
        defaultLanguage="en"
      >
        <ReadingPane
          messageId="msg-otp-aliyun-01"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={vi.fn()}
        />
      </AppProviders>,
    );

    expect(
      await screen.findByRole("button", { name: "Copy code" }),
    ).toBeInTheDocument();
  });

  it("caps metadata header height, wraps top action bar, and switches copy to English when locale is en", async () => {
    const transport = new BrowserMockTransport({
      messages: createDefaultMockMessages(),
    });
    const queryClient = createTestQueryClient();

    const { container } = render(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
        defaultLanguage="en"
      >
        <ReadingPane
          messageId="msg-collab-github-02"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={vi.fn()}
        />
      </AppProviders>,
    );

    expect(
      await screen.findByRole("button", { name: "Plain Text" }),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Move to Trash" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Mark Read" })).toBeInTheDocument();

    const header = container.querySelector("header");
    expect(header).not.toBeNull();
    expect(header!.className).toContain("max-h-[28svh]");
    expect(header!.className).toContain("shrink-0");
    expect(header!.className).toContain("overflow-y-auto");

    const plainTextBtn = screen.getByRole("button", { name: "Plain Text" });
    const actionBar = plainTextBtn.closest('[role="group"]')?.parentElement;
    expect(actionBar).not.toBeNull();
    expect(actionBar!.className).toContain("flex-wrap");
    expect(actionBar!.className).toContain("min-w-0");
    expect(actionBar!.className).toContain("max-w-full");
  });
});
