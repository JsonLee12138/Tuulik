import { useId } from "react";
import { useTranslation } from "react-i18next";
import {
  KeyRoundIcon,
  PencilIcon,
  RefreshCwIcon,
  ShieldAlertIcon,
  ShieldCheckIcon,
  Trash2Icon,
} from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import { Skeleton } from "@/components/ui/skeleton";
import { formatScheduleLabel } from "@/lib/format";
import { cn } from "@/lib/utils";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import type { CredentialKind, CredentialSummary } from "@/services/transport";

export interface CredentialListProps {
  credentials: CredentialSummary[];
  isLoading: boolean;
  isFetching: boolean;
  error: unknown;
  editingCredentialId: string | null;
  headingLevel: 2 | 3;
  onRefresh: () => void;
  onEdit: (credential: CredentialSummary) => void;
  onDelete: (credential: CredentialSummary) => void;
}

export function CredentialList({
  credentials,
  isLoading,
  isFetching,
  error,
  editingCredentialId,
  headingLevel,
  onRefresh,
  onEdit,
  onDelete,
}: CredentialListProps) {
  const { t } = useTranslation("settings");
  const headingId = useId();
  const HeadingTag = headingLevel === 2 ? "h2" : "h3";

  const getKindLabel = (kind: CredentialKind) => {
    switch (kind) {
      case "mailPassword":
        return t("credentials.kinds.mailPassword");
      case "mailOauthToken":
        return t("credentials.kinds.mailOauthToken");
      case "aiApiKey":
        return t("credentials.kinds.aiApiKey");
      case "custom":
        return t("credentials.kinds.custom");
    }
  };

  return (
    <section aria-labelledby={headingId} className="space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <HeadingTag
            id={headingId}
            className="text-sm font-semibold tracking-tight text-foreground"
          >
            {t("credentials.list.title")}
          </HeadingTag>
          {!isLoading && !error && (
            <Badge
              variant="secondary"
              className="h-5 rounded-full px-2 text-[11px] tabular-nums"
            >
              {credentials.length}
            </Badge>
          )}
        </div>

        <Button
          type="button"
          variant="ghost"
          size="xs"
          onClick={onRefresh}
          disabled={isFetching}
          className="text-muted-foreground hover:text-foreground"
        >
          <RefreshCwIcon
            className={cn("size-3", isFetching && "animate-spin")}
            aria-hidden="true"
          />
          {t("common.refresh")}
        </Button>
      </div>

      {isLoading ? (
        <div
          className="space-y-2.5"
          role="status"
          aria-label={t("credentials.list.loadingLabel")}
        >
          <Skeleton className="h-24 w-full rounded-xl" />
          <Skeleton className="h-24 w-full rounded-xl" />
        </div>
      ) : error ? (
        <Alert variant="destructive">
          <AlertTitle>{t("credentials.list.loadErrorTitle")}</AlertTitle>
          <AlertDescription className="mt-1 space-y-2">
            <p>
              {sanitizeCredentialError(
                error,
                undefined,
                t("credentials.list.loadErrorFallback"),
              )}
            </p>
            <Button type="button" variant="outline" size="sm" onClick={onRefresh}>
              <RefreshCwIcon className="size-3.5" aria-hidden="true" />
              {t("common.reload")}
            </Button>
          </AlertDescription>
        </Alert>
      ) : credentials.length === 0 ? (
        <Empty className="border border-dashed border-border py-8">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <KeyRoundIcon className="size-5" aria-hidden="true" />
            </EmptyMedia>
            <EmptyTitle className="text-sm">
              {t("credentials.list.emptyTitle")}
            </EmptyTitle>
            <EmptyDescription className="text-xs">
              {t("credentials.list.emptyDescription")}
            </EmptyDescription>
          </EmptyHeader>
        </Empty>
      ) : (
        <ul aria-label={t("credentials.list.listAriaLabel")} className="space-y-2.5">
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
                            {credential.configured
                              ? t("credentials.list.encryptedBadge")
                              : t("credentials.list.unconfiguredBadge")}
                          </Badge>
                          <Badge
                            variant="secondary"
                            className="h-5 rounded-sm px-1.5 text-[10px]"
                          >
                            {getKindLabel(credential.kind)}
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
                          aria-label={t("credentials.list.updateAria", {
                            label: credential.label,
                          })}
                          onClick={() => onEdit(credential)}
                        >
                          <PencilIcon className="size-3" aria-hidden="true" />
                          {t("credentials.list.updateButton")}
                        </Button>
                        <Button
                          type="button"
                          variant="ghost"
                          size="xs"
                          aria-label={t("credentials.list.deleteAria", {
                            label: credential.label,
                          })}
                          onClick={() => onDelete(credential)}
                          className="text-muted-foreground hover:bg-destructive/10 hover:text-destructive"
                        >
                          <Trash2Icon className="size-3" aria-hidden="true" />
                          {t("common.delete")}
                        </Button>
                      </div>
                    </div>
                  </CardHeader>

                  <CardContent className="flex flex-wrap items-center justify-between gap-2 border-t border-border/60 px-4 pt-2 pb-0 text-[11px] text-muted-foreground">
                    <span>{t("credentials.list.redactedNote")}</span>
                    <span className="tabular-nums">
                      {t("credentials.list.updatedAt", {
                        time: formatScheduleLabel(credential.updatedAt),
                      })}
                    </span>
                  </CardContent>
                </Card>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
