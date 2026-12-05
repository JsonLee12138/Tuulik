import type { ReactNode } from "react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import {
  BrowserMockTransport,
  type ListMessagesResult,
  type MessageSummary,
  type TuulikTransport,
} from "@/services/transport";
import { TransportProvider } from "@/services/transport/context";
import { useExecuteCleanup } from "./cleanup";
import {
  DEFAULT_MESSAGE_PAGE_SIZE,
  type MessageListInfiniteData,
  useInfiniteMessages,
  useMarkMessageRead,
  useMarkNotSpam,
  useReportSpam,
  useRestoreMessages,
  useSetMessageStarred,
} from "./messages";
import { tuulikQueryKeys } from "./workbench";

function createTestClient() {
  return new QueryClient({
    defaultOptions: {
      queries: { retry: false, gcTime: 60_000 },
      mutations: { retry: false },
    },
  });
}

function createWrapper(queryClient: QueryClient, transport: TuulikTransport) {
  return function Wrapper({ children }: { children: ReactNode }) {
    return (
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          {children}
        </TransportProvider>
      </QueryClientProvider>
    );
  };
}

function makeSummary(
  id: string,
  overrides: Partial<MessageSummary> = {},
): MessageSummary {
  return {
    id,
    accountId: "acc-1",
    threadId: `thr-${id}`,
    fromName: "Sender",
    fromEmail: "sender@example.com",
    subject: `Subject ${id}`,
    snippet: `Snippet ${id}`,
    categoryId: "work",
    urgency: "digest",
    folderRole: "inbox",
    isRead: false,
    isStarred: false,
    hasAttachments: false,
    receivedAt: "2026-12-04T08:00:00Z",
    ...overrides,
  };
}

function seedTwoPageCache(
  queryClient: QueryClient,
  folderRole: "inbox" | "starred" | "spam" | "trash" | "all",
  page1Items: MessageSummary[],
  page2Items: MessageSummary[],
  total: number,
) {
  const filters = {
    accountId: undefined,
    categoryId: undefined,
    folderRole,
    unreadOnly: undefined,
    limit: DEFAULT_MESSAGE_PAGE_SIZE,
  };
  const key = tuulikQueryKeys.messageList(filters);
  const data: MessageListInfiniteData = {
    pages: [
      {
        items: page1Items,
        total,
        hasMore: true,
        nextCursor: "v1:1700000100:bS0x",
      },
      {
        items: page2Items,
        total,
        hasMore: false,
        nextCursor: null,
      },
    ],
    pageParams: [null, "v1:1700000100:bS0x"],
  };
  queryClient.setQueryData<MessageListInfiniteData>(key, data);
  return key;
}

