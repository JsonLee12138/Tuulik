import fs from "node:fs";
import path from "node:path";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vite-plus/test";
import { AppProviders } from "@/components/providers";
import { toast } from "@/components/ui/toast";
import { setAutoLoadRemoteImages } from "@/lib/remote-images-preference";
import {
  BrowserMockTransport,
  DEFAULT_MOCK_CATEGORIES,
  createDefaultMockMessages,
  type TuulikTransport,
} from "@/services/transport";
import { ReadingPane } from "./reading-pane";
import { createTestQueryClient } from "@/test/render";

const CATEGORIES_BY_ID = new Map(
  DEFAULT_MOCK_CATEGORIES.map((category) => [category.id, category]),
);

function createTauriMockTransport(): TuulikTransport {
  const mock = new BrowserMockTransport();

  return {
    mode: "tauri",
    getDaemonStatus: () => mock.getDaemonStatus(),
    listAccounts: () => mock.listAccounts(),
    listCategories: () => mock.listCategories(),
    createCategory: (input) => mock.createCategory(input),
    updateCategory: (input) => mock.updateCategory(input),
    deleteCategory: (input) => mock.deleteCategory(input),
    listPendingApprovals: () => mock.listPendingApprovals(),
    getAiRoutingStatus: () => mock.getAiRoutingStatus(),
    listCredentials: () => mock.listCredentials(),
    saveCredential: (input) => mock.saveCredential(input),
    deleteCredential: (input) => mock.deleteCredential(input),
    copyCredentialSecret: (input) => mock.copyCredentialSecret(input),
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
    listAiModels: (input) => mock.listAiModels(input),
    getAcpConfig: () => mock.getAcpConfig(),
    saveAcpConfig: (input) => mock.saveAcpConfig(input),
    probeAcpConnection: (input) => mock.probeAcpConnection(input),
    authenticateAcpAgent: (input) => mock.authenticateAcpAgent(input),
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
    updateUserProfilePrompt: (input) => mock.updateUserProfilePrompt(input),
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
    consumePendingNotificationTarget: () => mock.consumePendingNotificationTarget(),
    getOsNotificationPermissionStatus: () => mock.getOsNotificationPermissionStatus(),
    requestOsNotificationPermission: () => mock.requestOsNotificationPermission(),
    openOsNotificationSettings: () => mock.openOsNotificationSettings(),
    sendQuickReply: (input) => mock.sendQuickReply(input),
    listDigestBatchMessages: (input) => mock.listDigestBatchMessages(input),
    getOutboundReply: (input) => mock.getOutboundReply(input),
    listFolderSyncStates: (input) => mock.listFolderSyncStates(input),
    copyMessageOtp: (input) => mock.copyMessageOtp(input),
    getApprovalPolicy: () => mock.getApprovalPolicy(),
    saveApprovalPolicy: (input) => mock.saveApprovalPolicy(input),
    listAuditLogs: (input) => mock.listAuditLogs(input),
    undoAuditAction: (input) => mock.undoAuditAction(input),
    getCliInstallStatus: () => mock.getCliInstallStatus(),
    installCliCommand: () => mock.installCliCommand(),
    uninstallCliCommand: () => mock.uninstallCliCommand(),
    consumePendingApprovalReview: () => mock.consumePendingApprovalReview(),
  };
}

