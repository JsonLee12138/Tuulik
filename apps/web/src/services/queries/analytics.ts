import {
  queryOptions,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import type {
  AnalysisStats,
  DistillationRunSummary,
  ListDistillationRunsResult,
  RollbackDistillationRunInput,
  RollbackDistillationRunResult,
  RunDistillationInput,
  TuulikTransport,
  UpdateUserProfilePromptInput,
  UpdateUserProfilePromptResult,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import { i18n } from "@/lib/i18n";
import { sanitizeCredentialError } from "./credentials";
import { tuulikQueryKeys } from "./workbench";

export function analysisStatsQueryOptions(
  transport: TuulikTransport,
  windowDays: number,
) {
  return queryOptions<AnalysisStats, Error>({
    queryKey: tuulikQueryKeys.analysisStats(windowDays),
    queryFn: async () => {
      try {
        return await transport.getAnalysisStats({ windowDays });
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("settings:queryErrors.analyticsStatsLoadFailed"),
          ),
        );
      }
    },
    staleTime: 15_000,
  });
}

export function useAnalysisStats(windowDays: number) {
  const transport = useTuulikTransport();
  return useQuery(analysisStatsQueryOptions(transport, windowDays));
}

export function distillationRunsQueryOptions(
  transport: TuulikTransport,
  limit: number | null = 20,
) {
  return queryOptions<ListDistillationRunsResult, Error>({
    queryKey: tuulikQueryKeys.distillationRuns(limit),
    queryFn: async () => {
      try {
        return await transport.listDistillationRuns({ limit });
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("settings:queryErrors.distillationRunsLoadFailed"),
          ),
        );
      }
    },
    staleTime: 15_000,
  });
}

export function useDistillationRuns(limit: number | null = 20) {
  const transport = useTuulikTransport();
  return useQuery(distillationRunsQueryOptions(transport, limit));
}

export function useRunDistillation() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<DistillationRunSummary, Error, RunDistillationInput>({
    mutationFn: async (input) => {
      try {
        return await transport.runDistillation(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("settings:queryErrors.distillationTriggerFailed"),
          ),
        );
      }
    },
    onSuccess: async () => {
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.distillationRunsAll() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.rules() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.pendingApprovals() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.daemonStatus() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.aiRoutingStatus() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.analysisStatsAll() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.aiConfig() }),
      ]);
    },
  });
}

export function useRollbackDistillationRun() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<
    RollbackDistillationRunResult,
    Error,
    RollbackDistillationRunInput
  >({
    mutationFn: async (input) => {
      try {
        return await transport.rollbackDistillationRun(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("settings:queryErrors.distillationRollbackFailed"),
          ),
        );
      }
    },
    onSuccess: async () => {
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.distillationRunsAll() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.rules() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.pendingApprovals() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.daemonStatus() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.aiRoutingStatus() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.analysisStatsAll() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.aiConfig() }),
      ]);
    },
  });
}


export function useUpdateUserProfilePrompt() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<
    UpdateUserProfilePromptResult,
    Error,
    UpdateUserProfilePromptInput
  >({
    mutationFn: async (input) => {
      try {
        return await transport.updateUserProfilePrompt(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("settings:queryErrors.userProfileUpdateFailed"),
          ),
        );
      }
    },
    onSuccess: async () => {
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.distillationRunsAll() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.aiConfig() }),
      ]);
    },
  });
}
