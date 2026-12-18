import fs from "node:fs";
import path from "node:path";
import vm from "node:vm";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { THEME_STORAGE_KEY } from "./theme";

const WEB_ROOT = path.resolve(import.meta.dirname, "../..");
const THEME_INIT_PATH = path.join(WEB_ROOT, "public/theme-init.js");
const ROOT_ROUTE_PATH = path.join(WEB_ROOT, "src/routes/__root.tsx");

function runThemeInitScript() {
  const source = fs.readFileSync(THEME_INIT_PATH, "utf8");
  vm.runInThisContext(source);
}

describe("External CSP-compliant theme-init.js", () => {
  const originalMatchMedia = window.matchMedia;

  beforeEach(() => {
    window.localStorage.clear();
    document.documentElement.classList.remove("dark");
    document.documentElement.style.colorScheme = "";
  });

  afterEach(() => {
    vi.restoreAllMocks();
    Object.defineProperty(window, "matchMedia", {
      writable: true,
      configurable: true,
      value: originalMatchMedia,
    });
  });

  it("is loaded via external <script src='/theme-init.js'> in __root.tsx without inline theme script", () => {
    const rootRouteSource = fs.readFileSync(ROOT_ROUTE_PATH, "utf8");
    const themeScriptSource = fs.readFileSync(THEME_INIT_PATH, "utf8");

    expect(rootRouteSource).toContain('<script src="/theme-init.js" />');
    expect(rootRouteSource).not.toContain("dangerouslySetInnerHTML");
    expect(rootRouteSource).not.toContain("THEME_INIT_SCRIPT");
    expect(themeScriptSource).toContain(THEME_STORAGE_KEY);
  });

  it("applies .dark and colorScheme immediately when stored preference is dark", () => {
    window.localStorage.setItem(THEME_STORAGE_KEY, "dark");

    runThemeInitScript();

    expect(document.documentElement.classList.contains("dark")).toBe(true);
    expect(document.documentElement.style.colorScheme).toBe("dark");
  });

  it("keeps light mode when stored preference is light even if system prefers dark", () => {
    window.localStorage.setItem(THEME_STORAGE_KEY, "light");
    document.documentElement.classList.add("dark");
    Object.defineProperty(window, "matchMedia", {
      writable: true,
      configurable: true,
      value: vi.fn().mockReturnValue({ matches: true }),
    });

    runThemeInitScript();

    expect(document.documentElement.classList.contains("dark")).toBe(false);
    expect(document.documentElement.style.colorScheme).toBe("light");
  });

  it("falls back to prefers-color-scheme: dark when preference is system or unset", () => {
    Object.defineProperty(window, "matchMedia", {
      writable: true,
      configurable: true,
      value: vi.fn().mockReturnValue({ matches: true }),
    });

    runThemeInitScript();

    expect(document.documentElement.classList.contains("dark")).toBe(true);
    expect(document.documentElement.style.colorScheme).toBe("dark");
  });

  it("swallows storage access exceptions safely", () => {
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new DOMException("Access denied", "SecurityError");
    });

    expect(() => runThemeInitScript()).not.toThrow();
  });
});
