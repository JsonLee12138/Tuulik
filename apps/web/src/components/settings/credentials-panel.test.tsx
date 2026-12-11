import { QueryClient } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import { sanitizeCredentialError, useSaveCredential } from "@/services/queries/credentials";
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
  const mock = new BrowserMockTransport();
  return {
    mode: "tauri",
    getDaemonStatus: vi.fn().mockResolvedValue(DEFAULT_MOCK_DAEMON_STATUS),
    listAccounts: vi.fn().mockResolvedValue(DEFAULT_MOCK_ACCOUNTS),
    listCategories: vi.fn().mockResolvedValue(DEFAULT_MOCK_CATEGORIES),
    createCategory: vi.fn((input) => mock.createCategory(input)),
    updateCategory: vi.fn((input) => mock.updateCategory(input)),
    deleteCategory: vi.fn((input) => mock.deleteCategory(input)),
    listPendingApprovals: vi.fn().mockResolvedValue(DEFAULT_MOCK_APPROVALS),
    getAiRoutingStatus: vi.fn().mockResolvedValue(DEFAULT_MOCK_AI_ROUTING),
    listCredentials: vi.fn().mockResolvedValue(DEFAULT_MOCK_CREDENTIALS),
    saveCredential: vi.fn().mockResolvedValue(DEFAULT_MOCK_CREDENTIALS[0]),
    deleteCredential: vi.fn().mockResolvedValue({ deleted: true }),
    copyCredentialSecret: vi.fn((input) => mock.copyCredentialSecret(input)),
    detectMailProvider: vi.fn((input) => mock.detectMailProvider(input)),
    createAccount: vi.fn((input) => mock.createAccount(input)),
    triggerAccountSync: vi.fn((input) => mock.triggerAccountSync(input)),
    listMessages: vi.fn((input) => mock.listMessages(input)),
    searchMessages: vi.fn((input) => mock.searchMessages(input)),
    getMessageDetail: vi.fn((input) => mock.getMessageDetail(input)),
    markMessageRead: vi.fn((input) => mock.markMessageRead(input)),
    getAiConfig: vi.fn(() => mock.getAiConfig()),
    saveAiConfig: vi.fn((input) => mock.saveAiConfig(input)),
    probeAiSlot: vi.fn((input) => mock.probeAiSlot(input)),
    listAiModels: vi.fn((input) => mock.listAiModels(input)),
    getAcpConfig: vi.fn(() => mock.getAcpConfig()),
    saveAcpConfig: vi.fn((input) => mock.saveAcpConfig(input)),
    probeAcpConnection: vi.fn((input) => mock.probeAcpConnection(input)),
    authenticateAcpAgent: vi.fn((input) => mock.authenticateAcpAgent(input)),
    listRules: vi.fn(() => mock.listRules()),
    markMessageTriage: vi.fn((input) => mock.markMessageTriage(input)),
    deleteRule: vi.fn((input) => mock.deleteRule(input)),
    getNotificationPolicy: vi.fn(() => mock.getNotificationPolicy()),
    saveNotificationPolicy: vi.fn((input) => mock.saveNotificationPolicy(input)),
    recordMessageBehavior: vi.fn((input) => mock.recordMessageBehavior(input)),
    getAnalysisStats: vi.fn((input) => mock.getAnalysisStats(input)),
    listDistillationRuns: vi.fn((input) => mock.listDistillationRuns(input)),
    runDistillation: vi.fn((input) => mock.runDistillation(input)),
    rollbackDistillationRun: vi.fn((input) => mock.rollbackDistillationRun(input)),
    updateUserProfilePrompt: vi.fn((input) =>
      mock.updateUserProfilePrompt(input),
    ),
    planCleanup: vi.fn((input) => mock.planCleanup(input)),
    executeCleanup: vi.fn((input) => mock.executeCleanup(input)),
    resolveApprovalBatch: vi.fn((input) => mock.resolveApprovalBatch(input)),
    unsubscribeSender: vi.fn((input) => mock.unsubscribeSender(input)),
    getFolderCounts: vi.fn((input) => mock.getFolderCounts(input)),
    setMessageStarred: vi.fn((input) => mock.setMessageStarred(input)),
    restoreMessages: vi.fn((input) => mock.restoreMessages(input)),
    reportSpam: vi.fn((input) => mock.reportSpam(input)),
    markNotSpam: vi.fn((input) => mock.markNotSpam(input)),
    testAccountConnection: vi.fn((input) => mock.testAccountConnection(input)),
    startOAuthLogin: vi.fn((input) => mock.startOAuthLogin(input)),
    deleteAccount: vi.fn((input) => mock.deleteAccount(input)),
    getAutostartStatus: vi.fn(() => mock.getAutostartStatus()),
    setAutostartEnabled: vi.fn((input) => mock.setAutostartEnabled(input)),
    consumePendingNotificationTarget: vi.fn(() =>
      mock.consumePendingNotificationTarget(),
    ),
    getOsNotificationPermissionStatus: vi.fn(() =>
      mock.getOsNotificationPermissionStatus(),
    ),
    requestOsNotificationPermission: vi.fn(() =>
      mock.requestOsNotificationPermission(),
    ),
    openOsNotificationSettings: vi.fn(() => mock.openOsNotificationSettings()),
    sendQuickReply: vi.fn((input) => mock.sendQuickReply(input)),
    listDigestBatchMessages: vi.fn((input) =>
      mock.listDigestBatchMessages(input),
    ),
    getOutboundReply: vi.fn((input) => mock.getOutboundReply(input)),
    listFolderSyncStates: vi.fn((input) => mock.listFolderSyncStates(input)),
    copyMessageOtp: vi.fn((input) => mock.copyMessageOtp(input)),
    getApprovalPolicy: vi.fn(() => mock.getApprovalPolicy()),
    saveApprovalPolicy: vi.fn((input) => mock.saveApprovalPolicy(input)),
    listAuditLogs: vi.fn((input) => mock.listAuditLogs(input)),
    undoAuditAction: vi.fn((input) => mock.undoAuditAction(input)),
    getCliInstallStatus: vi.fn(() => mock.getCliInstallStatus()),
    installCliCommand: vi.fn(() => mock.installCliCommand()),
    uninstallCliCommand: vi.fn(() => mock.uninstallCliCommand()),
    consumePendingApprovalReview: vi.fn(() =>
      mock.consumePendingApprovalReview(),
    ),
    ...overrides,
  };
}

