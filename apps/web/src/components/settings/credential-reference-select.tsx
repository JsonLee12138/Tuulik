import { KeyRoundIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import type { CredentialSummary } from "@/services/transport";

const EMPTY_CREDENTIAL_SENTINEL = "__none__";

export interface CredentialReferenceSelectProps {
  id: string;
  ariaLabel: string;
  value: string | null;
  disabled?: boolean;
  emptyOptionLabel: string;
  credentials: CredentialSummary[];
  onChange: (nextCredentialId: string | null) => void;
  onOpenCredentialsTab?: () => void;
}

export function CredentialReferenceSelect({
  id,
  ariaLabel,
  value,
  disabled = false,
  emptyOptionLabel,
  credentials,
  onChange,
  onOpenCredentialsTab,
}: CredentialReferenceSelectProps) {
  const { t } = useTranslation("settings");
  const getKindLabel = (kind: string) => {
    switch (kind) {
      case "mailPassword":
        return t("credentials.kinds.mailPassword");
      case "mailOauthToken":
        return t("credentials.kinds.mailOauthToken");
      case "aiApiKey":
        return t("credentials.kinds.aiApiKey");
      case "custom":
        return t("credentials.kinds.custom");
      default:
        return kind;
    }
  };
  const hasUnlistedSavedRef =
    Boolean(value) && !credentials.some((cred) => cred.id === value);
  const selectedCredential = credentials.find((cred) => cred.id === value);
  const selectedLabel = !value
    ? emptyOptionLabel
    : selectedCredential
      ? `${selectedCredential.label} · ${getKindLabel(selectedCredential.kind)} (${selectedCredential.id})`
      : t("credentials.select.configuredRef", { id: value });

  return (
    <div className="space-y-1.5">
      <div className="flex items-center justify-between gap-2">
        <label htmlFor={id} className="block text-xs font-medium text-foreground">
          {t("credentials.select.label")}
        </label>
        {onOpenCredentialsTab && (
          <button
            type="button"
            onClick={onOpenCredentialsTab}
            className="inline-flex items-center gap-1 text-[11px] text-muted-foreground underline-offset-2 hover:text-foreground hover:underline"
          >
            <KeyRoundIcon className="size-3" aria-hidden="true" />
            {t("credentials.select.manage")}
          </button>
        )}
      </div>
      <Select
        value={value ?? EMPTY_CREDENTIAL_SENTINEL}
        disabled={disabled}
        onValueChange={(next) => {
          if (next === null) {
            return;
          }
          onChange(next === EMPTY_CREDENTIAL_SENTINEL ? null : next);
        }}
      >
        <SelectTrigger
          id={id}
          aria-label={ariaLabel}
          className="h-8 w-full min-w-0 text-xs"
        >
          <SelectValue>{selectedLabel}</SelectValue>
        </SelectTrigger>
        <SelectContent>
          <SelectItem value={EMPTY_CREDENTIAL_SENTINEL}>
            {emptyOptionLabel}
          </SelectItem>
          {hasUnlistedSavedRef && value && (
            <SelectItem value={value}>
              {t("credentials.select.configuredRef", { id: value })}
            </SelectItem>
          )}
          {credentials.map((cred) => (
            <SelectItem key={cred.id} value={cred.id}>
              {cred.label} · {getKindLabel(cred.kind)} ({cred.id})
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </div>
  );
}
