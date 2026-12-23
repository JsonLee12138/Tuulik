import {
  type InfiniteData,
  useInfiniteQuery,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import type {
  BatchMessageMutationResult,
  ComposeDraft,
  DeleteComposeDraftInput,
  DeleteComposeDraftResult,
  DownloadMessageAttachmentInput,
  DownloadMessageAttachmentResult,
  ListMessagesInput,
  ListMessagesResult,
  MarkMessageReadInput,
  MarkMessageReadResult,
  MarkNotSpamInput,
  MessageDetail,
  MessageFolderRole,
  MessageSearchHit,
  ReportSpamInput,
  ResetMessageCacheInput,
  ResetMessageCacheResult,
  RestoreMessagesInput,
  SaveComposeDraftInput,
  SearchMessagesInput,
  SendMailInput,
  SendMailResult,
  SendQuickReplyInput,
  SendQuickReplyResult,
  SetMessageStarredInput,
  SetMessageStarredResult,
  TriggerAccountSyncInput,
  TriggerAccountSyncResult,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import { isMessageNotFoundError } from "@/lib/error";
import { formatUserFacingSyncError } from "@/lib/format";
import { i18n } from "@/lib/i18n";
import { isBoolean, isDataRecord, isNumber, isString } from "@/lib/utils";
import { formatQuickReplyError } from "@/lib/quick-reply-copy";
import { sanitizeCredentialError } from "./credentials";
import { tuulikQueryKeys } from "./workbench";

export const DEFAULT_MESSAGE_PAGE_SIZE = 40;

export type MessageListPageParam = string | null;

export type MessageListInfiniteData = InfiniteData<ListMessagesResult, MessageListPageParam>;

export function useInfiniteMessages(filters: Omit<ListMessagesInput, "offset" | "cursor"> = {}) {
  const transport = useTuulikTransport();
  const limit = filters.limit ?? DEFAULT_MESSAGE_PAGE_SIZE;
  const folderRole = filters.folderRole ?? "inbox";

  const normalizedFilters: Omit<ListMessagesInput, "offset" | "cursor"> = {
    accountId: filters.accountId,
    categoryId: filters.categoryId,
    folderRole,
    unreadOnly: filters.unreadOnly,
    limit,
    groupByThread: filters.groupByThread,
  };

  return useInfiniteQuery<
    ListMessagesResult,
    Error,
    MessageListInfiniteData,
    ReturnType<typeof tuulikQueryKeys.messageList>,
    MessageListPageParam
  >({
    queryKey: tuulikQueryKeys.messageList(normalizedFilters),
    initialPageParam: null,
    queryFn: ({ pageParam }) =>
      transport.listMessages({
        accountId: normalizedFilters.accountId,
        categoryId: normalizedFilters.categoryId,
        folderRole,
        unreadOnly: normalizedFilters.unreadOnly,
        limit,
        cursor: pageParam ?? undefined,
        groupByThread: normalizedFilters.groupByThread,
      }),
    getNextPageParam: (lastPage): MessageListPageParam | undefined => {
      if (!lastPage.hasMore || !lastPage.nextCursor) {
        return undefined;
      }

      return lastPage.nextCursor;
    },
    staleTime: 15_000,
  });
}

export function useMessageDetail(messageId: string | null) {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  const defaultRetry = queryClient.getDefaultOptions().queries?.retry;

  return useQuery<MessageDetail, Error>({
    queryKey: tuulikQueryKeys.messageDetail(messageId ?? ""),
    queryFn: () => {
      if (!messageId) {
        throw new Error(i18n.t("sync:queryErrors.missingMessageId"));
      }

      return transport.getMessageDetail({ messageId });
    },
    enabled: Boolean(messageId),
    retry: (failureCount, error) => {
      if (isMessageNotFoundError(error)) {
        return false;
      }

      if (isBoolean(defaultRetry)) {
        return defaultRetry;
      }

      if (isNumber(defaultRetry)) {
        return failureCount < defaultRetry;
      }

      return failureCount < 1;
    },
    staleTime: 30_000,
  });
}

export function useSearchMessages(params: SearchMessagesInput, enabled = true) {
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

const MARK_MESSAGE_READ_MUTATION_KEY = [...tuulikQueryKeys.messages(), "mark-read"] as const;

export function useMarkMessageRead() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  const applyReadStateForMessage = (messageId: string, isRead: boolean) => {
    const listPrefix = [...tuulikQueryKeys.messages(), "list"] as const;
    const searchPrefix = [...tuulikQueryKeys.messages(), "search"] as const;
    const detailKey = tuulikQueryKeys.messageDetail(messageId);

    const lists = queryClient.getQueriesData<MessageListInfiniteData>({
      queryKey: listPrefix,
    });

    for (const [queryKey, data] of lists) {
      if (!data) {
        continue;
      }

      queryClient.setQueryData<MessageListInfiniteData>(queryKey, {
        ...data,
        pages: data.pages.map((page) => ({
          ...page,
          items: page.items.map((item) => (item.id === messageId ? { ...item, isRead } : item)),
        })),
      });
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
        hits.map((hit) => (hit.id === messageId ? { ...hit, isRead } : hit)),
      );
    }
  };

  return useMutation<MarkMessageReadResult, Error, MarkMessageReadInput, MarkReadRollbackContext>({
    mutationKey: MARK_MESSAGE_READ_MUTATION_KEY,
    mutationFn: async (input) => {
      try {
        return await transport.markMessageRead(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(error, undefined, i18n.t("sync:queryErrors.markReadFailed")),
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
        const lists = queryClient.getQueriesData<MessageListInfiniteData>({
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
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.folderCountsAll() }),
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

  return useMutation<TriggerAccountSyncResult, Error, TriggerAccountSyncInput | undefined>({
    mutationFn: async (input) => {
      try {
        return await transport.triggerAccountSync(input);
      } catch (error) {
        throw new Error(formatUserFacingSyncError(error));
      }
    },
    onSuccess: async (data, variables) => {
      if (
        variables?.folderRole &&
        data.syncedAccounts === 0 &&
        (data.acceptedAccounts?.length ?? 0) > 0
      ) {
        return;
      }

      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.accounts() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.categories() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.folderCountsAll() }),
        queryClient.invalidateQueries({
          queryKey: tuulikQueryKeys.folderSyncStatesAll(),
        }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.messages() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.daemonStatus() }),
      ]);
    },
  });
}

export function useResetMessageCache() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<ResetMessageCacheResult, Error, ResetMessageCacheInput | undefined>({
    mutationFn: async (input) => {
      if (!transport.resetMessageCache) {
        throw new Error("resetMessageCache is unavailable in this transport");
      }

      try {
        return await transport.resetMessageCache(input);
      } catch (error) {
        throw new Error(formatUserFacingSyncError(error));
      }
    },
    onSuccess: async () => {
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.accounts() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.categories() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.folderCountsAll() }),
        queryClient.invalidateQueries({
          queryKey: tuulikQueryKeys.folderSyncStatesAll(),
        }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.messages() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.daemonStatus() }),
      ]);
    },
  });
}

