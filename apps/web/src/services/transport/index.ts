import {
  BrowserMockTransport,
  type BrowserMockTransportOptions,
} from "./browser-mock-transport";
import { TauriTransport, type TauriInvoker } from "./tauri-transport";
import type { TransportMode, TuulikTransport } from "./types";

export interface TauriWindowLike {
  __TAURI_INTERNALS__?: unknown;
}

export function isTauriRuntime(
  win: TauriWindowLike | undefined = typeof window !== "undefined"
    ? (window as TauriWindowLike)
    : undefined,
): boolean {
  return Boolean(
    win &&
      typeof win === "object" &&
      "__TAURI_INTERNALS__" in win &&
      win.__TAURI_INTERNALS__ !== undefined &&
      win.__TAURI_INTERNALS__ !== null,
  );
}

export interface CreateTransportOptions {
  mode?: TransportMode;
  window?: TauriWindowLike;
  invoker?: TauriInvoker;
  mockOptions?: BrowserMockTransportOptions;
}

export function createTuulikTransport(options: CreateTransportOptions = {}): TuulikTransport {
  const mode = options.mode ?? (isTauriRuntime(options.window) ? "tauri" : "browser-mock");
  if (mode === "tauri") {
    return new TauriTransport(options.invoker);
  }
  return new BrowserMockTransport(options.mockOptions);
}

export * from "./types";
export * from "./tauri-transport";
export * from "./browser-mock-transport";
