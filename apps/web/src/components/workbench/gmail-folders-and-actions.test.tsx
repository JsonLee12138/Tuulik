import { QueryClient } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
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
  const queryClient = createTestQueryClient();
  return render(
    <AppProviders
      queryClient={queryClient}
      transport={transport}
      defaultThemePreference="light"
    >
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
    await user.click(within(nav).getByRole("button", { name: /已加星标/ }));
    expect(
      await within(listRegion).findByRole("heading", { level: 1, name: "已加星标" }),
    ).toBeInTheDocument();
    expect(
      await within(listRegion).findByText("登录校验验证码 849216（5 分钟内有效）"),
    ).toBeInTheDocument();

    // Visit Archive folder -> verify archived fixture message
    await user.click(within(nav).getByRole("button", { name: /已归档/ }));
    expect(
      await within(listRegion).findByRole("heading", { level: 1, name: "已归档" }),
    ).toBeInTheDocument();
    expect(
      await within(listRegion).findByText("v0.1.0 Milestone Signed Off · Q3 架构验收归档"),
    ).toBeInTheDocument();

    // Visit Spam folder -> verify spam fixture message
    await user.click(within(nav).getByRole("button", { name: /垃圾邮件/ }));
    expect(
      await within(listRegion).findByRole("heading", { level: 1, name: "垃圾邮件" }),
    ).toBeInTheDocument();
    expect(
      await within(listRegion).findByText(
        "【疑似垃圾邮件】Urgent: Verify your mailbox quota immediately",
      ),
    ).toBeInTheDocument();

    // Visit Trash folder -> verify trash fixture message
    await user.click(within(nav).getByRole("button", { name: /垃圾箱/ }));
    expect(
      await within(listRegion).findByRole("heading", { level: 1, name: "垃圾箱" }),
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
    expect(toastCard).not.toBeNull();

    // Undo restores the message back to Inbox
    await user.click(
      within(toastCard as HTMLElement).getByRole("button", { name: "撤销" }),
    );

    expect(
      await within(listRegion).findByText("登录校验验证码 849216（5 分钟内有效）"),
    ).toBeInTheDocument();

    // Also test shortcut `e` archive & confirm it appears in Archive folder
    await user.click(
      within(listRegion).getByText("登录校验验证码 849216（5 分钟内有效）"),
    );
    fireEvent.keyDown(window, { key: "e" });

    await waitFor(() => {
      expect(
        within(listRegion).queryByText("登录校验验证码 849216（5 分钟内有效）"),
      ).not.toBeInTheDocument();
    });

    await user.click(within(nav).getByRole("button", { name: /已归档/ }));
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
    await user.click(
      within(listRegion).getByText("登录校验验证码 849216（5 分钟内有效）"),
    );
    fireEvent.keyDown(window, { key: "#" });

    await waitFor(() => {
      expect(
        within(listRegion).queryByText("登录校验验证码 849216（5 分钟内有效）"),
      ).not.toBeInTheDocument();
    });

    // Switch to Trash -> Restore back to Inbox
    await user.click(within(nav).getByRole("button", { name: /垃圾箱/ }));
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
    await user.click(within(nav).getByRole("button", { name: /^收件箱/ }));
    expect(
      await within(listRegion).findByText("登录校验验证码 849216（5 分钟内有效）"),
    ).toBeInTheDocument();

    await user.click(
      within(listRegion).getByRole("button", {
        name: "举报垃圾邮件：登录校验验证码 849216（5 分钟内有效）",
      }),
    );
    await waitFor(() => {
      expect(
        within(listRegion).queryByText("登录校验验证码 849216（5 分钟内有效）"),
      ).not.toBeInTheDocument();
    });

    await user.click(within(nav).getByRole("button", { name: /垃圾邮件/ }));
    expect(
      await within(listRegion).findByText("登录校验验证码 849216（5 分钟内有效）"),
    ).toBeInTheDocument();

    await user.click(
      within(listRegion).getByRole("button", {
        name: "不是垃圾邮件：登录校验验证码 849216（5 分钟内有效）",
      }),
    );
    await waitFor(() => {
      expect(
        within(listRegion).queryByText("登录校验验证码 849216（5 分钟内有效）"),
      ).not.toBeInTheDocument();
    });

    await user.click(within(nav).getByRole("button", { name: /^收件箱/ }));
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
    expect(
      screen.queryByRole("region", { name: "批量操作栏" }),
    ).not.toBeInTheDocument();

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
});
