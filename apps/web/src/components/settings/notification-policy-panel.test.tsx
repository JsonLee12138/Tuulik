import { QueryClient } from "@tanstack/react-query";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import { BrowserMockTransport, type TuulikTransport } from "@/services/transport";
import { NotificationPolicyPanel } from "./notification-policy-panel";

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

describe("NotificationPolicyPanel", () => {
  it("validates interval & HH:mm fixed times, manages badges/switches, and persists policy", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const saveSpy = vi.spyOn(transport, "saveNotificationPolicy");

    renderWithProviders(<NotificationPolicyPanel />, transport);

    expect(await screen.findByText("Digest 合并摘要节奏")).toBeInTheDocument();
    expect(screen.getByText("09:00")).toBeInTheDocument();
    expect(screen.getByText("13:30")).toBeInTheDocument();
    expect(screen.getByText("18:30")).toBeInTheDocument();

    // Pick 60 min preset
    await user.click(screen.getByRole("button", { name: "60 分钟" }));

    // Invalid fixed time shows validation error
    const timeInput = screen.getByLabelText("新增固定推送时间点");
    await user.type(timeInput, "25:99");
    await user.click(screen.getByRole("button", { name: "添加时间点" }));
    expect(
      screen.getByText("请使用 24 小时制 HH:mm 格式（例如 09:00 或 18:30）"),
    ).toBeInTheDocument();

    // Valid fixed time adds, sorts, and deduplicates
    await user.clear(timeInput);
    await user.type(timeInput, "11:15");
    await user.click(screen.getByRole("button", { name: "添加时间点" }));
    expect(screen.getByText("11:15")).toBeInTheDocument();

    // Remove 13:30
    await user.click(screen.getByRole("button", { name: "移除推送时间 13:30" }));
    expect(screen.queryByText("13:30")).not.toBeInTheDocument();

    // Toggle OTP bypass quiet hours off
    await user.click(
      screen.getByRole("switch", { name: "验证码穿透免打扰时段" }),
    );

    // Save
    await user.click(screen.getByRole("button", { name: "保存通知策略" }));
    await waitFor(() => {
      expect(saveSpy).toHaveBeenCalledWith({
        digestIntervalMinutes: 60,
        digestFixedTimes: ["09:00", "11:15", "18:30"],
        quietHoursEnabled: true,
        quietHoursStart: "23:00",
        quietHoursEnd: "08:00",
        otpBypassQuietHours: false,
        otpBypassSilent: true,
        digestDeliveryMode: "nativeThreadStack",
      });
    });
    expect(await screen.findByText("风铃通知策略已保存")).toBeInTheDocument();
  });

  it("aligns validation with Rust (1..=1440 interval, <=24 fixed times, quiet hours aria-invalid even when disabled, non-zero empty draft)", async () => {
    const user = userEvent.setup();
    const twentyFourTimes = Array.from({ length: 24 }, (_, idx) =>
      `${String(idx).padStart(2, "0")}:00`,
    );
    const transport = new BrowserMockTransport({
      notificationPolicy: {
        digestIntervalMinutes: 30,
        digestFixedTimes: twentyFourTimes,
        quietHoursEnabled: false,
        quietHoursStart: "invalid",
        quietHoursEnd: "08:00",
        otpBypassQuietHours: true,
        otpBypassSilent: true,
        digestDeliveryMode: "nativeThreadStack",
      },
    });
    const saveSpy = vi.spyOn(transport, "saveNotificationPolicy");

    renderWithProviders(<NotificationPolicyPanel />, transport);
    const intervalInput = await screen.findByLabelText("自定义合并摘要间隔（分钟）");

    // Clearing interval input keeps empty string (does not snap to 0) and shows validation error
    await user.clear(intervalInput);
    expect(intervalInput).toHaveValue(null);
    expect(
      screen.getByText("合并摘要间隔需为 1 至 1440 之间的整数分钟"),
    ).toBeInTheDocument();

    // 1 minute is valid
    await user.type(intervalInput, "1");
    expect(
      screen.queryByText("合并摘要间隔需为 1 至 1440 之间的整数分钟"),
    ).not.toBeInTheDocument();

    // Adding a 25th fixed time is blocked with clear message
    await user.type(screen.getByLabelText("新增固定推送时间点"), "23:30");
    await user.click(screen.getByRole("button", { name: "添加时间点" }));
    expect(screen.getByText("固定推送时间点最多支持 24 个")).toBeInTheDocument();

    // Submitting with invalid quietHoursStart fails even when quietHoursEnabled is false and wires aria-invalid + aria-describedby
    await user.click(screen.getByRole("button", { name: "保存通知策略" }));
    const quietStart = screen.getByLabelText("免打扰开始时间");
    expect(quietStart).toHaveAttribute("aria-invalid", "true");
    expect(quietStart).toHaveAttribute("aria-describedby");
    expect(
      screen.getByText("请填写有效的免打扰起止时间（24 小时制 HH:mm）"),
    ).toBeInTheDocument();
    expect(saveSpy).not.toHaveBeenCalled();
  });

  it("renders explicit user-friendly guidance banner without technical jargon when OS notification status is unsupported", async () => {
    const transport = new BrowserMockTransport({
      osNotificationPermissionStatus: "unsupported",
    });

    renderWithProviders(<NotificationPolicyPanel />, transport);

    expect(await screen.findByText("未通过应用包运行")).toBeInTheDocument();
    const bannerTitle = screen.getByText("系统通知图标与点击打开暂不可用");
    expect(bannerTitle).toBeInTheDocument();

    const text = document.body.textContent ?? "";
    expect(text).toContain("桌面已安装的 Tuulik 应用或开发应用包");
    for (const jargon of [
      "NSBundle",
      "Bundle ID",
      "osascript",
      "Script Editor",
      "Target",
      "lsregister",
    ]) {
      expect(text).not.toContain(jargon);
    }
    expect(
      screen.queryByRole("button", { name: "允许系统通知" }),
    ).not.toBeInTheDocument();
  });

  it("toggles digestDeliveryMode between 系统分组展开 and 单条摘要抽屉 without technical jargon", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const saveSpy = vi.spyOn(transport, "saveNotificationPolicy");

    renderWithProviders(<NotificationPolicyPanel />, transport);

    const group = await screen.findByRole("radiogroup", {
      name: "合并通知展示方式",
    });
    const nativeStackRadio = within(group).getByRole("radio", {
      name: /系统分组展开/,
    });
    const summaryCardRadio = within(group).getByRole("radio", {
      name: /单条摘要抽屉/,
    });
    expect(nativeStackRadio).toHaveAttribute("aria-checked", "true");
    expect(summaryCardRadio).toHaveAttribute("aria-checked", "false");

    const sectionText = group.parentElement?.textContent ?? "";
    for (const jargon of [
      "G1",
      "G2",
      "Digest",
      "IPC",
      "OTP",
      "Cache",
      "NativeThreadStack",
      "Bundle ID",
      "macOS",
      "WinRT",
    ]) {
      expect(sectionText).not.toContain(jargon);
    }

    await user.click(summaryCardRadio);
    expect(summaryCardRadio).toHaveAttribute("aria-checked", "true");

    await user.click(screen.getByRole("button", { name: "保存通知策略" }));
    await waitFor(() => {
      expect(saveSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          digestDeliveryMode: "singleSummaryCard",
        }),
      );
    });
  });
});
