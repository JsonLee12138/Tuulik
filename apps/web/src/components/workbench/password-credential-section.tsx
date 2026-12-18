import { ExternalLinkIcon } from "@animateicons/react/lucide";
import { ShieldCheckIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import type { SecretFieldCopy } from "./provider-presets";

export interface PasswordCredentialSectionProps {
  secretInputId: string;
  secret: string;
  secretCopy: SecretFieldCopy;
  showHelpGuide?: boolean;
  secretError?: string;
  disabled: boolean;
  onChangeSecret: (value: string) => void;
  onOpenAuthGuide?: () => void;
}

export function PasswordCredentialSection({
  secretInputId,
  secret,
  secretCopy,
  showHelpGuide = true,
  secretError,
  disabled,
  onChangeSecret,
  onOpenAuthGuide,
}: PasswordCredentialSectionProps) {
  const { t } = useTranslation("dialogs");
  const helpGuideIcon = useAnimatedIcon({
    initial: true,
    hover: true,
    enabled: !disabled,
  });
  return (
    <div className="space-y-2.5">
      <div className="rounded-lg border border-border/80 bg-muted/30 px-3 py-2.5 text-xs">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="font-medium text-foreground">
            {secretCopy.guidanceTitle}
          </span>
          {showHelpGuide && onOpenAuthGuide && (
            <Button
              type="button"
              variant="link"
              size="xs"
              disabled={disabled}
              onClick={onOpenAuthGuide}
              className="h-auto gap-1 p-0 text-[11px] font-medium text-primary underline-offset-4 hover:underline"
              {...helpGuideIcon.triggerProps}
            >
              <span>{t("addAccount.passwordSection.helpLink")}</span>
              <ExternalLinkIcon size={12} className="size-3" {...helpGuideIcon.iconProps} />
            </Button>
          )}
        </div>
        <p className="mt-1 leading-relaxed text-muted-foreground">
          {secretCopy.guidanceText}
        </p>
      </div>

      <div className="space-y-1.5">
        <label
          htmlFor={secretInputId}
          className="block text-xs font-medium text-foreground"
        >
          {secretCopy.label}
        </label>
        <Input
          id={secretInputId}
          name="accountSecret"
          type="password"
          value={secret}
          onChange={(event) => onChangeSecret(event.target.value)}
          placeholder={secretCopy.placeholder}
          disabled={disabled}
          autoComplete="new-password"
          autoCapitalize="off"
          autoCorrect="off"
          spellCheck={false}
          aria-invalid={Boolean(secretError)}
          aria-describedby={secretError ? `${secretInputId}-err` : undefined}
        />
        {secretError && (
          <p
            id={`${secretInputId}-err`}
            role="alert"
            className="text-xs text-destructive"
          >
            {secretError}
          </p>
        )}
        <p className="flex items-center gap-1 text-[11px] text-muted-foreground">
          <ShieldCheckIcon className="size-3 shrink-0" aria-hidden="true" />
          {t("addAccount.passwordSection.zeroPlaintextNote")}
        </p>
      </div>
    </div>
  );
}
