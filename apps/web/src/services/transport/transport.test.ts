import { beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { DataValue } from "@/lib/utils";
import {
  BrowserMockTransport,
  DEFAULT_MOCK_DAEMON_STATUS,
  TUULIK_COMMANDS,
  TauriTransport,
  createTuulikTransport,
  isTauriRuntime,
} from "./index";
import type { TauriCommandArgs, TauriInvoker } from "./tauri-transport";

function asTauriInvoker(
  invoker: (command: string, args?: TauriCommandArgs) => Promise<DataValue | object>,
): TauriInvoker {
  return (command, args) =>
    // SAFETY: Mock Tauri invokers return the test fixture shaped for each command's generic `T`.
    (args === undefined ? invoker(command) : invoker(command, args)) as Promise<never>;
}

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

  it("propagates Tauri invoke errors without swallowing them", async () => {
    const ipcError = new Error("daemon socket disconnected");
    const invoker = vi.fn().mockRejectedValue(ipcError);
    const transport = new TauriTransport(asTauriInvoker(invoker));

    await expect(transport.getDaemonStatus()).rejects.toThrow("daemon socket disconnected");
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

  it("omits args for no-arg commands, passes flat camelCase args, and strips undefined optionals", async () => {
    const invoker = vi.fn(async (command: string) => {
      switch (command) {
        case TUULIK_COMMANDS.getDaemonStatus:
          return DEFAULT_MOCK_DAEMON_STATUS;
        case TUULIK_COMMANDS.listMessages:
          return { items: [], total: 0, hasMore: false };
        case TUULIK_COMMANDS.deleteCredential:
          return { deleted: true };
        default:
          throw new Error(`Unexpected command: ${command}`);
      }
    });

    const transport = new TauriTransport(asTauriInvoker(invoker));

    await transport.getDaemonStatus();
    await transport.deleteCredential({ id: "ai.anthropic.primary" });
    await transport.listMessages({
      accountId: undefined,
      categoryId: "verification",
      unreadOnly: true,
      limit: 20,
      cursor: undefined,
    });

    expect(invoker).toHaveBeenNthCalledWith(1, "get_daemon_status");
    expect(invoker).toHaveBeenNthCalledWith(2, "delete_credential", {
      id: "ai.anthropic.primary",
    });
    expect(invoker).toHaveBeenNthCalledWith(3, "list_messages", {
      categoryId: "verification",
      unreadOnly: true,
      limit: 20,
    });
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

    expect(await transport.deleteCredential({ id: "ai.custom.local" })).toEqual({
      deleted: true,
    });
    expect(await transport.deleteCredential({ id: "ai.custom.local" })).toEqual({
      deleted: false,
    });
  });
});
