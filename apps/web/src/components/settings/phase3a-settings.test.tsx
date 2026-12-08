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
import { GeneralSettingsPanel } from "./general-settings-panel";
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
    it("renders dual slots with zero ACP options and write-only API key input", async () => {
      renderWithProviders(
        <AiEnginePanel aiRoutingStatus={DEFAULT_MOCK_AI_ROUTING} />,
      );

      expect(await screen.findByText("决策模型")).toBeInTheDocument();
      expect(screen.getByText("大模型")).toBeInTheDocument();

      // Zero ACP option in generative slot dropdown
      const genSelect = screen.getByRole("combobox", {
        name: "System 2 生成式提供方",
      });
      await userEvent.click(genSelect);
      const genListbox = await screen.findByRole("listbox");
      const optionLabels = within(genListbox)
        .getAllByRole("option")
        .map((opt) => opt.textContent?.trim());
      expect(optionLabels).toEqual([
        "OpenAI",
        "Anthropic",
        "OpenAI 兼容",
        "Ollama 本地",
        "本地 AI CLI",
      ]);
      await userEvent.keyboard("{Escape}");
      expect(document.body.textContent?.toLowerCase()).not.toContain("acp");

      // API key input stays masked (password) and empty (never echoes stored secrets)
      const passwordInputs = document.querySelectorAll('input[type="password"]');
      expect(passwordInputs).toHaveLength(1);
      expect((passwordInputs[0] as HTMLInputElement).value).toBe("");

      // Global preference prompt enforces 4000-char limit & live counter
      const promptArea = screen.getByLabelText("全局分类与提醒偏好说明");
      expect(promptArea).toHaveAttribute("maxlength", "4000");
      expect(screen.getByLabelText("全局偏好提示词字数")).toHaveTextContent(
        /\/ 4000/,
      );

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
      const probeSpy = vi
        .spyOn(transport, "probeAiSlot")
        .mockImplementationOnce(
          () =>
            new Promise<AiProbeResult>((resolve) => {
              resolveStaleProbe = resolve;
            }),
        );

      renderWithProviders(<AiEnginePanel />, transport);
      await screen.findByRole("combobox", { name: "System 1 决策提供方" });

      // Trigger first slow probe on System 1
      await user.click(
        screen.getByRole("button", { name: "测试 System 1 连接与测速" }),
      );
      expect(probeSpy).toHaveBeenCalledWith({
        slot: "decision",
        modelOverride: "laya-triage-1.5b-q4",
      });

      // Switch provider before first probe resolves -> must invalidate stale response
      await user.click(
        screen.getByRole("combobox", { name: "System 1 决策提供方" }),
      );
      await user.click(await screen.findByRole("option", { name: "Jev API" }));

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
      await screen.findByRole("combobox", { name: "System 2 生成式提供方" });

      // Switch System 2 to aiCli
      await user.click(
        screen.getByRole("combobox", { name: "System 2 生成式提供方" }),
      );
      await user.click(
        await screen.findByRole("option", { name: "本地 AI CLI" }),
      );
      expect(
        screen.getByRole("combobox", { name: "AI CLI 预设" }),
      ).toHaveTextContent("agy (Antigravity CLI)");
      expect(screen.getByLabelText("AI CLI 命令路径")).toHaveValue("agy");

      // Switch preset to codex & add extra CLI args
      await user.click(screen.getByRole("combobox", { name: "AI CLI 预设" }));
      await user.click(await screen.findByRole("option", { name: "codex" }));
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

    it("Required #2: guards unsaved slot config probes, invalidates probes on credential/cliExtraArgs edits, and forces null modelOverride on aiCli", async () => {
      const user = userEvent.setup();
      const transport = new BrowserMockTransport();
      const probeSpy = vi.spyOn(transport, "probeAiSlot");

      renderWithProviders(<AiEnginePanel />, transport);
      await screen.findByRole("combobox", { name: "System 1 决策提供方" });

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
      await user.click(
        screen.getByRole("combobox", { name: "System 1 关联凭据" }),
      );
      await user.click(
        await screen.findByRole("option", { name: /ai\.openai\.generative/ }),
      );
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

      await user.click(
        screen.getByRole("combobox", { name: "System 2 关联凭据" }),
      );
      await user.click(
        await screen.findByRole("option", {
          name: "不关联凭据（Ollama / 本地免密钥）",
        }),
      );
      expect(screen.queryByText("142 ms")).not.toBeInTheDocument();
      expect(genProbeBtn).toBeDisabled();

      // 4. Switch System 2 to aiCli, save config, then probe -> must pass modelOverride: null and render read-only target badge
      await user.click(
        screen.getByRole("combobox", { name: "System 2 生成式提供方" }),
      );
      await user.click(
        await screen.findByRole("option", { name: "本地 AI CLI" }),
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
      expect(screen.getByText("探测到可用 CLI 目标：")).toBeInTheDocument();
      expect(screen.queryByRole("button", { name: "agy" })).not.toBeInTheDocument();

      // 5. Adding cliExtraArgs invalidates probe result and disables probe until saved
      await user.type(screen.getByLabelText("新增 CLI 附加参数"), "--strict");
      await user.click(screen.getByRole("button", { name: "添加参数" }));
      expect(screen.queryByText("92 ms")).not.toBeInTheDocument();
      expect(genProbeBtn).toBeDisabled();
    });

    it("fetches remote model catalog from configured endpoint/key and lets user pick from combobox", async () => {
      const user = userEvent.setup();
      const transport = new BrowserMockTransport();
      const listModelsSpy = vi
        .spyOn(transport, "listAiModels")
        .mockResolvedValue({
          models: ["mimo-v2.6-flash", "gpt-4.1-mini"],
          latencyMs: 24,
        });

      renderWithProviders(<AiEnginePanel />, transport);
      await screen.findByRole("combobox", { name: "System 2 生成式提供方" });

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
      const catalogHints = await screen.findAllByText(
        "已获取 2 个可选模型，可直接点选或手动输入。",
      );
      expect(catalogHints.length).toBeGreaterThanOrEqual(1);

      const genModelCombo = screen.getByRole("combobox", {
        name: "System 2 模型标识",
      });
      await user.click(genModelCombo);
      const listbox = await screen.findByRole("listbox");
      await user.click(
        within(listbox).getByRole("option", { name: "mimo-v2.6-flash" }),
      );
      expect(genModelCombo).toHaveValue("mimo-v2.6-flash");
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

    it("Required #1 & Optional #4: renders empty states, handles null originalCategoryId/userNote, and revokes semantic memory via delete_rule", async () => {
      const user = userEvent.setup();
      const emptyTransport = new BrowserMockTransport({
        hardRules: [],
        correctionMemories: [],
      });

      const { unmount } = renderWithProviders(<RulesMemoryPanel />, emptyTransport);

      expect(await screen.findByText("暂无 L0 本地硬规则")).toBeInTheDocument();
      expect(screen.getByText("暂无 AI 语义纠错记忆")).toBeInTheDocument();
      unmount();

      const nullFieldsTransport = new BrowserMockTransport({
        hardRules: [],
        correctionMemories: [
          {
            id: "mem-null-fields",
            senderDomain: "example.com",
            subjectPattern: "Weekly summary",
            originalCategoryId: null,
            correctedCategoryId: "newsletter",
            correctedUrgency: null,
            userNote: null,
            createdAt: "2026-12-03T12:00:00Z",
          },
        ],
      });
      const deleteSpy = vi.spyOn(nullFieldsTransport, "deleteRule");

      renderWithProviders(<RulesMemoryPanel />, nullFieldsTransport);
      expect(await screen.findByText("example.com")).toBeInTheDocument();
      expect(screen.getByText("Weekly summary")).toBeInTheDocument();
      expect(screen.getByText("未分类")).toBeInTheDocument();

      await user.click(
        screen.getByRole("button", { name: "撤销语义记忆：Weekly summary" }),
      );
      await waitFor(() => {
        expect(deleteSpy).toHaveBeenCalledWith({ ruleId: "mem-null-fields" });
      });
      expect(await screen.findByText("已撤销 AI 语义纠错记忆")).toBeInTheDocument();
      expect(await screen.findByText("暂无 AI 语义纠错记忆")).toBeInTheDocument();
    });
  });

  describe("JSO-393 RecentAuditLogsCard", () => {
    it("renders recent audit logs and invokes undoAuditAction from RulesMemoryPanel", async () => {
      const user = userEvent.setup();
      const transport = new BrowserMockTransport({
        auditLogs: [
          {
            id: "audit-test-undo-1",
            actor: "gui_user",
            action: "bulk_cleanup.trash",
            affectedCount: 3,
            osAuthVerified: false,
            detailJson: "{}",
            undoToken: "undo-tok-123",
            undoneAt: null,
            createdAt: "2026-12-07T08:00:00Z",
            canUndo: true,
          },
          {
            id: "audit-test-mcp-2",
            actor: "mcp_client",
            action: "mcp.trash_messages",
            affectedCount: 2,
            osAuthVerified: false,
            detailJson: "{}",
            undoToken: null,
            undoneAt: null,
            createdAt: "2026-12-07T08:01:00Z",
            canUndo: false,
          },
          {
            id: "audit-test-sys-3",
            actor: "system",
            action: "expunge_messages:os_auth_denied",
            affectedCount: 1,
            osAuthVerified: false,
            detailJson: "{}",
            undoToken: null,
            undoneAt: null,
            createdAt: "2026-12-07T08:02:00Z",
            canUndo: false,
          },
        ],
      });
      const undoSpy = vi.spyOn(transport, "undoAuditAction");

      renderWithProviders(<RulesMemoryPanel />, transport);

      expect(await screen.findByText("最近操作记录与一键撤销")).toBeInTheDocument();
      expect(await screen.findByText("批量移至回收站")).toBeInTheDocument();
      expect(screen.getByText("助手移至回收站")).toBeInTheDocument();
      expect(screen.getByText("永久删除身份验证未通过")).toBeInTheDocument();
      expect(document.body.textContent).not.toMatch(
        /undo_token|approval_queue|SQLite|\bIPC\b|\bRPC\b|Gui User|Mcp Trash Messages|Expunge Messages|\bSystem\b/,
      );

      await user.click(
        screen.getByRole("button", { name: "撤销操作：批量移至回收站" }),
      );
      await waitFor(() => {
        expect(undoSpy).toHaveBeenCalledWith({ undoToken: "undo-tok-123" });
      });
      expect(await screen.findByText("操作已安全撤销")).toBeInTheDocument();
    });

    it("saves an inline generative API key directly into encrypted credentials and binds its credentialId", async () => {
      const user = userEvent.setup();
      const transport = new BrowserMockTransport();
      const saveCredSpy = vi.spyOn(transport, "saveCredential");
      const saveAiSpy = vi.spyOn(transport, "saveAiConfig");

      renderWithProviders(<AiEnginePanel />, transport);

      const inlineInput = await screen.findByLabelText("直接输入 System 2 API Key");
      await user.type(inlineInput, "sk-inline-new-key-987654");

      const saveBtn = screen.getByRole("button", { name: "保存 AI 配置" });
      expect(saveBtn).toBeEnabled();
      await user.click(saveBtn);

      await waitFor(() => {
        expect(saveCredSpy).toHaveBeenCalledWith(
          expect.objectContaining({
            kind: "aiApiKey",
            secret: "sk-inline-new-key-987654",
          }),
        );
        expect(saveAiSpy).toHaveBeenCalled();
      });
      expect(inlineInput).toHaveValue("");
    });

    it("defaults to 'Follow System' and supports switching back after manual locale selection in GeneralSettingsPanel", async () => {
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
      expect(
        screen.getByText("下载阶段 `runtime` 失败：TLS handshake reset"),
      ).toBeInTheDocument();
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

      renderWithProviders(
        <AiEnginePanel aiRoutingStatus={DEFAULT_MOCK_AI_ROUTING} />,
        transport,
      );

      const cancelBtn = await screen.findByRole("button", { name: "取消下载" });
      await user.click(cancelBtn);

      await waitFor(() => {
        expect(cancelSpy).toHaveBeenCalledTimes(1);
      });
      expect(
        await screen.findByText("正在取消 Laya 下载…"),
      ).toBeInTheDocument();
    });
  });
});
