import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vite-plus/test";
import { AppProviders } from "@/components/providers";
import { ReauthorizeAccountDialog } from "@/components/workbench/reauthorize-account-dialog";
import { TuulikWorkbench } from "@/components/workbench/tuulik-workbench";
import { BrowserMockTransport, type AccountSummary } from "@/services/transport";
import { createTestQueryClient } from "@/test/render";
import { AccountsSettingsPanel } from "./accounts-settings-panel";
import { EditAccountDialog } from "./edit-account-dialog";

afterEach(() => {
  window.localStorage.clear();
});

describe("AccountsSettingsPanel, EditAccountDialog & ReauthorizeAccountDialog", () => {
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
        <EditAccountDialog account={target} open onOpenChange={vi.fn()} />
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
    expect(await screen.findByRole("dialog", { name: "编辑邮箱配置" })).toBeInTheDocument();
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

  it("keeps outlook providerId and server hosts in ReauthorizeAccountDialog even when email uses gmail domain", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const detectSpy = vi.spyOn(transport, "detectMailProvider");
    const oauthSpy = vi.spyOn(transport, "startOAuthLogin");
    const testConnSpy = vi.spyOn(transport, "testAccountConnection");

    const outlookWithGmailAddress: AccountSummary = {
      id: "acc-outlook-msa",
      email: "lijunsong2@gmail.com",
      displayName: "Outlook MSA",
      providerId: "outlook",
      syncStatus: "authExpired",
      unreadCount: 0,
      lastSyncAt: null,
      lastError: "账号授权已过期或凭据无效，请重新登录后继续同步",
      authMode: "oauth2Pkce",
      imapHost: "outlook.office365.com",
      imapPort: 993,
      smtpHost: "smtp.office365.com",
      smtpPort: 587,
    };

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReauthorizeAccountDialog
          open
          onOpenChange={vi.fn()}
          account={outlookWithGmailAddress}
          reason={outlookWithGmailAddress.lastError}
        />
      </AppProviders>,
    );

    const dialog = await screen.findByRole("dialog", { name: "重新授权邮箱账号" });
    expect(within(dialog).getByText("Outlook")).toBeInTheDocument();

    await waitFor(() => {
      expect(detectSpy).toHaveBeenCalledWith({
        email: "lijunsong2@gmail.com",
        providerId: "outlook",
      });
    });

    // Backend-locked accountId + outlook providerId for OAuth login.
    await user.click(within(dialog).getByRole("button", { name: "使用浏览器授权登录" }));
    await waitFor(() => {
      expect(oauthSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          accountId: "acc-outlook-msa",
          providerId: "outlook",
          emailHint: "lijunsong2@gmail.com",
        }),
      );
    });

    await user.click(within(dialog).getByRole("button", { name: "测试连接" }));
    await waitFor(() => {
      expect(testConnSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          providerId: "outlook",
          imapHost: "outlook.office365.com",
          smtpHost: "smtp.office365.com",
        }),
      );
    });
  });
});
