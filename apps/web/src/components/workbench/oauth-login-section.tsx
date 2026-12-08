import type { RefObject } from "react";
import {
  AlertTriangleIcon,
  CheckCircle2Icon,
  CopyIcon,
  ExternalLinkIcon,
  GlobeIcon,
  Loader2Icon,
  XIcon,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { formatDateTimeLabel } from "@/lib/format";
import type { StartOAuthLoginResult } from "@/services/transport";

export interface OAuthLoginSectionProps {
  fieldIds: {
    oauthClientId: string;
    oauthClientSecret: string;
  };
  providerId: string;
  emailFallback: string;
  oauthState: Omit<StartOAuthLoginResult, "tokenPayloadJson"> | null;
  oauthError: string | null;
  showCustomCredentials: boolean;
  clientIdOverride: string;
  clientSecretOverride: string;
  clientIdInputRef: RefObject<HTMLInputElement | null>;
  clientSecretInputRef: RefObject<HTMLInputElement | null>;
  secretError?: string;
  isAuthorizing: boolean;
  isSubmitting: boolean;
  canFallbackToAppPassword: boolean;
  onClientIdChange: (value: string) => void;
  onClientSecretChange: (value: string) => void;
  onToggleCustomCredentials: () => void;
  onResetCustomCredentials: () => void;
  onStartOAuth: () => void;
  onFallbackToAppPassword: () => void;
  onOpenAuthGuide?: () => void;
  activeAuthUrl?: string | null;
  onCopyAuthUrl?: () => void;
  onReopenAuthUrl?: () => void;
  onCancelOAuth?: () => void;
}

export function OAuthLoginSection({
  fieldIds,
  providerId,
  emailFallback,
  oauthState,
  oauthError,
  showCustomCredentials,
  clientIdOverride,
  clientSecretOverride,
  clientIdInputRef,
  clientSecretInputRef,
  secretError,
  isAuthorizing,
  isSubmitting,
  canFallbackToAppPassword,
  onClientIdChange,
  onClientSecretChange,
  onToggleCustomCredentials,
  onResetCustomCredentials,
  onStartOAuth,
  onFallbackToAppPassword,
  onOpenAuthGuide,
  activeAuthUrl,
  onCopyAuthUrl,
  onReopenAuthUrl,
  onCancelOAuth,
}: OAuthLoginSectionProps) {
  const { t } = useTranslation("dialogs");
  const isGmail = providerId === "gmail";
  const isOutlook = providerId === "outlook";
  const isCustomPanelOpen =
    showCustomCredentials || oauthState?.status === "clientIdRequired";
  const hasFailureOrCancel =
    oauthState?.status === "cancelled" ||
    oauthState?.status === "failed" ||
    Boolean(oauthError);

  const clientSecretLabel = isGmail
    ? t("addAccount.oauth.secretLabelGmail")
    : t("addAccount.oauth.secretLabelOptional");
  const clientSecretPlaceholder = isGmail
    ? t("addAccount.oauth.secretPlaceholderGmail")
    : isOutlook
      ? t("addAccount.oauth.secretPlaceholderOutlook")
      : t("addAccount.oauth.secretPlaceholderDefault");
  const clientSecretHelper = isGmail
    ? t("addAccount.oauth.secretHelperGmail")
    : isOutlook
      ? t("addAccount.oauth.secretHelperOutlook")
      : t("addAccount.oauth.secretHelperDefault");

  return (
    <div className="space-y-3 rounded-lg border border-border bg-muted/25 p-3.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="space-y-0.5">
          <p className="text-xs font-semibold text-foreground">
            {t("addAccount.oauth.sectionTitle")}
          </p>
          <p className="text-[11px] text-muted-foreground">
            {t("addAccount.oauth.sectionDescription")}
          </p>
        </div>
        <Button
          type="button"
          variant={oauthState?.status === "authorized" ? "outline" : "default"}
          size="sm"
          disabled={isAuthorizing || isSubmitting}
          onClick={onStartOAuth}
          className="h-8 gap-1.5 text-xs"
        >
          {isAuthorizing ? (
            <>
              <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
              {t("addAccount.oauth.authorizingButton")}
            </>
          ) : (
            <>
              <GlobeIcon className="size-3.5" aria-hidden="true" />
              {oauthState?.status === "authorized"
                ? t("addAccount.oauth.reauthorizeButton")
                : t("addAccount.oauth.authorizeButton")}
            </>
          )}
        </Button>
      </div>

      {isAuthorizing && (activeAuthUrl || onCancelOAuth) && (
        <div className="flex flex-wrap items-center gap-1.5 rounded-md border border-border/80 bg-background/80 px-2.5 py-2">
          {activeAuthUrl && onCopyAuthUrl && (
            <Button
              type="button"
              variant="outline"
              size="xs"
              onClick={onCopyAuthUrl}
              className="h-7 gap-1 px-2 text-[11px]"
            >
              <CopyIcon className="size-3" aria-hidden="true" />
              {t("addAccount.oauth.copyAuthUrl")}
            </Button>
          )}
          {activeAuthUrl && onReopenAuthUrl && (
            <Button
              type="button"
              variant="outline"
              size="xs"
              onClick={onReopenAuthUrl}
              className="h-7 gap-1 px-2 text-[11px]"
            >
              <ExternalLinkIcon className="size-3" aria-hidden="true" />
              {t("addAccount.oauth.reopenBrowser")}
            </Button>
          )}
          {onCancelOAuth && (
            <Button
              type="button"
              variant="ghost"
              size="xs"
              onClick={onCancelOAuth}
              className="ml-auto h-7 gap-1 px-2 text-[11px] text-muted-foreground hover:text-foreground"
            >
              <XIcon className="size-3" aria-hidden="true" />
              {t("addAccount.oauth.cancelWaiting")}
            </Button>
          )}
        </div>
      )}

      {!isCustomPanelOpen && (
        <div className="flex flex-wrap items-center justify-between gap-2">
          <Button
            type="button"
            variant="ghost"
            size="xs"
            disabled={isAuthorizing || isSubmitting}
            onClick={onToggleCustomCredentials}
            className="h-6 px-2 text-[11px] text-muted-foreground hover:text-foreground"
          >
            {t("addAccount.oauth.useCustomCredentials")}
          </Button>
          {onOpenAuthGuide && (
            <Button
              type="button"
              variant="link"
              size="xs"
              disabled={isAuthorizing || isSubmitting}
              onClick={onOpenAuthGuide}
              className="h-auto gap-1 p-0 text-[11px] font-medium text-primary underline-offset-4 hover:underline"
            >
              <span>{t("addAccount.passwordSection.helpLink")}</span>
              <ExternalLinkIcon className="size-3" aria-hidden="true" />
            </Button>
          )}
        </div>
      )}

      {oauthError && (
        <Alert variant="destructive" className="py-2">
          <AlertTriangleIcon className="size-4" aria-hidden="true" />
          <AlertTitle className="text-xs font-semibold">
            {t("addAccount.oauth.errorTitle")}
          </AlertTitle>
          <AlertDescription className="text-xs">{oauthError}</AlertDescription>
        </Alert>
      )}

      {oauthState?.status === "authorized" && (
        <div
          role="status"
          aria-label={t("addAccount.oauth.statusAriaLabel")}
          className="space-y-1 rounded-md border border-emerald-500/35 bg-emerald-500/8 px-3 py-2 text-xs text-emerald-950 dark:border-emerald-400/25 dark:bg-emerald-400/10 dark:text-emerald-100"
        >
          <div className="flex items-center gap-1.5 font-semibold">
            <CheckCircle2Icon className="size-3.5 shrink-0" aria-hidden="true" />
            <span>{t("addAccount.oauth.authorizedTitle")}</span>
          </div>
          <p className="font-mono text-[11px] opacity-85">
            {t("addAccount.oauth.authorizedAccount", {
              account: oauthState.email ?? emailFallback,
            })}
            {oauthState.accessTokenExpiresAt
              ? t("addAccount.oauth.expiresSuffix", {
                  time: formatDateTimeLabel(oauthState.accessTokenExpiresAt),
                })
              : ""}
          </p>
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
              ? t("addAccount.oauth.cancelledTitle")
              : t("addAccount.oauth.failedTitle")}
          </AlertTitle>
          <AlertDescription className="text-xs">{oauthState.message}</AlertDescription>
        </Alert>
      )}

      {!isCustomPanelOpen && hasFailureOrCancel && canFallbackToAppPassword && (
        <div className="flex flex-wrap items-center gap-2">
          <Button
            type="button"
            variant="outline"
            size="xs"
            disabled={isAuthorizing || isSubmitting}
            onClick={onFallbackToAppPassword}
            className="h-7 bg-background px-2.5 text-[11px] text-foreground"
          >
            {t("addAccount.oauth.fallbackAppPassword")}
          </Button>
        </div>
      )}

      {isCustomPanelOpen && (
        <div
          role="status"
          aria-label={t("addAccount.oauth.customPanelAriaLabel")}
          className="space-y-3 rounded-md border border-amber-500/35 bg-amber-500/8 p-3 text-xs text-amber-950 dark:border-amber-400/30 dark:bg-amber-400/10 dark:text-amber-100"
        >
          <div className="space-y-1">
            <p className="font-semibold">
              {oauthState?.status === "clientIdRequired"
                ? t("addAccount.oauth.clientIdRequiredTitle")
                : t("addAccount.oauth.customCredentialsTitle")}
            </p>
            <p className="leading-relaxed opacity-90">
              {oauthState?.status === "clientIdRequired"
                ? oauthState.message
                : t("addAccount.oauth.customCredentialsHint")}
            </p>
          </div>

          <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
            <div className="space-y-1">
              <label
                htmlFor={fieldIds.oauthClientId}
                className="block text-[11px] font-medium"
              >
                {t("addAccount.oauth.clientIdLabel")}
              </label>
              <Input
                ref={clientIdInputRef}
                id={fieldIds.oauthClientId}
                value={clientIdOverride}
                onChange={(event) => onClientIdChange(event.target.value)}
                placeholder={t("addAccount.oauth.clientIdPlaceholder")}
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
                {clientSecretLabel}
              </label>
              <Input
                ref={clientSecretInputRef}
                id={fieldIds.oauthClientSecret}
                type="password"
                value={clientSecretOverride}
                onChange={(event) => onClientSecretChange(event.target.value)}
                placeholder={clientSecretPlaceholder}
                autoComplete="new-password"
                spellCheck={false}
                className="h-8 bg-background text-xs text-foreground"
              />
              <p className="text-[11px] leading-snug opacity-85">
                {clientSecretHelper}
              </p>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <Button
              type="button"
              size="xs"
              disabled={isAuthorizing || isSubmitting}
              onClick={onStartOAuth}
              className="h-7 gap-1 px-2.5 text-[11px]"
            >
              {t("addAccount.oauth.retryWithCustomButton")}
            </Button>
            <Button
              type="button"
              variant="outline"
              size="xs"
              disabled={isAuthorizing || isSubmitting}
              onClick={onResetCustomCredentials}
              className="h-7 bg-background px-2.5 text-[11px] text-foreground"
            >
              {t("addAccount.oauth.resetCustomButton")}
            </Button>
            {canFallbackToAppPassword && (
              <Button
                type="button"
                variant="outline"
                size="xs"
                disabled={isAuthorizing || isSubmitting}
                onClick={onFallbackToAppPassword}
                className="h-7 bg-background px-2.5 text-[11px] text-foreground"
              >
                {t("addAccount.oauth.fallbackAppPassword")}
              </Button>
            )}
          </div>
        </div>
      )}

      {secretError && (
        <p role="alert" className="text-xs text-destructive">
          {secretError}
        </p>
      )}
    </div>
  );
}
