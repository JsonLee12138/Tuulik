import { useState } from "react";
import { QueryClient } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import { SidebarProvider } from "@/components/ui/sidebar";
import {
  BrowserMockTransport,
  DEFAULT_MOCK_CATEGORIES,
  type ListMessagesInput,
  type ListMessagesResult,
  type MessageSummary,
} from "@/services/transport";
import { MessageListPane } from "./message-list-pane";
import { TuulikWorkbench } from "./tuulik-workbench";

const CATEGORIES_BY_ID = new Map(
  DEFAULT_MOCK_CATEGORIES.map((cat) => [cat.id, cat]),
);

function makeMessages(count: number, prefix = "msg"): MessageSummary[] {
  return Array.from({ length: count }, (_, idx) => {
    const id = `${prefix}-${String(idx).padStart(3, "0")}`;
    return {
      id,
      accountId: "acc-1",
      threadId: `thr-${id}`,
      fromName: `Sender ${idx}`,
      fromEmail: `sender${idx}@example.com`,
      subject: `Virtual Message ${idx}`,
      snippet: `Snippet for message ${idx}`,
      categoryId: "work",
      urgency: "digest",
      folderRole: "inbox",
      isRead: false,
      isStarred: false,
      hasAttachments: false,
      receivedAt: new Date(1_700_000_000_000 - idx * 60_000).toISOString(),
    };
  });
}

function createTestQueryClient() {
  return new QueryClient({
    defaultOptions: {
      queries: { retry: false, gcTime: 60_000 },
      mutations: { retry: false },
    },
  });
}

interface PaneHarnessProps {
  initialMessages: MessageSummary[];
  hasMore?: boolean;
  isFetchingNextPage?: boolean;
  nextPageError?: unknown;
  onLoadMore?: () => void;
}

function PaneHarness({
  initialMessages,
  hasMore = false,
  isFetchingNextPage = false,
  nextPageError = null,
  onLoadMore = vi.fn(),
}: PaneHarnessProps) {
  const [messages, setMessages] = useState(initialMessages);
  const [prependBatch, setPrependBatch] = useState(1);
  const [searchQuery, setSearchQuery] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(
    initialMessages[0]?.id ?? null,
  );
  const [unreadOnly, setUnreadOnly] = useState(false);

  const [queryClient] = useState(createTestQueryClient);
  const [transport] = useState(() => new BrowserMockTransport());

  return (
    <AppProviders
      queryClient={queryClient}
      transport={transport}
      defaultThemePreference="light"
    >
      <div>
        <button
          type="button"
          onClick={() => {
            const batch = prependBatch;
            setPrependBatch((b) => b + 1);
            setMessages((prev) => [...makeMessages(3, `new-b${batch}`), ...prev]);
          }}
        >
          prepend-3
        </button>
        <div style={{ height: 640 }}>
          <SidebarProvider>
            <MessageListPane
              messages={messages}
              totalCount={messages.length}
              hasMore={hasMore}
              isFetchingNextPage={isFetchingNextPage}
              nextPageError={nextPageError}
              selectedMessageId={selectedId}
              activeAccount={null}
              activeCategory={null}
              unreadOnly={unreadOnly}
              categoriesById={CATEGORIES_BY_ID}
              searchQuery={searchQuery}
              batchMode={false}
              selectedIds={new Set()}
              isLoading={false}
              isSyncing={false}
              error={null}
              syncError={null}
              onSearchChange={setSearchQuery}
              onToggleUnreadOnly={setUnreadOnly}
              onSelectMessage={(msg) => setSelectedId(msg.id)}
              onToggleMessageRead={vi.fn()}
              onLoadMore={onLoadMore}
              onSync={vi.fn()}
              onToggleBatchMode={vi.fn()}
              onToggleMessageSelection={vi.fn()}
              onToggleSelectAllVisible={vi.fn()}
              onClearFilters={vi.fn()}
              onRetry={vi.fn()}
              onOpenApprovals={vi.fn()}
              onOpenAddAccount={vi.fn()}
            />
          </SidebarProvider>
        </div>
      </div>
    </AppProviders>
  );
}

