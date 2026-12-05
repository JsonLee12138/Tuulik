import { ChevronDownIcon, KeyRoundIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { CredentialSummary } from "@/services/transport";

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
      <div className="relative">
        <select
          id={id}
          aria-label={ariaLabel}
          value={value ?? ""}
          disabled={disabled}
          onChange={(event) => onChange(event.target.value || null)}
          className="h-8 w-full min-w-0 appearance-none rounded-lg border border-input bg-transparent py-1 pr-8 pl-2.5 text-xs text-foreground transition-colors outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-50 dark:bg-input/30"
        >
          <option value="">{emptyOptionLabel}</option>
          {hasUnlistedSavedRef && value && (
            <option value={value}>
              {t("credentials.select.configuredRef", { id: value })}
            </option>
          )}
          {credentials.map((cred) => (
            <option key={cred.id} value={cred.id}>
              {cred.label} · {getKindLabel(cred.kind)} ({cred.id})
            </option>
          ))}
        </select>
        <ChevronDownIcon
          className="pointer-events-none absolute top-1/2 right-2.5 size-3.5 -translate-y-1/2 text-muted-foreground"
          aria-hidden="true"
        />
      </div>
    </div>
  );
}
