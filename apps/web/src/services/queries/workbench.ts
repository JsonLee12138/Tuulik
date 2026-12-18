import {
  queryOptions,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { useTuulikTransport } from "@/services/transport/context";
import type {
  CategorySummary,
  CreateCategoryInput,
  DeleteCategoryInput,
  DeleteCategoryResult,
  ListMessagesInput,
  SearchMessagesInput,
  TuulikTransport,
  UpdateCategoryInput,
} from "@/services/transport";

export const tuulikQueryKeys = {
  all: ["tuulik"] as const,
  daemonStatus: () => [...tuulikQueryKeys.all, "daemon-status"] as const,
  accounts: () => [...tuulikQueryKeys.all, "accounts"] as const,
  categories: () => [...tuulikQueryKeys.all, "categories"] as const,
  folderCountsAll: () => [...tuulikQueryKeys.all, "folder-counts"] as const,
  folderCounts: (accountId?: string) =>
    [...tuulikQueryKeys.folderCountsAll(), accountId ?? "all"] as const,
  folderSyncStatesAll: () =>
    [...tuulikQueryKeys.all, "folder-sync-states"] as const,
  folderSyncStates: (accountId?: string) =>
    [...tuulikQueryKeys.folderSyncStatesAll(), accountId ?? "all"] as const,
  autostartStatus: () => [...tuulikQueryKeys.all, "autostart-status"] as const,
  cliInstallStatus: () => [...tuulikQueryKeys.all, "cli-install-status"] as const,
  updateSettings: () => [...tuulikQueryKeys.all, "update-settings"] as const,
  mcpIntegrations: () => [...tuulikQueryKeys.all, "mcp-integrations"] as const,
  pendingApprovals: () => [...tuulikQueryKeys.all, "pending-approvals"] as const,
  aiRoutingStatus: () => [...tuulikQueryKeys.all, "ai-routing-status"] as const,
  aiConfig: () => [...tuulikQueryKeys.all, "ai-config"] as const,
  layaRuntimeStatus: () => [...tuulikQueryKeys.all, "laya-runtime-status"] as const,
  localLlmRuntimeStatus: () =>
    [...tuulikQueryKeys.all, "local-llm-runtime-status"] as const,
  localAiTools: () => [...tuulikQueryKeys.all, "local-ai-tools"] as const,
  acpConfig: () => [...tuulikQueryKeys.all, "acp-config"] as const,
  rules: () => [...tuulikQueryKeys.all, "rules"] as const,
  notificationPolicy: () => [...tuulikQueryKeys.all, "notification-policy"] as const,
  approvalPolicy: () => [...tuulikQueryKeys.all, "approval-policy"] as const,
  auditLogsAll: () => [...tuulikQueryKeys.all, "audit-logs"] as const,
  auditLogs: (filters?: { actor?: string; action?: string; undoableOnly?: boolean; limit?: number }) =>
    [...tuulikQueryKeys.auditLogsAll(), filters ?? {}] as const,
  credentials: () => [...tuulikQueryKeys.all, "credentials"] as const,
  messages: () => [...tuulikQueryKeys.all, "messages"] as const,
  messageList: (filters: Omit<ListMessagesInput, "offset" | "cursor">) =>
    [...tuulikQueryKeys.messages(), "list", filters] as const,
  messageDetail: (messageId: string) =>
    [...tuulikQueryKeys.messages(), "detail", messageId] as const,
  messageSearch: (params: SearchMessagesInput) =>
    [...tuulikQueryKeys.messages(), "search", params] as const,
  providerDetection: (email: string, providerId?: string) => {
    const normalizedProvider = providerId?.trim().toLowerCase();
    return normalizedProvider
      ? ([...tuulikQueryKeys.all, "provider-detection", email.trim().toLowerCase(), normalizedProvider] as const)
      : ([...tuulikQueryKeys.all, "provider-detection", email.trim().toLowerCase()] as const);
  },
  analysisStatsAll: () => [...tuulikQueryKeys.all, "analysis-stats"] as const,
  analysisStats: (windowDays: number) =>
    [...tuulikQueryKeys.all, "analysis-stats", windowDays] as const,
  distillationRunsAll: () => [...tuulikQueryKeys.all, "distillation-runs"] as const,
  distillationRuns: (limit: number | null) =>
    [...tuulikQueryKeys.distillationRunsAll(), limit ?? "default"] as const,
  cleanupPlan: () => [...tuulikQueryKeys.all, "cleanup-plan"] as const,
  composeDrafts: () => [...tuulikQueryKeys.all, "compose-drafts"] as const,
  digestBatch: (batchId: string) =>
    [...tuulikQueryKeys.all, "digest-batch", batchId] as const,
};

export function daemonStatusQueryOptions(transport: TuulikTransport) {
  return queryOptions({
    queryKey: tuulikQueryKeys.daemonStatus(),
    queryFn: () => transport.getDaemonStatus(),
    staleTime: 15_000,
  });
}

export function accountsQueryOptions(transport: TuulikTransport) {
  return queryOptions({
    queryKey: tuulikQueryKeys.accounts(),
    queryFn: () => transport.listAccounts(),
    staleTime: 30_000,
  });
}

export function categoriesQueryOptions(transport: TuulikTransport) {
  return queryOptions({
    queryKey: tuulikQueryKeys.categories(),
    queryFn: () => transport.listCategories(),
    staleTime: 30_000,
  });
}

export function pendingApprovalsQueryOptions(transport: TuulikTransport) {
  return queryOptions({
    queryKey: tuulikQueryKeys.pendingApprovals(),
    queryFn: () => transport.listPendingApprovals(),
    staleTime: 15_000,
  });
}

export function aiRoutingStatusQueryOptions(transport: TuulikTransport) {
  return queryOptions({
    queryKey: tuulikQueryKeys.aiRoutingStatus(),
    queryFn: () => transport.getAiRoutingStatus(),
    staleTime: 30_000,
  });
}

export function folderCountsQueryOptions(
  transport: TuulikTransport,
  accountId?: string,
) {
  return queryOptions({
    queryKey: tuulikQueryKeys.folderCounts(accountId),
    queryFn: () =>
      transport.getFolderCounts(accountId ? { accountId } : {}),
    staleTime: 15_000,
  });
}

export function folderSyncStatesQueryOptions(
  transport: TuulikTransport,
  accountId?: string,
) {
  return queryOptions({
    queryKey: tuulikQueryKeys.folderSyncStates(accountId),
    queryFn: () =>
      transport.listFolderSyncStates(accountId ? { accountId } : {}),
    staleTime: 15_000,
  });
}

export function useDaemonStatus(options?: { enabled?: boolean }) {
  const transport = useTuulikTransport();
  return useQuery({
    ...daemonStatusQueryOptions(transport),
    enabled: options?.enabled ?? true,
  });
}

export function useAccounts() {
  const transport = useTuulikTransport();
  return useQuery(accountsQueryOptions(transport));
}

export function useCategories() {
  const transport = useTuulikTransport();
  return useQuery(categoriesQueryOptions(transport));
}

export function useCreateCategory() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<CategorySummary, Error, CreateCategoryInput>({
    mutationFn: (input) => transport.createCategory(input),
    onSuccess: async () => {
      await queryClient.invalidateQueries({
        queryKey: tuulikQueryKeys.categories(),
      });
    },
  });
}

