import { useEffect } from "react";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vite-plus/test";
import { AppProviders } from "@/components/providers";
import { BrowserMockTransport } from "@/services/transport";
import { createTestQueryClient } from "@/test/render";
import type { LexicalEmailContent, LexicalEmailEditorProps } from "./lexical-email-editor";
import { ComposeMailDialog } from "./compose-mail-dialog";

interface EditorMockState {
  overrideContent: LexicalEmailContent | null;
}

const editorMockState = vi.hoisted((): EditorMockState => ({
  overrideContent: null,
}));

vi.mock("./lexical-email-editor", async (importOriginal) => {
  const actual = await importOriginal<typeof import("./lexical-email-editor")>();

  function StubLexicalEmailEditor({ editorRef, onChange }: LexicalEmailEditorProps) {
    useEffect(() => {
      const content = editorMockState.overrideContent;

      if (!content) {
        return;
      }

      if (editorRef) {
        editorRef.current = {
          getContent: () => content,
          focus: () => {},
          insertText: () => {},
          selectAll: () => {},
        };
      }

      onChange?.(content);
    }, [editorRef, onChange]);

    return <div role="textbox" aria-label="在此输入邮件正文" />;
  }

  return {
    ...actual,
    LexicalEmailEditor: (props: LexicalEmailEditorProps) =>
      editorMockState.overrideContent ? (
        <StubLexicalEmailEditor {...props} />
      ) : (
        <actual.LexicalEmailEditor {...props} />
      ),
  };
});

afterEach(() => {
  editorMockState.overrideContent = null;
  window.localStorage.clear();
});

describe("ComposeMailDialog", () => {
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

    const toInput = await screen.findByPlaceholderText(/输入邮箱后按 Enter 添加/);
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

    const fileInput = document.querySelector('input[type="file"]');

    if (!(fileInput instanceof HTMLInputElement)) {
      throw new Error("Expected file input element");
    }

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

  it("disambiguates sender options with provider label when accounts share the same email", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();

    const sharedAccounts = [
      {
        id: "acc-shared-gmail",
        email: "shared@gmail.com",
        displayName: "Shared",
        providerId: "gmail",
        syncStatus: "idle" as const,
        unreadCount: 0,
        lastSyncAt: null,
      },
      {
        id: "acc-shared-outlook",
        email: "shared@gmail.com",
        displayName: "Shared",
        providerId: "outlook",
        syncStatus: "idle" as const,
        unreadCount: 0,
        lastSyncAt: null,
      },
    ];

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <ComposeMailDialog
          open
          onOpenChange={vi.fn()}
          accounts={sharedAccounts}
          defaultAccountId="acc-shared-gmail"
        />
      </AppProviders>,
    );

    const senderCombo = await screen.findByRole("combobox", { name: "发件账号" });
    expect(senderCombo.textContent).toContain("Shared <shared@gmail.com> · Gmail");

    await user.click(senderCombo);
    expect(
      await screen.findByRole("option", { name: /Shared <shared@gmail\.com> · Outlook/ }),
    ).toBeInTheDocument();
  });

  it("[TC-006] sends empty bodyHtml instead of unescaped interpolated HTML when editor html is empty", async () => {
    editorMockState.overrideContent = {
      html: "",
      text: "<script> & <b>",
    };

    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const accounts = await transport.listAccounts();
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
          initialPrefill={{
            to: ["alice@example.com"],
            subject: "Special chars",
            bodyText: "<script> & <b>",
          }}
        />
      </AppProviders>,
    );

    await user.click(await screen.findByRole("button", { name: "发送" }));
    await waitFor(() => {
      expect(sendMailSpy).toHaveBeenCalledTimes(1);
    });

    const sentPayload = sendMailSpy.mock.calls[0]?.[0];
    expect(sentPayload?.bodyText).toBe("<script> & <b>");
    expect(sentPayload?.bodyHtml).toBe("");
  });
});
