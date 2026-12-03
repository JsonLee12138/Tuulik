import { describe, expect, it, vi } from "vitest";
import {
  BrowserMockTransport,
  DEFAULT_MOCK_ACCOUNTS,
  DEFAULT_MOCK_AI_ROUTING,
  DEFAULT_MOCK_APPROVALS,
  DEFAULT_MOCK_CATEGORIES,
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

  it("invokes all 5 Day-1 Tauri command names with exact contract signatures", async () => {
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
        default:
          throw new Error(`Unexpected command: ${command}`);
      }
    });

    const transport = new TauriTransport(invoker as <T>(cmd: string) => Promise<T>);

    const [daemon, accounts, categories, approvals, aiRouting] = await Promise.all([
      transport.getDaemonStatus(),
      transport.listAccounts(),
      transport.listCategories(),
      transport.listPendingApprovals(),
      transport.getAiRoutingStatus(),
    ]);

    expect(invoker).toHaveBeenCalledTimes(5);
    expect(invoker).toHaveBeenNthCalledWith(1, "get_daemon_status");
    expect(invoker).toHaveBeenNthCalledWith(2, "list_accounts");
    expect(invoker).toHaveBeenNthCalledWith(3, "list_categories");
    expect(invoker).toHaveBeenNthCalledWith(4, "list_pending_approvals");
    expect(invoker).toHaveBeenNthCalledWith(5, "get_ai_routing_status");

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
      kind: expect.any(String),
      title: expect.any(String),
      affectedCount: expect.any(Number),
      source: expect.any(String),
      createdAt: expect.any(String),
      scheduledWindow: expect.any(String),
    });
    expect(aiRouting).toMatchObject({
      decisionProvider: expect.any(String),
      generativeProvider: expect.any(String),
      l0HitRate30d: expect.any(Number),
      aiCalls30d: expect.any(Number),
    });
  });

  it("propagates Tauri invoke errors without swallowing them", async () => {
    const ipcError = new Error("daemon socket disconnected");
    const invoker = vi.fn().mockRejectedValue(ipcError);
    const transport = new TauriTransport(invoker as <T>(cmd: string) => Promise<T>);

    await expect(transport.getDaemonStatus()).rejects.toThrow("daemon socket disconnected");
    await expect(transport.listAccounts()).rejects.toThrow("daemon socket disconnected");
    await expect(transport.listCategories()).rejects.toThrow("daemon socket disconnected");
    await expect(transport.listPendingApprovals()).rejects.toThrow("daemon socket disconnected");
    await expect(transport.getAiRoutingStatus()).rejects.toThrow("daemon socket disconnected");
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

  it("returns defensive clones from BrowserMockTransport", async () => {
    const transport = new BrowserMockTransport();
    const firstAccounts = await transport.listAccounts();
    const secondAccounts = await transport.listAccounts();

    expect(firstAccounts).toEqual(secondAccounts);
    expect(firstAccounts).not.toBe(secondAccounts);
    expect(firstAccounts[0]).not.toBe(secondAccounts[0]);
  });
});
