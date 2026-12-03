import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { ChevronDownIcon, Loader2Icon } from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { toast } from "@/components/ui/toast";
import { CREDENTIAL_KIND_OPTIONS } from "@/lib/format";
import { cn } from "@/lib/utils";
import {
  sanitizeCredentialError,
  useSaveCredential,
} from "@/services/queries/credentials";
import type { CredentialKind, CredentialSummary } from "@/services/transport";

interface CredentialFormState {
  id: string;
  label: string;
  kind: CredentialKind;
  accountOrProvider: string;
  secret: string;
}

type CredentialFieldName = keyof CredentialFormState;
type CredentialFormErrors = Partial<Record<CredentialFieldName, string>>;

const INITIAL_FORM_STATE: CredentialFormState = {
  id: "",
  label: "",
  kind: "mailPassword",
  accountOrProvider: "",
  secret: "",
};

const VALID_CREDENTIAL_KINDS = new Set<string>(
  CREDENTIAL_KIND_OPTIONS.map((option) => option.value),
);

function buildInitialState(credential: CredentialSummary | null): CredentialFormState {
  if (!credential) {
    return INITIAL_FORM_STATE;
  }
  return {
    id: credential.id,
    label: credential.label,
    kind: credential.kind,
    accountOrProvider: credential.accountOrProvider,
    secret: "",
  };
}

function validateCredentialForm(state: CredentialFormState): CredentialFormErrors {
  const errors: CredentialFormErrors = {};
  if (state.id.trim().length === 0) {
    errors.id = "请输入凭据标识（ID）";
  }
  if (state.label.trim().length === 0) {
    errors.label = "请输入凭据显示名称";
  }
  if (!VALID_CREDENTIAL_KINDS.has(state.kind)) {
    errors.kind = "请选择有效的凭据类型";
  }
  if (state.accountOrProvider.trim().length === 0) {
    errors.accountOrProvider = "请输入关联邮箱账号或 AI Provider";
  }
  if (state.secret.trim().length === 0) {
    errors.secret = "请输入密钥内容";
  }
  return errors;
}

export interface CredentialFormProps {
  initialCredential: CredentialSummary | null;
  autoFocusSecret: boolean;
  headingLevel: 2 | 3;
  onCancelEdit: () => void;
  onSaved: () => void;
}

