import {
  queryOptions,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import type {
  McpIntegrationItem,
  McpIntegrationsList,
  TuulikTransport,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import { tuulikQueryKeys } from "./workbench";

export function mcpIntegrationsQueryOptions(transport: TuulikTransport) {
  return queryOptions({
    queryKey: tuulikQueryKeys.mcpIntegrations(),
    queryFn: async (): Promise<McpIntegrationsList> => {
      if (!transport.listMcpIntegrations) {
        return {
          cliInstalled: false,
          cliCommandName: "tuulik",
          platform: "macos",
          items: [],
          tools: [],
        };
      }
      return transport.listMcpIntegrations();
    },
    staleTime: 15_000,
  });
}

export function useMcpIntegrations() {
  const transport = useTuulikTransport();
  return useQuery(mcpIntegrationsQueryOptions(transport));
}

export function useInstallMcpIntegration() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (clientId: string): Promise<McpIntegrationItem> => {
      if (!transport.installMcpIntegration) {
        throw new Error("MCP integration installation is unsupported in current transport");
      }
      return transport.installMcpIntegration(clientId);
    },
    onSuccess: (updated) => {
      queryClient.setQueryData<McpIntegrationsList>(
        tuulikQueryKeys.mcpIntegrations(),
        (prev) =>
          prev
            ? {
                ...prev,
                items: prev.items.map((item) =>
                  item.id === updated.id ? updated : item,
                ),
              }
            : prev,
      );
      void queryClient.invalidateQueries({
        queryKey: tuulikQueryKeys.mcpIntegrations(),
      });
    },
  });
}

export function useUninstallMcpIntegration() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (clientId: string): Promise<McpIntegrationItem> => {
      if (!transport.uninstallMcpIntegration) {
        throw new Error("MCP integration removal is unsupported in current transport");
      }
      return transport.uninstallMcpIntegration(clientId);
    },
    onSuccess: (updated) => {
      queryClient.setQueryData<McpIntegrationsList>(
        tuulikQueryKeys.mcpIntegrations(),
        (prev) =>
          prev
            ? {
                ...prev,
                items: prev.items.map((item) =>
                  item.id === updated.id ? updated : item,
                ),
              }
            : prev,
      );
      void queryClient.invalidateQueries({
        queryKey: tuulikQueryKeys.mcpIntegrations(),
      });
    },
  });
}
