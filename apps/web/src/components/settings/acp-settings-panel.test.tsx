import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vite-plus/test";
import { AppProviders } from "@/components/providers";
import { BrowserMockTransport } from "@/services/transport";
import { AcpSettingsPanel } from "./acp-settings-panel";
import { createTestQueryClient } from "@/test/render";

describe("AcpSettingsPanel", () => {
  it("lists only detected agents + custom, supports model/permissionPolicy/test event, OTP warning, and saving config", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const saveSpy = vi.spyOn(transport, "saveAcpConfig");
    const probeSpy = vi.spyOn(transport, "probeAcpConnection");
    const listModelsSpy = vi.spyOn(transport, "listAcpModels");
    const sendTestEventSpy = vi.spyOn(transport, "sendAcpTestEvent");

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

    // Wait for detected agent list and verify uninstalled agents (grok/gemini) are absent
    await screen.findByText("Antigravity CLI (agy 1.5.25)");
    await user.click(enableSwitch);
    await user.click(screen.getByRole("combobox", { name: "选择 ACP Agent 预设" }));
    expect(screen.queryByRole("option", { name: /grok/i })).not.toBeInTheDocument();
    expect(screen.queryByRole("option", { name: /gemini/i })).not.toBeInTheDocument();

    // Selecting NeedsAdapter agent shows adapter installation command hint
    await user.click(await screen.findByRole("option", { name: "Claude Code ACP (需安装适配器)" }));
    expect(screen.getByText("npx -y @agentclientprotocol/claude-agent-acp")).toBeInTheDocument();

    // Switch to installed Codex ACP agent
    await user.click(screen.getByRole("combobox", { name: "选择 ACP Agent 预设" }));
    await user.click(await screen.findByRole("option", { name: "Codex CLI (codex-acp 0.1.0)" }));

    // Advanced launch fields are collapsed by default for non-custom presets
    expect(screen.queryByRole("textbox", { name: "ACP 可执行命令" })).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /高级启动配置/ }));
    expect(screen.getByRole("textbox", { name: "ACP 可执行命令" })).toHaveValue("codex-acp");

    // Refresh and select ACP model
    await user.click(screen.getByRole("button", { name: "检测当前 CLI 工具可用的模型列表" }));
    await waitFor(() => {
      expect(listModelsSpy).toHaveBeenLastCalledWith(
        expect.objectContaining({
          config: expect.objectContaining({
            agentPreset: "codex",
          }),
        }),
      );
    });
    const modelCombo = screen.getByRole("combobox", { name: "ACP 模型选择" });
    await user.click(modelCombo);
    const listbox = await screen.findByRole("listbox");
    await user.click(within(listbox).getByRole("option", { name: /o4-mini/ }));
    expect(modelCombo).toHaveValue("o4-mini");

    // Select permission policy
    await user.click(screen.getByRole("combobox", { name: "选择 ACP 工具权限策略" }));
    await user.click(await screen.findByRole("option", { name: "允许只读工具" }));

    await user.type(
      screen.getByRole("textbox", { name: "ACP 全局提示词" }),
      "Summarize urgent mail briefly.",
    );

    await user.click(screen.getByRole("switch", { name: "推送每条消息更新" }));
    await user.click(otpSwitch);
    expect(screen.getByText("验证码转发已开启")).toBeInTheDocument();

    // Probe handshake
    await user.click(screen.getByRole("button", { name: "测试 ACP 握手连接" }));
    expect(await screen.findByText(/ACP 握手成功/)).toBeInTheDocument();
    expect(probeSpy).toHaveBeenCalledTimes(1);

    // Send test event and verify agent response preview
    await user.click(screen.getByRole("button", { name: "发送测试事件" }));
    await waitFor(() => {
      expect(sendTestEventSpy).toHaveBeenCalledTimes(1);
    });
    expect(await screen.findByText(/ACP 测试事件已在 118ms 内收到响应/)).toBeInTheDocument();
    expect(screen.getByText(/已收到测试邮件事件并完成响应/)).toBeInTheDocument();

    // Save config
    await user.click(screen.getByRole("button", { name: "保存 ACP 配置" }));
    await waitFor(() => {
      expect(saveSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          enabled: true,
          agentPreset: "codex",
          command: "codex-acp",
          model: "o4-mini",
          permissionPolicy: "allowReadOnly",
          forwardAnalyzedNotifications: true,
          forwardEveryMessageUpdate: true,
          allowVerificationCodes: true,
          systemPrompt: "Summarize urgent mail briefly.",
        }),
      );
    });
    expect(await screen.findByText("ACP 配置已保存")).toBeInTheDocument();
  });

  it("hides auth section unless probe reports unauthenticated authMethods, then performs interactive ACP sign-in", async () => {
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
        authMethods: [{ id: "oauth-personal", name: "Log in with Google", description: null }],
        latencyMs: 24,
        message: "ACP 握手成功：agy 1.5.25（已登录）",
      });

    const authSpy = vi.spyOn(transport, "authenticateAcpAgent").mockResolvedValueOnce({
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
    expect(
      screen.queryByRole("combobox", { name: "选择 ACP 登录认证方式" }),
    ).not.toBeInTheDocument();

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
    expect(
      screen.queryByRole("combobox", { name: "选择 ACP 登录认证方式" }),
    ).not.toBeInTheDocument();
  });

  it("auto-expands advanced launch fields when switching to custom preset", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();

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

    await screen.findByText("Antigravity CLI (agy 1.5.25)");
    await user.click(screen.getByRole("combobox", { name: "选择 ACP Agent 预设" }));
    await user.click(await screen.findByRole("option", { name: "自定义命令" }));

    expect(screen.getByRole("textbox", { name: "ACP 可执行命令" })).toBeInTheDocument();
  });

  it("shows terminal login fallback when probe is unauthenticated without authMethods", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();

    vi.spyOn(transport, "probeAcpConnection").mockResolvedValueOnce({
      ok: true,
      protocolVersion: "1",
      agentName: "agy",
      agentVersion: "1.5.25",
      resolvedCommand: "/Users/jsonlee/.local/bin/agy",
      authenticated: false,
      authMethods: [],
      loginCommand: "agy login",
      latencyMs: 31,
      message: "ACP 握手成功：需要终端登录",
    });

    const launchLoginSpy = vi.spyOn(transport, "launchAiCliLogin").mockResolvedValueOnce({
      ok: true,
      authenticated: false,
      launchedTerminal: true,
      loginCommand: "agy login",
      message: "已在终端发起 `agy login`",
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

    expect(await screen.findByTestId("acp-terminal-login-panel")).toBeInTheDocument();
    expect(screen.getByText("agy login")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "打开终端登录" }));
    await waitFor(() => {
      expect(launchLoginSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          authMethodId: null,
        }),
      );
    });
  });
});
