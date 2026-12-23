import { QueryClient } from "@tanstack/react-query";
import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { AppProviders } from "@/components/providers";
import { toast } from "@/components/ui/toast";
import { AppUpdateDialog } from "@/components/workbench/app-update-dialog";
import {
  applyAvailableUpdateEvent,
  applyUpdateProgressEvent,
  checkForAppUpdatesAction,
  openAppUpdateDialog,
  resetAppUpdateStoreForTests,
} from "@/services/queries/app-update";
import {
  BrowserMockTransport,
  type AppUpdateCheckDto,
  type DownloadAppUpdateResultDto,
  type TuulikTransport,
} from "@/services/transport";
import { createTestQueryClient } from "@/test/render";

function makeUpdateDto(overrides: Partial<AppUpdateCheckDto> = {}): AppUpdateCheckDto {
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
    notes: "### Highlights\n- Improved update checker",
    publishedAt: "2026-12-17T08:00:00Z",
    releaseUrl: "https://github.com/JsonLee12138/Tuulik/releases/tag/v1.3.0",
    asset: {
      filename: "Tuulik_1.3.0_aarch64.dmg",
      sha256: "deadbeef",
      size: 1024 * 1024 * 24,
    },
    usedFallback: false,
    ...overrides,
  };
}

function renderDialog(
  transport: TuulikTransport = new BrowserMockTransport(),
  queryClient: QueryClient = createTestQueryClient(),
) {
  return {
    queryClient,
    ...render(
      <AppProviders queryClient={queryClient} transport={transport} defaultThemePreference="light">
        <AppUpdateDialog />
      </AppProviders>,
    ),
  };
}

