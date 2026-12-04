import {
  AlertTriangleIcon,
  CheckCircle2Icon,
  GlobeIcon,
  Loader2Icon,
} from "lucide-react";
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
  emailFallback: string;
  oauthState: Omit<StartOAuthLoginResult, "tokenPayloadJson"> | null;
  oauthError: string | null;
  clientIdOverride: string;
  clientSecretOverride: string;
  secretError?: string;
  isAuthorizing: boolean;
  isSubmitting: boolean;
  canFallbackToAppPassword: boolean;
  onClientIdChange: (value: string) => void;
  onClientSecretChange: (value: string) => void;
  onStartOAuth: () => void;
  onFallbackToAppPassword: () => void;
}

export function OAuthLoginSection({
  fieldIds,
  emailFallback,
  oauthState,
  oauthError,
  clientIdOverride,
  clientSecretOverride,
  secretError,
  isAuthorizing,
  isSubmitting,
  canFallbackToAppPassword,
  onClientIdChange,
  onClientSecretChange,
  onStartOAuth,
  onFallbackToAppPassword,
}: OAuthLoginSectionProps) {
  return (
    <div className="space-y-3 rounded-lg border border-border bg-muted/25 p-3.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="space-y-0.5">
          <p className="text-xs font-semibold text-foreground">
            OAuth2 PKCE 浏览器安全授权
          </p>
          <p className="text-[11px] text-muted-foreground">
            通过系统默认浏览器完成官方授权并由本地 127.0.0.1 临时回调接收令牌，无需输入账户主密码。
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
              等待浏览器完成授权...
            </>
          ) : (
            <>
              <GlobeIcon className="size-3.5" aria-hidden="true" />
              {oauthState?.status === "authorized"
                ? "重新授权登录"
                : "使用浏览器授权登录"}
            </>
          )}
        </Button>
      </div>

      {oauthError && (
        <Alert variant="destructive" className="py-2">
          <AlertTriangleIcon className="size-4" aria-hidden="true" />
          <AlertTitle className="text-xs font-semibold">OAuth2 授权失败</AlertTitle>
          <AlertDescription className="text-xs">{oauthError}</AlertDescription>
        </Alert>
      )}

      {oauthState?.status === "authorized" && (
        <div
          role="status"
          aria-label="OAuth2 授权状态"
          className="space-y-1 rounded-md border border-emerald-500/35 bg-emerald-500/8 px-3 py-2 text-xs text-emerald-950 dark:border-emerald-400/25 dark:bg-emerald-400/10 dark:text-emerald-100"
        >
          <div className="flex items-center gap-1.5 font-semibold">
            <CheckCircle2Icon className="size-3.5 shrink-0" aria-hidden="true" />
            <span>浏览器授权已就绪</span>
          </div>
          <p className="text-[11px] opacity-90">{oauthState.message}</p>
          <p className="font-mono text-[11px] opacity-85">
            授权账号：{oauthState.email ?? emailFallback}
            {oauthState.accessTokenExpiresAt
              ? ` · 令牌有效期至 ${formatDateTimeLabel(oauthState.accessTokenExpiresAt)}`
              : ""}
          </p>
        </div>
      )}

      {oauthState?.status === "clientIdRequired" && (
        <div
          role="status"
          aria-label="需要自备 OAuth Client ID"
          className="space-y-3 rounded-md border border-amber-500/35 bg-amber-500/8 p-3 text-xs text-amber-950 dark:border-amber-400/30 dark:bg-amber-400/10 dark:text-amber-100"
        >
          <div className="space-y-1">
            <p className="font-semibold">需要填写自备 OAuth2 Client ID</p>
            <p className="leading-relaxed opacity-90">{oauthState.message}</p>
          </div>

          <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
            <div className="space-y-1">
              <label
                htmlFor={fieldIds.oauthClientId}
                className="block text-[11px] font-medium"
              >
                OAuth2 Client ID
              </label>
              <Input
                id={fieldIds.oauthClientId}
                value={clientIdOverride}
                onChange={(event) => onClientIdChange(event.target.value)}
                placeholder="例如 xxx.apps.googleusercontent.com"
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
                OAuth2 Client Secret（可选）
              </label>
              <Input
                id={fieldIds.oauthClientSecret}
                type="password"
                value={clientSecretOverride}
                onChange={(event) => onClientSecretChange(event.target.value)}
                placeholder="仅桌面应用需要时填写（提交后清空）"
                autoComplete="new-password"
                spellCheck={false}
                className="h-8 bg-background text-xs text-foreground"
              />
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <Button
              type="button"
              size="xs"
              disabled={isAuthorizing || clientIdOverride.trim().length === 0}
              onClick={onStartOAuth}
              className="h-7 gap-1 px-2.5 text-[11px]"
            >
              使用自备凭据重试授权
            </Button>
            {canFallbackToAppPassword && (
              <Button
                type="button"
                variant="outline"
                size="xs"
                onClick={onFallbackToAppPassword}
                className="h-7 bg-background px-2.5 text-[11px] text-foreground"
              >
                改用应用专用密码
              </Button>
            )}
          </div>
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
              ? "浏览器授权已取消"
              : "OAuth2 授权未成功"}
          </AlertTitle>
          <AlertDescription className="text-xs">{oauthState.message}</AlertDescription>
        </Alert>
      )}

      {secretError && (
        <p role="alert" className="text-xs text-destructive">
          {secretError}
        </p>
      )}
    </div>
  );
}