interface PruneListCacheOptions {
  onlyWhen?: (queryKey: readonly unknown[]) => boolean;
  pruneSearch?: boolean;
  updateFolderRoleTo?: MessageFolderRole;
}

function pruneMessagesFromListCaches(
  queryClient: ReturnType<typeof useQueryClient>,
  appliedIds: string[],
  options: PruneListCacheOptions = {},
) {
  if (appliedIds.length === 0) {
    return;
  }

  const appliedSet = new Set(appliedIds);
  const listPrefix = [...tuulikQueryKeys.messages(), "list"] as const;
  const searchPrefix = [...tuulikQueryKeys.messages(), "search"] as const;

  const lists = queryClient.getQueriesData<MessageListInfiniteData>({
    queryKey: listPrefix,
  });

  for (const [queryKey, previous] of lists) {
    if (!previous) {
      continue;
    }

    const shouldPrune = options.onlyWhen ? options.onlyWhen(queryKey) : true;

    if (!shouldPrune) {
      if (options.updateFolderRoleTo) {
        const nextRole = options.updateFolderRoleTo;
        let changed = false;

        const nextPages = previous.pages.map((page) => {
          let pageChanged = false;

          const nextItems = page.items.map((item) => {
            if (appliedSet.has(item.id) && item.folderRole !== nextRole) {
              pageChanged = true;

              return { ...item, folderRole: nextRole };
            }

            return item;
          });

          if (pageChanged) {
            changed = true;
          }

          return pageChanged ? { ...page, items: nextItems } : page;
        });

        if (changed) {
          queryClient.setQueryData<MessageListInfiniteData>(queryKey, {
            ...previous,
            pages: nextPages,
          });
        }
      }

      continue;
    }

    let totalRemoved = 0;

    const filteredPages = previous.pages.map((page) => {
      const nextItems = page.items.filter((item) => !appliedSet.has(item.id));
      totalRemoved += page.items.length - nextItems.length;

      return { page, nextItems };
    });

    if (totalRemoved === 0) {
      continue;
    }

    queryClient.setQueryData<MessageListInfiniteData>(queryKey, {
      ...previous,
      pages: filteredPages.map(({ page, nextItems }) => ({
        ...page,
        items: nextItems,
        total: Math.max(0, page.total - totalRemoved),
      })),
    });
  }

  if (options.pruneSearch !== false) {
    queryClient.setQueriesData<MessageSearchHit[]>({ queryKey: searchPrefix }, (previous) => {
      if (!previous) {
        return previous;
      }

      const next = previous.filter((hit) => !appliedSet.has(hit.id));

      return next.length === previous.length ? previous : next;
    });
  }
}

