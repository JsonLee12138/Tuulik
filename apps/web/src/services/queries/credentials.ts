import { useCallback, useRef } from "react";
import { queryOptions, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type {
  CopyCredentialSecretInput,
  CopyCredentialSecretResult,
  CredentialKind,
  CredentialSummary,
  DeleteCredentialInput,
  DeleteCredentialResult,
  SaveCredentialInput,
  TuulikTransport,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import { i18n } from "@/lib/i18n";
import { isString } from "@/lib/utils";
import { tuulikQueryKeys } from "./workbench";

interface CredentialSaveMetadata {
  id: string;
  label: string;
  kind: CredentialKind;
  accountOrProvider: string;
}

const SENSITIVE_CREDENTIAL_KEYS =
  "client_secret|access_token|refresh_token|id_token|code_verifier|auth[_-]?code|api[_-]?key|password|passwd|secret|token";

const BEARER_TOKEN_PATTERN = /\bBearer\s+[A-Za-z0-9._~+/-]+=*/gi;

const JSON_CREDENTIAL_PATTERN = new RegExp(
  `"(${SENSITIVE_CREDENTIAL_KEYS})"[ \\t]*:[ \\t]*"(?:\\\\.|[^"\\\\])*"`,
  "gi",
);

const KV_EQUALS_CREDENTIAL_PATTERN = new RegExp(
  `(^|[^A-Za-z0-9_-])(${SENSITIVE_CREDENTIAL_KEYS})=(?:"(?:\\\\.|[^"\\\\])*"|'(?:\\\\.|[^'\\\\])*'|[^\\s&;,'"}\\])]+)`,
  "gi",
);

const KV_COLON_CREDENTIAL_PATTERN = new RegExp(
  `(^|[,;{\\r\\n][ \\t]*)(${SENSITIVE_CREDENTIAL_KEYS})[ \\t]*:[ \\t]*(?:"(?:\\\\.|[^"\\\\])*"|'(?:\\\\.|[^'\\\\])*'|[^\\s,;}\\]]+)`,
  "gi",
);

const OPENAI_KEY_PATTERN = /\bsk-[A-Za-z0-9_-]{8,}\b/g;

/**
 * Extracts readable error text from both `Error` instances and raw Tauri v2
 * `string` rejections (`Result<T, String>`), then strips any accidental
 * reflection of a plaintext secret before displaying or caching errors (ADR-001).
 */
export function sanitizeCredentialError(
  cause: unknown,
  secret?: string,
  fallback?: string,
): string {
  const resolvedFallback = fallback ?? i18n.t("settings:queryErrors.operationFailed");
  let raw: string;

  if (isString(cause) && cause.trim().length > 0) {
    raw = cause.trim();
  } else if (cause instanceof Error && cause.message.trim().length > 0) {
    raw = cause.message.trim();
  } else {
    raw = resolvedFallback;
  }

  let sanitized = raw;

  if (secret) {
    const candidates = new Set<string>([secret, secret.trim()].filter((item) => item.length > 0));

    for (const candidate of candidates) {
      if (sanitized.includes(candidate)) {
        sanitized = sanitized.split(candidate).join("[已脱敏]");
      }
    }
  }

  // Defensive pattern redaction for unexpected raw backend strings leaking tokens or secrets.
  sanitized = sanitized
    .replace(BEARER_TOKEN_PATTERN, "Bearer [已脱敏]")
    .replace(JSON_CREDENTIAL_PATTERN, '"$1":"[已脱敏]"')
    .replace(KV_EQUALS_CREDENTIAL_PATTERN, "$1$2=[已脱敏]")
    .replace(KV_COLON_CREDENTIAL_PATTERN, "$1$2: [已脱敏]")
    .replace(OPENAI_KEY_PATTERN, "[已脱敏]");

  return sanitized;
}

function credentialsQueryOptions(transport: TuulikTransport) {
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
 * Security & concurrency guarantees (ADR-001):
 * - Plaintext `secret` is stored in a per-call `WeakMap<CredentialSaveMetadata, string>`
 *   keyed by the invocation's metadata object (invisible to `JSON.stringify` and
 *   TanStack Query's `MutationCache`) and deleted immediately upon read and in `finally`.
 * - Transport rejections (including raw Tauri `string` errors) are caught and
 *   sanitized inside `mutationFn` before re-throwing so raw secrets never enter
 *   TanStack Query's `MutationCache` (`mutation.state.error`).
 * - A synchronous `inFlightRef` guards against duplicate overlapping submissions
 *   triggered before React flushes `isPending`.
 */
export function useSaveCredential() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  const pendingSecretsRef = useRef<WeakMap<CredentialSaveMetadata, string>>(new WeakMap());
  const inFlightRef = useRef(false);

  const mutation = useMutation<CredentialSummary, Error, CredentialSaveMetadata>({
    gcTime: 0,
    mutationFn: async (metadata) => {
      const secret = pendingSecretsRef.current.get(metadata) ?? "";
      pendingSecretsRef.current.delete(metadata);

      try {
        return await transport.saveCredential({
          ...metadata,
          secret,
        });
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            secret,
            i18n.t("settings:queryErrors.credentialSaveFailed"),
          ),
        );
      }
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
      if (inFlightRef.current) {
        throw new Error(i18n.t("settings:queryErrors.credentialSaveInFlight"));
      }

      const metadata: CredentialSaveMetadata = {
        id: input.id,
        label: input.label,
        kind: input.kind,
        accountOrProvider: input.accountOrProvider,
      };

      inFlightRef.current = true;
      pendingSecretsRef.current.set(metadata, input.secret);

      try {
        return await mutateAsync(metadata);
      } finally {
        pendingSecretsRef.current.delete(metadata);
        inFlightRef.current = false;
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
    mutationFn: async (input) => {
      try {
        return await transport.deleteCredential(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("settings:queryErrors.credentialDeleteFailed"),
          ),
        );
      }
    },
    onSuccess: async () => {
      await queryClient.invalidateQueries({
        queryKey: tuulikQueryKeys.credentials(),
      });
    },
  });
}

export function useCopyCredentialSecret() {
  const transport = useTuulikTransport();

  return useMutation<CopyCredentialSecretResult, Error, CopyCredentialSecretInput>({
    gcTime: 0,
    mutationFn: async (input) => {
      try {
        return await transport.copyCredentialSecret(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("settings:queryErrors.credentialCopyFailed"),
          ),
        );
      }
    },
  });
}
