import { QueryClient } from "@tanstack/react-query";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import { requestOpenApprovalDialog } from "@/hooks/use-daemon-events";
import {
  BrowserMockTransport,
  DEFAULT_MOCK_APPROVALS,
  type ApprovalProposalSummary,
  type TuulikTransport,
} from "@/services/transport";
import {
  ApprovalConfirmDialog,
  GlobalApprovalDialogHost,
} from "./approval-confirm-dialog";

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

function renderApprovalDialog(
  props: {
    open?: boolean;
    onOpenChange?: (open: boolean) => void;
    proposals?: ApprovalProposalSummary[];
    isLoading?: boolean;
    error?: Error | null;
    onRefetch?: () => void;
  } = {},
  transport: TuulikTransport = new BrowserMockTransport(),
) {
  return render(
    <AppProviders
      queryClient={createTestQueryClient()}
      transport={transport}
      defaultThemePreference="light"
    >
      <ApprovalConfirmDialog
        open={props.open ?? true}
        onOpenChange={props.onOpenChange ?? vi.fn()}
        proposals={props.proposals}
        isLoading={props.isLoading ?? false}
        error={props.error ?? null}
        onRefetch={props.onRefetch ?? vi.fn()}
      />
    </AppProviders>,
  );
}

describe("ApprovalConfirmDialog & GlobalApprovalDialogHost", () => {
  it("renders loading, error with retry, and empty states", async () => {
    const user = userEvent.setup();
    const { rerender } = renderApprovalDialog({
      proposals: undefined,
      isLoading: true,
    });
    expect(screen.getByLabelText("提案队列加载中")).toBeInTheDocument();

    const onRefetch = vi.fn();
    rerender(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={new BrowserMockTransport()}
        defaultThemePreference="light"
      >
        <ApprovalConfirmDialog
          open
          onOpenChange={vi.fn()}
          proposals={undefined}
          isLoading={false}
          error={new Error("IPC 连接中断")}
          onRefetch={onRefetch}
        />
      </AppProviders>,
    );
    expect(screen.getByText("待审批加载失败")).toBeInTheDocument();
    expect(screen.getByText("IPC 连接中断")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "重新获取" }));
    expect(onRefetch).toHaveBeenCalledTimes(1);

    rerender(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={new BrowserMockTransport()}
        defaultThemePreference="light"
      >
        <ApprovalConfirmDialog
          open
          onOpenChange={vi.fn()}
          proposals={[]}
          isLoading={false}
          error={null}
          onRefetch={onRefetch}
        />
      </AppProviders>,
    );
    expect(screen.getByText("当前没有待审阅提案")).toBeInTheDocument();
  });

  it("supports 1-click approve with note on a single proposal and closes cleanly", async () => {
    const user = userEvent.setup();
    const single = DEFAULT_MOCK_APPROVALS[0]!;
    const transport = new BrowserMockTransport({
      pendingApprovals: [single],
    });
    const resolveSpy = vi.spyOn(transport, "resolveApprovalBatch");
    const onOpenChange = vi.fn();

    renderApprovalDialog({ proposals: [single], onOpenChange }, transport);

    const dialog = await screen.findByRole("dialog", { name: "待审批" });
    expect(
      within(dialog).queryByRole("toolbar", { name: "合并审批批量操作栏" }),
    ).toBeNull();

    await user.type(
      within(dialog).getByLabelText(`审核备注：${single.title}`),
      "确认清理",
    );
    await user.click(within(dialog).getByRole("button", { name: "批准" }));

    await waitFor(() => {
      expect(resolveSpy).toHaveBeenCalledWith({
        decisions: [
          {
            proposalId: single.id,
            approved: true,
            reviewerNote: "确认清理",
          },
        ],
      });
    });
    await waitFor(() => {
      expect(onOpenChange).toHaveBeenCalledWith(false);
    });
  });

  it("supports 1-click reject for category/rule proposals and keeps dialog open on failure", async () => {
    const user = userEvent.setup();
    const categoryProposal: ApprovalProposalSummary = {
      id: "prop-cat-delete-1",
      kind: "deleteCategory",
      title: "删除 AI 分类：通知",
      affectedCount: 1,
      source: "mcpClient",
      createdAt: new Date().toISOString(),
      scheduledWindow: null,
    };
    const transport = new BrowserMockTransport({
      pendingApprovals: [categoryProposal],
    });
    const resolveSpy = vi
      .spyOn(transport, "resolveApprovalBatch")
      .mockResolvedValueOnce({
        results: [
          {
            proposalId: categoryProposal.id,
            status: "failed",
            osAuthVerified: false,
            message: "分类存在依赖规则",
          },
        ],
      });
    const onOpenChange = vi.fn();

    renderApprovalDialog(
      { proposals: [categoryProposal], onOpenChange },
      transport,
    );

    const dialog = await screen.findByRole("dialog", { name: "待审批" });
    await user.click(within(dialog).getByRole("button", { name: "驳回" }));

    await waitFor(() => {
      expect(resolveSpy).toHaveBeenCalledWith({
        decisions: [
          {
            proposalId: categoryProposal.id,
            approved: false,
            reviewerNote: null,
          },
        ],
      });
    });
    expect(await within(dialog).findByText("分类存在依赖规则")).toBeInTheDocument();
    expect(onOpenChange).not.toHaveBeenCalledWith(false);
  });

  it("shows batch controls when multiple proposals exist and resolves selected items", async () => {
    const user = userEvent.setup();
    const proposals = DEFAULT_MOCK_APPROVALS.slice(0, 2);
    const transport = new BrowserMockTransport({
      pendingApprovals: proposals,
    });
    const resolveSpy = vi.spyOn(transport, "resolveApprovalBatch");
    const onOpenChange = vi.fn();

    renderApprovalDialog({ proposals, onOpenChange }, transport);

    const dialog = await screen.findByRole("dialog", { name: "待审批" });
    expect(
      within(dialog).getByRole("toolbar", { name: "合并审批批量操作栏" }),
    ).toBeInTheDocument();

    await user.click(within(dialog).getByRole("button", { name: "清空选择" }));
    const batchRejectBtn = within(dialog).getByRole("button", {
      name: "驳回所选",
    });
    expect(batchRejectBtn).toBeDisabled();

    await user.click(within(dialog).getByRole("button", { name: "全选" }));
    await user.click(batchRejectBtn);

    await waitFor(() => {
      expect(resolveSpy).toHaveBeenCalledWith({
        decisions: proposals.map((item) => ({
          proposalId: item.id,
          approved: false,
          reviewerNote: null,
        })),
      });
    });
    await waitFor(() => {
      expect(onOpenChange).toHaveBeenCalledWith(false);
    });
  });

  it("GlobalApprovalDialogHost opens anywhere on requestOpenApprovalDialog", async () => {
    const transport = new BrowserMockTransport({
      pendingApprovals: [DEFAULT_MOCK_APPROVALS[0]!],
    });
    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <GlobalApprovalDialogHost />
      </AppProviders>,
    );

    expect(screen.queryByRole("dialog", { name: "待审批" })).toBeNull();
    requestOpenApprovalDialog();

    const dialog = await screen.findByRole("dialog", { name: "待审批" });
    expect(
      await within(dialog).findByText(DEFAULT_MOCK_APPROVALS[0]!.title),
    ).toBeInTheDocument();
  });
});
