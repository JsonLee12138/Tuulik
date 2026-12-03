import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import {
  CheckCircle2Icon,
  ChevronDownIcon,
  ChevronRightIcon,
  Loader2Icon,
  MailPlusIcon,
  ShieldCheckIcon,
} from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { toast } from "@/components/ui/toast";
import { useDebouncedValue } from "@/hooks/use-debounced-value";
import {
  ACCOUNT_AUTH_MODE_OPTIONS,
  getAuthModeLabel,
  getProviderRegionLabel,
} from "@/lib/format";
import {
  isDetectableEmail,
  useCreateAccount,
  useDetectMailProvider,
} from "@/services/queries/accounts";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import { useTriggerAccountSync } from "@/services/queries/messages";
import type { AccountAuthMode, AccountSummary } from "@/services/transport";

export interface AddAccountDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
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

function getSecretLabel(authMode: AccountAuthMode): string {
  switch (authMode) {
    case "appPassword":
      return "客户端授权码";
    case "oauth2Pkce":
      return "OAuth2 令牌 / 应用专用密码";
    case "basicTls":
      return "邮箱密码";
  }
}

function getSecretPlaceholder(authMode: AccountAuthMode): string {
  switch (authMode) {
    case "appPassword":
      return "输入 16 位 IMAP/SMTP 客户端授权码（提交后立即清空）";
    case "oauth2Pkce":
      return "输入 OAuth2 访问令牌或应用专用密码（提交后立即清空）";
    case "basicTls":
      return "输入邮箱登录密码（提交后立即清空）";
  }
}

