import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vite-plus/test";
import { AppProviders } from "@/components/providers";
import { requestOpenApprovalDialog, useDaemonEvents } from "@/hooks/use-daemon-events";
import {
  BrowserMockTransport,
  DEFAULT_MOCK_APPROVALS,
  type ApprovalProposalSummary,
  type TuulikTransport,
} from "@/services/transport";
import {
  ApprovalConfirmDialog,
  ApprovalReviewView,
  GlobalApprovalDialogHost,
} from "./approval-confirm-dialog";
import { TuulikWorkbench } from "./tuulik-workbench";
import { createTestQueryClient } from "@/test/render";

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
    expect(within(dialog).queryByRole("toolbar", { name: "合并审批批量操作栏" })).toBeNull();

    await user.click(within(dialog).getByRole("button", { name: "添加审核备注" }));
    await user.type(within(dialog).getByLabelText(`审核备注：${single.title}`), "确认清理");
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

    const resolveSpy = vi.spyOn(transport, "resolveApprovalBatch").mockResolvedValueOnce({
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

    renderApprovalDialog({ proposals: [categoryProposal], onOpenChange }, transport);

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
    expect(within(dialog).getByRole("toolbar", { name: "合并审批批量操作栏" })).toBeInTheDocument();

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
    expect(await within(dialog).findByText(DEFAULT_MOCK_APPROVALS[0]!.title)).toBeInTheDocument();
  });

  it("[TC-004] ApprovalReviewView renders full-bleed and closes window when queue drains", async () => {
    const user = userEvent.setup();
    const single = DEFAULT_MOCK_APPROVALS[0]!;
    const transport = new BrowserMockTransport({ pendingApprovals: [single] });
    const onClose = vi.fn();

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <ApprovalReviewView
          mode="window"
          onClose={onClose}
          proposals={[single]}
          isLoading={false}
          error={null}
          onRefetch={vi.fn()}
        />
      </AppProviders>,
    );

    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.queryByRole("button", { name: "关闭窗口" })).toBeNull();
    expect(screen.getByTestId("approval-review-window")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "批准" }));
    await waitFor(() => {
      expect(onClose).toHaveBeenCalledTimes(1);
    });
  });

  it("[TC-004] GlobalApprovalDialogHost stays silent in tauri mode (dedicated window owns approvals)", async () => {
    const baseTransport = new BrowserMockTransport({
      pendingApprovals: [DEFAULT_MOCK_APPROVALS[0]!],
    });

    const tauriLikeTransport: TuulikTransport = Object.assign(baseTransport, {
      mode: "tauri" as const,
      openApprovalWindow: vi.fn().mockResolvedValue(undefined),
      closeApprovalWindow: vi.fn().mockResolvedValue(undefined),
    });

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={tauriLikeTransport}
        defaultThemePreference="light"
      >
        <GlobalApprovalDialogHost />
      </AppProviders>,
    );

    requestOpenApprovalDialog();
    await waitFor(() => {
      expect(screen.queryByRole("dialog", { name: "待审批" })).toBeNull();
    });
  });

  it("[TC-004] clicking StatusBar pending approvals invokes transport.openApprovalWindow when provided", async () => {
    const user = userEvent.setup();

    const baseTransport = new BrowserMockTransport({
      pendingApprovals: [DEFAULT_MOCK_APPROVALS[0]!],
    });

    const openSpy = vi.fn().mockResolvedValue(undefined);

    const tauriLikeTransport: TuulikTransport = Object.assign(baseTransport, {
      openApprovalWindow: openSpy,
      closeApprovalWindow: vi.fn().mockResolvedValue(undefined),
    });

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={tauriLikeTransport}
        defaultThemePreference="light"
      >
        <TuulikWorkbench />
        <GlobalApprovalDialogHost />
      </AppProviders>,
    );

    const approvalsButton = await screen.findByRole("button", { name: /待审批/ });
    await user.click(approvalsButton);

    await waitFor(() => {
      expect(openSpy).toHaveBeenCalledTimes(1);
    });
    expect(screen.queryByRole("dialog", { name: "待审批" })).toBeNull();
  });

  it("clears StatusBar pending approvals badge when tuulik://approvals-resolved fires from another window", async () => {
    const single = DEFAULT_MOCK_APPROVALS[0]!;
    const transport = new BrowserMockTransport({ pendingApprovals: [single] });
    let emitApprovalsResolved: (() => void) | undefined;

    const approvalsResolvedListenFn = vi.fn(async (_eventName: string, handler: () => void) => {
      emitApprovalsResolved = handler;

      return () => {};
    });

    function EventsBridge() {
      useDaemonEvents({
        enabled: true,
        approvalsResolvedListenFn,
      });

      return null;
    }

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <EventsBridge />
        <TuulikWorkbench />
      </AppProviders>,
    );

    expect(await screen.findByRole("button", { name: /待审批 1/ })).toBeInTheDocument();
    expect(approvalsResolvedListenFn).toHaveBeenCalledWith(
      "tuulik://approvals-resolved",
      expect.any(Function),
    );

    await transport.resolveApprovalBatch({
      decisions: [{ proposalId: single.id, approved: false, reviewerNote: null }],
    });
    emitApprovalsResolved?.();

    await waitFor(() => {
      expect(screen.queryByRole("button", { name: /待审批/ })).toBeNull();
    });
  });

  it("renders hydrated highRiskRuleChange without raw UUIDs and uses single non-batch copy", async () => {
    const ruleProposal: ApprovalProposalSummary = {
      id: "prop-rule-list-1",
      kind: "highRiskRuleChange",
      title:
        "Daily distillation: list `jsonlee12138/blog-weekly-webhook <blog-weekly-webhook.jsonlee12138.github.com>` -> cat-66414bfe200c4a7b8d5bc7a93c64f624 (instant)",
      affectedCount: 3,
      source: "daemonDistill",
      createdAt: "2026-12-23T12:00:00+08:00",
      scheduledWindow: "12:30",
      payloadPreview: {
        kind: "high_risk_rule_change",
        proposalType: "add_l0",
        tier: "daily",
        matchType: "list_id",
        matchValue:
          "jsonlee12138/blog-weekly-webhook <blog-weekly-webhook.jsonlee12138.github.com>",
        targetCategoryId: "cat-66414bfe200c4a7b8d5bc7a93c64f624",
        targetCategoryName: "研发通知",
        targetCategoryColor: "indigo",
        targetCategoryDefaultUrgency: "digest",
        targetUrgency: "instant",
        riskReasonCode: "urgencyInstant",
        sampleTotalCount: 3,
        sampleMessages: [
          {
            id: "msg-webhook-1",
            accountId: "acc-1",
            folderRole: "inbox",
            subject: "Re: [blog-weekly-webhook] Weekly digest sent",
            fromName: "GitHub",
            fromEmail: "notifications@github.com",
            receivedAt: "2026-12-22T10:00:00+08:00",
          },
        ],
      },
    };

    const transport = new BrowserMockTransport({ pendingApprovals: [ruleProposal] });
    renderApprovalDialog({ proposals: [ruleProposal] }, transport);

    const dialog = await screen.findByRole("dialog", { name: "待审批" });
    expect(within(dialog).getByText("建议新增自动归类规则")).toBeInTheDocument();
    expect(within(dialog).getByText("基于 3 封样本")).toBeInTheDocument();
    expect(within(dialog).getByText("研发通知")).toBeInTheDocument();
    expect(within(dialog).getByText("jsonlee12138/blog-weekly-webhook")).toBeInTheDocument();
    expect(
      within(dialog).getByText("blog-weekly-webhook.jsonlee12138.github.com"),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText("设为「即时通知」会立即推送系统提醒，需人工确认"),
    ).toBeInTheDocument();
    expect(dialog.textContent).not.toContain("cat-66414bfe200c4a7b8d5bc7a93c64f624");
    expect(dialog.textContent).not.toContain("Daily distillation:");
    expect(dialog.textContent).not.toContain("逐条勾选");
  });

  it("jumps to sample message via focusMessageInMainWindow in window mode", async () => {
    const user = userEvent.setup();

    const ruleProposal: ApprovalProposalSummary = {
      id: "prop-rule-jump-1",
      kind: "highRiskRuleChange",
      title: "raw internal title",
      affectedCount: 1,
      source: "daemonDistill",
      createdAt: "2026-12-23T12:00:00+08:00",
      scheduledWindow: null,
      payloadPreview: {
        kind: "high_risk_rule_change",
        proposalType: "add_l0",
        matchType: "sender",
        matchValue: "alerts@example.com",
        targetCategoryName: "研发通知",
        targetUrgency: "instant",
        riskReasonCode: "urgencyInstant",
        sampleTotalCount: 1,
        sampleMessages: [
          {
            id: "msg-jump-1",
            accountId: "acc-work",
            folderRole: "archive",
            subject: "Alert Sample Subject",
            fromName: "Alert Bot",
            fromEmail: "alerts@example.com",
            receivedAt: "2026-12-23T08:00:00+08:00",
          },
        ],
      },
    };

    const focusSpy = vi.fn().mockResolvedValue(undefined);
    const onClose = vi.fn();

    const transport: TuulikTransport = Object.assign(
      new BrowserMockTransport({ pendingApprovals: [ruleProposal] }),
      { focusMessageInMainWindow: focusSpy },
    );

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <ApprovalReviewView
          mode="window"
          onClose={onClose}
          proposals={[ruleProposal]}
          isLoading={false}
          error={null}
          onRefetch={vi.fn()}
        />
      </AppProviders>,
    );

    await user.click(screen.getByRole("button", { name: "查看样本邮件：Alert Sample Subject" }));
    expect(focusSpy).toHaveBeenCalledWith({
      messageId: "msg-jump-1",
      accountId: "acc-work",
      folderRole: "archive",
    });
    expect(onClose).not.toHaveBeenCalled();
  });

  it("navigates in-app and closes dialog when clicking a sample email in dialog mode", async () => {
    const user = userEvent.setup();

    const ruleProposal: ApprovalProposalSummary = {
      id: "prop-rule-dialog-jump",
      kind: "highRiskRuleChange",
      title: "raw internal title",
      affectedCount: 1,
      source: "daemonDistill",
      createdAt: "2026-12-23T12:00:00+08:00",
      scheduledWindow: null,
      payloadPreview: {
        kind: "high_risk_rule_change",
        proposalType: "add_l0",
        matchType: "sender",
        matchValue: "alerts@example.com",
        targetCategoryName: "研发通知",
        targetUrgency: "instant",
        riskReasonCode: "urgencyInstant",
        sampleTotalCount: 1,
        sampleMessages: [
          {
            id: "msg-dialog-jump-1",
            accountId: "acc-work",
            folderRole: "inbox",
            subject: "Dialog Jump Sample",
            fromName: "Alert Bot",
            fromEmail: "alerts@example.com",
            receivedAt: "2026-12-23T08:00:00+08:00",
          },
        ],
      },
    };

    const onOpenChange = vi.fn();
    renderApprovalDialog({ proposals: [ruleProposal], onOpenChange });

    const dialog = await screen.findByRole("dialog", { name: "待审批" });
    await user.click(
      within(dialog).getByRole("button", { name: "查看样本邮件：Dialog Jump Sample" }),
    );
    expect(onOpenChange).toHaveBeenCalledWith(false);
  });

  it("renders resolved category fallback names and clickable samples for deleteCategory and expunge", async () => {
    const deleteCatProposal: ApprovalProposalSummary = {
      id: "prop-delcat-preview",
      kind: "deleteCategory",
      title: "Delete category",
      affectedCount: 1,
      source: "mcpClient",
      createdAt: "2026-12-23T12:00:00+08:00",
      scheduledWindow: null,
      payloadPreview: {
        kind: "delete_category",
        categoryId: "cat-old",
        currentCategoryName: "旧通知",
        currentCategoryColor: "amber",
        fallbackCategoryId: "newsletter",
        fallbackCategoryName: "订阅资讯",
        fallbackCategoryColor: "slate",
        affectedMessageCount: 12,
      },
    };

    renderApprovalDialog({ proposals: [deleteCatProposal] });

    const dialog = await screen.findByRole("dialog", { name: "待审批" });
    expect(within(dialog).getByText("删除分类「旧通知」")).toBeInTheDocument();
    expect(within(dialog).getByText("影响 12 封邮件")).toBeInTheDocument();
    expect(within(dialog).getByText("订阅资讯")).toBeInTheDocument();
    expect(dialog.textContent).not.toContain("cat-old");
  });
});
