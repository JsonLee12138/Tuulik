import { QueryClient } from "@tanstack/react-query";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import { BrowserMockTransport, type TuulikTransport } from "@/services/transport";
import { ConfirmCleanupDialog } from "./confirm-cleanup-dialog";
import { TuulikWorkbench } from "./tuulik-workbench";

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

function renderWorkbench(transport: TuulikTransport = new BrowserMockTransport()) {
  return render(
    <AppProviders
      queryClient={createTestQueryClient()}
      transport={transport}
      defaultThemePreference="light"
    >
      <TuulikWorkbench />
    </AppProviders>,
  );
}

describe("Direct Confirmation Cleanup Flow (No Preview Modal or OS Password)", () => {
  it("removes sidebar footer trash cleanup, places Empty Trash button on trash filter row, and confirms deletion directly", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const planSpy = vi.spyOn(transport, "planCleanup");
    const execSpy = vi.spyOn(transport, "executeCleanup");

    renderWorkbench(transport);

    // Sidebar footer no longer renders 清理回收站
    const nav = await screen.findByRole("navigation", { name: "Tuulik 导航栏" });
    expect(
      within(nav).queryByRole("button", { name: /清理回收站/ }),
    ).toBeNull();

    // Navigate to Trash root folder -> 清理回收站 appears on active filter bar
    await user.click(within(nav).getByRole("button", { name: /^回收站/ }));
    const emptyTrashBtn = await screen.findByRole("button", {
      name: "清理回收站",
    });
    expect(emptyTrashBtn).toBeEnabled();
    expect(emptyTrashBtn.className).toContain("ml-auto");

    await user.click(emptyTrashBtn);
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("确认永久删除")).toBeInTheDocument();
    expect(within(dialog).queryByText("批量清理预览")).toBeNull();

    // Confirm triggers planCleanup -> executeCleanup cleanly without OS password
    await user.click(within(dialog).getByRole("button", { name: "确认执行" }));

    await waitFor(() => {
      expect(planSpy).toHaveBeenCalledWith(
        expect.objectContaining({ scope: "trash", action: "expunge" }),
      );
      expect(execSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          action: "expunge",
          urgentInteractive: true,
        }),
      );
    });

    await waitFor(() => {
      expect(screen.queryByText("确认永久删除")).toBeNull();
    });
  });

  it("immediately resolves queued proposals without OS password confirmation", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const execSpy = vi
      .spyOn(transport, "executeCleanup")
      .mockResolvedValueOnce({
        status: "queuedForReview",
        affectedCount: 1,
        queuedProposalId: "prop-q-1",
        auditId: "audit-q-1",
        scheduledWindow: null,
        errors: [],
      });
    const resolveSpy = vi.spyOn(transport, "resolveApprovalBatch");

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <ConfirmCleanupDialog
          open
          sessionKey={2}
          request={{
            scope: "trash",
            accountId: null,
            action: "expunge",
            scopeLabel: "全部已连接账号回收站",
          }}
          onOpenChange={vi.fn()}
        />
      </AppProviders>,
    );

    const dialog = await screen.findByRole("dialog");
    await user.click(within(dialog).getByRole("button", { name: "确认执行" }));

    await waitFor(() => {
      expect(execSpy).toHaveBeenCalledTimes(1);
      expect(resolveSpy).toHaveBeenCalledWith({
        decisions: [
          expect.objectContaining({
            proposalId: "prop-q-1",
            approved: true,
          }),
        ],
      });
    });
  });

  it("shows empty notice and closes cleanly when no eligible messages exist", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport({
      trashedMessages: [],
    });

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <ConfirmCleanupDialog
          open
          sessionKey={1}
          request={{
            scope: "trash",
            accountId: null,
            action: "expunge",
            scopeLabel: "全部已连接账号回收站",
          }}
          onOpenChange={vi.fn()}
        />
      </AppProviders>,
    );

    const dialog = await screen.findByRole("dialog");
    await user.click(within(dialog).getByRole("button", { name: "确认执行" }));
    expect(await screen.findByText("没有需要清理的邮件")).toBeInTheDocument();
  });
});
