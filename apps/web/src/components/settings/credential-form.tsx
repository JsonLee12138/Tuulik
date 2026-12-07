import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { Loader2Icon } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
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

function validateCredentialForm(
  state: CredentialFormState,
  t: (key: string) => string,
): CredentialFormErrors {
  const errors: CredentialFormErrors = {};
  if (state.id.trim().length === 0) {
    errors.id = t("settings:credentials.form.idRequired");
  }
  if (state.label.trim().length === 0) {
    errors.label = t("settings:credentials.form.labelRequired");
  }
  if (!VALID_CREDENTIAL_KINDS.has(state.kind)) {
    errors.kind = t("settings:credentials.form.kindRequired");
  }
  if (state.accountOrProvider.trim().length === 0) {
    errors.accountOrProvider = t("settings:credentials.form.providerRequired");
  }
  if (state.secret.trim().length === 0) {
    errors.secret = t("settings:credentials.form.secretRequired");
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
  const { t } = useTranslation("settings");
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
  const kindSelectRef = useRef<HTMLButtonElement | null>(null);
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

    const errors = validateCredentialForm(formState, t);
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
        title: wasEditing
          ? t("credentials.form.toastUpdatedTitle")
          : t("credentials.form.toastSavedTitle"),
        description: t("credentials.form.toastDescription", {
          label: saved.label,
          id: saved.id,
        }),
      });
    } catch (error) {
      setSubmitError(
        sanitizeCredentialError(
          error,
          submittedSecret,
          t("credentials.form.saveErrorFallback"),
        ),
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
              {isEditing
                ? t("credentials.form.editTitle")
                : t("credentials.form.createTitle")}
            </HeadingTag>
            {isEditing && (
              <Button
                type="button"
                variant="ghost"
                size="xs"
                onClick={onCancelEdit}
                disabled={isSaving}
              >
                {t("credentials.form.cancelEdit")}
              </Button>
            )}
          </div>
          <CardDescription className="text-xs">
            {isEditing
              ? t("credentials.form.editDescription", {
                  label: formState.label || initialCredential.id,
                  id: initialCredential.id,
                })
              : t("credentials.form.createDescription")}
          </CardDescription>
        </CardHeader>

        <CardContent className="px-4 py-0">
          <form onSubmit={handleSubmit} noValidate className="space-y-3.5">
            {submitError && (
              <Alert variant="destructive">
                <AlertTitle>{t("credentials.form.saveErrorTitle")}</AlertTitle>
                <AlertDescription>{submitError}</AlertDescription>
              </Alert>
            )}

            <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2">
              <div className="space-y-1.5">
                <label
                  htmlFor={fieldIds.id}
                  className="block text-xs font-medium text-foreground"
                >
                  {t("credentials.form.idLabel")}
                </label>
                <Input
                  ref={idInputRef}
                  id={fieldIds.id}
                  name="credentialId"
                  value={formState.id}
                  onChange={(event) => updateField("id", event.target.value)}
                  placeholder={t("credentials.form.idPlaceholder")}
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
                  {t("credentials.form.labelField")}
                </label>
                <Input
                  ref={labelInputRef}
                  id={fieldIds.label}
                  name="credentialLabel"
                  value={formState.label}
                  onChange={(event) => updateField("label", event.target.value)}
                  placeholder={t("credentials.form.labelPlaceholder")}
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
                  {t("credentials.form.kindLabel")}
                </label>
                <Select
                  value={formState.kind}
                  onValueChange={(next) => {
                    if (next !== null) {
                      updateField("kind", next as CredentialKind);
                    }
                  }}
                  disabled={isSaving}
                >
                  <SelectTrigger
                    ref={kindSelectRef}
                    id={fieldIds.kind}
                    aria-label={t("credentials.form.kindLabel")}
                    aria-invalid={Boolean(fieldErrors.kind)}
                    aria-describedby={fieldErrors.kind ? errorIds.kind : undefined}
                    className="h-8 w-full min-w-0 text-sm"
                  >
                    <SelectValue>
                      {(() => {
                        switch (formState.kind) {
                          case "mailPassword":
                            return t("credentials.kinds.mailPassword");
                          case "mailOauthToken":
                            return t("credentials.kinds.mailOauthToken");
                          case "aiApiKey":
                            return t("credentials.kinds.aiApiKey");
                          case "custom":
                            return t("credentials.kinds.custom");
                          default:
                            return formState.kind;
                        }
                      })()}
                    </SelectValue>
                  </SelectTrigger>
                  <SelectContent>
                    {CREDENTIAL_KIND_OPTIONS.map((option) => {
                      let kindLabel = option.label;
                      switch (option.value) {
                        case "mailPassword":
                          kindLabel = t("credentials.kinds.mailPassword");
                          break;
                        case "mailOauthToken":
                          kindLabel = t("credentials.kinds.mailOauthToken");
                          break;
                        case "aiApiKey":
                          kindLabel = t("credentials.kinds.aiApiKey");
                          break;
                        case "custom":
                          kindLabel = t("credentials.kinds.custom");
                          break;
                      }
                      return (
                        <SelectItem key={option.value} value={option.value}>
                          {kindLabel}
                        </SelectItem>
                      );
                    })}
                  </SelectContent>
                </Select>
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
                  {t("credentials.form.providerLabel")}
                </label>
                <Input
                  ref={providerInputRef}
                  id={fieldIds.accountOrProvider}
                  name="accountOrProvider"
                  value={formState.accountOrProvider}
                  onChange={(event) =>
                    updateField("accountOrProvider", event.target.value)
                  }
                  placeholder={t("credentials.form.providerPlaceholder")}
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
                {t("credentials.form.secretLabel")}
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
                    ? t("credentials.form.secretPlaceholderEdit")
                    : t("credentials.form.secretPlaceholderCreate")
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
                  {t("common.cancel")}
                </Button>
              )}
              <Button type="submit" size="sm" disabled={isSaving}>
                {isSaving ? (
                  <>
                    <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
                    {t("credentials.form.saving")}
                  </>
                ) : isEditing ? (
                  t("credentials.form.submitEdit")
                ) : (
                  t("credentials.form.submitCreate")
                )}
              </Button>
            </div>
          </form>
        </CardContent>
      </Card>
    </section>
  );
}
