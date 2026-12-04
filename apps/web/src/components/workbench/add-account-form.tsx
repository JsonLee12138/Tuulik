import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type FormEvent,
} from "react";
import {
  CheckCircle2Icon,
  GlobeIcon,
  KeyRoundIcon,
  Loader2Icon,
  PlugZapIcon,
} from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { DialogFooter } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { toast } from "@/components/ui/toast";
import { useDebouncedValue } from "@/hooks/use-debounced-value";
import { getAuthModeLabel, getProviderRegionLabel } from "@/lib/format";
import { cn } from "@/lib/utils";
import {
  isDetectableEmail,
  useCreateAccount,
  useDetectMailProvider,
  useStartOAuthLogin,
  useTestAccountConnection,
} from "@/services/queries/accounts";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import { useTriggerAccountSync } from "@/services/queries/messages";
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

export function AddAccountForm({
  onClose,
  onAccountCreated,
}: AddAccountFormProps) {
  const baseId = useId();
  const { createAccount, isPending: isCreating } = useCreateAccount();
  const { testConnection, isPending: isTestingConnection } =
    useTestAccountConnection();
  const { startOAuthLogin, isPending: isAuthorizingOAuth } =
    useStartOAuthLogin();
  const syncMutation = useTriggerAccountSync();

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

  // Raw token payload lives only in this short-lived ref until encrypted submit/clear/unmount.
  const oauthTokenPayloadRef = useRef<string | null>(null);
  const oauthClientIdInputRef = useRef<HTMLInputElement | null>(null);
  const oauthClientSecretInputRef = useRef<HTMLInputElement | null>(null);
  const submittingRef = useRef(false);
  const lastAppliedSignatureRef = useRef<string | null>(null);
  const userCustomizedDisplayNameRef = useRef(false);
  const userCustomizedServersRef = useRef(false);
  const userSelectedAuthModeRef = useRef(false);

  useEffect(() => {
    return () => {
      oauthTokenPayloadRef.current = null;
    };
  }, []);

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

  const effectiveProviderId =
    effectiveDetection?.providerId ?? activePresetFallback?.providerId;
  const effectiveSetupHint =
    effectiveDetection?.setupHint ?? activePresetFallback?.setupHint;
  const effectiveHelpUrl = getSafeHelpUrl(
    effectiveDetection?.authHelpUrl ?? activePresetFallback?.authHelpUrl ?? null,
  );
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

  const handleSelectPreset = (preset: ProviderPreset) => {
    setSelectedPresetId(preset.providerId);
    setPresetPriority(true);
    userSelectedAuthModeRef.current = false;
    userCustomizedServersRef.current = false;
    clearConnectionFeedback();
    clearEphemeralOAuth();
    setFieldErrors({});
    setSubmitError(null);

    if (preset.providerId === "custom") {
      setAdvancedOpen(true);
    }

    setFormState((prev) => ({
      ...prev,
      displayName: userCustomizedDisplayNameRef.current
        ? prev.displayName
        : preset.title,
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
      errors.email = "请输入有效的邮箱地址（例如 demo@163.com）";
    }
    if (requireDisplayName && formState.displayName.trim().length === 0) {
      errors.displayName = "请输入账号显示名称";
    }
    if (effectiveAuthMode === "oauth2Pkce") {
      if (resolveEffectiveSecret().trim().length === 0) {
        errors.secret =
          "请先点击「使用浏览器授权登录」完成 OAuth2 授权，或切换为应用专用密码";
      }
    } else if (formState.secret.trim().length === 0) {
      errors.secret = `请输入${secretCopy.label}`;
    }

    const imapPort = parseOptionalPort(formState.imapPort);
    if (imapPort !== undefined && Number.isNaN(imapPort)) {
      errors.imapPort = "IMAP 端口需为 1–65535 的整数";
    }
    const smtpPort = parseOptionalPort(formState.smtpPort);
    if (smtpPort !== undefined && Number.isNaN(smtpPort)) {
      errors.smtpPort = "SMTP 端口需为 1–65535 的整数";
    }
    return errors;
  };

  const handleStartOAuth = async () => {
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
        setOauthError("请填写自备 OAuth2 Client ID 后再发起浏览器授权。");
        oauthClientIdInputRef.current?.focus();
        return;
      }
      if (targetProviderId === "gmail" && trimmedClientSecret.length === 0) {
        setOauthError(
          "Google 桌面端自备凭据授权必须填写 OAuth2 Client Secret（每次重试前需重新输入）。",
        );
        oauthClientSecretInputRef.current?.focus();
        return;
      }
    }

    setOauthError(null);
    setSubmitError(null);
    clearConnectionFeedback();

    const tokenBox: { value: string | null } = { value: null };
    try {
      const sanitizedResult = await startOAuthLogin(
        {
          providerId: targetProviderId,
          emailHint: formState.email.trim() || undefined,
          clientIdOverride: trimmedClientId || undefined,
          clientSecretOverride: trimmedClientSecret || undefined,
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
          setOauthError(
            "浏览器授权未返回有效令牌负载，请重新授权或改用客户端授权码。",
          );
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
              : (currentDetection?.displayName ??
                selectedPreset?.title ??
                targetProviderId),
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
          "浏览器 OAuth2 授权未能完成，请重试或改用应用专用密码。",
        ),
      );
    } finally {
      tokenBox.value = null;
    }
  };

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
          "连接测试未能完成，请检查网络、端口与授权凭据。",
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
        title: `已添加邮箱账号：${created.displayName}`,
        description: `${created.email} 的凭据已交由后端主密钥加密存储，正在触发首次同步。`,
      });

      void syncMutation
        .mutateAsync({ accountId: created.id })
        .then((syncResult) => {
          if (syncResult.errors.length > 0) {
            const firstErr = syncResult.errors[0]?.message ?? "部分同步异常";
            toast.add({
              type: "warning",
              title: `${created.displayName} 首次同步存在告警`,
              description: sanitizeCredentialError(
                firstErr,
                undefined,
                "首次同步存在告警，请稍后手动重试",
              ),
            });
          } else {
            toast.add({
              type: "info",
              title: `${created.displayName} 首次同步完成`,
              description: `已拉取 ${syncResult.fetchedMessages} 封邮件并写入本地 FTS5 索引。`,
            });
          }
        })
        .catch((syncError: unknown) => {
          toast.add({
            type: "error",
            title: `${created.displayName} 首次同步失败`,
            description: sanitizeCredentialError(
              syncError,
              undefined,
              "首次同步失败，可稍后点击顶部「同步」重试",
            ),
          });
        });
    } catch (error) {
      setSubmitError(
        sanitizeCredentialError(
          error,
          submittedSecret,
          "添加邮箱账号失败，请检查配置与凭据后重试",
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

  const isDetectingNow =
    !presetPriority &&
    emailDetectable &&
    (normalizedDebouncedEmail !== normalizedEmail ||
      detectionQuery.isPending ||
      detectionQuery.isFetching);

  const canFallbackToAppPassword = supportedAuthModes.includes("appPassword");

  return (
    <form onSubmit={handleSubmit} noValidate className="space-y-4">
      {submitError && (
        <Alert variant="destructive">
          <AlertTitle>添加账号失败</AlertTitle>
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
          邮箱地址
        </label>
        <Input
          id={fieldIds.email}
          name="accountEmail"
          type="email"
          value={formState.email}
          onChange={(event) => updateField("email", event.target.value)}
          placeholder={
            selectedPreset?.defaultEmailPlaceholder ??
            "例如 demo@163.com / name@qq.com / user@gmail.com"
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

      {/* Live Provider Detection Card */}
      {!presetPriority && emailDetectable && (
        <div
          role="status"
          aria-live="polite"
          aria-label="邮局自动识别结果"
          className="rounded-lg border border-border bg-muted/40 p-3 text-xs"
        >
          {isDetectingNow ? (
            <div className="flex items-center gap-2 text-muted-foreground">
              <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
              <span>正在识别邮局配置与协议兼容项...</span>
            </div>
          ) : detectionQuery.error ? (
            <p className="text-destructive">
              {sanitizeCredentialError(
                detectionQuery.error,
                undefined,
                "邮局自动识别失败，可展开高级配置手动填写 IMAP/SMTP 参数。",
              )}
            </p>
          ) : currentDetection ? (
            <div className="space-y-2">
              <div className="flex flex-wrap items-center gap-1.5">
                <CheckCircle2Icon
                  className="size-3.5 shrink-0 text-emerald-600 dark:text-emerald-400"
                  aria-hidden="true"
                />
                <span className="font-semibold text-foreground">
                  {currentDetection.displayName}
                </span>
                <Badge variant="secondary" className="h-4.5 px-1.5 text-[10px]">
                  {getProviderRegionLabel(currentDetection.region)}
                </Badge>
                <Badge variant="outline" className="h-4.5 px-1.5 text-[10px]">
                  推荐：{getAuthModeLabel(currentDetection.recommendedAuth)}
                </Badge>
                {currentDetection.requiresRfc2971Id && (
                  <Badge
                    variant="outline"
                    className="h-4.5 border-amber-500/35 bg-amber-500/10 px-1.5 text-[10px] text-amber-800 dark:text-amber-300"
                  >
                    RFC 2971 ID 兼容
                  </Badge>
                )}
              </div>
              <p className="leading-relaxed text-muted-foreground">
                {currentDetection.setupHint}
              </p>
              <p className="font-mono text-[11px] text-muted-foreground">
                IMAP {currentDetection.imapHost || "自定义"}:{currentDetection.imapPort} · SMTP{" "}
                {currentDetection.smtpHost || "自定义"}:{currentDetection.smtpPort}
              </p>
            </div>
          ) : null}
        </div>
      )}

      {/* Dynamic Supported Auth Mode Selector (WCAG 2.1 AA toggle group) */}
      <fieldset className="space-y-1.5">
        <legend className="text-xs font-medium text-foreground">登录认证方式</legend>
        <div className="flex flex-wrap gap-1.5">
          {supportedAuthModes.map((mode) => {
            const isSelected = effectiveAuthMode === mode;
            const Icon = mode === "oauth2Pkce" ? GlobeIcon : KeyRoundIcon;
            return (
              <button
                key={mode}
                type="button"
                aria-pressed={isSelected}
                disabled={isCreating}
                onClick={() => handleSelectAuthMode(mode)}
                className={cn(
                  "inline-flex items-center gap-1.5 rounded-md border px-2.5 py-1.5 text-xs transition-colors focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:outline-none disabled:opacity-50",
                  isSelected
                    ? "border-foreground bg-muted font-medium text-foreground"
                    : "border-border bg-background text-muted-foreground hover:bg-muted/40 hover:text-foreground",
                )}
              >
                <Icon className="size-3.5 shrink-0" aria-hidden="true" />
                <span>{getAuthModeChoiceLabel(mode)}</span>
              </button>
            );
          })}
        </div>
      </fieldset>

      {/* Display Name */}
      <div className="space-y-1.5">
        <label
          htmlFor={fieldIds.displayName}
          className="block text-xs font-medium text-foreground"
        >
          账号显示名称
        </label>
        <Input
          id={fieldIds.displayName}
          name="accountDisplayName"
          value={formState.displayName}
          onChange={(event) => updateField("displayName", event.target.value)}
          placeholder="例如 网易工作邮箱 / 个人主邮箱"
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
          canFallbackToAppPassword={canFallbackToAppPassword}
          onClientIdChange={setClientIdOverride}
          onClientSecretChange={setClientSecretOverride}
          onToggleCustomCredentials={handleToggleCustomCredentials}
          onResetCustomCredentials={handleResetCustomCredentials}
          onStartOAuth={() => void handleStartOAuth()}
          onFallbackToAppPassword={() => handleSelectAuthMode("appPassword")}
        />
      ) : (
        <PasswordCredentialSection
          secretInputId={fieldIds.secret}
          secret={formState.secret}
          secretCopy={secretCopy}
          effectiveHelpUrl={effectiveHelpUrl}
          secretError={fieldErrors.secret}
          disabled={isCreating}
          onChangeSecret={(value) => updateField("secret", value)}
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

      <DialogFooter className="flex-wrap gap-2 sm:justify-between">
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={isTestingConnection || isCreating || isAuthorizingOAuth}
          onClick={() => void handleTestConnection()}
          className="gap-1.5"
        >
          {isTestingConnection ? (
            <>
              <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
              正在测活...
            </>
          ) : (
            <>
              <PlugZapIcon className="size-3.5" aria-hidden="true" />
              测试连接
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
            取消
          </Button>
          <Button
            type="submit"
            size="sm"
            disabled={isCreating || isAuthorizingOAuth}
          >
            {isCreating ? (
              <>
                <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
                正在加密添加...
              </>
            ) : (
              "确认添加并同步"
            )}
          </Button>
        </div>
      </DialogFooter>
    </form>
  );
}
