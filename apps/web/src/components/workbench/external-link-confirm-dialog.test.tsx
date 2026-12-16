import { QueryClient } from "@tanstack/react-query";
import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import { requestExternalLinkAction } from "@/lib/external-link-preference";
import { BrowserMockTransport, type TuulikTransport } from "@/services/transport";
import { GlobalExternalLinkDialogHost } from "./external-link-confirm-dialog";

const STORAGE_KEY = "tuulik.externalLinkAction";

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

function renderHost(transport: TuulikTransport = new BrowserMockTransport()) {
  const queryClient = createTestQueryClient();
  return {
    transport,
    ...render(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <GlobalExternalLinkDialogHost />
      </AppProviders>,
    ),
  };
}

describe("GlobalExternalLinkDialogHost", () => {
  beforeEach(() => {
    window.localStorage.removeItem(STORAGE_KEY);
    vi.useRealTimers();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    window.localStorage.removeItem(STORAGE_KEY);
  });

  it("shows confirmation dialog with 3 actions by default and cancels without persisting preference", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const openSpy = vi.spyOn(transport, "openExternalUrl").mockResolvedValue(undefined);
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });

    renderHost(transport);

    act(() => {
      requestExternalLinkAction("https://example.com/verify?token=abc");
    });

    expect(
      await screen.findByText("https://example.com/verify?token=abc"),
    ).toBeInTheDocument();

    const checkbox = screen.getByRole("checkbox");
    expect(checkbox).not.toBeChecked();
    await user.click(checkbox);
    expect(checkbox).toBeChecked();

    await user.click(screen.getByRole("button", { name: /^取消$|^Cancel$/ }));

    await waitFor(() => {
      expect(
        screen.queryByText("https://example.com/verify?token=abc"),
      ).not.toBeInTheDocument();
    });
    expect(openSpy).not.toHaveBeenCalled();
    expect(writeText).not.toHaveBeenCalled();
    expect(window.localStorage.getItem(STORAGE_KEY)).toBeNull();
  });

  it("copies link and persists 'copy' preference when remember checkbox is checked", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });

    renderHost(transport);

    act(() => {
      requestExternalLinkAction("https://example.com/copy-me");
    });

    await screen.findByText("https://example.com/copy-me");
    await user.click(screen.getByRole("checkbox"));
    await user.click(
      screen.getByRole("button", { name: /复制链接|Copy link/ }),
    );

    await waitFor(() => {
      expect(writeText).toHaveBeenCalledWith("https://example.com/copy-me");
    });
    expect(window.localStorage.getItem(STORAGE_KEY)).toBe("copy");
  });

  it("opens external browser and persists 'open' preference when remember checkbox is checked", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const openSpy = vi.spyOn(transport, "openExternalUrl").mockResolvedValue(undefined);

    renderHost(transport);

    act(() => {
      requestExternalLinkAction("mailto:support@example.com");
    });

    await screen.findByText("mailto:support@example.com");
    await user.click(screen.getByRole("checkbox"));
    await user.click(
      screen.getByRole("button", { name: /外部浏览器打开|Open in external browser/ }),
    );

    await waitFor(() => {
      expect(openSpy).toHaveBeenCalledWith("mailto:support@example.com");
    });
    expect(window.localStorage.getItem(STORAGE_KEY)).toBe("open");
  });

  it("skips dialog and immediately opens browser when 'open' preference is saved", async () => {
    window.localStorage.setItem(STORAGE_KEY, "open");
    const transport = new BrowserMockTransport();
    const openSpy = vi.spyOn(transport, "openExternalUrl").mockResolvedValue(undefined);

    renderHost(transport);

    act(() => {
      requestExternalLinkAction("https://example.com/direct-open");
    });

    await waitFor(() => {
      expect(openSpy).toHaveBeenCalledWith("https://example.com/direct-open");
    });
    expect(
      screen.queryByRole("button", { name: /外部浏览器打开|Open in external browser/ }),
    ).not.toBeInTheDocument();
  });

  it("skips dialog and falls back to transport.copyExternalUrl when navigator clipboard rejects under 'copy' preference", async () => {
    window.localStorage.setItem(STORAGE_KEY, "copy");
    const transport = new BrowserMockTransport();
    const copyFallbackSpy = vi
      .spyOn(transport, "copyExternalUrl")
      .mockResolvedValue(undefined);
    const writeText = vi.fn().mockRejectedValue(new Error("not focused"));
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });

    renderHost(transport);

    act(() => {
      requestExternalLinkAction("https://example.com/direct-copy");
    });

    await waitFor(() => {
      expect(copyFallbackSpy).toHaveBeenCalledWith(
        "https://example.com/direct-copy",
      );
    });
    expect(
      screen.queryByRole("button", { name: /复制链接|Copy link/ }),
    ).not.toBeInTheDocument();
  });
});