export function CredentialForm({
  initialCredential,
  autoFocusSecret,
  headingLevel,
  onCancelEdit,
  onSaved,
}: CredentialFormProps) {
  const baseId = useId();
  const { saveCredential, isPending: isSaving } = useSaveCredential();

  const [formState, setFormState] = useState<CredentialFormState>(() =>
    buildInitialState(initialCredential),
  );
  const [secretInputKey, setSecretInputKey] = useState(0);
  const [fieldErrors, setFieldErrors] = useState<CredentialFormErrors>({});
  const [submitError, setSubmitError] = useState<string | null>(null);

  const submittingRef = useRef(false);
  const focusRafRef = useRef<number | null>(null);
  const idInputRef = useRef<HTMLInputElement | null>(null);
  const labelInputRef = useRef<HTMLInputElement | null>(null);
  const kindSelectRef = useRef<HTMLSelectElement | null>(null);
  const providerInputRef = useRef<HTMLInputElement | null>(null);
  const secretInputRef = useRef<HTMLInputElement | null>(null);

  const isEditing = initialCredential !== null;
  const HeadingTag = headingLevel === 2 ? "h2" : "h3";
  const formHeadingId = `${baseId}-heading`;

  const fieldIds = {
    id: `${baseId}-id`,
    label: `${baseId}-label`,
    kind: `${baseId}-kind`,
    accountOrProvider: `${baseId}-provider`,
    secret: `${baseId}-secret`,
  };

  const errorIds = {
    id: `${baseId}-id-error`,
    label: `${baseId}-label-error`,
    kind: `${baseId}-kind-error`,
    accountOrProvider: `${baseId}-provider-error`,
    secret: `${baseId}-secret-error`,
  };

  useEffect(() => {
    if (!autoFocusSecret) {
      return;
    }
    if (focusRafRef.current !== null) {
      cancelAnimationFrame(focusRafRef.current);
    }
    focusRafRef.current = requestAnimationFrame(() => {
      focusRafRef.current = null;
      secretInputRef.current?.focus();
    });
    return () => {
      if (focusRafRef.current !== null) {
        cancelAnimationFrame(focusRafRef.current);
        focusRafRef.current = null;
      }
    };
  }, [autoFocusSecret]);

  const updateField = <K extends CredentialFieldName>(
    field: K,
    value: CredentialFormState[K],
  ) => {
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

  const focusFirstInvalidField = (errors: CredentialFormErrors) => {
    if (errors.id) {
      idInputRef.current?.focus();
    } else if (errors.label) {
      labelInputRef.current?.focus();
    } else if (errors.kind) {
      kindSelectRef.current?.focus();
    } else if (errors.accountOrProvider) {
      providerInputRef.current?.focus();
    } else if (errors.secret) {
      secretInputRef.current?.focus();
    }
  };

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (submittingRef.current || isSaving) {
      return;
    }

    const errors = validateCredentialForm(formState);
    if (Object.keys(errors).length > 0) {
      setFieldErrors(errors);
      focusFirstInvalidField(errors);
      return;
    }

    const submittedSecret = formState.secret;
    const wasEditing = isEditing;
    submittingRef.current = true;
    setFieldErrors({});
    setSubmitError(null);

    try {
      const saved = await saveCredential({
        id: formState.id.trim(),
        label: formState.label.trim(),
        kind: formState.kind,
        accountOrProvider: formState.accountOrProvider.trim(),
        secret: submittedSecret,
      });

      // Immediately clear plaintext secret and remount secret input to reset password visibility.
      setFormState(INITIAL_FORM_STATE);
      setSecretInputKey((prev) => prev + 1);
      onSaved();

      toast.add({
        type: "success",
        title: wasEditing ? "凭据密钥已更新" : "凭据已安全保存",
        description: `「${saved.label}」（${saved.id}）已交由 Rust 后端主密钥加密存储。`,
      });
    } catch (error) {
      setSubmitError(
        sanitizeCredentialError(error, submittedSecret, "凭据保存失败，请稍后重试"),
      );
    } finally {
      submittingRef.current = false;
    }
  };

  return (
    <section aria-labelledby={formHeadingId}>
      <Card className="gap-4 py-4 shadow-none">
        <CardHeader className="gap-1 px-4 py-0">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <HeadingTag
              id={formHeadingId}
              className="text-sm font-semibold leading-snug text-card-foreground"
            >
              {isEditing ? "更新加密凭据" : "新增加密凭据"}
            </HeadingTag>
            {isEditing && (
              <Button
                type="button"
                variant="ghost"
                size="xs"
                onClick={onCancelEdit}
                disabled={isSaving}
              >
                取消更新
              </Button>
            )}
          </div>
          <CardDescription className="text-xs">
            {isEditing
              ? `正在覆盖更新凭据「${formState.label || initialCredential.id}」（${initialCredential.id}），请输入新的密钥内容。旧密钥不会回显。`
              : "填写凭据标识与密钥内容，提交后由 Rust 后端立即加密保存并清空前端输入框。"}
          </CardDescription>
        </CardHeader>

        <CardContent className="px-4 py-0">
          <form onSubmit={handleSubmit} noValidate className="space-y-3.5">
            {submitError && (
              <Alert variant="destructive">
                <AlertTitle>保存凭据失败</AlertTitle>
                <AlertDescription>{submitError}</AlertDescription>
              </Alert>
            )}

            <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2">
              <div className="space-y-1.5">
                <label
                  htmlFor={fieldIds.id}
                  className="block text-xs font-medium text-foreground"
                >
                  凭据标识（ID）
                </label>
                <Input
                  ref={idInputRef}
                  id={fieldIds.id}
                  name="credentialId"
                  value={formState.id}
                  onChange={(event) => updateField("id", event.target.value)}
                  placeholder="例如 mail.gmail.primary"
                  readOnly={isEditing}
                  disabled={isSaving}
                  spellCheck={false}
                  autoComplete="off"
                  aria-invalid={Boolean(fieldErrors.id)}
                  aria-describedby={fieldErrors.id ? errorIds.id : undefined}
                  className={cn(isEditing && "bg-muted/50 text-muted-foreground")}
                />
                {fieldErrors.id && (
                  <p id={errorIds.id} role="alert" className="text-xs text-destructive">
                    {fieldErrors.id}
                  </p>
                )}
              </div>

              <div className="space-y-1.5">
                <label
                  htmlFor={fieldIds.label}
                  className="block text-xs font-medium text-foreground"
                >
                  显示名称
                </label>
                <Input
                  ref={labelInputRef}
                  id={fieldIds.label}
                  name="credentialLabel"
                  value={formState.label}
                  onChange={(event) => updateField("label", event.target.value)}
                  placeholder="例如 个人 Gmail 应用密码"
                  disabled={isSaving}
                  autoComplete="off"
                  aria-invalid={Boolean(fieldErrors.label)}
                  aria-describedby={fieldErrors.label ? errorIds.label : undefined}
                />
                {fieldErrors.label && (
                  <p
                    id={errorIds.label}
                    role="alert"
                    className="text-xs text-destructive"
                  >
                    {fieldErrors.label}
                  </p>
                )}
              </div>
            </div>

            <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2">
              <div className="space-y-1.5">
                <label
                  htmlFor={fieldIds.kind}
                  className="block text-xs font-medium text-foreground"
                >
                  凭据类型
                </label>
                <div className="relative">
                  <select
                    ref={kindSelectRef}
                    id={fieldIds.kind}
                    name="credentialKind"
                    value={formState.kind}
                    onChange={(event) =>
                      updateField("kind", event.target.value as CredentialKind)
                    }
                    disabled={isSaving}
                    aria-invalid={Boolean(fieldErrors.kind)}
                    aria-describedby={fieldErrors.kind ? errorIds.kind : undefined}
                    className="h-8 w-full min-w-0 appearance-none rounded-lg border border-input bg-transparent py-1 pr-8 pl-2.5 text-sm text-foreground transition-colors outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 disabled:pointer-events-none disabled:cursor-not-allowed disabled:bg-input/50 disabled:opacity-50 aria-invalid:border-destructive aria-invalid:ring-3 aria-invalid:ring-destructive/20 dark:bg-input/30 dark:disabled:bg-input/80"
                  >
                    {CREDENTIAL_KIND_OPTIONS.map((option) => (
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
                {fieldErrors.kind && (
                  <p id={errorIds.kind} role="alert" className="text-xs text-destructive">
                    {fieldErrors.kind}
                  </p>
                )}
              </div>

              <div className="space-y-1.5">
                <label
                  htmlFor={fieldIds.accountOrProvider}
                  className="block text-xs font-medium text-foreground"
                >
                  关联账号或 AI Provider
                </label>
                <Input
                  ref={providerInputRef}
                  id={fieldIds.accountOrProvider}
                  name="accountOrProvider"
                  value={formState.accountOrProvider}
                  onChange={(event) =>
                    updateField("accountOrProvider", event.target.value)
                  }
                  placeholder="例如 alex.chen@gmail.com / OpenAI"
                  disabled={isSaving}
                  autoComplete="off"
                  aria-invalid={Boolean(fieldErrors.accountOrProvider)}
                  aria-describedby={
                    fieldErrors.accountOrProvider
                      ? errorIds.accountOrProvider
                      : undefined
                  }
                />
                {fieldErrors.accountOrProvider && (
                  <p
                    id={errorIds.accountOrProvider}
                    role="alert"
                    className="text-xs text-destructive"
                  >
                    {fieldErrors.accountOrProvider}
                  </p>
                )}
              </div>
            </div>

            <div className="space-y-1.5">
              <label
                htmlFor={fieldIds.secret}
                className="block text-xs font-medium text-foreground"
              >
                密钥内容
              </label>
              <Input
                key={secretInputKey}
                ref={secretInputRef}
                id={fieldIds.secret}
                name="credentialSecret"
                type="password"
                value={formState.secret}
                onChange={(event) => updateField("secret", event.target.value)}
                placeholder={
                  isEditing
                    ? "输入新密钥以覆盖旧凭据（提交后立即清空）"
                    : "输入密码、授权码、OAuth Token 或 API Key"
                }
                disabled={isSaving}
                autoComplete="new-password"
                autoCapitalize="off"
                autoCorrect="off"
                spellCheck={false}
                aria-invalid={Boolean(fieldErrors.secret)}
                aria-describedby={fieldErrors.secret ? errorIds.secret : undefined}
              />
              {fieldErrors.secret && (
                <p id={errorIds.secret} role="alert" className="text-xs text-destructive">
                  {fieldErrors.secret}
                </p>
              )}
            </div>

            <div className="flex flex-wrap items-center justify-end gap-2 pt-1">
              {isEditing && (
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={onCancelEdit}
                  disabled={isSaving}
                >
                  取消
                </Button>
              )}
              <Button type="submit" size="sm" disabled={isSaving}>
                {isSaving ? (
                  <>
                    <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
                    正在安全保存...
                  </>
                ) : isEditing ? (
                  "覆盖更新凭据"
                ) : (
                  "保存加密凭据"
                )}
              </Button>
            </div>
          </form>
        </CardContent>
      </Card>
    </section>
  );
}
