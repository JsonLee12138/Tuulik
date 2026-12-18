import { QueryClient } from "@tanstack/react-query";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vite-plus/test";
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

describe("MessageListRow two-static-button layout & secondary actions overlay", () => {
  it("keeps two static in-flow actions (mark-triage, toggle-read) and puts secondary actions in overlay", () => {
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
    expect(row!.children[0]).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Alice Lin/ })).toBeInTheDocument();

    const actionsContainer = screen.getByTestId("message-row-actions-container");
    const overlay = screen.getByTestId("message-row-actions-overlay");
    const backdrop = screen.getByTestId("message-row-actions-backdrop");

    const directActionButtons = Array.from(actionsContainer.children).filter(
      (el) => el.getAttribute("data-testid") !== "message-row-actions-overlay",
    );

    expect(directActionButtons).toHaveLength(2);
    expect(directActionButtons[0]?.getAttribute("data-row-action")).toBe("mark-triage");
    expect(directActionButtons[1]?.getAttribute("data-row-action")).toBe("toggle-read");

    expect(
      within(overlay).getByRole("button", {
        name: `取消星标：${SAMPLE_MESSAGE.subject}`,
      }),
    ).toBeInTheDocument();
    expect(
      within(overlay).getByRole("button", {
        name: `归档：${SAMPLE_MESSAGE.subject}`,
      }),
    ).toBeInTheDocument();
    expect(
      within(overlay).getByRole("button", {
        name: `移至回收站：${SAMPLE_MESSAGE.subject}`,
      }),
    ).toBeInTheDocument();
    expect(
      within(overlay).getByRole("button", {
        name: `举报垃圾信箱：${SAMPLE_MESSAGE.subject}`,
      }),
    ).toBeInTheDocument();

    expect(backdrop.parentElement).toBe(row);
    expect(overlay.contains(backdrop)).toBe(false);
    expect(actionsContainer.contains(backdrop)).toBe(false);
  });

  it("allows row click-through when selected", async () => {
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

    expect(screen.getByTestId("message-row-actions-backdrop")).toBeInTheDocument();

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

    expect(await screen.findByRole("radiogroup", { name: "选择目标分类" })).toBeInTheDocument();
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

    await user.click(screen.getByRole("button", { name: `归档：${SAMPLE_MESSAGE.subject}` }));
    expect(onArchiveMessages).toHaveBeenCalledWith([SAMPLE_MESSAGE.id]);
    expect(onSelectMessage).not.toHaveBeenCalled();

    await user.click(screen.getByRole("button", { name: `标为已读：${SAMPLE_MESSAGE.subject}` }));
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
