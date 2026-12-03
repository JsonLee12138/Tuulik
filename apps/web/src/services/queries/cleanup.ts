import {
  queryOptions,
  useMutation,
  useQueryClient,
} from "@tanstack/react-query";
import type {
  CleanupExecutionResult,
  CleanupPlan,
  ExecuteCleanupInput,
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
import { sanitizeCredentialError } from "./credentials";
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
          sanitizeCredentialError(error, undefined, "生成清理预览失败，请稍后重试"),
        );
      }
    },
    staleTime: 0,
    gcTime: 0,
    retry: false,
  });
}

export function usePlanCleanup() {
  const transport = useTuulikTransport();

  return useMutation<CleanupPlan, Error, PlanCleanupInput>({
    mutationFn: async (input) => {
      try {
        return await transport.planCleanup(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(error, undefined, "生成清理预览失败，请稍后重试"),
        );
      }
    },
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
          sanitizeCredentialError(error, undefined, "执行批量清理失败，请稍后重试"),
        );
      }
    },
    onSuccess: async () => {
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.messages() }),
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
          sanitizeCredentialError(error, undefined, "批量提交审批决定失败，请稍后重试"),
        );
      }
    },
    onSuccess: async () => {
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.pendingApprovals() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.daemonStatus() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.messages() }),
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
          sanitizeCredentialError(error, undefined, "退订请求执行失败，请稍后重试"),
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
