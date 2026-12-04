import { useMemo, useState } from "react";
import {
  AlertTriangleIcon,
  Loader2Icon,
  MailIcon,
  MailPlusIcon,
  PlusIcon,
  RefreshCwIcon,
  ShieldCheckIcon,
  Trash2Icon,
} from "lucide-react";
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
  getProviderLabel,
  getSyncStatusMeta,
} from "@/lib/format";
import { cn } from "@/lib/utils";
import { sanitizeCredentialError, useCredentials } from "@/services/queries/credentials";
import { useTriggerAccountSync } from "@/services/queries/messages";
import { useAccounts } from "@/services/queries/workbench";
import type { AccountSummary, CredentialSummary } from "@/services/transport";
import { DeleteAccountDialog } from "./delete-account-dialog";

function resolveAuthMethodBadge(
  account: AccountSummary,
  credentials: CredentialSummary[],
): string {
  const emailLower = account.email.trim().toLowerCase();
  const matchedCredential = credentials.find(
    (cred) => cred.accountOrProvider.trim().toLowerCase() === emailLower,
  );
  if (matchedCredential) {
    return matchedCredential.kind === "mailOauthToken"
      ? "OAuth2 (PKCE)"
      : "客户端授权码 / 密码";
  }
  switch (account.providerId) {
    case "gmail":
    case "outlook":
      return "OAuth2 / 应用密码";
    case "netease_163":
    case "netease_126":
    case "netease_yeah":
    case "qq":
    case "icloud":
      return "客户端授权码";
    default:
      return "IMAP TLS 凭据";
  }
}