export function useUpdateCategory() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<CategorySummary, Error, UpdateCategoryInput>({
    mutationFn: (input) => transport.updateCategory(input),
    onSuccess: async () => {
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.categories() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.messages() }),
      ]);
    },
  });
}

export function useDeleteCategory() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<DeleteCategoryResult, Error, DeleteCategoryInput>({
    mutationFn: (input) => transport.deleteCategory(input),
    onSuccess: async () => {
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.categories() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.messages() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.folderCountsAll() }),
      ]);
    },
  });
}

export function usePendingApprovals() {
  const transport = useTuulikTransport();
  return useQuery(pendingApprovalsQueryOptions(transport));
}

export function useAiRoutingStatus(options?: { enabled?: boolean }) {
  const transport = useTuulikTransport();
  return useQuery({
    ...aiRoutingStatusQueryOptions(transport),
    enabled: options?.enabled ?? true,
  });
}

export function useFolderCounts(accountId?: string) {
  const transport = useTuulikTransport();
  return useQuery(folderCountsQueryOptions(transport, accountId));
}

export function useFolderSyncStates(
  accountId?: string,
  options?: { enabled?: boolean },
) {
  const transport = useTuulikTransport();
  return useQuery({
    ...folderSyncStatesQueryOptions(transport, accountId),
    enabled: options?.enabled ?? true,
  });
}

export function useDigestBatchMessages(
  batchId: string | null,
  enabled = true,
) {
  const transport = useTuulikTransport();
  const normalizedBatchId = batchId?.trim() ?? "";
  return useQuery({
    queryKey: tuulikQueryKeys.digestBatch(normalizedBatchId),
    queryFn: () =>
      transport.listDigestBatchMessages({ batchId: normalizedBatchId }),
    enabled: enabled && normalizedBatchId.length > 0,
    staleTime: 30_000,
  });
}
