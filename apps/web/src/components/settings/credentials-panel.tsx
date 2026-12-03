import { useId, useRef, useState, type FormEvent } from "react";
import {
  ChevronDownIcon,
  KeyRoundIcon,
  Loader2Icon,
  LockKeyholeIcon,
  PencilIcon,
  RefreshCwIcon,
  ShieldAlertIcon,
  ShieldCheckIcon,
  Trash2Icon,
} from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import { Input } from "@/components/ui/input";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import { toast } from "@/components/ui/toast";
import {
  CREDENTIAL_KIND_OPTIONS,
  formatScheduleLabel,
  getCredentialKindLabel,
} from "@/lib/format";
import { cn } from "@/lib/utils";
import {
  sanitizeCredentialError,
  useCredentials,
  useDeleteCredential,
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

export function CredentialsPanel() {
  const baseId = useId();
  const credentialsQuery = useCredentials();
  const { saveCredential, isPending: isSaving } = useSaveCredential();
  const deleteMutation = useDeleteCredential();

  const [formState, setFormState] = useState<CredentialFormState>(INITIAL_FORM_STATE);
  const [editingCredentialId, setEditingCredentialId] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<CredentialFormErrors>({});
  const [submitError, setSubmitError] = useState<string | null>(null);

  const [deleteTarget, setDeleteTarget] = useState<CredentialSummary | null>(null);
  const [deleteError, setDeleteError] = useState<string | null>(null);

  const idInputRef = useRef<HTMLInputElement | null>(null);
  const labelInputRef = useRef<HTMLInputElement | null>(null);
  const kindSelectRef = useRef<HTMLSelectElement | null>(null);
  const providerInputRef = useRef<HTMLInputElement | null>(null);
  const secretInputRef = useRef<HTMLInputElement | null>(null);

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

  const credentials = credentialsQuery.data ?? [];
  const isEditing = editingCredentialId !== null;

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

  const handleStartEdit = (credential: CredentialSummary) => {
    setEditingCredentialId(credential.id);
    setFormState({
      id: credential.id,
      label: credential.label,
      kind: credential.kind,
      accountOrProvider: credential.accountOrProvider,
      secret: "",
    });
    setFieldErrors({});
    setSubmitError(null);
    requestAnimationFrame(() => {
      secretInputRef.current?.focus();
    });
  };

  const handleCancelEdit = () => {
    setEditingCredentialId(null);
    setFormState(INITIAL_FORM_STATE);
    setFieldErrors({});
    setSubmitError(null);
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
    if (isSaving) {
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

      // Immediately clear plaintext secret and reset edit state on success.
      setFormState(INITIAL_FORM_STATE);
      setEditingCredentialId(null);

      toast.add({
        type: "success",
        title: wasEditing ? "凭据密钥已更新" : "凭据已安全保存",
        description: `「${saved.label}」（${saved.id}）已交由 Rust 后端主密钥加密存储。`,
      });
    } catch (error) {
      const safeMessage = sanitizeCredentialError(
        error,
        submittedSecret,
        "凭据保存失败，请稍后重试",
      );
      setSubmitError(safeMessage);
    }
  };

  const handleOpenDelete = (credential: CredentialSummary) => {
    setDeleteTarget(credential);
    setDeleteError(null);
  };

  const handleCloseDelete = (open: boolean) => {
    if (!open && !deleteMutation.isPending) {
      setDeleteTarget(null);
      setDeleteError(null);
    }
  };

  const handleConfirmDelete = async () => {
    if (!deleteTarget || deleteMutation.isPending) {
      return;
    }

    const target = deleteTarget;
    setDeleteError(null);

    try {
      await deleteMutation.mutateAsync({ id: target.id });
      if (editingCredentialId === target.id) {
        setEditingCredentialId(null);
        setFormState(INITIAL_FORM_STATE);
        setFieldErrors({});
        setSubmitError(null);
      }
      setDeleteTarget(null);
      toast.add({
        type: "success",
        title: "凭据已删除",
        description: `已从本地加密库移除「${target.label}」（${target.id}）。`,
      });
    } catch (error) {
      setDeleteError(
        sanitizeCredentialError(error, undefined, "删除凭据失败，请稍后重试"),
      );
    }
  };

  return (
    <div className="space-y-5">
      {/* Zero-trust frontend security posture notice */}
      <div className="flex items-start gap-2.5 rounded-lg border border-border bg-muted/40 px-3.5 py-2.5 text-xs text-muted-foreground">
        <LockKeyholeIcon
          className="mt-0.5 size-4 shrink-0 text-foreground/80"
          aria-hidden="true"
        />
        <p className="min-w-0 leading-relaxed">
          所有密钥均通过单根密钥库（AES-256-GCM）在 Rust 守护进程侧本地加密落盘。前端仅提交写请求并展示脱敏元数据，不在浏览器存储、缓存或日志中保留任何明文。
        </p>
      </div>

      {/* Configured credentials list */}
      <section aria-labelledby={`${baseId}-list-heading`} className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <h3
              id={`${baseId}-list-heading`}
              className="text-sm font-semibold tracking-tight text-foreground"
            >
              已配置凭据
            </h3>
            {!credentialsQuery.isLoading && !credentialsQuery.error && (
              <Badge variant="secondary" className="h-5 rounded-full px-2 text-[11px] tabular-nums">
                {credentials.length}
              </Badge>
            )}
          </div>

          <Button
            type="button"
            variant="ghost"
            size="xs"
            onClick={() => {
              void credentialsQuery.refetch();
            }}
            disabled={credentialsQuery.isFetching}
            className="text-muted-foreground hover:text-foreground"
          >
            <RefreshCwIcon
              className={cn("size-3", credentialsQuery.isFetching && "animate-spin")}
              aria-hidden="true"
            />
            刷新
          </Button>
        </div>

        {credentialsQuery.isLoading ? (
          <div className="space-y-2.5" role="status" aria-label="凭据列表加载中">
            <Skeleton className="h-24 w-full rounded-xl" />
            <Skeleton className="h-24 w-full rounded-xl" />
          </div>
        ) : credentialsQuery.error ? (
          <Alert variant="destructive">
            <AlertTitle>凭据列表加载失败</AlertTitle>
            <AlertDescription className="mt-1 space-y-2">
              <p>
                {sanitizeCredentialError(
                  credentialsQuery.error,
                  undefined,
                  "无法连接后端凭据服务",
                )}
              </p>
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => {
                  void credentialsQuery.refetch();
                }}
              >
                <RefreshCwIcon className="size-3.5" aria-hidden="true" />
                重新加载
              </Button>
            </AlertDescription>
          </Alert>
        ) : credentials.length === 0 ? (
          <Empty className="border border-dashed border-border py-8">
            <EmptyHeader>
              <EmptyMedia variant="icon">
                <KeyRoundIcon className="size-5" aria-hidden="true" />
              </EmptyMedia>
              <EmptyTitle className="text-sm">尚未配置任何加密凭据</EmptyTitle>
              <EmptyDescription className="text-xs">
                在下方表单添加邮箱应用密码、OAuth 令牌或 AI Provider API Key，保存后将以脱敏状态展示。
              </EmptyDescription>
            </EmptyHeader>
          </Empty>
        ) : (
          <ul aria-label="已配置凭据列表" className="space-y-2.5">
            {credentials.map((credential) => {
              const isBeingEdited = editingCredentialId === credential.id;
              return (
                <li key={credential.id}>
                  <Card
                    className={cn(
                      "gap-2.5 py-3.5 shadow-none transition-colors",
                      isBeingEdited && "border-foreground/40 bg-muted/30",
                    )}
                  >
                    <CardHeader className="gap-1.5 px-4 py-0">
                      <div className="flex flex-wrap items-start justify-between gap-2">
                        <div className="min-w-0 flex-1 space-y-1">
                          <div className="flex flex-wrap items-center gap-1.5">
                            <CardTitle className="truncate text-sm font-medium text-foreground">
                              {credential.label}
                            </CardTitle>
                            <Badge
                              variant="outline"
                              className={cn(
                                "h-5 gap-1 rounded-sm px-1.5 text-[10px] font-medium",
                                credential.configured
                                  ? "border-emerald-500/30 bg-emerald-500/10 text-emerald-700 dark:border-emerald-400/30 dark:bg-emerald-400/15 dark:text-emerald-300"
                                  : "border-amber-500/30 bg-amber-500/10 text-amber-700 dark:border-amber-400/30 dark:bg-amber-400/15 dark:text-amber-300",
                              )}
                            >
                              {credential.configured ? (
                                <ShieldCheckIcon className="size-3" aria-hidden="true" />
                              ) : (
                                <ShieldAlertIcon className="size-3" aria-hidden="true" />
                              )}
                              {credential.configured ? "已安全加密" : "未配置"}
                            </Badge>
                            <Badge variant="secondary" className="h-5 rounded-sm px-1.5 text-[10px]">
                              {getCredentialKindLabel(credential.kind)}
                            </Badge>
                          </div>
                          <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted-foreground">
                            <code className="break-all rounded bg-muted px-1.5 py-0.5 font-mono text-[11px] text-foreground/90">
                              {credential.id}
                            </code>
                            <span className="min-w-0 truncate">
                              {credential.accountOrProvider}
                            </span>
                          </div>
                        </div>

                        <div className="flex shrink-0 items-center gap-1">
                          <Button
                            type="button"
                            variant="outline"
                            size="xs"
                            aria-label={`更新凭据 ${credential.label}`}
                            onClick={() => handleStartEdit(credential)}
                            disabled={isSaving || deleteMutation.isPending}
                          >
                            <PencilIcon className="size-3" aria-hidden="true" />
                            更新
                          </Button>
                          <Button
                            type="button"
                            variant="ghost"
                            size="xs"
                            aria-label={`删除凭据 ${credential.label}`}
                            onClick={() => handleOpenDelete(credential)}
                            disabled={isSaving || deleteMutation.isPending}
                            className="text-muted-foreground hover:bg-destructive/10 hover:text-destructive"
                          >
                            <Trash2Icon className="size-3" aria-hidden="true" />
                            删除
                          </Button>
                        </div>
                      </div>
                    </CardHeader>

                    <CardContent className="flex flex-wrap items-center justify-between gap-2 border-t border-border/60 px-4 pt-2 pb-0 text-[11px] text-muted-foreground">
                      <span>明文已脱敏（仅后端持有密文）</span>
                      <span className="tabular-nums">
                        更新于 {formatScheduleLabel(credential.updatedAt)}
                      </span>
                    </CardContent>
                  </Card>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      <Separator />

      {/* Create / Update Credential Form */}
      <section aria-labelledby={`${baseId}-form-heading`}>
        <Card className="gap-4 py-4 shadow-none">
          <CardHeader className="gap-1 px-4 py-0">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <CardTitle id={`${baseId}-form-heading`} className="text-sm font-semibold">
                {isEditing ? "更新加密凭据" : "新增加密凭据"}
              </CardTitle>
              {isEditing && (
                <Button
                  type="button"
                  variant="ghost"
                  size="xs"
                  onClick={handleCancelEdit}
                  disabled={isSaving}
                >
                  取消更新
                </Button>
              )}
            </div>
            <CardDescription className="text-xs">
              {isEditing
                ? `正在覆盖更新凭据「${formState.label || editingCredentialId}」（${editingCredentialId}），请输入新的密钥内容。旧密钥不会回显。`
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
                    <p
                      id={errorIds.id}
                      role="alert"
                      className="text-xs text-destructive"
                    >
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
                    <p
                      id={errorIds.kind}
                      role="alert"
                      className="text-xs text-destructive"
                    >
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
                  <p
                    id={errorIds.secret}
                    role="alert"
                    className="text-xs text-destructive"
                  >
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
                    onClick={handleCancelEdit}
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

      {/* Secondary confirmation modal for credential deletion */}
      <Dialog open={deleteTarget !== null} onOpenChange={handleCloseDelete}>
        <DialogContent
          role="alertdialog"
          showCloseButton={!deleteMutation.isPending}
          className="sm:max-w-md"
        >
          <DialogHeader>
            <DialogTitle>确认删除凭据</DialogTitle>
            <DialogDescription>
              {deleteTarget ? (
                <>
                  确定要从本地加密库删除凭据{" "}
                  <span className="font-medium text-foreground">
                    「{deleteTarget.label}」
                  </span>
                  （
                  <code className="break-all rounded bg-muted px-1 py-0.5 font-mono text-xs text-foreground">
                    {deleteTarget.id}
                  </code>
                  ）吗？删除后，依赖此凭据的邮箱同步或 AI 通道将需要重新配置。
                </>
              ) : null}
            </DialogDescription>
          </DialogHeader>

          {deleteError && (
            <Alert variant="destructive">
              <AlertTitle>删除失败</AlertTitle>
              <AlertDescription>{deleteError}</AlertDescription>
            </Alert>
          )}

          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => handleCloseDelete(false)}
              disabled={deleteMutation.isPending}
            >
              取消
            </Button>
            <Button
              type="button"
              variant="destructive"
              size="sm"
              onClick={handleConfirmDelete}
              disabled={deleteMutation.isPending}
            >
              {deleteMutation.isPending ? (
                <>
                  <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
                  正在删除...
                </>
              ) : (
                "确认删除"
              )}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
