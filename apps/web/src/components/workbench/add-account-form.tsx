import { useEffect, useId, useMemo, useRef, useState, type FormEvent } from "react";
import {
  AlertTriangleIcon,
  CheckCircle2Icon,
  ChevronDownIcon,
  ChevronRightIcon,
  ExternalLinkIcon,
  GlobeIcon,
  KeyRoundIcon,
  Loader2Icon,
  PlugZapIcon,
  ShieldCheckIcon,
} from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { DialogFooter } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { toast } from "@/components/ui/toast";
import { useDebouncedValue } from "@/hooks/use-debounced-value";
import {
  formatDateTimeLabel,
  formatLatencyMs,
  getAuthModeLabel,
  getProviderRegionLabel,
} from "@/lib/format";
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
import {
  PROVIDER_QUICK_PRESETS,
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
  const [advancedOpen, setAdvancedOpen] = useState(false);
  const [fieldErrors, setFieldErrors] = useState<AccountFormErrors>({});
  const [submitError, setSubmitError] = useState<string | null>(null);
  const [connectionResult, setConnectionResult] =
    useState<TestAccountConnectionResult | null>(null);
  const [connectionError, setConnectionError] = useState<string | null>(null);

  // Ephemeral OAuth2 PKCE flow state (never persisted to web storage or Query cache)
  const [oauthState, setOauthState] = useState<StartOAuthLoginResult | null>(null);
  const [oauthTokenPayload, setOauthTokenPayload] = useState<string>("");
  const [oauthError, setOauthError] = useState<string | null>(null);
  const [clientIdOverride, setClientIdOverride] = useState("");
  const [clientSecretOverride, setClientSecretOverride] = useState("");

  const submittingRef = useRef(false);
  const lastAppliedSignatureRef = useRef<string | null>(null);
  const userCustomizedDisplayNameRef = useRef(false);
  const userCustomizedAdvancedRef = useRef(false);
  const userSelectedAuthModeRef = useRef(false);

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

  // Apply fresh provider detection to uncustomized fields whenever the email changes.
  useEffect(() => {
    if (!currentDetection) {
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
      const supported = currentDetection.supportedAuthModes;
      const keepAuthMode =
        userSelectedAuthModeRef.current && supported.includes(prev.authMode);
      const nextAuthMode = keepAuthMode
        ? prev.authMode
        : currentDetection.recommendedAuth;

      return {
        ...prev,
        displayName: userCustomizedDisplayNameRef.current
          ? prev.displayName
          : currentDetection.displayName,
        authMode: userCustomizedAdvancedRef.current
          ? prev.authMode
          : nextAuthMode,
        imapHost: userCustomizedAdvancedRef.current
          ? prev.imapHost
          : currentDetection.imapHost,
        imapPort: userCustomizedAdvancedRef.current
          ? prev.imapPort
          : String(currentDetection.imapPort),
        smtpHost: userCustomizedAdvancedRef.current
          ? prev.smtpHost
          : currentDetection.smtpHost,
        smtpPort: userCustomizedAdvancedRef.current
          ? prev.smtpPort
          : String(currentDetection.smtpPort),
      };
    });
  }, [currentDetection, normalizedEmail]);

  const effectiveProviderId =
    currentDetection?.providerId ?? matchingSelectedPreset?.providerId;
  const effectiveSetupHint =
    currentDetection?.setupHint ?? matchingSelectedPreset?.setupHint;
  const effectiveHelpUrl = getSafeHelpUrl(
    currentDetection?.authHelpUrl ?? matchingSelectedPreset?.authHelpUrl ?? null,
  );
  const supportedAuthModes: ReadonlyArray<AccountAuthMode> = useMemo(() => {
    if (currentDetection && currentDetection.supportedAuthModes.length > 0) {
      return currentDetection.supportedAuthModes;
    }
    if (
      matchingSelectedPreset &&
      matchingSelectedPreset.supportedAuthModes.length > 0
    ) {
      return matchingSelectedPreset.supportedAuthModes;
    }
    return ALL_AUTH_MODES;
  }, [currentDetection, matchingSelectedPreset]);

  const clearConnectionFeedback = () => {
    if (connectionResult) {
      setConnectionResult(null);
    }
    if (connectionError) {
      setConnectionError(null);
    }
  };

  const clearEphemeralOAuth = () => {
    setOauthState(null);
    setOauthTokenPayload("");
    setOauthError(null);
    setClientIdOverride("");
    setClientSecretOverride("");
  };

  const handleSelectPreset = (preset: ProviderPreset) => {
    setSelectedPresetId(preset.providerId);
    userSelectedAuthModeRef.current = false;
    userCustomizedAdvancedRef.current = false;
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
      field === "authMode" ||
      field === "imapHost" ||
      field === "imapPort" ||
      field === "smtpHost" ||
      field === "smtpPort"
    ) {
      userCustomizedAdvancedRef.current = true;
    }
    if (field === "email") {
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
    formState.authMode,
    effectiveSetupHint,
  );

  const resolveEffectiveSecret = (): string =>
    formState.authMode === "oauth2Pkce"
      ? oauthTokenPayload || formState.secret
      : formState.secret;

  const validateForAction = (requireDisplayName: boolean): AccountFormErrors => {
    const errors: AccountFormErrors = {};
    if (!isDetectableEmail(formState.email)) {
      errors.email = "请输入有效的邮箱地址（例如 demo@163.com）";
    }
    if (requireDisplayName && formState.displayName.trim().length === 0) {
      errors.displayName = "请输入账号显示名称";
    }
    if (formState.authMode === "oauth2Pkce") {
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
    const enteredClientSecret = clientSecretOverride;
    setOauthError(null);
    setSubmitError(null);
    clearConnectionFeedback();

    try {
      const result = await startOAuthLogin({
        providerId: targetProviderId,
        emailHint: formState.email.trim() || undefined,
        clientIdOverride: clientIdOverride.trim() || undefined,
        clientSecretOverride: enteredClientSecret.trim() || undefined,
      });

      // Immediately clear client secret input regardless of OAuth outcome.
      setClientSecretOverride("");
      setOauthState(result);

      if (result.status === "authorized") {
        const tokenValue =
          result.tokenPayloadJson?.trim() ||
          `oauth2-authorized:${targetProviderId}:${Date.now()}`;
        setOauthTokenPayload(tokenValue);
        setFieldErrors((prev) => {
          if (!prev.secret && !prev.email) {
            return prev;
          }
          const next = { ...prev };
          delete next.secret;
          delete next.email;
          return next;
        });
        if (result.email) {
          const authorizedEmail = result.email;
          setFormState((prev) => ({
            ...prev,
            email: prev.email.trim() ? prev.email : authorizedEmail,
            displayName: prev.displayName.trim()
              ? prev.displayName
              : selectedPreset?.title ??
                (targetProviderId === "outlook" ? "Outlook" : "Gmail"),
          }));
        }
      } else {
        setOauthTokenPayload("");
      }
    } catch (error) {
      setClientSecretOverride("");
      setOauthTokenPayload("");
      setOauthError(
        sanitizeCredentialError(
          error,
          enteredClientSecret,
          "浏览器 OAuth2 授权未能完成，请重试或改用应用专用密码。",
        ),
      );
    }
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
    const useAdvancedValues =
      userCustomizedAdvancedRef.current ||
      isDetectionCurrent ||
      Boolean(matchingSelectedPreset);
    const imapPort = useAdvancedValues
      ? parseOptionalPort(formState.imapPort)
      : undefined;
    const smtpPort = useAdvancedValues
      ? parseOptionalPort(formState.smtpPort)
      : undefined;

    setConnectionResult(null);
    setConnectionError(null);

    try {
      const result = await testConnection({
        email: formState.email.trim(),
        providerId:
          currentDetection?.providerId ?? matchingSelectedPreset?.providerId,
        authMode: formState.authMode,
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
    const useAdvancedValues =
      userCustomizedAdvancedRef.current ||
      isDetectionCurrent ||
      Boolean(matchingSelectedPreset);
    const imapPort = useAdvancedValues
      ? parseOptionalPort(formState.imapPort)
      : undefined;
    const smtpPort = useAdvancedValues
      ? parseOptionalPort(formState.smtpPort)
      : undefined;

    submittingRef.current = true;
    setFieldErrors({});
    setSubmitError(null);

    try {
      const created = await createAccount({
        email: formState.email.trim(),
        displayName: formState.displayName.trim(),
        providerId:
          currentDetection?.providerId ?? matchingSelectedPreset?.providerId,
        authMode: formState.authMode,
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
        secret: submittedSecret,
      });

      // Immediately clear plaintext secret / OAuth payload in state before closing (unmounting).
      setFormState((prev) => ({ ...prev, secret: "" }));
      clearEphemeralOAuth();
      onClose();
      onAccountCreated?.(created);

      toast.add({
        type: "success",
        title: `已添加邮箱账号：${created.displayName}`,
        description: `${created.email} 的凭据已交由后端主密钥加密存储，正在触发首次同步。`,
      });

      // Do NOT capture `submittedSecret` inside async sync callbacks.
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

      {/* Quick Provider Preset Cards */}
      <fieldset className="space-y-1.5">
        <legend className="text-xs font-medium text-foreground">
          选择主流服务商（或直接输入邮箱自动识别）
        </legend>
        <div
          aria-label="主流服务商快捷卡片"
          className="grid grid-cols-2 gap-2 sm:grid-cols-3"
        >
          {PROVIDER_QUICK_PRESETS.map((preset) => {
            const isActive =
              selectedPresetId === preset.providerId ||
              (currentDetection?.providerId === preset.providerId) ||
              (preset.providerId === "netease_163" &&
                Boolean(currentDetection?.providerId.startsWith("netease_")));
            return (
              <button
                key={preset.providerId}
                type="button"
                aria-pressed={isActive}
                disabled={isCreating}
                onClick={() => handleSelectPreset(preset)}
                className={cn(
                  "flex flex-col items-start gap-1 rounded-lg border p-2.5 text-left transition-colors focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:outline-none disabled:opacity-50",
                  isActive
                    ? "border-foreground bg-muted/65 text-foreground"
                    : "border-border bg-background text-muted-foreground hover:bg-muted/35 hover:text-foreground",
                )}
              >
                <div className="flex w-full items-center justify-between gap-1">
                  <span className="truncate text-xs font-semibold text-foreground">
                    {preset.title}
                  </span>
                  <Badge variant="outline" className="h-4 shrink-0 px-1 text-[9px]">
                    {preset.badgeText}
                  </Badge>
                </div>
                <span className="line-clamp-1 text-[10px] text-muted-foreground">
                  {preset.subtitle}
                </span>
              </button>
            );
          })}
        </div>
      </fieldset>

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
      {emailDetectable && (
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

      {/* Dynamic Supported Auth Mode Selector */}
      <fieldset className="space-y-1.5">
        <legend className="text-xs font-medium text-foreground">登录认证方式</legend>
        <div
          role="radiogroup"
          aria-label="登录认证方式"
          className="flex flex-wrap gap-1.5"
        >
          {supportedAuthModes.map((mode) => {
            const isSelected = formState.authMode === mode;
            const Icon = mode === "oauth2Pkce" ? GlobeIcon : KeyRoundIcon;
            return (
              <button
                key={mode}
                type="button"
                role="radio"
                aria-checked={isSelected}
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
      {formState.authMode === "oauth2Pkce" ? (
        <div className="space-y-3 rounded-lg border border-border bg-muted/25 p-3.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="space-y-0.5">
              <p className="text-xs font-semibold text-foreground">
                OAuth2 PKCE 浏览器安全授权
              </p>
              <p className="text-[11px] text-muted-foreground">
                通过系统默认浏览器完成官方授权并由本地 127.0.0.1 临时回调接收令牌，无需输入账户主密码。
              </p>
            </div>
            <Button
              type="button"
              variant={oauthState?.status === "authorized" ? "outline" : "default"}
              size="sm"
              disabled={isAuthorizingOAuth || isCreating}
              onClick={() => void handleStartOAuth()}
              className="h-8 gap-1.5 text-xs"
            >
              {isAuthorizingOAuth ? (
                <>
                  <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
                  等待浏览器完成授权...
                </>
              ) : (
                <>
                  <GlobeIcon className="size-3.5" aria-hidden="true" />
                  {oauthState?.status === "authorized"
                    ? "重新授权登录"
                    : "使用浏览器授权登录"}
                </>
              )}
            </Button>
          </div>

          {oauthError && (
            <Alert variant="destructive" className="py-2">
              <AlertTriangleIcon className="size-4" aria-hidden="true" />
              <AlertTitle className="text-xs font-semibold">OAuth2 授权失败</AlertTitle>
              <AlertDescription className="text-xs">{oauthError}</AlertDescription>
            </Alert>
          )}

          {oauthState?.status === "authorized" && (
            <div
              role="status"
              aria-label="OAuth2 授权状态"
              className="space-y-1 rounded-md border border-emerald-500/35 bg-emerald-500/8 px-3 py-2 text-xs text-emerald-950 dark:border-emerald-400/25 dark:bg-emerald-400/10 dark:text-emerald-100"
            >
              <div className="flex items-center gap-1.5 font-semibold">
                <CheckCircle2Icon className="size-3.5 shrink-0" aria-hidden="true" />
                <span>浏览器授权已就绪</span>
              </div>
              <p className="text-[11px] opacity-90">{oauthState.message}</p>
              <p className="font-mono text-[11px] opacity-85">
                授权账号：{oauthState.email ?? formState.email}
                {oauthState.accessTokenExpiresAt
                  ? ` · 令牌有效期至 ${formatDateTimeLabel(oauthState.accessTokenExpiresAt)}`
                  : ""}
              </p>
            </div>
          )}

          {oauthState?.status === "clientIdRequired" && (
            <div
              role="status"
              aria-label="需要自备 OAuth Client ID"
              className="space-y-3 rounded-md border border-amber-500/35 bg-amber-500/8 p-3 text-xs text-amber-950 dark:border-amber-400/30 dark:bg-amber-400/10 dark:text-amber-100"
            >
              <div className="space-y-1">
                <p className="font-semibold">需要填写自备 OAuth2 Client ID</p>
                <p className="leading-relaxed opacity-90">{oauthState.message}</p>
              </div>

              <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
                <div className="space-y-1">
                  <label
                    htmlFor={fieldIds.oauthClientId}
                    className="block text-[11px] font-medium"
                  >
                    OAuth2 Client ID
                  </label>
                  <Input
                    id={fieldIds.oauthClientId}
                    value={clientIdOverride}
                    onChange={(event) => setClientIdOverride(event.target.value)}
                    placeholder="例如 xxx.apps.googleusercontent.com"
                    autoComplete="off"
                    spellCheck={false}
                    className="h-8 bg-background text-xs text-foreground"
                  />
                </div>
                <div className="space-y-1">
                  <label
                    htmlFor={fieldIds.oauthClientSecret}
                    className="block text-[11px] font-medium"
                  >
                    OAuth2 Client Secret（可选）
                  </label>
                  <Input
                    id={fieldIds.oauthClientSecret}
                    type="password"
                    value={clientSecretOverride}
                    onChange={(event) => setClientSecretOverride(event.target.value)}
                    placeholder="仅桌面应用需要时填写（提交后清空）"
                    autoComplete="new-password"
                    spellCheck={false}
                    className="h-8 bg-background text-xs text-foreground"
                  />
                </div>
              </div>

              <div className="flex flex-wrap items-center gap-2">
                <Button
                  type="button"
                  size="xs"
                  disabled={
                    isAuthorizingOAuth || clientIdOverride.trim().length === 0
                  }
                  onClick={() => void handleStartOAuth()}
                  className="h-7 gap-1 px-2.5 text-[11px]"
                >
                  使用自备凭据重试授权
                </Button>
                {canFallbackToAppPassword && (
                  <Button
                    type="button"
                    variant="outline"
                    size="xs"
                    onClick={() => handleSelectAuthMode("appPassword")}
                    className="h-7 bg-background px-2.5 text-[11px] text-foreground"
                  >
                    改用应用专用密码
                  </Button>
                )}
              </div>
            </div>
          )}

          {(oauthState?.status === "cancelled" || oauthState?.status === "failed") && (
            <Alert
              variant={oauthState.status === "failed" ? "destructive" : "default"}
              className="py-2"
            >
              <AlertTriangleIcon className="size-4" aria-hidden="true" />
              <AlertTitle className="text-xs font-semibold">
                {oauthState.status === "cancelled"
                  ? "浏览器授权已取消"
                  : "OAuth2 授权未成功"}
              </AlertTitle>
              <AlertDescription className="text-xs">
                {oauthState.message}
              </AlertDescription>
            </Alert>
          )}

          {fieldErrors.secret && (
            <p role="alert" className="text-xs text-destructive">
              {fieldErrors.secret}
            </p>
          )}
        </div>
      ) : (
        <div className="space-y-2.5">
          {/* Provider-Specific Guidance + Safe Help Link */}
          <div className="rounded-lg border border-border/80 bg-muted/30 px-3 py-2.5 text-xs">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="font-medium text-foreground">
                {secretCopy.guidanceTitle}
              </span>
              {effectiveHelpUrl && (
                <a
                  href={effectiveHelpUrl}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="inline-flex items-center gap-1 text-[11px] font-medium text-primary underline-offset-4 hover:underline"
                >
                  <span>获取授权码指引</span>
                  <ExternalLinkIcon className="size-3" aria-hidden="true" />
                </a>
              )}
            </div>
            <p className="mt-1 leading-relaxed text-muted-foreground">
              {secretCopy.guidanceText}
            </p>
          </div>

          {/* Auth Secret (Zero Plaintext Red Line) */}
          <div className="space-y-1.5">
            <label
              htmlFor={fieldIds.secret}
              className="block text-xs font-medium text-foreground"
            >
              {secretCopy.label}
            </label>
            <Input
              id={fieldIds.secret}
              name="accountSecret"
              type="password"
              value={formState.secret}
              onChange={(event) => updateField("secret", event.target.value)}
              placeholder={secretCopy.placeholder}
              disabled={isCreating}
              autoComplete="new-password"
              autoCapitalize="off"
              autoCorrect="off"
              spellCheck={false}
              aria-invalid={Boolean(fieldErrors.secret)}
              aria-describedby={
                fieldErrors.secret ? `${fieldIds.secret}-err` : undefined
              }
            />
            {fieldErrors.secret && (
              <p
                id={`${fieldIds.secret}-err`}
                role="alert"
                className="text-xs text-destructive"
              >
                {fieldErrors.secret}
              </p>
            )}
            <p className="flex items-center gap-1 text-[11px] text-muted-foreground">
              <ShieldCheckIcon className="size-3 shrink-0" aria-hidden="true" />
              零明文留存：提交成功后立即清空输入框，前端不写入任何本地存储。
            </p>
          </div>
        </div>
      )}

      {/* Pre-Save Connection Test Result */}
      {(connectionResult || connectionError) && (
        <div
          role="status"
          aria-live="polite"
          aria-label="连接测试结果"
          className={cn(
            "space-y-2 rounded-lg border p-3 text-xs",
            connectionError || !connectionResult?.ok
              ? "border-destructive/40 bg-destructive/8 text-destructive"
              : "border-emerald-500/35 bg-emerald-500/8 text-emerald-950 dark:border-emerald-400/25 dark:bg-emerald-400/10 dark:text-emerald-100",
          )}
        >
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="flex items-center gap-1.5 font-semibold">
              {connectionError || !connectionResult?.ok ? (
                <AlertTriangleIcon className="size-3.5 shrink-0" aria-hidden="true" />
              ) : (
                <CheckCircle2Icon className="size-3.5 shrink-0" aria-hidden="true" />
              )}
              <span>
                {connectionError || !connectionResult?.ok
                  ? "连接测试未通过"
                  : "IMAP / SMTP 连接测试通过"}
              </span>
            </span>

            {connectionResult?.imapLatencyMs != null && (
              <Badge variant="outline" className="h-4.5 px-1.5 text-[10px] tabular-nums">
                {formatLatencyMs(connectionResult.imapLatencyMs)}
              </Badge>
            )}
          </div>

          <p className="leading-relaxed">
            {connectionError ?? connectionResult?.message}
          </p>

          {connectionResult && connectionResult.detectedCapabilities.length > 0 && (
            <div className="flex flex-wrap items-center gap-1">
              {connectionResult.detectedCapabilities.map((cap) => (
                <Badge
                  key={cap}
                  variant="secondary"
                  className="h-4.5 rounded-sm px-1.5 font-mono text-[10px]"
                >
                  {cap}
                </Badge>
              ))}
            </div>
          )}
        </div>
      )}

      {/* Collapsible Advanced Configuration */}
      <div className="rounded-lg border border-border/80">
        <button
          type="button"
          aria-expanded={advancedOpen}
          onClick={() => setAdvancedOpen((prev) => !prev)}
          className="flex w-full items-center justify-between px-3 py-2 text-left text-xs font-medium text-foreground hover:bg-muted/40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
        >
          <span>高级配置（认证模式与自定义 IMAP / SMTP）</span>
          {advancedOpen ? (
            <ChevronDownIcon className="size-3.5 text-muted-foreground" aria-hidden="true" />
          ) : (
            <ChevronRightIcon className="size-3.5 text-muted-foreground" aria-hidden="true" />
          )}
        </button>

        {advancedOpen && (
          <div className="space-y-3 border-t border-border/80 p-3">
            <div className="space-y-1.5">
              <label
                htmlFor={fieldIds.authMode}
                className="block text-xs font-medium text-foreground"
              >
                认证方式
              </label>
              <div className="relative">
                <select
                  id={fieldIds.authMode}
                  name="accountAuthMode"
                  value={formState.authMode}
                  onChange={(event) =>
                    handleSelectAuthMode(event.target.value as AccountAuthMode)
                  }
                  disabled={isCreating}
                  className="h-8 w-full min-w-0 appearance-none rounded-lg border border-input bg-transparent py-1 pr-8 pl-2.5 text-xs text-foreground outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 disabled:opacity-50 dark:bg-input/30"
                >
                  {supportedAuthModes.map((mode) => (
                    <option key={mode} value={mode}>
                      {getAuthModeLabel(mode)}
                    </option>
                  ))}
                </select>
                <ChevronDownIcon
                  className="pointer-events-none absolute top-1/2 right-2.5 size-3.5 -translate-y-1/2 text-muted-foreground"
                  aria-hidden="true"
                />
              </div>
            </div>

            <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
              <div className="space-y-1.5 sm:col-span-2">
                <label
                  htmlFor={fieldIds.imapHost}
                  className="block text-xs font-medium text-foreground"
                >
                  IMAP 主机
                </label>
                <Input
                  id={fieldIds.imapHost}
                  name="imapHost"
                  value={formState.imapHost}
                  onChange={(event) => updateField("imapHost", event.target.value)}
                  placeholder="例如 imap.163.com"
                  disabled={isCreating}
                  spellCheck={false}
                  className="h-8 text-xs"
                />
              </div>
              <div className="space-y-1.5">
                <label
                  htmlFor={fieldIds.imapPort}
                  className="block text-xs font-medium text-foreground"
                >
                  IMAP 端口
                </label>
                <Input
                  id={fieldIds.imapPort}
                  name="imapPort"
                  inputMode="numeric"
                  value={formState.imapPort}
                  onChange={(event) => updateField("imapPort", event.target.value)}
                  placeholder="993"
                  disabled={isCreating}
                  aria-invalid={Boolean(fieldErrors.imapPort)}
                  aria-describedby={
                    fieldErrors.imapPort ? `${fieldIds.imapPort}-err` : undefined
                  }
                  className="h-8 text-xs"
                />
                {fieldErrors.imapPort && (
                  <p
                    id={`${fieldIds.imapPort}-err`}
                    role="alert"
                    className="text-[11px] text-destructive"
                  >
                    {fieldErrors.imapPort}
                  </p>
                )}
              </div>
            </div>

            <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
              <div className="space-y-1.5 sm:col-span-2">
                <label
                  htmlFor={fieldIds.smtpHost}
                  className="block text-xs font-medium text-foreground"
                >
                  SMTP 主机
                </label>
                <Input
                  id={fieldIds.smtpHost}
                  name="smtpHost"
                  value={formState.smtpHost}
                  onChange={(event) => updateField("smtpHost", event.target.value)}
                  placeholder="例如 smtp.163.com"
                  disabled={isCreating}
                  spellCheck={false}
                  className="h-8 text-xs"
                />
              </div>
              <div className="space-y-1.5">
                <label
                  htmlFor={fieldIds.smtpPort}
                  className="block text-xs font-medium text-foreground"
                >
                  SMTP 端口
                </label>
                <Input
                  id={fieldIds.smtpPort}
                  name="smtpPort"
                  inputMode="numeric"
                  value={formState.smtpPort}
                  onChange={(event) => updateField("smtpPort", event.target.value)}
                  placeholder="465"
                  disabled={isCreating}
                  aria-invalid={Boolean(fieldErrors.smtpPort)}
                  aria-describedby={
                    fieldErrors.smtpPort ? `${fieldIds.smtpPort}-err` : undefined
                  }
                  className="h-8 text-xs"
                />
                {fieldErrors.smtpPort && (
                  <p
                    id={`${fieldIds.smtpPort}-err`}
                    role="alert"
                    className="text-[11px] text-destructive"
                  >
                    {fieldErrors.smtpPort}
                  </p>
                )}
              </div>
            </div>
          </div>
        )}
      </div>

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
