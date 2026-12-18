import { QueryClient } from "@tanstack/react-query";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import { SoftwareUpdateCard } from "@/components/settings/software-update-card";
import { AppUpdateDialog } from "@/components/workbench/app-update-dialog";
import { resetAppUpdateStoreForTests } from "@/services/queries/app-update";
import {
  BrowserMockTransport,
  type AppUpdateCheckDto,
  type TuulikTransport,
} from "@/services/transport";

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

function makeAvailableUpdate(): AppUpdateCheckDto {
  return {
    currentVersion: "1.2.1",
    latestVersion: "1.3.0",
    updateAvailable: true,
    channel: "stable",
    resolvedChannel: "stable",
    isPrerelease: false,
    skippedByUser: false,
    installKind: "mac_app_bundle",
    canSelfUpdate: true,
    upgradeCommand: "",
    notes: "- Bug fixes",
    publishedAt: "2026-12-17T08:00:00Z",
    releaseUrl: "https://github.com/JsonLee12138/Tuulik/releases/tag/v1.3.0",
    asset: {
      filename: "Tuulik_1.3.0_aarch64.dmg",
      sha256: "deadbeef",
      size: 1024 * 1024 * 20,
    },
    usedFallback: false,
  };
}

function renderCard(
  transport: TuulikTransport = new BrowserMockTransport(),
  queryClient: QueryClient = createTestQueryClient(),
) {
  return render(
    <AppProviders
      queryClient={queryClient}
      transport={transport}
      defaultThemePreference="light"
    >
      <SoftwareUpdateCard />
      <AppUpdateDialog />
    </AppProviders>,
  );
}

describe("SoftwareUpdateCard", () => {
  beforeEach(() => {
    resetAppUpdateStoreForTests();
  });

  it("persists autoCheck and includeBeta toggles via saveUpdateSettings", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const saveSpy = vi.spyOn(transport, "saveUpdateSettings");

    renderCard(transport);

    const autoCheckSwitch = await screen.findByRole("switch", {
      name: "自动检查更新",
    });
    const betaSwitch = screen.getByRole("switch", {
      name: "接收 Beta 预览版更新",
    });

    expect(autoCheckSwitch).toHaveAttribute("aria-checked", "true");
    expect(betaSwitch).toHaveAttribute("aria-checked", "false");

    await user.click(autoCheckSwitch);
    await waitFor(() => {
      expect(saveSpy).toHaveBeenCalledWith({ autoCheck: false });
    });

    await user.click(betaSwitch);
    await waitFor(() => {
      expect(saveSpy).toHaveBeenCalledWith({ includeBeta: true });
    });
  });

  it("opens AppUpdateDialog when manual check finds a newer version", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const checkSpy = vi
      .spyOn(transport, "checkForUpdates")
      .mockResolvedValue(makeAvailableUpdate());

    renderCard(transport);

    const checkBtn = await screen.findByRole("button", { name: "检查更新" });
    await user.click(checkBtn);

    await waitFor(() => {
      expect(checkSpy).toHaveBeenCalledWith(
        expect.objectContaining({ includeBeta: false }),
      );
    });
    expect(await screen.findByText("发现 Tuulik 新版本")).toBeInTheDocument();
  });

  it("shows an up-to-date toast when manual check finds no updates", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    vi.spyOn(transport, "checkForUpdates").mockResolvedValue({
      ...makeAvailableUpdate(),
      updateAvailable: false,
      latestVersion: "1.2.1",
      asset: null,
    });

    renderCard(transport);

    const checkBtn = await screen.findByRole("button", { name: "检查更新" });
    await user.click(checkBtn);

    expect(await screen.findByText("当前已是最新版本")).toBeInTheDocument();
    expect(
      document.querySelector('[data-slot="dialog-content"]'),
    ).not.toBeInTheDocument();
  });
});
