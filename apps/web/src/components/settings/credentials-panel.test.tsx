import { QueryClient } from "@tanstack/react-query";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import {
  BrowserMockTransport,
  DEFAULT_MOCK_ACCOUNTS,
  DEFAULT_MOCK_AI_ROUTING,
  DEFAULT_MOCK_APPROVALS,
  DEFAULT_MOCK_CATEGORIES,
  DEFAULT_MOCK_CREDENTIALS,
  DEFAULT_MOCK_DAEMON_STATUS,
  type CredentialSummary,
  type TuulikTransport,
} from "@/services/transport";
import { CredentialsPanel } from "./credentials-panel";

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

function createTransportStub(overrides: Partial<TuulikTransport> = {}): TuulikTransport {
  return {
    mode: "tauri",
    getDaemonStatus: vi.fn().mockResolvedValue(DEFAULT_MOCK_DAEMON_STATUS),
    listAccounts: vi.fn().mockResolvedValue(DEFAULT_MOCK_ACCOUNTS),
    listCategories: vi.fn().mockResolvedValue(DEFAULT_MOCK_CATEGORIES),
    listPendingApprovals: vi.fn().mockResolvedValue(DEFAULT_MOCK_APPROVALS),
    getAiRoutingStatus: vi.fn().mockResolvedValue(DEFAULT_MOCK_AI_ROUTING),
    listCredentials: vi.fn().mockResolvedValue(DEFAULT_MOCK_CREDENTIALS),
    saveCredential: vi.fn().mockResolvedValue(DEFAULT_MOCK_CREDENTIALS[0]),
    deleteCredential: vi.fn().mockResolvedValue({ deleted: true }),
    ...overrides,
  };
}

function renderCredentialsPanel(
  transport: TuulikTransport = new BrowserMockTransport(),
  queryClient: QueryClient = createTestQueryClient(),
) {
  return {
    queryClient,
    ...render(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <CredentialsPanel />
      </AppProviders>,
    ),
  };
}

