import { useCallback, useRef } from "react";
import { queryOptions, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type {
  CredentialKind,
  CredentialSummary,
  DeleteCredentialInput,
  DeleteCredentialResult,
  SaveCredentialInput,
  TuulikTransport,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import { tuulikQueryKeys } from "./workbench";

interface CredentialSaveMetadata {
  id: string;
  label: string;
  kind: CredentialKind;
  accountOrProvider: string;
}

/**
 * Strips any accidental reflection of a plaintext secret from error messages
 * before displaying UI feedback (ADR-001).
 */
export function sanitizeCredentialError(
  error: unknown,
  secret?: string,
  fallback = "操作失败，请检查守护进程连接后重试",
): string {
  const raw =
    error instanceof Error && error.message.trim().length > 0
      ? error.message.trim()
      : fallback;

  if (!secret) {
    return raw;
  }

  let sanitized = raw;
  const candidates = new Set<string>([secret, secret.trim()].filter((item) => item.length > 0));
  for (const candidate of candidates) {
    if (sanitized.includes(candidate)) {
      sanitized = sanitized.split(candidate).join("[已脱敏]");
    }
  }
  return sanitized;
}

export function credentialsQueryOptions(transport: TuulikTransport) {
  return queryOptions({
    queryKey: tuulikQueryKeys.credentials(),
    queryFn: () => transport.listCredentials(),
    staleTime: 15_000,
  });
}

export function useCredentials() {
  const transport = useTuulikTransport();
  return useQuery(credentialsQueryOptions(transport));
}

/**
 * Saves or updates an encrypted credential via the active transport.
 *
 * Security (ADR-001): Plaintext `secret` is passed through a short-lived ref
 * cleared immediately on read so it is NEVER stored inside TanStack Query's
 * `MutationCache` (`variables`) or `QueryCache`.
 */
export function useSaveCredential() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  const pendingSecretRef = useRef<string | null>(null);

  const mutation = useMutation<CredentialSummary, Error, CredentialSaveMetadata>({
    gcTime: 0,
    mutationFn: async (metadata) => {
      const secret = pendingSecretRef.current ?? "";
      pendingSecretRef.current = null;
      return transport.saveCredential({
        ...metadata,
        secret,
      });
    },
    onSuccess: async () => {
      await queryClient.invalidateQueries({
        queryKey: tuulikQueryKeys.credentials(),
      });
    },
  });

  const { mutateAsync, isPending, reset } = mutation;

  const saveCredential = useCallback(
    async (input: SaveCredentialInput): Promise<CredentialSummary> => {
      pendingSecretRef.current = input.secret;
      try {
        return await mutateAsync({
          id: input.id,
          label: input.label,
          kind: input.kind,
          accountOrProvider: input.accountOrProvider,
        });
      } finally {
        pendingSecretRef.current = null;
      }
    },
    [mutateAsync],
  );

  return {
    saveCredential,
    isPending,
    reset,
  };
}

export function useDeleteCredential() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<DeleteCredentialResult, Error, DeleteCredentialInput>({
    gcTime: 0,
    mutationFn: (input) => transport.deleteCredential(input),
    onSuccess: async () => {
      await queryClient.invalidateQueries({
        queryKey: tuulikQueryKeys.credentials(),
      });
    },
  });
}
