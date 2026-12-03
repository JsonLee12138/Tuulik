import { QueryClient } from "@tanstack/react-query";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import { BrowserMockTransport, type TuulikTransport } from "@/services/transport";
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

describe("Phase 4A Mark-and-Review Unified Bulk Cleanup", () => {
  it("opens trash cleanup review from sidebar, shows exclusions, enforces expunge checkbox & reset, queues for review, and jumps to Review Center", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const planSpy = vi.spyOn(transport, "planCleanup");
    const execSpy = vi.spyOn(transport, "executeCleanup");

    renderWorkbench(transport);

    const trashBtn = await screen.findByRole("button", {
      name: /清理垃圾箱/,
    });
    await user.click(trashBtn);

    await waitFor(() => {
      expect(planSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          scope: "trash",
          action: "expunge",
          accountId: null,
        }),
      );
    });

    const dialog = await screen.findByRole("dialog");
    expect(
      within(dialog).getByText("Mark-and-Review 批量清理预览"),
    ).toBeInTheDocument();

    // Candidate count = 4, eligible = 2, starred = 1, whitelist = 1
    const stats = await within(dialog).findByLabelText("清理影响统计");
    expect(within(stats).getByText("4")).toBeInTheDocument();
    expect(within(stats).getByText("2")).toBeInTheDocument();
    expect(within(stats).getAllByText("1").length).toBeGreaterThanOrEqual(2);
    expect(
      within(dialog).getByText(/CleanupGuard 自动保护已生效/),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText("promo@clouddeals.example.com"),
    ).toBeInTheDocument();

    // Secondary checkbox confirmation required for expunge
    const submitBtn = within(dialog).getByRole("button", {
      name: /提交永久删除至审批队列/,
    });
    expect(submitBtn).toBeDisabled();

    const confirmCheckbox = within(dialog).getByRole("checkbox", {
      name: /我确认永久删除这 2 封邮件，此操作不可恢复/,
    });
    await user.click(confirmCheckbox);
    expect(submitBtn).toBeEnabled();

    // Switching action resets confirmation checkbox, and closing/reopening resets too
    await user.click(within(dialog).getByRole("radio", { name: "归档" }));
    await user.click(within(dialog).getByRole("radio", { name: "永久删除" }));
    const resetCheckbox = await within(dialog).findByRole("checkbox", {
      name: /我确认永久删除这 2 封邮件，此操作不可恢复/,
    });
    expect(resetCheckbox).not.toBeChecked();

    await user.click(resetCheckbox);
    await user.type(
      within(dialog).getByLabelText("清理原因 / 审计备注（可选）"),
      "定期清理过期促销",
    );
    await user.click(
      within(dialog).getByRole("button", { name: /提交永久删除至审批队列/ }),
    );

    await waitFor(() => {
      expect(execSpy).toHaveBeenCalledWith({
        action: "expunge",
        messageIds: ["msg-trash-promo-101", "msg-trash-promo-102"],
        reason: "定期清理过期促销",
      });
    });

    const resultRegion = await within(dialog).findByRole("region", {
      name: "清理执行结果",
    });
    expect(
      within(resultRegion).getByText(/已加入合并审批队列/),
    ).toBeInTheDocument();
    expect(
      within(resultRegion).getByText("今日 18:30 合并审阅窗"),
    ).toBeInTheDocument();

    // Jump directly to Review Center
    await user.click(
      within(resultRegion).getByRole("button", {
        name: /前往合并审批中心/,
      }),
    );

    expect(
      await screen.findByText(/永久删除 2 封已确认清理邮件/),
    ).toBeInTheDocument();
  });

  it("disables submit when eligibleCount === 0 and displays completed and partial cleanup results cleanly", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport({
      trashedMessages: [],
      partialCleanupErrorIds: ["msg-promo-cloud-07"],
    });

    renderWorkbench(transport);
    await screen.findByRole("list", { name: "邮件会话列表" });

    // Empty trash -> eligibleCount === 0 -> submit disabled
    await user.click(screen.getByRole("button", { name: /清理垃圾箱/ }));
    const emptyDialog = await screen.findByRole("dialog");
    expect(
      await within(emptyDialog).findByText("当前没有可执行清理的邮件"),
    ).toBeInTheDocument();
    expect(
      within(emptyDialog).getByRole("button", { name: /提交永久删除至审批队列 \(0\)/ }),
    ).toBeDisabled();
    await user.click(within(emptyDialog).getByRole("button", { name: "取消" }));

    // CategoryCleanupBar partial failure when trashing promo category
    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    await user.click(within(nav).getByRole("button", { name: /营销推广/ }));
    await screen.findByRole("heading", { level: 1, name: "营销推广" });

    const cleanupBar = screen.getByRole("region", { name: "分类批量清理工具栏" });
    await user.click(within(cleanupBar).getByRole("button", { name: "批量清理与退订" }));
    await user.click(within(cleanupBar).getByRole("button", { name: "批量移至垃圾箱" }));

    const partialDialog = await screen.findByRole("dialog");
    await user.click(
      await within(partialDialog).findByRole("button", {
        name: /确认执行移至垃圾箱 \(2\)/,
      }),
    );

    const partialResult = await within(partialDialog).findByRole("region", {
      name: "清理执行结果",
    });
    expect(
      within(partialResult).getByText(/部分邮件处理完成（成功 1 封，失败 1 封）/),
    ).toBeInTheDocument();
    expect(within(partialResult).getByText("msg-promo-cloud-07")).toBeInTheDocument();
    expect(
      within(partialResult).getByText(/远端 IMAP UID 同步锁冲突/),
    ).toBeInTheDocument();
  });

  it("supports CategoryCleanupBar filters (olderThanDays, mutually exclusive read state, senderEmail) and manual selection scope", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const planSpy = vi.spyOn(transport, "planCleanup");

    renderWorkbench(transport);
    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    await user.click(await within(nav).findByRole("button", { name: /营销推广/ }));
    await screen.findByRole("heading", { level: 1, name: "营销推广" });

    const cleanupBar = screen.getByRole("region", { name: "分类批量清理工具栏" });
    await user.click(within(cleanupBar).getByRole("button", { name: "批量清理与退订" }));

    await user.click(within(cleanupBar).getByRole("radio", { name: "30 天前" }));
    await user.click(
      within(cleanupBar).getByRole("radio", { name: "清理筛选：仅未读" }),
    );
    // Switch to 仅已读 -> strictly mutually exclusive
    await user.click(
      within(cleanupBar).getByRole("radio", { name: "清理筛选：仅已读" }),
    );
    expect(
      within(cleanupBar).getByRole("radio", { name: "清理筛选：仅未读" }),
    ).toHaveAttribute("aria-checked", "false");
    expect(
      within(cleanupBar).getByRole("radio", { name: "清理筛选：仅已读" }),
    ).toHaveAttribute("aria-checked", "true");

    const senderInput = within(cleanupBar).getByLabelText("按发件人邮箱筛选");
    act(() => {
      senderInput.focus();
    });
    await user.type(senderInput, "campaign.example.cn", { skipClick: true });
    await user.click(within(cleanupBar).getByRole("button", { name: "批量归档" }));

    await waitFor(() => {
      expect(planSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          scope: "category",
          categoryId: "promo",
          olderThanDays: 30,
          senderEmail: "campaign.example.cn",
          unreadOnly: null,
          readOnly: true,
          action: "archive",
        }),
      );
    });

    const archiveDialog30d = await screen.findByRole("dialog");
    expect(
      await within(archiveDialog30d).findByText("当前没有可执行清理的邮件"),
    ).toBeInTheDocument();
    await user.click(within(archiveDialog30d).getByRole("button", { name: "取消" }));

    // Reset time window to 全部时间 so msg-promo-cloud-07 (~1 day old) matches
    await user.click(within(cleanupBar).getByRole("radio", { name: "全部时间" }));
    await user.click(within(cleanupBar).getByRole("button", { name: "批量归档" }));

    const archiveDialog = await screen.findByRole("dialog");
    await user.click(
      await within(archiveDialog).findByRole("button", { name: "确认执行归档 (1)" }),
    );
    expect(
      await within(archiveDialog).findByText(/已完成清理（处理 1 封邮件）/),
    ).toBeInTheDocument();
    await user.click(within(archiveDialog).getByRole("button", { name: "关闭" }));

    // Manual selection switches scope to selectedMessages
    await user.click(screen.getByRole("button", { name: "批量选择" }));
    const batchBar = screen.getByRole("region", { name: "批量操作栏" });
    await user.click(
      within(batchBar).getByRole("checkbox", { name: "全选当前列表邮件" }),
    );

    planSpy.mockClear();
    await user.click(within(batchBar).getByRole("button", { name: "移至垃圾箱" }));
    await waitFor(() => {
      expect(planSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          scope: "selectedMessages",
          messageIds: ["msg-promo-saas-12"],
          action: "trash",
        }),
      );
    });
  });

  it("does not silently refetch preview on window focus and resets expunge confirmation when refreshed planId changes", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const basePlanCleanup = transport.planCleanup.bind(transport);
    const planSpy = vi.spyOn(transport, "planCleanup");

    renderWorkbench(transport);

    await user.click(await screen.findByRole("button", { name: /清理垃圾箱/ }));
    await waitFor(() => {
      expect(planSpy).toHaveBeenCalledTimes(1);
    });

    const dialog = await screen.findByRole("dialog");
    const confirmCheckbox = await within(dialog).findByRole("checkbox", {
      name: /我确认永久删除这 2 封邮件，此操作不可恢复/,
    });
    const submitBtn = within(dialog).getByRole("button", {
      name: /提交永久删除至审批队列/,
    });

    await user.click(confirmCheckbox);
    expect(confirmCheckbox).toBeChecked();
    expect(submitBtn).toBeEnabled();

    // Window focus must NOT trigger silent background refresh of the preview snapshot
    act(() => {
      window.dispatchEvent(new Event("focus"));
    });
    await Promise.resolve();
    expect(planSpy).toHaveBeenCalledTimes(1);

    // Next manual refresh yields a different planId -> confirmation checkbox must automatically reset
    planSpy.mockImplementationOnce(async (input) => {
      const nextPlan = await basePlanCleanup(input);
      return {
        ...nextPlan,
        planId: `${nextPlan.planId}-refreshed-v2`,
      };
    });

    await user.click(
      within(dialog).getByRole("button", { name: "刷新清理预览" }),
    );
    await waitFor(() => {
      expect(planSpy).toHaveBeenCalledTimes(2);
    });

    const refreshedCheckbox = await within(dialog).findByRole("checkbox", {
      name: /我确认永久删除这 2 封邮件，此操作不可恢复/,
    });
    const refreshedSubmitBtn = within(dialog).getByRole("button", {
      name: /提交永久删除至审批队列/,
    });
    expect(refreshedCheckbox).not.toBeChecked();
    expect(refreshedSubmitBtn).toBeDisabled();
  });

  it("prunes cleaned message caches and clears active reading state without flashing 邮件详情加载失败", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const origGetDetail = transport.getMessageDetail.bind(transport);
    const origExecuteCleanup = transport.executeCleanup.bind(transport);

    let promo07Cleaned = false;
    vi.spyOn(transport, "executeCleanup").mockImplementation(async (input) => {
      const res = await origExecuteCleanup(input);
      if (input.messageIds.includes("msg-promo-cloud-07")) {
        promo07Cleaned = true;
      }
      return res;
    });
    const detailSpy = vi
      .spyOn(transport, "getMessageDetail")
      .mockImplementation(async (input) => {
        if (promo07Cleaned && input.messageId === "msg-promo-cloud-07") {
          throw new Error("NOT_FOUND: msg-promo-cloud-07");
        }
        return origGetDetail(input);
      });

    renderWorkbench(transport);
    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    await user.click(await within(nav).findByRole("button", { name: /营销推广/ }));
    await screen.findByRole("heading", { level: 1, name: "营销推广" });

    const listRegion = screen.getByRole("region", { name: "邮件列表" });
    await user.click(
      await within(listRegion).findByText("双十二云主机限时 1.5 折，新老同享续费礼包"),
    );

    const readerRegion = screen.getByRole("region", { name: "安全沙盒邮件阅读区" });
    expect(
      await within(readerRegion).findByRole("heading", {
        level: 2,
        name: "双十二云主机限时 1.5 折，新老同享续费礼包",
      }),
    ).toBeInTheDocument();

    detailSpy.mockClear();
    await user.click(
      within(readerRegion).getByRole("button", { name: "移至垃圾箱" }),
    );

    const dialog = await screen.findByRole("dialog");
    await user.click(
      await within(dialog).findByRole("button", {
        name: /确认执行移至垃圾箱 \(1\)/,
      }),
    );
    expect(
      await within(dialog).findByText(/已完成清理（处理 1 封邮件）/),
    ).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "关闭" }));

    expect(screen.queryByText("邮件详情加载失败")).not.toBeInTheDocument();
    expect(
      within(listRegion).queryByText("双十二云主机限时 1.5 折，新老同享续费礼包"),
    ).not.toBeInTheDocument();
    expect(detailSpy).not.toHaveBeenCalledWith({
      messageId: "msg-promo-cloud-07",
    });
  });

  it("disables CategoryCleanupBar filter controls and shows manual selection notice when items are checked", async () => {
    const user = userEvent.setup();
    renderWorkbench(new BrowserMockTransport());

    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    await user.click(await within(nav).findByRole("button", { name: /营销推广/ }));
    await screen.findByRole("heading", { level: 1, name: "营销推广" });

    const cleanupBar = screen.getByRole("region", { name: "分类批量清理工具栏" });
    await user.click(within(cleanupBar).getByRole("button", { name: "批量清理与退订" }));

    await user.click(screen.getByRole("button", { name: "批量选择" }));
    const batchBar = screen.getByRole("region", { name: "批量操作栏" });
    await user.click(
      within(batchBar).getByRole("checkbox", { name: "全选当前列表邮件" }),
    );

    expect(
      within(cleanupBar).getByText(/已勾选邮件，将以手动勾选范围为准/),
    ).toBeInTheDocument();
    expect(
      within(cleanupBar).getByRole("radio", { name: "30 天前" }),
    ).toBeDisabled();
    expect(
      within(cleanupBar).getByRole("radio", { name: "清理筛选：仅未读" }),
    ).toBeDisabled();
    expect(
      within(cleanupBar).getByLabelText("按发件人邮箱筛选"),
    ).toBeDisabled();
  });
});
