import { QueryClient } from "@tanstack/react-query";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import {
  BrowserMockTransport,
  DEFAULT_MOCK_DAEMON_STATUS,
  type TuulikTransport,
} from "@/services/transport";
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

  it("renders empty states, handles null originalCategoryId/userNote, and revokes semantic memory via delete_rule", async () => {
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
});
