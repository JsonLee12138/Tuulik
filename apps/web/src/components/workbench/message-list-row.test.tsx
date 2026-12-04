import { QueryClient } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import {
  BrowserMockTransport,
  type CategorySummary,
  type MessageSummary,
} from "@/services/transport";
import { MessageListRow } from "./message-list-row";

function renderRow(ui: React.ReactElement) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, gcTime: 0 } },
  });
  return render(
    <AppProviders
      queryClient={queryClient}
      transport={new BrowserMockTransport()}
      defaultThemePreference="light"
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

describe("MessageListRow layout & frosted-glass hover overlay", () => {
  it("keeps left checkbox column and lets message content fill full right width without static action spacer", () => {
    const { container } = renderRow(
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
    );

    const row = container.querySelector("li");
    expect(row).not.toBeNull();
    // Direct children of <li>: checkbox wrapper, main message button (flex-1), and absolute overlay
    const checkboxWrapper = row!.children[0] as HTMLElement;
    const messageButton = screen.getByRole("button", {
      name: /Alice Lin/,
    });
    const overlay = screen.getByTestId("message-row-actions-overlay");

    expect(checkboxWrapper).toBeInTheDocument();
    expect(messageButton.className).toContain("flex-1");
    expect(messageButton.className).toContain("min-w-0");

    // Overlay is absolutely positioned, right-aligned, hidden with pointer-events-none when idle
    expect(overlay.className).toContain("absolute");
    expect(overlay.className).toContain("right-0");
    expect(overlay.className).toContain("pointer-events-none");
    expect(overlay.className).toContain("opacity-0");
    expect(overlay.className).toContain("group-hover:opacity-100");
    expect(overlay.className).toContain("group-focus-within:opacity-100");
    expect(overlay.className).toContain("has-[[data-popup-open]]:opacity-100");
    expect(overlay.className).toContain("has-[[aria-expanded='true']]:opacity-100");

    // Frosted-glass pill with backdrop blur and interactive pointer-events on hover/focus/open-popup
    const pill = screen.getByTestId("message-row-actions-pill");
    expect(pill.className).toContain("backdrop-blur-md");
    expect(pill.className).toContain("group-hover:pointer-events-auto");
    expect(pill.className).toContain("group-focus-within:pointer-events-auto");
    expect(pill.className).toContain("has-[[data-popup-open]]:pointer-events-auto");
    expect(pill.className).toContain("has-[[aria-expanded='true']]:pointer-events-auto");
  });

  it("keeps overlay visible & interactive via popup-open state when MarkTriagePopover portal is open", async () => {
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

    // Popover renders in a portal outside <li>, while trigger retains popup-open/aria-expanded inside pill
    expect(
      await screen.findByRole("radiogroup", { name: "选择目标分类" }),
    ).toBeInTheDocument();
    expect(
      triageTrigger.hasAttribute("data-popup-open") ||
        triageTrigger.getAttribute("aria-expanded") === "true",
    ).toBe(true);
    const pill = screen.getByTestId("message-row-actions-pill");
    expect(pill.contains(triageTrigger)).toBe(true);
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
});
