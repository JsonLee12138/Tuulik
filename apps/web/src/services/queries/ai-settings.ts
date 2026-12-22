import { queryOptions, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type {
  AcpConfig,
  AiEngineConfig,
  AiProbeResult,
  AuthenticateAcpInput,
  AuthenticateAcpResult,
  DeleteRuleInput,
  DeleteRuleResult,
  LaunchAiCliLoginInput,
  LaunchAiCliLoginResult,
  ListAcpModelsInput,
  ListAiModelsInput,
  ListAiModelsResult,
  MarkMessageTriageInput,
  NotificationPolicy,
  ProbeAcpConnectionInput,
  ProbeAcpConnectionResult,
  ProbeAiSlotInput,
  SaveAcpConfigInput,
  SaveAiConfigInput,
  SaveNotificationPolicyInput,
  SendAcpTestEventInput,
  SendAcpTestEventResult,
  TriageMarkResult,
  TuulikTransport,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import { i18n } from "@/lib/i18n";
import { sanitizeCredentialError } from "./credentials";
import { tuulikQueryKeys } from "./workbench";

function aiConfigQueryOptions(transport: TuulikTransport) {
  return queryOptions({
    queryKey: tuulikQueryKeys.aiConfig(),
    queryFn: () => transport.getAiConfig(),
    staleTime: 30_000,
  });
}

function rulesQueryOptions(transport: TuulikTransport) {
  return queryOptions({
    queryKey: tuulikQueryKeys.rules(),
    queryFn: () => transport.listRules(),
    staleTime: 15_000,
  });
}

function notificationPolicyQueryOptions(transport: TuulikTransport) {
  return queryOptions({
    queryKey: tuulikQueryKeys.notificationPolicy(),
    queryFn: () => transport.getNotificationPolicy(),
    staleTime: 30_000,
  });
}

function acpConfigQueryOptions(transport: TuulikTransport) {
  return queryOptions({
    queryKey: tuulikQueryKeys.acpConfig(),
    queryFn: () => transport.getAcpConfig(),
    staleTime: 30_000,
  });
}

function localAiToolsQueryOptions(transport: TuulikTransport) {
  return queryOptions({
    queryKey: tuulikQueryKeys.localAiTools(),
    queryFn: async () => {
      if (!transport.detectLocalAiTools) {
        return { cliTools: [], acpAgents: [] };
      }

      return await transport.detectLocalAiTools();
    },
    staleTime: 60_000,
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
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.localLlmRuntimeStatus() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.aiRoutingStatus() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.notificationPolicy() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.distillationRunsAll() }),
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

export function useAcpConfig() {
  const transport = useTuulikTransport();

  return useQuery(acpConfigQueryOptions(transport));
}

export function useSaveAcpConfig() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<AcpConfig, Error, SaveAcpConfigInput>({
    mutationFn: async (input) => {
      try {
        return await transport.saveAcpConfig(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("settings:queryErrors.acpConfigSaveFailed"),
          ),
        );
      }
    },
    onSuccess: async (saved) => {
      queryClient.setQueryData(tuulikQueryKeys.acpConfig(), saved);
      await queryClient.invalidateQueries({
        queryKey: tuulikQueryKeys.acpConfig(),
      });
    },
  });
}

export function useProbeAcpConnection() {
  const transport = useTuulikTransport();

  return useMutation<ProbeAcpConnectionResult, Error, ProbeAcpConnectionInput | void>({
    mutationFn: async (input) => {
      try {
        return await transport.probeAcpConnection(input ?? undefined);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(error, undefined, i18n.t("settings:queryErrors.acpProbeFailed")),
        );
      }
    },
  });
}

export function useListAiModels() {
  const transport = useTuulikTransport();

  return useMutation<ListAiModelsResult, Error, ListAiModelsInput>({
    mutationFn: async (input) => {
      try {
        return await transport.listAiModels(input);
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

export function useLocalAiTools() {
  const transport = useTuulikTransport();

  return useQuery(localAiToolsQueryOptions(transport));
}

export function useListAcpModels() {
  const transport = useTuulikTransport();

  return useMutation<ListAiModelsResult, Error, ListAcpModelsInput | void>({
    mutationFn: async (input) => {
      if (!transport.listAcpModels) {
        return { models: [], latencyMs: 0, modelItems: [], note: null };
      }

      try {
        return await transport.listAcpModels(input ?? undefined);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(error, undefined, i18n.t("settings:queryErrors.acpProbeFailed")),
        );
      }
    },
  });
}

export function useSendAcpTestEvent() {
  const transport = useTuulikTransport();

  return useMutation<SendAcpTestEventResult, Error, SendAcpTestEventInput | void>({
    mutationFn: async (input) => {
      if (!transport.sendAcpTestEvent) {
        throw new Error(i18n.t("settings:queryErrors.acpProbeFailed"));
      }

      try {
        return await transport.sendAcpTestEvent(input ?? undefined);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(error, undefined, i18n.t("settings:queryErrors.acpProbeFailed")),
        );
      }
    },
  });
}

export function useAuthenticateAcpAgent() {
  const transport = useTuulikTransport();

  return useMutation<AuthenticateAcpResult, Error, AuthenticateAcpInput>({
    mutationFn: async (input) => {
      try {
        return await transport.authenticateAcpAgent(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(error, undefined, i18n.t("settings:queryErrors.acpProbeFailed")),
        );
      }
    },
  });
}

export function useLaunchAiCliLogin() {
  const transport = useTuulikTransport();

  return useMutation<LaunchAiCliLoginResult, Error, LaunchAiCliLoginInput>({
    mutationFn: async (input) => {
      if (!transport.launchAiCliLogin) {
        throw new Error(i18n.t("settings:ai.probe.loginUnsupported"));
      }

      try {
        return await transport.launchAiCliLogin(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(error, undefined, i18n.t("settings:ai.probe.loginErrorTitle")),
        );
      }
    },
  });
}
