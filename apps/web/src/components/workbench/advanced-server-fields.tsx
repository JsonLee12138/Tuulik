import { ChevronDownIcon, ChevronRightIcon } from "@animateicons/react/lucide";
import { useTranslation } from "react-i18next";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import type { AccountAuthMode } from "@/services/transport";

export interface AdvancedServerFieldsProps {
  open: boolean;
  onToggleOpen: () => void;
  fieldIds: {
    authMode: string;
    imapHost: string;
    imapPort: string;
    smtpHost: string;
    smtpPort: string;
  };
  authMode: AccountAuthMode;
  supportedAuthModes: ReadonlyArray<AccountAuthMode>;
  imapHost: string;
  imapPort: string;
  smtpHost: string;
  smtpPort: string;
  imapPortError?: string;
  smtpPortError?: string;
  disabled: boolean;
  onSelectAuthMode: (mode: AccountAuthMode) => void;
  onChangeField: (field: "imapHost" | "imapPort" | "smtpHost" | "smtpPort", value: string) => void;
}

export function AdvancedServerFields({
  open,
  onToggleOpen,
  fieldIds,
  authMode,
  supportedAuthModes,
  imapHost,
  imapPort,
  smtpHost,
  smtpPort,
  imapPortError,
  smtpPortError,
  disabled,
  onSelectAuthMode,
  onChangeField,
}: AdvancedServerFieldsProps) {
  const { t } = useTranslation("dialogs");
  const toggleIcon = useAnimatedIcon({ initial: false, hover: true });

  const getAuthModeOptionLabel = (mode: AccountAuthMode) => {
    switch (mode) {
      case "oauth2Pkce":
        return t("addAccount.advanced.authModes.oauth2Pkce");
      case "appPassword":
        return t("addAccount.advanced.authModes.appPassword");
      case "basicTls":
        return t("addAccount.advanced.authModes.basicTls");
    }
  };

  return (
    <div className="rounded-lg border border-border/80">
      <button
        type="button"
        aria-expanded={open}
        onClick={onToggleOpen}
        className="flex w-full items-center justify-between px-3 py-2 text-left text-xs font-medium text-foreground hover:bg-muted/40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
        {...toggleIcon.triggerProps}
      >
        <span>{t("addAccount.advanced.toggle")}</span>
        {open ? (
          <ChevronDownIcon
            size={14}
            className="size-3.5 text-muted-foreground"
            {...toggleIcon.iconProps}
          />
        ) : (
          <ChevronRightIcon
            size={14}
            className="size-3.5 text-muted-foreground"
            {...toggleIcon.iconProps}
          />
        )}
      </button>

      {open && (
        <div className="space-y-3 border-t border-border/80 p-3">
          <div className="space-y-1.5">
            <label
              htmlFor={fieldIds.authMode}
              className="block text-xs font-medium text-foreground"
            >
              {t("addAccount.advanced.authModeLabel")}
            </label>
            <Select
              value={authMode}
              onValueChange={(next) => {
                const matched = supportedAuthModes.find((mode) => mode === next);

                if (matched) {
                  onSelectAuthMode(matched);
                }
              }}
              disabled={disabled}
            >
              <SelectTrigger
                id={fieldIds.authMode}
                aria-label={t("addAccount.advanced.authModeLabel")}
                className="h-8 w-full min-w-0 text-xs"
              >
                <SelectValue>{getAuthModeOptionLabel(authMode)}</SelectValue>
              </SelectTrigger>
              <SelectContent>
                {supportedAuthModes.map((mode) => (
                  <SelectItem key={mode} value={mode}>
                    {getAuthModeOptionLabel(mode)}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
            <div className="space-y-1.5 sm:col-span-2">
              <label
                htmlFor={fieldIds.imapHost}
                className="block text-xs font-medium text-foreground"
              >
                {t("addAccount.advanced.imapHostLabel")}
              </label>
              <Input
                id={fieldIds.imapHost}
                name="imapHost"
                value={imapHost}
                onChange={(event) => onChangeField("imapHost", event.target.value)}
                placeholder={t("addAccount.advanced.imapHostPlaceholder")}
                disabled={disabled}
                spellCheck={false}
                className="h-8 text-xs"
              />
            </div>
            <div className="space-y-1.5">
              <label
                htmlFor={fieldIds.imapPort}
                className="block text-xs font-medium text-foreground"
              >
                {t("addAccount.advanced.imapPortLabel")}
              </label>
              <Input
                id={fieldIds.imapPort}
                name="imapPort"
                inputMode="numeric"
                value={imapPort}
                onChange={(event) => onChangeField("imapPort", event.target.value)}
                placeholder="993"
                disabled={disabled}
                aria-invalid={Boolean(imapPortError)}
                aria-describedby={imapPortError ? `${fieldIds.imapPort}-err` : undefined}
                className="h-8 text-xs"
              />
              {imapPortError && (
                <p
                  id={`${fieldIds.imapPort}-err`}
                  role="alert"
                  className="text-[11px] text-destructive"
                >
                  {imapPortError}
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
                {t("addAccount.advanced.smtpHostLabel")}
              </label>
              <Input
                id={fieldIds.smtpHost}
                name="smtpHost"
                value={smtpHost}
                onChange={(event) => onChangeField("smtpHost", event.target.value)}
                placeholder={t("addAccount.advanced.smtpHostPlaceholder")}
                disabled={disabled}
                spellCheck={false}
                className="h-8 text-xs"
              />
            </div>
            <div className="space-y-1.5">
              <label
                htmlFor={fieldIds.smtpPort}
                className="block text-xs font-medium text-foreground"
              >
                {t("addAccount.advanced.smtpPortLabel")}
              </label>
              <Input
                id={fieldIds.smtpPort}
                name="smtpPort"
                inputMode="numeric"
                value={smtpPort}
                onChange={(event) => onChangeField("smtpPort", event.target.value)}
                placeholder="465"
                disabled={disabled}
                aria-invalid={Boolean(smtpPortError)}
                aria-describedby={smtpPortError ? `${fieldIds.smtpPort}-err` : undefined}
                className="h-8 text-xs"
              />
              {smtpPortError && (
                <p
                  id={`${fieldIds.smtpPort}-err`}
                  role="alert"
                  className="text-[11px] text-destructive"
                >
                  {smtpPortError}
                </p>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
