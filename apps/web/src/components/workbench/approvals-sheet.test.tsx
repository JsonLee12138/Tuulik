import { QueryClient } from "@tanstack/react-query";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import {
  BrowserMockTransport,
  DEFAULT_MOCK_APPROVALS,
  type TuulikTransport,
} from "@/services/transport";
import { ApprovalsSheet } from "./approvals-sheet";

function createTestQueryClient() {
  return new QueryClient({
    defaultOptions: {
      queries: { retry: false, gcTime: 0 },
    },
  });
}

function renderApprovalsSheet(
  props: {
    open?: boolean;
    proposals?: typeof DEFAULT_MOCK_APPROVALS | undefined;
    isLoading?: boolean;
    error?: unknown;
    onOpenChange?: (open: boolean) => void;
    onRetry?: () => void;
  } = {},
  transport: TuulikTransport = new BrowserMockTransport(),
) {
  return render(
    <AppProviders
      queryClient={createTestQueryClient()}
      transport={transport}
      defaultThemePreference="light"
    >
      <ApprovalsSheet
        open={props.open ?? true}
        onOpenChange={props.onOpenChange ?? vi.fn()}
        proposals={props.proposals}
        isLoading={props.isLoading ?? false}
        error={props.error ?? null}
        onRetry={props.onRetry ?? vi.fn()}
      />
    </AppProviders>,
  );
}

describe("Phase 4A ApprovalsSheet (Review Center)", () => {
  it("renders loading, error+retry, and empty states", async () => {
    const user = userEvent.setup();
    const onRetry = vi.fn();

    const { rerender } = render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={new BrowserMockTransport()}
        defaultThemePreference="light"
      >
        <ApprovalsSheet
          open
          onOpenChange={vi.fn()}
          proposals={undefined}
          isLoading
          error={null}
          onRetry={onRetry}
        />
      </AppProviders>,
    );
    expect(screen.getByLabelText("提案队列加载中")).toBeInTheDocument();

    rerender(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={new BrowserMockTransport()}
        defaultThemePreference="light"
      >
        <ApprovalsSheet
          open
          onOpenChange={vi.fn()}
          proposals={undefined}
          isLoading={false}
          error="审批队列加载失败"
          onRetry={onRetry}
        />
      </AppProviders>,
    );
    expect(screen.getByText("待审批队列加载失败")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "重新获取" }));
    expect(onRetry).toHaveBeenCalledTimes(1);

    rerender(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={new BrowserMockTransport()}
        defaultThemePreference="light"
      >
        <ApprovalsSheet
          open
          onOpenChange={vi.fn()}
          proposals={[]}
          isLoading={false}
          error={null}
          onRetry={onRetry}
        />
      </AppProviders>,
    );
    expect(screen.getByText("当前没有待审阅提案")).toBeInTheDocument();
  });

  it("supports select-all, invert, clear, per-item approve/reject + note, batch submit, and OS auth badges", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const resolveSpy = vi.spyOn(transport, "resolveApprovalBatch");

    renderApprovalsSheet({ proposals: DEFAULT_MOCK_APPROVALS }, transport);

    const submitBtn = screen.getByRole("button", { name: "批量提交决定" });
    expect(submitBtn).toBeDisabled();

    // Select all -> invert -> clear -> select 2 proposals
    await user.click(screen.getByRole("button", { name: "全选" }));
    expect(screen.getByText("已选 3 / 3")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "反选" }));
    expect(screen.getByText("已选 0 / 3")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "全选" }));
    await user.click(
      screen.getByRole("checkbox", {
        name: /选择提案：月度静默与退订建议/,
      }),
    );
    expect(screen.getByText("已选 2 / 3")).toBeInTheDocument();

    // Set #1 approved with note, #2 rejected with note
    await user.type(
      screen.getByLabelText(/审核备注：永久清理 90 天前已读营销邮件/),
      "Touch ID 放行清理",
    );

    const secondDecisionGroup = screen.getByRole("radiogroup", {
      name: /审阅决定：周蒸馏提案/,
    });
    await user.click(within(secondDecisionGroup).getByRole("radio", { name: "驳回" }));
    await user.type(
      screen.getByLabelText(/审核备注：周蒸馏提案/),
      "暂保留该硬规则",
    );

    await user.click(submitBtn);

    await waitFor(() => {
      expect(resolveSpy).toHaveBeenCalledWith({
        decisions: [
          {
            proposalId: "prop-cleanup-promo-90d",
            approved: true,
            reviewerNote: "Touch ID 放行清理",
          },
          {
            proposalId: "prop-distill-weekly-demote",
            approved: false,
            reviewerNote: "暂保留该硬规则",
          },
        ],
      });
    });

    const resultsRegion = await screen.findByRole("region", {
      name: "批量审阅结果",
    });
    expect(within(resultsRegion).getByText("已执行")).toBeInTheDocument();
    expect(within(resultsRegion).getByText("已驳回")).toBeInTheDocument();
    expect(
      within(resultsRegion).getByText("系统生物/密码鉴权已验证"),
    ).toBeInTheDocument();
    expect(within(resultsRegion).getByText("未经过 OS 鉴权")).toBeInTheDocument();
  });

  it("displays OS auth Fail-Closed failure clearly when osAuthVerified is false on destructive approval", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport({
      approvalOsAuthFailIds: ["prop-cleanup-promo-90d"],
    });

    renderApprovalsSheet({ proposals: DEFAULT_MOCK_APPROVALS }, transport);

    await user.click(
      screen.getByRole("checkbox", {
        name: /选择提案：永久清理 90 天前已读营销邮件/,
      }),
    );
    await user.click(screen.getByRole("button", { name: "批量提交决定" }));

    const resultsRegion = await screen.findByRole("region", {
      name: "批量审阅结果",
    });
    expect(within(resultsRegion).getByText("执行失败")).toBeInTheDocument();
    expect(within(resultsRegion).getByText("未经过 OS 鉴权")).toBeInTheDocument();
    expect(
      within(resultsRegion).getByText(/OS 生物识别 \/ 密码鉴权未通过/),
    ).toBeInTheDocument();
  });
});
