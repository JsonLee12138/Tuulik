import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  BrowserMockTransport,
  DEFAULT_MOCK_ACCOUNTS,
  DEFAULT_MOCK_AI_ROUTING,
  DEFAULT_MOCK_APPROVALS,
  DEFAULT_MOCK_CATEGORIES,
  DEFAULT_MOCK_CREDENTIALS,
  DEFAULT_MOCK_DAEMON_STATUS,
  TUULIK_COMMANDS,
  TauriTransport,
  createTuulikTransport,
  isTauriRuntime,
} from "./index";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

describe("Tuulik Transport Layer", () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  it("detects Tauri runtime strictly via __TAURI_INTERNALS__", () => {
    expect(isTauriRuntime(undefined)).toBe(false);
    expect(isTauriRuntime({})).toBe(false);
    expect(isTauriRuntime({ __TAURI_INTERNALS__: undefined })).toBe(false);
    expect(isTauriRuntime({ __TAURI_INTERNALS__: null })).toBe(false);
    expect(isTauriRuntime({ __TAURI_INTERNALS__: { invoke: () => {} } })).toBe(true);
  });

  it("auto-selects TauriTransport in Tauri runtime and BrowserMockTransport in browser", () => {
    const tauriTransport = createTuulikTransport({
      window: { __TAURI_INTERNALS__: {} },
    });
    expect(tauriTransport).toBeInstanceOf(TauriTransport);
    expect(tauriTransport.mode).toBe("tauri");

    const browserTransport = createTuulikTransport({
      window: {},
    });
    expect(browserTransport).toBeInstanceOf(BrowserMockTransport);
    expect(browserTransport.mode).toBe("browser-mock");
  });

  it("invokes all Day-1 and Day-2 Tauri command names with exact camelCase contract payloads", async () => {
    const savedCredential = {
      id: "ai.anthropic.primary",
      label: "Anthropic API Key",
      kind: "aiApiKey" as const,
      accountOrProvider: "Anthropic",
      updatedAt: "2026-12-03T16:00:00+08:00",
      configured: true,
    };

    const invoker = vi.fn(async (command: string) => {
      switch (command) {
        case TUULIK_COMMANDS.getDaemonStatus:
          return DEFAULT_MOCK_DAEMON_STATUS;
        case TUULIK_COMMANDS.listAccounts:
          return DEFAULT_MOCK_ACCOUNTS;
        case TUULIK_COMMANDS.listCategories:
          return DEFAULT_MOCK_CATEGORIES;
        case TUULIK_COMMANDS.listPendingApprovals:
          return DEFAULT_MOCK_APPROVALS;
        case TUULIK_COMMANDS.getAiRoutingStatus:
          return DEFAULT_MOCK_AI_ROUTING;
        case TUULIK_COMMANDS.listCredentials:
          return DEFAULT_MOCK_CREDENTIALS;
        case TUULIK_COMMANDS.saveCredential:
          return savedCredential;
        case TUULIK_COMMANDS.deleteCredential:
          return { deleted: true };
        default:
          throw new Error(`Unexpected command: ${command}`);
      }
    });

    const transport = new TauriTransport(
      invoker as <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>,
    );

    const [
      daemon,
      accounts,
      categories,
      approvals,
      aiRouting,
      credentials,
      saved,
      deleted,
    ] = await Promise.all([
      transport.getDaemonStatus(),
      transport.listAccounts(),
      transport.listCategories(),
      transport.listPendingApprovals(),
      transport.getAiRoutingStatus(),
      transport.listCredentials(),
      transport.saveCredential({
        id: "ai.anthropic.primary",
        label: "Anthropic API Key",
        kind: "aiApiKey",
        accountOrProvider: "Anthropic",
        secret: "sk-ant-test-value",
      }),
      transport.deleteCredential({ id: "ai.anthropic.primary" }),
    ]);

    expect(invoker).toHaveBeenCalledTimes(8);
    expect(invoker).toHaveBeenNthCalledWith(1, "get_daemon_status");
    expect(invoker).toHaveBeenNthCalledWith(2, "list_accounts");
    expect(invoker).toHaveBeenNthCalledWith(3, "list_categories");
    expect(invoker).toHaveBeenNthCalledWith(4, "list_pending_approvals");
    expect(invoker).toHaveBeenNthCalledWith(5, "get_ai_routing_status");
    expect(invoker).toHaveBeenNthCalledWith(6, "list_credentials");
    expect(invoker).toHaveBeenNthCalledWith(7, "save_credential", {
      id: "ai.anthropic.primary",
      label: "Anthropic API Key",
      kind: "aiApiKey",
      accountOrProvider: "Anthropic",
      secret: "sk-ant-test-value",
    });
    expect(invoker).toHaveBeenNthCalledWith(8, "delete_credential", {
      id: "ai.anthropic.primary",
    });

    expect(daemon).toMatchObject({
      connected: true,
      daemonVersion: expect.any(String),
      rssBytes: expect.any(Number),
      activeAccounts: expect.any(Number),
      pendingApprovalCount: expect.any(Number),
    });
    expect(accounts.length).toBeGreaterThan(0);
    expect(categories[0]).toMatchObject({
      id: expect.any(String),
      name: expect.any(String),
      defaultUrgency: expect.stringMatching(/^(instant|digest|silent)$/),
      unreadCount: expect.any(Number),
      totalCount: expect.any(Number),
      colorToken: expect.any(String),
    });
    expect(approvals[0]).toMatchObject({
      id: expect.any(String),
      kind: "expungeMessages",
      title: expect.any(String),
      affectedCount: expect.any(Number),
      source: "mcpClient",
      createdAt: expect.any(String),
      scheduledWindow: expect.any(String),
    });
    expect(approvals.some((item) => item.scheduledWindow === null)).toBe(true);
    expect(aiRouting).toMatchObject({
      decisionProvider: expect.any(String),
      generativeProvider: expect.any(String),
      l0HitRate30d: expect.any(Number),
      aiCalls30d: expect.any(Number),
    });
    expect(credentials.length).toBeGreaterThan(0);
    expect(saved).toEqual(savedCredential);
    expect(deleted).toEqual({ deleted: true });
  });

  it("propagates Tauri invoke errors without swallowing them", async () => {
    const ipcError = new Error("daemon socket disconnected");
    const invoker = vi.fn().mockRejectedValue(ipcError);
    const transport = new TauriTransport(
      invoker as <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>,
    );

    await expect(transport.getDaemonStatus()).rejects.toThrow("daemon socket disconnected");
    await expect(transport.listAccounts()).rejects.toThrow("daemon socket disconnected");
    await expect(transport.listCategories()).rejects.toThrow("daemon socket disconnected");
    await expect(transport.listPendingApprovals()).rejects.toThrow("daemon socket disconnected");
    await expect(transport.getAiRoutingStatus()).rejects.toThrow("daemon socket disconnected");
    await expect(transport.listCredentials()).rejects.toThrow("daemon socket disconnected");
    await expect(
      transport.saveCredential({
        id: "mail.test",
        label: "Test",
        kind: "mailPassword",
        accountOrProvider: "test@example.com",
        secret: "top-secret",
      }),
    ).rejects.toThrow("daemon socket disconnected");
    await expect(transport.deleteCredential({ id: "mail.test" })).rejects.toThrow(
      "daemon socket disconnected",
    );
  });

  it("uses @tauri-apps/api/core invoke by default in TauriTransport", async () => {
    const core = await import("@tauri-apps/api/core");
    const mockedInvoke = vi.mocked(core.invoke);
    mockedInvoke.mockResolvedValueOnce(DEFAULT_MOCK_DAEMON_STATUS);

    const transport = new TauriTransport();
    const status = await transport.getDaemonStatus();

    expect(mockedInvoke).toHaveBeenCalledWith("get_daemon_status");
    expect(status.connected).toBe(true);
  });

  it("returns defensive clones and never retains plaintext secrets in BrowserMockTransport", async () => {
    const transport = new BrowserMockTransport();
    const firstAccounts = await transport.listAccounts();
    const secondAccounts = await transport.listAccounts();

    expect(firstAccounts).toEqual(secondAccounts);
    expect(firstAccounts).not.toBe(secondAccounts);
    expect(firstAccounts[0]).not.toBe(secondAccounts[0]);

    const secretToken = "sk-live-never-persist-9981";
    const saved = await transport.saveCredential({
      id: "ai.custom.local",
      label: "本地推理密钥",
      kind: "aiApiKey",
      accountOrProvider: "Ollama Gateway",
      secret: secretToken,
    });

    expect(saved.configured).toBe(true);
    expect(JSON.stringify(saved)).not.toContain(secretToken);

    const list = await transport.listCredentials();
    expect(list.some((item) => item.id === "ai.custom.local")).toBe(true);
    expect(JSON.stringify(list)).not.toContain(secretToken);

    // Updating existing ID overwrites metadata in place without creating duplicates
    await transport.saveCredential({
      id: "ai.custom.local",
      label: "本地推理密钥（已轮换）",
      kind: "aiApiKey",
      accountOrProvider: "Ollama Gateway v2",
      secret: "sk-live-rotated-4432",
    });
    const afterUpdate = await transport.listCredentials();
    const matched = afterUpdate.filter((item) => item.id === "ai.custom.local");
    expect(matched).toHaveLength(1);
    expect(matched[0]?.label).toBe("本地推理密钥（已轮换）");

    // Deletion removes the entry and returns accurate deleted boolean
    expect(await transport.deleteCredential({ id: "ai.custom.local" })).toEqual({
      deleted: true,
    });
    expect(await transport.deleteCredential({ id: "ai.custom.local" })).toEqual({
      deleted: false,
    });
  });

  it("invokes all 7 Phase 2 Tauri commands with flat top-level camelCase args and strips undefined optionals", async () => {
    const providerDetection = {
      providerId: "netease_163",
      displayName: "网易 163 邮箱",
      region: "china" as const,
      imapHost: "imap.163.com",
      imapPort: 993,
      smtpHost: "smtp.163.com",
      smtpPort: 465,
      recommendedAuth: "appPassword" as const,
      supportedAuthModes: ["appPassword" as const],
      oauthSupported: false,
      authHelpUrl: "https://help.mail.163.com",
      requiresRfc2971Id: true,
      maxConcurrentConnections: 2,
      setupHint: "已启用 RFC 2971 ID 兼容",
    };

    const createdAccount = {
      id: "acc-demo-163",
      email: "demo@163.com",
      displayName: "网易测试",
      providerId: "netease_163",
      syncStatus: "idle" as const,
      unreadCount: 0,
      lastSyncAt: null,
      lastError: null,
    };

    const syncResult = {
      syncedAccounts: 1,
      fetchedMessages: 5,
      errors: [],
    };

    const listResult = {
      items: [],
      total: 0,
      hasMore: false,
    };

    const searchHits = [
      {
        id: "msg-1",
        accountId: "acc-demo-163",
        threadId: "thr-1",
        fromName: "阿里云安全中心",
        fromEmail: "security@notice.aliyun.com",
        subject: "验证码 849216",
        snippet: "一次性验证码",
        categoryId: "verification",
        urgency: "instant",
        isRead: false,
        receivedAt: "2026-12-03T12:00:00Z",
      },
    ];

    const detail = {
      id: "msg-1",
      accountId: "acc-demo-163",
      threadId: "thr-1",
      fromName: "阿里云安全中心",
      fromEmail: "security@notice.aliyun.com",
      toEmails: ["demo@163.com"],
      ccEmails: [],
      subject: "验证码 849216",
      categoryId: "verification",
      urgency: "instant",
      folderRole: "inbox" as const,
      isRead: false,
      isStarred: false,
      receivedAt: "2026-12-03T12:00:00Z",
      bodyText: "body",
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-1",
      hasRemoteImages: true,
      remoteImageCount: 2,
      attachments: [],
    };

    const invoker = vi.fn(async (command: string) => {
      switch (command) {
        case TUULIK_COMMANDS.detectMailProvider:
          return providerDetection;
        case TUULIK_COMMANDS.createAccount:
          return createdAccount;
        case TUULIK_COMMANDS.triggerAccountSync:
          return syncResult;
        case TUULIK_COMMANDS.listMessages:
          return listResult;
        case TUULIK_COMMANDS.searchMessages:
          return searchHits;
        case TUULIK_COMMANDS.getMessageDetail:
          return detail;
        case TUULIK_COMMANDS.markMessageRead:
          return { updated: true };
        default:
          throw new Error(`Unexpected command: ${command}`);
      }
    });

    const transport = new TauriTransport(
      invoker as <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>,
    );

    expect(await transport.detectMailProvider({ email: "demo@163.com" })).toEqual(
      providerDetection,
    );
    expect(
      await transport.createAccount({
        email: "demo@163.com",
        displayName: "网易测试",
        providerId: "netease_163",
        authMode: "appPassword",
        imapHost: "imap.163.com",
        imapPort: 993,
        smtpHost: undefined,
        smtpPort: undefined,
        secret: "auth-code-16chars",
      }),
    ).toEqual(createdAccount);
    expect(await transport.triggerAccountSync({ accountId: "acc-demo-163" })).toEqual(
      syncResult,
    );
    expect(await transport.triggerAccountSync()).toEqual(syncResult);
    expect(
      await transport.listMessages({
        accountId: "acc-demo-163",
        categoryId: undefined,
        unreadOnly: true,
        limit: 20,
        offset: 10,
      }),
    ).toEqual(listResult);
    expect(
      await transport.searchMessages({
        query: "验证码",
        accountId: undefined,
        limit: 12,
      }),
    ).toEqual(searchHits);
    expect(await transport.getMessageDetail({ messageId: "msg-1" })).toEqual(detail);
    expect(
      await transport.markMessageRead({ messageId: "msg-1", isRead: true }),
    ).toEqual({ updated: true });

    expect(invoker).toHaveBeenNthCalledWith(1, "detect_mail_provider", {
      email: "demo@163.com",
    });
    expect(invoker).toHaveBeenNthCalledWith(2, "create_account", {
      email: "demo@163.com",
      displayName: "网易测试",
      providerId: "netease_163",
      authMode: "appPassword",
      imapHost: "imap.163.com",
      imapPort: 993,
      secret: "auth-code-16chars",
    });
    expect(invoker).toHaveBeenNthCalledWith(3, "trigger_account_sync", {
      accountId: "acc-demo-163",
    });
    expect(invoker).toHaveBeenNthCalledWith(4, "trigger_account_sync", {});
    expect(invoker).toHaveBeenNthCalledWith(5, "list_messages", {
      accountId: "acc-demo-163",
      unreadOnly: true,
      limit: 20,
      offset: 10,
    });
    expect(invoker).toHaveBeenNthCalledWith(6, "search_messages", {
      query: "验证码",
      limit: 12,
    });
    expect(invoker).toHaveBeenNthCalledWith(7, "get_message_detail", {
      messageId: "msg-1",
    });
    expect(invoker).toHaveBeenNthCalledWith(8, "mark_message_read", {
      messageId: "msg-1",
      isRead: true,
    });
  });

  it("supports all 7 Phase 2 operations in BrowserMockTransport without retaining secrets", async () => {
    const transport = new BrowserMockTransport();

    // Provider detection across China, Overseas, and Custom domains
    const netease = await transport.detectMailProvider({ email: "demo@163.com" });
    expect(netease.region).toBe("china");
    expect(netease.requiresRfc2971Id).toBe(true);
    expect(netease.recommendedAuth).toBe("appPassword");
    expect(netease.setupHint).toContain("RFC 2971");

    const qq = await transport.detectMailProvider({ email: "10001@qq.com" });
    expect(qq.region).toBe("china");
    expect(qq.recommendedAuth).toBe("appPassword");

    const gmail = await transport.detectMailProvider({ email: "alice@gmail.com" });
    expect(gmail.region).toBe("overseas");
    expect(gmail.recommendedAuth).toBe("oauth2Pkce");

    const outlook = await transport.detectMailProvider({ email: "bob@outlook.com" });
    expect(outlook.region).toBe("overseas");
    expect(outlook.recommendedAuth).toBe("oauth2Pkce");

    const custom = await transport.detectMailProvider({ email: "ops@company.internal" });
    expect(custom.region).toBe("custom");
    expect(custom.recommendedAuth).toBe("basicTls");

    // Account creation never retains secret & triggers initial sync welcome message
    const secret = "NE163-TOP-SECRET-AUTH-9988";
    const created = await transport.createAccount({
      email: "demo@163.com",
      displayName: "网易测试账号",
      providerId: netease.providerId,
      authMode: "appPassword",
      secret,
    });
    expect(JSON.stringify(created)).not.toContain(secret);
    const accountsAfterCreate = await transport.listAccounts();
    expect(accountsAfterCreate.some((acc) => acc.id === created.id)).toBe(true);
    expect(JSON.stringify(accountsAfterCreate)).not.toContain(secret);

    const syncRes = await transport.triggerAccountSync({ accountId: created.id });
    expect(syncRes.syncedAccounts).toBe(1);
    expect(syncRes.fetchedMessages).toBeGreaterThanOrEqual(1);
    expect(syncRes.errors).toEqual([]);

    // Pagination & filtering
    const page1 = await transport.listMessages({ limit: 10, offset: 0 });
    expect(page1.items).toHaveLength(10);
    expect(page1.hasMore).toBe(true);
    expect(page1.total).toBeGreaterThan(10);

    const page2 = await transport.listMessages({ limit: 10, offset: 10 });
    expect(page2.items.length).toBeGreaterThan(0);

    const unreadOnlyList = await transport.listMessages({ unreadOnly: true, limit: 50 });
    expect(unreadOnlyList.items.every((item) => !item.isRead)).toBe(true);

    // Bilingual search (Chinese + English case-insensitive including body text)
    const zhHits = await transport.searchMessages({ query: "验证码" });
    expect(zhHits.some((hit) => hit.subject.includes("849216"))).toBe(true);

    const enHits = await transport.searchMessages({ query: "cloudflare" });
    expect(enHits.some((hit) => hit.fromName === "Cloudflare Billing")).toBe(true);

    // Detail + mark read updates unread status & account counters
    const target = page1.items.find((item) => !item.isRead);
    expect(target).toBeDefined();
    if (!target) {
      throw new Error("Expected at least one unread mock message");
    }
    const detail = await transport.getMessageDetail({ messageId: target.id });
    expect(detail.id).toBe(target.id);
    expect(detail.sanitizedHtmlUrl).toContain("tuulik-mail://");

    const markResult = await transport.markMessageRead({
      messageId: target.id,
      isRead: true,
    });
    expect(markResult).toEqual({ updated: true });

    const detailAfter = await transport.getMessageDetail({ messageId: target.id });
    expect(detailAfter.isRead).toBe(true);
  });

  it("invokes all 8 Phase 3A Tauri commands with flat top-level camelCase payloads", async () => {
    const aiConfig = {
      decisionSlot: {
        enabled: true,
        provider: "layaLocal" as const,
        endpoint: "http://127.0.0.1:18420/v1",
        model: "laya-triage-1.5b-q4",
        credentialId: null,
        confidenceThreshold: 0.75,
      },
      generativeSlot: {
        provider: "aiCli" as const,
        endpoint: "",
        model: "",
        credentialId: null,
        cliPreset: "agy" as const,
        cliCommand: "agy",
        cliExtraArgs: ["--json"],
      },
      globalPreferencePrompt: "优先保留安全告警",
      otpBypassSilent: true,
    };

    const probeResult = {
      ok: true,
      slot: "generative" as const,
      provider: "aiCli",
      model: "agy",
      latencyMs: 92,
      message: "CLI ready",
      availableModels: ["agy"],
    };

    const rulesResponse = {
      hardRules: [
        {
          id: "rule-1",
          matchType: "sender" as const,
          matchValue: "billing@cloudflare.com",
          targetCategoryId: "finance",
          targetUrgency: "digest" as const,
          source: "userMark" as const,
          hitCount: 12,
          enabled: true,
          createdAt: "2026-12-03T10:00:00Z",
        },
      ],
      correctionMemories: [
        {
          id: "mem-1",
          senderDomain: "github.com",
          subjectPattern: "Security advisory",
          originalCategoryId: "newsletter",
          correctedCategoryId: "collab",
          correctedUrgency: "digest" as const,
          userNote: "安全巡检归入协作",
          createdAt: "2026-12-03T10:05:00Z",
        },
      ],
    };

    const triageResult = {
      messageId: "msg-collab-github-02",
      categoryId: "work",
      urgency: "instant" as const,
      scope: "senderRule" as const,
      createdRuleId: "rule-user-1",
      createdMemoryId: null,
      multiPurposeSenderWarning: "多用途发件人提醒",
    };

    const notificationPolicy = {
      digestIntervalMinutes: 45,
      digestFixedTimes: ["09:00", "18:30"],
      quietHoursEnabled: true,
      quietHoursStart: "23:00",
      quietHoursEnd: "08:00",
      otpBypassQuietHours: true,
      otpBypassSilent: true,
      digestDeliveryMode: "nativeThreadStack" as const,
    };

    const invoker = vi.fn(async (command: string) => {
      switch (command) {
        case TUULIK_COMMANDS.getAiConfig:
          return aiConfig;
        case TUULIK_COMMANDS.saveAiConfig:
          return aiConfig;
        case TUULIK_COMMANDS.probeAiSlot:
          return probeResult;
        case TUULIK_COMMANDS.listRules:
          return rulesResponse;
        case TUULIK_COMMANDS.markMessageTriage:
          return triageResult;
        case TUULIK_COMMANDS.deleteRule:
          return { deleted: true };
        case TUULIK_COMMANDS.getNotificationPolicy:
          return notificationPolicy;
        case TUULIK_COMMANDS.saveNotificationPolicy:
          return notificationPolicy;
        default:
          throw new Error(`Unexpected command: ${command}`);
      }
    });

    const transport = new TauriTransport(
      invoker as <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>,
    );

    expect(await transport.getAiConfig()).toEqual(aiConfig);
    expect(await transport.saveAiConfig(aiConfig)).toEqual(aiConfig);
    expect(
      await transport.probeAiSlot({ slot: "generative", modelOverride: "agy" }),
    ).toEqual(probeResult);
    expect(await transport.probeAiSlot({ slot: "decision" })).toEqual(probeResult);
    expect(await transport.listRules()).toEqual(rulesResponse);
    expect(
      await transport.markMessageTriage({
        messageId: "msg-collab-github-02",
        categoryId: "work",
        urgency: "instant",
        scope: "senderRule",
        userNote: undefined,
      }),
    ).toEqual(triageResult);
    expect(await transport.deleteRule({ ruleId: "rule-user-1" })).toEqual({
      deleted: true,
    });
    expect(await transport.getNotificationPolicy()).toEqual(notificationPolicy);
    expect(await transport.saveNotificationPolicy(notificationPolicy)).toEqual(
      notificationPolicy,
    );

    expect(invoker).toHaveBeenNthCalledWith(1, "get_ai_config");
    expect(invoker).toHaveBeenNthCalledWith(2, "save_ai_config", aiConfig);
    expect(invoker).toHaveBeenNthCalledWith(3, "probe_ai_slot", {
      slot: "generative",
      modelOverride: "agy",
    });
    expect(invoker).toHaveBeenNthCalledWith(4, "probe_ai_slot", {
      slot: "decision",
    });
    expect(invoker).toHaveBeenNthCalledWith(5, "list_rules");
    expect(invoker).toHaveBeenNthCalledWith(6, "mark_message_triage", {
      messageId: "msg-collab-github-02",
      categoryId: "work",
      urgency: "instant",
      scope: "senderRule",
    });
    expect(invoker).toHaveBeenNthCalledWith(7, "delete_rule", {
      ruleId: "rule-user-1",
    });
    expect(invoker).toHaveBeenNthCalledWith(8, "get_notification_policy");
    expect(invoker).toHaveBeenNthCalledWith(
      9,
      "save_notification_policy",
      notificationPolicy,
    );
  });

  it("supports all 8 Phase 3A stateful operations in BrowserMockTransport", async () => {
    const transport = new BrowserMockTransport();

    // AI config read, probe, and save + routing summary sync
    const initialAi = await transport.getAiConfig();
    expect(initialAi.decisionSlot.provider).toBe("layaLocal");

    const decisionProbe = await transport.probeAiSlot({
      slot: "decision",
      modelOverride: "laya-triage-3b-mlx",
    });
    expect(decisionProbe.ok).toBe(true);
    expect(decisionProbe.latencyMs).toBeGreaterThan(0);
    expect(decisionProbe.model).toBe("laya-triage-3b-mlx");
    expect(decisionProbe.availableModels.length).toBeGreaterThan(0);

    const savedAi = await transport.saveAiConfig({
      ...initialAi,
      decisionSlot: {
        ...initialAi.decisionSlot,
        enabled: false,
        provider: "disabled",
      },
      generativeSlot: {
        ...initialAi.generativeSlot,
        provider: "ollama",
        endpoint: "http://127.0.0.1:11434/v1",
        model: "qwen2.5:7b",
        credentialId: null,
      },
      otpBypassSilent: false,
    });
    expect(savedAi.decisionSlot.enabled).toBe(false);
    expect((await transport.probeAiSlot({ slot: "decision" })).ok).toBe(false);
    expect((await transport.probeAiSlot({ slot: "generative" })).provider).toBe("ollama");
    expect((await transport.getNotificationPolicy()).otpBypassSilent).toBe(false);

    // Notification policy dedupe + sort + otpBypassSilent sync
    const savedPolicy = await transport.saveNotificationPolicy({
      digestIntervalMinutes: 60,
      digestFixedTimes: ["18:30", "09:00", "09:00"],
      quietHoursEnabled: true,
      quietHoursStart: "22:30",
      quietHoursEnd: "07:30",
      otpBypassQuietHours: true,
      otpBypassSilent: true,
    });
    expect(savedPolicy.digestFixedTimes).toEqual(["09:00", "18:30"]);
    expect((await transport.getAiConfig()).otpBypassSilent).toBe(true);

    // Multi-purpose sender warning + rule creation + deletion + category count updates
    const categoriesBefore = await transport.listCategories();
    const collabBefore = categoriesBefore.find((cat) => cat.id === "collab")!;
    const workBefore = categoriesBefore.find((cat) => cat.id === "work")!;

    const markResult = await transport.markMessageTriage({
      messageId: "msg-collab-github-02",
      categoryId: "work",
      urgency: "instant",
      scope: "senderRule",
    });
    expect(markResult.createdRuleId).toBeTruthy();
    expect(markResult.multiPurposeSenderWarning).toContain("notifications@github.com");

    const updatedDetail = await transport.getMessageDetail({
      messageId: "msg-collab-github-02",
    });
    expect(updatedDetail.categoryId).toBe("work");
    expect(updatedDetail.urgency).toBe("instant");

    const categoriesAfter = await transport.listCategories();
    expect(categoriesAfter.find((cat) => cat.id === "collab")!.totalCount).toBe(
      collabBefore.totalCount - 1,
    );
    expect(categoriesAfter.find((cat) => cat.id === "work")!.totalCount).toBe(
      workBefore.totalCount + 1,
    );

    const rulesAfterMark = await transport.listRules();
    expect(
      rulesAfterMark.hardRules.some((rule) => rule.id === markResult.createdRuleId),
    ).toBe(true);

    expect(
      await transport.deleteRule({ ruleId: markResult.createdRuleId! }),
    ).toEqual({ deleted: true });
    expect(
      await transport.deleteRule({ ruleId: markResult.createdRuleId! }),
    ).toEqual({ deleted: false });

    // Semantic memory creation (with note and with null userNote)
    const memResult = await transport.markMessageTriage({
      messageId: "msg-finance-cloudflare-04",
      categoryId: "finance",
      urgency: null,
      scope: "semanticMemory",
      userNote: "云服务月度账单统一归入账单与云资源",
    });
    expect(memResult.createdMemoryId).toBeTruthy();
    expect(memResult.multiPurposeSenderWarning).toBeNull();
    const memNoNoteResult = await transport.markMessageTriage({
      messageId: "msg-work-contract-03",
      categoryId: "work",
      urgency: "digest",
      scope: "semanticMemory",
      userNote: null,
    });
    expect(memNoNoteResult.createdMemoryId).toBeTruthy();
    const rulesAfterMem = await transport.listRules();
    expect(
      rulesAfterMem.correctionMemories.some(
        (mem) =>
          mem.id === memResult.createdMemoryId &&
          mem.userNote === "云服务月度账单统一归入账单与云资源",
      ),
    ).toBe(true);
    expect(
      rulesAfterMem.correctionMemories.some(
        (mem) =>
          mem.id === memNoNoteResult.createdMemoryId && mem.userNote === null,
      ),
    ).toBe(true);

    // deleteRule also removes correctionMemories by ID (matching Rust delete_rule)
    expect(
      await transport.deleteRule({ ruleId: memResult.createdMemoryId! }),
    ).toEqual({ deleted: true });
    expect(
      await transport.deleteRule({ ruleId: memResult.createdMemoryId! }),
    ).toEqual({ deleted: false });
    const rulesAfterDeleteMem = await transport.listRules();
    expect(
      rulesAfterDeleteMem.correctionMemories.some(
        (mem) => mem.id === memResult.createdMemoryId,
      ),
    ).toBe(false);
  });

  it("invokes all 9 Phase 3B + 4A Tauri commands with flat top-level camelCase payloads", async () => {
    const analysisStats = {
      windowDays: 30,
      totalAnalyzed: 500,
      l0RuleHits: 380,
      l1DecisionCalls: 90,
      l2LlmCalls: 30,
      userMarks: 12,
      correctedCount: 3,
      l0HitRate: 0.76,
      estimatedTokensSaved: 420_000,
      totalPromptTokens: 25_000,
      totalCompletionTokens: 5_000,
      avgLatencyMs: 22,
    };

    const distillationRunsResult = {
      runs: [
        {
          id: "run-1",
          tier: "monthly" as const,
          status: "completed" as const,
          recordsAnalyzed: 500,
          rulesCreated: 2,
          rulesDisabled: 1,
          proposalsQueued: 1,
          rollbackAvailable: true,
          rolledBackAt: null,
          summary: "月蒸馏完成",
          createdAt: "2026-12-03T04:30:00Z",
        },
      ],
      activeProfile: {
        id: "prof-1",
        version: 2,
        promptText: "核心偏好",
        tokenCount: 120,
        sourceRunId: "run-1",
        createdAt: "2026-12-03T04:30:00Z",
      },
    };

    const rollbackResult = {
      rolledBack: true,
      restoredRulesCount: 3,
      restoredProfileVersion: 1,
    };

    const cleanupPlan = {
      planId: "plan-1",
      action: "expunge" as const,
      candidateCount: 4,
      eligibleCount: 2,
      excludedStarredCount: 1,
      excludedWhitelistCount: 1,
      eligibleMessageIds: ["m1", "m2"],
      topSenders: [{ senderEmail: "promo@example.com", count: 2 }],
      requiresApprovalQueue: true,
      warning: "永久删除需要审批",
    };

    const cleanupExecResult = {
      status: "queuedForReview" as const,
      affectedCount: 2,
      queuedProposalId: "prop-99",
      scheduledWindow: "18:30",
      auditId: "audit-99",
      errors: [],
    };

    const batchResult = {
      results: [
        {
          proposalId: "prop-99",
          status: "executed" as const,
          osAuthVerified: true,
          message: "OK",
        },
      ],
    };

    const unsubscribeResult = {
      status: "unsubscribed" as const,
      method: "rfc8058OneClick" as const,
      target: "https://unsub.example.com",
      message: "已退订",
    };

    const invoker = vi.fn(async (command: string) => {
      switch (command) {
        case TUULIK_COMMANDS.recordMessageBehavior:
          return { recorded: true };
        case TUULIK_COMMANDS.getAnalysisStats:
          return analysisStats;
        case TUULIK_COMMANDS.listDistillationRuns:
          return distillationRunsResult;
        case TUULIK_COMMANDS.runDistillation:
          return distillationRunsResult.runs[0];
        case TUULIK_COMMANDS.rollbackDistillationRun:
          return rollbackResult;
        case TUULIK_COMMANDS.updateUserProfilePrompt:
          return { activeProfile: distillationRunsResult.activeProfile };
        case TUULIK_COMMANDS.planCleanup:
          return cleanupPlan;
        case TUULIK_COMMANDS.executeCleanup:
          return cleanupExecResult;
        case TUULIK_COMMANDS.resolveApprovalBatch:
          return batchResult;
        case TUULIK_COMMANDS.unsubscribeSender:
          return unsubscribeResult;
        default:
          throw new Error(`Unexpected command: ${command}`);
      }
    });

    const transport = new TauriTransport(
      invoker as <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>,
    );

    expect(
      await transport.recordMessageBehavior({ messageId: "m1", action: "opened" }),
    ).toEqual({ recorded: true });
    expect(await transport.getAnalysisStats({ windowDays: 7 })).toEqual(analysisStats);
    expect(await transport.getAnalysisStats()).toEqual(analysisStats);
    expect(await transport.listDistillationRuns({ limit: 15 })).toEqual(
      distillationRunsResult,
    );
    expect(await transport.runDistillation({ tier: "weekly" })).toEqual(
      distillationRunsResult.runs[0],
    );
    expect(await transport.rollbackDistillationRun({ runId: "run-1" })).toEqual(
      rollbackResult,
    );
    expect(
      await transport.planCleanup({
        scope: "category",
        accountId: null,
        categoryId: "promo",
        messageIds: undefined,
        olderThanDays: 30,
        senderEmail: "promo@",
        unreadOnly: null,
        readOnly: true,
        action: "expunge",
      }),
    ).toEqual(cleanupPlan);
    expect(
      await transport.executeCleanup({
        action: "expunge",
        messageIds: ["m1", "m2"],
        reason: "清理过期广告",
        urgentInteractive: undefined,
      }),
    ).toEqual(cleanupExecResult);
    expect(
      await transport.resolveApprovalBatch({
        decisions: [
          {
            proposalId: "prop-99",
            approved: true,
            reviewerNote: "确认删除",
          },
          {
            proposalId: "prop-100",
            approved: false,
            reviewerNote: undefined,
          },
        ],
      }),
    ).toEqual(batchResult);
    expect(await transport.unsubscribeSender({ messageId: "m1" })).toEqual(
      unsubscribeResult,
    );
    expect(
      await transport.updateUserProfilePrompt({ promptText: "- Prefer receipts" }),
    ).toEqual({
      activeProfile: distillationRunsResult.activeProfile,
    });
    expect(invoker).toHaveBeenLastCalledWith(
      TUULIK_COMMANDS.updateUserProfilePrompt,
      { promptText: "- Prefer receipts" },
    );

    expect(invoker).toHaveBeenNthCalledWith(1, "record_message_behavior", {
      messageId: "m1",
      action: "opened",
    });
    expect(invoker).toHaveBeenNthCalledWith(2, "get_analysis_stats", {
      windowDays: 7,
    });
    expect(invoker).toHaveBeenNthCalledWith(3, "get_analysis_stats", {});
    expect(invoker).toHaveBeenNthCalledWith(4, "list_distillation_runs", {
      limit: 15,
    });
    expect(invoker).toHaveBeenNthCalledWith(5, "run_distillation", {
      tier: "weekly",
      locale: null,
    });
    expect(invoker).toHaveBeenNthCalledWith(6, "rollback_distillation_run", {
      runId: "run-1",
    });
    expect(invoker).toHaveBeenNthCalledWith(7, "plan_cleanup", {
      scope: "category",
      accountId: null,
      categoryId: "promo",
      olderThanDays: 30,
      senderEmail: "promo@",
      unreadOnly: null,
      readOnly: true,
      action: "expunge",
    });
    expect(invoker).toHaveBeenNthCalledWith(8, "execute_cleanup", {
      action: "expunge",
      messageIds: ["m1", "m2"],
      reason: "清理过期广告",
    });
    expect(invoker).toHaveBeenNthCalledWith(9, "resolve_approval_batch", {
      decisions: [
        {
          proposalId: "prop-99",
          approved: true,
          reviewerNote: "确认删除",
        },
        {
          proposalId: "prop-100",
          approved: false,
        },
      ],
    });
    expect(invoker).toHaveBeenNthCalledWith(10, "unsubscribe_sender", {
      messageId: "m1",
    });
  });

  it("supports all 9 Phase 3B + 4A stateful flows in BrowserMockTransport", async () => {
    const transport = new BrowserMockTransport();

    // 1. Telemetry behavior
    expect(
      await transport.recordMessageBehavior({
        messageId: "msg-otp-aliyun-01",
        action: "opened",
      }),
    ).toEqual({ recorded: true });
    expect(transport.getRecordedBehaviors()).toHaveLength(1);

    // 2. Analysis stats across windows
    const stats7 = await transport.getAnalysisStats({ windowDays: 7 });
    const stats30 = await transport.getAnalysisStats({ windowDays: 30 });
    const stats90 = await transport.getAnalysisStats({ windowDays: 90 });
    expect(stats7.windowDays).toBe(7);
    expect(stats30.windowDays).toBe(30);
    expect(stats90.windowDays).toBe(90);
    expect(stats7.l0HitRate).toBeGreaterThanOrEqual(0);
    expect(stats7.l0HitRate).toBeLessThanOrEqual(1);

    // 3. Distillation run + rollback restores profile & rules
    const initialDistill = await transport.listDistillationRuns();
    expect(initialDistill.activeProfile?.version).toBe(3);

    const dailyRun = await transport.runDistillation({ tier: "daily" });
    expect(dailyRun.tier).toBe("daily");
    expect(dailyRun.rulesCreated).toBe(1);

    const monthlyRun = await transport.runDistillation({ tier: "monthly" });
    expect(monthlyRun.tier).toBe("monthly");
    const afterMonthly = await transport.listDistillationRuns();
    expect(afterMonthly.activeProfile?.version).toBe(4);

    const rollbackMonthly = await transport.rollbackDistillationRun({
      runId: monthlyRun.id,
    });
    expect(rollbackMonthly.rolledBack).toBe(true);
    expect(rollbackMonthly.restoredProfileVersion).toBe(3);
    const afterRollback = await transport.listDistillationRuns();
    expect(afterRollback.activeProfile?.version).toBe(3);

    const manualUpdate = await transport.updateUserProfilePrompt({
      promptText: "- Prioritize billing@partner.example invoices",
    });
    expect(manualUpdate.activeProfile?.version).toBe(4);
    expect(manualUpdate.activeProfile?.sourceRunId).toBeNull();
    expect((await transport.getAiConfig()).globalPreferencePrompt).toBe(
      "- Prioritize billing@partner.example invoices",
    );

    // 4. Plan cleanup (trash scope excludes starred & whitelist)
    const trashPlan = await transport.planCleanup({
      scope: "trash",
      action: "expunge",
    });
    expect(trashPlan.candidateCount).toBe(4);
    expect(trashPlan.eligibleCount).toBe(2);
    expect(trashPlan.excludedStarredCount).toBe(1);
    expect(trashPlan.excludedWhitelistCount).toBe(1);
    expect(trashPlan.requiresApprovalQueue).toBe(true);
    expect(trashPlan.topSenders[0]).toEqual({
      senderEmail: "promo@clouddeals.example.com",
      count: 2,
    });

    // 5. Execute expunge -> queues into Review Center -> resolveApprovalBatch executes with OS auth
    const execQueued = await transport.executeCleanup({
      action: "expunge",
      messageIds: trashPlan.eligibleMessageIds,
      reason: "清理过期垃圾箱广告",
    });
    expect(execQueued.status).toBe("queuedForReview");
    expect(execQueued.queuedProposalId).toBeTruthy();

    const approvals = await transport.listPendingApprovals();
    expect(
      approvals.some((item) => item.id === execQueued.queuedProposalId),
    ).toBe(true);

    const resolved = await transport.resolveApprovalBatch({
      decisions: [
        {
          proposalId: execQueued.queuedProposalId!,
          approved: true,
          reviewerNote: "确认永久清理",
        },
      ],
    });
    expect(resolved.results[0]).toMatchObject({
      proposalId: execQueued.queuedProposalId,
      status: "executed",
      osAuthVerified: false,
    });

    const trashPlanAfter = await transport.planCleanup({
      scope: "trash",
      action: "expunge",
    });
    expect(trashPlanAfter.eligibleCount).toBe(0);

    // 6. Unsubscribe sender across RFC 8058, mailtoRequired, and unsupported
    const rfcUnsub = await transport.unsubscribeSender({
      messageId: "msg-newsletter-rust-05",
    });
    expect(rfcUnsub.status).toBe("unsubscribed");
    expect(rfcUnsub.method).toBe("rfc8058OneClick");

    const mailtoUnsub = await transport.unsubscribeSender({
      messageId: "msg-newsletter-tanstack-11",
    });
    expect(mailtoUnsub.status).toBe("mailtoRequired");
    expect(mailtoUnsub.method).toBe("mailto");
    expect(mailtoUnsub.target).toMatch(/^mailto:/);

    const unsupportedUnsub = await transport.unsubscribeSender({
      messageId: "msg-otp-aliyun-01",
    });
    expect(unsupportedUnsub.status).toBe("unsupported");
  });

  it("invokes all 10 Polish Sprint Tauri commands with flat top-level camelCase payloads", async () => {
    const folderCounts = {
      inboxUnread: 9,
      inboxTotal: 14,
      starredTotal: 3,
      archiveTotal: 2,
      spamTotal: 2,
      trashTotal: 4,
    };
    const batchMutation = {
      status: "completed" as const,
      affectedCount: 1,
      auditId: "audit-1",
      errors: [],
    };
    const testConnection = {
      ok: true,
      imapLatencyMs: 42,
      detectedCapabilities: ["IMAP4rev1", "IDLE", "ID (RFC 2971)"],
      message: "连接测试成功",
    };
    const oauthLogin = {
      status: "authorized" as const,
      email: "alice@gmail.com",
      accessTokenExpiresAt: "2026-12-04T12:00:00Z",
      tokenPayloadJson: "{\"tokenType\":\"Bearer\"}",
      message: "OK",
    };
    const autostartStatus = {
      enabled: true,
      supported: true,
      platform: "macos",
      method: "launchd",
      target: "~/Library/LaunchAgents/dev.tuulik.daemon.plist",
      requiresApproval: false,
    };

    const invoker = vi.fn(async (command: string) => {
      switch (command) {
        case TUULIK_COMMANDS.listMessages:
          return { items: [], total: 0, hasMore: false };
        case TUULIK_COMMANDS.getFolderCounts:
          return folderCounts;
        case TUULIK_COMMANDS.setMessageStarred:
          return { updatedCount: 2 };
        case TUULIK_COMMANDS.restoreMessages:
        case TUULIK_COMMANDS.reportSpam:
        case TUULIK_COMMANDS.markNotSpam:
          return batchMutation;
        case TUULIK_COMMANDS.testAccountConnection:
          return testConnection;
        case TUULIK_COMMANDS.startOAuthLogin:
          return oauthLogin;
        case TUULIK_COMMANDS.deleteAccount:
          return { deleted: true };
        case TUULIK_COMMANDS.getAutostartStatus:
        case TUULIK_COMMANDS.setAutostartEnabled:
          return autostartStatus;
        default:
          throw new Error(`Unexpected command: ${command}`);
      }
    });

    const transport = new TauriTransport(
      invoker as <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>,
    );

    await transport.listMessages({ folderRole: "inbox", limit: 10, offset: 0 });
    expect(await transport.getFolderCounts({ accountId: "acc-1" })).toEqual(
      folderCounts,
    );
    expect(await transport.getFolderCounts()).toEqual(folderCounts);
    expect(
      await transport.setMessageStarred({
        messageIds: ["m1", "m2"],
        isStarred: true,
      }),
    ).toEqual({ updatedCount: 2 });
    expect(
      await transport.restoreMessages({
        messageIds: ["m1"],
        targetFolder: "inbox",
      }),
    ).toEqual(batchMutation);
    expect(await transport.reportSpam({ messageIds: ["m1"] })).toEqual(
      batchMutation,
    );
    expect(await transport.markNotSpam({ messageIds: ["m1"] })).toEqual(
      batchMutation,
    );
    expect(
      await transport.testAccountConnection({
        email: "demo@163.com",
        providerId: "netease_163",
        authMode: "appPassword",
        imapHost: "imap.163.com",
        imapPort: 993,
        smtpHost: undefined,
        smtpPort: undefined,
        secret: "auth-code",
      }),
    ).toEqual(testConnection);
    expect(
      await transport.startOAuthLogin({
        providerId: "gmail",
        emailHint: "alice@gmail.com",
        clientIdOverride: "cid-1",
        clientSecretOverride: undefined,
      }),
    ).toEqual(oauthLogin);
    expect(await transport.deleteAccount({ accountId: "acc-1" })).toEqual({
      deleted: true,
    });
    expect(await transport.getAutostartStatus()).toEqual(autostartStatus);
    expect(await transport.setAutostartEnabled({ enabled: true })).toEqual(
      autostartStatus,
    );

    expect(invoker).toHaveBeenNthCalledWith(1, "list_messages", {
      folderRole: "inbox",
      limit: 10,
      offset: 0,
    });
    expect(invoker).toHaveBeenNthCalledWith(2, "get_folder_counts", {
      accountId: "acc-1",
    });
    expect(invoker).toHaveBeenNthCalledWith(3, "get_folder_counts", {});
    expect(invoker).toHaveBeenNthCalledWith(4, "set_message_starred", {
      messageIds: ["m1", "m2"],
      isStarred: true,
    });
    expect(invoker).toHaveBeenNthCalledWith(5, "restore_messages", {
      messageIds: ["m1"],
      targetFolder: "inbox",
    });
    expect(invoker).toHaveBeenNthCalledWith(6, "report_spam", {
      messageIds: ["m1"],
    });
    expect(invoker).toHaveBeenNthCalledWith(7, "mark_not_spam", {
      messageIds: ["m1"],
    });
    expect(invoker).toHaveBeenNthCalledWith(8, "test_account_connection", {
      email: "demo@163.com",
      providerId: "netease_163",
      authMode: "appPassword",
      imapHost: "imap.163.com",
      imapPort: 993,
      secret: "auth-code",
    });
    expect(invoker).toHaveBeenNthCalledWith(9, "start_oauth_login", {
      providerId: "gmail",
      emailHint: "alice@gmail.com",
      clientIdOverride: "cid-1",
    });
    expect(invoker).toHaveBeenNthCalledWith(10, "delete_account", {
      accountId: "acc-1",
    });
    expect(invoker).toHaveBeenNthCalledWith(11, "get_autostart_status");
    expect(invoker).toHaveBeenNthCalledWith(12, "set_autostart_enabled", {
      enabled: true,
    });
  });

  it("supports Polish Sprint stateful folder isolation, OAuth2, connection tests, deleteAccount, and autostart in BrowserMockTransport", async () => {
    const transport = new BrowserMockTransport({
      oauthClientIdRequiredProviders: ["outlook"],
    });

    // 1. Provider detection extended fields
    const gmailMeta = await transport.detectMailProvider({ email: "a@gmail.com" });
    expect(gmailMeta.supportedAuthModes).toEqual(["oauth2Pkce", "appPassword"]);
    expect(gmailMeta.oauthSupported).toBe(true);
    expect(gmailMeta.authHelpUrl).toMatch(/^https:\/\//);

    const qqMeta = await transport.detectMailProvider({ email: "1001@qq.com" });
    expect(qqMeta.supportedAuthModes).toEqual(["appPassword"]);
    expect(qqMeta.oauthSupported).toBe(false);
    expect(qqMeta.setupHint).toContain("而非 QQ 登录密码");

    // 2. Folder isolation + counts (including O(1) byAccount) + star + archive/restore + spam/not-spam
    const initialCounts = await transport.getFolderCounts();
    expect(initialCounts).toEqual({
      inboxUnread: 9,
      inboxTotal: 14,
      starredUnread: 2,
      starredTotal: 3,
      archiveUnread: 0,
      archiveTotal: 2,
      spamUnread: 1,
      spamTotal: 2,
      trashUnread: 0,
      trashTotal: 4,
      byAccount: {
        "acc-163-billing": {
          inboxUnread: 2,
          inboxTotal: 3,
          starredUnread: 0,
          starredTotal: 0,
          archiveUnread: 0,
          archiveTotal: 0,
          spamUnread: 1,
          spamTotal: 1,
          trashUnread: 0,
          trashTotal: 0,
        },
        "acc-feishu-work": {
          inboxUnread: 3,
          inboxTotal: 5,
          starredUnread: 2,
          starredTotal: 2,
          archiveUnread: 0,
          archiveTotal: 1,
          spamUnread: 0,
          spamTotal: 0,
          trashUnread: 0,
          trashTotal: 1,
        },
        "acc-gmail-personal": {
          inboxUnread: 3,
          inboxTotal: 4,
          starredUnread: 0,
          starredTotal: 1,
          archiveUnread: 0,
          archiveTotal: 1,
          spamUnread: 0,
          spamTotal: 0,
          trashUnread: 0,
          trashTotal: 2,
        },
        "acc-qq-archive": {
          inboxUnread: 1,
          inboxTotal: 2,
          starredUnread: 0,
          starredTotal: 0,
          archiveUnread: 0,
          archiveTotal: 0,
          spamUnread: 0,
          spamTotal: 1,
          trashUnread: 0,
          trashTotal: 1,
        },
      },
    });

    // Gmail "All Mail" semantics: folderRole "all" excludes spam and trash
    const allMailList = await transport.listMessages({
      folderRole: "all",
      limit: 50,
    });
    expect(allMailList.total).toBe(16);
    expect(
      allMailList.items.every(
        (item) => item.folderRole !== "spam" && item.folderRole !== "trash",
      ),
    ).toBe(true);

    const inboxList = await transport.listMessages({ limit: 50 });
    expect(inboxList.items.every((item) => item.folderRole === "inbox")).toBe(true);

    const archiveList = await transport.listMessages({
      folderRole: "archive",
      limit: 50,
    });
    expect(archiveList.total).toBe(2);
    expect(archiveList.items.every((item) => item.folderRole === "archive")).toBe(
      true,
    );

    const starredList = await transport.listMessages({
      folderRole: "starred",
      limit: 50,
    });
    expect(starredList.total).toBe(3);

    // Star an unread inbox message -> starredTotal becomes 4
    await transport.setMessageStarred({
      messageIds: ["msg-otp-aliyun-01"],
      isStarred: true,
    });
    expect((await transport.getFolderCounts()).starredTotal).toBe(4);

    // Archive it -> leaves inbox, appears in archive, starredTotal remains 4 (inbox+archive)
    await transport.executeCleanup({
      action: "archive",
      messageIds: ["msg-otp-aliyun-01"],
    });
    const afterArchiveCounts = await transport.getFolderCounts();
    expect(afterArchiveCounts.inboxTotal).toBe(13);
    expect(afterArchiveCounts.inboxUnread).toBe(8);
    expect(afterArchiveCounts.archiveTotal).toBe(3);
    expect(afterArchiveCounts.starredTotal).toBe(4);

    // Restore back to inbox
    const restored = await transport.restoreMessages({
      messageIds: ["msg-otp-aliyun-01"],
      targetFolder: "inbox",
    });
    expect(restored.status).toBe("completed");
    expect((await transport.getFolderCounts()).inboxTotal).toBe(14);

    // Report spam -> leaves inbox & starredTotal excludes spam
    await transport.reportSpam({ messageIds: ["msg-otp-aliyun-01"] });
    const afterSpamCounts = await transport.getFolderCounts();
    expect(afterSpamCounts.inboxTotal).toBe(13);
    expect(afterSpamCounts.spamTotal).toBe(3);
    expect(afterSpamCounts.starredTotal).toBe(3);

    // Mark not spam -> returns to inbox & restores starredTotal
    await transport.markNotSpam({ messageIds: ["msg-otp-aliyun-01"] });
    const afterNotSpamCounts = await transport.getFolderCounts();
    expect(afterNotSpamCounts.inboxTotal).toBe(14);
    expect(afterNotSpamCounts.spamTotal).toBe(2);
    expect(afterNotSpamCounts.starredTotal).toBe(4);

    // 3. Connection test & secret redaction
    const testSecret = "SECRET-AUTH-TOKEN-0001";
    const okConn = await transport.testAccountConnection({
      email: "demo@163.com",
      providerId: "netease_163",
      authMode: "appPassword",
      secret: testSecret,
    });
    expect(okConn.ok).toBe(true);
    expect(okConn.imapLatencyMs).toBeGreaterThan(0);
    expect(okConn.detectedCapabilities).toContain("ID (RFC 2971)");
    expect(JSON.stringify(okConn)).not.toContain(testSecret);

    const badConn = await transport.testAccountConnection({
      email: "badauth@163.com",
      providerId: "netease_163",
      authMode: "appPassword",
      secret: "INVALID-PASS-999",
    });
    expect(badConn.ok).toBe(false);
    expect(JSON.stringify(badConn)).not.toContain("INVALID-PASS-999");

    // 4. OAuth2 PKCE authorized + clientIdRequired + override
    const gmailOAuth = await transport.startOAuthLogin({
      providerId: "gmail",
      emailHint: "alice@gmail.com",
    });
    expect(gmailOAuth.status).toBe("authorized");
    expect(gmailOAuth.email).toBe("alice@gmail.com");

    const outlookNeedsClientId = await transport.startOAuthLogin({
      providerId: "outlook",
      emailHint: "bob@outlook.com",
    });
    expect(outlookNeedsClientId.status).toBe("clientIdRequired");

    const outlookWithOverride = await transport.startOAuthLogin({
      providerId: "outlook",
      emailHint: "bob@outlook.com",
      clientIdOverride: "byo-client-id-123",
    });
    expect(outlookWithOverride.status).toBe("authorized");

    // 5. Autostart state persistence across fresh BrowserMockTransport instances
    expect((await transport.getAutostartStatus()).enabled).toBe(false);
    const enabledAutostart = await transport.setAutostartEnabled({ enabled: true });
    expect(enabledAutostart.enabled).toBe(true);
    expect((await transport.getAutostartStatus()).enabled).toBe(true);

    const reloadedTransport = new BrowserMockTransport();
    expect((await reloadedTransport.getAutostartStatus()).enabled).toBe(true);

    await reloadedTransport.setAutostartEnabled({ enabled: false });
    expect((await new BrowserMockTransport().getAutostartStatus()).enabled).toBe(
      false,
    );

    // 6. Delete account removes account & cascades messages
    expect(await transport.deleteAccount({ accountId: "acc-qq-archive" })).toEqual({
      deleted: true,
    });
    expect(await transport.deleteAccount({ accountId: "acc-qq-archive" })).toEqual({
      deleted: false,
    });
    const remainingAccounts = await transport.listAccounts();
    expect(remainingAccounts.some((acc) => acc.id === "acc-qq-archive")).toBe(false);
    expect((await transport.getFolderCounts()).inboxTotal).toBeLessThan(14);
  });

  it("supports PR 0 quick reply & digest batch contract stubs in TauriTransport and BrowserMockTransport", async () => {
    const replyResult = {
      replyId: "rep-1",
      status: "sent",
      recipientEmail: "peer@example.com",
      sentMessageId: "msg-sent-1",
      rfcMessageId: "<rep-1@tuulik.local>",
      errorMessage: null,
    };
    const batchResult = {
      batchId: "batch-1",
      items: [],
    };
    const failedDraft = {
      replyId: "rep-err",
      accountId: "acc-1",
      parentMessageId: "msg-1",
      recipientEmail: "peer@example.com",
      subject: "Re: Test",
      bodyText: "Draft body",
      status: "failed",
      errorMessage: "535 auth",
      createdAt: 1_700_000_000,
    };

    const invoker = vi.fn(async (command: string) => {
      switch (command) {
        case TUULIK_COMMANDS.sendQuickReply:
          return replyResult;
        case TUULIK_COMMANDS.listDigestBatchMessages:
          return batchResult;
        case TUULIK_COMMANDS.getOutboundReply:
          return failedDraft;
        default:
          throw new Error(`Unexpected command: ${command}`);
      }
    });

    const tauri = new TauriTransport(
      invoker as <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>,
    );
    expect(
      await tauri.sendQuickReply({
        parentMessageId: "msg-1",
        bodyText: "OK",
        idempotencyKey: "idem-1",
      }),
    ).toEqual(replyResult);
    expect(
      await tauri.listDigestBatchMessages({ batchId: "batch-1" }),
    ).toEqual(batchResult);
    expect(await tauri.getOutboundReply({ replyId: "rep-err" })).toEqual(
      failedDraft,
    );

    const mock = new BrowserMockTransport();
    expect((await mock.getNotificationPolicy()).digestDeliveryMode).toBe(
      "nativeThreadStack",
    );
    expect(await mock.listDigestBatchMessages({ batchId: "batch-9" })).toEqual({
      batchId: "batch-9",
      items: [],
    });
    expect(await mock.getOutboundReply({ replyId: "rep-missing" })).toBeNull();

    const mockWithSeed = new BrowserMockTransport({
      outboundReplies: [
        {
          replyId: "rep-failed-1",
          accountId: "acc-feishu-work",
          parentMessageId: "msg-work-contract-03",
          recipientEmail: "zhiyuan.lin@tuulik.dev",
          subject: "Re: Phase 2 前后端契约锁定与网易 163 联调清单",
          bodyText: "草稿内容保留用于重试",
          status: "failed",
          errorMessage: "回复发送失败，点击打开草稿重试",
          createdAt: 1_796_400_000,
        },
      ],
    });
    const seededDraft = await mockWithSeed.getOutboundReply({
      replyId: "rep-failed-1",
    });
    expect(seededDraft?.bodyText).toBe("草稿内容保留用于重试");

    const sentFirst = await mockWithSeed.sendQuickReply({
      parentMessageId: "msg-work-contract-03",
      bodyText: "收到，今晚 20:00 准时联调。",
      idempotencyKey: "idem-key-1",
    });
    expect(sentFirst.status).toBe("sent");
    expect(sentFirst.recipientEmail).toBe("zhiyuan.lin@tuulik.dev");
    expect(sentFirst.sentMessageId).toBeTruthy();

    const sentDup = await mockWithSeed.sendQuickReply({
      parentMessageId: "msg-work-contract-03",
      bodyText: "收到，今晚 20:00 准时联调。",
      idempotencyKey: "idem-key-1",
    });
    expect(sentDup).toEqual(sentFirst);

    const sentDetail = await mockWithSeed.getMessageDetail({
      messageId: sentFirst.sentMessageId!,
    });
    expect(sentDetail.folderRole).toBe("sent");
    expect(sentDetail.toEmails).toEqual(["zhiyuan.lin@tuulik.dev"]);

    await expect(
      mockWithSeed.sendQuickReply({
        parentMessageId: "msg-work-contract-03",
        bodyText: "   ",
      }),
    ).rejects.toThrow("请输入回复内容");
  });

  it("supports PR 0 multi-folder sync states, triggerSync options, MessageDetail flags, and copyMessageOtp", async () => {
    const folderStates = {
      states: [
        {
          accountId: "acc-1",
          folderRole: "inbox" as const,
          initialSyncCompleted: true,
          hasMoreRemote: true,
          backfillOldestUid: 120,
        },
      ],
    };
    const syncResult = {
      syncedAccounts: 0,
      fetchedMessages: 0,
      errors: [],
      acceptedAccounts: ["acc-1"],
      inProgressAccounts: [],
    };
    const copyOtpResult = {
      copied: true,
      nativeNoticeSent: true,
      fallbackToastRequired: false,
    };

    const invoker = vi.fn(async (command: string) => {
      switch (command) {
        case TUULIK_COMMANDS.triggerAccountSync:
          return syncResult;
        case TUULIK_COMMANDS.listFolderSyncStates:
          return folderStates;
        case TUULIK_COMMANDS.copyMessageOtp:
          return copyOtpResult;
        default:
          throw new Error(`Unexpected command: ${command}`);
      }
    });

    const tauri = new TauriTransport(
      invoker as <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>,
    );

    expect(
      await tauri.triggerAccountSync({
        accountId: "acc-1",
        folderRole: "archive",
        fetchOlder: true,
      }),
    ).toEqual(syncResult);
    expect(await tauri.listFolderSyncStates({ accountId: "acc-1" })).toEqual(
      folderStates,
    );
    expect(await tauri.copyMessageOtp({ messageId: "msg-otp-1" })).toEqual(
      copyOtpResult,
    );

    expect(invoker).toHaveBeenNthCalledWith(1, "trigger_account_sync", {
      accountId: "acc-1",
      folderRole: "archive",
      fetchOlder: true,
    });
    expect(invoker).toHaveBeenNthCalledWith(2, "list_folder_sync_states", {
      accountId: "acc-1",
    });
    expect(invoker).toHaveBeenNthCalledWith(3, "copy_message_otp", {
      messageId: "msg-otp-1",
    });

    const mock = new BrowserMockTransport();
    const mockStates = await mock.listFolderSyncStates();
    expect(mockStates.states.length).toBeGreaterThan(0);
    expect(mockStates.states[0]?.folderRole).toBe("inbox");

    const otpDetail = await mock.getMessageDetail({
      messageId: "msg-otp-aliyun-01",
    });
    expect(otpDetail.bodyTruncated).toBe(false);
    expect(
      await mock.copyMessageOtp({ messageId: "msg-otp-aliyun-01" }),
    ).toEqual({
      copied: true,
      nativeNoticeSent: false,
      fallbackToastRequired: true,
    });
  });

  it("supports JSO-393 approval policy, pending approval review wake, and audit log commands", async () => {
    const initialPolicy = {
      reviewWindows: ["09:30", "18:00"],
      batchThreshold: 5,
      allowUrgentInteractive: false,
      urgentCooldownSecs: 300,
      thresholdCooldownSecs: 1800,
      proposalTtlSecs: 86400,
      lastUrgentPromptEpoch: null,
      lastTriggeredWindowKey: null,
      lastThresholdPromptEpoch: null,
      updatedAt: 1733500000,
    };
    const savedPolicy = {
      ...initialPolicy,
      reviewWindows: ["08:30", "20:00"],
      batchThreshold: 3,
      allowUrgentInteractive: true,
    };
    const wakePayload = {
      trigger: "scheduledWindow" as const,
      proposalIds: ["prop-1"],
      pendingCount: 1,
      urgent: false,
    };

    const invoker = vi.fn(async (command: string) => {
      switch (command) {
        case TUULIK_COMMANDS.getApprovalPolicy:
          return initialPolicy;
        case TUULIK_COMMANDS.saveApprovalPolicy:
          return savedPolicy;
        case TUULIK_COMMANDS.consumePendingApprovalReview:
          return wakePayload;
        default:
          throw new Error(`Unexpected command: ${command}`);
      }
    });

    const tauri = new TauriTransport(
      invoker as <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>,
    );

    expect(await tauri.getApprovalPolicy()).toEqual(initialPolicy);
    expect(
      await tauri.saveApprovalPolicy({
        reviewWindows: ["08:30", "20:00"],
        batchThreshold: 3,
        allowUrgentInteractive: true,
        urgentCooldownSecs: 300,
        thresholdCooldownSecs: 1800,
        proposalTtlSecs: 86400,
      }),
    ).toEqual(savedPolicy);
    expect(await tauri.consumePendingApprovalReview?.()).toEqual(wakePayload);

    expect(invoker).toHaveBeenNthCalledWith(1, "get_approval_policy");
    expect(invoker).toHaveBeenNthCalledWith(2, "save_approval_policy", {
      reviewWindows: ["08:30", "20:00"],
      batchThreshold: 3,
      allowUrgentInteractive: true,
      urgentCooldownSecs: 300,
      thresholdCooldownSecs: 1800,
      proposalTtlSecs: 86400,
    });
    expect(invoker).toHaveBeenNthCalledWith(
      3,
      "consume_pending_approval_review",
    );

    const mock = new BrowserMockTransport();
    const policy = await mock.getApprovalPolicy();
    expect(policy.thresholdCooldownSecs).toBe(1800);
    const updated = await mock.saveApprovalPolicy({
      reviewWindows: ["10:00"],
      batchThreshold: 4,
      allowUrgentInteractive: true,
      urgentCooldownSecs: 600,
      thresholdCooldownSecs: 1800,
      proposalTtlSecs: 172800,
    });
    expect(updated.reviewWindows).toEqual(["10:00"]);
    expect(updated.batchThreshold).toBe(4);
    expect(updated.allowUrgentInteractive).toBe(true);
  });

  it("invokes CLI install Tauri commands and updates BrowserMockTransport state", async () => {
    const installedStatus = {
      installed: true,
      inPath: true,
      supported: true,
      platform: "macos",
      channel: "dev",
      commandName: "tuulik-dev",
      installPath: "/usr/local/bin/tuulik-dev",
      targetPath: "/usr/local/bin/tuulik-dev",
      shadowedBy: null,
      unavailableReason: null,
    };
    const uninstalledStatus = {
      ...installedStatus,
      installed: false,
      inPath: false,
      installPath: null,
    };

    const invoker = vi.fn(async (command: string) => {
      switch (command) {
        case TUULIK_COMMANDS.getCliInstallStatus:
          return uninstalledStatus;
        case TUULIK_COMMANDS.installCliCommand:
          return installedStatus;
        case TUULIK_COMMANDS.uninstallCliCommand:
          return uninstalledStatus;
        default:
          throw new Error(`Unexpected command: ${command}`);
      }
    });

    const tauri = new TauriTransport(
      invoker as <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>,
    );
    expect(await tauri.getCliInstallStatus()).toEqual(uninstalledStatus);
    expect(await tauri.installCliCommand()).toEqual(installedStatus);
    expect(await tauri.uninstallCliCommand()).toEqual(uninstalledStatus);

    expect(invoker).toHaveBeenNthCalledWith(1, "get_cli_install_status");
    expect(invoker).toHaveBeenNthCalledWith(2, "install_cli_command");
    expect(invoker).toHaveBeenNthCalledWith(3, "uninstall_cli_command");

    const mock = new BrowserMockTransport();
    expect((await mock.getCliInstallStatus()).installed).toBe(false);
    const installed = await mock.installCliCommand();
    expect(installed.installed).toBe(true);
    expect(installed.installPath).toBe("/usr/local/bin/tuulik-dev");
    const uninstalled = await mock.uninstallCliCommand();
    expect(uninstalled.installed).toBe(false);
    expect(uninstalled.installPath).toBeNull();
  });

  it("allows adding the same email across gmail and outlook while rejecting exact duplicates", async () => {
    const mock = new BrowserMockTransport();

    const gmail = await mock.createAccount({
      email: "dual@gmail.com",
      displayName: "Dual Gmail",
      providerId: "gmail",
      authMode: "oauth2Pkce",
      imapHost: "imap.gmail.com",
      secret: "gmail-token",
    });
    const outlook = await mock.createAccount({
      email: "dual@gmail.com",
      displayName: "Dual Outlook",
      providerId: "outlook",
      authMode: "oauth2Pkce",
      imapHost: "outlook.office365.com",
      secret: "outlook-token",
    });

    expect(gmail.id).not.toBe(outlook.id);
    expect(gmail.providerId).toBe("gmail");
    expect(outlook.providerId).toBe("outlook");

    await expect(
      mock.createAccount({
        email: "dual@gmail.com",
        displayName: "Duplicate Gmail",
        providerId: "gmail",
        authMode: "oauth2Pkce",
        imapHost: "imap.gmail.com",
        secret: "dup-token",
      }),
    ).rejects.toThrow(/已存在/);

    const outlookDetection = await mock.detectMailProvider({
      email: "lijunsong2@gmail.com",
      providerId: "outlook",
    });
    expect(outlookDetection.providerId).toBe("outlook");
    expect(outlookDetection.imapHost).toBe("outlook.office365.com");

    const tauriInvoker = vi.fn(async () => outlookDetection);
    const tauri = new TauriTransport(
      tauriInvoker as <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>,
    );
    await tauri.detectMailProvider({
      email: "lijunsong2@gmail.com",
      providerId: "outlook",
    });
    expect(tauriInvoker).toHaveBeenCalledWith("detect_mail_provider", {
      email: "lijunsong2@gmail.com",
      providerId: "outlook",
    });
  });

  it("manages update settings, update checks, and skipped versions across mock and Tauri transports", async () => {
    const mock = new BrowserMockTransport();
    const initial = await mock.getUpdateSettings();
    expect(initial.autoCheck).toBe(true);
    expect(initial.includeBeta).toBe(false);
    expect(initial.skippedVersion).toBeNull();

    const saved = await mock.saveUpdateSettings({
      autoCheck: false,
      includeBeta: true,
    });
    expect(saved.autoCheck).toBe(false);
    expect(saved.includeBeta).toBe(true);

    const skipped = await mock.skipUpdateVersion("1.9.0");
    expect(skipped.skippedVersion).toBe("1.9.0");

    const stableCheck = await mock.checkForUpdates({
      includeBeta: false,
      lang: "zh-CN",
    });
    expect(stableCheck.updateAvailable).toBe(false);

    const betaCheck = await mock.checkForUpdates({
      includeBeta: true,
      lang: "zh-CN",
    });
    expect(betaCheck.updateAvailable).toBe(true);

    const invoker = vi.fn().mockResolvedValue(saved);
    const tauri = new TauriTransport(
      invoker as <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>,
    );
    await tauri.getUpdateSettings();
    await tauri.saveUpdateSettings({ autoCheck: false });
    await tauri.skipUpdateVersion("1.9.0");
    expect(invoker).toHaveBeenNthCalledWith(1, "get_update_settings");
    expect(invoker).toHaveBeenNthCalledWith(2, "save_update_settings", {
      autoCheck: false,
    });
    expect(invoker).toHaveBeenNthCalledWith(3, "skip_update_version", {
      version: "1.9.0",
    });
  });
});
