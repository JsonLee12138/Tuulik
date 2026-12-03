import type {
  AccountAuthMode,
  AccountSyncStatus,
  ApprovalProposalKind,
  CredentialKind,
  ProviderRegion,
  UrgencyLevel,
} from "@/services/transport";

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) {
    return "0 B";
  }
  const units = ["B", "KB", "MB", "GB"] as const;
  let value = bytes;
  let unitIndex = 0;
  while (value >= 1024 && unitIndex < units.length - 1) {
    value /= 1024;
    unitIndex += 1;
  }
  const decimals = unitIndex >= 2 ? 1 : 0;
  return `${value.toFixed(decimals)} ${units[unitIndex]}`;
}

/**
 * Converts a normalized `[0, 1]` hit-rate ratio into a clamped `[0, 100]` percentage.
 * Non-finite or negative values resolve to `0`; values above `1` clamp to `100`.
 */
export function hitRateToPercent(ratio: number): number {
  if (!Number.isFinite(ratio) || ratio <= 0) {
    return 0;
  }
  const clamped = Math.min(1, ratio);
  return clamped * 100;
}

export function formatHitRate(ratio: number): string {
  return `${hitRateToPercent(ratio).toFixed(1)}%`;
}

export function formatScheduleLabel(value: string | null): string {
  if (!value) {
    return "未计划";
  }
  const trimmed = value.trim();
  if (!trimmed) {
    return "未计划";
  }
  const parsed = new Date(trimmed);
  if (Number.isNaN(parsed.getTime())) {
    return trimmed;
  }
  const month = String(parsed.getMonth() + 1).padStart(2, "0");
  const day = String(parsed.getDate()).padStart(2, "0");
  const hours = String(parsed.getHours()).padStart(2, "0");
  const minutes = String(parsed.getMinutes()).padStart(2, "0");
  return `${month}-${day} ${hours}:${minutes}`;
}

export function formatApprovalWindow(value: string | null): string {
  if (!value || value.trim().length === 0) {
    return "待分配审阅窗口";
  }
  return formatScheduleLabel(value.trim());
}

export function formatRelativeTime(isoValue: string, nowMs: number = Date.now()): string {
  const parsed = new Date(isoValue);
  const targetMs = parsed.getTime();
  if (Number.isNaN(targetMs)) {
    return isoValue;
  }

  const diffMs = nowMs - targetMs;
  if (diffMs < 0) {
    return formatDateTimeLabel(isoValue);
  }
  if (diffMs < 60_000) {
    return "刚刚";
  }
  const diffMinutes = Math.floor(diffMs / 60_000);
  if (diffMinutes < 60) {
    return `${diffMinutes} 分钟前`;
  }
  const diffHours = Math.floor(diffMinutes / 60);
  const nowDate = new Date(nowMs);
  const isSameDay =
    parsed.getFullYear() === nowDate.getFullYear() &&
    parsed.getMonth() === nowDate.getMonth() &&
    parsed.getDate() === nowDate.getDate();
  if (isSameDay && diffHours < 24) {
    return `${diffHours} 小时前`;
  }

  const yesterday = new Date(nowDate);
  yesterday.setDate(nowDate.getDate() - 1);
  const isYesterday =
    parsed.getFullYear() === yesterday.getFullYear() &&
    parsed.getMonth() === yesterday.getMonth() &&
    parsed.getDate() === yesterday.getDate();
  if (isYesterday) {
    return "昨天";
  }

  const month = String(parsed.getMonth() + 1).padStart(2, "0");
  const day = String(parsed.getDate()).padStart(2, "0");
  if (parsed.getFullYear() === nowDate.getFullYear()) {
    return `${month}-${day}`;
  }
  return `${parsed.getFullYear()}-${month}-${day}`;
}

export function formatDateTimeLabel(isoValue: string): string {
  const parsed = new Date(isoValue);
  if (Number.isNaN(parsed.getTime())) {
    return isoValue;
  }
  const year = parsed.getFullYear();
  const month = String(parsed.getMonth() + 1).padStart(2, "0");
  const day = String(parsed.getDate()).padStart(2, "0");
  const hours = String(parsed.getHours()).padStart(2, "0");
  const minutes = String(parsed.getMinutes()).padStart(2, "0");
  return `${year}-${month}-${day} ${hours}:${minutes}`;
}

const PROVIDER_REGION_LABELS: Record<ProviderRegion, string> = {
  china: "国内邮局",
  overseas: "海外邮局",
  custom: "自定义邮局",
};

export function getProviderRegionLabel(region: string): string {
  return (PROVIDER_REGION_LABELS as Record<string, string | undefined>)[region] ?? region;
}

export const ACCOUNT_AUTH_MODE_LABELS: Record<AccountAuthMode, string> = {
  oauth2Pkce: "OAuth2 (PKCE) / 应用密码",
  appPassword: "客户端授权码",
  basicTls: "基础 TLS 密码",
};

export const ACCOUNT_AUTH_MODE_OPTIONS: ReadonlyArray<{
  value: AccountAuthMode;
  label: string;
}> = [
  { value: "appPassword", label: ACCOUNT_AUTH_MODE_LABELS.appPassword },
  { value: "oauth2Pkce", label: ACCOUNT_AUTH_MODE_LABELS.oauth2Pkce },
  { value: "basicTls", label: ACCOUNT_AUTH_MODE_LABELS.basicTls },
];

export function getAuthModeLabel(mode: string): string {
  return (ACCOUNT_AUTH_MODE_LABELS as Record<string, string | undefined>)[mode] ?? mode;
}

