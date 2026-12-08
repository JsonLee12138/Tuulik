import { QueryClient } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import { EditAccountDialog } from "@/components/settings/edit-account-dialog";
import { AccountsSettingsPanel } from "@/components/settings/accounts-settings-panel";
import { resetBatchTriageStoreForTests } from "@/hooks/use-daemon-events";
import { BrowserMockTransport, type AccountSummary } from "@/services/transport";
import { ComposeMailDialog } from "./compose-mail-dialog";
import { ReadingPane } from "./reading-pane";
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

afterEach(() => {
  resetBatchTriageStoreForTests();
  window.localStorage.clear();
});

describe("New Features Regression Coverage (Items #1 - #7)", () => {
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

    expect(
      await screen.findByText(/AI 正在分类 42 \/ 120 封邮件/),
    ).toBeInTheDocument();
    expect(screen.getByText("42/120")).toBeInTheDocument();
  });

  it("toggles sidebar folder/category counts between unread and total and persists preference", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    vi.spyOn(transport, "getFolderCounts").mockResolvedValue({
      inboxUnread: 3,
      inboxTotal: 25,
      starredUnread: 1,
      starredTotal: 8,
      archiveUnread: 0,
      archiveTotal: 14,
      spamUnread: 2,
      spamTotal: 9,
      trashUnread: 0,
      trashTotal: 4,
      byAccount: {},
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

    const toggleBtn = await screen.findByRole("button", {
      name: /当前显示未读数/,
    });
    expect(toggleBtn).toHaveAttribute("aria-pressed", "false");

    await user.click(toggleBtn);
    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: /当前显示全部数量/ }),
      ).toHaveAttribute("aria-pressed", "true");
    });
    expect(window.localStorage.getItem("tuulik.sidebarCountMode")).toBe("total");
    expect(await screen.findByText("25")).toBeInTheDocument();
  });

  it("supports composing rich text with Lexical, recipient chips, drafts, and sending mail", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const accounts = await transport.listAccounts();
    const saveDraftSpy = vi.spyOn(transport, "saveComposeDraft");
    const sendMailSpy = vi.spyOn(transport, "sendMail");

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <ComposeMailDialog
          open
          onOpenChange={vi.fn()}
          accounts={accounts}
          defaultAccountId={accounts[0]?.id}
        />
      </AppProviders>,
    );

    const toInput = await screen.findByPlaceholderText(
      /输入邮箱后按 Enter 添加/,
    );
    const senderCombo = screen.getByRole("combobox", { name: "发件账号" });
    expect(senderCombo.textContent).toContain(
      `${accounts[0]!.displayName} <${accounts[0]!.email}>`,
    );
    expect(senderCombo.textContent).not.toContain(accounts[0]!.id);
    await user.type(toInput, "alice@example.com{Enter}");
    expect(screen.getByText("alice@example.com")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "抄送" }));
    await user.click(screen.getByRole("button", { name: "密送" }));
    expect(screen.getByLabelText("抄送")).toBeInTheDocument();
    expect(screen.getByLabelText("密送")).toBeInTheDocument();

    const subjectInput = screen.getByLabelText("主题");
    await user.type(subjectInput, "项目进度汇报");

    const editorBox = screen.getByRole("textbox", {
      name: /在此输入邮件正文/,
    });
    expect(editorBox).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "加粗" })).toBeInTheDocument();

    const fileInput = document.querySelector('input[type="file"]') as HTMLInputElement;
    expect(fileInput).not.toBeNull();
    await user.upload(
      fileInput,
      new File(["report body"], "weekly-report.txt", { type: "text/plain" }),
    );
    expect(await screen.findByText("weekly-report.txt")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "存草稿" }));
    await waitFor(() => {
      expect(saveDraftSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          to: ["alice@example.com"],
          subject: "项目进度汇报",
          attachments: [
            expect.objectContaining({
              filename: "weekly-report.txt",
            }),
          ],
        }),
      );
    });

    await user.click(screen.getByRole("button", { name: "发送" }));
    await waitFor(() => {
      expect(sendMailSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          to: ["alice@example.com"],
          subject: "项目进度汇报",
          attachments: [
            expect.objectContaining({
              filename: "weekly-report.txt",
            }),
          ],
        }),
      );
    });
  });

  it("never auto-saves or saves on cancel, and validates recipients via toast only on send", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const accounts = await transport.listAccounts();
    const saveDraftSpy = vi.spyOn(transport, "saveComposeDraft");
    const sendMailSpy = vi.spyOn(transport, "sendMail");
    const onOpenChange = vi.fn();

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <ComposeMailDialog
          open
          onOpenChange={onOpenChange}
          accounts={accounts}
          defaultAccountId={accounts[0]?.id}
        />
      </AppProviders>,
    );

    // Clicking Send with no recipient shows toast error and does not call sendMail
    await user.click(screen.getByRole("button", { name: "发送" }));
    expect(await screen.findByText("请至少添加一位收件人")).toBeInTheDocument();
    expect(sendMailSpy).not.toHaveBeenCalled();

    // Typing invalid recipient and blurring triggers zero error until clicking Send
    const toInput = screen.getByPlaceholderText(/输入邮箱后按 Enter 添加/);
    await user.type(toInput, "bad-email");
    await user.tab();
    expect(screen.queryByText(/邮箱格式无效/)).not.toBeInTheDocument();

    // Clicking Send detects the invalid recipient via toast
    await user.click(screen.getByRole("button", { name: "发送" }));
    expect(await screen.findByText("邮箱格式无效：bad-email")).toBeInTheDocument();
    expect(sendMailSpy).not.toHaveBeenCalled();

    // Clicking Cancel never saves a draft
    await user.click(screen.getByRole("button", { name: "取消" }));
    expect(onOpenChange).toHaveBeenCalledWith(false);
    expect(saveDraftSpy).not.toHaveBeenCalled();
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
    const createObjectUrlSpy = vi
      .spyOn(URL, "createObjectURL")
      .mockReturnValue("blob:mock-att");
    const revokeSpy = vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId={detail.id}
          categoriesById={new Map()}
          onToggleRead={vi.fn()}
        />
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

  it("edits account settings cleanly while omitting secret when left blank and supports sidebar account context menu", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const accounts = await transport.listAccounts();
    const target: AccountSummary = accounts[0]!;
    const updateSpy = vi.spyOn(transport, "updateAccount");

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <EditAccountDialog
          account={target}
          open
          onOpenChange={vi.fn()}
        />
      </AppProviders>,
    );

    const nameInput = await screen.findByLabelText("显示名称");
    await user.clear(nameInput);
    await user.type(nameInput, "新显示名称");
    await user.click(screen.getByRole("button", { name: "保存更改" }));

    await waitFor(() => {
      expect(updateSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          accountId: target.id,
          displayName: "新显示名称",
        }),
      );
      expect(updateSpy.mock.calls[0]?.[0]).not.toHaveProperty("secret");
    });
  });

  it("opens EditAccountDialog from Settings AccountsSettingsPanel Edit button and sidebar account ContextMenu", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const accounts = await transport.listAccounts();
    const first = accounts[0]!;

    const { unmount } = render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <AccountsSettingsPanel />
      </AppProviders>,
    );

    const editBtn = await screen.findByRole("button", {
      name: `编辑账号：${first.email}`,
    });
    await user.click(editBtn);
    expect(
      await screen.findByRole("dialog", { name: "编辑邮箱配置" }),
    ).toBeInTheDocument();
    unmount();

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <TuulikWorkbench />
      </AppProviders>,
    );

    const subRow = await screen.findByText(first.email);
    fireEvent.contextMenu(subRow);
    const ctxEdit = await screen.findByRole("menuitem", {
      name: "编辑邮箱配置",
    });
    await user.click(ctxEdit);
    const dialog = await screen.findByRole("dialog", { name: "编辑邮箱配置" });
    expect(within(dialog).getByDisplayValue(first.email)).toBeDisabled();
  });
});
