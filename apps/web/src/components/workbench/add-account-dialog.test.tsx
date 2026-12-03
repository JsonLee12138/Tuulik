import { QueryClient } from "@tanstack/react-query";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import { BrowserMockTransport, type TuulikTransport } from "@/services/transport";
import { AddAccountDialog } from "./add-account-dialog";

function createTestQueryClient() {
  return new QueryClient({
    defaultOptions: {
      queries: { retry: false, gcTime: 0 },
      mutations: { retry: false },
    },
  });
}

function renderDialog(
  transport: TuulikTransport = new BrowserMockTransport(),
  onOpenChange = vi.fn(),
  onAccountCreated = vi.fn(),
) {
  const queryClient = createTestQueryClient();
  const utils = render(
    <AppProviders
      queryClient={queryClient}
      transport={transport}
      defaultThemePreference="light"
    >
      <AddAccountDialog
        open
        onOpenChange={onOpenChange}
        onAccountCreated={onAccountCreated}
      />
    </AppProviders>,
  );
  return { ...utils, queryClient, onOpenChange, onAccountCreated };
}

describe("AddAccountDialog (Phase 2)", () => {
  beforeEach(() => {
    window.localStorage.clear();
    window.sessionStorage.clear();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("debounces provider detection for 163 (RFC 2971), QQ, Gmail, and custom domains", async () => {
    const user = userEvent.setup();
    renderDialog();

    const emailInput = screen.getByLabelText("邮箱地址");

    // 163.com -> China + RFC 2971 ID badge + appPassword hint
    await user.type(emailInput, "demo@163.com");
    expect(await screen.findByText("网易 163 邮箱")).toBeInTheDocument();
    expect(screen.getByText("国内邮局")).toBeInTheDocument();
    expect(screen.getByText("RFC 2971 ID 兼容")).toBeInTheDocument();
    expect(screen.getByText(/16 位客户端授权码/)).toBeInTheDocument();

    // qq.com -> China + QQ IMAP hint
    await user.clear(emailInput);
    await user.type(emailInput, "123456@qq.com");
    expect(await screen.findByText("QQ 邮箱")).toBeInTheDocument();
    expect(screen.getByText(/QQ 邮箱「设置/)).toBeInTheDocument();

    // gmail.com -> Overseas + OAuth2 PKCE
    await user.clear(emailInput);
    await user.type(emailInput, "alice@gmail.com");
    expect(await screen.findByText("Gmail")).toBeInTheDocument();
    expect(screen.getByText("海外邮局")).toBeInTheDocument();
    expect(screen.getByText(/Google OAuth2/)).toBeInTheDocument();

    // Custom domain -> custom fallback + expandable IMAP/SMTP inputs
    await user.clear(emailInput);
    await user.type(emailInput, "ops@my-selfhosted.org");
    expect(await screen.findByText("自定义邮局 (my-selfhosted.org)")).toBeInTheDocument();
    expect(screen.getByText("自定义邮局")).toBeInTheDocument();

    await user.click(
      screen.getByRole("button", { name: /高级配置（认证模式与自定义 IMAP \/ SMTP）/ }),
    );
    expect(screen.getByLabelText("IMAP 主机")).toHaveValue("imap.my-selfhosted.org");
    expect(screen.getByLabelText("SMTP 主机")).toHaveValue("smtp.my-selfhosted.org");
  });

  it("creates account, clears secret immediately, leaks zero storage, refreshes accounts, and triggers initial sync", async () => {
    const user = userEvent.setup();
    const base = new BrowserMockTransport();
    const triggerSyncSpy = vi.spyOn(base, "triggerAccountSync");
    const createAccountSpy = vi.spyOn(base, "createAccount");
    const secretCode = "NE163-AUTH-SECRET-778899";

    const { onOpenChange, onAccountCreated, queryClient } = renderDialog(base);
    const invalidateSpy = vi.spyOn(queryClient, "invalidateQueries");

    await user.type(screen.getByLabelText("邮箱地址"), "demo@163.com");
    await screen.findByText("RFC 2971 ID 兼容");

    const secretInput = screen.getByLabelText("客户端授权码");
    expect(secretInput).toHaveAttribute("type", "password");
    expect(secretInput).toHaveAttribute("autocomplete", "new-password");
    await user.type(secretInput, secretCode);

    await user.click(screen.getByRole("button", { name: "确认添加并同步" }));

    await waitFor(() => {
      expect(createAccountSpy).toHaveBeenCalledTimes(1);
    });
    expect(createAccountSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        email: "demo@163.com",
        providerId: "netease_163",
        authMode: "appPassword",
        secret: secretCode,
      }),
    );

    // Zero plaintext red line: input cleared, dialog closed, nothing in web storage or MutationCache
    await waitFor(() => {
      expect(onOpenChange).toHaveBeenCalledWith(false);
    });
    expect(onAccountCreated).toHaveBeenCalledWith(
      expect.objectContaining({ email: "demo@163.com" }),
    );
    expect(screen.getByLabelText("客户端授权码")).toHaveValue("");
    expect(JSON.stringify(window.localStorage)).not.toContain(secretCode);
    expect(JSON.stringify(window.sessionStorage)).not.toContain(secretCode);

    const mutations = queryClient.getMutationCache().getAll();
    expect(JSON.stringify(mutations.map((m) => m.state))).not.toContain(secretCode);

    // Refreshes accounts list and triggers initial account sync for created account
    expect(invalidateSpy).toHaveBeenCalled();
    await waitFor(() => {
      expect(triggerSyncSpy).toHaveBeenCalledWith({
        accountId: expect.stringContaining("demo-163"),
      });
    });
  });

  it("sanitizes create_account failures so plaintext secret is never echoed in UI or MutationCache", async () => {
    const user = userEvent.setup();
    const leakedSecret = "SUPER-SECRET-AUTH-CODE-4242";
    const base = new BrowserMockTransport();
    vi.spyOn(base, "createAccount").mockRejectedValueOnce(
      new Error(`IMAP LOGIN failed for token ${leakedSecret} on imap.163.com`),
    );

    const { queryClient } = renderDialog(base);

    await user.type(screen.getByLabelText("邮箱地址"), "fail@163.com");
    await screen.findByText("网易 163 邮箱");
    await user.type(screen.getByLabelText("客户端授权码"), leakedSecret);
    await user.click(screen.getByRole("button", { name: "确认添加并同步" }));

    const alert = await screen.findByText(/IMAP LOGIN failed for token \[已脱敏\]/);
    expect(alert).toBeInTheDocument();
    expect(document.body.textContent).not.toContain(leakedSecret);

    const mutationErrors = queryClient
      .getMutationCache()
      .getAll()
      .map((item) => item.state.error?.message ?? "");
    expect(mutationErrors.join(" ")).not.toContain(leakedSecret);
  });

  it("R2a: updates auto-filled displayName when switching email without manual edits", async () => {
    const user = userEvent.setup();
    renderDialog();

    const emailInput = screen.getByLabelText("邮箱地址");
    const displayNameInput = screen.getByLabelText("账号显示名称");

    await user.type(emailInput, "demo@163.com");
    await screen.findByText("RFC 2971 ID 兼容");
    await waitFor(() => {
      expect(displayNameInput).toHaveValue("网易 163 邮箱");
    });

    // Switch email to QQ without manually editing displayName -> displayName updates to QQ
    await user.clear(emailInput);
    await user.type(emailInput, "123456@qq.com");
    await screen.findByText("QQ 邮箱");
    await waitFor(() => {
      expect(displayNameInput).toHaveValue("QQ 邮箱");
    });
  });

  it("R2b: omits stale previous providerId and IMAP/SMTP hosts when submitting before new detection finishes", async () => {
    const user = userEvent.setup();
    const base = new BrowserMockTransport();
    const createAccountSpy = vi.spyOn(base, "createAccount");
    const realDetect = base.detectMailProvider.bind(base);

    let resolveSecondDetect!: (value: Awaited<ReturnType<typeof realDetect>>) => void;
    vi.spyOn(base, "detectMailProvider").mockImplementation((input) => {
      if (input.email === "123456@qq.com") {
        return new Promise((resolve) => {
          resolveSecondDetect = resolve;
        });
      }
      return realDetect(input);
    });

    renderDialog(base);

    const emailInput = screen.getByLabelText("邮箱地址");
    await user.type(emailInput, "demo@163.com");
    await screen.findByText("RFC 2971 ID 兼容");

    await user.type(screen.getByLabelText("客户端授权码"), "QQ-AUTH-CODE-123456");

    // Switch email to QQ and submit immediately before QQ detection resolves
    await user.clear(emailInput);
    await user.type(emailInput, "123456@qq.com");
    await user.click(screen.getByRole("button", { name: "确认添加并同步" }));

    await waitFor(() => {
      expect(createAccountSpy).toHaveBeenCalledTimes(1);
    });

    const submitted = createAccountSpy.mock.calls[0]?.[0];
    expect(submitted?.email).toBe("123456@qq.com");
    expect(submitted?.providerId).toBeUndefined();
    expect(submitted?.imapHost).toBeUndefined();
    expect(submitted?.imapPort).toBeUndefined();
    expect(submitted?.smtpHost).toBeUndefined();
    expect(submitted?.smtpPort).toBeUndefined();

    // Resolve dangling promise cleanly if triggered
    resolveSecondDetect?.(await realDetect({ email: "123456@qq.com" }));
  });

  it("R3: completely unmounts and resets form & secret when externally toggled open=false then reopened", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const queryClient = createTestQueryClient();

    const { rerender } = render(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <AddAccountDialog open onOpenChange={vi.fn()} />
      </AppProviders>,
    );

    await user.type(screen.getByLabelText("邮箱地址"), "demo@163.com");
    await user.type(screen.getByLabelText("客户端授权码"), "EPHEMERAL-SECRET-9999");
    expect(screen.getByLabelText("客户端授权码")).toHaveValue("EPHEMERAL-SECRET-9999");

    // Externally close dialog -> AddAccountForm unmounts
    rerender(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <AddAccountDialog open={false} onOpenChange={vi.fn()} />
      </AppProviders>,
    );
    expect(screen.queryByLabelText("客户端授权码")).not.toBeInTheDocument();

    // Reopen dialog -> completely fresh empty form
    rerender(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <AddAccountDialog open onOpenChange={vi.fn()} />
      </AppProviders>,
    );
    expect(screen.getByLabelText("邮箱地址")).toHaveValue("");
    expect(screen.getByLabelText("客户端授权码")).toHaveValue("");
  });

  it("Nit #4 & #5: wires aria-describedby on port validation errors and invalidates credentials query on account creation", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const { queryClient } = renderDialog(transport);
    const invalidateSpy = vi.spyOn(queryClient, "invalidateQueries");

    await user.type(screen.getByLabelText("邮箱地址"), "demo@163.com");
    await screen.findByText("RFC 2971 ID 兼容");
    await user.type(screen.getByLabelText("客户端授权码"), "AUTH-PORT-TEST-1122");

    // Open advanced config and enter invalid port
    await user.click(
      screen.getByRole("button", { name: /高级配置（认证模式与自定义 IMAP \/ SMTP）/ }),
    );
    const imapPortInput = screen.getByLabelText("IMAP 端口");
    await user.clear(imapPortInput);
    await user.type(imapPortInput, "99999");
    await user.click(screen.getByRole("button", { name: "确认添加并同步" }));

    const portError = await screen.findByText("IMAP 端口需为 1–65535 的整数");
    expect(portError.id).toBeTruthy();
    expect(imapPortInput).toHaveAttribute("aria-describedby", portError.id);

    // Fix port and submit -> verifies credentials query key is invalidated
    await user.clear(imapPortInput);
    await user.type(imapPortInput, "993");
    await user.click(screen.getByRole("button", { name: "确认添加并同步" }));

    await waitFor(() => {
      expect(invalidateSpy).toHaveBeenCalledWith({
        queryKey: ["tuulik", "credentials"],
      });
    });
  });
});
