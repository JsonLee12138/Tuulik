import { queryOptions, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type {
  AutostartStatus,
  SetAutostartEnabledInput,
  TuulikTransport,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import { i18n } from "@/lib/i18n";
import { sanitizeCredentialError } from "./credentials";
import { tuulikQueryKeys } from "./workbench";

export function autostartStatusQueryOptions(transport: TuulikTransport) {
  return queryOptions<AutostartStatus, Error>({
    queryKey: tuulikQueryKeys.autostartStatus(),
    queryFn: () => transport.getAutostartStatus(),
    staleTime: 30_000,
  });
}

export function useAutostartStatus() {
  const transport = useTuulikTransport();
  return useQuery(autostartStatusQueryOptions(transport));
}

export function useSetAutostartEnabled() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<AutostartStatus, Error, SetAutostartEnabledInput>({
    mutationFn: async (input) => {
      try {
        return await transport.setAutostartEnabled(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("settings:queryErrors.autostartUpdateFailed"),
          ),
        );
      }
    },
    onSuccess: async (updated) => {
      queryClient.setQueryData<AutostartStatus>(
        tuulikQueryKeys.autostartStatus(),
        updated,
      );
      await queryClient.invalidateQueries({
        queryKey: tuulikQueryKeys.autostartStatus(),
      });
    },
  });
}