describe("CredentialsPanel (JSO-377)", () => {
  beforeEach(() => {
    window.localStorage.clear();
    window.sessionStorage.clear();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("renders masked credential summaries including configured and unconfigured states", async () => {
    const fixtures: CredentialSummary[] = [
      ...DEFAULT_MOCK_CREDENTIALS,
      {
        id: "mail.qq.archive",
        label: "QQ 邮箱 IMAP 授权码",
        kind: "mailPassword",
        accountOrProvider: "284910382@qq.com",
        updatedAt: "2026-12-03T12:00:00+08:00",
        configured: false,
      },
    ];
    const transport = new BrowserMockTransport({ credentials: fixtures });

    renderCredentialsPanel(transport);

    const list = await screen.findByRole("list", { name: "已配置凭据列表" });
    expect(within(list).getByText("个人主邮箱 OAuth 令牌")).toBeInTheDocument();
    expect(within(list).getByText("mail.gmail.primary")).toBeInTheDocument();
    expect(within(list).getByText("邮箱 OAuth 令牌")).toBeInTheDocument();
    expect(within(list).getByText("alex.chen@gmail.com")).toBeInTheDocument();
    expect(within(list).getByText("OpenAI 直连 API Key")).toBeInTheDocument();
    expect(within(list).getByText("AI API Key")).toBeInTheDocument();
    expect(within(list).getAllByText("已安全加密").length).toBe(3);
    expect(within(list).getByText("未配置")).toBeInTheDocument();
  });

  it("displays loading skeleton, empty guidance, and error alert with retry", async () => {
    // 1. Loading state
    const neverResolving = new Promise<never>(() => {});
    const loadingTransport = createTransportStub({
      listCredentials: () => neverResolving,
    });
    const { unmount: unmountLoading } = renderCredentialsPanel(loadingTransport);
    await act(async () => {
      await Promise.resolve();
    });
    expect(screen.getByLabelText("凭据列表加载中")).toBeInTheDocument();
    unmountLoading();

    // 2. Empty state
    const emptyTransport = new BrowserMockTransport({ credentials: [] });
    const { unmount: unmountEmpty } = renderCredentialsPanel(emptyTransport);
    expect(await screen.findByText("尚未配置任何加密凭据")).toBeInTheDocument();
    unmountEmpty();

    // 3. Error state + retry
    const user = userEvent.setup();
    const listCredentials = vi
      .fn<() => Promise<CredentialSummary[]>>()
      .mockRejectedValueOnce(new Error("keystore daemon unavailable"))
      .mockResolvedValueOnce(DEFAULT_MOCK_CREDENTIALS);
    const errorTransport = createTransportStub({ listCredentials });

    renderCredentialsPanel(errorTransport);
    expect(await screen.findByText("凭据列表加载失败")).toBeInTheDocument();
    expect(screen.getByText("keystore daemon unavailable")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "重新加载" }));
    expect(await screen.findByText("个人主邮箱 OAuth 令牌")).toBeInTheDocument();
    expect(listCredentials).toHaveBeenCalledTimes(2);
  });

  it("validates trimmed non-empty fields with accessible aria attributes", async () => {
    const user = userEvent.setup();
    const saveCredential = vi.fn();
    const transport = createTransportStub({ saveCredential });

    renderCredentialsPanel(transport);
    await screen.findByRole("list", { name: "已配置凭据列表" });

    // Fill whitespace-only values to verify trim validation
    await user.type(screen.getByLabelText("凭据标识（ID）"), "   ");
    await user.type(screen.getByLabelText("显示名称"), "   ");
    await user.type(screen.getByLabelText("关联账号或 AI Provider"), "   ");
    await user.type(screen.getByLabelText("密钥内容"), "   ");
    await user.click(screen.getByRole("button", { name: "保存加密凭据" }));

    expect(saveCredential).not.toHaveBeenCalled();
    expect(screen.getByText("请输入凭据标识（ID）")).toBeInTheDocument();
    expect(screen.getByText("请输入凭据显示名称")).toBeInTheDocument();
    expect(screen.getByText("请输入关联邮箱账号或 AI Provider")).toBeInTheDocument();
    expect(screen.getByText("请输入密钥内容")).toBeInTheDocument();

    const idInput = screen.getByLabelText("凭据标识（ID）");
    expect(idInput).toHaveAttribute("aria-invalid", "true");
    expect(idInput).toHaveAttribute("aria-describedby");
    expect(screen.getByLabelText("密钥内容")).toHaveAttribute("aria-invalid", "true");
  });

  it("submits new credential with pending guard, clears secret immediately, and leaks zero plaintext anywhere", async () => {
    const user = userEvent.setup();
    const secretPlaintext = "sk-super-secret-plaintext-884129";

    const logSpy = vi.spyOn(console, "log").mockImplementation(() => {});
    const infoSpy = vi.spyOn(console, "info").mockImplementation(() => {});
    const warnSpy = vi.spyOn(console, "warn").mockImplementation(() => {});
    const errorSpy = vi.spyOn(console, "error").mockImplementation(() => {});
    const debugSpy = vi.spyOn(console, "debug").mockImplementation(() => {});

    let resolveSave!: (value: CredentialSummary) => void;
    const baseTransport = new BrowserMockTransport();
    const saveSpy = vi.fn((input) => {
      return new Promise<CredentialSummary>((resolve) => {
        resolveSave = (summary) => resolve(summary);
        void baseTransport.saveCredential(input).then((summary) => {
          // Hold resolution so we can assert loading disabled state first
          (resolveSave as unknown as { pendingSummary?: CredentialSummary }).pendingSummary =
            summary;
        });
      });
    });

    const transport: TuulikTransport = {
      mode: "browser-mock",
      getDaemonStatus: () => baseTransport.getDaemonStatus(),
      listAccounts: () => baseTransport.listAccounts(),
      listCategories: () => baseTransport.listCategories(),
      listPendingApprovals: () => baseTransport.listPendingApprovals(),
      getAiRoutingStatus: () => baseTransport.getAiRoutingStatus(),
      listCredentials: () => baseTransport.listCredentials(),
      saveCredential: saveSpy,
      deleteCredential: (input) => baseTransport.deleteCredential(input),
    };

    const { queryClient } = renderCredentialsPanel(transport);
    await screen.findByRole("list", { name: "已配置凭据列表" });

    const secretInput = screen.getByLabelText("密钥内容");
    expect(secretInput).toHaveAttribute("type", "password");
    expect(secretInput).toHaveAttribute("autocomplete", "new-password");
    expect(secretInput).toHaveAttribute("spellcheck", "false");

    await user.type(screen.getByLabelText("凭据标识（ID）"), "ai.deepseek.chat");
    await user.type(screen.getByLabelText("显示名称"), "DeepSeek 对话密钥");
    await user.selectOptions(screen.getByLabelText("凭据类型"), "aiApiKey");
    await user.type(screen.getByLabelText("关联账号或 AI Provider"), "DeepSeek API");
    await user.type(secretInput, secretPlaintext);

    await user.click(screen.getByRole("button", { name: "保存加密凭据" }));

    // In-flight disabled guard prevents duplicate submission
    const pendingButton = await screen.findByRole("button", { name: "正在安全保存..." });
    expect(pendingButton).toBeDisabled();
    expect(saveSpy).toHaveBeenCalledTimes(1);

    // Ensure MutationCache never holds the plaintext secret even while in-flight
    const inFlightMutationDump = JSON.stringify(
      queryClient.getMutationCache().getAll().map((m) => m.state),
    );
    expect(inFlightMutationDump).not.toContain(secretPlaintext);

    // Finish the save operation
    await waitFor(() => {
      expect(
        (resolveSave as unknown as { pendingSummary?: CredentialSummary }).pendingSummary,
      ).toBeDefined();
    });
    const summary = (resolveSave as unknown as { pendingSummary: CredentialSummary })
      .pendingSummary;
    await act(async () => {
      resolveSave(summary);
      await Promise.resolve();
    });

    // Secret input must be cleared immediately and list refreshed with masked item
    await waitFor(() => {
      expect(screen.getByLabelText("密钥内容")).toHaveValue("");
    });
    expect(await screen.findByText("DeepSeek 对话密钥")).toBeInTheDocument();
    expect(screen.getByText("ai.deepseek.chat")).toBeInTheDocument();
    expect(await screen.findByText("凭据已安全保存")).toBeInTheDocument();

    // Zero plaintext leaks across DOM, storage, QueryCache, MutationCache, and console
    expect(document.body.innerHTML).not.toContain(secretPlaintext);
    expect(JSON.stringify(window.localStorage)).not.toContain(secretPlaintext);
    expect(JSON.stringify(window.sessionStorage)).not.toContain(secretPlaintext);
    expect(
      JSON.stringify(queryClient.getQueryCache().getAll().map((q) => q.state.data)),
    ).not.toContain(secretPlaintext);
    expect(
      JSON.stringify(queryClient.getMutationCache().getAll().map((m) => m.state)),
    ).not.toContain(secretPlaintext);

    for (const spy of [logSpy, infoSpy, warnSpy, errorSpy, debugSpy]) {
      const output = spy.mock.calls.map((call) => call.join(" ")).join("\n");
      expect(output).not.toContain(secretPlaintext);
    }
  });

  it("populates metadata for updating an existing credential while keeping secret empty", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();

    renderCredentialsPanel(transport);
    await screen.findByRole("list", { name: "已配置凭据列表" });

    await user.click(screen.getByRole("button", { name: "更新凭据 网易 163 IMAP 授权码" }));

    expect(screen.getByLabelText("凭据标识（ID）")).toHaveValue("mail.netease163.billing");
    expect(screen.getByLabelText("凭据标识（ID）")).toHaveAttribute("readonly");
    expect(screen.getByLabelText("显示名称")).toHaveValue("网易 163 IMAP 授权码");
    expect(screen.getByLabelText("关联账号或 AI Provider")).toHaveValue("alex_ops@163.com");
    expect(screen.getByLabelText("密钥内容")).toHaveValue("");
    expect(screen.getByText(/正在覆盖更新凭据「网易 163 IMAP 授权码」/)).toBeInTheDocument();

    await user.clear(screen.getByLabelText("显示名称"));
    await user.type(screen.getByLabelText("显示名称"), "网易 163 轮换授权码");
    await user.type(screen.getByLabelText("密钥内容"), "rotated-app-pass-9182");
    await user.click(screen.getByRole("button", { name: "覆盖更新凭据" }));

    expect(await screen.findByText("网易 163 轮换授权码")).toBeInTheDocument();
    expect(screen.getByLabelText("密钥内容")).toHaveValue("");
    expect(document.body.innerHTML).not.toContain("rotated-app-pass-9182");
  });

  it("sanitizes save errors so plaintext secrets are never echoed in alerts or toasts", async () => {
    const user = userEvent.setup();
    const leakedSecret = "sk-must-never-echo-4499";
    const transport = createTransportStub({
      saveCredential: vi
        .fn()
        .mockRejectedValue(new Error(`Keychain rejected value: ${leakedSecret}`)),
    });

    renderCredentialsPanel(transport);
    await screen.findByRole("list", { name: "已配置凭据列表" });

    await user.type(screen.getByLabelText("凭据标识（ID）"), "ai.test.fail");
    await user.type(screen.getByLabelText("显示名称"), "测试失败密钥");
    await user.type(screen.getByLabelText("关联账号或 AI Provider"), "OpenAI");
    await user.type(screen.getByLabelText("密钥内容"), leakedSecret);
    await user.click(screen.getByRole("button", { name: "保存加密凭据" }));

    expect(await screen.findByText("保存凭据失败")).toBeInTheDocument();
    expect(screen.getByText("Keychain rejected value: [已脱敏]")).toBeInTheDocument();
    expect(document.body.textContent).not.toContain(leakedSecret);
    // Retains editing context so user can fix/retry without re-entering metadata
    expect(screen.getByLabelText("凭据标识（ID）")).toHaveValue("ai.test.fail");
    expect(screen.getByLabelText("显示名称")).toHaveValue("测试失败密钥");
  });

  it("requires secondary confirmation before deleting a credential and handles cancel, confirm, and failure", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();

    renderCredentialsPanel(transport);
    const list = await screen.findByRole("list", { name: "已配置凭据列表" });
    expect(within(list).getByText("OpenAI 直连 API Key")).toBeInTheDocument();

    // Open dialog and cancel -> item stays intact
    await user.click(screen.getByRole("button", { name: "删除凭据 OpenAI 直连 API Key" }));
    const dialog = await screen.findByRole("alertdialog");
    expect(within(dialog).getByText("确认删除凭据")).toBeInTheDocument();
    expect(within(dialog).getByText("ai.openai.generative")).toBeInTheDocument();

    await user.click(within(dialog).getByRole("button", { name: "取消" }));
    await waitFor(() => {
      expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    });
    expect(within(list).getByText("OpenAI 直连 API Key")).toBeInTheDocument();

    // Open dialog and confirm -> item removed
    await user.click(screen.getByRole("button", { name: "删除凭据 OpenAI 直连 API Key" }));
    const confirmDialog = await screen.findByRole("alertdialog");
    await user.click(within(confirmDialog).getByRole("button", { name: "确认删除" }));

    await waitFor(() => {
      expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    });
    await waitFor(() => {
      expect(within(list).queryByText("OpenAI 直连 API Key")).not.toBeInTheDocument();
    });
    expect(await screen.findByText("凭据已删除")).toBeInTheDocument();
  });

  it("displays an error alert inside the confirmation dialog when deletion fails", async () => {
    const user = userEvent.setup();
    const transport = createTransportStub({
      deleteCredential: vi.fn().mockRejectedValue(new Error("OS keychain locked")),
    });

    renderCredentialsPanel(transport);
    await screen.findByRole("list", { name: "已配置凭据列表" });

    await user.click(screen.getByRole("button", { name: "删除凭据 个人主邮箱 OAuth 令牌" }));
    const dialog = await screen.findByRole("alertdialog");
    await user.click(within(dialog).getByRole("button", { name: "确认删除" }));

    expect(await within(dialog).findByText("删除失败")).toBeInTheDocument();
    expect(within(dialog).getByText("OS keychain locked")).toBeInTheDocument();
  });
});
