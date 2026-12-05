import { QueryClient } from "@tanstack/react-query";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import type { SupportedLocale } from "@/lib/i18n";
import {
  BrowserMockTransport,
  type CategorySummary,
  type MessageSummary,
} from "@/services/transport";
import { MessageListRow } from "./message-list-row";

function renderRow(ui: React.ReactElement, defaultLanguage: SupportedLocale = "zh-CN") {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, gcTime: 0 } },
  });
  return render(
    <AppProviders
      queryClient={queryClient}
      transport={new BrowserMockTransport()}
      defaultThemePreference="light"
      defaultLanguage={defaultLanguage}
    >
      <ul>{ui}</ul>
    </AppProviders>,
  );
}

const SAMPLE_CATEGORY: CategorySummary = {
  id: "work",
  name: "核心工作",
  colorToken: "sky",
  defaultUrgency: "instant",
  unreadCount: 1,
  totalCount: 5,
};

const SAMPLE_MESSAGE: MessageSummary = {
  id: "msg-row-1",
  accountId: "acc-1",
  threadId: "thr-row-1",
  fromName: "Alice Lin",
  fromEmail: "alice@example.com",
  subject: "Q4 Architecture Review Notes & Follow-ups with a very long title",
  snippet: "Please review the attached notes before Friday afternoon.",
  categoryId: "work",
  urgency: "instant",
  folderRole: "inbox",
  isRead: false,
  isStarred: false,
  hasAttachments: true,
  receivedAt: new Date(Date.now() - 5 * 60_000).toISOString(),
};

