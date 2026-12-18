import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type FormEvent,
} from "react";
import { GlobeIcon, KeyRoundIcon, PlugZapIcon } from "@animateicons/react/lucide";
import { Loader2Icon } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { DialogBody, DialogFooter } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { toast } from "@/components/ui/toast";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import { useDebouncedValue } from "@/hooks/use-debounced-value";
import { subscribeOAuthUrlReady } from "@/hooks/use-daemon-events";
import { cn } from "@/lib/utils";
import {
  isDetectableEmail,
  useCancelOAuthLogin,
  useCreateAccount,
  useDetectMailProvider,
  useStartOAuthLogin,
  useTestAccountConnection,
} from "@/services/queries/accounts";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import { useTuulikTransport } from "@/services/transport/context";
import type {
  AccountAuthMode,
  AccountSummary,
  StartOAuthLoginResult,
  TestAccountConnectionResult,
} from "@/services/transport";
import { AdvancedServerFields } from "./advanced-server-fields";
import { ConnectionTestBanner } from "./connection-test-banner";
import { OAuthLoginSection } from "./oauth-login-section";
import { PasswordCredentialSection } from "./password-credential-section";
import { ProviderPresetGrid } from "./provider-preset-grid";
import {
  doesPresetMatchEmail,
  getAuthModeChoiceLabel,
  getLocalizedProviderPresetCopy,
  getProviderPresetById,
  getSafeHelpUrl,
  getSecretFieldCopy,
  type ProviderPreset,
} from "./provider-presets";

export interface AddAccountFormProps {
  onClose: () => void;
  onAccountCreated?: (account: AccountSummary) => void;
}

interface AccountFormState {
  email: string;
  displayName: string;
  authMode: AccountAuthMode;
  imapHost: string;
  imapPort: string;
  smtpHost: string;
  smtpPort: string;
  secret: string;
}

type AccountFieldName = keyof AccountFormState;
type AccountFormErrors = Partial<Record<AccountFieldName, string>>;
type SanitizedOAuthState = Omit<StartOAuthLoginResult, "tokenPayloadJson">;

const INITIAL_ACCOUNT_FORM: AccountFormState = {
  email: "",
  displayName: "",
  authMode: "appPassword",
  imapHost: "",
  imapPort: "993",
  smtpHost: "",
  smtpPort: "465",
  secret: "",
};

const ALL_AUTH_MODES: ReadonlyArray<AccountAuthMode> = [
  "oauth2Pkce",
  "appPassword",
  "basicTls",
];

function parseOptionalPort(raw: string): number | undefined {
  const trimmed = raw.trim();
  if (!trimmed) {
    return undefined;
  }
  const parsed = Number(trimmed);
  if (!Number.isInteger(parsed) || parsed < 1 || parsed > 65535) {
    return Number.NaN;
  }
  return parsed;
}

function AuthModeToggleButton({
  mode,
  isSelected,
  disabled,
  label,
  onClick,
}: {
  mode: AccountAuthMode;
  isSelected: boolean;
  disabled: boolean;
  label: string;
  onClick: () => void;
}) {
  const anim = useAnimatedIcon({
    initial: false,
    hover: true,
    enabled: !disabled,
  });

  return (
    <button
      type="button"
      aria-pressed={isSelected}
      disabled={disabled}
      onClick={onClick}
      className={cn(
        "inline-flex items-center gap-1.5 rounded-md border px-2.5 py-1.5 text-xs transition-colors focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:outline-none disabled:opacity-50",
        isSelected
          ? "border-foreground bg-muted font-medium text-foreground"
          : "border-border bg-background text-muted-foreground hover:bg-muted/40 hover:text-foreground",
      )}
      {...anim.triggerProps}
    >
      {mode === "oauth2Pkce" ? (
        <GlobeIcon size={14} className="size-3.5 shrink-0" {...anim.iconProps} />
      ) : (
        <KeyRoundIcon size={14} className="size-3.5 shrink-0" {...anim.iconProps} />
      )}
      <span>{label}</span>
    </button>
  );
}

