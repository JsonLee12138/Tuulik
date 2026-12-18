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
import {
  AlertTriangleIcon,
  KeyRoundIcon as StaticKeyRoundIcon,
  Loader2Icon,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { toast } from "@/components/ui/toast";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import {
  consumePendingReauthorizeRequest,
  subscribeOAuthUrlReady,
  subscribeReauthorizeAccountRequested,
} from "@/hooks/use-daemon-events";
import { getProviderLabel } from "@/lib/format";
import { cn } from "@/lib/utils";
import {
  useCancelOAuthLogin,
  useDetectMailProvider,
  useReauthorizeAccount,
  useStartOAuthLogin,
  useTestAccountConnection,
} from "@/services/queries/accounts";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import { useAccounts } from "@/services/queries/workbench";
import type {
  AccountAuthMode,
  AccountSummary,
  StartOAuthLoginResult,
  TestAccountConnectionResult,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import { AdvancedServerFields } from "./advanced-server-fields";
import { ConnectionTestBanner } from "./connection-test-banner";
import { OAuthLoginSection } from "./oauth-login-section";
import { PasswordCredentialSection } from "./password-credential-section";
import {
  getAuthModeChoiceLabel,
  getProviderPresetById,
  getSafeHelpUrl,
  getSecretFieldCopy,
} from "./provider-presets";

type SanitizedOAuthState = Omit<StartOAuthLoginResult, "tokenPayloadJson">;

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
  const num = Number(trimmed);
  if (!Number.isInteger(num) || num < 1 || num > 65535) {
    return Number.NaN;
  }
  return num;
}

export interface ReauthorizeAccountDialogProps {
  account: AccountSummary | null;
  reason?: string | null;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onReauthorized?: (account: AccountSummary) => void;
}

function ReauthModeToggleButton({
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

function ReauthorizeAccountDialogForm({
  account,
  reason,
  open,
  onOpenChange,
  onReauthorized,
}: {
  account: AccountSummary;
  reason?: string | null;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onReauthorized?: (account: AccountSummary) => void;
}) {
  const { t } = useTranslation("dialogs");
  const baseId = useId();
  const transport = useTuulikTransport();
  const { reauthorizeAccount, isPending: isSaving } = useReauthorizeAccount();
  const { testConnection, isPending: isTesting } = useTestAccountConnection();
  const { startOAuthLogin, isPending: isAuthorizingOAuth } = useStartOAuthLogin();
  const cancelOAuthMutation = useCancelOAuthLogin();
  const testConnIcon = useAnimatedIcon({
    initial: true,
    hover: true,
    enabled: !(isTesting || isSaving || isAuthorizingOAuth),
  });

  const detectionQuery = useDetectMailProvider(
    account.email,
    open && Boolean(account.email),
    account.providerId,
  );
  const detection = detectionQuery.data ?? null;
  const effectiveProviderId =
    account.providerId || detection?.providerId || "custom";
  const preset = getProviderPresetById(effectiveProviderId);

  const supportedAuthModes = useMemo<ReadonlyArray<AccountAuthMode>>(() => {
    if (detection && detection.supportedAuthModes.length > 0) {
      return detection.supportedAuthModes;
    }
    if (preset && preset.supportedAuthModes.length > 0) {
      return preset.supportedAuthModes;
    }
    return ALL_AUTH_MODES;
  }, [detection, preset]);

  const defaultAuthMode: AccountAuthMode = useMemo(() => {
    if (account.authMode && supportedAuthModes.includes(account.authMode)) {
      return account.authMode;
    }
    const candidate =
      detection?.recommendedAuth ?? preset?.recommendedAuth ?? supportedAuthModes[0];
    return candidate && supportedAuthModes.includes(candidate)
      ? candidate
      : (supportedAuthModes[0] ?? "appPassword");
  }, [account.authMode, detection, preset, supportedAuthModes]);

  const defaultImapHost =
    account.imapHost || detection?.imapHost || preset?.imapHost || "";
  const defaultImapPort =
    account.imapPort ?? detection?.imapPort ?? preset?.imapPort;
  const defaultSmtpHost =
    account.smtpHost || detection?.smtpHost || preset?.smtpHost || "";
  const defaultSmtpPort =
    account.smtpPort ?? detection?.smtpPort ?? preset?.smtpPort;

  const [selectedAuthMode, setSelectedAuthMode] = useState<AccountAuthMode | null>(
    null,
  );
  const effectiveAuthMode: AccountAuthMode =
    selectedAuthMode && supportedAuthModes.includes(selectedAuthMode)
      ? selectedAuthMode
      : defaultAuthMode;

  const [secret, setSecret] = useState("");
  const [imapHost, setImapHost] = useState("");
  const [imapPort, setImapPort] = useState("");
  const [smtpHost, setSmtpHost] = useState("");
  const [smtpPort, setSmtpPort] = useState("");
  const [advancedOpen, setAdvancedOpen] = useState(false);

  const [oauthState, setOauthState] = useState<SanitizedOAuthState | null>(null);
  const [oauthError, setOauthError] = useState<string | null>(null);
  const [showCustomCredentials, setShowCustomCredentials] = useState(false);
  const [clientIdOverride, setClientIdOverride] = useState("");
  const [clientSecretOverride, setClientSecretOverride] = useState("");
  const [activeAuthUrl, setActiveAuthUrl] = useState<string | null>(null);

  const [connectionResult, setConnectionResult] =
    useState<TestAccountConnectionResult | null>(null);
  const [connectionError, setConnectionError] = useState<string | null>(null);
  const [submitError, setSubmitError] = useState<string | null>(null);
  const [secretError, setSecretError] = useState<string | undefined>(undefined);
  const [imapPortError, setImapPortError] = useState<string | undefined>(
    undefined,
  );
  const [smtpPortError, setSmtpPortError] = useState<string | undefined>(
    undefined,
  );

  const oauthTokenPayloadRef = useRef<string | null>(null);
  const activeOAuthSessionIdRef = useRef<string | null>(null);
  const pendingAutoCopyAuthUrlRef = useRef(false);
  const oauthClientIdInputRef = useRef<HTMLInputElement | null>(null);
  const oauthClientSecretInputRef = useRef<HTMLInputElement | null>(null);

  const copyTextToClipboard = useCallback(
    async (url: string) => {
      try {
        await navigator.clipboard.writeText(url);
        toast.add({
          type: "success",
          title: t("addAccount.oauth.authUrlCopied"),
        });
      } catch {
        // Ignore clipboard failures cleanly.
      }
    },
    [t],
  );

  const resetEphemeralState = useCallback(() => {
    oauthTokenPayloadRef.current = null;
    pendingAutoCopyAuthUrlRef.current = false;
    const sid = activeOAuthSessionIdRef.current;
    activeOAuthSessionIdRef.current = null;
    if (sid && transport.cancelOAuthLogin) {
      void transport.cancelOAuthLogin({ sessionId: sid }).catch(() => {});
    }
    setSelectedAuthMode(null);
    setSecret("");
    setImapHost("");
    setImapPort("");
    setSmtpHost("");
    setSmtpPort("");
    setAdvancedOpen(false);
    setOauthState(null);
    setOauthError(null);
    setShowCustomCredentials(false);
    setClientIdOverride("");
    setClientSecretOverride("");
    setActiveAuthUrl(null);
    setConnectionResult(null);
    setConnectionError(null);
    setSubmitError(null);
    setSecretError(undefined);
    setImapPortError(undefined);
    setSmtpPortError(undefined);
  }, [transport]);

  const handleDialogOpenChange = useCallback(
    (nextOpen: boolean) => {
      if (!nextOpen) {
        resetEphemeralState();
      }
      onOpenChange(nextOpen);
    },
    [onOpenChange, resetEphemeralState],
  );

  useEffect(() => {
    return () => {
      pendingAutoCopyAuthUrlRef.current = false;
      const sid = activeOAuthSessionIdRef.current;
      activeOAuthSessionIdRef.current = null;
      if (sid && transport.cancelOAuthLogin) {
        void transport.cancelOAuthLogin({ sessionId: sid }).catch(() => {});
      }
    };
  }, [transport]);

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

  const secretCopy = getSecretFieldCopy(
    effectiveProviderId,
    effectiveAuthMode,
    detection?.setupHint,
  );

  const effectiveHelpUrl = getSafeHelpUrl(
    effectiveAuthMode === "oauth2Pkce"
      ? (detection?.oauthHelpUrl ??
          preset?.oauthHelpUrl ??
          detection?.authHelpUrl ??
          preset?.authHelpUrl ??
          null)
      : (detection?.authHelpUrl ?? preset?.authHelpUrl ?? null),
  );

  const handleOpenAuthGuide = useCallback(async () => {
    if (!effectiveHelpUrl) {
      toast.add({
        type: "info",
        title: t("addAccount.authGuideUnavailableTitle"),
        description: t("addAccount.authGuideUnavailableDescription"),
      });
      return;
    }
    try {
      if (transport.openExternalUrl) {
        await transport.openExternalUrl(effectiveHelpUrl);
      } else if (typeof window !== "undefined") {
        window.open(effectiveHelpUrl, "_blank", "noopener,noreferrer");
      }
    } catch {
      // Ignore external link error cleanly.
    }
  }, [effectiveHelpUrl, t, transport]);

  const handleStartOAuth = useCallback(
    async (options?: { openBrowser?: boolean; autoCopyUrl?: boolean }) => {
      if (!account || isAuthorizingOAuth || isSaving) {
        return;
      }
      const targetProviderId = effectiveProviderId;
      const trimmedClientId = clientIdOverride.trim();
      const enteredSecret = clientSecretOverride;
      const trimmedSecret = enteredSecret.trim();

      if (showCustomCredentials && (trimmedClientId.length > 0 || trimmedSecret.length > 0)) {
        if (trimmedClientId.length === 0) {
          setOauthError(t("addAccount.oauthClientIdRequired"));
          oauthClientIdInputRef.current?.focus();
          return;
        }
        if (targetProviderId === "gmail" && trimmedSecret.length === 0) {
          setOauthError(t("addAccount.oauthClientSecretRequired"));
          oauthClientSecretInputRef.current?.focus();
          return;
        }
      }

      setOauthError(null);
      setSubmitError(null);
      setSecretError(undefined);
      setConnectionResult(null);
      setConnectionError(null);

      const tokenBox: { value: string | null } = { value: null };
      const sessionId =
        typeof crypto !== "undefined" && typeof crypto.randomUUID === "function"
          ? crypto.randomUUID()
          : `reauth-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
      activeOAuthSessionIdRef.current = sessionId;
      pendingAutoCopyAuthUrlRef.current = Boolean(options?.autoCopyUrl);
      setActiveAuthUrl(null);

      try {
        const result = await startOAuthLogin(
          {
            accountId: account.id,
            providerId: targetProviderId,
            emailHint: account.email,
            clientIdOverride: trimmedClientId || undefined,
            clientSecretOverride: trimmedSecret || undefined,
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

      if (result.status === "authorized") {
        const tokenValue = tokenBox.value?.trim() ?? "";
        if (!tokenValue) {
          oauthTokenPayloadRef.current = null;
          setOauthState(null);
          setOauthError(t("addAccount.oauthMissingToken"));
          return;
        }
        oauthTokenPayloadRef.current = tokenValue;
        setOauthState({
          status: result.status,
          email: result.email,
          accessTokenExpiresAt: result.accessTokenExpiresAt,
          message: result.message,
        });
      } else {
        oauthTokenPayloadRef.current = null;
        if (result.status === "clientIdRequired" || trimmedClientId.length > 0) {
          setShowCustomCredentials(true);
        }
        setOauthState({
          status: result.status,
          email: result.email,
          accessTokenExpiresAt: result.accessTokenExpiresAt,
          message: result.message,
        });
      }
    } catch (error) {
      setClientSecretOverride("");
      oauthTokenPayloadRef.current = null;
      setOauthState(null);
      setOauthError(
        sanitizeCredentialError(
          error,
          enteredSecret,
          t("addAccount.oauthFailed"),
        ),
      );
    } finally {
      pendingAutoCopyAuthUrlRef.current = false;
      activeOAuthSessionIdRef.current = null;
      setActiveAuthUrl(null);
      tokenBox.value = null;
    }
    },
    [
      account,
      clientIdOverride,
      clientSecretOverride,
      effectiveProviderId,
      isAuthorizingOAuth,
      isSaving,
      showCustomCredentials,
      startOAuthLogin,
      t,
    ],
  );

  const handleCopyAuthUrl = useCallback(async () => {
    if (activeAuthUrl) {
      await copyTextToClipboard(activeAuthUrl);
      return;
    }
    if (!isAuthorizingOAuth) {
      await handleStartOAuth({ openBrowser: false, autoCopyUrl: true });
    }
  }, [activeAuthUrl, copyTextToClipboard, handleStartOAuth, isAuthorizingOAuth]);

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
      // Ignore browser reopen failures cleanly.
    }
  }, [activeAuthUrl, transport]);

  const handleCancelOAuth = useCallback(() => {
    const sid = activeOAuthSessionIdRef.current;
    if (sid) {
      cancelOAuthMutation.mutate({ sessionId: sid });
    }
  }, [cancelOAuthMutation]);

  const resolveEffectiveSecret = () =>
    effectiveAuthMode === "oauth2Pkce"
      ? (oauthTokenPayloadRef.current ?? "")
      : secret;

  const validateFields = (): boolean => {
    const activeSecret = resolveEffectiveSecret();
    let ok = true;
    if (!activeSecret.trim()) {
      setSecretError(
        effectiveAuthMode === "oauth2Pkce"
          ? t("reauthorize.oauthRequired")
          : t("reauthorize.secretRequired"),
      );
      ok = false;
    } else {
      setSecretError(undefined);
    }

    const parsedImap = parseOptionalPort(imapPort);
    if (parsedImap !== undefined && Number.isNaN(parsedImap)) {
      setImapPortError(t("reauthorize.imapPortInvalid"));
      setAdvancedOpen(true);
      ok = false;
    } else {
      setImapPortError(undefined);
    }

    const parsedSmtp = parseOptionalPort(smtpPort);
    if (parsedSmtp !== undefined && Number.isNaN(parsedSmtp)) {
      setSmtpPortError(t("reauthorize.smtpPortInvalid"));
      setAdvancedOpen(true);
      ok = false;
    } else {
      setSmtpPortError(undefined);
    }
    return ok;
  };

  const handleTestConnection = async () => {
    if (!account || isTesting || isSaving) {
      return;
    }
    if (!validateFields()) {
      return;
    }
    const activeSecret = resolveEffectiveSecret();
    setConnectionResult(null);
    setConnectionError(null);
    const parsedImap = parseOptionalPort(imapPort);
    const parsedSmtp = parseOptionalPort(smtpPort);
    try {
      const res = await testConnection({
        email: account.email,
        providerId: effectiveProviderId,
        authMode: effectiveAuthMode,
        imapHost: imapHost.trim() || defaultImapHost || undefined,
        imapPort:
          parsedImap !== undefined && !Number.isNaN(parsedImap)
            ? parsedImap
            : defaultImapPort,
        smtpHost: smtpHost.trim() || defaultSmtpHost || undefined,
        smtpPort:
          parsedSmtp !== undefined && !Number.isNaN(parsedSmtp)
            ? parsedSmtp
            : defaultSmtpPort,
        secret: activeSecret,
      });
      setConnectionResult(res);
    } catch (error) {
      setConnectionError(
        sanitizeCredentialError(
          error,
          activeSecret,
          t("reauthorize.testFailedFallback"),
        ),
      );
    }
  };

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!account || isSaving) {
      return;
    }
    if (!validateFields()) {
      return;
    }
    const submittedSecret = resolveEffectiveSecret();
    const parsedImap = parseOptionalPort(imapPort);
    const parsedSmtp = parseOptionalPort(smtpPort);
    setSubmitError(null);

    try {
      const updated = await reauthorizeAccount({
        accountId: account.id,
        authMode: effectiveAuthMode,
        secret: submittedSecret,
        imapHost: imapHost.trim() || undefined,
        imapPort:
          parsedImap !== undefined && !Number.isNaN(parsedImap)
            ? parsedImap
            : undefined,
        smtpHost: smtpHost.trim() || undefined,
        smtpPort:
          parsedSmtp !== undefined && !Number.isNaN(parsedSmtp)
            ? parsedSmtp
            : undefined,
      });

      resetEphemeralState();
      onOpenChange(false);
      onReauthorized?.(updated);

      void transport.triggerAccountSync({ accountId: updated.id }).catch(() => {});

      toast.add({
        type: "success",
        title: t("reauthorize.toastSuccessTitle", {
          name: updated.displayName,
        }),
        description: t("reauthorize.toastSuccessDesc", { email: updated.email }),
      });
    } catch (error) {
      setSubmitError(
        sanitizeCredentialError(
          error,
          submittedSecret,
          t("reauthorize.submitErrorFallback"),
        ),
      );
    }
  };

  const fieldIds = {
    secret: `${baseId}-secret`,
    authMode: `${baseId}-auth-mode`,
    imapHost: `${baseId}-imap-host`,
    imapPort: `${baseId}-imap-port`,
    smtpHost: `${baseId}-smtp-host`,
    smtpPort: `${baseId}-smtp-port`,
    oauthClientId: `${baseId}-oauth-client-id`,
    oauthClientSecret: `${baseId}-oauth-client-secret`,
  };

  const expiredMessage = reason?.trim() || account.lastError?.trim() || null;

  return (
    <form
      onSubmit={handleSubmit}
      noValidate
      className="flex min-h-0 flex-1 flex-col overflow-hidden"
    >
            <DialogBody className="space-y-4">
              {submitError && (
                <Alert variant="destructive">
                  <AlertTitle>{t("reauthorize.submitErrorTitle")}</AlertTitle>
                  <AlertDescription>{submitError}</AlertDescription>
                </Alert>
              )}

              <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border bg-muted/25 px-3 py-2.5">
                <div className="min-w-0">
                  <p className="truncate text-xs font-semibold text-foreground">
                    {account.displayName}
                  </p>
                  <code className="block truncate font-mono text-[11px] text-muted-foreground">
                    {account.email}
                  </code>
                </div>
                <Badge variant="secondary" className="text-[10px]">
                  {getProviderLabel(account.providerId)}
                </Badge>
              </div>

              {expiredMessage && (
                <Alert variant="destructive" className="py-2">
                  <AlertTriangleIcon className="size-4" aria-hidden="true" />
                  <AlertTitle className="text-xs font-semibold">
                    {t("reauthorize.expiredReasonTitle")}
                  </AlertTitle>
                  <AlertDescription className="text-xs">
                    {expiredMessage}
                  </AlertDescription>
                </Alert>
              )}

              {supportedAuthModes.length > 1 && (
                <fieldset className="space-y-1.5">
                  <legend className="text-xs font-medium text-foreground">
                    {t("addAccount.authModeLegend")}
                  </legend>
                  <div className="flex flex-wrap gap-1.5">
                    {supportedAuthModes.map((mode) => (
                      <ReauthModeToggleButton
                        key={mode}
                        mode={mode}
                        isSelected={effectiveAuthMode === mode}
                        disabled={isSaving || isAuthorizingOAuth}
                        label={getAuthModeChoiceLabel(mode)}
                        onClick={() => {
                          setSelectedAuthMode(mode);
                          setSecretError(undefined);
                          setConnectionResult(null);
                          setConnectionError(null);
                        }}
                      />
                    ))}
                  </div>
                </fieldset>
              )}

              {effectiveAuthMode === "oauth2Pkce" ? (
                <OAuthLoginSection
                  fieldIds={fieldIds}
                  providerId={effectiveProviderId}
                  emailFallback={account.email}
                  oauthState={oauthState}
                  oauthError={oauthError}
                  showCustomCredentials={showCustomCredentials}
                  clientIdOverride={clientIdOverride}
                  clientSecretOverride={clientSecretOverride}
                  clientIdInputRef={oauthClientIdInputRef}
                  clientSecretInputRef={oauthClientSecretInputRef}
                  secretError={secretError}
                  isAuthorizing={isAuthorizingOAuth}
                  isSubmitting={isSaving}
                  onClientIdChange={setClientIdOverride}
                  onClientSecretChange={setClientSecretOverride}
                  onToggleCustomCredentials={() =>
                    setShowCustomCredentials((prev) => {
                      const next = !prev;
                      if (!next) {
                        setClientSecretOverride("");
                        setOauthError(null);
                      }
                      return next;
                    })
                  }
                  onResetCustomCredentials={() => {
                    oauthTokenPayloadRef.current = null;
                    setOauthState(null);
                    setOauthError(null);
                    setShowCustomCredentials(false);
                    setClientIdOverride("");
                    setClientSecretOverride("");
                  }}
                  onStartOAuth={() => void handleStartOAuth()}
                  activeAuthUrl={activeAuthUrl}
                  onCopyAuthUrl={() => void handleCopyAuthUrl()}
                  onReopenAuthUrl={() => void handleReopenAuthUrl()}
                  onCancelOAuth={handleCancelOAuth}
                />
              ) : (
                <PasswordCredentialSection
                  secretInputId={fieldIds.secret}
                  secret={secret}
                  secretCopy={secretCopy}
                  showHelpGuide={Boolean(effectiveHelpUrl)}
                  secretError={secretError}
                  disabled={isSaving}
                  onChangeSecret={(val) => {
                    setSecret(val);
                    setSecretError(undefined);
                    setConnectionResult(null);
                    setConnectionError(null);
                  }}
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
                imapHost={imapHost || defaultImapHost}
                imapPort={
                  imapPort || (defaultImapPort ? String(defaultImapPort) : "")
                }
                smtpHost={smtpHost || defaultSmtpHost}
                smtpPort={
                  smtpPort || (defaultSmtpPort ? String(defaultSmtpPort) : "")
                }
                imapPortError={imapPortError}
                smtpPortError={smtpPortError}
                disabled={isSaving}
                onSelectAuthMode={(mode) => setSelectedAuthMode(mode)}
                onChangeField={(field, val) => {
                  if (field === "imapHost") setImapHost(val);
                  if (field === "imapPort") setImapPort(val);
                  if (field === "smtpHost") setSmtpHost(val);
                  if (field === "smtpPort") setSmtpPort(val);
                }}
              />
            </DialogBody>

            <DialogFooter className="flex-wrap gap-2 sm:justify-between">
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={isTesting || isSaving || isAuthorizingOAuth}
                onClick={() => void handleTestConnection()}
                className="gap-1.5"
                {...testConnIcon.triggerProps}
              >
                {isTesting ? (
                  <Loader2Icon
                    className="size-3.5 animate-spin"
                    aria-hidden="true"
                  />
                ) : (
                  <PlugZapIcon size={14} className="size-3.5" {...testConnIcon.iconProps} />
                )}
                <span>
                  {isTesting
                    ? t("reauthorize.testingConnection")
                    : t("reauthorize.testConnection")}
                </span>
              </Button>

              <div className="flex items-center gap-2">
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  disabled={isSaving}
                  onClick={() => handleDialogOpenChange(false)}
                >
                  {t("reauthorize.cancelButton")}
                </Button>
                <Button type="submit" size="sm" disabled={isSaving}>
                  {isSaving ? (
                    <>
                      <Loader2Icon
                        className="size-3.5 animate-spin"
                        aria-hidden="true"
                      />
                      <span>{t("reauthorize.submittingButton")}</span>
                    </>
                  ) : (
                    <span>{t("reauthorize.submitButton")}</span>
                  )}
                </Button>
              </div>
            </DialogFooter>
          </form>
  );
}

export function ReauthorizeAccountDialog({
  account,
  reason,
  open,
  onOpenChange,
  onReauthorized,
}: ReauthorizeAccountDialogProps) {
  const { t } = useTranslation("dialogs");

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-lg">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2 text-base">
            <StaticKeyRoundIcon className="size-4 text-primary" aria-hidden="true" />
            <span>{t("reauthorize.title")}</span>
          </DialogTitle>
          <DialogDescription className="text-xs">
            {t("reauthorize.description")}
          </DialogDescription>
        </DialogHeader>

        {account && (
          <ReauthorizeAccountDialogForm
            key={`${account.id}-${open ? "open" : "closed"}`}
            account={account}
            reason={reason}
            open={open}
            onOpenChange={onOpenChange}
            onReauthorized={onReauthorized}
          />
        )}
      </DialogContent>
    </Dialog>
  );
}

export function GlobalReauthorizeDialogHost() {
  const accountsQuery = useAccounts();
  const [request, setRequest] = useState<{
    accountId: string;
    reason?: string | null;
  } | null>(() => consumePendingReauthorizeRequest());

  useEffect(() => {
    const unsubscribe = subscribeReauthorizeAccountRequested((req) => {
      setRequest(req);
    });
    return unsubscribe;
  }, []);

  const targetAccount = useMemo(() => {
    if (!request) {
      return null;
    }
    return (
      (accountsQuery.data ?? []).find((acc) => acc.id === request.accountId) ??
      null
    );
  }, [accountsQuery.data, request]);

  return (
    <ReauthorizeAccountDialog
      account={targetAccount}
      reason={request?.reason}
      open={Boolean(request && targetAccount)}
      onOpenChange={(open) => {
        if (!open) {
          setRequest(null);
        }
      }}
    />
  );
}