describe("MessageListRow v1 two-static-button layout & borderless frosted-glass hover overlay", () => {
  it("keeps v1 two static in-flow actions (mark-triage, toggle-read) and renders borderless/shadowless right-full frosted-glass hover overlay", () => {
    const { container } = renderRow(
      <MessageListRow
        message={{ ...SAMPLE_MESSAGE, isStarred: true }}
        activeFolder="inbox"
        isSelected={false}
        isChecked={false}
        forceShowCheckbox={false}
        categoryMeta={SAMPLE_CATEGORY}
        categoryList={[SAMPLE_CATEGORY]}
        onSelectMessage={vi.fn()}
        onToggleMessageSelection={vi.fn()}
        onToggleMessageRead={vi.fn()}
        onToggleStar={vi.fn()}
        onArchiveMessages={vi.fn()}
        onTrashMessages={vi.fn()}
        onReportSpam={vi.fn()}
      />,
    );

    const row = container.querySelector("li");
    expect(row).not.toBeNull();
    const checkboxWrapper = row!.children[0] as HTMLElement;
    const messageButton = screen.getByRole("button", {
      name: /Alice Lin/,
    });
    const actionsContainer = screen.getByTestId("message-row-actions-container");
    const overlay = screen.getByTestId("message-row-actions-overlay");
    const backdrop = screen.getByTestId("message-row-actions-backdrop");

    expect(checkboxWrapper).toBeInTheDocument();
    expect(messageButton.className).toContain("flex-1");
    expect(messageButton.className).toContain("min-w-0");

    // Static in-flow core actions remain strictly the 2 v1 buttons even when starred
    const directActionButtons = Array.from(actionsContainer.children).filter(
      (el) => el.getAttribute("data-testid") !== "message-row-actions-overlay",
    );
    expect(directActionButtons).toHaveLength(2);
    expect(directActionButtons[0]?.getAttribute("data-row-action")).toBe("mark-triage");
    expect(directActionButtons[1]?.getAttribute("data-row-action")).toBe("toggle-read");
    expect(actionsContainer.className).toContain("z-10");
    expect(directActionButtons[0]?.className).toContain("z-10");
    expect(directActionButtons[1]?.className).toContain("z-10");

    // Secondary actions (including toggle-star, archive, report-spam, trash) sit inside right-full overlay
    const starBtn = within(overlay).getByRole("button", {
      name: `取消星标：${SAMPLE_MESSAGE.subject}`,
    });
    const archiveBtn = within(overlay).getByRole("button", {
      name: `归档：${SAMPLE_MESSAGE.subject}`,
    });
    const trashBtn = within(overlay).getByRole("button", {
      name: `移至回收站：${SAMPLE_MESSAGE.subject}`,
    });
    const spamBtn = within(overlay).getByRole("button", {
      name: `举报垃圾信箱：${SAMPLE_MESSAGE.subject}`,
    });
    expect(overlay.contains(starBtn)).toBe(true);
    expect(archiveBtn).toBeInTheDocument();
    expect(trashBtn).toBeInTheDocument();
    expect(spamBtn).toBeInTheDocument();

    // Overlay container remains pointer-events-none for click-through, and only buttons become pointer-events-auto
    expect(overlay.className).toContain("absolute");
    expect(overlay.className).toContain("right-full");
    expect(overlay.className).toContain("z-10");
    expect(overlay.className).toContain("pointer-events-none");
    expect(overlay.className).toContain("opacity-0");
    expect(overlay.className).toContain("group-hover:opacity-100");
    expect(overlay.className).toContain("group-focus-within:opacity-100");
    expect(overlay.className).toContain("focus-within:opacity-100");
    expect(overlay.className).not.toContain("group-hover:pointer-events-auto");
    expect(overlay.className).not.toContain("group-focus-within:pointer-events-auto");
    expect(overlay.className).not.toContain("focus-within:pointer-events-auto");
    expect(overlay.className).not.toContain("border");
    expect(overlay.className).not.toContain("rounded-md");
    expect(overlay.className).not.toContain("shadow-sm");
    expect(screen.queryByTestId("message-row-actions-pill")).not.toBeInTheDocument();

    for (const actionBtn of [starBtn, archiveBtn, spamBtn, trashBtn]) {
      expect(actionBtn.className).toContain("z-10");
      expect(actionBtn.className).toContain("pointer-events-none");
      expect(actionBtn.className).toContain("group-hover:pointer-events-auto");
      expect(actionBtn.className).toContain("group-focus-within:pointer-events-auto");
      expect(actionBtn.className).toContain("focus-within:pointer-events-auto");
    }

    // Full-height right-edge frosted-glass backdrop is a direct child of <li>, NOT nested in overlay
    expect(backdrop.parentElement).toBe(row);
    expect(overlay.contains(backdrop)).toBe(false);
    expect(actionsContainer.contains(backdrop)).toBe(false);
    expect(backdrop.className).toContain("pointer-events-none");
    expect(backdrop.className).toContain("absolute");
    expect(backdrop.className).toContain("inset-y-0");
    expect(backdrop.className).toContain("right-0");
    expect(backdrop.className).toContain("z-[5]");
    expect(backdrop.className).toContain("backdrop-blur-sm");
    expect(backdrop.className).toContain("opacity-0");
    expect(backdrop.className).toContain("group-hover:opacity-100");
    expect(backdrop.className).toContain("group-focus-within:opacity-100");
    expect(backdrop.className).toContain("bg-muted/85");
    expect(backdrop.className).not.toContain("bg-accent");
    expect(backdrop.className).toContain(
      "[-webkit-mask-image:linear-gradient(to_left,black_55%,transparent)]",
    );
    expect(backdrop.className).toContain(
      "[mask-image:linear-gradient(to_left,black_55%,transparent)]",
    );
    expect(backdrop.className).not.toContain("border");
    expect(backdrop.className).not.toContain("rounded-md");
    expect(backdrop.className).not.toContain("shadow-sm");
  });

  it("matches bg-accent on backdrop when selected and allows row click-through", async () => {
    const user = userEvent.setup();
    const onSelectMessage = vi.fn();

    renderRow(
      <MessageListRow
        message={SAMPLE_MESSAGE}
        activeFolder="inbox"
        isSelected={true}
        isChecked={false}
        forceShowCheckbox={false}
        categoryMeta={SAMPLE_CATEGORY}
        categoryList={[SAMPLE_CATEGORY]}
        onSelectMessage={onSelectMessage}
        onToggleMessageSelection={vi.fn()}
        onToggleMessageRead={vi.fn()}
      />,
    );

    const backdrop = screen.getByTestId("message-row-actions-backdrop");
    expect(backdrop.className).toContain("bg-accent");
    expect(backdrop.className).not.toContain("bg-muted/85");
    expect(backdrop.className).toContain("pointer-events-none");

    await user.click(screen.getByRole("button", { name: /Alice Lin/ }));
    expect(onSelectMessage).toHaveBeenCalledWith(SAMPLE_MESSAGE);
  });

  it("keeps MarkTriagePopover trigger directly accessible in static flow without hover", async () => {
    const user = userEvent.setup();
    renderRow(
      <MessageListRow
        message={SAMPLE_MESSAGE}
        activeFolder="inbox"
        isSelected={false}
        isChecked={false}
        forceShowCheckbox={false}
        categoryMeta={SAMPLE_CATEGORY}
        categoryList={[SAMPLE_CATEGORY]}
        onSelectMessage={vi.fn()}
        onToggleMessageSelection={vi.fn()}
        onToggleMessageRead={vi.fn()}
      />,
    );

    const triageTrigger = screen.getByRole("button", {
      name: `调整分类 / 提醒方式：${SAMPLE_MESSAGE.subject}`,
    });
    await user.click(triageTrigger);

    expect(
      await screen.findByRole("radiogroup", { name: "选择目标分类" }),
    ).toBeInTheDocument();
    expect(
      triageTrigger.hasAttribute("data-popup-open") ||
        triageTrigger.getAttribute("aria-expanded") === "true",
    ).toBe(true);
    const actionsContainer = screen.getByTestId("message-row-actions-container");
    expect(actionsContainer.contains(triageTrigger)).toBe(true);
  });

  it("triggers quick action buttons via hover/focus-within without triggering row selection", async () => {
    const user = userEvent.setup();
    const onSelectMessage = vi.fn();
    const onArchiveMessages = vi.fn();
    const onToggleStar = vi.fn();
    const onToggleMessageRead = vi.fn();

    renderRow(
      <MessageListRow
        message={SAMPLE_MESSAGE}
        activeFolder="inbox"
        isSelected={false}
        isChecked={false}
        forceShowCheckbox={false}
        categoryMeta={SAMPLE_CATEGORY}
        categoryList={[SAMPLE_CATEGORY]}
        onSelectMessage={onSelectMessage}
        onToggleMessageSelection={vi.fn()}
        onToggleMessageRead={onToggleMessageRead}
        onToggleStar={onToggleStar}
        onArchiveMessages={onArchiveMessages}
      />,
    );

    const row = screen.getByRole("listitem");
    await user.hover(row);

    const starBtn = screen.getByRole("button", {
      name: `加星标：${SAMPLE_MESSAGE.subject}`,
    });
    starBtn.focus();
    expect(document.activeElement).toBe(starBtn);

    await user.click(starBtn);
    expect(onToggleStar).toHaveBeenCalledWith([SAMPLE_MESSAGE.id], true);
    expect(onSelectMessage).not.toHaveBeenCalled();

    await user.click(
      screen.getByRole("button", { name: `归档：${SAMPLE_MESSAGE.subject}` }),
    );
    expect(onArchiveMessages).toHaveBeenCalledWith([SAMPLE_MESSAGE.id]);
    expect(onSelectMessage).not.toHaveBeenCalled();

    await user.click(
      screen.getByRole("button", { name: `标为已读：${SAMPLE_MESSAGE.subject}` }),
    );
    expect(onToggleMessageRead).toHaveBeenCalledWith(SAMPLE_MESSAGE.id, true);
    expect(onSelectMessage).not.toHaveBeenCalled();
  });

  it("renders English action labels when app locale is en", async () => {
    renderRow(
      <MessageListRow
        message={SAMPLE_MESSAGE}
        activeFolder="inbox"
        isSelected={false}
        isChecked={false}
        forceShowCheckbox={false}
        categoryMeta={SAMPLE_CATEGORY}
        categoryList={[SAMPLE_CATEGORY]}
        onSelectMessage={vi.fn()}
        onToggleMessageSelection={vi.fn()}
        onToggleMessageRead={vi.fn()}
        onToggleStar={vi.fn()}
        onArchiveMessages={vi.fn()}
        onTrashMessages={vi.fn()}
        onReportSpam={vi.fn()}
      />,
      "en",
    );

    expect(
      await screen.findByRole("button", { name: `Mark as read: ${SAMPLE_MESSAGE.subject}` }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: `Move to Trash: ${SAMPLE_MESSAGE.subject}` }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: `Report spam: ${SAMPLE_MESSAGE.subject}` }),
    ).toBeInTheDocument();
    expect(screen.getByText("Work & Priority")).toBeInTheDocument();
  });

  it("localizes built-in category names for zh-CN and en and preserves custom category fallback", async () => {
    const customCategory: CategorySummary = {
      id: "custom-vip",
      name: "VIP Clients",
      colorToken: "violet",
      defaultUrgency: "instant",
      unreadCount: 0,
      totalCount: 2,
    };

    const { unmount } = renderRow(
      <>
        <MessageListRow
          message={SAMPLE_MESSAGE}
          activeFolder="inbox"
          isSelected={false}
          isChecked={false}
          forceShowCheckbox={false}
          categoryMeta={SAMPLE_CATEGORY}
          categoryList={[SAMPLE_CATEGORY, customCategory]}
          onSelectMessage={vi.fn()}
          onToggleMessageSelection={vi.fn()}
          onToggleMessageRead={vi.fn()}
        />
        <MessageListRow
          message={{ ...SAMPLE_MESSAGE, id: "msg-row-2", categoryId: "finance" }}
          activeFolder="inbox"
          isSelected={false}
          isChecked={false}
          forceShowCheckbox={false}
          categoryMeta={undefined}
          categoryList={[SAMPLE_CATEGORY]}
          onSelectMessage={vi.fn()}
          onToggleMessageSelection={vi.fn()}
          onToggleMessageRead={vi.fn()}
        />
        <MessageListRow
          message={{ ...SAMPLE_MESSAGE, id: "msg-row-3", categoryId: "custom-vip" }}
          activeFolder="inbox"
          isSelected={false}
          isChecked={false}
          forceShowCheckbox={false}
          categoryMeta={customCategory}
          categoryList={[SAMPLE_CATEGORY, customCategory]}
          onSelectMessage={vi.fn()}
          onToggleMessageSelection={vi.fn()}
          onToggleMessageRead={vi.fn()}
        />
      </>,
      "zh-CN",
    );

    expect(screen.getByText("核心工作往来")).toBeInTheDocument();
    expect(screen.getByText("账单与云资源")).toBeInTheDocument();
    expect(screen.getByText("VIP Clients")).toBeInTheDocument();

    unmount();

    renderRow(
      <>
        <MessageListRow
          message={{ ...SAMPLE_MESSAGE, id: "msg-row-en-1", categoryId: "finance" }}
          activeFolder="inbox"
          isSelected={false}
          isChecked={false}
          forceShowCheckbox={false}
          categoryMeta={undefined}
          categoryList={[SAMPLE_CATEGORY]}
          onSelectMessage={vi.fn()}
          onToggleMessageSelection={vi.fn()}
          onToggleMessageRead={vi.fn()}
        />
        <MessageListRow
          message={{ ...SAMPLE_MESSAGE, id: "msg-row-en-2", categoryId: "custom-vip" }}
          activeFolder="inbox"
          isSelected={false}
          isChecked={false}
          forceShowCheckbox={false}
          categoryMeta={customCategory}
          categoryList={[SAMPLE_CATEGORY, customCategory]}
          onSelectMessage={vi.fn()}
          onToggleMessageSelection={vi.fn()}
          onToggleMessageRead={vi.fn()}
        />
      </>,
      "en",
    );

    expect(await screen.findByText("Finance & Billing")).toBeInTheDocument();
    expect(screen.getByText("VIP Clients")).toBeInTheDocument();
  });
});
