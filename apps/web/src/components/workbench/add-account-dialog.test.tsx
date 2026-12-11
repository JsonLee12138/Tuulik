import { QueryClient } from "@tanstack/react-query";
import { render, screen, waitFor, within } from "@testing-library/react";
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

  it("silently detects 163, QQ, Gmail, and custom domains to auto-fill defaults without rendering detection card", async () => {
    const user = userEvent.setup();
    renderDialog();

    const emailInput = screen.getByLabelText("邮箱地址");
    const displayNameInput = screen.getByLabelText("账号显示名称");

    // 163.com -> silently auto-fills displayName, appPassword mode & IMAP/SMTP hosts without card
    await user.type(emailInput, "demo@163.com");
    await waitFor(() => {
      expect(displayNameInput).toHaveValue("网易 163 邮箱");
    });
    expect(screen.queryByLabelText("邮局自动识别结果")).not.toBeInTheDocument();
    expect(screen.queryByText("国内邮局")).not.toBeInTheDocument();
    expect(screen.queryByText("RFC 2971 ID 兼容")).not.toBeInTheDocument();
    expect(screen.getByLabelText("客户端授权码")).toBeInTheDocument();

    // qq.com -> silently switches displayName & QQ secret copy
    await user.clear(emailInput);
    await user.type(emailInput, "123456@qq.com");
    await waitFor(() => {
      expect(displayNameInput).toHaveValue("QQ 邮箱");
    });
    expect(screen.queryByLabelText("邮局自动识别结果")).not.toBeInTheDocument();
    expect(
      screen.getByText(/请填写 16 位邮箱授权码，而非 QQ 登录密码/),
    ).toBeInTheDocument();

    // gmail.com -> silently selects OAuth2 PKCE without rendering overseas/IMAP-SMTP hint card
    await user.clear(emailInput);
    await user.type(emailInput, "alice@gmail.com");
    await waitFor(() => {
      expect(displayNameInput).toHaveValue("Gmail");
    });
    expect(screen.queryByLabelText("邮局自动识别结果")).not.toBeInTheDocument();
    expect(screen.queryByText("海外邮局")).not.toBeInTheDocument();
    expect(screen.queryByText(/imap\.gmail\.com:993/)).not.toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "使用浏览器授权登录" }),
    ).toBeInTheDocument();

    // Custom domain -> silently fills custom IMAP/SMTP inputs in Advanced
    await user.clear(emailInput);
    await user.type(emailInput, "ops@my-selfhosted.org");
    await waitFor(() => {
      expect(displayNameInput).toHaveValue("自定义邮局 (my-selfhosted.org)");
    });
    expect(screen.queryByLabelText("邮局自动识别结果")).not.toBeInTheDocument();
    expect(screen.queryByText("自定义邮局")).not.toBeInTheDocument();

    await user.click(
      screen.getByRole("button", { name: /高级配置（认证模式与自定义 IMAP \/ SMTP）/ }),
    );
    expect(screen.getByLabelText("IMAP 主机")).toHaveValue("imap.my-selfhosted.org");
    expect(screen.getByLabelText("SMTP 主机")).toHaveValue("smtp.my-selfhosted.org");
  });

  it("creates account, clears secret immediately, leaks zero storage, and refreshes accounts without redundant frontend sync", async () => {
    const user = userEvent.setup();
    const base = new BrowserMockTransport();
    const triggerSyncSpy = vi.spyOn(base, "triggerAccountSync");
    const createAccountSpy = vi.spyOn(base, "createAccount");
    const secretCode = "NE163-AUTH-SECRET-778899";

    const { onOpenChange, onAccountCreated, queryClient } = renderDialog(base);
    const invalidateSpy = vi.spyOn(queryClient, "invalidateQueries");

    await user.type(screen.getByLabelText("邮箱地址"), "demo@163.com");
    await waitFor(() => {
      expect(screen.getByLabelText("账号显示名称")).toHaveValue("网易 163 邮箱");
    });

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

    // Refreshes accounts list without invoking redundant frontend triggerAccountSync (backend initiates sync directly)
    expect(invalidateSpy).toHaveBeenCalled();
    expect(triggerSyncSpy).not.toHaveBeenCalled();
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
    await waitFor(() => {
      expect(screen.getByLabelText("账号显示名称")).toHaveValue("网易 163 邮箱");
    });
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
    await waitFor(() => {
      expect(displayNameInput).toHaveValue("网易 163 邮箱");
    });

    // Switch email to QQ without manually editing displayName -> displayName updates to QQ
    await user.clear(emailInput);
    await user.type(emailInput, "123456@qq.com");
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
    await waitFor(() => {
      expect(screen.getByLabelText("账号显示名称")).toHaveValue("网易 163 邮箱");
    });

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
    await waitFor(() => {
      expect(screen.getByLabelText("账号显示名称")).toHaveValue("网易 163 邮箱");
    });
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

  it("renders 6 mainstream provider preset cards, dynamic auth modes, QQ/163 guidance & safe external links", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    renderDialog(transport);

    const presetGrid = screen.getByLabelText("主流服务商快捷卡片");
    expect(within(presetGrid).getByRole("button", { name: /Gmail/ })).toBeInTheDocument();
    expect(within(presetGrid).getByRole("button", { name: /Outlook/ })).toBeInTheDocument();
    expect(within(presetGrid).getByRole("button", { name: /QQ 邮箱/ })).toBeInTheDocument();
    expect(within(presetGrid).getByRole("button", { name: /网易 163/ })).toBeInTheDocument();
    expect(within(presetGrid).getByRole("button", { name: /iCloud/ })).toBeInTheDocument();
    expect(
      within(presetGrid).getByRole("button", { name: /企业邮 & 其他 IMAP/ }),
    ).toBeInTheDocument();

    // Click QQ preset -> switches auth mode to appPassword only, shows QQ guidance + email-guarded help button
    await user.click(within(presetGrid).getByRole("button", { name: /QQ 邮箱/ }));
    const authModesGroup = screen.getByRole("group", { name: "登录认证方式" });
    expect(within(authModesGroup).getAllByRole("button")).toHaveLength(1);
    expect(within(authModesGroup).getAllByRole("button")[0]).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    expect(
      screen.getByText(/请填写 16 位邮箱授权码，而非 QQ 登录密码/),
    ).toBeInTheDocument();
    const openExternalSpy = vi.spyOn(transport, "openExternalUrl");
    const helpBtn = screen.getByRole("button", { name: "获取授权指引" });
    await user.click(helpBtn);
    expect(openExternalSpy).not.toHaveBeenCalled();
    expect(
      (
        await screen.findAllByText(
          /请先填写邮箱地址，系统将自动识别邮局并打开对应的授权指引页面/,
        )
      ).length,
    ).toBeGreaterThanOrEqual(1);

    // Fill email -> clicking 获取授权指引 opens matched provider URL
    await user.type(screen.getByLabelText("邮箱地址"), "123456@qq.com");
    await user.click(screen.getByRole("button", { name: "获取授权指引" }));
    await waitFor(() => {
      expect(openExternalSpy).toHaveBeenCalledWith(
        expect.stringMatching(/^https:\/\/wx\.mail\.qq\.com\//),
      );
    });
    await user.clear(screen.getByLabelText("邮箱地址"));

    // Click Gmail preset -> dynamically shows oauth2Pkce + appPassword
    await user.click(within(presetGrid).getByRole("button", { name: /Gmail/ }));
    const gmailAuthButtons = within(authModesGroup).getAllByRole("button");
    expect(gmailAuthButtons).toHaveLength(2);
    expect(gmailAuthButtons[0]).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByText("通过系统默认浏览器完成授权登录。")).toBeInTheDocument();
    expect(screen.queryByText("OAuth2 PKCE 浏览器安全授权")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "获取授权指引" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "改用应用专用密码" })).not.toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "使用浏览器授权登录" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "复制授权地址" }),
    ).toBeInTheDocument();

    // Click Custom IMAP preset -> keeps Advanced Settings collapsed by default
    await user.click(
      within(presetGrid).getByRole("button", { name: /企业邮 & 其他 IMAP/ }),
    );
    expect(screen.queryByLabelText("IMAP 主机")).not.toBeInTheDocument();
    await user.click(
      screen.getByRole("button", { name: /高级配置（认证模式与自定义 IMAP \/ SMTP）/ }),
    );
    expect(screen.getByLabelText("IMAP 主机")).toBeInTheDocument();
    expect(screen.getByLabelText("SMTP 主机")).toBeInTheDocument();
  });

  it("completes Gmail OAuth2 PKCE browser flow and handles clientIdRequired override & appPassword fallback", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport({
      oauthClientIdRequiredProviders: ["outlook"],
    });
    const oauthSpy = vi.spyOn(transport, "startOAuthLogin");
    const createSpy = vi.spyOn(transport, "createAccount");

    // 1. Happy path: Gmail OAuth2 PKCE authorized
    const first = renderDialog(transport);
    const presetGrid = screen.getByLabelText("主流服务商快捷卡片");
    await user.click(within(presetGrid).getByRole("button", { name: /Gmail/ }));
    await user.click(screen.getByRole("button", { name: "使用浏览器授权登录" }));

    expect(await screen.findByText("浏览器授权已就绪")).toBeInTheDocument();
    expect(screen.getByText(/授权账号：alex\.new@gmail\.com/)).toBeInTheDocument();
    expect(document.body.textContent).not.toContain("OAuth2 authorization completed");
    expect(screen.getByLabelText("邮箱地址")).toHaveValue("alex.new@gmail.com");

    // Verify Query MutationCache has zero OAuth2 tokens before account creation/unmount
    const mutationsBeforeCreate = first.queryClient.getMutationCache().getAll();
    expect(mutationsBeforeCreate.length).toBeGreaterThan(0);
    const cacheDump = JSON.stringify(mutationsBeforeCreate.map((m) => m.state));
    expect(cacheDump).not.toContain("pkceVerified");
    expect(cacheDump).not.toContain("mock-access");
    expect(cacheDump).not.toContain("mock-refresh");
    for (const mutation of mutationsBeforeCreate) {
      const data = mutation.state.data as { tokenPayloadJson?: unknown } | undefined;
      if (data && "tokenPayloadJson" in data) {
        expect(data.tokenPayloadJson).toBeNull();
      }
    }

    await user.click(screen.getByRole("button", { name: "确认添加并同步" }));
    await waitFor(() => {
      expect(createSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          email: "alex.new@gmail.com",
          providerId: "gmail",
          authMode: "oauth2Pkce",
        }),
      );
    });
    expect(JSON.stringify(window.localStorage)).not.toContain("pkceVerified");
    first.unmount();

    // 2. clientIdRequired -> BYO Client ID/Secret retry succeeds & 1-click fallback works
    const second = renderDialog(transport);
    const grid2 = screen.getByLabelText("主流服务商快捷卡片");
    await user.click(within(grid2).getByRole("button", { name: /Outlook/ }));
    await user.type(screen.getByLabelText("邮箱地址"), "bob@outlook.com");
    await user.click(screen.getByRole("button", { name: "使用浏览器授权登录" }));

    expect(
      await screen.findByText("需要填写自备 OAuth2 Client ID"),
    ).toBeInTheDocument();

    const byoSecret = "BYO-CLIENT-SECRET-888";
    await user.type(screen.getByLabelText("OAuth2 Client ID"), "custom-client-id");
    await user.type(
      screen.getByLabelText("OAuth2 Client Secret（可选）"),
      byoSecret,
    );
    await user.click(
      screen.getByRole("button", { name: "使用自备凭据重试授权" }),
    );

    await waitFor(() => {
      expect(oauthSpy).toHaveBeenLastCalledWith(
        expect.objectContaining({
          providerId: "outlook",
          clientIdOverride: "custom-client-id",
          clientSecretOverride: byoSecret,
        }),
      );
    });
    expect(await screen.findByText("浏览器授权已就绪")).toBeInTheDocument();
    expect(document.body.textContent).not.toContain(byoSecret);

    const outlookCacheDump = JSON.stringify(
      second.queryClient.getMutationCache().getAll().map((m) => m.state),
    );
    expect(outlookCacheDump).not.toContain(byoSecret);
    expect(outlookCacheDump).not.toContain("pkceVerified");

    // Fallback via top auth mode toggle works even when clientIdRequired is shown
    await user.clear(screen.getByLabelText("邮箱地址"));
    await user.type(screen.getByLabelText("邮箱地址"), "byo-test@outlook.com");
    await user.click(screen.getByRole("button", { name: "使用浏览器授权登录" }));
    expect(
      await screen.findByText("需要填写自备 OAuth2 Client ID"),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "改用应用专用密码" }),
    ).not.toBeInTheDocument();
    await user.click(
      screen.getByRole("button", { name: "客户端授权码 / 应用密码" }),
    );
    expect(screen.getByLabelText("应用专用密码")).toBeInTheDocument();
  });

  it("blocks submission with explicit error when OAuth2 reports authorized without valid tokenPayloadJson", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const createSpy = vi.spyOn(transport, "createAccount");
    const oauthSpy = vi.spyOn(transport, "startOAuthLogin");
    oauthSpy.mockResolvedValueOnce({
      status: "authorized",
      email: "bad-token@gmail.com",
      accessTokenExpiresAt: "2026-12-04T12:00:00+08:00",
      tokenPayloadJson: null,
      message: "Missing payload",
    });

    renderDialog(transport);
    const presetGrid = screen.getByLabelText("主流服务商快捷卡片");
    await user.click(within(presetGrid).getByRole("button", { name: /Gmail/ }));
    await user.type(screen.getByLabelText("邮箱地址"), "bad-token@gmail.com");
    await user.type(screen.getByLabelText("账号显示名称"), "损坏令牌测试");
    await user.click(screen.getByRole("button", { name: "使用浏览器授权登录" }));

    expect(
      await screen.findByText(/浏览器授权未返回有效令牌负载/),
    ).toBeInTheDocument();
    expect(screen.queryByText("浏览器授权已就绪")).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "确认添加并同步" }));
    expect(createSpy).not.toHaveBeenCalled();

    // Whitespace-only tokenPayloadJson is also rejected
    oauthSpy.mockResolvedValueOnce({
      status: "authorized",
      email: "bad-token@gmail.com",
      accessTokenExpiresAt: "2026-12-04T12:00:00+08:00",
      tokenPayloadJson: "   \n  ",
      message: "Blank payload",
    });
    await user.click(screen.getByRole("button", { name: "使用浏览器授权登录" }));
    expect(
      await screen.findByText(/浏览器授权未返回有效令牌负载/),
    ).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "确认添加并同步" }));
    expect(createSpy).not.toHaveBeenCalled();
  });

  it("keeps clicked preset priority after email detection and clamps authMode after customizing advanced server port", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const createSpy = vi.spyOn(transport, "createAccount");

    // Scenario A: Type demo@163.com first, then click "企业邮 & 其他 IMAP" preset card
    const first = renderDialog(transport);
    await user.type(screen.getByLabelText("邮箱地址"), "demo@163.com");
    await waitFor(() => {
      expect(screen.getByLabelText("账号显示名称")).toHaveValue("网易 163 邮箱");
    });

    const presetGrid = screen.getByLabelText("主流服务商快捷卡片");
    await user.click(
      within(presetGrid).getByRole("button", { name: /企业邮 & 其他 IMAP/ }),
    );

    const authModesGroup = screen.getByRole("group", { name: "登录认证方式" });
    const buttons = within(authModesGroup).getAllByRole("button");
    expect(buttons).toHaveLength(2);
    expect(screen.getByRole("button", { name: /邮箱密码 \(TLS\)/ })).toHaveAttribute(
      "aria-pressed",
      "true",
    );

    await user.click(
      screen.getByRole("button", { name: /高级配置（认证模式与自定义 IMAP \/ SMTP）/ }),
    );
    await user.type(screen.getByLabelText("IMAP 主机"), "imap.corp.example.com");
    await user.type(screen.getByLabelText("SMTP 主机"), "smtp.corp.example.com");
    await user.type(screen.getByLabelText("邮箱密码"), "CORP-TLS-PASS-123");
    await user.click(screen.getByRole("button", { name: "确认添加并同步" }));

    await waitFor(() => {
      expect(createSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          email: "demo@163.com",
          providerId: "custom",
          authMode: "basicTls",
          imapHost: "imap.corp.example.com",
        }),
      );
    });
    first.unmount();

    // Scenario B: Select Gmail (oauth2Pkce), edit IMAP port in Advanced, then change email to 123456@qq.com
    renderDialog(transport);
    const grid2 = screen.getByLabelText("主流服务商快捷卡片");
    await user.click(within(grid2).getByRole("button", { name: /Gmail/ }));
    expect(
      screen.getByRole("button", { name: "使用浏览器授权登录" }),
    ).toBeInTheDocument();

    await user.click(
      screen.getByRole("button", { name: /高级配置（认证模式与自定义 IMAP \/ SMTP）/ }),
    );
    const imapPortInput = screen.getByLabelText("IMAP 端口");
    await user.clear(imapPortInput);
    await user.type(imapPortInput, "1993");

    await user.type(screen.getByLabelText("邮箱地址"), "123456@qq.com");
    await waitFor(() => {
      const group2 = screen.getByRole("group", { name: "登录认证方式" });
      expect(within(group2).getAllByRole("button")).toHaveLength(1);
    });
    expect(
      screen.getByRole("button", { name: /客户端授权码 \/ 应用密码/ }),
    ).toHaveAttribute("aria-pressed", "true");
    expect(screen.queryByRole("button", { name: "使用浏览器授权登录" })).not.toBeInTheDocument();
    expect(screen.getByLabelText("客户端授权码")).toBeInTheDocument();
    expect(screen.getByLabelText("IMAP 端口")).toHaveValue("1993");
  });

  it("runs pre-save connection test showing concise localized status without raw capabilities or secrets", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const testSpy = vi.spyOn(transport, "testAccountConnection");

    renderDialog(transport);

    await user.type(screen.getByLabelText("邮箱地址"), "demo@163.com");
    await waitFor(() => {
      expect(screen.getByLabelText("账号显示名称")).toHaveValue("网易 163 邮箱");
    });

    // Failed connection test with leaked secret sanitization & user-friendly error
    const badSecret = "INVALID-SECRET-3344";
    testSpy.mockRejectedValueOnce(
      new Error(`IMAP auth rejected with secret ${badSecret}`),
    );
    await user.type(screen.getByLabelText("客户端授权码"), badSecret);
    await user.click(screen.getByRole("button", { name: "测试连接" }));

    const failedStatus = await screen.findByLabelText("连接测试结果");
    expect(failedStatus).toHaveTextContent("连接失败");
    expect(failedStatus).toHaveTextContent(
      "无法连接到邮箱服务器，请检查邮箱地址、授权码或网络设置",
    );
    expect(failedStatus.textContent).not.toContain("IMAP auth rejected");
    expect(document.body.textContent).not.toContain(badSecret);

    // Fix secret -> succeeds with concise title, latency badge, and human-friendly message (no capabilities)
    const goodSecret = "VALID-163-CODE-5566";
    await user.clear(screen.getByLabelText("客户端授权码"));
    expect(screen.queryByLabelText("连接测试结果")).not.toBeInTheDocument();

    testSpy.mockResolvedValueOnce({
      ok: true,
      imapLatencyMs: 42,
      detectedCapabilities: [
        "IMAP4REV1",
        "APPENDLIMIT=52428800",
        "CONDSTORE",
        "ID (RFC 2971)",
        "IDLE",
      ],
      message: "Connected and authenticated to imap.gmail.com:993 via IMAP",
    });

    await user.type(screen.getByLabelText("客户端授权码"), goodSecret);
    await user.click(screen.getByRole("button", { name: "测试连接" }));

    const okStatus = await screen.findByLabelText("连接测试结果");
    expect(okStatus).toHaveTextContent("连接成功");
    expect(okStatus).toHaveTextContent("42 ms");
    expect(okStatus).toHaveTextContent("邮箱验证通过，可以添加账号");
    expect(okStatus.textContent).not.toContain("Connected and authenticated");
    expect(okStatus.textContent).not.toContain("IMAP4REV1");
    expect(okStatus.textContent).not.toContain("APPENDLIMIT");
    expect(okStatus.textContent).not.toContain("CONDSTORE");
    expect(okStatus.textContent).not.toContain("ID (RFC 2971)");
    expect(okStatus.textContent).not.toContain("IDLE");
    expect(JSON.stringify(okStatus.textContent)).not.toContain(goodSecret);

    // Non-throwing ok:false result also hides latency badge, capabilities, and raw server message
    testSpy.mockResolvedValueOnce({
      ok: false,
      imapLatencyMs: 99,
      detectedCapabilities: ["IMAP4REV1"],
      message: "IMAP authentication failed for raw host",
    });
    await user.click(screen.getByRole("button", { name: "测试连接" }));
    const resultFailedStatus = await screen.findByLabelText("连接测试结果");
    expect(resultFailedStatus).toHaveTextContent("连接失败");
    expect(resultFailedStatus).toHaveTextContent(
      "邮箱登录凭证已失效，请在设置中重新授权或更新密码",
    );
    expect(resultFailedStatus.textContent).not.toContain("99 ms");
    expect(resultFailedStatus.textContent).not.toContain("IMAP4REV1");
    expect(resultFailedStatus.textContent).not.toContain("IMAP authentication failed");
  });

  it("sanitizes rawResult.message from startOAuthLogin before storing in MutationCache (JSO-414 #7)", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport({
      oauthClientIdRequiredProviders: ["gmail"],
    });
    const secretOverride = "GOCSPX-RAW-RESULT-LEAK-9988";
    const startSpy = vi.spyOn(transport, "startOAuthLogin");
    startSpy
      .mockResolvedValueOnce({
        status: "clientIdRequired",
        email: null,
        accessTokenExpiresAt: null,
        tokenPayloadJson: null,
        message: "No OAuth2 Client ID configured for gmail",
      })
      .mockResolvedValueOnce({
        status: "failed",
        email: null,
        accessTokenExpiresAt: null,
        tokenPayloadJson: null,
        message: `token endpoint HTTP 401 (invalid_client: rejected ${secretOverride} access_token=ya29.raw-leak-11)`,
      });

    const { queryClient } = renderDialog(transport);
    const presetGrid = screen.getByLabelText("主流服务商快捷卡片");
    await user.click(within(presetGrid).getByRole("button", { name: /Gmail/ }));
    await user.click(screen.getByRole("button", { name: "使用浏览器授权登录" }));

    expect(
      await screen.findByText("需要填写自备 OAuth2 Client ID"),
    ).toBeInTheDocument();
    await user.type(
      screen.getByLabelText("OAuth2 Client ID"),
      "my-gmail-cid.apps.googleusercontent.com",
    );
    await user.type(
      screen.getByLabelText("OAuth2 Client Secret（Google 桌面端必填）"),
      secretOverride,
    );
    await user.click(
      screen.getByRole("button", { name: "使用自备凭据重试授权" }),
    );

    expect(await screen.findByText("浏览器授权未成功")).toBeInTheDocument();
    expect(document.body.textContent).not.toContain(secretOverride);
    expect(document.body.textContent).not.toContain("ya29.raw-leak-11");
    expect(document.body.textContent).toContain("token endpoint HTTP 401");
    expect(document.body.textContent).toContain("[已脱敏]");

    const cacheDump = JSON.stringify(
      queryClient.getMutationCache().getAll().map((m) => m.state),
    );
    expect(cacheDump).not.toContain(secretOverride);
    expect(cacheDump).not.toContain("ya29.raw-leak-11");
    expect(cacheDump).toContain("[已脱敏]");
  });

  it("keeps BYO panel open across failed/cancelled/catch, enforces Gmail secret validation on both buttons, supports retry & reset, and preserves Outlook label (JSO-414 #8)", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport({
      oauthClientIdRequiredProviders: ["gmail", "outlook"],
    });
    const startSpy = vi.spyOn(transport, "startOAuthLogin");
    startSpy
      // 1. Initial Gmail click -> clientIdRequired
      .mockResolvedValueOnce({
        status: "clientIdRequired",
        email: null,
        accessTokenExpiresAt: null,
        tokenPayloadJson: null,
        message: "No OAuth2 Client ID configured for gmail",
      })
      // 2. First BYO submit -> failed
      .mockResolvedValueOnce({
        status: "failed",
        email: null,
        accessTokenExpiresAt: null,
        tokenPayloadJson: null,
        message: "token endpoint HTTP 401 (invalid_client: wrong secret)",
      })
      // 3. Second BYO submit -> cancelled
      .mockResolvedValueOnce({
        status: "cancelled",
        email: null,
        accessTokenExpiresAt: null,
        tokenPayloadJson: null,
        message: "OAuth2 authorization cancelled by user",
      })
      // 4. Third BYO submit -> transport rejection (catch)
      .mockRejectedValueOnce(new Error("IPC timeout waiting for daemon"))
      // 5. Fourth BYO submit -> authorized
      .mockResolvedValueOnce({
        status: "authorized",
        email: "retry-ok@gmail.com",
        accessTokenExpiresAt: "2026-12-04T15:00:00+08:00",
        tokenPayloadJson: JSON.stringify({
          accessToken: "ya29.retry-ok",
          refreshToken: "1//retry-ok",
          expiresAtEpoch: 1_900_000_000,
          tokenType: "Bearer",
        }),
        message: "OAuth2 authorization completed for gmail",
      });

    const first = renderDialog(transport);
    const presetGrid = screen.getByLabelText("主流服务商快捷卡片");
    await user.click(within(presetGrid).getByRole("button", { name: /Gmail/ }));
    await user.click(screen.getByRole("button", { name: "使用浏览器授权登录" }));

    const clientIdInput = await screen.findByLabelText("OAuth2 Client ID");
    const secretInput = screen.getByLabelText(
      "OAuth2 Client Secret（Google 桌面端必填）",
    );
    await user.type(clientIdInput, "gmail-byo-cid");

    // Both top button and panel button block empty Gmail Client Secret and focus it.
    await user.click(screen.getByRole("button", { name: "使用浏览器授权登录" }));
    expect(startSpy).toHaveBeenCalledTimes(1);
    expect(
      await screen.findByText(/Google 桌面端自备凭据授权必须填写 OAuth2 Client Secret/),
    ).toBeInTheDocument();
    expect(document.activeElement).toBe(secretInput);

    await user.click(
      screen.getByRole("button", { name: "使用自备凭据重试授权" }),
    );
    expect(startSpy).toHaveBeenCalledTimes(1);
    expect(document.activeElement).toBe(secretInput);

    // Submit with secret -> failed: BYO panel stays visible, Client ID retained, Secret cleared.
    await user.type(secretInput, "bad-gmail-secret-1");
    await user.click(
      screen.getByRole("button", { name: "使用自备凭据重试授权" }),
    );
    expect(await screen.findByText("浏览器授权未成功")).toBeInTheDocument();
    expect(screen.getByLabelText("OAuth2 Client ID")).toHaveValue("gmail-byo-cid");
    expect(
      screen.getByLabelText("OAuth2 Client Secret（Google 桌面端必填）"),
    ).toHaveValue("");
    expect(
      screen.queryByRole("button", { name: "改用应用专用密码" }),
    ).not.toBeInTheDocument();

    // Re-enter secret -> cancelled: BYO panel stays visible, Secret cleared.
    await user.type(secretInput, "bad-gmail-secret-2");
    await user.click(
      screen.getByRole("button", { name: "使用自备凭据重试授权" }),
    );
    expect(await screen.findByText("浏览器授权已取消")).toBeInTheDocument();
    expect(screen.getByLabelText("OAuth2 Client ID")).toHaveValue("gmail-byo-cid");
    expect(secretInput).toHaveValue("");

    // Re-enter secret -> catch rejection: BYO panel STILL stays visible even when oauthState=null.
    await user.type(secretInput, "bad-gmail-secret-3");
    await user.click(screen.getByRole("button", { name: "使用浏览器授权登录" }));
    expect(
      await screen.findByText("IPC timeout waiting for daemon"),
    ).toBeInTheDocument();
    expect(screen.getByLabelText("OAuth2 Client ID")).toHaveValue("gmail-byo-cid");
    expect(secretInput).toHaveValue("");

    // Re-enter secret and retry -> succeeds!
    await user.type(secretInput, "good-gmail-secret-4");
    await user.click(
      screen.getByRole("button", { name: "使用自备凭据重试授权" }),
    );
    expect(await screen.findByText("浏览器授权已就绪")).toBeInTheDocument();
    expect(screen.getByLabelText("邮箱地址")).toHaveValue("retry-ok@gmail.com");

    // Reset button collapses BYO panel and clears Client ID override.
    await user.click(screen.getByRole("button", { name: "重置自备凭据" }));
    expect(screen.queryByLabelText("OAuth2 Client ID")).not.toBeInTheDocument();
    first.unmount();

    // Outlook preserves `OAuth2 Client Secret（可选）` label and allows empty Secret + msn.com alias.
    renderDialog(transport);
    const grid2 = screen.getByLabelText("主流服务商快捷卡片");
    await user.click(within(grid2).getByRole("button", { name: /Outlook/ }));
    const emailInput2 = screen.getByLabelText("邮箱地址");
    await user.click(emailInput2);
    await user.paste("alice@msn.com");
    await user.click(screen.getByRole("button", { name: "使用浏览器授权登录" }));

    expect(
      await screen.findByLabelText(
        "OAuth2 Client Secret（可选）",
        {},
        { timeout: 3000 },
      ),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/Microsoft 公共客户端请保持 Client Secret 留空/),
    ).toBeInTheDocument();
  });

  it("localizes provider presets, auth mode choices, and secret field guidance in en locale", async () => {
    const user = userEvent.setup();
    const { setAppLanguage } = await import("@/lib/i18n");
    let unmountDialog: (() => void) | undefined;
    try {
      setAppLanguage("en");
      const transport = new BrowserMockTransport();
      const rendered = renderDialog(transport);
      unmountDialog = rendered.unmount;

      const grid = screen.getByLabelText("Popular mail provider presets");
      const qqBtn = within(grid).getByRole("button", { name: /QQ Mail/ });
      expect(qqBtn).toBeInTheDocument();

      await user.click(qqBtn);
      expect(screen.getByLabelText("Display name")).toHaveValue("QQ Mail");
      expect(screen.getByLabelText("Client auth code")).toBeInTheDocument();
      expect(screen.getByText("QQ Mail authorization code")).toBeInTheDocument();
      expect(
        screen.getByRole("button", { name: "Auth code / App password" }),
      ).toBeInTheDocument();

      await user.type(screen.getByLabelText("Email address"), "demo@qq.com");
      await user.type(screen.getByLabelText("Client auth code"), "EN-TEST-AUTH-1234");
      await user.click(screen.getByRole("button", { name: "Test connection" }));
      const enStatus = await screen.findByLabelText("Connection test result");
      expect(enStatus).toHaveTextContent("Connection successful");
      expect(enStatus).toHaveTextContent("Verified and ready to add.");
    } finally {
      unmountDialog?.();
      setAppLanguage("zh-CN");
    }
  });

  it("starts silent OAuth (openBrowser=false) and copies auth URL on idle 复制授权地址 click", async () => {
    const { useDaemonEvents } = await import("@/hooks/use-daemon-events");
    function DaemonEventsBridge() {
      useDaemonEvents();
      return null;
    }

    const user = userEvent.setup();
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });

    const transport = new BrowserMockTransport({ delayMs: 80 });
    const startSpy = vi.spyOn(transport, "startOAuthLogin");
    const queryClient = createTestQueryClient();

    render(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <DaemonEventsBridge />
        <AddAccountDialog open onOpenChange={vi.fn()} onAccountCreated={vi.fn()} />
      </AppProviders>,
    );

    const presetGrid = screen.getByLabelText("主流服务商快捷卡片");
    await user.click(within(presetGrid).getByRole("button", { name: /Gmail/ }));
    await user.type(screen.getByLabelText("邮箱地址"), "copy.test@gmail.com");

    await user.click(screen.getByRole("button", { name: "复制授权地址" }));

    await waitFor(() => {
      expect(startSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          providerId: "gmail",
          emailHint: "copy.test@gmail.com",
          openBrowser: false,
        }),
      );
    });
    await waitFor(() => {
      expect(writeText).toHaveBeenCalledWith(
        expect.stringContaining("https://accounts.google.com/o/oauth2/v2/auth"),
      );
    });
    expect(
      (await screen.findAllByText("已复制授权地址")).length,
    ).toBeGreaterThanOrEqual(1);
    expect(await screen.findByText("浏览器授权已就绪")).toBeInTheDocument();
  });
});
