import { AlertTriangleIcon, CheckCircle2Icon } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Badge } from "@/components/ui/badge";
import { formatLatencyMs } from "@/lib/format";
import { cn } from "@/lib/utils";
import type { TestAccountConnectionResult } from "@/services/transport";

export interface ConnectionTestBannerProps {
  connectionResult: TestAccountConnectionResult | null;
  connectionError: string | null;
}

export function ConnectionTestBanner({
  connectionResult,
  connectionError,
}: ConnectionTestBannerProps) {
  const { t } = useTranslation("dialogs");
  if (!connectionResult && !connectionError) {
    return null;
  }

  const failed = Boolean(connectionError || !connectionResult?.ok);

  return (
    <div
      role="status"
      aria-live="polite"
      aria-label={t("addAccount.connectionTest.ariaLabel")}
      className={cn(
        "space-y-2 rounded-lg border p-3 text-xs",
        failed
          ? "border-destructive/40 bg-destructive/8 text-destructive"
          : "border-emerald-500/35 bg-emerald-500/8 text-emerald-950 dark:border-emerald-400/25 dark:bg-emerald-400/10 dark:text-emerald-100",
      )}
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="flex items-center gap-1.5 font-semibold">
          {failed ? (
            <AlertTriangleIcon className="size-3.5 shrink-0" aria-hidden="true" />
          ) : (
            <CheckCircle2Icon className="size-3.5 shrink-0" aria-hidden="true" />
          )}
          <span>
            {failed
              ? t("addAccount.connectionTest.failedTitle")
              : t("addAccount.connectionTest.passedTitle")}
          </span>
        </span>

        {connectionResult?.imapLatencyMs != null && (
          <Badge variant="outline" className="h-4.5 px-1.5 text-[10px] tabular-nums">
            {formatLatencyMs(connectionResult.imapLatencyMs)}
          </Badge>
        )}
      </div>

      <p className="leading-relaxed">
        {connectionError ?? connectionResult?.message}
      </p>

      {connectionResult && connectionResult.detectedCapabilities.length > 0 && (
        <div className="flex flex-wrap items-center gap-1">
          {connectionResult.detectedCapabilities.map((cap) => (
            <Badge
              key={cap}
              variant="secondary"
              className="h-4.5 rounded-sm px-1.5 font-mono text-[10px]"
            >
              {cap}
            </Badge>
          ))}
        </div>
      )}
    </div>
  );
}
