import { QueryClient } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vite-plus/test";
import { AppProviders } from "@/components/providers";
import { useDaemonEvents } from "@/hooks/use-daemon-events";
import {
  BrowserMockTransport,
  DEFAULT_MOCK_AI_ROUTING,
  type AiProbeResult,
  type TuulikTransport,
} from "@/services/transport";
import { AiEnginePanel } from "./ai-engine-panel";
import { createTestQueryClient } from "@/test/render";

function DaemonEventsHost() {
  useDaemonEvents();

  return null;
}

function renderWithProviders(
  ui: React.ReactElement,
  transport: TuulikTransport = new BrowserMockTransport(),
  queryClient: QueryClient = createTestQueryClient(),
) {
  return {
    queryClient,
    ...render(
      <AppProviders queryClient={queryClient} transport={transport} defaultThemePreference="light">
        <DaemonEventsHost />
        {ui}
      </AppProviders>,
    ),
  };
}

describe("AiEnginePanel", () => {
  it("renders dual slots with zero ACP options and write-only API key input", async () => {
    renderWithProviders(<AiEnginePanel aiRoutingStatus={DEFAULT_MOCK_AI_ROUTING} />);

    expect(await screen.findByText("决策模型")).toBeInTheDocument();
    expect(screen.getByText("大模型")).toBeInTheDocument();

    // Provider radio groups render expected options with roving tabIndex (zero ACP)
    const expectedGenLabels = [
      "内置本地模型",
      "OpenAI",
      "Anthropic",
      "OpenAI 兼容",
      "Ollama 本地",
      "本地 AI CLI",
    ];

    const genGroup = screen.getByRole("radiogroup", {
      name: "System 2 生成式提供方",
    });

    const genRadios = within(genGroup).getAllByRole("radio");
    expect(genRadios).toHaveLength(expectedGenLabels.length);
    expectedGenLabels.forEach((label, index) => {
      expect(genRadios[index]).toHaveAccessibleName(label);
      const isSelected = label === "OpenAI";
      expect(genRadios[index]).toHaveAttribute("aria-checked", isSelected ? "true" : "false");
      expect(genRadios[index]).toHaveAttribute("tabindex", isSelected ? "0" : "-1");
    });

    const expectedDecisionLabels = ["Laya 内置本地模型", "Jev API"];

    const decisionGroup = screen.getByRole("radiogroup", {
      name: "System 1 决策提供方",
    });

    const decisionRadios = within(decisionGroup).getAllByRole("radio");
    expect(decisionRadios).toHaveLength(expectedDecisionLabels.length);
    expectedDecisionLabels.forEach((label, index) => {
      expect(decisionRadios[index]).toHaveAccessibleName(label);
    });
    expect(within(decisionGroup).queryByRole("radio", { name: "关闭" })).not.toBeInTheDocument();
    expect(document.body.textContent?.toLowerCase()).not.toContain("acp");

    // Top-right Decision switch is the single on/off toggle and disables radios cleanly
    const decisionSwitch = screen.getByRole("switch", {
      name: "启用 System 1 快速决策槽位",
    });

    expect(decisionSwitch).toBeChecked();
    await userEvent.click(decisionSwitch);
    expect(decisionSwitch).not.toBeChecked();
    decisionRadios.forEach((radio) => expect(radio).toBeDisabled());
    await userEvent.click(decisionSwitch);
    expect(decisionSwitch).toBeChecked();
    decisionRadios.forEach((radio) => expect(radio).toBeEnabled());

    // API key input stays masked (password) and empty (never echoes stored secrets)
    const passwordInputs = document.querySelectorAll('input[type="password"]');
    expect(passwordInputs).toHaveLength(1);
    expect(passwordInputs[0]).toBeInstanceOf(HTMLInputElement);
    expect(passwordInputs[0]).toHaveValue("");

    // Global preference prompt enforces 4000-char limit & live counter
    const promptArea = screen.getByLabelText("全局分类与提醒偏好说明");
    expect(promptArea).toHaveAttribute("maxlength", "4000");
    expect(screen.getByLabelText("全局偏好提示词字数")).toHaveTextContent(/\/ 4000/);

    // Credential dropdown lists configured credentials by ID reference
    const genCredTrigger = screen.getByRole("combobox", {
      name: "System 2 关联凭据",
    });

    expect(genCredTrigger).toHaveTextContent(/ai\.openai\.generative/);
    await userEvent.click(genCredTrigger);
    const credListbox = await screen.findByRole("listbox");
    expect(
      within(credListbox).getByRole("option", {
        name: /ai\.openai\.generative/,
      }),
    ).toBeInTheDocument();
    await userEvent.keyboard("{Escape}");
  });

  it("probes both slots, displays latencyMs and availableModels, and guards against stale probe races", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();

    let resolveStaleProbe!: (value: AiProbeResult) => void;

    const probeSpy = vi.spyOn(transport, "probeAiSlot").mockImplementationOnce(
      () =>
        new Promise<AiProbeResult>((resolve) => {
          resolveStaleProbe = resolve;
        }),
    );

    renderWithProviders(<AiEnginePanel />, transport);
    await screen.findByRole("radiogroup", { name: "System 1 决策提供方" });

    // Trigger first slow probe on System 1
    await user.click(screen.getByRole("button", { name: "测试 System 1 连接与测速" }));
    expect(probeSpy).toHaveBeenCalledWith({
      slot: "decision",
      modelOverride: "laya-triage-1.5b-q4",
    });

    // Switch provider before first probe resolves -> must invalidate stale response
    await user.click(
      within(screen.getByRole("radiogroup", { name: "System 1 决策提供方" })).getByRole("radio", {
        name: "Jev API",
      }),
    );

    resolveStaleProbe({
      ok: true,
      slot: "decision",
      provider: "layaLocal",
      model: "stale-laya-model",
      latencyMs: 999,
      message: "STALE_RESPONSE_SHOULD_NOT_APPEAR",
      availableModels: ["stale-laya-model"],
    });

    await waitFor(() => {
      expect(screen.queryByText("STALE_RESPONSE_SHOULD_NOT_APPEAR")).not.toBeInTheDocument();
    });

    // Probe System 2 (default BrowserMockTransport implementation)
    await user.click(screen.getByRole("button", { name: "测试 System 2 连接与测速" }));
    expect(await screen.findByText("142 ms")).toBeInTheDocument();
    expect(screen.getByText(/OpenAI API 连通性探针通过/)).toBeInTheDocument();

    // Clicking a discovered model chip fills System 2 model input
    await user.click(screen.getByRole("button", { name: "gpt-4.1" }));
    expect(screen.getByLabelText("System 2 模型标识")).toHaveValue("gpt-4.1");
  });

  it("configures aiCli preset/command/extraArgs, saves config, and sanitizes raw backend errors", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const saveSpy = vi.spyOn(transport, "saveAiConfig");

    renderWithProviders(<AiEnginePanel />, transport);

    const genGroup = await screen.findByRole("radiogroup", {
      name: "System 2 生成式提供方",
    });

    // Switch System 2 to aiCli
    await user.click(within(genGroup).getByRole("radio", { name: "本地 AI CLI" }));
    expect(await screen.findByText("Antigravity CLI (agy 1.5.25)")).toBeInTheDocument();
    expect(screen.getByLabelText("AI CLI 命令路径")).toHaveValue("agy");

    // Switch preset to codex & add extra CLI args
    await user.click(screen.getByRole("combobox", { name: "AI CLI 预设" }));
    expect(screen.queryByRole("option", { name: /gemini/i })).not.toBeInTheDocument();
    await user.click(await screen.findByRole("option", { name: "Codex CLI (codex 0.1.0)" }));
    expect(screen.getByLabelText("AI CLI 命令路径")).toHaveValue("codex");

    const argInput = screen.getByLabelText("新增 CLI 附加参数");
    await user.type(argInput, "--model");
    await user.click(screen.getByRole("button", { name: "添加参数" }));
    expect(
      await screen.findByText(
        "模型请直接在上方「模型标识」中选择，附加参数不允许填写 --model / -m",
      ),
    ).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "移除参数 --model" })).not.toBeInTheDocument();

    await user.clear(argInput);
    await user.type(argInput, "--json");
    await user.click(screen.getByRole("button", { name: "添加参数" }));
    expect(screen.getByText("--json")).toBeInTheDocument();

    // Update threshold & preference prompt
    fireEvent.change(screen.getByLabelText("System 1 置信度阈值滑块"), {
      target: { value: "0.85" },
    });
    const promptArea = screen.getByLabelText("全局分类与提醒偏好说明");
    await user.clear(promptArea);
    await user.type(promptArea, "验证码永远秒达");

    // Simulate one raw Tauri string failure containing a leaked key to verify sanitization
    saveSpy.mockRejectedValueOnce("daemon rejected api_key=sk-secret999888777");
    await user.click(screen.getByRole("button", { name: "保存 AI 配置" }));
    expect(await screen.findByText("保存配置失败")).toBeInTheDocument();
    expect(document.body.textContent).not.toContain("sk-secret999888777");

    // Retry save -> succeeds
    await user.click(screen.getByRole("button", { name: "保存 AI 配置" }));
    await waitFor(() => {
      expect(saveSpy).toHaveBeenLastCalledWith(
        expect.objectContaining({
          decisionSlot: expect.objectContaining({
            confidenceThreshold: 0.85,
          }),
          generativeSlot: expect.objectContaining({
            provider: "aiCli",
            cliPreset: "codex",
            cliCommand: "codex",
            cliExtraArgs: ["--json"],
          }),
          globalPreferencePrompt: "验证码永远秒达",
        }),
      );
    });
    expect(await screen.findByText("AI 引擎配置已保存")).toBeInTheDocument();
  });

  it("guards unsaved slot config probes, invalidates probes on credential/cliExtraArgs edits, and forces null modelOverride on aiCli", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const probeSpy = vi.spyOn(transport, "probeAiSlot");

    renderWithProviders(<AiEnginePanel />, transport);
    await screen.findByRole("radiogroup", { name: "System 1 决策提供方" });

    // 1. Editing ONLY model keeps probe enabled and passes modelOverride
    const decisionModelInput = screen.getByLabelText("System 1 模型标识");
    await user.clear(decisionModelInput);
    await user.type(decisionModelInput, "laya-triage-3b-mlx");
    await user.keyboard("{Escape}");

    const decisionProbeBtn = screen.getByRole("button", {
      name: "测试 System 1 连接与测速",
    });

    expect(decisionProbeBtn).toBeEnabled();
    await user.click(decisionProbeBtn);
    expect(await screen.findByText("18 ms")).toBeInTheDocument();
    expect(probeSpy).toHaveBeenCalledWith({
      slot: "decision",
      modelOverride: "laya-triage-3b-mlx",
    });

    // 2. Changing System 1 credentialId invalidates previous probe result and disables probing until saved
    await user.click(screen.getByRole("combobox", { name: "System 1 关联凭据" }));
    await user.click(await screen.findByRole("option", { name: /ai\.openai\.generative/ }));
    expect(screen.queryByText("18 ms")).not.toBeInTheDocument();
    expect(decisionProbeBtn).toBeDisabled();
    expect(
      screen.getByText("检测到未保存的槽位配置变更，请先保存 AI 配置后再测速。"),
    ).toBeInTheDocument();

    // 3. Probe System 2 before changing credential -> shows 142 ms; changing credentialId invalidates & disables
    const genProbeBtn = screen.getByRole("button", {
      name: "测试 System 2 连接与测速",
    });

    await user.click(genProbeBtn);
    expect(await screen.findByText("142 ms")).toBeInTheDocument();

    await user.click(screen.getByRole("combobox", { name: "System 2 关联凭据" }));
    await user.click(
      await screen.findByRole("option", {
        name: "不关联凭据（Ollama / 本地免密钥）",
      }),
    );
    expect(screen.queryByText("142 ms")).not.toBeInTheDocument();
    expect(genProbeBtn).toBeDisabled();

    // 4. Switch System 2 to aiCli, save config, then probe -> must pass modelOverride: null and render read-only target badge
    await user.click(
      within(screen.getByRole("radiogroup", { name: "System 2 生成式提供方" })).getByRole("radio", {
        name: "本地 AI CLI",
      }),
    );
    await user.click(screen.getByRole("button", { name: "保存 AI 配置" }));
    expect(await screen.findByText("AI 引擎配置已保存")).toBeInTheDocument();

    expect(genProbeBtn).toBeEnabled();
    probeSpy.mockClear();
    await user.click(genProbeBtn);
    expect(await screen.findByText("92 ms")).toBeInTheDocument();
    expect(probeSpy).toHaveBeenCalledWith({
      slot: "generative",
      modelOverride: null,
    });
    expect(screen.getByText("探测到可用模型（点击快速选用）：")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "gemini-2.5-flash" })).toBeInTheDocument();

    // 5. Adding cliExtraArgs invalidates probe result and disables probe until saved
    await user.type(screen.getByLabelText("新增 CLI 附加参数"), "--strict");
    await user.click(screen.getByRole("button", { name: "添加参数" }));
    expect(screen.queryByText("92 ms")).not.toBeInTheDocument();
    expect(genProbeBtn).toBeDisabled();
  });

  it("fetches remote model catalog from configured endpoint/key and lets user pick from combobox", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();

    const listModelsSpy = vi.spyOn(transport, "listAiModels").mockResolvedValue({
      models: ["mimo-v2.6-flash", "gpt-4.1-mini"],
      latencyMs: 24,
    });

    renderWithProviders(<AiEnginePanel />, transport);
    await screen.findByRole("radiogroup", { name: "System 2 生成式提供方" });

    const refreshButtons = screen.getAllByRole("button", {
      name: "根据当前 API Key 和端点拉取可用模型列表",
    });

    await user.click(refreshButtons[1]!);

    await waitFor(() => {
      expect(listModelsSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          slot: "generative",
          provider: "openai",
        }),
      );
    });
    const catalogHints = await screen.findAllByText("已获取 2 个可选模型，可直接点选或手动输入。");
    expect(catalogHints.length).toBeGreaterThanOrEqual(1);

    const genModelCombo = screen.getByRole("combobox", {
      name: "System 2 模型标识",
    });

    await user.click(genModelCombo);
    const listbox = await screen.findByRole("listbox");
    await user.click(within(listbox).getByRole("option", { name: "mimo-v2.6-flash" }));
    expect(genModelCombo).toHaveValue("mimo-v2.6-flash");
  });

  it("saves an inline generative API key directly into encrypted credentials and binds its credentialId", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const saveCredSpy = vi.spyOn(transport, "saveCredential");
    const saveAiSpy = vi.spyOn(transport, "saveAiConfig");

    renderWithProviders(<AiEnginePanel />, transport);

    const inlineSecret = ["sk", "inline-new-key-987654"].join("-");
    const inlineInput = await screen.findByLabelText("直接输入 System 2 API Key");
    await user.type(inlineInput, inlineSecret);

    const saveBtn = screen.getByRole("button", { name: "保存 AI 配置" });
    expect(saveBtn).toBeEnabled();
    await user.click(saveBtn);

    await waitFor(() => {
      expect(saveCredSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          kind: "aiApiKey",
          secret: inlineSecret,
        }),
      );
      expect(saveAiSpy).toHaveBeenCalled();
    });
    expect(inlineInput).toHaveValue("");
  });

  it("renders updated Laya title/description and persists backend lastError inline alert in DecisionSlotCard", async () => {
    const transport = new BrowserMockTransport();
    vi.spyOn(transport, "getLayaRuntimeStatus").mockResolvedValue({
      installed: false,
      running: false,
      downloading: false,
      variant: null,
      endpoint: "http://127.0.0.1:18421",
      modelName: "laya-multilingual-onnx-int8",
      diskBytes: 0,
      ortReady: false,
      lastError: "下载阶段 `runtime` 失败：TLS handshake reset",
      progressStage: null,
      progressPercent: null,
      downloadedBytes: null,
      totalBytes: null,
    });

    renderWithProviders(<AiEnginePanel aiRoutingStatus={DEFAULT_MOCK_AI_ROUTING} />, transport);

    expect(await screen.findByText("一键部署laya")).toBeInTheDocument();
    expect(screen.getByText("本地决策模型, 增强AI思考速度")).toBeInTheDocument();
    expect(await screen.findByText("Laya 部署未能完成")).toBeInTheDocument();
    expect(screen.getByText("下载阶段 `runtime` 失败：TLS handshake reset")).toBeInTheDocument();
  });

  it("clears downloading progress and surfaces feedback when cancelling Laya deployment", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    vi.spyOn(transport, "getLayaRuntimeStatus").mockResolvedValue({
      installed: false,
      running: false,
      downloading: true,
      variant: "int8",
      endpoint: "http://127.0.0.1:18421",
      modelName: "laya-multilingual-onnx-int8",
      diskBytes: 0,
      ortReady: false,
      lastError: null,
      progressStage: "starting",
      progressPercent: 97,
      downloadedBytes: null,
      totalBytes: null,
    });

    const cancelSpy = vi
      .spyOn(transport, "cancelLayaDownload")
      .mockResolvedValue({ cancelled: true });

    renderWithProviders(<AiEnginePanel aiRoutingStatus={DEFAULT_MOCK_AI_ROUTING} />, transport);

    const cancelBtn = await screen.findByRole("button", { name: "取消下载" });
    await user.click(cancelBtn);

    await waitFor(() => {
      expect(cancelSpy).toHaveBeenCalledTimes(1);
    });
    expect(await screen.findByText("正在取消 Laya 下载…")).toBeInTheDocument();
  });

  it("discovers and selects CLI models for aiCli presets and clears stale options on preset switch", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const current = await transport.getAiConfig();
    await transport.saveAiConfig({
      ...current,
      generativeSlot: {
        ...current.generativeSlot,
        provider: "aiCli",
        cliPreset: "codex",
        cliCommand: "codex",
        model: "",
      },
    });
    const listModelsSpy = vi.spyOn(transport, "listAiModels");
    const probeSpy = vi.spyOn(transport, "probeAiSlot");

    renderWithProviders(<AiEnginePanel />, transport);

    const refreshCliBtn = await screen.findByRole("button", {
      name: "检测当前 CLI 工具可用的模型列表",
    });

    await user.click(refreshCliBtn);

    await waitFor(() => {
      expect(listModelsSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          slot: "generative",
          provider: "aiCli",
          cliPreset: "codex",
          cliCommand: "codex",
        }),
      );
    });
    expect(
      await screen.findByText("已获取 3 个可选模型，可直接点选或手动输入。"),
    ).toBeInTheDocument();

    const genModelCombo = screen.getByRole("combobox", {
      name: "System 2 模型标识",
    });

    await user.click(genModelCombo);
    const listbox = await screen.findByRole("listbox");
    await user.click(within(listbox).getByRole("option", { name: "o4-mini" }));
    expect(genModelCombo).toHaveValue("o4-mini");

    const genProbeBtn = screen.getByRole("button", {
      name: "测试 System 2 连接与测速",
    });

    await user.click(genProbeBtn);
    await waitFor(() => {
      expect(probeSpy).toHaveBeenCalledWith({
        slot: "generative",
        modelOverride: "o4-mini",
      });
    });

    const presetTrigger = screen.getByRole("combobox", { name: "AI CLI 预设" });
    await user.click(presetTrigger);
    await user.click(await screen.findByRole("option", { name: "自定义命令" }));

    await waitFor(() => {
      expect(listModelsSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          provider: "aiCli",
          cliPreset: "custom",
        }),
      );
    });
    expect(
      await screen.findByText(
        "自定义 CLI 工具不支持自动枚举模型列表，请留空使用工具默认模型或手动输入。",
      ),
    ).toBeInTheDocument();
  });

  it("renders 3-tier built-in local LLM cards, blocks saving/probing until downloaded, and enables preset after download", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const saveSpy = vi.spyOn(transport, "saveAiConfig");

    renderWithProviders(<AiEnginePanel />, transport);

    const genGroup = await screen.findByRole("radiogroup", {
      name: "System 2 生成式提供方",
    });

    // Switch System 2 to built-in localLlm
    await user.click(within(genGroup).getByRole("radio", { name: "内置本地模型" }));

    // Verify all 3 tiers + pros/cons + ModelScope default mirror are rendered
    expect(screen.getByTestId("local-llm-tier-lite")).toBeInTheDocument();
    expect(screen.getByTestId("local-llm-tier-balanced")).toBeInTheDocument();
    expect(screen.getByTestId("local-llm-tier-pro")).toBeInTheDocument();
    expect(screen.getByText("老旧机型")).toBeInTheDocument();
    expect(screen.getByText("默认首选（8G）")).toBeInTheDocument();
    expect(screen.getByText("高质主力（16G）")).toBeInTheDocument();
    expect(
      screen.getByText(/体积最小、下载极快，4–8 GB 老旧纯 CPU 电脑也可秒出/),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/8 GB 轻薄本可流畅运行，中英文理解、纠错记忆泛化与日常摘要全面均衡/),
    ).toBeInTheDocument();
    expect(screen.getByText(/本地思考与摘要天花板性价比档/)).toBeInTheDocument();

    // Must-download guard blocks both Save and Probe before any tier is downloaded
    const mustDownloadMsg =
      "需先下载任意一档模型，下载完成后再点击下方「保存 AI 配置」正式启用；未下载前不可保存或测试该预设。";

    expect(screen.getByText(mustDownloadMsg)).toBeInTheDocument();
    const saveBtn = screen.getByRole("button", { name: "保存 AI 配置" });

    const genProbeBtn = screen.getByRole("button", {
      name: "测试 System 2 连接与测速",
    });

    expect(saveBtn).toBeDisabled();
    expect(genProbeBtn).toBeDisabled();
    expect(saveSpy).not.toHaveBeenCalled();

    // Trigger download for default balanced tier -> selects in draft without saving
    await user.click(screen.getByRole("button", { name: "下载模型 默认首选（8G）" }));

    expect(await screen.findByText("本地模型下载完成")).toBeInTheDocument();
    expect(await screen.findByText("已选择（待保存）")).toBeInTheDocument();
    expect(screen.queryByText("当前启用")).not.toBeInTheDocument();
    await waitFor(() => {
      expect(screen.queryByText(mustDownloadMsg)).not.toBeInTheDocument();
    });
    expect(saveSpy).not.toHaveBeenCalled();
    expect(saveBtn).toBeEnabled();
    expect(genProbeBtn).toBeDisabled();

    // Saving explicitly activates the downloaded tier and enables Probe
    await user.click(saveBtn);
    await waitFor(() => {
      expect(saveSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          generativeSlot: expect.objectContaining({
            provider: "localLlm",
            model: "qwen3.5-2b-q4_k_m",
          }),
        }),
      );
    });
    expect(await screen.findByText("当前启用")).toBeInTheDocument();

    // Probe becomes enabled and succeeds
    await waitFor(() => {
      expect(genProbeBtn).toBeEnabled();
    });
    await user.click(genProbeBtn);
    expect(await screen.findByText("210 ms")).toBeInTheDocument();

    // Deleting the installed tier re-engages the un-downloaded state
    await user.click(screen.getByRole("button", { name: "删除 默认首选（8G）" }));
    expect(await screen.findByText("已删除本地模型文件")).toBeInTheDocument();
  });

  it("supports WAI-ARIA arrow-key navigation and roving tabIndex in provider radio groups", async () => {
    renderWithProviders(<AiEnginePanel />);

    const genGroup = await screen.findByRole("radiogroup", {
      name: "System 2 生成式提供方",
    });

    const openAiRadio = within(genGroup).getByRole("radio", { name: "OpenAI" });

    const anthropicRadio = within(genGroup).getByRole("radio", {
      name: "Anthropic",
    });

    expect(openAiRadio).toHaveAttribute("aria-checked", "true");
    expect(openAiRadio).toHaveAttribute("tabindex", "0");
    expect(anthropicRadio).toHaveAttribute("tabindex", "-1");

    openAiRadio.focus();
    fireEvent.keyDown(openAiRadio, { key: "ArrowRight" });

    expect(anthropicRadio).toHaveAttribute("aria-checked", "true");
    expect(anthropicRadio).toHaveAttribute("tabindex", "0");
    expect(openAiRadio).toHaveAttribute("aria-checked", "false");
    expect(openAiRadio).toHaveAttribute("tabindex", "-1");
    expect(anthropicRadio).toHaveFocus();
  });

  it("defaults System 2 to built-in localLlm, allows non-generative saves without download, and resets fields when switching to OpenAI", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const baseCfg = await transport.getAiConfig();

    const untouchedLocalDefault = {
      ...baseCfg,
      decisionSlot: {
        ...baseCfg.decisionSlot,
        enabled: false,
      },
      generativeSlot: {
        provider: "localLlm" as const,
        endpoint: "http://127.0.0.1:18422/v1",
        model: "qwen3.5-2b-q4_k_m",
        credentialId: null,
        cliPreset: null,
        cliCommand: null,
        cliExtraArgs: [],
      },
    };

    vi.spyOn(transport, "getAiConfig").mockResolvedValue(untouchedLocalDefault);

    const saveSpy = vi.spyOn(transport, "saveAiConfig").mockResolvedValueOnce({
      ...untouchedLocalDefault,
      globalPreferencePrompt: "验证码永远秒达",
    });

    renderWithProviders(<AiEnginePanel />, transport);

    const genGroup = await screen.findByRole("radiogroup", {
      name: "System 2 生成式提供方",
    });

    const localRadio = within(genGroup).getByRole("radio", {
      name: "内置本地模型",
    });

    expect(localRadio).toHaveAttribute("aria-checked", "true");

    const genProbeBtn = screen.getByRole("button", {
      name: "测试 System 2 连接与测速",
    });

    expect(genProbeBtn).toBeDisabled();

    // Editing only global preference prompt must stay savable without downloading first
    const promptArea = screen.getByLabelText("全局分类与提醒偏好说明");
    await user.clear(promptArea);
    await user.type(promptArea, "验证码永远秒达");
    const saveBtn = screen.getByRole("button", { name: "保存 AI 配置" });
    expect(saveBtn).toBeEnabled();
    await user.click(saveBtn);
    await waitFor(() => {
      expect(saveSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          globalPreferencePrompt: "验证码永远秒达",
          generativeSlot: expect.objectContaining({
            provider: "localLlm",
          }),
        }),
      );
    });

    // Switching away from built-in localLlm to OpenAI resets endpoint & model defaults cleanly
    await user.click(within(genGroup).getByRole("radio", { name: "OpenAI" }));
    expect(screen.getByLabelText("System 2 API 端点")).toHaveValue("https://api.openai.com/v1");
    expect(screen.getByLabelText("System 2 模型标识")).toHaveValue("gpt-4.1-mini");
  });

  it("shows auth status badge and login actions when local AI CLI probe reports unauthenticated", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const baseCfg = await transport.getAiConfig();

    vi.spyOn(transport, "getAiConfig").mockResolvedValue({
      ...baseCfg,
      generativeSlot: {
        ...baseCfg.generativeSlot,
        provider: "aiCli",
        cliPreset: "agy",
        cliCommand: "agy",
        model: "",
      },
    });

    vi.spyOn(transport, "probeAiSlot").mockResolvedValueOnce({
      ok: false,
      slot: "generative",
      provider: "aiCli",
      model: "",
      latencyMs: 42,
      message: "CLI 工具尚未登录，请先发起登录鉴权后再试",
      availableModels: [],
      authStatus: "unauthenticated",
      authMethods: [{ id: "oauth-personal", name: "Log in with Google", description: null }],
      loginCommand: "agy login",
    });

    const launchLoginSpy = vi.spyOn(transport, "launchAiCliLogin").mockResolvedValueOnce({
      ok: true,
      authenticated: false,
      launchedTerminal: true,
      loginCommand: "agy login",
      message: "已在终端发起 `agy login`，完成登录后请点击重新检测",
    });

    renderWithProviders(<AiEnginePanel />, transport);

    const probeBtn = await screen.findByRole("button", { name: "测试 System 2 连接与测速" });
    await user.click(probeBtn);

    expect(await screen.findByTestId("cli-auth-action-panel")).toBeInTheDocument();
    expect(screen.getByText("需登录")).toBeInTheDocument();
    expect(screen.getByText("agy login")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "发起登录鉴权" })).toBeInTheDocument();
    expect(document.body.textContent?.toLowerCase()).not.toContain("acp");

    await user.click(screen.getByRole("button", { name: "打开终端登录" }));
    await waitFor(() => {
      expect(launchLoginSpy).toHaveBeenCalledWith({
        specId: "agy",
        commandOverride: "agy",
        authMethodId: null,
      });
    });
  });
});
