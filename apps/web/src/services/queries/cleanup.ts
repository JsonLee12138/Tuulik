import {
  queryOptions,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import type {
  ApprovalPolicy,
  CleanupExecutionResult,
  CleanupPlan,
  ExecuteCleanupInput,
  ListAuditLogsInput,
  MessageDetail,
  MessageSearchHit,
  PlanCleanupInput,
  RecordMessageBehaviorInput,
  RecordMessageBehaviorResult,
  ResolveApprovalBatchInput,
  ResolveApprovalBatchResult,
  SaveApprovalPolicyInput,
  TuulikTransport,
  UndoAuditActionInput,
  UndoAuditActionResult,
  UnsubscribeSenderInput,
  UnsubscribeSenderResult,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import { i18n } from "@/lib/i18n";
import { sanitizeCredentialError } from "./credentials";
import type { MessageListInfiniteData } from "./messages";
import { tuulikQueryKeys } from "./workbench";

const CJK_PATTERN = /[\u4e00-\u9fff]/;
const FORBIDDEN_CLEANUP_INTERNAL_PATTERN =
  /(?:ipc|tauri|rust|sqlite|rusqlite|sql|tokio|reqwest|hyper|imap|smtp|uidvalidity|\buid\b|coreerror|invalidinput|not_found|pending_batch_review|panic|stack|traceback|serde|\.rs:\d+)/i;
const FORBIDDEN_ZH_ENGLISH_PHRASE_PATTERN =
  /\b(?:failed|exception|invalid|required|cannot|unable|unexpected|backend|internal|error)\b/i;

function resolveTrustedCleanupFallback(fallback?: string): string {
  const generic = i18n.t("dialogs:queryErrors.cleanupPreviewFailed");
  if (!fallback) {
    return generic;
  }
  const trimmed = fallback.trim();
  if (
    trimmed.length === 0 ||
    FORBIDDEN_CLEANUP_INTERNAL_PATTERN.test(trimmed)
  ) {
    return generic;
  }
  const scrubbed = sanitizeCredentialError(trimmed, undefined, "");
  if (scrubbed.trim() !== trimmed || scrubbed.includes("[已脱敏]")) {
    return generic;
  }
  if (!i18n.language.startsWith("zh") && CJK_PATTERN.test(trimmed)) {
    return generic;
  }
  return trimmed;
}

/**
 * Formats cleanup preview, execution, and per-message errors into natural
 * localized copy (`zh-CN` / `en`) while redacting credentials and preventing
 * raw backend/English validation strings from leaking to end users.
 */
export function formatCleanupError(err: unknown, fallback?: string): string {
  const resolvedFallback = resolveTrustedCleanupFallback(fallback);
  const sanitized = sanitizeCredentialError(err, undefined, "").trim();
  if (sanitized.length === 0) {
    return resolvedFallback;
  }
  const normalized = sanitized
    .replace(
      /\b(?:client_secret|access_token|refresh_token|id_token|code_verifier|auth[_-]?code|api[_-]?key|password|passwd|secret|token)\s*(?:=|:)\s*\[已脱敏\]/gi,
      "[已脱敏]",
    )
    .toLowerCase();

  if (
    normalized.includes("categoryid is required") ||
    normalized.includes("category_id") ||
    normalized.includes("category is required") ||
    normalized.includes("missing category") ||
    sanitized.includes("未选择分类")
  ) {
    return i18n.t("dialogs:cleanupErrors.categoryRequired");
  }

  if (
    normalized.includes("empty target") ||
    normalized.includes("messageids is required") ||
    normalized.includes("messageids must not be empty") ||
    normalized.includes("message_ids") ||
    normalized.includes("no target") ||
    normalized.includes("no eligible") ||
    normalized.includes("invalid message id") ||
    normalized.includes("validate_message_id") ||
    sanitized.includes("清理目标为空")
  ) {
    return i18n.t("dialogs:cleanupErrors.emptyTarget");
  }

  if (
    normalized.includes("unreadonly and readonly") ||
    normalized.includes("不能同时筛选")
  ) {
    return i18n.t("dialogs:cleanupErrors.readFilterConflict");
  }

  if (
    normalized.includes("approval") ||
    normalized.includes("pending_batch_review") ||
    normalized.includes("os auth") ||
    normalized.includes("os_auth") ||
    normalized.includes("biometric") ||
    normalized.includes("already resolved") ||
    sanitized.includes("审批") ||
    sanitized.includes("鉴权")
  ) {
    return i18n.t("dialogs:cleanupErrors.approvalRequired");
  }

  if (
    normalized.includes("protected by cleanupguard") ||
    normalized.includes("is starred") ||
    normalized.includes("whitelisted") ||
    sanitized.includes("白名单") ||
    sanitized.includes("星标")
  ) {
    return i18n.t("dialogs:cleanupErrors.protectedByGuard");
  }

  if (
    normalized.includes("not found or already expunged") ||
    normalized.includes("already expunged") ||
    normalized.includes("not found") ||
    normalized.includes("not_found") ||
    sanitized.includes("已彻底删除")
  ) {
    return i18n.t("dialogs:cleanupErrors.messageNotFound");
  }

  if (
    normalized.includes("pending sync") ||
    normalized.includes("sync folder before moving") ||
    normalized.includes("sync lock") ||
    sanitized.includes("同步锁冲突")
  ) {
    return i18n.t("dialogs:cleanupErrors.remoteSyncPending");
  }

  if (
    normalized.includes("invalidinput") ||
    normalized.includes("invalid input") ||
    normalized.includes("invalid_input") ||
    normalized.includes("invalid parameter")
  ) {
    return i18n.t("dialogs:cleanupErrors.invalidInput");
  }

  if (
    /\b53[05]\b/.test(normalized) ||
    normalized.includes("auth") ||
    normalized.includes("unauthorized") ||
    normalized.includes("credential") ||
    normalized.includes("token") ||
    normalized.includes("password") ||
    normalized.includes("oauth") ||
    sanitized.includes("授权过期") ||
    sanitized.includes("认证失败")
  ) {
    return i18n.t("dialogs:cleanupErrors.authFailed");
  }

  if (
    normalized.includes("timeout") ||
    normalized.includes("timed out") ||
    normalized.includes("timedout") ||
    normalized.includes("network") ||
    normalized.includes("socket") ||
    normalized.includes("connect") ||
    normalized.includes("tls") ||
    normalized.includes("ssl") ||
    normalized.includes("eof") ||
    normalized.includes("dns") ||
    normalized.includes("proxy") ||
    sanitized.includes("超时") ||
    sanitized.includes("网络")
  ) {
    return i18n.t("dialogs:cleanupErrors.networkError");
  }

  if (
    normalized.includes("429") ||
    normalized.includes("rate") ||
    normalized.includes("throttl") ||
    normalized.includes("too many") ||
    normalized.includes("busy") ||
    normalized.includes("locked") ||
    sanitized.includes("繁忙")
  ) {
    return i18n.t("dialogs:cleanupErrors.serviceBusy");
  }

  if (
    sanitized.includes("[已脱敏]") ||
    FORBIDDEN_CLEANUP_INTERNAL_PATTERN.test(sanitized)
  ) {
    return resolvedFallback;
  }

  if (i18n.language.startsWith("zh")) {
    if (!CJK_PATTERN.test(sanitized) || FORBIDDEN_ZH_ENGLISH_PHRASE_PATTERN.test(sanitized)) {
      return resolvedFallback;
    }
    return sanitized;
  }
  return CJK_PATTERN.test(sanitized) ? resolvedFallback : sanitized;
}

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

export function approvalPolicyQueryOptions(transport: TuulikTransport) {
  return queryOptions({
    queryKey: tuulikQueryKeys.approvalPolicy(),
    queryFn: () => transport.getApprovalPolicy(),
    staleTime: 30_000,
  });
}

export function useApprovalPolicy() {
  const transport = useTuulikTransport();
  return useQuery(approvalPolicyQueryOptions(transport));
}

export function useSaveApprovalPolicy() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<ApprovalPolicy, Error, SaveApprovalPolicyInput>({
    mutationFn: async (input) => {
      try {
        return await transport.saveApprovalPolicy(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("settings:queryErrors.approvalPolicySaveFailed"),
          ),
        );
      }
    },
    onSuccess: async (updated) => {
      queryClient.setQueryData(tuulikQueryKeys.approvalPolicy(), updated);
      await queryClient.invalidateQueries({
        queryKey: tuulikQueryKeys.approvalPolicy(),
      });
    },
  });
}

export function auditLogsQueryOptions(
  transport: TuulikTransport,
  filters: ListAuditLogsInput = {},
) {
  return queryOptions({
    queryKey: tuulikQueryKeys.auditLogs(filters),
    queryFn: () => transport.listAuditLogs(filters),
    staleTime: 15_000,
  });
}

export function useAuditLogs(filters: ListAuditLogsInput = {}) {
  const transport = useTuulikTransport();
  return useQuery(auditLogsQueryOptions(transport, filters));
}

export function useUndoAuditAction() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<UndoAuditActionResult, Error, UndoAuditActionInput>({
    mutationFn: async (input) => {
      try {
        return await transport.undoAuditAction(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("settings:queryErrors.auditUndoFailed"),
          ),
        );
      }
    },
    onSuccess: async () => {
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.auditLogsAll() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.messages() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.folderCountsAll() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.categories() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.rules() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.daemonStatus() }),
      ]);
    },
  });
}
