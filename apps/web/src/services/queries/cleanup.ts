import {
  queryOptions,
  useMutation,
  useQueryClient,
} from "@tanstack/react-query";
import type {
  CleanupExecutionResult,
  CleanupPlan,
  ExecuteCleanupInput,
  MessageDetail,
  MessageSearchHit,
  PlanCleanupInput,
  RecordMessageBehaviorInput,
  RecordMessageBehaviorResult,
  ResolveApprovalBatchInput,
  ResolveApprovalBatchResult,
  TuulikTransport,
  UnsubscribeSenderInput,
  UnsubscribeSenderResult,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import { i18n } from "@/lib/i18n";
import { sanitizeCredentialError } from "./credentials";
import type { MessageListInfiniteData } from "./messages";
import { tuulikQueryKeys } from "./workbench";

export function cleanupPlanQueryOptions(
  transport: TuulikTransport,
  input: PlanCleanupInput,
  nonce: number,
) {
  return queryOptions<CleanupPlan, Error>({
    queryKey: [...tuulikQueryKeys.cleanupPlan(), nonce, input] as const,
    queryFn: async () => {
      try {
        return await transport.planCleanup(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("dialogs:queryErrors.cleanupPreviewFailed"),
          ),
        );
      }
    },
    staleTime: 0,
    gcTime: 0,
    retry: false,
    refetchOnWindowFocus: false,
    refetchOnReconnect: false,
  });
}

export function useExecuteCleanup() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<CleanupExecutionResult, Error, ExecuteCleanupInput>({
    mutationFn: async (input) => {
      try {
        return await transport.executeCleanup(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("dialogs:queryErrors.cleanupExecuteFailed"),
          ),
        );
      }
    },
    onSuccess: async (result, variables) => {
      const listPrefix = [...tuulikQueryKeys.messages(), "list"] as const;
      const searchPrefix = [...tuulikQueryKeys.messages(), "search"] as const;

      if (result.status !== "queuedForReview") {
        const failedIds = new Set(result.errors.map((err) => err.messageId));
        const appliedIds = variables.messageIds.filter(
          (id) => !failedIds.has(id),
        );
        const appliedSet = new Set(appliedIds);

        if (appliedSet.size > 0) {
          const isArchive = variables.action === "archive";

          const lists = queryClient.getQueriesData<MessageListInfiniteData>({
            queryKey: listPrefix,
          });
          for (const [queryKey, previous] of lists) {
            if (!previous) {
              continue;
            }
            const filters = queryKey[3] as { folderRole?: string } | undefined;
            const role = filters?.folderRole ?? "inbox";

            if (isArchive && (role === "starred" || role === "all")) {
              let changed = false;
              const nextPages = previous.pages.map((page) => {
                let pageChanged = false;
                const nextItems = page.items.map((item) => {
                  if (appliedSet.has(item.id) && item.folderRole !== "archive") {
                    pageChanged = true;
                    return { ...item, folderRole: "archive" as const };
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
              continue;
            }

            if (isArchive && role === "archive") {
              continue;
            }

            let totalRemoved = 0;
            const filteredPages = previous.pages.map((page) => {
              const nextItems = page.items.filter(
                (item) => !appliedSet.has(item.id),
              );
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

          if (!isArchive) {
            queryClient.setQueriesData<MessageSearchHit[]>(
              { queryKey: searchPrefix },
              (previous) => {
                if (!previous) {
                  return previous;
                }
                const next = previous.filter((hit) => !appliedSet.has(hit.id));
                return next.length === previous.length ? previous : next;
              },
            );

            for (const appliedId of appliedIds) {
              queryClient.removeQueries({
                queryKey: tuulikQueryKeys.messageDetail(appliedId),
                exact: true,
              });
            }
          } else {
            for (const appliedId of appliedIds) {
              const detailKey = tuulikQueryKeys.messageDetail(appliedId);
              const cachedDetail = queryClient.getQueryData<MessageDetail>(detailKey);
              if (cachedDetail && cachedDetail.folderRole !== "archive") {
                queryClient.setQueryData<MessageDetail>(detailKey, {
                  ...cachedDetail,
                  folderRole: "archive",
                });
              }
              await queryClient.invalidateQueries({
                queryKey: detailKey,
                exact: true,
              });
            }
          }
        }
      }

      await Promise.all([
        queryClient.invalidateQueries({ queryKey: listPrefix }),
        queryClient.invalidateQueries({ queryKey: searchPrefix }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.folderCountsAll() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.accounts() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.categories() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.pendingApprovals() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.daemonStatus() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.analysisStatsAll() }),
      ]);
    },
  });
}

export function useResolveApprovalBatch() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<ResolveApprovalBatchResult, Error, ResolveApprovalBatchInput>({
    mutationFn: async (input) => {
      try {
        return await transport.resolveApprovalBatch(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("dialogs:queryErrors.approvalsBatchFailed"),
          ),
        );
      }
    },
    onSuccess: async () => {
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.pendingApprovals() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.daemonStatus() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.messages() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.folderCountsAll() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.accounts() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.categories() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.rules() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.aiRoutingStatus() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.analysisStatsAll() }),
      ]);
    },
  });
}

export function useUnsubscribeSender() {
  const transport = useTuulikTransport();

  return useMutation<UnsubscribeSenderResult, Error, UnsubscribeSenderInput>({
    mutationFn: async (input) => {
      try {
        return await transport.unsubscribeSender(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("dialogs:queryErrors.unsubscribeFailed"),
          ),
        );
      }
    },
  });
}

export function useRecordMessageBehavior() {
  const transport = useTuulikTransport();

  return useMutation<RecordMessageBehaviorResult, Error, RecordMessageBehaviorInput>({
    mutationFn: async (input) => transport.recordMessageBehavior(input),
  });
}
