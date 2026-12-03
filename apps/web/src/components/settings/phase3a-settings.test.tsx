import { QueryClient } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import {
  BrowserMockTransport,
  DEFAULT_MOCK_AI_ROUTING,
  DEFAULT_MOCK_DAEMON_STATUS,
  type AiProbeResult,
  type TuulikTransport,
} from "@/services/transport";
import { AiEnginePanel } from "./ai-engine-panel";
import { NotificationPolicyPanel } from "./notification-policy-panel";
import { RulesMemoryPanel } from "./rules-memory-panel";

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

describe("Phase 3A Settings Panels", () => {
  describe("AiEnginePanel", () => {
    it("renders dual slots with zero v2 ACP options and zero plaintext API key inputs", async () => {
      renderWithProviders(
        <AiEnginePanel aiRoutingStatus={DEFAULT_MOCK_AI_ROUTING} />,
      );

      expect(
        await screen.findByText("L1 DecisionSlot · System 1 快速决策"),
      ).toBeInTheDocument();
      expect(
        screen.getByText("L2 GenerativeSlot · System 2 生成式模型"),
      ).toBeInTheDocument();

      // Strictly zero v2 ACP option anywhere
      const genSelect = screen.getByLabelText(
        "System 2 生成式提供方",
      ) as HTMLSelectElement;
      const optionValues = Array.from(genSelect.options).map((opt) => opt.value);
      expect(optionValues).toEqual([
        "openai",
        "anthropic",
        "openaiCompatible",
        "ollama",
        "aiCli",
      ]);
      expect(document.body.textContent?.toLowerCase()).not.toContain("acp");

      // Zero plaintext secret / password inputs in AI config form
      expect(document.querySelectorAll('input[type="password"]')).toHaveLength(0);

      // Credential dropdown lists configured credentials by ID reference
      const genCredSelect = screen.getByLabelText(
        "System 2 关联凭据",
      ) as HTMLSelectElement;
      expect(genCredSelect.value).toBe("ai.openai.generative");
      expect(
        Array.from(genCredSelect.options).some(
          (opt) => opt.value === "ai.openai.generative",
        ),
      ).toBe(true);
    });

    it("probes both slots, displays latencyMs and availableModels, and guards against stale probe races", async () => {
      const user = userEvent.setup();
      const transport = new BrowserMockTransport();

      let resolveStaleProbe!: (value: AiProbeResult) => void;
      const probeSpy = vi
        .spyOn(transport, "probeAiSlot")
        .mockImplementationOnce(
          () =>
            new Promise<AiProbeResult>((resolve) => {
              resolveStaleProbe = resolve;
            }),
        );

      renderWithProviders(<AiEnginePanel />, transport);
      await screen.findByLabelText("System 1 决策提供方");

      // Trigger first slow probe on System 1
      await user.click(
        screen.getByRole("button", { name: "测试 System 1 连接与测速" }),
      );
      expect(probeSpy).toHaveBeenCalledWith({
        slot: "decision",
        modelOverride: "laya-triage-1.5b-q4",
      });

      // Switch provider before first probe resolves -> must invalidate stale response
      await user.selectOptions(screen.getByLabelText("System 1 决策提供方"), "jevApi");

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
        expect(
          screen.queryByText("STALE_RESPONSE_SHOULD_NOT_APPEAR"),
        ).not.toBeInTheDocument();
      });

      // Probe System 2 (default BrowserMockTransport implementation)
      await user.click(
        screen.getByRole("button", { name: "测试 System 2 连接与测速" }),
      );
      expect(await screen.findByText("142 ms")).toBeInTheDocument();
      expect(
        screen.getByText(/OpenAI API 连通性探针通过/),
      ).toBeInTheDocument();

      // Clicking a discovered model chip fills System 2 model input
      await user.click(screen.getByRole("button", { name: "gpt-4.1" }));
      expect(screen.getByLabelText("System 2 模型标识")).toHaveValue("gpt-4.1");
    });

    it("configures aiCli preset/command/extraArgs, saves config, and sanitizes raw backend errors", async () => {
      const user = userEvent.setup();
      const transport = new BrowserMockTransport();
      const saveSpy = vi.spyOn(transport, "saveAiConfig");

      renderWithProviders(<AiEnginePanel />, transport);
      await screen.findByLabelText("System 2 生成式提供方");

      // Switch System 2 to aiCli
      await user.selectOptions(screen.getByLabelText("System 2 生成式提供方"), "aiCli");
      expect(screen.getByLabelText("AI CLI 预设")).toHaveValue("agy");
      expect(screen.getByLabelText("AI CLI 命令路径")).toHaveValue("agy");

      // Switch preset to codex & add extra CLI args
      await user.selectOptions(screen.getByLabelText("AI CLI 预设"), "codex");
      expect(screen.getByLabelText("AI CLI 命令路径")).toHaveValue("codex");

      const argInput = screen.getByLabelText("新增 CLI 附加参数");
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
  });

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
        });
      });
      expect(await screen.findByText("风铃通知策略已保存")).toBeInTheDocument();
    });
  });

  describe("RulesMemoryPanel", () => {
    it("renders L0 hard rules and semantic memories and revokes a rule via delete_rule", async () => {
      const user = userEvent.setup();
      const transport = new BrowserMockTransport();
      const deleteSpy = vi.spyOn(transport, "deleteRule");

      renderWithProviders(
        <RulesMemoryPanel daemonStatus={DEFAULT_MOCK_DAEMON_STATUS} />,
        transport,
      );

      const rulesSection = await screen.findByRole("region", {
        name: "L0 本地硬规则",
      });
      expect(within(rulesSection).getByText("billing@cloudflare.com")).toBeInTheDocument();
      expect(within(rulesSection).getByText("用户标记")).toBeInTheDocument();
      expect(within(rulesSection).getByText("日蒸馏")).toBeInTheDocument();
      expect(within(rulesSection).getByText("跟随分类默认")).toBeInTheDocument();
      expect(within(rulesSection).getByText("命中 28 次")).toBeInTheDocument();

      const memoriesSection = screen.getByRole("region", {
        name: "AI 语义纠错记忆",
      });
      expect(within(memoriesSection).getByText("notice.aliyun.com")).toBeInTheDocument();
      expect(
        within(memoriesSection).getByText(/阿里云账单与发票通知归入账单与云资源/),
      ).toBeInTheDocument();

      // Delete first hard rule
      await user.click(
        screen.getByRole("button", { name: "撤销规则：billing@cloudflare.com" }),
      );
      await waitFor(() => {
        expect(deleteSpy).toHaveBeenCalledWith({ ruleId: "rule-billing-cloudflare" });
      });
      await waitFor(() => {
        expect(
          within(rulesSection).queryByText("billing@cloudflare.com"),
        ).not.toBeInTheDocument();
      });
      expect(await screen.findByText("已撤销 L0 本地硬规则")).toBeInTheDocument();
    });

    it("renders empty states when no hard rules or semantic memories exist and tolerates null userNote", async () => {
      const emptyTransport = new BrowserMockTransport({
        hardRules: [],
        correctionMemories: [],
      });

      const { unmount } = renderWithProviders(<RulesMemoryPanel />, emptyTransport);

      expect(await screen.findByText("暂无 L0 本地硬规则")).toBeInTheDocument();
      expect(screen.getByText("暂无 AI 语义纠错记忆")).toBeInTheDocument();
      unmount();

      const nullNoteTransport = new BrowserMockTransport({
        hardRules: [],
        correctionMemories: [
          {
            id: "mem-null-note",
            senderDomain: "example.com",
            subjectPattern: "Weekly summary",
            originalCategoryId: "promo",
            correctedCategoryId: "newsletter",
            correctedUrgency: null,
            userNote: null,
            createdAt: "2026-12-03T12:00:00Z",
          },
        ],
      });

      renderWithProviders(<RulesMemoryPanel />, nullNoteTransport);
      expect(await screen.findByText("example.com")).toBeInTheDocument();
      expect(screen.getByText("Weekly summary")).toBeInTheDocument();
    });
  });
});