function updateCachedDetailsFolderRole(
  queryClient: ReturnType<typeof useQueryClient>,
  appliedIds: string[],
  folderRole: MessageFolderRole,
) {
  for (const id of appliedIds) {
    const detailKey = tuulikQueryKeys.messageDetail(id);
    const detail = queryClient.getQueryData<MessageDetail>(detailKey);

    if (detail && detail.folderRole !== folderRole) {
      queryClient.setQueryData<MessageDetail>(detailKey, {
        ...detail,
        folderRole,
      });
    }
  }
}

interface StarRollbackContext {
  previousStarredById: Map<string, boolean>;
}

const SET_MESSAGE_STARRED_MUTATION_KEY = [...tuulikQueryKeys.messages(), "set-starred"] as const;

export function useSetMessageStarred() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  const applyStarState = (starredById: Map<string, boolean>) => {
    const listPrefix = [...tuulikQueryKeys.messages(), "list"] as const;

    const lists = queryClient.getQueriesData<MessageListInfiniteData>({
      queryKey: listPrefix,
    });

    for (const [queryKey, data] of lists) {
      if (!data) {
        continue;
      }

      queryClient.setQueryData<MessageListInfiniteData>(queryKey, {
        ...data,
        pages: data.pages.map((page) => ({
          ...page,
          items: page.items.map((item) => {
            const nextStar = starredById.get(item.id);

            return nextStar === undefined ? item : { ...item, isStarred: nextStar };
          }),
        })),
      });
    }

    for (const [messageId, isStarred] of starredById.entries()) {
      const detailKey = tuulikQueryKeys.messageDetail(messageId);
      const detail = queryClient.getQueryData<MessageDetail>(detailKey);

      if (detail) {
        queryClient.setQueryData<MessageDetail>(detailKey, {
          ...detail,
          isStarred,
        });
      }
    }
  };

  return useMutation<SetMessageStarredResult, Error, SetMessageStarredInput, StarRollbackContext>({
    mutationKey: SET_MESSAGE_STARRED_MUTATION_KEY,
    mutationFn: async (input) => {
      try {
        return await transport.setMessageStarred(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(error, undefined, i18n.t("sync:queryErrors.toggleStarFailed")),
        );
      }
    },
    onMutate: async (variables) => {
      const listPrefix = [...tuulikQueryKeys.messages(), "list"] as const;
      await Promise.all([
        queryClient.cancelQueries({ queryKey: listPrefix }),
        ...variables.messageIds.map((id) =>
          queryClient.cancelQueries({
            queryKey: tuulikQueryKeys.messageDetail(id),
            exact: true,
          }),
        ),
      ]);

      const previousStarredById = new Map<string, boolean>();

      const lists = queryClient.getQueriesData<MessageListInfiniteData>({
        queryKey: listPrefix,
      });

      for (const messageId of variables.messageIds) {
        const detail = queryClient.getQueryData<MessageDetail>(
          tuulikQueryKeys.messageDetail(messageId),
        );

        if (detail !== undefined) {
          previousStarredById.set(messageId, detail.isStarred);
          continue;
        }

        let foundInList: boolean | undefined;

        for (const [, data] of lists) {
          const match = data?.pages
            .flatMap((page) => page.items)
            .find((item) => item.id === messageId);

          if (match) {
            foundInList = match.isStarred;
            break;
          }
        }

        previousStarredById.set(messageId, foundInList ?? !variables.isStarred);
      }

      const nextMap = new Map<string, boolean>(
        variables.messageIds.map((id) => [id, variables.isStarred]),
      );

      applyStarState(nextMap);

      return { previousStarredById };
    },
    onError: (_error, _variables, context) => {
      if (context) {
        applyStarState(context.previousStarredById);
      }
    },
    onSettled: async (_data, _error, variables) => {
      if (queryClient.isMutating({ mutationKey: SET_MESSAGE_STARRED_MUTATION_KEY }) > 1) {
        return;
      }

      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.folderCountsAll() }),
        queryClient.invalidateQueries({
          queryKey: [...tuulikQueryKeys.messages(), "list"],
        }),
        ...variables.messageIds.map((id) =>
          queryClient.invalidateQueries({
            queryKey: tuulikQueryKeys.messageDetail(id),
          }),
        ),
      ]);
    },
  });
}