function renderCredentialsPanel(
  transport: TuulikTransport = new BrowserMockTransport(),
  queryClient: QueryClient = createTestQueryClient(),
  headingLevel: 2 | 3 = 2,
) {
  return {
    queryClient,
    ...render(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <CredentialsPanel headingLevel={headingLevel} />
      </AppProviders>,
    ),
  };
}

function assertNoSecretInMutationCache(queryClient: QueryClient, secret: string) {
  for (const mutation of queryClient.getMutationCache().getAll()) {
    expect(JSON.stringify(mutation.state)).not.toContain(secret);
    const errorMessage =
      mutation.state.error instanceof Error
        ? mutation.state.error.message
        : String(mutation.state.error ?? "");
    expect(errorMessage).not.toContain(secret);
  }
}

describe("sanitizeCredentialError", () => {
  it("preserves raw Tauri v2 string rejections and redacts plaintext secrets", () => {
    expect(sanitizeCredentialError("系统钥匙串已锁定")).toBe("系统钥匙串已锁定");
    expect(
      sanitizeCredentialError("写入失败: sk-raw-tauri-secret-1122", "sk-raw-tauri-secret-1122"),
    ).toBe("写入失败: [已脱敏]");
    expect(sanitizeCredentialError("   ", undefined, "默认兜底")).toBe("默认兜底");
    expect(sanitizeCredentialError(null, undefined, "默认兜底")).toBe("默认兜底");
  });

  it("redacts OAuth key=value and JSON secrets without corrupting natural-language diagnostics (JSO-414 #6)", () => {
    const kvInput =
      "failed: client_secret=cs-val-1&access_token=ya29.tok2&refresh_token=1//ref3&id_token=eyJ.a.b";
    const kvSanitized = sanitizeCredentialError(kvInput);
    expect(kvSanitized).toBe(
      "failed: client_secret=[已脱敏]&access_token=[已脱敏]&refresh_token=[已脱敏]&id_token=[已脱敏]",
    );

    const jsonInput =
      'upstream {"client_secret":"cs-json-1","access_token": "ya29.json2","refresh_token":"1//json3","id_token":"eyJ.json4"}';
    const jsonSanitized = sanitizeCredentialError(jsonInput);
    expect(jsonSanitized).not.toContain("cs-json-1");
    expect(jsonSanitized).not.toContain("ya29.json2");
    expect(jsonSanitized).not.toContain("1//json3");
    expect(jsonSanitized).not.toContain("eyJ.json4");
    expect(jsonSanitized).toContain('"client_secret":"[已脱敏]"');
    expect(jsonSanitized).toContain('"access_token":"[已脱敏]"');
    expect(jsonSanitized).toContain('"refresh_token":"[已脱敏]"');
    expect(jsonSanitized).toContain('"id_token":"[已脱敏]"');

    // Must preserve natural-language OAuth diagnostics intact.
    expect(sanitizeCredentialError("invalid token: expired")).toBe(
      "invalid token: expired",
    );
    expect(
      sanitizeCredentialError("token endpoint HTTP 400 (invalid_client: bad)"),
    ).toBe("token endpoint HTTP 400 (invalid_client: bad)");
  });
});

