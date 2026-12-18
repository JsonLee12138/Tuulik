import { QueryClient } from "@tanstack/react-query";

export interface CreateTestQueryClientOptions {
  gcTime?: number;
}

export function createTestQueryClient(options: CreateTestQueryClientOptions = {}): QueryClient {
  return new QueryClient({
    defaultOptions: {
      queries: {
        retry: false,
        gcTime: options.gcTime ?? 0,
      },
      mutations: {
        retry: false,
      },
    },
  });
}