const PROVIDER_LABELS: Record<string, string> = {
  gmail: "Gmail",
  outlook: "Outlook",
  icloud: "iCloud",
  fastmail: "Fastmail",
  netease_163: "网易 163",
  netease_126: "网易 126",
  netease_yeah: "网易 Yeah",
  qq: "QQ 邮箱",
  exmail: "腾讯企业邮",
  alimail: "阿里邮箱",
  feishu: "飞书邮箱",
  sina: "新浪邮箱",
  custom: "自建邮局",
};

export function getProviderLabel(providerId: string): string {
  return PROVIDER_LABELS[providerId] ?? providerId;
}

export interface SyncStatusMeta {
  label: string;
  dotClass: string;
}

export const SYNC_STATUS_META: Record<AccountSyncStatus, SyncStatusMeta> = {
  idle: { label: "IDLE 保活", dotClass: "bg-emerald-500" },
  syncing: { label: "同步中", dotClass: "bg-sky-500" },
  error: { label: "连接异常", dotClass: "bg-destructive" },
  authExpired: { label: "需重新授权", dotClass: "bg-amber-500" },
};

const FALLBACK_SYNC_STATUS_META: SyncStatusMeta = {
  label: "状态未知",
  dotClass: "bg-neutral-400",
};

export function getSyncStatusMeta(status: string): SyncStatusMeta {
  return (SYNC_STATUS_META as Record<string, SyncStatusMeta | undefined>)[status] ??
    FALLBACK_SYNC_STATUS_META;
}

export interface UrgencyMeta {
  shortLabel: string;
  zhLabel: string;
  badgeClass: string;
}

export const URGENCY_META: Record<UrgencyLevel, UrgencyMeta> = {
  instant: {
    shortLabel: "Instant",
    zhLabel: "秒达",
    badgeClass:
      "border-rose-500/25 bg-rose-500/10 text-rose-700 dark:border-rose-400/30 dark:bg-rose-400/15 dark:text-rose-300",
  },
  digest: {
    shortLabel: "Digest",
    zhLabel: "摘要",
    badgeClass:
      "border-sky-500/25 bg-sky-500/10 text-sky-700 dark:border-sky-400/30 dark:bg-sky-400/15 dark:text-sky-300",
  },
  silent: {
    shortLabel: "Silent",
    zhLabel: "静默",
    badgeClass:
      "border-border bg-muted/70 text-muted-foreground dark:bg-muted/50",
  },
};

const FALLBACK_URGENCY_META: UrgencyMeta = {
  shortLabel: "Digest",
  zhLabel: "默认",
  badgeClass: "border-border bg-muted/70 text-muted-foreground",
};

export function getUrgencyMeta(urgency: string): UrgencyMeta {
  return (URGENCY_META as Record<string, UrgencyMeta | undefined>)[urgency] ??
    FALLBACK_URGENCY_META;
}

const CATEGORY_DOT_CLASSES: Record<string, string> = {
  rose: "bg-rose-500",
  sky: "bg-sky-500",
  indigo: "bg-indigo-500",
  amber: "bg-amber-500",
  teal: "bg-teal-500",
  emerald: "bg-emerald-500",
  slate: "bg-neutral-400 dark:bg-neutral-500",
};

export function getCategoryDotClass(colorToken: string): string {
  return CATEGORY_DOT_CLASSES[colorToken] ?? "bg-neutral-400";
}

export const APPROVAL_KIND_LABELS: Record<ApprovalProposalKind, string> = {
  expungeMessages: "高危永久删除 · 需 OS 鉴权",
  bulkCrossCategoryDelete: "跨分类批量删除 · 需 OS 鉴权",
  highRiskUnsubscribe: "高风险退订 / 静默",
  highRiskRuleChange: "高影响规则变更",
};

export function getApprovalKindLabel(kind: string): string {
  return (APPROVAL_KIND_LABELS as Record<string, string | undefined>)[kind] ?? kind;
}

export function isDestructiveApprovalKind(kind: string): boolean {
  return kind === "expungeMessages" || kind === "bulkCrossCategoryDelete";
}

const APPROVAL_SOURCE_LABELS: Record<string, string> = {
  mcpClient: "MCP 客户端",
  daemonDistill: "守护进程蒸馏",
  bulkCleanup: "批量清理护栏",
  userWorkflow: "用户工作流",
};

export function getApprovalSourceLabel(source: string): string {
  return APPROVAL_SOURCE_LABELS[source] ?? source;
}

export const CREDENTIAL_KIND_LABELS: Record<CredentialKind, string> = {
  mailPassword: "邮箱密码",
  mailOauthToken: "邮箱 OAuth 令牌",
  aiApiKey: "AI API Key",
  custom: "自定义",
};

export const CREDENTIAL_KIND_OPTIONS: ReadonlyArray<{
  value: CredentialKind;
  label: string;
}> = [
  { value: "mailPassword", label: CREDENTIAL_KIND_LABELS.mailPassword },
  { value: "mailOauthToken", label: CREDENTIAL_KIND_LABELS.mailOauthToken },
  { value: "aiApiKey", label: CREDENTIAL_KIND_LABELS.aiApiKey },
  { value: "custom", label: CREDENTIAL_KIND_LABELS.custom },
];

export function getCredentialKindLabel(kind: string): string {
  return (CREDENTIAL_KIND_LABELS as Record<string, string | undefined>)[kind] ?? kind;
}