describe("ReadingPane (Phase 2 Sandboxed Reader)", () => {
  it("never uses dangerouslySetInnerHTML in ReadingPane source", () => {
    const sourcePath = path.resolve(import.meta.dirname, "reading-pane.tsx");
    const source = fs.readFileSync(sourcePath, "utf8");
    expect(source).not.toContain("dangerouslySetInnerHTML");
  });

  it("loads remote images by default and allows per-message toggling when global auto-load is disabled", async () => {
    const user = userEvent.setup();
    const transport = createTauriMockTransport();
    const queryClient = createTestQueryClient();
    const onToggleRead = vi.fn();

    window.localStorage.clear();

    const { unmount } = render(
      <AppProviders queryClient={queryClient} transport={transport} defaultThemePreference="light">
        <ReadingPane
          messageId="msg-otp-aliyun-01"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={onToggleRead}
        />
      </AppProviders>,
    );

    const defaultIframe = await screen.findByTitle(/邮件正文：登录校验验证码 849216/);
    expect(defaultIframe.getAttribute("sandbox")).toBe(
      "allow-popups allow-popups-to-escape-sandbox",
    );
    expect(defaultIframe.getAttribute("src")).toBe(
      "tuulik-mail://localhost/messages/msg-otp-aliyun-01?theme=light&remoteImages=1",
    );
    expect(screen.queryByLabelText("远程图片防追踪提示")).not.toBeInTheDocument();

    unmount();

    // When user explicitly disables default auto-load in settings:
    setAutoLoadRemoteImages(false);

    const { rerender: rerenderBlocked } = render(
      <AppProviders
        queryClient={createTestQueryClient()}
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
    expect(iframe.getAttribute("sandbox")).toBe("allow-popups allow-popups-to-escape-sandbox");
    expect(iframe.getAttribute("referrerpolicy")).toBe("no-referrer");
    expect(iframe.getAttribute("src")).toBe(
      "tuulik-mail://localhost/messages/msg-otp-aliyun-01?theme=light",
    );

    // Click "加载远程图片" -> appends remoteImages=1 while preserving theme=light
    await user.click(within(banner).getByRole("button", { name: "加载远程图片" }));
    expect(iframe.getAttribute("src")).toBe(
      "tuulik-mail://localhost/messages/msg-otp-aliyun-01?theme=light&remoteImages=1",
    );
    expect(screen.getByLabelText("远程图片防追踪提示")).toHaveTextContent(
      "已仅对当前邮件临时允许加载 2 张远程图片",
    );

    // Switching to another message must isolate consent (remains blocked by default)
    rerenderBlocked(
      <AppProviders
        queryClient={createTestQueryClient()}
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
      "tuulik-mail://localhost/messages/msg-finance-cloudflare-04?locale=en&theme=light",
    );
    expect(secondIframe.getAttribute("src")).not.toContain("remoteImages=1");
    expect(document.body.textContent).not.toMatch(
      /sandbox=|no-referrer|tuulik-mail:\/\/|清洗流|零脚本渲染|守护进程/,
    );
    window.localStorage.clear();
  });

  it("renders attachments, recipients, plain-text toggle, and safe srcDoc fallback in browser-mock mode", async () => {
    const user = userEvent.setup();

    const transport = new BrowserMockTransport({
      messages: createDefaultMockMessages(),
    });

    const queryClient = createTestQueryClient();
    const onToggleRead = vi.fn();

    render(
      <AppProviders queryClient={queryClient} transport={transport} defaultThemePreference="light">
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

  it("renders English action labels and OTP copy button when locale is en", async () => {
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

    expect(await screen.findByRole("button", { name: "Copy code" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Plain Text" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Move to Trash" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Mark Read" })).toBeInTheDocument();
  });

  it("renders icon-only top action buttons with tooltips, puts CopyOtpButton last, and localizes category names", async () => {
    const user = userEvent.setup();
    const transport = createTauriMockTransport();
    const queryClient = createTestQueryClient();

    const englishRawCategories = new Map(
      DEFAULT_MOCK_CATEGORIES.map((category) => [
        category.id,
        category.id === "verification"
          ? { ...category, name: "Verification & Security" }
          : category.id === "work"
            ? { ...category, name: "Work & Priority" }
            : category,
      ]),
    );

    const { rerender } = render(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
        defaultLanguage="zh-CN"
      >
        <ReadingPane
          messageId="msg-otp-aliyun-01"
          categoriesById={englishRawCategories}
          onToggleRead={vi.fn()}
          onToggleStar={vi.fn()}
          onReportSpam={vi.fn()}
        />
      </AppProviders>,
    );

    const copyBtn = await screen.findByRole("button", { name: "复制验证码" });
    expect(copyBtn.className).toContain("whitespace-nowrap");
    expect(copyBtn.className).toContain("shrink-0");

    // Category label in top bar is localized to Chinese even if raw category name was English
    expect(screen.getByText("验证码与安全告警")).toBeInTheDocument();
    expect(screen.queryByText("Verification & Security")).not.toBeInTheDocument();

    const plainTextBtn = screen.getByRole("button", { name: "纯文本" });
    const actionBar = plainTextBtn.closest('[role="group"]')?.parentElement;
    expect(actionBar).not.toBeNull();

    // CopyOtpButton must be the very last button and last element child in the right action bar
    const actionButtons = within(actionBar!).getAllByRole("button");
    expect(actionButtons[actionButtons.length - 1]).toBe(copyBtn);
    expect(actionBar!.lastElementChild).toBe(copyBtn);

    // All non-OTP buttons in the top action bar are icon-only (empty textContent)
    for (const btn of actionButtons.slice(0, -1)) {
      expect(btn.textContent?.trim()).toBe("");
      expect(btn.getAttribute("aria-label")).toBeTruthy();
    }

    // Hovering icon buttons shows Chinese tooltips
    await user.hover(plainTextBtn);
    expect(await screen.findByText("纯文本视图")).toBeInTheDocument();

    await user.hover(screen.getByRole("button", { name: "标为已读" }));
    expect(await screen.findByText("标为已读")).toBeInTheDocument();

    const triageBtn = screen.getByRole("button", { name: "调整分类 / 提醒方式" });
    await user.hover(triageBtn);
    await waitFor(() => {
      const tooltipEl = document.querySelector('[data-slot="tooltip-content"]');
      expect(tooltipEl).not.toBeNull();
      expect(tooltipEl).toHaveTextContent("调整分类与提醒方式");
    });

    // Clicking triage icon button opens popover and dismisses tooltip without conflict
    await user.click(triageBtn);
    expect(await screen.findByRole("radiogroup", { name: "选择目标分类" })).toBeInTheDocument();
    await waitFor(() => {
      expect(document.querySelector('[data-slot="tooltip-content"]')).toBeNull();
    });

    // Close popover before switching locale
    await user.click(screen.getByRole("button", { name: "关闭分类标记浮层" }));
    await waitFor(() => {
      expect(screen.queryByRole("radiogroup", { name: "选择目标分类" })).not.toBeInTheDocument();
    });

    // Switch to English locale -> top bar category & tooltips switch to English
    rerender(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
        defaultLanguage="en"
      >
        <ReadingPane
          messageId="msg-otp-aliyun-01"
          categoriesById={new Map(DEFAULT_MOCK_CATEGORIES.map((c) => [c.id, c]))}
          onToggleRead={vi.fn()}
          onToggleStar={vi.fn()}
          onReportSpam={vi.fn()}
        />
      </AppProviders>,
    );

    expect(await screen.findByText("Verification & Security")).toBeInTheDocument();
    expect(screen.queryByText("验证码与安全告警")).not.toBeInTheDocument();

    await user.hover(screen.getByRole("button", { name: "Plain Text" }));
    expect(await screen.findByText("Plain Text View")).toBeInTheDocument();

    await user.hover(screen.getByRole("button", { name: "Unsubscribe" }));
    expect(await screen.findByText("Unsubscribe from sender")).toBeInTheDocument();
  });

  it("falls back to custom category name when categoryId is non-builtin", async () => {
    const transport = new BrowserMockTransport({
      messages: createDefaultMockMessages().map((msg) =>
        msg.id === "msg-collab-github-02" ? { ...msg, categoryId: "custom-vip" } : msg,
      ),
    });

    const categories = new Map(CATEGORIES_BY_ID);
    categories.set("custom-vip", {
      id: "custom-vip",
      name: "VIP 客户",
      colorToken: "amber",
      defaultUrgency: "instant",
      unreadCount: 0,
      totalCount: 1,
    });

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
        defaultLanguage="en"
      >
        <ReadingPane
          messageId="msg-collab-github-02"
          categoriesById={categories}
          onToggleRead={vi.fn()}
        />
      </AppProviders>,
    );

    expect(await screen.findByText("VIP 客户")).toBeInTheDocument();
  });

  it("linkifies bare URLs and emails in plain-text view and routes clicks to external link confirmation", async () => {
    const user = userEvent.setup();
    window.localStorage.removeItem("tuulik.externalLinkAction");
    const { subscribeExternalLinkRequested } = await import("@/lib/external-link-preference");
    const requestedUrls: string[] = [];

    const unsubscribe = subscribeExternalLinkRequested((url) => {
      requestedUrls.push(url);
    });

    const base = createDefaultMockMessages();
    const first = base[0];

    if (!first) {
      throw new Error("missing default mock message");
    }

    const transport = new BrowserMockTransport({
      messages: base.map((msg, idx) =>
        idx === 0
          ? {
              ...msg,
              bodyText: "请打开 https://example.com/reset-pw 或联系 help@tuulik.app。",
            }
          : msg,
      ),
    });

    try {
      render(
        <AppProviders
          queryClient={createTestQueryClient()}
          transport={transport}
          defaultThemePreference="light"
          defaultLanguage="zh-CN"
        >
          <ReadingPane
            messageId={first.id}
            categoriesById={CATEGORIES_BY_ID}
            onToggleRead={vi.fn()}
          />
        </AppProviders>,
      );

      await user.click(await screen.findByRole("button", { name: "纯文本" }));

      const urlLink = await screen.findByRole("link", {
        name: "https://example.com/reset-pw",
      });

      const emailLink = screen.getByRole("link", {
        name: "help@tuulik.app",
      });

      expect(emailLink).toHaveAttribute("href", "mailto:help@tuulik.app");

      await user.click(urlLink);
      await user.click(emailLink);

      expect(requestedUrls).toEqual(["https://example.com/reset-pw", "mailto:help@tuulik.app"]);
    } finally {
      unsubscribe();
    }
  });

  it("triggers downloadMessageAttachment when clicking an attachment in ReadingPane", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const msgs = await transport.listMessages({ limit: 10 });
    const msgWithAtt = msgs.items.find((m) => m.hasAttachments) ?? msgs.items[0]!;
    const detail = await transport.getMessageDetail({ messageId: msgWithAtt.id });

    if (detail.attachments.length === 0) {
      return;
    }

    const downloadSpy = vi.spyOn(transport, "downloadMessageAttachment");
    const createObjectUrlSpy = vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:mock-att");
    const revokeSpy = vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane messageId={detail.id} categoriesById={new Map()} onToggleRead={vi.fn()} />
      </AppProviders>,
    );

    const firstAtt = detail.attachments[0]!;

    const attBtn = await screen.findByRole("button", {
      name: firstAtt.filename,
    });

    await user.click(attBtn);

    await waitFor(() => {
      expect(downloadSpy).toHaveBeenCalledWith({
        messageId: detail.id,
        attachmentId: firstAtt.id,
      });
    });

    createObjectUrlSpy.mockRestore();
    revokeSpy.mockRestore();
  });

  it("shows empty state and calls onMessageMissing on not-found errors, while preserving alert for real errors", async () => {
    const transport = new BrowserMockTransport();
    const onMessageMissing = vi.fn();

    const getDetailSpy = vi
      .spyOn(transport, "getMessageDetail")
      .mockRejectedValueOnce(new Error("not found: message `msg-deleted-1`"));

    const { rerender } = render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-deleted-1"
          categoriesById={new Map()}
          hasMessages={false}
          onMessageMissing={onMessageMissing}
          onToggleRead={vi.fn()}
        />
      </AppProviders>,
    );

    expect(await screen.findByText("暂无可阅读邮件")).toBeInTheDocument();
    expect(screen.queryByText("邮件详情加载失败")).toBeNull();
    await waitFor(() => {
      expect(onMessageMissing).toHaveBeenCalledTimes(1);
      expect(onMessageMissing).toHaveBeenCalledWith("msg-deleted-1");
    });

    getDetailSpy.mockRejectedValue(new Error("IPC connection lost"));
    rerender(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-broken-1"
          categoriesById={new Map()}
          hasMessages
          onMessageMissing={onMessageMissing}
          onToggleRead={vi.fn()}
        />
      </AppProviders>,
    );

    expect(await screen.findByText("邮件详情加载失败")).toBeInTheDocument();
    expect(onMessageMissing).toHaveBeenCalledTimes(1);
  });
});
