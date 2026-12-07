import { queryOptions, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { i18n } from "@/lib/i18n";
import type { CliInstallStatus, TuulikTransport } from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import { sanitizeCredentialError } from "./credentials";
import { tuulikQueryKeys } from "./workbench";

export function cliInstallStatusQueryOptions(transport: TuulikTransport) {
  return queryOptions<CliInstallStatus, Error>({
    queryKey: tuulikQueryKeys.cliInstallStatus(),
    queryFn: () => transport.getCliInstallStatus(),
    staleTime: 30_000,
  });
}

export function useCliInstallStatus() {
  const transport = useTuulikTransport();
  return useQuery(cliInstallStatusQueryOptions(transport));
}

export function useInstallCliCommand() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<CliInstallStatus, Error, void>({
    mutationFn: async () => {
      try {
        return await transport.installCliCommand();
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("settings:queryErrors.cliInstallFailed"),
          ),
        );
      }
    },
    onSuccess: async (updated) => {
      queryClient.setQueryData<CliInstallStatus>(
        tuulikQueryKeys.cliInstallStatus(),
        updated,
      );
      await queryClient.invalidateQueries({
        queryKey: tuulikQueryKeys.cliInstallStatus(),
      });
    },
  });
}

export function useUninstallCliCommand() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<CliInstallStatus, Error, void>({
    mutationFn: async () => {
      try {
        return await transport.uninstallCliCommand();
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("settings:queryErrors.cliUninstallFailed"),
          ),
        );
      }
    },
    onSuccess: async (updated) => {
      queryClient.setQueryData<CliInstallStatus>(
        tuulikQueryKeys.cliInstallStatus(),
        updated,
      );
      await queryClient.invalidateQueries({
        queryKey: tuulikQueryKeys.cliInstallStatus(),
      });
    },
  });
}