export function AccountsSettingsPanel() {
  const accountsQuery = useAccounts();
  const credentialsQuery = useCredentials();
  const syncMutation = useTriggerAccountSync();

  const [addAccountOpen, setAddAccountOpen] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<AccountSummary | null>(null);
  const [syncingAccountId, setSyncingAccountId] = useState<string | null>(null);

  const accounts = useMemo(() => accountsQuery.data ?? [], [accountsQuery.data]);
  const credentials = useMemo(
    () => credentialsQuery.data ?? [],
    [credentialsQuery.data],
  );

  const handleSync = async (account?: AccountSummary) => {
    const targetId = account?.id;
    setSyncingAccountId(targetId ?? "__all__");
    try {
      const result = await syncMutation.mutateAsync(
        targetId ? { accountId: targetId } : {},
      );
      if (result.errors.length > 0) {
        const firstErr = sanitizeCredentialError(
          result.errors[0]?.message,
          undefined,
          "部分账号同步异常",
        );
        toast.add({
          type: "warning",
          title: account ? `${account.displayName} 同步存在异常` : "同步存在异常",
          description: firstErr,
        });
        return;
      }
      toast.add({
        type: "success",
        title: account ? `已同步 ${account.displayName}` : "全部邮箱账号同步完成",
        description: `共同步 ${result.syncedAccounts} 个账号，新拉取 ${result.fetchedMessages} 封邮件。`,
      });
    } catch (error) {
      toast.add({
        type: "error",
        title: "同步邮箱账号失败",
        description: sanitizeCredentialError(
          error,
          undefined,
          "同步请求未完成，请检查网络连接或守护进程状态。",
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
              <CardTitle className="text-sm font-semibold">已连接邮箱账号</CardTitle>
              <Badge variant="secondary" className="h-5 rounded-sm px-1.5 text-[11px] tabular-nums">
                {accounts.length} 个
              </Badge>
            </div>

            <div className="flex shrink-0 flex-wrap items-center gap-1.5">
              {accounts.length > 0 && (
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={syncMutation.isPending}
                  onClick={() => void handleSync()}
                  className="h-8 gap-1.5 text-xs"
                >
                  <RefreshCwIcon
                    className={cn(
                      "size-3.5",
                      syncingAccountId === "__all__" && "animate-spin",
                    )}
                    aria-hidden="true"
                  />
                  <span>全部同步</span>
                </Button>
              )}
              <Button
                type="button"
                size="sm"
                onClick={() => setAddAccountOpen(true)}
                className="h-8 gap-1.5 text-xs"
              >
                <PlusIcon className="size-3.5" aria-hidden="true" />
                <span>添加新账号</span>
              </Button>
            </div>
          </div>
          <CardDescription className="text-xs">
            支持 Gmail / Outlook OAuth2 浏览器授权、QQ / 网易 163 授权码、iCloud 应用专用密码及自定义企业邮局。
          </CardDescription>
        </CardHeader>

        <CardContent className="px-4 py-0 sm:px-5">
          {accountsQuery.isLoading ? (
            <div
              className="space-y-2.5"
              role="status"
              aria-label="正在加载已连接邮箱账号"
            >
              <Skeleton className="h-20 w-full rounded-lg" />
              <Skeleton className="h-20 w-full rounded-lg" />
            </div>
          ) : accountsQuery.error ? (
            <Alert variant="destructive">
              <AlertTriangleIcon className="size-4" aria-hidden="true" />
              <AlertTitle className="text-xs font-semibold">
                读取邮箱账号列表失败
              </AlertTitle>
              <AlertDescription className="mt-1 space-y-2 text-xs">
                <p>
                  {sanitizeCredentialError(
                    accountsQuery.error,
                    undefined,
                    "无法从守护进程读取已连接邮箱账号，请检查连接后重试。",
                  )}
                </p>
                <Button
                  type="button"
                  variant="outline"
                  size="xs"
                  onClick={() => void accountsQuery.refetch()}
                >
                  <RefreshCwIcon className="size-3" aria-hidden="true" />
                  重试加载
                </Button>
              </AlertDescription>
            </Alert>
          ) : accounts.length === 0 ? (
            <Empty className="rounded-lg border border-dashed border-border py-10">
              <EmptyHeader>
                <EmptyMedia variant="icon">
                  <MailPlusIcon className="size-5" aria-hidden="true" />
                </EmptyMedia>
                <EmptyTitle className="text-sm">暂未连接任何邮箱账号</EmptyTitle>
                <EmptyDescription className="text-xs">
                  添加您的首个个人或工作邮箱账号，开启本地加密同步与智能分拣。
                </EmptyDescription>
              </EmptyHeader>
              <EmptyContent>
                <Button
                  type="button"
                  size="sm"
                  onClick={() => setAddAccountOpen(true)}
                  className="gap-1.5"
                >
                  <PlusIcon className="size-3.5" aria-hidden="true" />
                  添加首个邮箱账号
                </Button>
              </EmptyContent>
            </Empty>
          ) : (
            <ul
              aria-label="已连接邮箱账号列表"
              className="space-y-2.5"
            >
              {accounts.map((account) => {
                const syncMeta = getSyncStatusMeta(account.syncStatus);
                const authLabel = resolveAuthMethodBadge(account, credentials);
                const isSyncingThis =
                  syncMutation.isPending && syncingAccountId === account.id;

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
                        <span className="tabular-nums">未读 {account.unreadCount} 封</span>
                        <span aria-hidden="true">·</span>
                        <span>
                          {account.lastSyncAt
                            ? `最近同步 ${formatRelativeTime(account.lastSyncAt)}（${formatDateTimeLabel(account.lastSyncAt)}）`
                            : "尚未完成首次同步"}
                        </span>
                      </div>

                      {account.lastError && (
                        <p
                          role="alert"
                          className="rounded border border-destructive/30 bg-destructive/8 px-2.5 py-1.5 text-[11px] text-destructive"
                        >
                          {sanitizeCredentialError(
                            account.lastError,
                            undefined,
                            "连接异常，请重新测试或更新授权凭据",
                          )}
                        </p>
                      )}
                    </div>

                    <div className="flex shrink-0 items-center gap-1.5">
                      <Button
                        type="button"
                        variant="outline"
                        size="xs"
                        disabled={syncMutation.isPending}
                        onClick={() => void handleSync(account)}
                        aria-label={`立即同步：${account.email}`}
                        className="h-7 gap-1 px-2.5 text-[11px]"
                      >
                        {isSyncingThis ? (
                          <Loader2Icon className="size-3 animate-spin" aria-hidden="true" />
                        ) : (
                          <RefreshCwIcon className="size-3" aria-hidden="true" />
                        )}
                        <span>立即同步</span>
                      </Button>

                      <Button
                        type="button"
                        variant="ghost"
                        size="xs"
                        onClick={() => setDeleteTarget(account)}
                        aria-label={`删除账号：${account.email}`}
                        className="h-7 gap-1 px-2 text-[11px] text-destructive hover:bg-destructive/10 hover:text-destructive"
                      >
                        <Trash2Icon className="size-3" aria-hidden="true" />
                        <span>删除账号</span>
                      </Button>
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

      <DeleteAccountDialog
        target={deleteTarget}
        onClose={() => setDeleteTarget(null)}
      />
    </div>
  );
}
