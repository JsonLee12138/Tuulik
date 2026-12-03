import { useCallback, useRef } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type {
  AccountAuthMode,
  AccountSummary,
  CreateAccountInput,
  ProviderDetection,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import { sanitizeCredentialError } from "./credentials";
import { tuulikQueryKeys } from "./workbench";

interface CreateAccountMetadata {
  email: string;
  displayName: string;
  providerId?: string;
  authMode: AccountAuthMode;
  imapHost?: string;
  imapPort?: number;
  smtpHost?: string;
  smtpPort?: number;
}

export function isDetectableEmail(email: string): boolean {
  const trimmed = email.trim();
  const atIndex = trimmed.indexOf("@");
  if (atIndex <= 0) {
    return false;
  }
  const domain = trimmed.slice(atIndex + 1);
  return domain.includes(".") && !domain.startsWith(".") && !domain.endsWith(".");
}

export function useDetectMailProvider(email: string, enabled = true) {
  const transport = useTuulikTransport();
  const normalizedEmail = email.trim().toLowerCase();
  const canDetect = enabled && isDetectableEmail(normalizedEmail);

  return useQuery<ProviderDetection, Error>({
    queryKey: tuulikQueryKeys.providerDetection(normalizedEmail),
    queryFn: () => transport.detectMailProvider({ email: normalizedEmail }),
    enabled: canDetect,
    staleTime: 60_000,
    retry: false,
  });
}

/**
 * Creates a new mail account via the active transport while keeping plaintext
 * `secret` strictly outside TanStack Query's MutationCache (WeakMap isolation +
 * immediate deletion + error redaction, matching ADR-001).
 */
export function useCreateAccount() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  const pendingSecretsRef = useRef<WeakMap<CreateAccountMetadata, string>>(new WeakMap());
  const inFlightRef = useRef(false);

  const mutation = useMutation<AccountSummary, Error, CreateAccountMetadata>({
    gcTime: 0,
    mutationFn: async (metadata) => {
      const secret = pendingSecretsRef.current.get(metadata) ?? "";
      pendingSecretsRef.current.delete(metadata);
      try {
        return await transport.createAccount({
          ...metadata,
          secret,
        });
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(error, secret, "添加邮箱账号失败，请检查配置与凭据后重试"),
        );
      }
    },
    onSuccess: async () => {
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.accounts() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.credentials() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.daemonStatus() }),
      ]);
    },
  });

  const { mutateAsync, isPending, reset } = mutation;

  const createAccount = useCallback(
    async (input: CreateAccountInput): Promise<AccountSummary> => {
      if (inFlightRef.current) {
        throw new Error("正在添加邮箱账号，请勿重复提交");
      }

      const metadata: CreateAccountMetadata = {
        email: input.email,
        displayName: input.displayName,
        providerId: input.providerId,
        authMode: input.authMode,
        imapHost: input.imapHost,
        imapPort: input.imapPort,
        smtpHost: input.smtpHost,
        smtpPort: input.smtpPort,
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
    createAccount,
    isPending,
    reset,
  };
}