describe("Keyset cursor pagination and 13-site MessageListInfiniteData cache migrations", () => {
  it("uses keyset cursor pageParams in useInfiniteMessages and rejects invalid cursor/offset combinations", async () => {
    const transport = new BrowserMockTransport();
    const listSpy = vi.spyOn(transport, "listMessages");
    const queryClient = createTestClient();

    const { result } = renderHook(
      () => useInfiniteMessages({ folderRole: "inbox", limit: 5 }),
      { wrapper: createWrapper(queryClient, transport) },
    );

    await waitFor(() => expect(result.current.isSuccess).toBe(true));
    expect(result.current.data?.pageParams).toEqual([null]);
    expect(result.current.data?.pages[0]?.items).toHaveLength(5);
    expect(result.current.data?.pages[0]?.nextCursor).toMatch(/^v1:/);
    expect(result.current.hasNextPage).toBe(true);

    const firstCursor = result.current.data?.pages[0]?.nextCursor;

    await act(async () => {
      await result.current.fetchNextPage();
    });

    await waitFor(() => expect(result.current.data?.pages).toHaveLength(2));
    expect(result.current.data?.pageParams).toEqual([null, firstCursor]);
    expect(listSpy).toHaveBeenNthCalledWith(2, {
      accountId: undefined,
      categoryId: undefined,
      folderRole: "inbox",
      unreadOnly: undefined,
      limit: 5,
      cursor: firstCursor,
    });

    await expect(
      transport.listMessages({ cursor: firstCursor, offset: 5 }),
    ).rejects.toThrow("cannot specify both cursor and non-zero offset");
    await expect(
      transport.listMessages({ cursor: "v2:100:abc" }),
    ).rejects.toThrow("invalid message cursor");
  });

  it("optimistically updates and rolls back isRead across cursor-paginated pages", async () => {
    const transport = new BrowserMockTransport();
    let rejectRead!: (err: Error) => void;
    vi.spyOn(transport, "markMessageRead").mockImplementationOnce(
      () =>
        new Promise((_, reject) => {
          rejectRead = reject;
        }),
    );
    const queryClient = createTestClient();
    const inboxKey = seedTwoPageCache(
      queryClient,
      "inbox",
      [makeSummary("m-1", { isRead: false })],
      [makeSummary("m-2", { isRead: false })],
      2,
    );

    const { result } = renderHook(() => useMarkMessageRead(), {
      wrapper: createWrapper(queryClient, transport),
    });

    let settledPromise: Promise<unknown> | undefined;
    act(() => {
      settledPromise = result.current
        .mutateAsync({ messageId: "m-2", isRead: true })
        .catch(() => undefined);
    });

    await waitFor(() => {
      const optimistic = queryClient.getQueryData<MessageListInfiniteData>(inboxKey);
      expect(optimistic?.pages[1]?.items[0]?.isRead).toBe(true);
    });

    rejectRead(new Error("network down"));
    await settledPromise;

    await waitFor(() => {
      const rolledBack = queryClient.getQueryData<MessageListInfiniteData>(inboxKey);
      expect(rolledBack?.pages[1]?.items[0]?.isRead).toBe(false);
      expect(rolledBack?.pageParams).toEqual([null, "v1:1700000100:bS0x"]);
    });
  });

  it("optimistically updates and rolls back isStarred across cursor-paginated pages", async () => {
    const transport = new BrowserMockTransport();
    let rejectStar!: (err: Error) => void;
    vi.spyOn(transport, "setMessageStarred").mockImplementationOnce(
      () =>
        new Promise((_, reject) => {
          rejectStar = reject;
        }),
    );
    const queryClient = createTestClient();
    const inboxKey = seedTwoPageCache(
      queryClient,
      "inbox",
      [makeSummary("m-1", { isStarred: false })],
      [makeSummary("m-2", { isStarred: true })],
      2,
    );

    const { result } = renderHook(() => useSetMessageStarred(), {
      wrapper: createWrapper(queryClient, transport),
    });

    let settledPromise: Promise<unknown> | undefined;
    act(() => {
      settledPromise = result.current
        .mutateAsync({ messageIds: ["m-1"], isStarred: true })
        .catch(() => undefined);
    });

    await waitFor(() => {
      const optimistic = queryClient.getQueryData<MessageListInfiniteData>(inboxKey);
      expect(optimistic?.pages[0]?.items[0]?.isStarred).toBe(true);
    });

    rejectStar(new Error("star failed"));
    await settledPromise;

    await waitFor(() => {
      const rolledBack = queryClient.getQueryData<MessageListInfiniteData>(inboxKey);
      expect(rolledBack?.pages[0]?.items[0]?.isStarred).toBe(false);
      expect(rolledBack?.pageParams).toEqual([null, "v1:1700000100:bS0x"]);
    });
  });

  it("updates cursor caches for archive & trash via useExecuteCleanup and preserves cache on failure", async () => {
    const transport = new BrowserMockTransport();
    const execSpy = vi
      .spyOn(transport, "executeCleanup")
      .mockResolvedValueOnce({
        affectedCount: 1,
        status: "completed",
        queuedProposalId: null,
        scheduledWindow: null,
        auditId: "aud-1",
        errors: [],
      })
      .mockResolvedValueOnce({
        affectedCount: 1,
        status: "completed",
        queuedProposalId: null,
        scheduledWindow: null,
        auditId: "aud-2",
        errors: [],
      })
      .mockRejectedValueOnce(new Error("trash failed"));

    const queryClient = createTestClient();
    const inboxKey = seedTwoPageCache(
      queryClient,
      "inbox",
      [makeSummary("m-arch", { isStarred: true })],
      [makeSummary("m-trash")],
      2,
    );
    const starredKey = seedTwoPageCache(
      queryClient,
      "starred",
      [makeSummary("m-arch", { isStarred: true, folderRole: "inbox" })],
      [],
      1,
    );
    const allKey = seedTwoPageCache(
      queryClient,
      "all",
      [makeSummary("m-arch", { isStarred: true, folderRole: "inbox" })],
      [makeSummary("m-trash", { folderRole: "inbox" })],
      2,
    );

    const { result } = renderHook(() => useExecuteCleanup(), {
      wrapper: createWrapper(queryClient, transport),
    });

    await act(async () => {
      await result.current.mutateAsync({
        action: "archive",
        messageIds: ["m-arch"],
      });
    });

    const inboxAfterArch = queryClient.getQueryData<MessageListInfiniteData>(inboxKey);
    const starredAfterArch = queryClient.getQueryData<MessageListInfiniteData>(starredKey);
    const allAfterArch = queryClient.getQueryData<MessageListInfiniteData>(allKey);
    expect(inboxAfterArch?.pages[0]?.items).toHaveLength(0);
    expect(inboxAfterArch?.pages[0]?.total).toBe(1);
    expect(starredAfterArch?.pages[0]?.items[0]?.folderRole).toBe("archive");
    expect(starredAfterArch?.pageParams).toEqual([null, "v1:1700000100:bS0x"]);
    expect(allAfterArch?.pages[0]?.items[0]?.folderRole).toBe("archive");
    expect(allAfterArch?.pages[0]?.total).toBe(2);

    await act(async () => {
      await result.current.mutateAsync({
        action: "trash",
        messageIds: ["m-trash"],
      });
    });
    const inboxAfterTrash = queryClient.getQueryData<MessageListInfiniteData>(inboxKey);
    const allAfterTrash = queryClient.getQueryData<MessageListInfiniteData>(allKey);
    expect(inboxAfterTrash?.pages[1]?.items).toHaveLength(0);
    expect(inboxAfterTrash?.pages[1]?.total).toBe(0);
    expect(allAfterTrash?.pages[1]?.items).toHaveLength(0);
    expect(allAfterTrash?.pages[1]?.total).toBe(1);

    // Failed cleanup does not prune remaining items.
    const allFailKey = seedTwoPageCache(
      queryClient,
      "all",
      [makeSummary("m-keep")],
      [],
      1,
    );
    await expect(
      act(async () => {
        await result.current.mutateAsync({
          action: "trash",
          messageIds: ["m-keep"],
        });
      }),
    ).rejects.toThrow("trash failed");
    expect(execSpy).toHaveBeenCalledTimes(3);
    expect(
      queryClient.getQueryData<MessageListInfiniteData>(allFailKey)?.pages[0]?.items,
    ).toHaveLength(1);
  });

  it("updates cursor caches for restore, reportSpam, and markNotSpam and keeps caches intact on error", async () => {
    const transport = new BrowserMockTransport();
    vi.spyOn(transport, "restoreMessages")
      .mockResolvedValueOnce({
        status: "completed",
        affectedCount: 1,
        auditId: "aud-r1",
        errors: [],
      })
      .mockRejectedValueOnce(new Error("restore failed"));
    vi.spyOn(transport, "reportSpam")
      .mockResolvedValueOnce({
        status: "completed",
        affectedCount: 1,
        auditId: "aud-s1",
        errors: [],
      })
      .mockRejectedValueOnce(new Error("spam failed"));
    vi.spyOn(transport, "markNotSpam")
      .mockResolvedValueOnce({
        status: "completed",
        affectedCount: 1,
        auditId: "aud-ns1",
        errors: [],
      })
      .mockRejectedValueOnce(new Error("not-spam failed"));

    const queryClient = createTestClient();
    const trashKey = seedTwoPageCache(
      queryClient,
      "trash",
      [makeSummary("m-r1", { folderRole: "trash" })],
      [makeSummary("m-r2", { folderRole: "trash" })],
      2,
    );
    const inboxKey = seedTwoPageCache(
      queryClient,
      "inbox",
      [makeSummary("m-s1")],
      [makeSummary("m-s2")],
      2,
    );
    const spamKey = seedTwoPageCache(
      queryClient,
      "spam",
      [makeSummary("m-ns1", { folderRole: "spam" })],
      [makeSummary("m-ns2", { folderRole: "spam" })],
      2,
    );
    const allKey = seedTwoPageCache(
      queryClient,
      "all",
      [makeSummary("m-s1", { folderRole: "inbox" })],
      [makeSummary("m-unarch", { folderRole: "archive" })],
      2,
    );

    const wrapper = createWrapper(queryClient, transport);
    const restoreHook = renderHook(() => useRestoreMessages(), { wrapper });
    const spamHook = renderHook(() => useReportSpam(), { wrapper });
    const notSpamHook = renderHook(() => useMarkNotSpam(), { wrapper });

    await act(async () => {
      await restoreHook.result.current.mutateAsync({
        messageIds: ["m-r1"],
        targetFolder: "inbox",
      });
    });
    expect(
      queryClient.getQueryData<MessageListInfiniteData>(trashKey)?.pages[0]?.items,
    ).toHaveLength(0);
    await expect(
      act(async () => {
        await restoreHook.result.current.mutateAsync({
          messageIds: ["m-r2"],
          targetFolder: "inbox",
        });
      }),
    ).rejects.toThrow("restore failed");
    expect(
      queryClient.getQueryData<MessageListInfiniteData>(trashKey)?.pages[1]?.items,
    ).toHaveLength(1);

    await act(async () => {
      await spamHook.result.current.mutateAsync({ messageIds: ["m-s1"] });
    });
    expect(
      queryClient.getQueryData<MessageListInfiniteData>(inboxKey)?.pages[0]?.items,
    ).toHaveLength(0);
    // Gmail "All Mail" excludes spam: reportSpam must prune folderRole="all" cache immediately
    expect(
      queryClient.getQueryData<MessageListInfiniteData>(allKey)?.pages[0]?.items,
    ).toHaveLength(0);
    expect(
      queryClient.getQueryData<MessageListInfiniteData>(allKey)?.pages[0]?.total,
    ).toBe(1);
    await expect(
      act(async () => {
        await spamHook.result.current.mutateAsync({ messageIds: ["m-s2"] });
      }),
    ).rejects.toThrow("spam failed");
    expect(
      queryClient.getQueryData<MessageListInfiniteData>(inboxKey)?.pages[1]?.items,
    ).toHaveLength(1);

    await act(async () => {
      await notSpamHook.result.current.mutateAsync({ messageIds: ["m-ns1"] });
    });
    expect(
      queryClient.getQueryData<MessageListInfiniteData>(spamKey)?.pages[0]?.items,
    ).toHaveLength(0);
    await expect(
      act(async () => {
        await notSpamHook.result.current.mutateAsync({ messageIds: ["m-ns2"] });
      }),
    ).rejects.toThrow("not-spam failed");
    expect(
      queryClient.getQueryData<MessageListInfiniteData>(spamKey)?.pages[1]?.items,
    ).toHaveLength(1);
  });
});

// Compile-time guard verifying MessageListInfiniteData matches InfiniteData<ListMessagesResult, string | null>
type _AssertCursorType = MessageListInfiniteData extends {
  pages: ListMessagesResult[];
  pageParams: (string | null)[];
}
  ? true
  : never;
const _assertCursorType: _AssertCursorType = true;
void _assertCursorType;
