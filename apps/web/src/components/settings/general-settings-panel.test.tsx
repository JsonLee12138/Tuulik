import { QueryClient } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { AppProviders } from "@/components/providers";
import { BrowserMockTransport, type TuulikTransport } from "@/services/transport";
import { GeneralSettingsPanel } from "./general-settings-panel";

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

function renderWithProviders(
  ui: React.ReactElement,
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
    expect(window.localStorage.getItem("tuulik.externalLinkAction")).toBe(
      "open",
    );

    await user.click(
      screen.getByRole("button", {
        name: /始终复制链接|Always copy link/,
      }),
    );
    expect(window.localStorage.getItem("tuulik.externalLinkAction")).toBe(
      "copy",
    );
  });
});
