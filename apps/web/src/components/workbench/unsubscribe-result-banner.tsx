import { useTranslation } from "react-i18next";
import {
  AlertTriangleIcon,
  CheckCircle2Icon,
  InfoIcon,
  MailIcon,
  RefreshCwIcon,
  ShieldAlertIcon,
  XIcon,
} from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { getSafeMailtoHref } from "@/lib/safe-mailto";
import type { UnsubscribeSenderResult } from "@/services/transport";

export interface UnsubscribeResultBannerProps {
  result: UnsubscribeSenderResult | null;
  error: string | null;
  isRetrying?: boolean;
  onRetry?: () => void;
  onDismiss?: () => void;
}

export function UnsubscribeResultBanner({
  result,
  error,
  isRetrying = false,
  onRetry,
  onDismiss,
}: UnsubscribeResultBannerProps) {
  const { t } = useTranslation("reading");

  if (!result && !error) {
    return null;
  }

  const dismissButton = onDismiss ? (
    <Tooltip>
      <TooltipTrigger
        render={
          <Button
            type="button"
            variant="ghost"
            size="icon-xs"
            aria-label={t("unsubscribe.dismissAria")}
            onClick={onDismiss}
            className="shrink-0 text-current/70 hover:text-current"
          />
        }
      >
        <XIcon className="size-3.5" aria-hidden="true" />
      </TooltipTrigger>
      <TooltipContent side="bottom">
        {t("unsubscribe.dismissAria")}
      </TooltipContent>
    </Tooltip>
  ) : null;

  if (error) {
    return (
      <Alert
        role="alert"
        variant="destructive"
        className="flex items-start justify-between gap-2 py-2.5 text-xs"
      >
        <div className="flex min-w-0 flex-1 items-start gap-2">
          <AlertTriangleIcon className="mt-0.5 size-4 shrink-0" aria-hidden="true" />
          <div className="min-w-0 flex-1 space-y-1.5">
            <AlertTitle className="text-xs font-semibold">
              {t("unsubscribe.errorTitle")}
            </AlertTitle>
            <AlertDescription className="text-xs">{error}</AlertDescription>
            {onRetry && (
              <Button
                type="button"
                variant="outline"
                size="xs"
                disabled={isRetrying}
                onClick={onRetry}
                className="h-6.5 gap-1 px-2 text-[11px]"
              >
                <RefreshCwIcon className="size-3" aria-hidden="true" />
                {t("unsubscribe.retry")}
              </Button>
            )}
          </div>
        </div>
        {dismissButton}
      </Alert>
    );
  }

  if (!result) {
    return null;
  }

  if (result.status === "unsubscribed") {
    return (
      <Alert
        role="status"
        aria-live="polite"
        className="flex items-start justify-between gap-2 border-emerald-500/30 bg-emerald-500/8 py-2.5 text-xs text-emerald-950 dark:border-emerald-400/25 dark:bg-emerald-400/10 dark:text-emerald-100"
      >
        <div className="flex min-w-0 flex-1 items-start gap-2">
          <CheckCircle2Icon
            className="mt-0.5 size-4 shrink-0 text-emerald-600 dark:text-emerald-400"
            aria-hidden="true"
          />
          <div className="min-w-0 flex-1 space-y-1">
            <div className="flex flex-wrap items-center gap-1.5">
              <AlertTitle className="text-xs font-semibold">
                {result.method === "rfc8058OneClick"
                  ? t("unsubscribe.rfc8058Title")
                  : t("unsubscribe.submittedTitle")}
              </AlertTitle>
              <Badge
                variant="outline"
                className="h-4.5 rounded-sm border-emerald-500/30 bg-emerald-500/10 px-1.5 text-[10px] text-emerald-800 dark:text-emerald-200"
              >
                {result.method === "rfc8058OneClick" ? "RFC 8058" : result.method}
              </Badge>
            </div>
            <AlertDescription className="text-xs text-emerald-900/90 dark:text-emerald-100/90">
              {result.message}
            </AlertDescription>
          </div>
        </div>
        {dismissButton}
      </Alert>
    );
  }

  if (result.status === "mailtoRequired") {
    const safeMailtoHref = getSafeMailtoHref(result.target);
    return (
      <Alert
        role="status"
        aria-live="polite"
        className="flex items-start justify-between gap-2 border-amber-500/35 bg-amber-500/8 py-2.5 text-xs text-amber-950 dark:border-amber-400/30 dark:bg-amber-400/10 dark:text-amber-100"
      >
        <div className="flex min-w-0 flex-1 items-start gap-2">
          <MailIcon
            className="mt-0.5 size-4 shrink-0 text-amber-600 dark:text-amber-300"
            aria-hidden="true"
          />
          <div className="min-w-0 flex-1 space-y-2">
            <div className="flex flex-wrap items-center gap-1.5">
              <AlertTitle className="text-xs font-semibold">
                {t("unsubscribe.mailtoTitle")}
              </AlertTitle>
              <Badge
                variant="outline"
                className="h-4.5 rounded-sm border-amber-500/30 px-1.5 text-[10px] text-amber-900 dark:text-amber-200"
              >
                {t("unsubscribe.mailtoBadge")}
              </Badge>
            </div>
            <AlertDescription className="text-xs text-amber-900/90 dark:text-amber-100/90">
              {result.message}
            </AlertDescription>
            {safeMailtoHref ? (
              <div className="flex flex-wrap items-center gap-2">
                <a
                  href={safeMailtoHref}
                  rel="noopener noreferrer"
                  className="inline-flex h-7 items-center gap-1.5 rounded-md border border-amber-600/30 bg-background px-2.5 text-xs font-medium text-amber-950 shadow-xs transition-colors hover:bg-muted dark:border-amber-400/30 dark:text-amber-100"
                >
                  <MailIcon className="size-3.5" aria-hidden="true" />
                  {t("unsubscribe.openMailto")}
                </a>
                <code className="max-w-full truncate rounded bg-background/70 px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground">
                  {safeMailtoHref}
                </code>
              </div>
            ) : (
              <div className="flex items-center gap-1.5 rounded-md border border-destructive/30 bg-destructive/10 px-2.5 py-1.5 text-xs text-destructive">
                <ShieldAlertIcon className="size-3.5 shrink-0" aria-hidden="true" />
                <span>{t("unsubscribe.unsafeMailto")}</span>
              </div>
            )}
          </div>
        </div>
        {dismissButton}
      </Alert>
    );
  }

  if (result.status === "unsupported") {
    return (
      <Alert
        role="status"
        aria-live="polite"
        className="flex items-start justify-between gap-2 border-border bg-muted/50 py-2.5 text-xs"
      >
        <div className="flex min-w-0 flex-1 items-start gap-2">
          <InfoIcon className="mt-0.5 size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
          <div className="min-w-0 flex-1 space-y-1">
            <AlertTitle className="text-xs font-semibold">
              {t("unsubscribe.unsupportedTitle")}
            </AlertTitle>
            <AlertDescription className="text-xs">{result.message}</AlertDescription>
          </div>
        </div>
        {dismissButton}
      </Alert>
    );
  }

  return (
    <Alert
      role="alert"
      variant="destructive"
      className="flex items-start justify-between gap-2 py-2.5 text-xs"
    >
      <div className="flex min-w-0 flex-1 items-start gap-2">
        <AlertTriangleIcon className="mt-0.5 size-4 shrink-0" aria-hidden="true" />
        <div className="min-w-0 flex-1 space-y-1.5">
          <AlertTitle className="text-xs font-semibold">
            {t("unsubscribe.failedTitle")}
          </AlertTitle>
          <AlertDescription className="text-xs">{result.message}</AlertDescription>
          {onRetry && (
            <Button
              type="button"
              variant="outline"
              size="xs"
              disabled={isRetrying}
              onClick={onRetry}
              className="h-6.5 gap-1 px-2 text-[11px]"
            >
              <RefreshCwIcon className="size-3" aria-hidden="true" />
              {t("unsubscribe.retry")}
            </Button>
          )}
        </div>
      </div>
      {dismissButton}
    </Alert>
  );
}