export function AddAccountForm({
  onClose,
  onAccountCreated,
}: AddAccountFormProps) {
  const { t } = useTranslation("dialogs");
  const baseId = useId();
  const transport = useTuulikTransport();
  const { createAccount, isPending: isCreating } = useCreateAccount();
  const { testConnection, isPending: isTestingConnection } =
    useTestAccountConnection();
  const { startOAuthLogin, isPending: isAuthorizingOAuth } =
    useStartOAuthLogin();
  const cancelOAuthMutation = useCancelOAuthLogin();
  const testConnIcon = useAnimatedIcon({
    initial: true,
    hover: true,
    enabled: !(isTestingConnection || isCreating || isAuthorizingOAuth),
  });

  const [formState, setFormState] = useState<AccountFormState>(INITIAL_ACCOUNT_FORM);
  const [selectedPresetId, setSelectedPresetId] = useState<string | null>(null);
  const [presetPriority, setPresetPriority] = useState(false);
  const [advancedOpen, setAdvancedOpen] = useState(false);
  const [fieldErrors, setFieldErrors] = useState<AccountFormErrors>({});
  const [submitError, setSubmitError] = useState<string | null>(null);
  const [connectionResult, setConnectionResult] =
    useState<TestAccountConnectionResult | null>(null);
  const [connectionError, setConnectionError] = useState<string | null>(null);

  // Sanitized OAuth2 status (tokenPayloadJson stripped before React state or Query cache).
  const [oauthState, setOauthState] = useState<SanitizedOAuthState | null>(null);
  const [oauthError, setOauthError] = useState<string | null>(null);
  const [showCustomCredentials, setShowCustomCredentials] = useState(false);
  const [clientIdOverride, setClientIdOverride] = useState("");
  const [clientSecretOverride, setClientSecretOverride] = useState("");
  const [activeAuthUrl, setActiveAuthUrl] = useState<string | null>(null);

  // Raw token payload lives only in this short-lived ref until encrypted submit/clear/unmount.
  const oauthTokenPayloadRef = useRef<string | null>(null);
  const activeOAuthSessionIdRef = useRef<string | null>(null);
  const pendingAutoCopyAuthUrlRef = useRef(false);
  const emailInputRef = useRef<HTMLInputElement | null>(null);
  const oauthClientIdInputRef = useRef<HTMLInputElement | null>(null);
  const oauthClientSecretInputRef = useRef<HTMLInputElement | null>(null);
  const submittingRef = useRef(false);
  const lastAppliedSignatureRef = useRef<string | null>(null);
  const userCustomizedDisplayNameRef = useRef(false);
  const userCustomizedServersRef = useRef(false);
  const userSelectedAuthModeRef = useRef(false);

  const copyTextToClipboard = useCallback(
    async (url: string) => {
      try {
        await navigator.clipboard.writeText(url);
        toast.add({
          type: "success",
          title: t("addAccount.oauth.authUrlCopied"),
        });
      } catch {
        // Ignore clipboard failure cleanly.
      }
    },
    [t],
  );

  useEffect(() => {
    const unsubscribe = subscribeOAuthUrlReady((evt) => {
      if (evt.sessionId && evt.sessionId === activeOAuthSessionIdRef.current) {
        setActiveAuthUrl(evt.authUrl);
        if (pendingAutoCopyAuthUrlRef.current) {
          pendingAutoCopyAuthUrlRef.current = false;
          void copyTextToClipboard(evt.authUrl);
        }
      }
    });
    return () => {
      unsubscribe();
    };
  }, [copyTextToClipboard]);

  useEffect(() => {
    return () => {
      pendingAutoCopyAuthUrlRef.current = false;
      const sid = activeOAuthSessionIdRef.current;
      activeOAuthSessionIdRef.current = null;
      if (sid && transport.cancelOAuthLogin) {
        void transport.cancelOAuthLogin({ sessionId: sid }).catch(() => {});
      }
      oauthTokenPayloadRef.current = null;
    };
  }, [transport]);

  const normalizedEmail = formState.email.trim().toLowerCase();
  const debouncedEmail = useDebouncedValue(formState.email, 220);
  const normalizedDebouncedEmail = debouncedEmail.trim().toLowerCase();
  const detectionQuery = useDetectMailProvider(debouncedEmail, true);

  const emailDetectable = isDetectableEmail(normalizedEmail);
  const isDetectionCurrent =
    emailDetectable &&
    normalizedDebouncedEmail === normalizedEmail &&
    !detectionQuery.isFetching;
  const currentDetection = isDetectionCurrent ? (detectionQuery.data ?? null) : null;

  const selectedPreset = useMemo(
    () => getProviderPresetById(selectedPresetId),
    [selectedPresetId],
  );
  const matchingSelectedPreset = useMemo(
    () =>
      doesPresetMatchEmail(selectedPreset, normalizedEmail)
        ? selectedPreset
        : null,
    [normalizedEmail, selectedPreset],
  );

  // Apply fresh provider detection when email-driven mode is active (`presetPriority === false`).
  useEffect(() => {
    if (!currentDetection || presetPriority) {
      return;
    }
    const signature = `${normalizedEmail}|${currentDetection.providerId}|${currentDetection.imapHost}|${currentDetection.smtpHost}`;
    if (lastAppliedSignatureRef.current === signature) {
      return;
    }
    lastAppliedSignatureRef.current = signature;

    setSelectedPresetId((prev) => {
      if (!prev) {
        return null;
      }
      if (currentDetection.providerId.startsWith("netease_") && prev === "netease_163") {
        return prev;
      }
      return currentDetection.providerId === prev ? prev : null;
    });

    setFormState((prev) => {
      const supported =
        currentDetection.supportedAuthModes.length > 0
          ? currentDetection.supportedAuthModes
          : ALL_AUTH_MODES;
      const keepAuthMode =
        userSelectedAuthModeRef.current && supported.includes(prev.authMode);
      const nextAuthMode = keepAuthMode
        ? prev.authMode
        : supported.includes(currentDetection.recommendedAuth)
          ? currentDetection.recommendedAuth
          : (supported[0] ?? "appPassword");

      if (prev.authMode === "oauth2Pkce" && nextAuthMode !== "oauth2Pkce") {
        oauthTokenPayloadRef.current = null;
      }

      return {
        ...prev,
        displayName: userCustomizedDisplayNameRef.current
          ? prev.displayName
          : currentDetection.displayName,
        authMode: nextAuthMode,
        imapHost: userCustomizedServersRef.current
          ? prev.imapHost
          : currentDetection.imapHost,
        imapPort: userCustomizedServersRef.current
          ? prev.imapPort
          : String(currentDetection.imapPort),
        smtpHost: userCustomizedServersRef.current
          ? prev.smtpHost
          : currentDetection.smtpHost,
        smtpPort: userCustomizedServersRef.current
          ? prev.smtpPort
          : String(currentDetection.smtpPort),
      };
    });
  }, [currentDetection, normalizedEmail, presetPriority]);

  const effectiveDetection = presetPriority ? null : currentDetection;
  const activePresetFallback = presetPriority
    ? selectedPreset
    : matchingSelectedPreset;

  const activePresetCopy = activePresetFallback
    ? getLocalizedProviderPresetCopy(activePresetFallback.providerId)
    : null;
  const effectiveProviderId =
    effectiveDetection?.providerId ?? activePresetFallback?.providerId;
  const effectiveSetupHint =
    effectiveDetection?.setupHint ?? activePresetCopy?.setupHint;
  const supportedAuthModes: ReadonlyArray<AccountAuthMode> = useMemo(() => {
    if (effectiveDetection && effectiveDetection.supportedAuthModes.length > 0) {
      return effectiveDetection.supportedAuthModes;
    }
    if (
      activePresetFallback &&
      activePresetFallback.supportedAuthModes.length > 0
    ) {
      return activePresetFallback.supportedAuthModes;
    }
    return ALL_AUTH_MODES;
  }, [activePresetFallback, effectiveDetection]);

  const recommendedAuthForScope: AccountAuthMode = useMemo(() => {
    const candidate =
      effectiveDetection?.recommendedAuth ??
      activePresetFallback?.recommendedAuth ??
      supportedAuthModes[0] ??
      "appPassword";
    return supportedAuthModes.includes(candidate)
      ? candidate
      : (supportedAuthModes[0] ?? "appPassword");
  }, [activePresetFallback, effectiveDetection, supportedAuthModes]);

  const clearConnectionFeedback = useCallback(() => {
    setConnectionResult(null);
    setConnectionError(null);
  }, []);

  const clearEphemeralOAuth = useCallback(() => {
    oauthTokenPayloadRef.current = null;
    setOauthState(null);
    setOauthError(null);
    setShowCustomCredentials(false);
    setClientIdOverride("");
    setClientSecretOverride("");
  }, []);

  const handleToggleCustomCredentials = useCallback(() => {
    setShowCustomCredentials((prev) => {
      const next = !prev;
      if (!next) {
        setClientSecretOverride("");
        setOauthError(null);
      }
      return next;
    });
  }, []);

  const handleResetCustomCredentials = useCallback(() => {
    clearEphemeralOAuth();
  }, [clearEphemeralOAuth]);

  // Derive active authMode strictly inside `supportedAuthModes` with zero cascading effects.
  const effectiveAuthMode: AccountAuthMode = supportedAuthModes.includes(
    formState.authMode,
  )
    ? formState.authMode
    : recommendedAuthForScope;

  const effectiveHelpUrl = getSafeHelpUrl(
    effectiveAuthMode === "oauth2Pkce"
      ? (effectiveDetection?.oauthHelpUrl ??
          activePresetFallback?.oauthHelpUrl ??
          effectiveDetection?.authHelpUrl ??
          activePresetFallback?.authHelpUrl ??
          null)
      : (effectiveDetection?.authHelpUrl ??
          activePresetFallback?.authHelpUrl ??
          null),
  );

  const handleSelectPreset = (preset: ProviderPreset) => {
    setSelectedPresetId(preset.providerId);
    setPresetPriority(true);
    userSelectedAuthModeRef.current = false;
    userCustomizedServersRef.current = false;
    clearConnectionFeedback();
    clearEphemeralOAuth();
    setFieldErrors({});
    setSubmitError(null);

    const presetCopy = getLocalizedProviderPresetCopy(preset.providerId);
    setFormState((prev) => ({
      ...prev,
      displayName: userCustomizedDisplayNameRef.current
        ? prev.displayName
        : presetCopy.title,
      authMode: preset.recommendedAuth,
      imapHost: preset.imapHost,
      imapPort: String(preset.imapPort),
      smtpHost: preset.smtpHost,
      smtpPort: String(preset.smtpPort),
      secret: "",
    }));
  };

  const handleSelectAuthMode = (nextMode: AccountAuthMode) => {
    if (!supportedAuthModes.includes(nextMode)) {
      return;
    }
    userSelectedAuthModeRef.current = true;
    clearConnectionFeedback();
    if (nextMode !== "oauth2Pkce") {
      clearEphemeralOAuth();
    }
    setFormState((prev) => ({
      ...prev,
      authMode: nextMode,
      secret: nextMode === prev.authMode ? prev.secret : "",
    }));
    setFieldErrors((prev) => {
      if (!prev.secret) {
        return prev;
      }
      const next = { ...prev };
      delete next.secret;
      return next;
    });
    if (submitError) {
      setSubmitError(null);
    }
  };

  const updateField = <K extends AccountFieldName>(
    field: K,
    value: AccountFormState[K],
  ) => {
    if (field === "displayName") {
      userCustomizedDisplayNameRef.current = true;
    }
    if (field === "authMode") {
      userSelectedAuthModeRef.current = true;
    }
    if (
      field === "imapHost" ||
      field === "imapPort" ||
      field === "smtpHost" ||
      field === "smtpPort"
    ) {
      userCustomizedServersRef.current = true;
    }
    if (field === "email") {
      setPresetPriority(false);
      lastAppliedSignatureRef.current = null;
      clearEphemeralOAuth();
    }
    if (field !== "displayName") {
      clearConnectionFeedback();
    }

    setFormState((prev) => ({ ...prev, [field]: value }));
    setFieldErrors((prev) => {
      if (!prev[field]) {
        return prev;
      }
      const next = { ...prev };
      delete next[field];
      return next;
    });
    if (submitError) {
      setSubmitError(null);
    }
  };

  const secretCopy = getSecretFieldCopy(
    effectiveProviderId,
    effectiveAuthMode,
    effectiveSetupHint,
  );

  const resolveEffectiveSecret = (): string =>
    effectiveAuthMode === "oauth2Pkce"
      ? (oauthTokenPayloadRef.current ?? "")
      : formState.secret;

  const validateForAction = (requireDisplayName: boolean): AccountFormErrors => {
    const errors: AccountFormErrors = {};
    if (!isDetectableEmail(formState.email)) {
      errors.email = t("addAccount.emailInvalid");
    }
    if (requireDisplayName && formState.displayName.trim().length === 0) {
      errors.displayName = t("addAccount.displayNameRequired");
    }
    if (effectiveAuthMode === "oauth2Pkce") {
      if (resolveEffectiveSecret().trim().length === 0) {
        errors.secret = t("addAccount.secretRequiredOauth");
      }
    } else if (formState.secret.trim().length === 0) {
      errors.secret = t("addAccount.secretRequired", { label: secretCopy.label });
    }

    const imapPort = parseOptionalPort(formState.imapPort);
    if (imapPort !== undefined && Number.isNaN(imapPort)) {
      errors.imapPort = t("addAccount.imapPortInvalid");
    }
    const smtpPort = parseOptionalPort(formState.smtpPort);
    if (smtpPort !== undefined && Number.isNaN(smtpPort)) {
      errors.smtpPort = t("addAccount.smtpPortInvalid");
    }
    return errors;
  };

  const handleOpenAuthGuide = useCallback(async () => {
    if (!isDetectableEmail(formState.email)) {
      const msg = t("addAccount.authGuideEmailRequired");
      setFieldErrors((prev) => ({ ...prev, email: msg }));
      toast.add({
        type: "info",
        title: t("addAccount.authGuideEmailRequiredTitle"),
        description: msg,
      });
      emailInputRef.current?.focus();
      return;
    }

    let helpUrl = effectiveHelpUrl;
    if (!helpUrl) {
      try {
        const detected = await transport.detectMailProvider({
          email: formState.email.trim(),
        });
        helpUrl = getSafeHelpUrl(
          effectiveAuthMode === "oauth2Pkce"
            ? (detected.oauthHelpUrl ?? detected.authHelpUrl ?? null)
            : (detected.authHelpUrl ?? null),
        );
      } catch {
        helpUrl = null;
      }
    }

    if (!helpUrl) {
      toast.add({
        type: "info",
        title: t("addAccount.authGuideUnavailableTitle"),
        description: t("addAccount.authGuideUnavailableDescription"),
      });
      return;
    }

    try {
      if (transport.openExternalUrl) {
        await transport.openExternalUrl(helpUrl);
      } else if (typeof window !== "undefined") {
        window.open(helpUrl, "_blank", "noopener,noreferrer");
      }
    } catch (error) {
      toast.add({
        type: "error",
        title: t("addAccount.authGuideOpenFailedTitle"),
        description: sanitizeCredentialError(
          error,
          undefined,
          t("addAccount.authGuideOpenFailedDescription"),
        ),
      });
    }
  }, [effectiveAuthMode, effectiveHelpUrl, formState.email, t, transport]);

  const handleStartOAuth = async (options?: {
    openBrowser?: boolean;
    autoCopyUrl?: boolean;
  }) => {
    if (isAuthorizingOAuth || isCreating) {
      return;
    }
    const targetProviderId = effectiveProviderId ?? "gmail";
    const trimmedClientId = clientIdOverride.trim();
    const enteredClientSecret = clientSecretOverride;
    const trimmedClientSecret = enteredClientSecret.trim();
    const isCustomCredentialMode =
      showCustomCredentials ||
      oauthState?.status === "clientIdRequired" ||
      trimmedClientId.length > 0;

    if (isCustomCredentialMode) {
      if (trimmedClientId.length === 0) {
        setOauthError(t("addAccount.oauthClientIdRequired"));
        oauthClientIdInputRef.current?.focus();
        return;
      }
      if (targetProviderId === "gmail" && trimmedClientSecret.length === 0) {
        setOauthError(t("addAccount.oauthClientSecretRequired"));
        oauthClientSecretInputRef.current?.focus();
        return;
      }
    }

    setOauthError(null);
    setSubmitError(null);
    clearConnectionFeedback();

    const tokenBox: { value: string | null } = { value: null };
    const sessionId =
      typeof crypto !== "undefined" && typeof crypto.randomUUID === "function"
        ? crypto.randomUUID()
        : `oauth-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
    activeOAuthSessionIdRef.current = sessionId;
    pendingAutoCopyAuthUrlRef.current = Boolean(options?.autoCopyUrl);
    setActiveAuthUrl(null);
    try {
      const sanitizedResult = await startOAuthLogin(
        {
          providerId: targetProviderId,
          emailHint: formState.email.trim() || undefined,
          clientIdOverride: trimmedClientId || undefined,
          clientSecretOverride: trimmedClientSecret || undefined,
          sessionId,
          openBrowser: options?.openBrowser,
        },
        {
          onTokenPayload: (payload) => {
            tokenBox.value = payload;
          },
        },
      );

      setClientSecretOverride("");

      if (sanitizedResult.status === "authorized") {
        const tokenValue = tokenBox.value?.trim() ?? "";
        if (tokenValue.length === 0) {
          oauthTokenPayloadRef.current = null;
          setOauthState(null);
          setOauthError(t("addAccount.oauthMissingToken"));
          return;
        }

        oauthTokenPayloadRef.current = tokenValue;
        const safeUiState: SanitizedOAuthState = {
          status: sanitizedResult.status,
          email: sanitizedResult.email,
          accessTokenExpiresAt: sanitizedResult.accessTokenExpiresAt,
          message: sanitizedResult.message,
        };
        setOauthState(safeUiState);
        setFieldErrors((prev) => {
          if (!prev.secret && !prev.email) {
            return prev;
          }
          const next = { ...prev };
          delete next.secret;
          delete next.email;
          return next;
        });
        if (sanitizedResult.email) {
          const authorizedEmail = sanitizedResult.email;
          setFormState((prev) => ({
            ...prev,
            email: prev.email.trim() ? prev.email : authorizedEmail,
            displayName: prev.displayName.trim()
              ? prev.displayName
              : (presetPriority
                  ? selectedPreset
                    ? getLocalizedProviderPresetCopy(selectedPreset.providerId).title
                    : undefined
                  : (currentDetection?.displayName ??
                    (selectedPreset
                      ? getLocalizedProviderPresetCopy(selectedPreset.providerId).title
                      : undefined))) ?? targetProviderId,
          }));
        }
      } else {
        oauthTokenPayloadRef.current = null;
        if (
          sanitizedResult.status === "clientIdRequired" ||
          trimmedClientId.length > 0
        ) {
          setShowCustomCredentials(true);
        }
        setOauthState({
          status: sanitizedResult.status,
          email: sanitizedResult.email,
          accessTokenExpiresAt: sanitizedResult.accessTokenExpiresAt,
          message: sanitizedResult.message,
        });
      }
    } catch (error) {
      setClientSecretOverride("");
      oauthTokenPayloadRef.current = null;
      if (trimmedClientId.length > 0) {
        setShowCustomCredentials(true);
      }
      setOauthState(null);
      setOauthError(
        sanitizeCredentialError(
          error,
          enteredClientSecret,
          t("addAccount.oauthFailed"),
        ),
      );
    } finally {
      pendingAutoCopyAuthUrlRef.current = false;
      activeOAuthSessionIdRef.current = null;
      setActiveAuthUrl(null);
      tokenBox.value = null;
    }
  };

  const handleCopyAuthUrl = async () => {
    if (activeAuthUrl) {
      await copyTextToClipboard(activeAuthUrl);
      return;
    }
    if (!isAuthorizingOAuth) {
      await handleStartOAuth({ openBrowser: false, autoCopyUrl: true });
    }
  };

  const handleReopenAuthUrl = useCallback(async () => {
    if (!activeAuthUrl) {
      return;
    }
    try {
      if (transport.openExternalUrl) {
        await transport.openExternalUrl(activeAuthUrl);
      } else if (typeof window !== "undefined") {
        window.open(activeAuthUrl, "_blank", "noopener,noreferrer");
      }
    } catch {
      // Ignore browser reopen failure cleanly.
    }
  }, [activeAuthUrl, transport]);

  const handleCancelOAuth = useCallback(() => {
    const sid = activeOAuthSessionIdRef.current;
    if (!sid) {
      return;
    }
    cancelOAuthMutation.mutate({ sessionId: sid });
  }, [cancelOAuthMutation]);

  const buildServerConnectionPayload = () => {
    const useAdvancedValues =
      userCustomizedServersRef.current ||
      presetPriority ||
      isDetectionCurrent ||
      Boolean(matchingSelectedPreset);
    const imapPort = useAdvancedValues
      ? parseOptionalPort(formState.imapPort)
      : undefined;
    const smtpPort = useAdvancedValues
      ? parseOptionalPort(formState.smtpPort)
      : undefined;

    return {
      providerId: effectiveProviderId,
      imapHost: useAdvancedValues
        ? formState.imapHost.trim() || undefined
        : undefined,
      imapPort:
        imapPort !== undefined && !Number.isNaN(imapPort) ? imapPort : undefined,
      smtpHost: useAdvancedValues
        ? formState.smtpHost.trim() || undefined
        : undefined,
      smtpPort:
        smtpPort !== undefined && !Number.isNaN(smtpPort) ? smtpPort : undefined,
    };
  };

  const handleTestConnection = async () => {
    if (isTestingConnection || isCreating) {
      return;
    }
    const errors = validateForAction(false);
    if (Object.keys(errors).length > 0) {
      setFieldErrors(errors);
      if (errors.imapPort || errors.smtpPort) {
        setAdvancedOpen(true);
      }
      return;
    }

    const activeSecret = resolveEffectiveSecret();
    const serverPayload = buildServerConnectionPayload();
    setConnectionResult(null);
    setConnectionError(null);

    try {
      const result = await testConnection({
        email: formState.email.trim(),
        ...serverPayload,
        authMode: effectiveAuthMode,
        secret: activeSecret,
      });
      setConnectionResult(result);
    } catch (error) {
      setConnectionError(
        sanitizeCredentialError(
          error,
          activeSecret,
          t("addAccount.testConnectionFailed"),
        ),
      );
    }
  };

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (submittingRef.current || isCreating) {
      return;
    }

    const errors = validateForAction(true);
    if (Object.keys(errors).length > 0) {
      setFieldErrors(errors);
      if (errors.imapPort || errors.smtpPort) {
        setAdvancedOpen(true);
      }
      return;
    }

    const submittedSecret = resolveEffectiveSecret();
    const serverPayload = buildServerConnectionPayload();

    submittingRef.current = true;
    setFieldErrors({});
    setSubmitError(null);

    try {
      const created = await createAccount({
        email: formState.email.trim(),
        displayName: formState.displayName.trim(),
        ...serverPayload,
        authMode: effectiveAuthMode,
        secret: submittedSecret,
      });

      // Immediately clear plaintext secret / OAuth payload before closing (unmounting).
      setFormState((prev) => ({ ...prev, secret: "" }));
      clearEphemeralOAuth();
      onClose();
      onAccountCreated?.(created);

      toast.add({
        type: "success",
        title: t("addAccount.toastTitle", { name: created.displayName }),
        description: t("addAccount.toastDescription", { email: created.email }),
      });
    } catch (error) {
      setSubmitError(
        sanitizeCredentialError(
          error,
          submittedSecret,
          t("addAccount.submitErrorFallback"),
        ),
      );
    } finally {
      submittingRef.current = false;
    }
  };

  const fieldIds = {
    email: `${baseId}-email`,
    displayName: `${baseId}-display-name`,
    secret: `${baseId}-secret`,
    authMode: `${baseId}-auth-mode`,
    imapHost: `${baseId}-imap-host`,
    imapPort: `${baseId}-imap-port`,
    smtpHost: `${baseId}-smtp-host`,
    smtpPort: `${baseId}-smtp-port`,
    oauthClientId: `${baseId}-oauth-client-id`,
    oauthClientSecret: `${baseId}-oauth-client-secret`,
  };

  return (
    <form
      onSubmit={handleSubmit}
      noValidate
      className="flex min-h-0 flex-1 flex-col overflow-hidden"
    >
      <DialogBody className="space-y-4">
      {submitError && (
        <Alert variant="destructive">
          <AlertTitle>{t("addAccount.submitErrorTitle")}</AlertTitle>
          <AlertDescription>{submitError}</AlertDescription>
        </Alert>
      )}

      <ProviderPresetGrid
        selectedPresetId={selectedPresetId}
        detectedProviderId={currentDetection?.providerId}
        presetPriority={presetPriority}
        disabled={isCreating}
        onSelectPreset={handleSelectPreset}
      />

      {/* Email Address */}
      <div className="space-y-1.5">
        <label
          htmlFor={fieldIds.email}
          className="block text-xs font-medium text-foreground"
        >
          {t("addAccount.emailLabel")}
        </label>
        <Input
          ref={emailInputRef}
          id={fieldIds.email}
          name="accountEmail"
          type="email"
          value={formState.email}
          onChange={(event) => updateField("email", event.target.value)}
          placeholder={
            selectedPreset?.defaultEmailPlaceholder ??
            t("addAccount.emailPlaceholder")
          }
          disabled={isCreating}
          autoComplete="off"
          spellCheck={false}
          aria-invalid={Boolean(fieldErrors.email)}
          aria-describedby={fieldErrors.email ? `${fieldIds.email}-err` : undefined}
        />
        {fieldErrors.email && (
          <p id={`${fieldIds.email}-err`} role="alert" className="text-xs text-destructive">
            {fieldErrors.email}
          </p>
        )}
      </div>

      {/* Dynamic Supported Auth Mode Selector (WCAG 2.1 AA toggle group) */}
      <fieldset className="space-y-1.5">
        <legend className="text-xs font-medium text-foreground">
          {t("addAccount.authModeLegend")}
        </legend>
        <div className="flex flex-wrap gap-1.5">
          {supportedAuthModes.map((mode) => (
            <AuthModeToggleButton
              key={mode}
              mode={mode}
              isSelected={effectiveAuthMode === mode}
              disabled={isCreating}
              label={getAuthModeChoiceLabel(mode)}
              onClick={() => handleSelectAuthMode(mode)}
            />
          ))}
        </div>
      </fieldset>

      {/* Display Name */}
      <div className="space-y-1.5">
        <label
          htmlFor={fieldIds.displayName}
          className="block text-xs font-medium text-foreground"
        >
          {t("addAccount.displayNameLabel")}
        </label>
        <Input
          id={fieldIds.displayName}
          name="accountDisplayName"
          value={formState.displayName}
          onChange={(event) => updateField("displayName", event.target.value)}
          placeholder={t("addAccount.displayNamePlaceholder")}
          disabled={isCreating}
          autoComplete="off"
          aria-invalid={Boolean(fieldErrors.displayName)}
          aria-describedby={
            fieldErrors.displayName ? `${fieldIds.displayName}-err` : undefined
          }
        />
        {fieldErrors.displayName && (
          <p
            id={`${fieldIds.displayName}-err`}
            role="alert"
            className="text-xs text-destructive"
          >
            {fieldErrors.displayName}
          </p>
        )}
      </div>

      {/* Auth Flow Branch: OAuth2 PKCE vs Password / App Password / Auth Code */}
      {effectiveAuthMode === "oauth2Pkce" ? (
        <OAuthLoginSection
          fieldIds={fieldIds}
          providerId={effectiveProviderId ?? "gmail"}
          emailFallback={formState.email}
          oauthState={oauthState}
          oauthError={oauthError}
          showCustomCredentials={showCustomCredentials}
          clientIdOverride={clientIdOverride}
          clientSecretOverride={clientSecretOverride}
          clientIdInputRef={oauthClientIdInputRef}
          clientSecretInputRef={oauthClientSecretInputRef}
          secretError={fieldErrors.secret}
          isAuthorizing={isAuthorizingOAuth}
          isSubmitting={isCreating}
          onClientIdChange={setClientIdOverride}
          onClientSecretChange={setClientSecretOverride}
          onToggleCustomCredentials={handleToggleCustomCredentials}
          onResetCustomCredentials={handleResetCustomCredentials}
          onStartOAuth={() => void handleStartOAuth()}
          activeAuthUrl={activeAuthUrl}
          onCopyAuthUrl={() => void handleCopyAuthUrl()}
          onReopenAuthUrl={() => void handleReopenAuthUrl()}
          onCancelOAuth={handleCancelOAuth}
        />
      ) : (
        <PasswordCredentialSection
          secretInputId={fieldIds.secret}
          secret={formState.secret}
          secretCopy={secretCopy}
          showHelpGuide={
            !isDetectableEmail(formState.email) || Boolean(effectiveHelpUrl)
          }
          secretError={fieldErrors.secret}
          disabled={isCreating}
          onChangeSecret={(value) => updateField("secret", value)}
          onOpenAuthGuide={() => void handleOpenAuthGuide()}
        />
      )}

      <ConnectionTestBanner
        connectionResult={connectionResult}
        connectionError={connectionError}
      />

      <AdvancedServerFields
        open={advancedOpen}
        onToggleOpen={() => setAdvancedOpen((prev) => !prev)}
        fieldIds={fieldIds}
        authMode={effectiveAuthMode}
        supportedAuthModes={supportedAuthModes}
        imapHost={formState.imapHost}
        imapPort={formState.imapPort}
        smtpHost={formState.smtpHost}
        smtpPort={formState.smtpPort}
        imapPortError={fieldErrors.imapPort}
        smtpPortError={fieldErrors.smtpPort}
        disabled={isCreating}
        onSelectAuthMode={handleSelectAuthMode}
        onChangeField={(field, value) => updateField(field, value)}
      />
      </DialogBody>

      <DialogFooter className="flex-wrap gap-2 sm:justify-between">
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={isTestingConnection || isCreating || isAuthorizingOAuth}
          onClick={() => void handleTestConnection()}
          className="gap-1.5"
          {...testConnIcon.triggerProps}
        >
          {isTestingConnection ? (
            <>
              <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
              {t("addAccount.testingConnection")}
            </>
          ) : (
            <>
              <PlugZapIcon size={14} className="size-3.5" {...testConnIcon.iconProps} />
              {t("addAccount.testConnection")}
            </>
          )}
        </Button>

        <div className="flex items-center gap-2">
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={isCreating}
            onClick={onClose}
          >
            {t("common.cancel")}
          </Button>
          <Button
            type="submit"
            size="sm"
            disabled={isCreating || isAuthorizingOAuth}
          >
            {isCreating ? (
              <>
                <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
                {t("addAccount.submitting")}
              </>
            ) : (
              t("addAccount.submit")
            )}
          </Button>
        </div>
      </DialogFooter>
    </form>
  );
}
