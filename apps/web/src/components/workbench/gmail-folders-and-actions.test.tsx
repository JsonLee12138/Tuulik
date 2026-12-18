import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { AppProviders } from "@/components/providers";
import { BrowserMockTransport, type TuulikTransport } from "@/services/transport";
import { TuulikWorkbench } from "./tuulik-workbench";
import { createTestQueryClient } from "@/test/render";

function renderWorkbench(transport: TuulikTransport = new BrowserMockTransport()) {
  const queryClient = createTestQueryClient();

  return render(
    <AppProviders queryClient={queryClient} transport={transport} defaultThemePreference="light">
      <TuulikWorkbench />
    </AppProviders>,
  );
}

describe("Gmail system folders, reversible actions, shortcuts, and undo toasts", () => {
  const originalInnerWidth = window.innerWidth;

  beforeEach(() => {
    window.localStorage.clear();
    Object.defineProperty(window, "innerWidth", {
      writable: true,
      configurable: true,
      value: 1440,
    });
  });

  afterEach(() => {
    Object.defineProperty(window, "innerWidth", {
      writable: true,
      configurable: true,
      value: originalInnerWidth,
    });
  });

  it("switches across all system folders with live folderCounts and stars a message", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    renderWorkbench(transport);

    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    const listRegion = screen.getByRole("region", { name: "邮件列表" });

    // Wait for initial inbox messages and folder counts
    await within(listRegion).findByText("登录校验验证码 849216（5 分钟内有效）");

    // Star the first inbox message via row quick action
    const starBtn = within(listRegion).getByRole("button", {
      name: "加星标：登录校验验证码 849216（5 分钟内有效）",
    });

    await user.click(starBtn);

    await waitFor(() => {
      expect(
        within(listRegion).getByRole("button", {
          name: "取消星标：登录校验验证码 849216（5 分钟内有效）",
        }),
      ).toHaveAttribute("aria-pressed", "true");
    });

    // Visit Starred folder and confirm starred message is listed
    await user.click(within(nav).getByRole("button", { name: /^已加星标/ }));
    expect(
      await within(listRegion).findByRole("heading", { level: 1, name: "已加星标" }),
    ).toBeInTheDocument();
    expect(
      await within(listRegion).findByText("登录校验验证码 849216（5 分钟内有效）"),
    ).toBeInTheDocument();

    // Visit Archive folder -> verify archived fixture message
    await user.click(within(nav).getByRole("button", { name: /^已归档/ }));
    expect(
      await within(listRegion).findByRole("heading", { level: 1, name: "已归档" }),
    ).toBeInTheDocument();
    expect(
      await within(listRegion).findByText("v0.1.0 Milestone Signed Off · Q3 架构验收归档"),
    ).toBeInTheDocument();

    // Visit Spam folder -> verify spam fixture message
    await user.click(within(nav).getByRole("button", { name: /^垃圾信箱/ }));
    expect(
      await within(listRegion).findByRole("heading", { level: 1, name: "垃圾信箱" }),
    ).toBeInTheDocument();
    expect(
      await within(listRegion).findByText(
        "【疑似垃圾邮件】Urgent: Verify your mailbox quota immediately",
      ),
    ).toBeInTheDocument();

    // Visit Trash folder -> verify trash fixture message
    await user.click(within(nav).getByRole("button", { name: /^回收站/ }));
    expect(
      await within(listRegion).findByRole("heading", { level: 1, name: "回收站" }),
    ).toBeInTheDocument();
    expect(
      await within(listRegion).findByText("【已过期】黑五云存储优惠券即将失效"),
    ).toBeInTheDocument();
  });

  it("supports direct archive with Undo Toast and restores back to Inbox", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    renderWorkbench(transport);

    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    const listRegion = screen.getByRole("region", { name: "邮件列表" });
    await within(listRegion).findByText("登录校验验证码 849216（5 分钟内有效）");

    // Archive via row quick action
    await user.click(
      within(listRegion).getByRole("button", {
        name: "归档：登录校验验证码 849216（5 分钟内有效）",
      }),
    );

    await waitFor(() => {
      expect(
        within(listRegion).queryByText("登录校验验证码 849216（5 分钟内有效）"),
      ).not.toBeInTheDocument();
    });

    const toastTitle = await screen.findByText("已归档 1 封邮件");
    const toastCard = toastTitle.closest('[data-slot="toast"]');

    if (!(toastCard instanceof HTMLElement)) {
      throw new Error("Expected toast card element");
    }

    // Undo restores the message back to Inbox
    await user.click(within(toastCard).getByRole("button", { name: "撤销" }));

    expect(
      await within(listRegion).findByText("登录校验验证码 849216（5 分钟内有效）"),
    ).toBeInTheDocument();

    // Also test shortcut `e` archive & confirm it appears in Archive folder
    await user.click(within(listRegion).getByText("登录校验验证码 849216（5 分钟内有效）"));
    fireEvent.keyDown(window, { key: "e" });

    await waitFor(() => {
      expect(
        within(listRegion).queryByText("登录校验验证码 849216（5 分钟内有效）"),
      ).not.toBeInTheDocument();
    });

    await user.click(within(nav).getByRole("button", { name: /^已归档/ }));
    expect(
      await within(listRegion).findByText("登录校验验证码 849216（5 分钟内有效）"),
    ).toBeInTheDocument();
  });

  it("supports Trash + Restore and Report Spam + Not Spam workflows", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    renderWorkbench(transport);

    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    const listRegion = screen.getByRole("region", { name: "邮件列表" });
    await within(listRegion).findByText("登录校验验证码 849216（5 分钟内有效）");

    // Trash via shortcut `#`
    await user.click(within(listRegion).getByText("登录校验验证码 849216（5 分钟内有效）"));
    fireEvent.keyDown(window, { key: "#" });

    await waitFor(() => {
      expect(
        within(listRegion).queryByText("登录校验验证码 849216（5 分钟内有效）"),
      ).not.toBeInTheDocument();
    });

    // Switch to Trash -> Restore back to Inbox
    await user.click(within(nav).getByRole("button", { name: /^回收站/ }));
    expect(
      await within(listRegion).findByText("登录校验验证码 849216（5 分钟内有效）"),
    ).toBeInTheDocument();
    await user.click(
      within(listRegion).getByRole("button", {
        name: "恢复到收件箱：登录校验验证码 849216（5 分钟内有效）",
      }),
    );
    await waitFor(() => {
      expect(
        within(listRegion).queryByText("登录校验验证码 849216（5 分钟内有效）"),
      ).not.toBeInTheDocument();
    });

    // Switch back to Inbox -> Report Spam on second message -> Mark Not Spam in Spam folder
    await user.click(within(nav).getByRole("button", { name: /^全部邮件/ }));
    expect(
      await within(listRegion).findByText("登录校验验证码 849216（5 分钟内有效）"),
    ).toBeInTheDocument();

    await user.click(
      within(listRegion).getByRole("button", {
        name: "举报垃圾信箱：登录校验验证码 849216（5 分钟内有效）",
      }),
    );
    await waitFor(() => {
      expect(
        within(listRegion).queryByText("登录校验验证码 849216（5 分钟内有效）"),
      ).not.toBeInTheDocument();
    });

    await user.click(within(nav).getByRole("button", { name: /^垃圾信箱/ }));
    expect(
      await within(listRegion).findByText("登录校验验证码 849216（5 分钟内有效）"),
    ).toBeInTheDocument();

    await user.click(
      within(listRegion).getByRole("button", {
        name: "不是垃圾信箱：登录校验验证码 849216（5 分钟内有效）",
      }),
    );
    await waitFor(() => {
      expect(
        within(listRegion).queryByText("登录校验验证码 849216（5 分钟内有效）"),
      ).not.toBeInTheDocument();
    });

    await user.click(within(nav).getByRole("button", { name: /^全部邮件/ }));
    expect(
      await within(listRegion).findByText("登录校验验证码 849216（5 分钟内有效）"),
    ).toBeInTheDocument();
  });

  it("opens batch toolbar on row checkbox click and handles Shift+I / Shift+U read state", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const markReadSpy = vi.spyOn(transport, "markMessageRead");
    renderWorkbench(transport);

    const listRegion = screen.getByRole("region", { name: "邮件列表" });
    await within(listRegion).findByText("登录校验验证码 849216（5 分钟内有效）");

    // Batch bar is not visible before checking any row
    expect(screen.queryByRole("region", { name: "批量操作栏" })).not.toBeInTheDocument();

    // Clicking a row checkbox directly opens the batch toolbar without clicking "批量选择"
    await user.click(
      within(listRegion).getByRole("checkbox", {
        name: "选择邮件：登录校验验证码 849216（5 分钟内有效）",
      }),
    );
    const batchBar = await screen.findByRole("region", { name: "批量操作栏" });
    expect(within(batchBar).getByText("已选 1 封")).toBeInTheDocument();

    // Mark read via batch toolbar
    await user.click(within(batchBar).getByRole("button", { name: "标为已读" }));
    await waitFor(() => {
      expect(markReadSpy).toHaveBeenCalledWith({
        messageId: "msg-otp-aliyun-01",
        isRead: true,
      });
    });

    // Shift+U marks selected back to unread, Shift+I marks read again
    fireEvent.keyDown(window, { key: "U", shiftKey: true });
    await waitFor(() => {
      expect(markReadSpy).toHaveBeenCalledWith({
        messageId: "msg-otp-aliyun-01",
        isRead: false,
      });
    });

    fireEvent.keyDown(window, { key: "I", shiftKey: true });
    await waitFor(() => {
      expect(markReadSpy).toHaveBeenLastCalledWith({
        messageId: "msg-otp-aliyun-01",
        isRead: true,
      });
    });
  });

  it("ignores Gmail shortcuts inside inputs and when dialogs are open", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const cleanupSpy = vi.spyOn(transport, "executeCleanup");
    const starSpy = vi.spyOn(transport, "setMessageStarred");
    const spamSpy = vi.spyOn(transport, "reportSpam");
    renderWorkbench(transport);

    const listRegion = screen.getByRole("region", { name: "邮件列表" });
    await within(listRegion).findByText("登录校验验证码 849216（5 分钟内有效）");

    // Focus search input and dispatch Gmail shortcuts — must be ignored
    const searchInput = screen.getByRole("searchbox", { name: "搜索邮件列表" });
    act(() => {
      searchInput.focus();
    });
    fireEvent.keyDown(searchInput, { key: "e" });
    fireEvent.keyDown(searchInput, { key: "#" });
    fireEvent.keyDown(searchInput, { key: "!" });
    fireEvent.keyDown(searchInput, { key: "s" });

    expect(cleanupSpy).not.toHaveBeenCalled();
    expect(starSpy).not.toHaveBeenCalled();
    expect(spamSpy).not.toHaveBeenCalled();

    // Open AddAccount dialog and dispatch shortcuts — must be ignored
    await user.click(screen.getByRole("button", { name: "添加账号" }));
    expect(await screen.findByRole("dialog")).toBeInTheDocument();

    fireEvent.keyDown(window, { key: "e" });
    fireEvent.keyDown(window, { key: "#" });
    fireEvent.keyDown(window, { key: "!" });
    fireEvent.keyDown(window, { key: "s" });

    expect(cleanupSpy).not.toHaveBeenCalled();
    expect(starSpy).not.toHaveBeenCalled();
    expect(spamSpy).not.toHaveBeenCalled();
  });

  it("preserves starred archived messages in Starred view with unarchive actions and restores trashed items to original archive/inbox folder on Undo", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const restoreSpy = vi.spyOn(transport, "restoreMessages");
    renderWorkbench(transport);

    const nav = screen.getByRole("navigation", { name: "Tuulik 导航栏" });
    const listRegion = screen.getByRole("region", { name: "邮件列表" });
    await within(listRegion).findByText("登录校验验证码 849216（5 分钟内有效）");

    // Star the first inbox message and open Starred folder
    await user.click(
      within(listRegion).getByRole("button", {
        name: "加星标：登录校验验证码 849216（5 分钟内有效）",
      }),
    );
    await user.click(within(nav).getByRole("button", { name: /^已加星标/ }));
    await user.click(await within(listRegion).findByText("登录校验验证码 849216（5 分钟内有效）"));

    // Archive it while inside Starred view -> stays visible in Starred, row & reader switch to 取消归档
    await user.click(
      within(listRegion).getByRole("button", {
        name: "归档：登录校验验证码 849216（5 分钟内有效）",
      }),
    );

    const unarchiveBtn = await within(listRegion).findByRole("button", {
      name: "取消归档：登录校验验证码 849216（5 分钟内有效）",
    });

    expect(unarchiveBtn).toBeInTheDocument();
    expect(
      within(listRegion).queryByRole("button", {
        name: "归档：登录校验验证码 849216（5 分钟内有效）",
      }),
    ).not.toBeInTheDocument();

    const readerRegion = await screen.findByRole("region", {
      name: "邮件阅读区",
    });

    expect(
      await within(readerRegion).findByRole("button", { name: "取消归档" }),
    ).toBeInTheDocument();

    // Multi-select both the archived starred message and an inbox starred message, trash both, then click Undo
    await user.click(
      within(listRegion).getByRole("checkbox", {
        name: "选择邮件：登录校验验证码 849216（5 分钟内有效）",
      }),
    );
    await user.click(
      within(listRegion).getByRole("checkbox", {
        name: "选择邮件：[Tuulik] PR #48: Implement IMAP sync engine & SQLite FTS5 search",
      }),
    );
    const batchBar = await screen.findByRole("region", { name: "批量操作栏" });
    await user.click(within(batchBar).getByRole("button", { name: "移至回收站" }));

    const trashToastTitle = await screen.findByText("已将 2 封邮件移至回收站");
    const toastCard = trashToastTitle.closest('[data-slot="toast"]');

    if (!(toastCard instanceof HTMLElement)) {
      throw new Error("Expected trash toast card element");
    }

    restoreSpy.mockClear();
    await user.click(within(toastCard).getByRole("button", { name: "撤销" }));

    await waitFor(() => {
      expect(restoreSpy).toHaveBeenCalledWith({
        messageIds: ["msg-otp-aliyun-01"],
        targetFolder: "archive",
      });
      expect(restoreSpy).toHaveBeenCalledWith({
        messageIds: ["msg-collab-github-02"],
        targetFolder: "inbox",
      });
    });

    // Verify archived message is back in Archive folder (and NOT back in Inbox)
    await user.click(within(nav).getByRole("button", { name: /^已归档/ }));
    expect(
      await within(listRegion).findByText("登录校验验证码 849216（5 分钟内有效）"),
    ).toBeInTheDocument();
    await user.click(within(nav).getByRole("button", { name: /^全部邮件/ }));
    expect(
      within(listRegion).queryByText("登录校验验证码 849216（5 分钟内有效）"),
    ).not.toBeInTheDocument();
  });

  it("only flips changed messages during mixed read/unread batch mark-read and restores accurately on Undo", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const markReadSpy = vi.spyOn(transport, "markMessageRead");
    renderWorkbench(transport);

    const listRegion = screen.getByRole("region", { name: "邮件列表" });
    await within(listRegion).findByText("登录校验验证码 849216（5 分钟内有效）");

    // Select one unread message (msg-otp-aliyun-01) and one already-read message (msg-promo-cloud-07)
    await user.click(
      within(listRegion).getByRole("checkbox", {
        name: "选择邮件：登录校验验证码 849216（5 分钟内有效）",
      }),
    );
    await user.click(
      within(listRegion).getByRole("checkbox", {
        name: "选择邮件：双十二云主机限时 1.5 折，新老同享续费礼包",
      }),
    );

    const batchBar = await screen.findByRole("region", { name: "批量操作栏" });
    markReadSpy.mockClear();
    await user.click(within(batchBar).getByRole("button", { name: "标为已读" }));

    await waitFor(() => {
      expect(markReadSpy).toHaveBeenCalledTimes(1);
    });
    expect(markReadSpy).toHaveBeenCalledWith({
      messageId: "msg-otp-aliyun-01",
      isRead: true,
    });
    expect(markReadSpy).not.toHaveBeenCalledWith(
      expect.objectContaining({ messageId: "msg-promo-cloud-07" }),
    );

    // Undo restores ONLY the originally-unread message back to unread
    const toastTitle = await screen.findByText("已将 1 封邮件标为已读");
    const toastCard = toastTitle.closest('[data-slot="toast"]');

    if (!(toastCard instanceof HTMLElement)) {
      throw new Error("Expected mark-read toast card element");
    }

    markReadSpy.mockClear();
    await user.click(within(toastCard).getByRole("button", { name: "撤销" }));

    await waitFor(() => {
      expect(markReadSpy).toHaveBeenCalledTimes(1);
    });
    expect(markReadSpy).toHaveBeenCalledWith({
      messageId: "msg-otp-aliyun-01",
      isRead: false,
    });
    expect(markReadSpy).not.toHaveBeenCalledWith(
      expect.objectContaining({ messageId: "msg-promo-cloud-07" }),
    );
  });
});