async function invalidateFolderMutationQueries(
  queryClient: ReturnType<typeof useQueryClient>,
  affectedIds: string[],
) {
  await Promise.all([
    ...affectedIds.map((id) =>
      queryClient.invalidateQueries({
        queryKey: tuulikQueryKeys.messageDetail(id),
        exact: true,
      }),
    ),
    queryClient.invalidateQueries({ queryKey: [...tuulikQueryKeys.messages(), "list"] }),
    queryClient.invalidateQueries({ queryKey: [...tuulikQueryKeys.messages(), "search"] }),
    queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.folderCountsAll() }),
    queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.accounts() }),
    queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.categories() }),
  ]);
}

export function useRestoreMessages() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<BatchMessageMutationResult, Error, RestoreMessagesInput>({
    mutationFn: async (input) => {
      try {
        return await transport.restoreMessages(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("sync:queryErrors.restoreMessagesFailed"),
          ),
        );
      }
    },
    onSuccess: async (result, variables) => {
      const failedIds = new Set(result.errors.map((err) => err.messageId));
      const appliedIds = variables.messageIds.filter((id) => !failedIds.has(id));
      const dest = variables.targetFolder ?? "inbox";
      pruneMessagesFromListCaches(queryClient, appliedIds, {
        pruneSearch: false,
        updateFolderRoleTo: dest,
        onlyWhen: (queryKey) => {
          const rawFilter = queryKey[3];

          const role =
            isDataRecord(rawFilter) && isString(rawFilter.folderRole)
              ? rawFilter.folderRole
              : "inbox";

          return role !== dest && role !== "starred" && role !== "all";
        },
      });
      updateCachedDetailsFolderRole(queryClient, appliedIds, dest);
      await invalidateFolderMutationQueries(queryClient, appliedIds);
    },
  });
}

export function useReportSpam() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<BatchMessageMutationResult, Error, ReportSpamInput>({
    mutationFn: async (input) => {
      try {
        return await transport.reportSpam(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(error, undefined, i18n.t("sync:queryErrors.reportSpamFailed")),
        );
      }
    },
    onSuccess: async (result, variables) => {
      const failedIds = new Set(result.errors.map((err) => err.messageId));
      const appliedIds = variables.messageIds.filter((id) => !failedIds.has(id));
      pruneMessagesFromListCaches(queryClient, appliedIds, {
        pruneSearch: true,
        updateFolderRoleTo: "spam",
        onlyWhen: (queryKey) => {
          const rawFilter = queryKey[3];

          const folderRole =
            isDataRecord(rawFilter) && isString(rawFilter.folderRole)
              ? rawFilter.folderRole
              : undefined;

          return folderRole !== "spam";
        },
      });
      updateCachedDetailsFolderRole(queryClient, appliedIds, "spam");
      await invalidateFolderMutationQueries(queryClient, appliedIds);
    },
  });
}

