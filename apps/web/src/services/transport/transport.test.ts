import { describe, expect, it, vi } from "vitest";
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
});