export function AddAccountDialog({
  open,
  onOpenChange,
  onAccountCreated,
}: AddAccountDialogProps) {
  const baseId = useId();
  const { createAccount, isPending: isCreating } = useCreateAccount();
  const syncMutation = useTriggerAccountSync();

  const [formState, setFormState] = useState<AccountFormState>(INITIAL_ACCOUNT_FORM);
  const [advancedOpen, setAdvancedOpen] = useState(false);
  const [secretInputKey, setSecretInputKey] = useState(0);
  const [fieldErrors, setFieldErrors] = useState<AccountFormErrors>({});
  const [submitError, setSubmitError] = useState<string | null>(null);

  const submittingRef = useRef(false);
  const lastAppliedProviderRef = useRef<string | null>(null);
  const userCustomizedDisplayNameRef = useRef(false);
  const userCustomizedAdvancedRef = useRef(false);

  const debouncedEmail = useDebouncedValue(formState.email, 220);
  const detectionQuery = useDetectMailProvider(debouncedEmail, open);
  const detected = isDetectableEmail(debouncedEmail) ? (detectionQuery.data ?? null) : null;

  // Sync detected provider settings into form unless user explicitly edited advanced fields.
  useEffect(() => {
    if (!detected) {
      return;
    }
    const signature = `${detected.providerId}:${detected.imapHost}:${detected.smtpHost}`;
    if (lastAppliedProviderRef.current === signature) {
      return;
    }
    lastAppliedProviderRef.current = signature;

    setFormState((prev) => ({
      ...prev,
      displayName:
        !userCustomizedDisplayNameRef.current && prev.displayName.trim().length === 0
          ? detected.displayName
          : prev.displayName,
      authMode: userCustomizedAdvancedRef.current
        ? prev.authMode
        : detected.recommendedAuth,
      imapHost: userCustomizedAdvancedRef.current ? prev.imapHost : detected.imapHost,
      imapPort: userCustomizedAdvancedRef.current
        ? prev.imapPort
        : String(detected.imapPort),
      smtpHost: userCustomizedAdvancedRef.current ? prev.smtpHost : detected.smtpHost,
      smtpPort: userCustomizedAdvancedRef.current
        ? prev.smtpPort
        : String(detected.smtpPort),
    }));
  }, [detected]);

  // Clear sensitive state when unmounting (zero plaintext red line).
  useEffect(() => {
    return () => {
      setFormState(INITIAL_ACCOUNT_FORM);
    };
  }, []);

  const resetDialogState = () => {
    setFormState(INITIAL_ACCOUNT_FORM);
    setAdvancedOpen(false);
    setFieldErrors({});
    setSubmitError(null);
    setSecretInputKey((prev) => prev + 1);
    lastAppliedProviderRef.current = null;
    userCustomizedDisplayNameRef.current = false;
    userCustomizedAdvancedRef.current = false;
  };

  const handleOpenChange = (nextOpen: boolean) => {
    if (!nextOpen) {
      resetDialogState();
    }
    onOpenChange(nextOpen);
  };

  const updateField = <K extends AccountFieldName>(
    field: K,
    value: AccountFormState[K],
  ) => {
    if (field === "displayName") {
      userCustomizedDisplayNameRef.current = true;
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

  const validateForm = (): AccountFormErrors => {
    const errors: AccountFormErrors = {};
    if (!isDetectableEmail(formState.email)) {
      errors.email = "请输入有效的邮箱地址（例如 demo@163.com）";
    }
    if (formState.displayName.trim().length === 0) {
      errors.displayName = "请输入账号显示名称";
    }
    if (formState.secret.trim().length === 0) {
      errors.secret = `请输入${getSecretLabel(formState.authMode)}`;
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

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (submittingRef.current || isCreating) {
      return;
    }

    const errors = validateForm();
    if (Object.keys(errors).length > 0) {
      setFieldErrors(errors);
      if (errors.imapPort || errors.smtpPort) {
        setAdvancedOpen(true);
      }
      return;
    }

    const submittedSecret = formState.secret;
    const imapPort = parseOptionalPort(formState.imapPort);
    const smtpPort = parseOptionalPort(formState.smtpPort);

    submittingRef.current = true;
    setFieldErrors({});
    setSubmitError(null);

    try {
      const created = await createAccount({
        email: formState.email.trim(),
        displayName: formState.displayName.trim(),
        providerId: detected?.providerId,
        authMode: formState.authMode,
        imapHost: formState.imapHost.trim() || undefined,
        imapPort: imapPort !== undefined && !Number.isNaN(imapPort) ? imapPort : undefined,
        smtpHost: formState.smtpHost.trim() || undefined,
        smtpPort: smtpPort !== undefined && !Number.isNaN(smtpPort) ? smtpPort : undefined,
        secret: submittedSecret,
      });

      // Immediately clear plaintext secret and remount input before closing.
      resetDialogState();
      onOpenChange(false);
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
                submittedSecret,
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
              submittedSecret,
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
  };

  return (
    <Dialog open={open} onOpenChange={handleOpenChange}>
      <DialogContent className="max-h-[90svh] overflow-y-auto sm:max-w-lg">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <MailPlusIcon className="size-4 text-muted-foreground" aria-hidden="true" />
            添加邮箱账号
          </DialogTitle>
          <DialogDescription>
            输入邮箱地址后自动识别国内外邮局参数（支持网易 RFC 2971、QQ、Gmail、Outlook 与自建邮局）。凭据仅透传给 Rust 后端加密保存。
          </DialogDescription>
        </DialogHeader>

        <form onSubmit={handleSubmit} noValidate className="space-y-4">
          {submitError && (
            <Alert variant="destructive">
              <AlertTitle>添加账号失败</AlertTitle>
              <AlertDescription>{submitError}</AlertDescription>
            </Alert>
          )}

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
              placeholder="例如 demo@163.com / name@qq.com / user@gmail.com"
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
          {isDetectableEmail(debouncedEmail) && (
            <div
              role="status"
              aria-live="polite"
              aria-label="邮局自动识别结果"
              className="rounded-lg border border-border bg-muted/40 p-3 text-xs"
            >
              {detectionQuery.isPending ? (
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
              ) : detected ? (
                <div className="space-y-2">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <CheckCircle2Icon
                      className="size-3.5 shrink-0 text-emerald-600 dark:text-emerald-400"
                      aria-hidden="true"
                    />
                    <span className="font-semibold text-foreground">
                      {detected.displayName}
                    </span>
                    <Badge variant="secondary" className="h-4.5 px-1.5 text-[10px]">
                      {getProviderRegionLabel(detected.region)}
                    </Badge>
                    <Badge variant="outline" className="h-4.5 px-1.5 text-[10px]">
                      推荐：{getAuthModeLabel(detected.recommendedAuth)}
                    </Badge>
                    {detected.requiresRfc2971Id && (
                      <Badge
                        variant="outline"
                        className="h-4.5 border-amber-500/35 bg-amber-500/10 px-1.5 text-[10px] text-amber-800 dark:text-amber-300"
                      >
                        RFC 2971 ID 兼容
                      </Badge>
                    )}
                  </div>
                  <p className="leading-relaxed text-muted-foreground">
                    {detected.setupHint}
                  </p>
                  <p className="font-mono text-[11px] text-muted-foreground">
                    IMAP {detected.imapHost || "自定义"}:{detected.imapPort} · SMTP{" "}
                    {detected.smtpHost || "自定义"}:{detected.smtpPort}
                  </p>
                </div>
              ) : null}
            </div>
          )}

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

          {/* Auth Secret (Zero Plaintext Red Line) */}
          <div className="space-y-1.5">
            <label
              htmlFor={fieldIds.secret}
              className="block text-xs font-medium text-foreground"
            >
              {getSecretLabel(formState.authMode)}
            </label>
            <Input
              key={secretInputKey}
              id={fieldIds.secret}
              name="accountSecret"
              type="password"
              value={formState.secret}
              onChange={(event) => updateField("secret", event.target.value)}
              placeholder={getSecretPlaceholder(formState.authMode)}
              disabled={isCreating}
              autoComplete="new-password"
              autoCapitalize="off"
              autoCorrect="off"
              spellCheck={false}
              aria-invalid={Boolean(fieldErrors.secret)}
              aria-describedby={fieldErrors.secret ? `${fieldIds.secret}-err` : undefined}
            />
            {fieldErrors.secret && (
              <p id={`${fieldIds.secret}-err`} role="alert" className="text-xs text-destructive">
                {fieldErrors.secret}
              </p>
            )}
            <p className="flex items-center gap-1 text-[11px] text-muted-foreground">
              <ShieldCheckIcon className="size-3 shrink-0" aria-hidden="true" />
              零明文留存：提交成功后立即清空输入框，前端不写入任何本地存储。
            </p>
          </div>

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
                        updateField("authMode", event.target.value as AccountAuthMode)
                      }
                      disabled={isCreating}
                      className="h-8 w-full min-w-0 appearance-none rounded-lg border border-input bg-transparent py-1 pr-8 pl-2.5 text-xs text-foreground outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 disabled:opacity-50 dark:bg-input/30"
                    >
                      {ACCOUNT_AUTH_MODE_OPTIONS.map((option) => (
                        <option key={option.value} value={option.value}>
                          {option.label}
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
                      className="h-8 text-xs"
                    />
                    {fieldErrors.imapPort && (
                      <p role="alert" className="text-[11px] text-destructive">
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
                      className="h-8 text-xs"
                    />
                    {fieldErrors.smtpPort && (
                      <p role="alert" className="text-[11px] text-destructive">
                        {fieldErrors.smtpPort}
                      </p>
                    )}
                  </div>
                </div>
              </div>
            )}
          </div>

          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={isCreating}
              onClick={() => handleOpenChange(false)}
            >
              取消
            </Button>
            <Button type="submit" size="sm" disabled={isCreating}>
              {isCreating ? (
                <>
                  <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
                  正在加密添加...
                </>
              ) : (
                "确认添加并同步"
              )}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
