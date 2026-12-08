import { QueryClient } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import {
  BrowserMockTransport,
  type DistillationRunSummary,
  type RollbackDistillationRunResult,
  type TuulikTransport,
} from "@/services/transport";
import { AnalyticsDistillationPanel } from "./analytics-distillation-panel";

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

function renderPanel(transport: TuulikTransport = new BrowserMockTransport()) {
  return render(
    <AppProviders
      queryClient={createTestQueryClient()}
      transport={transport}
      defaultThemePreference="light"
    >
      <AnalyticsDistillationPanel />
    </AppProviders>,
  );
}

describe("Phase 3B AnalyticsDistillationPanel", () => {
  it("switches 7/30/90 analysis windows, clamps out-of-range l0HitRate, and renders token metrics", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport({
      analysisStatsByWindow: {
        7: {
          windowDays: 7,
          totalAnalyzed: 100,
          l0RuleHits: 90,
          l1DecisionCalls: 8,
          l2LlmCalls: 2,
          userMarks: 4,
          correctedCount: 1,
          l0HitRate: 1.25, // defensive clamp -> 100.0%
          estimatedTokensSaved: 88_000,
          totalPromptTokens: 1_200,
          totalCompletionTokens: 300,
          avgLatencyMs: 19,
        },
      },
    });
    const statsSpy = vi.spyOn(transport, "getAnalysisStats");

    renderPanel(transport);

    const statsSection = await screen.findByRole("region", {
      name: "分析台账成本报表",
    });
    expect(
      await within(statsSection).findByText("L0 本地硬规则拦截率（近 30 天）"),
    ).toBeInTheDocument();
    expect(within(statsSection).getByText("74.2%")).toBeInTheDocument();
    expect(within(statsSection).getByText("1,086,400")).toBeInTheDocument();

    await user.click(within(statsSection).getByRole("radio", { name: "最近 7 天" }));
    await waitFor(() => {
      expect(statsSpy).toHaveBeenCalledWith({ windowDays: 7 });
    });
    expect(
      await within(statsSection).findByText("L0 本地硬规则拦截率（近 7 天）"),
    ).toBeInTheDocument();
    expect(within(statsSection).getByText("100.0%")).toBeInTheDocument();
    expect(within(statsSection).getByText("88,000")).toBeInTheDocument();

    await user.click(within(statsSection).getByRole("radio", { name: "最近 90 天" }));
    await waitFor(() => {
      expect(statsSpy).toHaveBeenCalledWith({ windowDays: 90 });
    });
    expect(
      await within(statsSection).findByText("L0 本地硬规则拦截率（近 90 天）"),
    ).toBeInTheDocument();
    expect(within(statsSection).getByText("3,124,600")).toBeInTheDocument();
  });

  it("triggers daily/weekly/monthly distillation, updates activeProfile, and enforces secondary confirmation on rollback", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const runSpy = vi.spyOn(transport, "runDistillation");
    const rollbackSpy = vi.spyOn(transport, "rollbackDistillationRun");

    renderPanel(transport);

    const profileSection = await screen.findByRole("region", {
      name: "当前生效月度用户偏好画像",
    });
    expect(await within(profileSection).findByText("v3")).toBeInTheDocument();
    expect(
      within(profileSection).getByText("138 / 500 Token · 合规"),
    ).toBeInTheDocument();

    const distillSection = screen.getByRole("region", {
      name: "规则蒸馏审阅与一键回滚",
    });
    await user.click(
      within(distillSection).getByRole("button", { name: "立即执行日蒸馏" }),
    );
    await waitFor(() => {
      expect(runSpy).toHaveBeenCalledWith({
        tier: "daily",
        locale: expect.any(String),
      });
    });

    await user.click(
      within(distillSection).getByRole("button", { name: "立即执行月蒸馏" }),
    );
    await waitFor(() => {
      expect(runSpy).toHaveBeenCalledWith({
        tier: "monthly",
        locale: expect.any(String),
      });
    });
    expect(await within(profileSection).findByText("v4")).toBeInTheDocument();

    // Rollback latest monthly run via alertdialog secondary confirmation
    const rollbackButtons = await within(distillSection).findAllByRole(
      "button",
      {
        name: /一键回滚批次：distill-monthly-/,
      },
    );
    await user.click(rollbackButtons[0]!);

    const dialog = await screen.findByRole("alertdialog");
    expect(
      within(dialog).getByText("确认回滚规则蒸馏批次"),
    ).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "确认回滚" }));

    await waitFor(() => {
      expect(rollbackSpy).toHaveBeenCalledTimes(1);
    });
    expect(await within(profileSection).findByText("v3")).toBeInTheDocument();
    expect(
      await within(distillSection).findByText(/恢复规则数：1 条/),
    ).toBeInTheDocument();
  });

  it("renders empty activeProfile state with monthly distillation CTA when activeProfile is null", async () => {
    const transport = new BrowserMockTransport({
      activeProfile: null,
      distillationRuns: [],
    });

    renderPanel(transport);

    expect(
      await screen.findByText("尚未生成月度用户偏好画像"),
    ).toBeInTheDocument();
    expect(
      screen.getByText("暂无规则蒸馏历史记录"),
    ).toBeInTheDocument();
    expect(
      screen.getAllByRole("button", { name: "立即执行月蒸馏" }).length,
    ).toBe(2);
  });

  it("warns when activeProfile exceeds 500 tokens, triggers weekly distillation, and hides rollback when unavailable", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport({
      activeProfile: {
        id: "profile-overlimit",
        version: 9,
        promptText: "超长偏好画像文本",
        tokenCount: 540,
        sourceRunId: null,
        createdAt: "2026-12-03T10:00:00Z",
      },
      distillationRuns: [
        {
          id: "run-no-rollback",
          tier: "daily",
          status: "completed",
          recordsAnalyzed: 50,
          rulesCreated: 1,
          rulesDisabled: 0,
          proposalsQueued: 0,
          rollbackAvailable: false,
          rolledBackAt: null,
          summary: "已不可回滚的日蒸馏批次",
          createdAt: "2026-12-03T03:00:00Z",
        },
      ],
    });
    const runSpy = vi.spyOn(transport, "runDistillation");

    renderPanel(transport);

    expect(
      await screen.findByText("540 / 500 Token · 超出上限"),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "一键回滚批次：run-no-rollback" }),
    ).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "立即执行周蒸馏" }));
    await waitFor(() => {
      expect(runSpy).toHaveBeenCalledWith({
        tier: "weekly",
        locale: expect.any(String),
      });
    });
    const distillSection = screen.getByRole("region", {
      name: "规则蒸馏审阅与一键回滚",
    });
    expect(
      await within(distillSection).findByText(
        /周蒸馏完成：识别 1 条低准确率规则并入队 1 条审阅提案/,
      ),
    ).toBeInTheDocument();
  });

  it("ignores rapid double clicks during synchronous dispatch of distillation and rollback", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();

    let resolveRun!: (value: DistillationRunSummary) => void;
    const runSpy = vi.spyOn(transport, "runDistillation").mockImplementation(
      () =>
        new Promise<DistillationRunSummary>((res) => {
          resolveRun = res;
        }),
    );

    let resolveRollback!: (value: RollbackDistillationRunResult) => void;
    const rollbackSpy = vi
      .spyOn(transport, "rollbackDistillationRun")
      .mockImplementation(
        () =>
          new Promise<RollbackDistillationRunResult>((res) => {
            resolveRollback = res;
          }),
      );

    renderPanel(transport);

    const distillSection = await screen.findByRole("region", {
      name: "规则蒸馏审阅与一键回滚",
    });
    await within(distillSection).findAllByRole("button", {
      name: /一键回滚批次：distill-monthly-/,
    });
    const dailyBtn = within(distillSection).getByRole("button", {
      name: "立即执行日蒸馏",
    });

    fireEvent.click(dailyBtn);
    fireEvent.click(dailyBtn);
    await waitFor(() => {
      expect(runSpy).toHaveBeenCalledTimes(1);
    });
    await Promise.resolve();
    expect(runSpy).toHaveBeenCalledTimes(1);

    await act(async () => {
      resolveRun({
        id: "distill-daily-test",
        tier: "daily",
        status: "completed",
        recordsAnalyzed: 12,
        rulesCreated: 1,
        rulesDisabled: 0,
        proposalsQueued: 0,
        rollbackAvailable: true,
        rolledBackAt: null,
        summary: "测试并发防护日蒸馏完成",
        createdAt: "2026-12-03T12:00:00Z",
      });
    });

    const rollbackBtns = await within(distillSection).findAllByRole("button", {
      name: /一键回滚批次：distill-monthly-/,
    });
    await user.click(rollbackBtns[0]!);

    const dialog = await screen.findByRole("alertdialog");
    const confirmRollbackBtn = within(dialog).getByRole("button", {
      name: "确认回滚",
    });

    fireEvent.click(confirmRollbackBtn);
    fireEvent.click(confirmRollbackBtn);
    await waitFor(() => {
      expect(rollbackSpy).toHaveBeenCalledTimes(1);
    });
    await Promise.resolve();
    expect(rollbackSpy).toHaveBeenCalledTimes(1);

    await act(async () => {
      resolveRollback({
        rolledBack: true,
        restoredRulesCount: 1,
        restoredProfileVersion: 3,
      });
    });
  });
});