describe("AppUpdateDialog", () => {
  beforeEach(() => {
    resetAppUpdateStoreForTests();
  });

  it("downloads and applies a self-updatable release through readyToInstall", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    let resolveDownload!: (result: DownloadAppUpdateResultDto) => void;

    const downloadPromise = new Promise<DownloadAppUpdateResultDto>((resolve) => {
      resolveDownload = resolve;
    });

    const downloadSpy = vi.spyOn(transport, "downloadAppUpdate").mockReturnValue(downloadPromise);

    const applySpy = vi.spyOn(transport, "applyAppUpdate").mockResolvedValue({
      kind: "restartRequired",
      message: null,
      spawnedRelaunch: true,
      command: null,
      url: null,
    });

    renderDialog(transport);

    act(() => {
      applyAvailableUpdateEvent(makeUpdateDto());
      openAppUpdateDialog();
    });

    expect(await screen.findByText("发现 Tuulik 新版本")).toBeInTheDocument();
    expect(screen.getByText("v1.2.1")).toBeInTheDocument();
    expect(screen.getByText("v1.3.0")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "下载并更新" }));
    expect(downloadSpy).toHaveBeenCalledTimes(1);
    expect(await screen.findByText("正在下载并校验安装包…")).toBeInTheDocument();

    await act(async () => {
      applyUpdateProgressEvent({
        phase: "ready",
        version: "1.3.0",
        downloadedBytes: 1024,
        totalBytes: 1024,
        percent: 100,
        message: null,
      });
      resolveDownload({
        version: "1.3.0",
        filePath: "/tmp/tuulik.dmg",
        size: 1024,
      });
      await downloadPromise;
    });

    const installBtn = await screen.findByRole("button", {
      name: "立即重启并安装",
    });

    await user.click(installBtn);

    await waitFor(() => {
      expect(applySpy).toHaveBeenCalledTimes(1);
    });
  });

  it("skips the available version and closes the dialog", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const skipSpy = vi.spyOn(transport, "skipUpdateVersion");

    renderDialog(transport);

    act(() => {
      applyAvailableUpdateEvent(makeUpdateDto({ latestVersion: "1.4.0" }));
      openAppUpdateDialog();
    });

    await user.click(await screen.findByRole("button", { name: "跳过此版本" }));

    await waitFor(() => {
      expect(skipSpy).toHaveBeenCalledWith("1.4.0");
    });
    await waitFor(() => {
      expect(screen.queryByText("发现 Tuulik 新版本")).not.toBeInTheDocument();
    });
  });

  it("renders upgradeCommand and copy action when canSelfUpdate is false", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText },
      configurable: true,
    });

    renderDialog(transport);

    act(() => {
      applyAvailableUpdateEvent(
        makeUpdateDto({
          canSelfUpdate: false,
          installKind: "linux_system_package",
          upgradeCommand: "brew upgrade --cask tuulik",
          asset: null,
        }),
      );
      openAppUpdateDialog();
    });

    expect(await screen.findByText("brew upgrade --cask tuulik")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "下载并更新" })).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "复制升级命令" }));
    expect(writeText).toHaveBeenCalledWith("brew upgrade --cask tuulik");
  });

  it("displays up-to-date status when no newer version is found", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();

    const upToDateDto = makeUpdateDto({
      updateAvailable: false,
      latestVersion: "1.2.1",
      asset: null,
    });

    vi.spyOn(transport, "checkForUpdates").mockResolvedValue(upToDateDto);

    const { queryClient } = renderDialog(transport);

    await act(async () => {
      await checkForAppUpdatesAction(transport, queryClient, { openDialog: true });
    });

    expect(await screen.findByText("当前已是最新版本")).toBeInTheDocument();
    expect(screen.getByText("当前版本 v1.2.1 已是最新。")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "关闭" }));
    await waitFor(() => {
      expect(screen.queryByText("当前已是最新版本")).not.toBeInTheDocument();
    });
  });

  it("[TC-015] shows persistent timeout=0 update toast on available update and opens dialog on action click", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const addSpy = vi.spyOn(toast, "add");

    renderDialog(transport);

    act(() => {
      applyAvailableUpdateEvent(makeUpdateDto({ latestVersion: "1.5.0" }));
    });

    expect(addSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        id: "app-update-available-1.5.0",
        timeout: 0,
        title: expect.stringContaining("1.5.0"),
      }),
    );

    const actionBtn = await screen.findByRole("button", { name: "立即更新" });
    await user.click(actionBtn);

    expect(await screen.findByText("发现 Tuulik 新版本")).toBeInTheDocument();
    addSpy.mockRestore();
  });

  it("[TC-016] deduplicates update toast per version, suppresses dismissed version, and re-prompts for newer version", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const addSpy = vi.spyOn(toast, "add");

    renderDialog(transport);

    act(() => {
      applyAvailableUpdateEvent(makeUpdateDto({ latestVersion: "1.5.0" }));
      applyAvailableUpdateEvent(makeUpdateDto({ latestVersion: "1.5.0" }));
    });

    const v150Calls = addSpy.mock.calls.filter(
      (call) => call[0]?.id === "app-update-available-1.5.0",
    );

    expect(v150Calls).toHaveLength(1);

    // Manually dismiss toast for 1.5.0.
    const closeBtn = document.querySelector<HTMLButtonElement>('[data-slot="toast-close"]');
    expect(closeBtn).not.toBeNull();
    await user.click(closeBtn!);

    act(() => {
      applyAvailableUpdateEvent(makeUpdateDto({ latestVersion: "1.5.0" }));
    });

    const v150AfterDismiss = addSpy.mock.calls.filter(
      (call) => call[0]?.id === "app-update-available-1.5.0",
    );

    expect(v150AfterDismiss).toHaveLength(1);

    // Newer version 1.6.0 prompts again.
    act(() => {
      applyAvailableUpdateEvent(makeUpdateDto({ latestVersion: "1.6.0" }));
    });
    expect(await screen.findByRole("button", { name: "立即更新" })).toBeInTheDocument();

    const v160Calls = addSpy.mock.calls.filter(
      (call) => call[0]?.id === "app-update-available-1.6.0",
    );

    expect(v160Calls).toHaveLength(1);

    // Opening update dialog closes the persistent toast.
    act(() => {
      openAppUpdateDialog();
    });
    await waitFor(() => {
      expect(screen.queryByRole("button", { name: "立即更新" })).not.toBeInTheDocument();
    });
    addSpy.mockRestore();
  });

  it("[TC-017] never shows update toast when version is skipped or no update is available", () => {
    const transport = new BrowserMockTransport();
    const addSpy = vi.spyOn(toast, "add");

    renderDialog(transport);

    act(() => {
      applyAvailableUpdateEvent(makeUpdateDto({ latestVersion: "1.5.0", skippedByUser: true }));
      applyAvailableUpdateEvent(makeUpdateDto({ latestVersion: "1.5.1", updateAvailable: false }));
    });

    const updateToastCalls = addSpy.mock.calls.filter((call) =>
      String(call[0]?.id ?? "").startsWith("app-update-available-"),
    );

    expect(updateToastCalls).toHaveLength(0);
    expect(screen.queryByRole("button", { name: "立即更新" })).not.toBeInTheDocument();
    addSpy.mockRestore();
  });
});
