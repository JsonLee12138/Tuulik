import {
  queryOptions,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import type {
  AiEngineConfig,
  AiProbeResult,
  DeleteRuleInput,
  DeleteRuleResult,
  MarkMessageTriageInput,
  NotificationPolicy,
  ProbeAiSlotInput,
  SaveAiConfigInput,
  SaveNotificationPolicyInput,
  TriageMarkResult,
  TuulikTransport,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import { i18n } from "@/lib/i18n";
import { sanitizeCredentialError } from "./credentials";
import { tuulikQueryKeys } from "./workbench";

export function aiConfigQueryOptions(transport: TuulikTransport) {
  return queryOptions({
    queryKey: tuulikQueryKeys.aiConfig(),
    queryFn: () => transport.getAiConfig(),
    staleTime: 30_000,
  });
}

export function rulesQueryOptions(transport: TuulikTransport) {
  return queryOptions({
    queryKey: tuulikQueryKeys.rules(),
    queryFn: () => transport.listRules(),
    staleTime: 15_000,
  });
}

export function notificationPolicyQueryOptions(transport: TuulikTransport) {
  return queryOptions({
    queryKey: tuulikQueryKeys.notificationPolicy(),
    queryFn: () => transport.getNotificationPolicy(),
    staleTime: 30_000,
  });
}

export function useAiConfig() {
  const transport = useTuulikTransport();
  return useQuery(aiConfigQueryOptions(transport));
}

export function useSaveAiConfig() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<AiEngineConfig, Error, SaveAiConfigInput>({
    mutationFn: async (input) => {
      try {
        return await transport.saveAiConfig(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("settings:queryErrors.aiConfigSaveFailed"),
          ),
        );
      }
    },
    onSuccess: async (saved) => {
      queryClient.setQueryData(tuulikQueryKeys.aiConfig(), saved);
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.aiConfig() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.aiRoutingStatus() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.notificationPolicy() }),
      ]);
    },
  });
}

export function useProbeAiSlot() {
  const transport = useTuulikTransport();

  return useMutation<AiProbeResult, Error, ProbeAiSlotInput>({
    mutationFn: async (input) => {
      try {
        return await transport.probeAiSlot(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("settings:queryErrors.aiSlotTestFailed"),
          ),
        );
      }
    },
  });
}

export function useRules() {
  const transport = useTuulikTransport();
  return useQuery(rulesQueryOptions(transport));
}

export function useDeleteRule() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<DeleteRuleResult, Error, DeleteRuleInput>({
    mutationFn: async (input) => {
      try {
        return await transport.deleteRule(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("settings:queryErrors.ruleRevokeFailed"),
          ),
        );
      }
    },
    onSuccess: async () => {
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.rules() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.aiRoutingStatus() }),
      ]);
    },
  });
}

export function useNotificationPolicy() {
  const transport = useTuulikTransport();
  return useQuery(notificationPolicyQueryOptions(transport));
}

export function useSaveNotificationPolicy() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<NotificationPolicy, Error, SaveNotificationPolicyInput>({
    mutationFn: async (input) => {
      try {
        return await transport.saveNotificationPolicy(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("settings:queryErrors.notificationPolicySaveFailed"),
          ),
        );
      }
    },
    onSuccess: async (saved) => {
      queryClient.setQueryData(tuulikQueryKeys.notificationPolicy(), saved);
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.notificationPolicy() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.aiConfig() }),
      ]);
    },
  });
}

export function useMarkMessageTriage() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<TriageMarkResult, Error, MarkMessageTriageInput>({
    mutationFn: async (input) => {
      try {
        return await transport.markMessageTriage(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("settings:queryErrors.triageAdjustFailed"),
          ),
        );
      }
    },
    onSuccess: async (_result, variables) => {
      await Promise.all([
        queryClient.invalidateQueries({
          queryKey: [...tuulikQueryKeys.messages(), "list"],
        }),
        queryClient.invalidateQueries({
          queryKey: [...tuulikQueryKeys.messages(), "search"],
        }),
        queryClient.invalidateQueries({
          queryKey: tuulikQueryKeys.messageDetail(variables.messageId),
        }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.categories() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.accounts() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.rules() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.aiRoutingStatus() }),
      ]);
    },
  });
}
