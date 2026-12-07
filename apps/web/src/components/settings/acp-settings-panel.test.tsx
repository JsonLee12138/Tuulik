import { QueryClient } from "@tanstack/react-query";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import { BrowserMockTransport } from "@/services/transport";
import { AcpSettingsPanel } from "./acp-settings-panel";

function createTestQueryClient() {
  return new QueryClient({
    defaultOptions: {
      queries: { retry: false, gcTime: 0 },
    },
  });
}

describe("AcpSettingsPanel", () => {
  it("supports preset defaults, OTP privacy warning, probe handshake, and saving config", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const saveSpy = vi.spyOn(transport, "saveAcpConfig");
    const probeSpy = vi.spyOn(transport, "probeAcpConnection");

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
        defaultLanguage="zh-CN"
      >
        <AcpSettingsPanel />
      </AppProviders>,
    );

    const enableSwitch = await screen.findByRole("switch", {
      name: "启用 ACP 外部智能体转发",
    });
    expect(enableSwitch).toHaveAttribute("aria-checked", "false");

    const otpSwitch = screen.getByRole("switch", {
      name: "允许向 ACP 发送验证码邮件",
    });
    expect(otpSwitch).toHaveAttribute("aria-checked", "false");
    expect(screen.queryByText("验证码转发已开启")).not.toBeInTheDocument();

    await user.click(enableSwitch);
    await user.click(
      screen.getByRole("combobox", { name: "选择 ACP Agent 预设" }),
    );
    await user.click(
      await screen.findByRole("option", { name: "Codex (codex-acp)" }),
    );
    expect(screen.getByRole("textbox", { name: "ACP 可执行命令" })).toHaveValue(
      "codex-acp",
    );

    await user.type(
      screen.getByRole("textbox", { name: "ACP 全局提示词" }),
      "Summarize urgent mail briefly.",
    );

    await user.click(
      screen.getByRole("switch", { name: "推送每条消息更新" }),
    );
    await user.click(otpSwitch);
    expect(screen.getByText("验证码转发已开启")).toBeInTheDocument();

    await user.click(
      screen.getByRole("button", { name: "测试 ACP 握手连接" }),
    );
    expect(await screen.findByText(/ACP 握手成功/)).toBeInTheDocument();
    expect(probeSpy).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole("button", { name: "保存 ACP 配置" }));
    await waitFor(() => {
      expect(saveSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          enabled: true,
          agentPreset: "codex",
          command: "codex-acp",
          forwardAnalyzedNotifications: true,
          forwardEveryMessageUpdate: true,
          allowVerificationCodes: true,
          systemPrompt: "Summarize urgent mail briefly.",
        }),
      );
    });
    expect(await screen.findByText("ACP 配置已保存")).toBeInTheDocument();
  });

  it("displays resolved executable path, authMethods, and performs interactive ACP sign-in", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const probeSpy = vi
      .spyOn(transport, "probeAcpConnection")
      .mockResolvedValueOnce({
        ok: true,
        protocolVersion: "1",
        agentName: "agy",
        agentVersion: "1.5.25",
        resolvedCommand: "/Users/jsonlee/.local/bin/agy",
        authenticated: false,
        authMethods: [
          { id: "oauth-personal", name: "Log in with Google", description: null },
          { id: "gemini-api-key", name: "Gemini API Key", description: null },
        ],
        latencyMs: 38,
        message: "ACP 握手成功：agy 1.5.25（需要登录认证）",
      })
      .mockResolvedValueOnce({
        ok: true,
        protocolVersion: "1",
        agentName: "agy",
        agentVersion: "1.5.25",
        resolvedCommand: "/Users/jsonlee/.local/bin/agy",
        authenticated: true,
        authMethods: [
          { id: "oauth-personal", name: "Log in with Google", description: null },
        ],
        latencyMs: 24,
        message: "ACP 握手成功：agy 1.5.25（已登录）",
      });
    const authSpy = vi
      .spyOn(transport, "authenticateAcpAgent")
      .mockResolvedValueOnce({
        ok: true,
        authenticated: true,
        methodId: "gemini-api-key",
        message: "Signed in via gemini-api-key",
      });

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
        defaultLanguage="zh-CN"
      >
        <AcpSettingsPanel />
      </AppProviders>,
    );

    await screen.findByRole("switch", { name: "启用 ACP 外部智能体转发" });
    await user.click(screen.getByRole("button", { name: "测试 ACP 握手连接" }));

    expect(await screen.findByText("/Users/jsonlee/.local/bin/agy")).toBeInTheDocument();
    expect(screen.getByText("需登录")).toBeInTheDocument();
    expect(probeSpy).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole("combobox", { name: "选择 ACP 登录认证方式" }));
    await user.click(await screen.findByRole("option", { name: "Gemini API Key" }));
    await user.click(screen.getByRole("button", { name: "登录 ACP Agent" }));

    await waitFor(() => {
      expect(authSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          methodId: "gemini-api-key",
        }),
      );
    });
    expect(await screen.findByText("ACP 登录成功")).toBeInTheDocument();
    expect(await screen.findByText("已登录")).toBeInTheDocument();
  });
});