describe("Virtual Message List (@tanstack/react-virtual)", () => {
  it("renders only viewport + overscan DOM rows for a 500-item list", () => {
    const messages = makeMessages(500);
    render(<PaneHarness initialMessages={messages} />);

    const list = screen.getByRole("list", { name: "邮件会话列表" });
    const renderedRows = within(list).getAllByRole("listitem");
    expect(renderedRows.length).toBeGreaterThan(5);
    expect(renderedRows.length).toBeLessThan(30);
    expect(list.style.height).toBe(`${500 * 88}px`);
  });

  it("auto-fetches next page within last 6 rows and prevents infinite retry loop on nextPageError", async () => {
    const user = userEvent.setup();
    const allItems = makeMessages(50);
    const baseTransport = new BrowserMockTransport();
    let failSecondPage = true;
    const listSpy = vi
      .spyOn(baseTransport, "listMessages")
      .mockImplementation(async (input: ListMessagesInput = {}): Promise<ListMessagesResult> => {
        if (!input.cursor) {
          return {
            items: allItems.slice(0, 40),
            total: 50,
            hasMore: true,
            nextCursor: "v1:1700000000:page1",
          };
        }
        if (failSecondPage) {
          throw new Error("page 2 timeout");
        }
        return {
          items: allItems.slice(40, 50),
          total: 50,
          hasMore: false,
          nextCursor: null,
        };
      });

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={baseTransport}
        defaultThemePreference="light"
      >
        <TuulikWorkbench />
      </AppProviders>,
    );

    const list = await screen.findByRole("list", { name: "邮件会话列表" });
    expect(listSpy).toHaveBeenCalledTimes(1);

    // Scroll close to the bottom 6 rows of page 1 (item 36 at ~3168px)
    const scroller = screen.getByTestId("message-list-scroll");
    act(() => {
      Object.defineProperty(scroller, "scrollTop", {
        value: 2800,
        writable: true,
        configurable: true,
      });
      fireEvent.scroll(scroller);
    });

    // Auto-fetches page 2 once, fails, renders manual retry without infinite loop
    expect(await screen.findByRole("button", { name: "重试加载更多" })).toBeInTheDocument();
    expect(within(list).getAllByRole("listitem").length).toBeGreaterThan(0);

    await act(async () => {
      await new Promise((r) => setTimeout(r, 60));
    });
    expect(listSpy).toHaveBeenCalledTimes(2);

    // Manual retry succeeds and loads remaining 10 messages
    failSecondPage = false;
    await user.click(screen.getByRole("button", { name: "重试加载更多" }));
    await waitFor(() => {
      expect(screen.queryByRole("button", { name: "重试加载更多" })).not.toBeInTheDocument();
      expect(list.style.height).toBe(`${50 * 88}px`);
    });
    expect(listSpy).toHaveBeenCalledTimes(3);
  });

  it("scrolls and moves DOM focus across virtual window on ArrowDown/ArrowUp", async () => {
    const messages = makeMessages(100);
    render(<PaneHarness initialMessages={messages} />);

    const scroller = screen.getByTestId("message-list-scroll");
    Object.defineProperty(scroller, "clientHeight", {
      value: 640,
      configurable: true,
    });
    Object.defineProperty(scroller, "scrollHeight", {
      value: 100 * 88,
      configurable: true,
    });

    const list = screen.getByRole("list", { name: "邮件会话列表" });
    const firstBtn = within(list)
      .getAllByRole("listitem")[0]
      ?.querySelector<HTMLButtonElement>('button[data-message-id]');
    expect(firstBtn).toBeTruthy();
    firstBtn?.focus();

    // Walk down 16 rows (beyond initial 640px viewport of ~8 rows)
    for (let i = 0; i < 16; i += 1) {
      await act(async () => {
        fireEvent.keyDown(list, { key: "ArrowDown" });
      });
    }

    await waitFor(() => {
      const targetBtn = list.querySelector<HTMLButtonElement>(
        'button[data-message-id="msg-016"]',
      );
      expect(targetBtn).toBeInTheDocument();
      expect(document.activeElement).toBe(targetBtn);
    });
    expect(scroller.scrollTop).toBeGreaterThan(0);

    await act(async () => {
      fireEvent.keyDown(list, { key: "ArrowUp" });
    });
    await waitFor(() => {
      const prevBtn = list.querySelector<HTMLButtonElement>(
        'button[data-message-id="msg-015"]',
      );
      expect(prevBtn).toBeInTheDocument();
      expect(document.activeElement).toBe(prevBtn);
    });
  });

  it("preserves scroll anchor without jump when scrolled (> 32px), silently prepends <= 32px, and resets on filter change", async () => {
    const user = userEvent.setup();
    const messages = makeMessages(60);
    render(<PaneHarness initialMessages={messages} />);

    const scroller = screen.getByTestId("message-list-scroll");

    // 1. ScrollTop <= 32px: silent prepend, no floating pill
    act(() => {
      Object.defineProperty(scroller, "scrollTop", {
        value: 16,
        writable: true,
        configurable: true,
      });
      fireEvent.scroll(scroller);
    });
    await user.click(screen.getByRole("button", { name: "prepend-3" }));
    expect(screen.queryByRole("button", { name: /回到顶部/ })).not.toBeInTheDocument();
    expect(scroller.scrollTop).toBe(16);

    // 2. ScrollTop > 32px (e.g. 372px -> item index 4 at 352px, delta = 20px)
    act(() => {
      scroller.scrollTop = 372;
      fireEvent.scroll(scroller);
    });
    await user.click(screen.getByRole("button", { name: "prepend-3" }));

    // 3 items prepended (3 * 88 = 264px), anchor shifts down so scrollTop adjusts to 372 + 264 = 636
    expect(scroller.scrollTop).toBe(636);
    const pill = await screen.findByRole("button", { name: /新增 3 封 · 回到顶部/ });
    expect(pill).toBeInTheDocument();

    // Clicking pill jumps back to top
    await user.click(pill);
    expect(scroller.scrollTop).toBe(0);
    expect(screen.queryByRole("button", { name: /回到顶部/ })).not.toBeInTheDocument();

    // 3. Filter toggle resets scrollTop to 0
    act(() => {
      scroller.scrollTop = 440;
      fireEvent.scroll(scroller);
    });
    await user.click(screen.getByRole("button", { name: "仅未读" }));
    expect(scroller.scrollTop).toBe(0);
  });

  it("resets scrollTop to 0 when editing searchQuery and never displays new-top pill in search mode", async () => {
    const user = userEvent.setup();
    const messages = makeMessages(60);
    render(<PaneHarness initialMessages={messages} />);

    const searchInput = screen.getByRole("searchbox", { name: "搜索邮件列表" });
    await user.type(searchInput, "invoice");

    const scroller = screen.getByTestId("message-list-scroll");
    act(() => {
      Object.defineProperty(scroller, "scrollTop", {
        value: 360,
        writable: true,
        configurable: true,
      });
      fireEvent.scroll(scroller);
    });
    expect(scroller.scrollTop).toBe(360);

    // Editing search query resets scrollTop to 0 and prepending search hits does not show top-insert pill
    await user.type(searchInput, "{Backspace}");
    expect(scroller.scrollTop).toBe(0);

    act(() => {
      scroller.scrollTop = 360;
      fireEvent.scroll(scroller);
    });
    await user.click(screen.getByRole("button", { name: "prepend-3" }));
    expect(screen.queryByRole("button", { name: /回到顶部/ })).not.toBeInTheDocument();
  });
});
