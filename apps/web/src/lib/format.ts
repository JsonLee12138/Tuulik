import type { AccountSyncStatus, UrgencyLevel } from "@/services/transport";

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
  const parsed = new Date(value);
  if (Number.isNaN(parsed.getTime())) {
    return value;
  }
  const month = String(parsed.getMonth() + 1).padStart(2, "0");
  const day = String(parsed.getDate()).padStart(2, "0");
  const hours = String(parsed.getHours()).padStart(2, "0");
  const minutes = String(parsed.getMinutes()).padStart(2, "0");
  return `${month}-${day} ${hours}:${minutes}`;
}

const PROVIDER_LABELS: Record<string, string> = {
  gmail: "Gmail",
  outlook: "Outlook",
  icloud: "iCloud",
  fastmail: "Fastmail",
  netease_163: "网易 163",
  netease_126: "网易 126",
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
  auth_expired: { label: "需重新授权", dotClass: "bg-amber-500" },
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

const APPROVAL_KIND_LABELS: Record<string, string> = {
  expunge_messages: "高危永久删除 · 需 OS 鉴权",
  batch_cleanup: "批量清理提案",
  rule_distillation: "规则蒸馏优化",
  unsubscribe_sender: "静默 / RFC 8058 退订",
};

export function getApprovalKindLabel(kind: string): string {
  return APPROVAL_KIND_LABELS[kind] ?? kind;
}