describe("CredentialsPanel (JSO-377)", () => {
  beforeEach(() => {
    window.localStorage.clear();
    window.sessionStorage.clear();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("renders masked credential summaries and enforces semantic heading levels", async () => {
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

    const { unmount } = renderCredentialsPanel(transport, createTestQueryClient(), 2);

    const list = await screen.findByRole("list", { name: "已配置凭据列表" });
    expect(within(list).getByText("个人主邮箱 OAuth 令牌")).toBeInTheDocument();
    expect(within(list).getByText("mail.gmail.primary")).toBeInTheDocument();
    expect(within(list).getByText("邮箱 OAuth 令牌")).toBeInTheDocument();
    expect(within(list).getByText("alex.chen@gmail.com")).toBeInTheDocument();
    expect(within(list).getByText("OpenAI 直连 API Key")).toBeInTheDocument();
    expect(within(list).getByText("AI API Key")).toBeInTheDocument();
    expect(within(list).getAllByText("已安全加密").length).toBe(3);
    expect(within(list).getByText("未配置")).toBeInTheDocument();

    // Default headingLevel={2} renders real <h2> for both sections
    expect(screen.getByRole("heading", { level: 2, name: "已配置凭据" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { level: 2, name: "新增加密凭据" })).toBeInTheDocument();
    unmount();

    // headingLevel={3} renders real <h3> for Sheet context beneath <h2> SheetTitle
    renderCredentialsPanel(transport, createTestQueryClient(), 3);
    expect(await screen.findByRole("heading", { level: 3, name: "已配置凭据" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { level: 3, name: "新增加密凭据" })).toBeInTheDocument();
  });

  it("displays loading skeleton, empty guidance, and error alert with retry (including raw Tauri string errors)", async () => {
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

    // 3. Error state with raw Tauri v2 string rejection + retry
    const user = userEvent.setup();
    const listCredentials = vi
      .fn<() => Promise<CredentialSummary[]>>()
      .mockRejectedValueOnce("系统钥匙串已锁定")
      .mockResolvedValueOnce(DEFAULT_MOCK_CREDENTIALS);
    const errorTransport = createTransportStub({ listCredentials });

    renderCredentialsPanel(errorTransport);
    expect(await screen.findByText("凭据列表加载失败")).toBeInTheDocument();
    expect(screen.getByText("系统钥匙串已锁定")).toBeInTheDocument();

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

  it("submits new credential with synchronous double-submit guard, clears secret, and leaks zero plaintext", async () => {
    const user = userEvent.setup();
    const secretPlaintext = "sk-super-secret-plaintext-884129";

    const logSpy = vi.spyOn(console, "log").mockImplementation(() => {});
    const infoSpy = vi.spyOn(console, "info").mockImplementation(() => {});
    const warnSpy = vi.spyOn(console, "warn").mockImplementation(() => {});
    const errorSpy = vi.spyOn(console, "error").mockImplementation(() => {});
    const debugSpy = vi.spyOn(console, "debug").mockImplementation(() => {});

    let resolveSave!: (value: CredentialSummary) => void;
    let pendingSummary: CredentialSummary | undefined;
    const baseTransport = new BrowserMockTransport();
    const saveSpy = vi.fn((input) => {
      return new Promise<CredentialSummary>((resolve) => {
        resolveSave = resolve;
        void baseTransport.saveCredential(input).then((summary) => {
          pendingSummary = summary;
        });
      });
    });

    const transport: TuulikTransport = {
      mode: "browser-mock",
      getDaemonStatus: () => baseTransport.getDaemonStatus(),
      listAccounts: () => baseTransport.listAccounts(),
      listCategories: () => baseTransport.listCategories(),
      createCategory: (input) => baseTransport.createCategory(input),
      updateCategory: (input) => baseTransport.updateCategory(input),
      deleteCategory: (input) => baseTransport.deleteCategory(input),
      listPendingApprovals: () => baseTransport.listPendingApprovals(),
      getAiRoutingStatus: () => baseTransport.getAiRoutingStatus(),
      listCredentials: () => baseTransport.listCredentials(),
      saveCredential: saveSpy,
      deleteCredential: (input) => baseTransport.deleteCredential(input),
      copyCredentialSecret: (input) => baseTransport.copyCredentialSecret(input),
      detectMailProvider: (input) => baseTransport.detectMailProvider(input),
      createAccount: (input) => baseTransport.createAccount(input),
      triggerAccountSync: (input) => baseTransport.triggerAccountSync(input),
      listMessages: (input) => baseTransport.listMessages(input),
      searchMessages: (input) => baseTransport.searchMessages(input),
      getMessageDetail: (input) => baseTransport.getMessageDetail(input),
      markMessageRead: (input) => baseTransport.markMessageRead(input),
      getAiConfig: () => baseTransport.getAiConfig(),
      saveAiConfig: (input) => baseTransport.saveAiConfig(input),
      probeAiSlot: (input) => baseTransport.probeAiSlot(input),
      listAiModels: (input) => baseTransport.listAiModels(input),
      getAcpConfig: () => baseTransport.getAcpConfig(),
      saveAcpConfig: (input) => baseTransport.saveAcpConfig(input),
      probeAcpConnection: (input) => baseTransport.probeAcpConnection(input),
      authenticateAcpAgent: (input) => baseTransport.authenticateAcpAgent(input),
      listRules: () => baseTransport.listRules(),
      markMessageTriage: (input) => baseTransport.markMessageTriage(input),
      deleteRule: (input) => baseTransport.deleteRule(input),
      getNotificationPolicy: () => baseTransport.getNotificationPolicy(),
      saveNotificationPolicy: (input) => baseTransport.saveNotificationPolicy(input),
      recordMessageBehavior: (input) => baseTransport.recordMessageBehavior(input),
      getAnalysisStats: (input) => baseTransport.getAnalysisStats(input),
      listDistillationRuns: (input) => baseTransport.listDistillationRuns(input),
      runDistillation: (input) => baseTransport.runDistillation(input),
      rollbackDistillationRun: (input) =>
        baseTransport.rollbackDistillationRun(input),
      updateUserProfilePrompt: (input) =>
        baseTransport.updateUserProfilePrompt(input),
      planCleanup: (input) => baseTransport.planCleanup(input),
      executeCleanup: (input) => baseTransport.executeCleanup(input),
      resolveApprovalBatch: (input) => baseTransport.resolveApprovalBatch(input),
      unsubscribeSender: (input) => baseTransport.unsubscribeSender(input),
      getFolderCounts: (input) => baseTransport.getFolderCounts(input),
      setMessageStarred: (input) => baseTransport.setMessageStarred(input),
      restoreMessages: (input) => baseTransport.restoreMessages(input),
      reportSpam: (input) => baseTransport.reportSpam(input),
      markNotSpam: (input) => baseTransport.markNotSpam(input),
      testAccountConnection: (input) => baseTransport.testAccountConnection(input),
      startOAuthLogin: (input) => baseTransport.startOAuthLogin(input),
      deleteAccount: (input) => baseTransport.deleteAccount(input),
      getAutostartStatus: () => baseTransport.getAutostartStatus(),
      setAutostartEnabled: (input) => baseTransport.setAutostartEnabled(input),
      consumePendingNotificationTarget: () =>
        baseTransport.consumePendingNotificationTarget(),
      getOsNotificationPermissionStatus: () =>
        baseTransport.getOsNotificationPermissionStatus(),
      requestOsNotificationPermission: () =>
        baseTransport.requestOsNotificationPermission(),
      openOsNotificationSettings: () =>
        baseTransport.openOsNotificationSettings(),
      sendQuickReply: (input) => baseTransport.sendQuickReply(input),
      listDigestBatchMessages: (input) =>
        baseTransport.listDigestBatchMessages(input),
      getOutboundReply: (input) => baseTransport.getOutboundReply(input),
      listFolderSyncStates: (input) => baseTransport.listFolderSyncStates(input),
      copyMessageOtp: (input) => baseTransport.copyMessageOtp(input),
      getApprovalPolicy: () => baseTransport.getApprovalPolicy(),
      saveApprovalPolicy: (input) => baseTransport.saveApprovalPolicy(input),
      listAuditLogs: (input) => baseTransport.listAuditLogs(input),
      undoAuditAction: (input) => baseTransport.undoAuditAction(input),
      getCliInstallStatus: () => baseTransport.getCliInstallStatus(),
      installCliCommand: () => baseTransport.installCliCommand(),
      uninstallCliCommand: () => baseTransport.uninstallCliCommand(),
      consumePendingApprovalReview: () =>
        baseTransport.consumePendingApprovalReview(),
    };

    const { queryClient } = renderCredentialsPanel(transport);
    await screen.findByRole("list", { name: "已配置凭据列表" });

    const secretInput = screen.getByLabelText("密钥内容");
    expect(secretInput).toHaveAttribute("type", "password");
    expect(secretInput).toHaveAttribute("autocomplete", "new-password");
    expect(secretInput).toHaveAttribute("spellcheck", "false");

    await user.type(screen.getByLabelText("凭据标识（ID）"), "ai.deepseek.chat");
    await user.type(screen.getByLabelText("显示名称"), "DeepSeek 对话密钥");
    await user.click(screen.getByRole("combobox", { name: "凭据类型" }));
    await user.click(await screen.findByRole("option", { name: "AI API Key" }));
    await user.type(screen.getByLabelText("关联账号或 AI Provider"), "DeepSeek API");
    await user.type(secretInput, secretPlaintext);

    // Rapid double-submit before React flushes isSaving must only invoke transport once with intact secret
    const form = secretInput.closest("form");
    expect(form).not.toBeNull();
    fireEvent.submit(form!);
    fireEvent.submit(form!);

    const pendingButton = await screen.findByRole("button", { name: "正在安全保存..." });
    expect(pendingButton).toBeDisabled();
    expect(saveSpy).toHaveBeenCalledTimes(1);
    expect(saveSpy).toHaveBeenCalledWith({
      id: "ai.deepseek.chat",
      label: "DeepSeek 对话密钥",
      kind: "aiApiKey",
      accountOrProvider: "DeepSeek API",
      secret: secretPlaintext,
    });

    // Ensure MutationCache never holds the plaintext secret even while in-flight
    assertNoSecretInMutationCache(queryClient, secretPlaintext);

    await waitFor(() => {
      expect(pendingSummary).toBeDefined();
    });
    await act(async () => {
      resolveSave(pendingSummary!);
      await Promise.resolve();
    });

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
    assertNoSecretInMutationCache(queryClient, secretPlaintext);

    for (const spy of [logSpy, infoSpy, warnSpy, errorSpy, debugSpy]) {
      const output = spy.mock.calls.map((call) => call.join(" ")).join("\n");
      expect(output).not.toContain(secretPlaintext);
    }
  });

  it("isolates secrets via WeakMap and blocks concurrent overlapping useSaveCredential calls", async () => {
    let resolveFirst!: (summary: CredentialSummary) => void;
    const saveCredentialMock = vi.fn(
      () =>
        new Promise<CredentialSummary>((resolve) => {
          resolveFirst = resolve;
        }),
    );
    const transport = createTransportStub({ saveCredential: saveCredentialMock });
    let capturedSave!: ReturnType<typeof useSaveCredential>["saveCredential"];

    function Harness() {
      const { saveCredential } = useSaveCredential();
      capturedSave = saveCredential;
      return null;
    }

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <Harness />
      </AppProviders>,
    );

    const firstPromise = capturedSave({
      id: "mail.race.1",
      label: "First",
      kind: "mailPassword",
      accountOrProvider: "first@example.com",
      secret: "first-secret-value",
    });

    await expect(
      capturedSave({
        id: "mail.race.2",
        label: "Second",
        kind: "mailPassword",
        accountOrProvider: "second@example.com",
        secret: "second-secret-value",
      }),
    ).rejects.toThrow("凭据保存正在进行中");

    await waitFor(() => {
      expect(saveCredentialMock).toHaveBeenCalledTimes(1);
    });
    expect(saveCredentialMock).toHaveBeenCalledWith({
      id: "mail.race.1",
      label: "First",
      kind: "mailPassword",
      accountOrProvider: "first@example.com",
      secret: "first-secret-value",
    });

    await act(async () => {
      resolveFirst(DEFAULT_MOCK_CREDENTIALS[0]!);
      await firstPromise;
    });
  });

  it("populates metadata for update, resets password visibility across mode switches, and cancels rAF on unmount", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();

    const { unmount } = renderCredentialsPanel(transport);
    await screen.findByRole("list", { name: "已配置凭据列表" });

    // Reveal password in create mode
    await user.click(screen.getByRole("button", { name: "Show password" }));
    expect(screen.getByLabelText("密钥内容")).toHaveAttribute("type", "text");

    // Switching to edit mode must reset password visibility back to hidden
    await user.click(screen.getByRole("button", { name: "更新凭据 网易 163 IMAP 授权码" }));
    expect(screen.getByLabelText("密钥内容")).toHaveAttribute("type", "password");
    expect(screen.getByLabelText("凭据标识（ID）")).toHaveValue("mail.netease163.billing");
    expect(screen.getByLabelText("凭据标识（ID）")).toHaveAttribute("readonly");
    expect(screen.getByLabelText("显示名称")).toHaveValue("网易 163 IMAP 授权码");
    expect(screen.getByLabelText("关联账号或 AI Provider")).toHaveValue("alex_ops@163.com");
    expect(screen.getByLabelText("密钥内容")).toHaveValue("");
    expect(screen.getByText(/正在覆盖更新凭据「网易 163 IMAP 授权码」/)).toBeInTheDocument();

    // Reveal password in edit mode then cancel -> must reset back to hidden
    await user.click(screen.getByRole("button", { name: "Show password" }));
    expect(screen.getByLabelText("密钥内容")).toHaveAttribute("type", "text");
    await user.click(screen.getByRole("button", { name: "取消更新" }));
    expect(screen.getByLabelText("密钥内容")).toHaveAttribute("type", "password");

    // Re-enter edit mode and complete update
    await user.click(screen.getByRole("button", { name: "更新凭据 网易 163 IMAP 授权码" }));
    await user.clear(screen.getByLabelText("显示名称"));
    await user.type(screen.getByLabelText("显示名称"), "网易 163 轮换授权码");
    await user.type(screen.getByLabelText("密钥内容"), "rotated-app-pass-9182");
    await user.click(screen.getByRole("button", { name: "覆盖更新凭据" }));

    expect(await screen.findByText("网易 163 轮换授权码")).toBeInTheDocument();
    expect(screen.getByLabelText("密钥内容")).toHaveValue("");
    expect(document.body.innerHTML).not.toContain("rotated-app-pass-9182");

    // Verify requestAnimationFrame cleanup on unmount while edit focus rAF is pending
    const rafHandle = 4242;
    const rafSpy = vi.spyOn(window, "requestAnimationFrame").mockReturnValue(rafHandle);
    const cancelRafSpy = vi.spyOn(window, "cancelAnimationFrame").mockImplementation(() => {});

    await user.click(screen.getByRole("button", { name: "更新凭据 个人主邮箱 OAuth 令牌" }));
    expect(rafSpy).toHaveBeenCalled();
    unmount();
    expect(cancelRafSpy).toHaveBeenCalledWith(rafHandle);
  });

  it("sanitizes both Error and raw Tauri string save failures before they reach MutationCache", async () => {
    const user = userEvent.setup();
    const leakedSecret = "sk-must-never-echo-4499";
    const transport = createTransportStub({
      saveCredential: vi.fn().mockRejectedValue(`Keychain rejected value: ${leakedSecret}`),
    });

    const { queryClient } = renderCredentialsPanel(transport);
    await screen.findByRole("list", { name: "已配置凭据列表" });

    await user.type(screen.getByLabelText("凭据标识（ID）"), "ai.test.fail");
    await user.type(screen.getByLabelText("显示名称"), "测试失败密钥");
    await user.type(screen.getByLabelText("关联账号或 AI Provider"), "OpenAI");
    await user.type(screen.getByLabelText("密钥内容"), leakedSecret);
    await user.click(screen.getByRole("button", { name: "保存加密凭据" }));

    expect(await screen.findByText("保存凭据失败")).toBeInTheDocument();
    expect(screen.getByText("Keychain rejected value: [已脱敏]")).toBeInTheDocument();
    expect(document.body.textContent).not.toContain(leakedSecret);

    // Critical #1 regression check: MutationCache must NEVER store the raw secret in state or Error.message
    assertNoSecretInMutationCache(queryClient, leakedSecret);

    // Retains editing context so user can fix/retry without re-entering metadata
    expect(screen.getByLabelText("凭据标识（ID）")).toHaveValue("ai.test.fail");
    expect(screen.getByLabelText("显示名称")).toHaveValue("测试失败密钥");
  });

  it("requires secondary confirmation before deleting and distinguishes deleted=true vs deleted=false", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();

    const { unmount } = renderCredentialsPanel(transport);
    const list = await screen.findByRole("list", { name: "已配置凭据列表" });
    expect(within(list).getByText("OpenAI 直连 API Key")).toBeInTheDocument();

    // Cancel keeps item intact
    await user.click(screen.getByRole("button", { name: "删除凭据 OpenAI 直连 API Key" }));
    const dialog = await screen.findByRole("alertdialog");
    expect(within(dialog).getByText("确认删除凭据")).toBeInTheDocument();
    expect(within(dialog).getByText("ai.openai.generative")).toBeInTheDocument();

    await user.click(within(dialog).getByRole("button", { name: "取消" }));
    await waitFor(() => {
      expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    });
    expect(within(list).getByText("OpenAI 直连 API Key")).toBeInTheDocument();

    // Confirm removes item and shows deleted=true toast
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
    unmount();

    // deleted=false branch displays synced-missing notice instead of "凭据已删除"
    const alreadyMissingTransport = createTransportStub({
      deleteCredential: vi.fn().mockResolvedValue({ deleted: false }),
    });
    renderCredentialsPanel(alreadyMissingTransport);
    await screen.findByRole("list", { name: "已配置凭据列表" });

    await user.click(screen.getByRole("button", { name: "删除凭据 个人主邮箱 OAuth 令牌" }));
    const missingDialog = await screen.findByRole("alertdialog");
    await user.click(within(missingDialog).getByRole("button", { name: "确认删除" }));

    expect(await screen.findByText("凭据已不存在，列表已同步")).toBeInTheDocument();
  });

  it("displays raw Tauri string error inside confirmation dialog when deletion fails", async () => {
    const user = userEvent.setup();
    const transport = createTransportStub({
      deleteCredential: vi.fn().mockRejectedValue("OS keychain locked"),
    });

    renderCredentialsPanel(transport);
    await screen.findByRole("list", { name: "已配置凭据列表" });

    await user.click(screen.getByRole("button", { name: "删除凭据 个人主邮箱 OAuth 令牌" }));
    const dialog = await screen.findByRole("alertdialog");
    await user.click(within(dialog).getByRole("button", { name: "确认删除" }));

    expect(await within(dialog).findByText("删除失败")).toBeInTheDocument();
    expect(within(dialog).getByText("OS keychain locked")).toBeInTheDocument();
  });

  it("displays masked secret preview badge and triggers concealed copy without exposing plaintext", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const copySpy = vi.spyOn(transport, "copyCredentialSecret");

    renderCredentialsPanel(transport);
    const list = await screen.findByRole("list", { name: "已配置凭据列表" });
    expect(within(list).getByText("sk-p••••4a9z")).toBeInTheDocument();

    const copyBtn = within(list).getByRole("button", {
      name: "复制凭据 OpenAI 直连 API Key",
    });
    await user.click(copyBtn);

    await waitFor(() => {
      expect(copySpy).toHaveBeenCalledWith({ id: "ai.openai.generative" });
    });
    expect(await screen.findByText("已复制到剪贴板")).toBeInTheDocument();
  });
});
