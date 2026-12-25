import { QueryClient } from "@tanstack/react-query";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vite-plus/test";
import { AppProviders } from "@/components/providers";
import { BrowserMockTransport, type TuulikTransport } from "@/services/transport";
import { GeneralSettingsPanel } from "./general-settings-panel";
import { createTestQueryClient } from "@/test/render";

function renderWithProviders(
  ui: React.ReactElement,
  transport: TuulikTransport = new BrowserMockTransport(),
  queryClient: QueryClient = createTestQueryClient(),
) {
  return {
    queryClient,
    ...render(
      <AppProviders queryClient={queryClient} transport={transport} defaultThemePreference="light">
        {ui}
      </AppProviders>,
    ),
  };
}

describe("GeneralSettingsPanel", () => {
  it("defaults to 'Follow System' and supports switching back after manual locale selection", async () => {
    const user = userEvent.setup();
    window.localStorage.removeItem("tuulik.locale");

    renderWithProviders(<GeneralSettingsPanel />);

    const followSystemLangBtn = await screen.findByRole("button", {
      name: /跟随系统.*自动匹配当前操作系统首选语言/,
    });

    expect(followSystemLangBtn).toHaveAttribute("aria-pressed", "true");

    await user.click(screen.getByRole("button", { name: /English/ }));
    expect(window.localStorage.getItem("tuulik.locale")).toBe("en");

    await user.click(
      screen.getByRole("button", {
        name: /Follow system|跟随系统.*自动匹配/i,
      }),
    );
    expect(window.localStorage.getItem("tuulik.locale")).toBe("system");
  });

  it("switches interface language to Japanese and Korean", async () => {
    const user = userEvent.setup();
    window.localStorage.removeItem("tuulik.locale");

    renderWithProviders(<GeneralSettingsPanel />);

    await user.click(await screen.findByRole("button", { name: /日本語/ }));
    expect(window.localStorage.getItem("tuulik.locale")).toBe("ja");

    await user.click(screen.getByRole("button", { name: /한국어/ }));
    expect(window.localStorage.getItem("tuulik.locale")).toBe("ko");
  });

  it("defaults external link preference to 'ask' and allows switching to 'open' and 'copy'", async () => {
    const user = userEvent.setup();
    window.localStorage.removeItem("tuulik.externalLinkAction");

    renderWithProviders(<GeneralSettingsPanel />);

    const askBtn = await screen.findByRole("button", {
      name: /每次询问（默认）|Ask every time \(Default\)/,
    });

    expect(askBtn).toHaveAttribute("aria-pressed", "true");

    await user.click(
      screen.getByRole("button", {
        name: /始终外部浏览器打开|Always open in browser/,
      }),
    );
    expect(window.localStorage.getItem("tuulik.externalLinkAction")).toBe("open");

    await user.click(
      screen.getByRole("button", {
        name: /始终复制链接|Always copy link/,
      }),
    );
    expect(window.localStorage.getItem("tuulik.externalLinkAction")).toBe("copy");
  });

  it("opens confirmation dialog and calls resetMessageCache on confirm", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const resetSpy = vi.spyOn(transport, "resetMessageCache");

    renderWithProviders(<GeneralSettingsPanel />, transport);

    await user.click(
      await screen.findByRole("button", {
        name: /清理缓存并重新同步|Clear Cache & Resync/,
      }),
    );

    const confirmBtn = await screen.findByRole("button", {
      name: /确认清理并同步|Clear & Resync/,
    });

    await user.click(confirmBtn);

    await waitFor(() => {
      expect(resetSpy).toHaveBeenCalledWith({});
    });
    await waitFor(() => {
      expect(
        screen.queryByRole("button", {
          name: /确认清理并同步|Clear & Resync/,
        }),
      ).not.toBeInTheDocument();
    });
  });
});