export function useMarkNotSpam() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<BatchMessageMutationResult, Error, MarkNotSpamInput>({
    mutationFn: async (input) => {
      try {
        return await transport.markNotSpam(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(error, undefined, i18n.t("sync:queryErrors.markNotSpamFailed")),
        );
      }
    },
    onSuccess: async (result, variables) => {
      const failedIds = new Set(result.errors.map((err) => err.messageId));
      const appliedIds = variables.messageIds.filter((id) => !failedIds.has(id));
      pruneMessagesFromListCaches(queryClient, appliedIds, {
        pruneSearch: false,
        updateFolderRoleTo: "inbox",
        onlyWhen: (queryKey) => {
          const rawFilter = queryKey[3];

          const folderRole =
            isDataRecord(rawFilter) && isString(rawFilter.folderRole)
              ? rawFilter.folderRole
              : undefined;

          return folderRole === "spam";
        },
      });
      updateCachedDetailsFolderRole(queryClient, appliedIds, "inbox");
      await invalidateFolderMutationQueries(queryClient, appliedIds);
    },
  });
}

export function useSendQuickReply() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<SendQuickReplyResult, Error, SendQuickReplyInput>({
    mutationFn: async (input) => {
      try {
        return await transport.sendQuickReply(input);
      } catch (error) {
        throw new Error(formatQuickReplyError(error, i18n.t("sync:queryErrors.quickReplyFailed")));
      }
    },
    onSuccess: async (result) => {
      if (result.status === "sent") {
        await Promise.all([
          queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.messages() }),
          queryClient.invalidateQueries({
            queryKey: tuulikQueryKeys.folderCountsAll(),
          }),
        ]);
      }
    },
  });
}

export function useComposeDrafts(enabled = true) {
  const transport = useTuulikTransport();

  return useQuery<ComposeDraft[]>({
    queryKey: tuulikQueryKeys.composeDrafts(),
    queryFn: async () => {
      if (!transport.listComposeDrafts) {
        return [];
      }

      return transport.listComposeDrafts();
    },
    enabled,
    staleTime: 10_000,
  });
}

export function useSaveComposeDraft() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<ComposeDraft, Error, SaveComposeDraftInput>({
    mutationFn: async (input) => {
      if (!transport.saveComposeDraft) {
        throw new Error("Compose draft storage is not supported by active transport");
      }

      return transport.saveComposeDraft(input);
    },
    onSuccess: async () => {
      await queryClient.invalidateQueries({
        queryKey: tuulikQueryKeys.composeDrafts(),
      });
    },
  });
}

export function useDeleteComposeDraft() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<DeleteComposeDraftResult, Error, DeleteComposeDraftInput>({
    mutationFn: async (input) => {
      if (!transport.deleteComposeDraft) {
        return { deleted: false };
      }

      return transport.deleteComposeDraft(input);
    },
    onSuccess: async () => {
      await queryClient.invalidateQueries({
        queryKey: tuulikQueryKeys.composeDrafts(),
      });
    },
  });
}

export function useSendMail() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<SendMailResult, Error, SendMailInput>({
    mutationFn: async (input) => {
      if (!transport.sendMail) {
        throw new Error("Compose send is not supported by active transport");
      }

      return transport.sendMail(input);
    },
    onSuccess: async () => {
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.composeDrafts() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.messages() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.folderCountsAll() }),
      ]);
    },
  });
}

export function useDownloadMessageAttachment() {
  const transport = useTuulikTransport();

  return useMutation<DownloadMessageAttachmentResult, Error, DownloadMessageAttachmentInput>({
    mutationFn: async (input) => {
      if (!transport.downloadMessageAttachment) {
        throw new Error("Attachment download is not supported by active transport");
      }

      return transport.downloadMessageAttachment(input);
    },
  });
}
