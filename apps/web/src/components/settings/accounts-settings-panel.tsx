import { useMemo, useState } from "react";
import {
  KeyRoundIcon,
  PencilIcon,
  Trash2Icon,
} from "@animateicons/react/lucide";
import {
  AlertTriangleIcon,
  Loader2Icon,
  MailIcon,
  MailPlusIcon,
  RefreshCwIcon,
  ShieldCheckIcon,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { AnimatedIconButton } from "@/components/settings/animated-icon-button";
import { PlusIcon as AnimatedPlusIcon } from "@/lib/animated-icons";
import { requestReauthorizeAccount } from "@/hooks/use-daemon-events";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import { Skeleton } from "@/components/ui/skeleton";
import { toast } from "@/components/ui/toast";
import { AddAccountDialog } from "@/components/workbench/add-account-dialog";
import {
  formatDateTimeLabel,
  formatRelativeTime,
  formatUserFacingSyncError,
  getLocalizedSyncStatusMeta,
  getProviderLabel,
} from "@/lib/format";
import { cn } from "@/lib/utils";
import { useCredentials } from "@/services/queries/credentials";
import { useTriggerAccountSync } from "@/services/queries/messages";
import { useAccounts } from "@/services/queries/workbench";
import type { AccountSummary, CredentialSummary } from "@/services/transport";
import { DeleteAccountDialog } from "./delete-account-dialog";
import { EditAccountDialog } from "./edit-account-dialog";

function resolveAuthMethodBadge(
  account: AccountSummary,
  credentials: CredentialSummary[],
  labels: {
    oauth: string;
    appPasswordOrCode: string;
    oauthOrAppPassword: string;
    appAuthCode: string;
    imapTls: string;
  },
): string {
  if (account.authMode === "oauth2Pkce") {
    return labels.oauth;
  }
  if (account.authMode === "appPassword" || account.authMode === "basicTls") {
    return labels.appPasswordOrCode;
  }
  const emailLower = account.email.trim().toLowerCase();
  const idMatch = credentials.find((cred) => cred.id === account.id);
  const emailMatches = credentials.filter(
    (cred) => cred.accountOrProvider.trim().toLowerCase() === emailLower,
  );
  const matchedCredential =
    idMatch ?? (emailMatches.length === 1 ? emailMatches[0] : undefined);
  if (matchedCredential) {
    return matchedCredential.kind === "mailOauthToken"
      ? labels.oauth
      : labels.appPasswordOrCode;
  }
  switch (account.providerId) {
    case "gmail":
    case "outlook":
      return labels.oauthOrAppPassword;
    case "netease_163":
    case "netease_126":
    case "netease_yeah":
    case "qq":
    case "icloud":
      return labels.appAuthCode;
    default:
      return labels.imapTls;
  }
}

export function AccountsSettingsPanel() {
  const { t } = useTranslation(["settings", "sync"]);
  const accountsQuery = useAccounts();
  const credentialsQuery = useCredentials();
  const syncMutation = useTriggerAccountSync();

  const [addAccountOpen, setAddAccountOpen] = useState(false);
  const [editTarget, setEditTarget] = useState<AccountSummary | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<AccountSummary | null>(null);
  const [syncingAccountId, setSyncingAccountId] = useState<string | null>(null);

  const accounts = useMemo(() => accountsQuery.data ?? [], [accountsQuery.data]);
  const credentials = useMemo(
    () => credentialsQuery.data ?? [],
    [credentialsQuery.data],
  );
  const anyAccountSyncing = accounts.some((item) => item.syncStatus === "syncing");
  const isAllSyncing =
    (syncMutation.isPending && syncingAccountId === "__all__") || anyAccountSyncing;

  const handleSync = async (account?: AccountSummary) => {
    const targetId = account?.id;
    if (syncMutation.isPending) {
      return;
    }
    setSyncingAccountId(targetId ?? "__all__");
    try {
      const result = await syncMutation.mutateAsync(
        targetId ? { accountId: targetId } : {},
      );
      if (result.errors.length > 0) {
        const firstErr = formatUserFacingSyncError(result.errors[0]?.message);
        toast.add({
          type: "warning",
          title: account
            ? t("sync:toast.accountSyncWarningTitle", { name: account.displayName })
            : t("sync:toast.allSyncWarningTitle"),
          description: firstErr,
        });
      }
    } catch (error) {
      toast.add({
        type: "error",
        title: t("sync:toast.syncRequestFailedTitle"),
        description: formatUserFacingSyncError(
          error,
          t("sync:toast.syncRequestFailedDescription"),
        ),
      });
    } finally {
      setSyncingAccountId(null);
    }
  };

  return (
    <div className="space-y-5">
      <Card className="gap-4 py-4 shadow-none">
        <CardHeader className="px-4 py-0 sm:px-5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex min-w-0 items-center gap-2">
              <MailIcon className="size-4 shrink-0 text-foreground" aria-hidden="true" />
              <CardTitle className="text-sm font-semibold">
                {t("settings:accounts.title")}
              </CardTitle>
              <Badge variant="secondary" className="h-5 rounded-sm px-1.5 text-[11px] tabular-nums">
                {t("settings:accounts.countBadge", { count: accounts.length })}
              </Badge>
            </div>

            <div className="flex shrink-0 flex-wrap items-center gap-1.5">
              {accounts.length > 0 && (
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={syncMutation.isPending || anyAccountSyncing}
                  onClick={() => void handleSync()}
                  className="h-8 gap-1.5 text-xs"
                >
                  <RefreshCwIcon
                    className={cn(
                      "size-3.5",
                      isAllSyncing && "animate-spin",
                    )}
                    aria-hidden="true"
                  />
                  <span>{t("settings:accounts.syncAll")}</span>
                </Button>
              )}
              <AnimatedIconButton
                type="button"
                size="sm"
                onClick={() => setAddAccountOpen(true)}
                className="h-8 gap-1.5 text-xs"
                renderIcon={(iconProps) => (
                  <AnimatedPlusIcon size={14} className="size-3.5" {...iconProps} />
                )}
              >
                <span>{t("settings:accounts.addNew")}</span>
              </AnimatedIconButton>
            </div>
          </div>
          <CardDescription className="text-xs">
            {t("settings:accounts.description")}
          </CardDescription>
        </CardHeader>

        <CardContent className="px-4 py-0 sm:px-5">
          {accountsQuery.isLoading ? (
            <div
              className="space-y-2.5"
              role="status"
              aria-label={t("settings:accounts.loadingLabel")}
            >
              <Skeleton className="h-20 w-full rounded-lg" />
              <Skeleton className="h-20 w-full rounded-lg" />
            </div>
          ) : accountsQuery.error ? (
            <Alert variant="destructive">
              <AlertTriangleIcon className="size-4" aria-hidden="true" />
              <AlertTitle className="text-xs font-semibold">
                {t("settings:accounts.loadErrorTitle")}
              </AlertTitle>
              <AlertDescription className="mt-1 space-y-2 text-xs">
                <p>
                  {formatUserFacingSyncError(
                    accountsQuery.error,
                    t("settings:accounts.loadErrorFallback"),
                  )}
                </p>
                <Button
                  type="button"
                  variant="outline"
                  size="xs"
                  onClick={() => void accountsQuery.refetch()}
                >
                  <RefreshCwIcon className="size-3" aria-hidden="true" />
                  {t("settings:accounts.retryLoad")}
                </Button>
              </AlertDescription>
            </Alert>
          ) : accounts.length === 0 ? (
            <Empty className="rounded-lg border border-dashed border-border py-10">
              <EmptyHeader>
                <EmptyMedia variant="icon">
                  <MailPlusIcon className="size-5" aria-hidden="true" />
                </EmptyMedia>
                <EmptyTitle className="text-sm">
                  {t("settings:accounts.emptyTitle")}
                </EmptyTitle>
                <EmptyDescription className="text-xs">
                  {t("settings:accounts.emptyDescription")}
                </EmptyDescription>
              </EmptyHeader>
              <EmptyContent>
                <AnimatedIconButton
                  type="button"
                  size="sm"
                  onClick={() => setAddAccountOpen(true)}
                  className="gap-1.5"
                  renderIcon={(iconProps) => (
                    <AnimatedPlusIcon size={14} className="size-3.5" {...iconProps} />
                  )}
                >
                  {t("settings:accounts.addFirst")}
                </AnimatedIconButton>
              </EmptyContent>
            </Empty>
          ) : (
            <ul
              aria-label={t("settings:accounts.listAriaLabel")}
              className="space-y-2.5"
            >
              {accounts.map((account) => {
                const syncMeta = getLocalizedSyncStatusMeta(account.syncStatus);
                const authLabel = resolveAuthMethodBadge(account, credentials, {
                  oauth: t("settings:accounts.authBadge.oauth"),
                  appPasswordOrCode: t("settings:accounts.authBadge.appPasswordOrCode"),
                  oauthOrAppPassword: t("settings:accounts.authBadge.oauthOrAppPassword"),
                  appAuthCode: t("settings:accounts.authBadge.appAuthCode"),
                  imapTls: t("settings:accounts.authBadge.imapTls"),
                });
                const isSyncingThis =
                  account.syncStatus === "syncing" ||
                  (syncMutation.isPending &&
                    (syncingAccountId === account.id || syncingAccountId === "__all__"));

                return (
                  <li
                    key={account.id}
                    className="flex flex-col gap-3 rounded-lg border border-border bg-card p-3.5 sm:flex-row sm:items-center sm:justify-between"
                  >
                    <div className="min-w-0 flex-1 space-y-1.5">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <span className="truncate text-sm font-semibold text-foreground">
                          {account.displayName}
                        </span>
                        <Badge variant="secondary" className="h-4.5 rounded-sm px-1.5 text-[10px]">
                          {getProviderLabel(account.providerId)}
                        </Badge>
                        <Badge variant="outline" className="h-4.5 gap-1 rounded-sm px-1.5 text-[10px]">
                          <ShieldCheckIcon className="size-2.5" aria-hidden="true" />
                          {authLabel}
                        </Badge>
                        <span className="inline-flex items-center gap-1.5 rounded-full border border-border bg-muted/40 px-2 py-0.5 text-[10px] font-medium text-foreground">
                          <span
                            aria-hidden="true"
                            className={cn("size-1.5 rounded-full", syncMeta.dotClass)}
                          />
                          {syncMeta.label}
                        </span>
                      </div>

                      <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted-foreground">
                        <code className="truncate font-mono text-[11px] text-foreground/90">
                          {account.email}
                        </code>
                        <span aria-hidden="true">·</span>
                        <span className="tabular-nums">
                          {t("settings:accounts.unreadCount", {
                            count: account.unreadCount,
                          })}
                        </span>
                        <span aria-hidden="true">·</span>
                        <span>
                          {account.lastSyncAt
                            ? t("settings:accounts.lastSyncAt", {
                                relative: formatRelativeTime(account.lastSyncAt),
                                absolute: formatDateTimeLabel(account.lastSyncAt),
                              })
                            : t("settings:accounts.neverSynced")}
                        </span>
                      </div>
                    </div>

                    <div className="flex shrink-0 items-center gap-1.5">
                      {account.syncStatus === "authExpired" && (
                        <AnimatedIconButton
                          type="button"
                          variant="default"
                          size="xs"
                          onClick={() =>
                            requestReauthorizeAccount(
                              account.id,
                              account.lastError,
                            )
                          }
                          aria-label={t("settings:accounts.reauthorizeAria", {
                            email: account.email,
                          })}
                          className="h-7 gap-1 px-2.5 text-[11px]"
                          renderIcon={(iconProps) => (
                            <KeyRoundIcon
                              size={12}
                              className="size-3"
                              {...iconProps}
                            />
                          )}
                        >
                          <span>{t("settings:accounts.reauthorize")}</span>
                        </AnimatedIconButton>
                      )}

                      <AnimatedIconButton
                        type="button"
                        variant="outline"
                        size="xs"
                        onClick={() => setEditTarget(account)}
                        aria-label={t("settings:accounts.editAccountAria", {
                          email: account.email,
                        })}
                        className="h-7 gap-1 px-2.5 text-[11px]"
                        renderIcon={(iconProps) => (
                          <PencilIcon size={12} className="size-3" {...iconProps} />
                        )}
                      >
                        <span>{t("settings:accounts.editAccount")}</span>
                      </AnimatedIconButton>

                      <Button
                        type="button"
                        variant="outline"
                        size="xs"
                        disabled={syncMutation.isPending || isSyncingThis}
                        onClick={() => void handleSync(account)}
                        aria-label={t("settings:accounts.syncNowAria", {
                          email: account.email,
                        })}
                        className="h-7 gap-1 px-2.5 text-[11px]"
                      >
                        {isSyncingThis ? (
                          <Loader2Icon className="size-3 animate-spin" aria-hidden="true" />
                        ) : (
                          <RefreshCwIcon className="size-3" aria-hidden="true" />
                        )}
                        <span>{t("settings:accounts.syncNow")}</span>
                      </Button>

                      <AnimatedIconButton
                        type="button"
                        variant="ghost"
                        size="xs"
                        onClick={() => setDeleteTarget(account)}
                        aria-label={t("settings:accounts.deleteAccountAria", {
                          email: account.email,
                        })}
                        className="h-7 gap-1 px-2 text-[11px] text-destructive hover:bg-destructive/10 hover:text-destructive"
                        renderIcon={(iconProps) => (
                          <Trash2Icon size={12} className="size-3" {...iconProps} />
                        )}
                      >
                        <span>{t("settings:accounts.deleteAccount")}</span>
                      </AnimatedIconButton>
                    </div>
                  </li>
                );
              })}
            </ul>
          )}
        </CardContent>
      </Card>

      <AddAccountDialog
        open={addAccountOpen}
        onOpenChange={setAddAccountOpen}
      />

      <EditAccountDialog
        account={editTarget}
        open={editTarget !== null}
        onOpenChange={(nextOpen) => {
          if (!nextOpen) {
            setEditTarget(null);
          }
        }}
      />

      <DeleteAccountDialog
        target={deleteTarget}
        onClose={() => setDeleteTarget(null)}
      />
    </div>
  );
}
