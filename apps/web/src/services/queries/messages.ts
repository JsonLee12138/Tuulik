import {
  type InfiniteData,
  useInfiniteQuery,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import type {
  ListMessagesInput,
  ListMessagesResult,
  MarkMessageReadInput,
  MarkMessageReadResult,
  MessageDetail,
  MessageSearchHit,
  SearchMessagesInput,
  TriggerAccountSyncInput,
  TriggerAccountSyncResult,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import { sanitizeCredentialError } from "./credentials";
import { tuulikQueryKeys } from "./workbench";

export const DEFAULT_MESSAGE_PAGE_SIZE = 10;

export function useInfiniteMessages(
  filters: Omit<ListMessagesInput, "offset"> = {},
) {
  const transport = useTuulikTransport();
  const limit = filters.limit ?? DEFAULT_MESSAGE_PAGE_SIZE;
  const normalizedFilters: Omit<ListMessagesInput, "offset"> = {
    accountId: filters.accountId,
    categoryId: filters.categoryId,
    unreadOnly: filters.unreadOnly,
    limit,
  };

  return useInfiniteQuery<
    ListMessagesResult,
    Error,
    InfiniteData<ListMessagesResult, number>,
    ReturnType<typeof tuulikQueryKeys.messageList>,
    number
  >({
    queryKey: tuulikQueryKeys.messageList(normalizedFilters),
    initialPageParam: 0,
    queryFn: ({ pageParam }) =>
      transport.listMessages({
        accountId: normalizedFilters.accountId,
        categoryId: normalizedFilters.categoryId,
        unreadOnly: normalizedFilters.unreadOnly,
        limit,
        offset: pageParam,
      }),
    getNextPageParam: (lastPage, allPages) => {
      if (!lastPage.hasMore) {
        return undefined;
      }
      const loadedCount = allPages.reduce((sum, page) => sum + page.items.length, 0);
      return loadedCount;
    },
    staleTime: 15_000,
  });
}

export function useMessageDetail(messageId: string | null) {
  const transport = useTuulikTransport();
  return useQuery<MessageDetail, Error>({
    queryKey: tuulikQueryKeys.messageDetail(messageId ?? ""),
    queryFn: () => {
      if (!messageId) {
        throw new Error("未指定邮件 ID");
      }
      return transport.getMessageDetail({ messageId });
    },
    enabled: Boolean(messageId),
    staleTime: 30_000,
  });
}

export function useSearchMessages(
  params: SearchMessagesInput,
  enabled = true,
) {
  const transport = useTuulikTransport();
  const trimmedQuery = params.query.trim();
  const normalizedParams: SearchMessagesInput = {
    query: trimmedQuery,
    accountId: params.accountId,
    categoryId: params.categoryId,
    limit: params.limit ?? 12,
  };

  return useQuery<MessageSearchHit[], Error>({
    queryKey: tuulikQueryKeys.messageSearch(normalizedParams),
    queryFn: () => transport.searchMessages(normalizedParams),
    enabled: enabled && trimmedQuery.length > 0,
    staleTime: 10_000,
  });
}

interface MarkReadRollbackContext {
  previousIsRead: boolean;
}

const MARK_MESSAGE_READ_MUTATION_KEY = [
  ...tuulikQueryKeys.messages(),
  "mark-read",
] as const;

export function useMarkMessageRead() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  const applyReadStateForMessage = (messageId: string, isRead: boolean) => {
    const listPrefix = [...tuulikQueryKeys.messages(), "list"] as const;
    const searchPrefix = [...tuulikQueryKeys.messages(), "search"] as const;
    const detailKey = tuulikQueryKeys.messageDetail(messageId);

    const lists = queryClient.getQueriesData<
      InfiniteData<ListMessagesResult, number>
    >({
      queryKey: listPrefix,
    });
    for (const [queryKey, data] of lists) {
      if (!data) {
        continue;
      }
      queryClient.setQueryData<InfiniteData<ListMessagesResult, number>>(
        queryKey,
        {
          ...data,
          pages: data.pages.map((page) => ({
            ...page,
            items: page.items.map((item) =>
              item.id === messageId ? { ...item, isRead } : item,
            ),
          })),
        },
      );
    }

    const detail = queryClient.getQueryData<MessageDetail>(detailKey);
    if (detail) {
      queryClient.setQueryData<MessageDetail>(detailKey, {
        ...detail,
        isRead,
      });
    }

    const searches = queryClient.getQueriesData<MessageSearchHit[]>({
      queryKey: searchPrefix,
    });
    for (const [queryKey, hits] of searches) {
      if (!hits) {
        continue;
      }
      queryClient.setQueryData<MessageSearchHit[]>(
        queryKey,
        hits.map((hit) =>
          hit.id === messageId ? { ...hit, isRead } : hit,
        ),
      );
    }
  };

  return useMutation<
    MarkMessageReadResult,
    Error,
    MarkMessageReadInput,
    MarkReadRollbackContext
  >({
    mutationKey: MARK_MESSAGE_READ_MUTATION_KEY,
    mutationFn: async (input) => {
      try {
        return await transport.markMessageRead(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(error, undefined, "更新已读状态失败，请稍后重试"),
        );
      }
    },
    onMutate: async (variables) => {
      const listPrefix = [...tuulikQueryKeys.messages(), "list"] as const;
      const searchPrefix = [...tuulikQueryKeys.messages(), "search"] as const;
      const detailKey = tuulikQueryKeys.messageDetail(variables.messageId);

      await Promise.all([
        queryClient.cancelQueries({ queryKey: listPrefix }),
        queryClient.cancelQueries({ queryKey: detailKey }),
        queryClient.cancelQueries({ queryKey: searchPrefix }),
      ]);

      let previousIsRead: boolean | undefined =
        queryClient.getQueryData<MessageDetail>(detailKey)?.isRead;

      if (previousIsRead === undefined) {
        const lists = queryClient.getQueriesData<
          InfiniteData<ListMessagesResult, number>
        >({
          queryKey: listPrefix,
        });
        for (const [, data] of lists) {
          const found = data?.pages
            .flatMap((page) => page.items)
            .find((item) => item.id === variables.messageId);
          if (found) {
            previousIsRead = found.isRead;
            break;
          }
        }
      }

      if (previousIsRead === undefined) {
        const searches = queryClient.getQueriesData<MessageSearchHit[]>({
          queryKey: searchPrefix,
        });
        for (const [, hits] of searches) {
          const found = hits?.find((hit) => hit.id === variables.messageId);
          if (found) {
            previousIsRead = found.isRead;
            break;
          }
        }
      }

      applyReadStateForMessage(variables.messageId, variables.isRead);

      return { previousIsRead: previousIsRead ?? !variables.isRead };
    },
    onError: (_error, variables, context) => {
      if (!context) {
        return;
      }
      // Targeted per-message rollback avoids clobbering concurrent mutations on other messages.
      applyReadStateForMessage(variables.messageId, context.previousIsRead);
    },
    onSettled: async (_data, _error, variables) => {
      // Only refetch when this is the last in-flight mark-read mutation to prevent stale race overwrites.
      if (queryClient.isMutating({ mutationKey: MARK_MESSAGE_READ_MUTATION_KEY }) > 1) {
        return;
      }
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.accounts() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.categories() }),
        queryClient.invalidateQueries({
          queryKey: [...tuulikQueryKeys.messages(), "list"],
        }),
        queryClient.invalidateQueries({
          queryKey: [...tuulikQueryKeys.messages(), "search"],
        }),
        queryClient.invalidateQueries({
          queryKey: tuulikQueryKeys.messageDetail(variables.messageId),
        }),
      ]);
    },
  });
}

export function useTriggerAccountSync() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<
    TriggerAccountSyncResult,
    Error,
    TriggerAccountSyncInput | undefined
  >({
    mutationFn: async (input) => {
      try {
        return await transport.triggerAccountSync(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(error, undefined, "同步邮件失败，请检查网络或守护进程状态"),
        );
      }
    },
    onSuccess: async () => {
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.accounts() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.categories() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.messages() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.daemonStatus() }),
      ]);
    },
  });
}
