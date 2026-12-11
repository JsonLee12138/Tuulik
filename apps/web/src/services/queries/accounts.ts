import { useCallback, useRef } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type {
  AccountAuthMode,
  AccountSummary,
  CancelOAuthLoginInput,
  CancelOAuthLoginResult,
  CreateAccountInput,
  DeleteAccountInput,
  DeleteAccountResult,
  ProviderDetection,
  ReauthorizeAccountInput,
  StartOAuthLoginInput,
  StartOAuthLoginResult,
  TestAccountConnectionInput,
  TestAccountConnectionResult,
  UpdateAccountInput,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import { i18n } from "@/lib/i18n";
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

interface TestConnectionMetadata {
  email: string;
  providerId?: string;
  authMode: AccountAuthMode;
  imapHost?: string;
  imapPort?: number;
  smtpHost?: string;
  smtpPort?: number;
}

interface StartOAuthMetadata {
  providerId: string;
  accountId?: string;
  emailHint?: string;
  clientIdOverride?: string;
  sessionId?: string;
  openBrowser?: boolean;
}

interface ReauthorizeAccountMetadata {
  accountId: string;
  authMode?: AccountAuthMode;
  imapHost?: string;
  imapPort?: number;
  smtpHost?: string;
  smtpPort?: number;
}

interface UpdateAccountMetadata {
  accountId: string;
  displayName?: string;
  authMode?: AccountAuthMode;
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

export function useDetectMailProvider(
  email: string,
  enabled = true,
  providerId?: string,
) {
  const transport = useTuulikTransport();
  const normalizedEmail = email.trim().toLowerCase();
  const normalizedProvider = providerId?.trim() || undefined;
  const canDetect = enabled && isDetectableEmail(normalizedEmail);

  return useQuery<ProviderDetection, Error>({
    queryKey: tuulikQueryKeys.providerDetection(normalizedEmail, normalizedProvider),
    queryFn: () =>
      transport.detectMailProvider(
        normalizedProvider
          ? { email: normalizedEmail, providerId: normalizedProvider }
          : { email: normalizedEmail },
      ),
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
          sanitizeCredentialError(
            error,
            secret,
            i18n.t("settings:queryErrors.accountAddFailed"),
          ),
        );
      }
    },
    onSuccess: async () => {
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.accounts() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.categories() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.messages() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.credentials() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.daemonStatus() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.folderCountsAll() }),
      ]);
    },
  });

  const { mutateAsync, isPending, reset } = mutation;

  const createAccount = useCallback(
    async (input: CreateAccountInput): Promise<AccountSummary> => {
      if (inFlightRef.current) {
        throw new Error(i18n.t("settings:queryErrors.accountAddInFlight"));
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

/**
 * Tests IMAP/SMTP connectivity and authentication before saving an account,
 * keeping plaintext `secret` isolated in a per-call WeakMap.
 */
export function useTestAccountConnection() {
  const transport = useTuulikTransport();
  const pendingSecretsRef = useRef<WeakMap<TestConnectionMetadata, string>>(new WeakMap());

  const mutation = useMutation<
    TestAccountConnectionResult,
    Error,
    TestConnectionMetadata
  >({
    gcTime: 0,
    mutationFn: async (metadata) => {
      const secret = pendingSecretsRef.current.get(metadata) ?? "";
      pendingSecretsRef.current.delete(metadata);
      try {
        return await transport.testAccountConnection({
          ...metadata,
          secret,
        });
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            secret,
            i18n.t("settings:queryErrors.connectionTestFailed"),
          ),
        );
      }
    },
  });

  const { mutateAsync, isPending, reset } = mutation;

  const testConnection = useCallback(
    async (input: TestAccountConnectionInput): Promise<TestAccountConnectionResult> => {
      const metadata: TestConnectionMetadata = {
        email: input.email,
        providerId: input.providerId,
        authMode: input.authMode,
        imapHost: input.imapHost,
        imapPort: input.imapPort,
        smtpHost: input.smtpHost,
        smtpPort: input.smtpPort,
      };
      pendingSecretsRef.current.set(metadata, input.secret);
      try {
        return await mutateAsync(metadata);
      } finally {
        pendingSecretsRef.current.delete(metadata);
      }
    },
    [mutateAsync],
  );

  return {
    testConnection,
    isPending,
    reset,
  };
}

export type SanitizedOAuthLoginResult = Omit<
  StartOAuthLoginResult,
  "tokenPayloadJson"
> & {
  tokenPayloadJson: null;
};

export interface StartOAuthLoginOptions {
  onTokenPayload?: (tokenPayloadJson: string | null) => void;
}

/**
 * Initiates browser OAuth2 PKCE authorization while isolating both
 * `clientSecretOverride` and returned `tokenPayloadJson` outside TanStack
 * Query's MutationCache (the cached mutation result always strips `tokenPayloadJson`).
 */
export function useStartOAuthLogin() {
  const transport = useTuulikTransport();
  const pendingSecretsRef = useRef<WeakMap<StartOAuthMetadata, string | undefined>>(
    new WeakMap(),
  );
  const pendingCallbacksRef = useRef<
    WeakMap<StartOAuthMetadata, ((payload: string | null) => void) | undefined>
  >(new WeakMap());

  const mutation = useMutation<SanitizedOAuthLoginResult, Error, StartOAuthMetadata>(
    {
      gcTime: 0,
      mutationFn: async (metadata) => {
        const clientSecretOverride = pendingSecretsRef.current.get(metadata);
        const onTokenPayload = pendingCallbacksRef.current.get(metadata);
        pendingSecretsRef.current.delete(metadata);
        pendingCallbacksRef.current.delete(metadata);
        try {
          const rawResult = await transport.startOAuthLogin({
            ...metadata,
            clientSecretOverride,
          });
          onTokenPayload?.(rawResult.tokenPayloadJson ?? null);
          return {
            status: rawResult.status,
            email: rawResult.email,
            accessTokenExpiresAt: rawResult.accessTokenExpiresAt,
            tokenPayloadJson: null,
            message: sanitizeCredentialError(
              rawResult.message,
              clientSecretOverride,
              i18n.t("settings:queryErrors.oauthAbnormal"),
            ),
          };
        } catch (error) {
          onTokenPayload?.(null);
          throw new Error(
            sanitizeCredentialError(
              error,
              clientSecretOverride,
              i18n.t("settings:queryErrors.oauthFailed"),
            ),
          );
        }
      },
    },
  );

  const { mutateAsync, isPending, reset } = mutation;

  const startOAuthLogin = useCallback(
    async (
      input: StartOAuthLoginInput,
      options?: StartOAuthLoginOptions,
    ): Promise<SanitizedOAuthLoginResult> => {
      const metadata: StartOAuthMetadata = {
        providerId: input.providerId,
        ...(input.accountId ? { accountId: input.accountId } : {}),
        emailHint: input.emailHint,
        clientIdOverride: input.clientIdOverride,
        sessionId: input.sessionId,
        openBrowser: input.openBrowser,
      };
      pendingSecretsRef.current.set(metadata, input.clientSecretOverride);
      pendingCallbacksRef.current.set(metadata, options?.onTokenPayload);
      try {
        return await mutateAsync(metadata);
      } finally {
        pendingSecretsRef.current.delete(metadata);
        pendingCallbacksRef.current.delete(metadata);
      }
    },
    [mutateAsync],
  );

  return {
    startOAuthLogin,
    isPending,
    reset,
  };
}

export function useCancelOAuthLogin() {
  const transport = useTuulikTransport();
  return useMutation<CancelOAuthLoginResult, Error, CancelOAuthLoginInput>({
    gcTime: 0,
    mutationFn: async (input) => {
      if (!transport.cancelOAuthLogin) {
        return { cancelled: false };
      }
      return transport.cancelOAuthLogin(input);
    },
  });
}

export function useReauthorizeAccount() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  const pendingSecretsRef = useRef<WeakMap<ReauthorizeAccountMetadata, string>>(
    new WeakMap(),
  );
  const inFlightRef = useRef(false);

  const mutation = useMutation<AccountSummary, Error, ReauthorizeAccountMetadata>({
    gcTime: 0,
    mutationFn: async (metadata) => {
      const secret = pendingSecretsRef.current.get(metadata) ?? "";
      pendingSecretsRef.current.delete(metadata);
      try {
        if (!transport.reauthorizeAccount) {
          throw new Error("Reauthorize is not supported by active transport");
        }
        return await transport.reauthorizeAccount({
          ...metadata,
          secret,
        });
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            secret,
            i18n.t("settings:queryErrors.accountAddFailed"),
          ),
        );
      }
    },
    onSuccess: async () => {
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.accounts() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.credentials() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.daemonStatus() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.folderCountsAll() }),
      ]);
    },
  });

  const { mutateAsync, isPending, reset } = mutation;

  const reauthorizeAccount = useCallback(
    async (input: ReauthorizeAccountInput): Promise<AccountSummary> => {
      if (inFlightRef.current) {
        throw new Error(i18n.t("settings:queryErrors.accountAddInFlight"));
      }
      const metadata: ReauthorizeAccountMetadata = {
        accountId: input.accountId,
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
    reauthorizeAccount,
    isPending,
    reset,
  };
}

export function useUpdateAccount() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  const pendingSecretsRef = useRef<WeakMap<UpdateAccountMetadata, string>>(
    new WeakMap(),
  );
  const inFlightRef = useRef(false);

  const mutation = useMutation<AccountSummary, Error, UpdateAccountMetadata>({
    gcTime: 0,
    mutationFn: async (metadata) => {
      const secret = pendingSecretsRef.current.get(metadata);
      pendingSecretsRef.current.delete(metadata);
      try {
        if (!transport.updateAccount) {
          throw new Error("Account editing is not supported by active transport");
        }
        return await transport.updateAccount({
          ...metadata,
          ...(secret ? { secret } : {}),
        });
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            secret,
            i18n.t("settings:queryErrors.accountAddFailed"),
          ),
        );
      }
    },
    onSuccess: async () => {
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.accounts() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.credentials() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.daemonStatus() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.folderCountsAll() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.folderSyncStatesAll() }),
      ]);
    },
  });

  const { mutateAsync, isPending, reset } = mutation;

  const updateAccount = useCallback(
    async (input: UpdateAccountInput): Promise<AccountSummary> => {
      if (inFlightRef.current) {
        throw new Error(i18n.t("settings:queryErrors.accountAddInFlight"));
      }
      const metadata: UpdateAccountMetadata = {
        accountId: input.accountId,
        displayName: input.displayName,
        authMode: input.authMode,
        imapHost: input.imapHost,
        imapPort: input.imapPort,
        smtpHost: input.smtpHost,
        smtpPort: input.smtpPort,
      };
      inFlightRef.current = true;
      if (input.secret?.trim()) {
        pendingSecretsRef.current.set(metadata, input.secret.trim());
      }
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
    updateAccount,
    isPending,
    reset,
  };
}

export function useDeleteAccount() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  return useMutation<DeleteAccountResult, Error, DeleteAccountInput>({
    gcTime: 0,
    mutationFn: async (input) => {
      try {
        return await transport.deleteAccount(input);
      } catch (error) {
        throw new Error(
          sanitizeCredentialError(
            error,
            undefined,
            i18n.t("settings:queryErrors.accountDeleteFailed"),
          ),
        );
      }
    },
    onSuccess: async () => {
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.accounts() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.categories() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.messages() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.folderCountsAll() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.daemonStatus() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.credentials() }),
      ]);
    },
  });
}
