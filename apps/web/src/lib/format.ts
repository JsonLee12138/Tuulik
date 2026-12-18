import { i18n } from "@/lib/i18n";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import type {
  AccountSyncStatus,
  AiCliPreset,
  ApprovalProposalKind,
  ApprovalResolutionStatus,
  CleanupAction,
  CredentialKind,
  DecisionProvider,
  DistillationRunStatus,
  DistillationTier,
  FolderFilterRole,
  GenerativeProvider,
  HardRuleMatchType,
  HardRuleSource,
  MessageFolderRole,
  TriageMarkScope,
  UrgencyLevel,
} from "@/services/transport";

const CJK_PATTERN = /[\u4e00-\u9fff]/;
const FORBIDDEN_SYNC_INTERNAL_PATTERN =
  /(?:ipc|timedout|timed\s*out|io_kind|imap|smtp|sqlite|fts5|daemon|tauri|rust|webview|nsbundle|osascript|tokio|reqwest|hyper|uidvalidity|auth_failed|stage=)/i;

function resolveTrustedSyncFallback(fallback?: string): string {
  const generic = i18n.t("sync:errors.generic");
  if (!fallback) {
    return generic;
  }
  const trimmed = fallback.trim();
  if (trimmed.length === 0 || FORBIDDEN_SYNC_INTERNAL_PATTERN.test(trimmed)) {
    return generic;
  }
  const scrubbed = sanitizeCredentialError(trimmed, undefined, "");
  if (scrubbed.trim() !== trimmed || scrubbed.includes("[已脱敏]")) {
    return generic;
  }
  if (!i18n.language.startsWith("zh") && CJK_PATTERN.test(trimmed)) {
    return generic;
  }
  return trimmed;
}

/**
 * Sanitizes sync, list, and account errors into natural user-facing copy,
 * stripping credentials and preventing internal technical terms (`IPC`,
 * `TimedOut`, `io_kind`, `IMAP`, `SQLite`, `Daemon`, `stage=`, etc.) from
 * reaching end users.
 */
export function formatUserFacingSyncError(
  raw: unknown,
  fallback?: string,
): string {
  const defaultFallback = resolveTrustedSyncFallback(fallback);
  const sanitized = sanitizeCredentialError(raw, undefined, "").trim();
  if (sanitized.length === 0) {
    return defaultFallback;
  }
  const normalized = sanitized.toLowerCase();

  if (
    /\b53[05]\b/.test(normalized) ||
    normalized.includes("authexpired") ||
    normalized.includes("auth_expired") ||
    normalized.includes("auth failed") ||
    normalized.includes("auth_failed") ||
    normalized.includes("authentication") ||
    normalized.includes("unauthorized") ||
    normalized.includes("invalid credentials") ||
    normalized.includes("login failed") ||
    normalized.includes("oauth") ||
    normalized.includes("token") ||
    normalized.includes("password") ||
    normalized.includes("credential") ||
    sanitized.includes("授权过期") ||
    sanitized.includes("重新授权") ||
    sanitized.includes("认证失败") ||
    sanitized.includes("凭证")
  ) {
    return i18n.t("sync:errors.authExpired");
  }

  if (
    normalized.includes("timedout") ||
    normalized.includes("timed out") ||
    normalized.includes("timeout") ||
    normalized.includes("deadline") ||
    sanitized.includes("超时")
  ) {
    return i18n.t("sync:errors.timeout");
  }

  if (
    normalized.includes("io_kind") ||
    normalized.includes("socket") ||
    normalized.includes("connect") ||
    normalized.includes("network") ||
    normalized.includes("unreachable") ||
    normalized.includes("refused") ||
    normalized.includes("reset") ||
    normalized.includes("eof") ||
    normalized.includes("tls") ||
    normalized.includes("ssl") ||
    normalized.includes("dns") ||
    normalized.includes("proxy") ||
    sanitized.includes("网络") ||
    sanitized.includes("连接")
  ) {
    return i18n.t("sync:errors.network");
  }

  if (
    normalized.includes("429") ||
    normalized.includes("rate") ||
    normalized.includes("throttl") ||
    normalized.includes("too many") ||
    normalized.includes("busy") ||
    normalized.includes("lock") ||
    sanitized.includes("频繁") ||
    sanitized.includes("繁忙")
  ) {
    return i18n.t("sync:errors.rateLimited");
  }

  if (
    normalized.includes("not found") ||
    normalized.includes("not_found") ||
    normalized.includes("mailbox") ||
    normalized.includes("folder")
  ) {
    return i18n.t("sync:errors.folderUnavailable");
  }

  if (
    FORBIDDEN_SYNC_INTERNAL_PATTERN.test(sanitized) ||
    sanitized.includes("[已脱敏]")
  ) {
    return defaultFallback;
  }

  if (i18n.language.startsWith("zh")) {
    return CJK_PATTERN.test(sanitized) ? sanitized : defaultFallback;
  }
  return CJK_PATTERN.test(sanitized) ? defaultFallback : sanitized;
}

/**
 * Formats daemon `notificationToast` descriptions by toast severity:
 * - `error` / `warning`: full sync error normalization + zero-jargon fallback;
 * - `info` / `success`: scrubs secrets and internal terms without misclassifying
 *   benign wording (e.g. "Connected to Gmail", "folder") as connection errors.
 */
export function formatDaemonNotificationDescription(
  toastType: "info" | "success" | "warning" | "error",
  description: string | null | undefined,
): string | undefined {
  const trimmed = description?.trim() ?? "";
  if (trimmed.length === 0) {
    return undefined;
  }
  if (toastType === "error" || toastType === "warning") {
    return formatUserFacingSyncError(trimmed);
  }
  const scrubbed = sanitizeCredentialError(trimmed, undefined, "").trim();
  if (
    scrubbed.length === 0 ||
    scrubbed.includes("[已脱敏]") ||
    FORBIDDEN_SYNC_INTERNAL_PATTERN.test(scrubbed)
  ) {
    return i18n.t("sync:toast.safeInfoFallback");
  }
  return scrubbed;
}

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
    return i18n.t("sync:schedule.unscheduled");
  }
  const trimmed = value.trim();
  if (!trimmed) {
    return i18n.t("sync:schedule.unscheduled");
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
    return i18n.t("sync:schedule.pendingApprovalWindow");
  }
  return formatScheduleLabel(value.trim());
}

export function formatSenderName(
  fromName: string | null | undefined,
  fromEmail: string,
): string {
  return fromName?.trim() || fromEmail;
}

export function parseTimestampInput(value: string | number): Date | null {
  if (typeof value === "number") {
    if (!Number.isFinite(value)) {
      return null;
    }
    const ms = Math.abs(value) < 1e12 ? value * 1000 : value;
    const parsed = new Date(ms);
    return Number.isNaN(parsed.getTime()) ? null : parsed;
  }

  const trimmed = value.trim();
  if (!trimmed) {
    return null;
  }
  if (/^-?\d+(\.\d+)?$/.test(trimmed)) {
    const numeric = Number(trimmed);
    if (!Number.isFinite(numeric)) {
      return null;
    }
    const ms = Math.abs(numeric) < 1e12 ? numeric * 1000 : numeric;
    const parsed = new Date(ms);
    return Number.isNaN(parsed.getTime()) ? null : parsed;
  }

  const parsed = new Date(trimmed);
  return Number.isNaN(parsed.getTime()) ? null : parsed;
}

export function formatRelativeTime(
  isoValue: string | number,
  nowMs: number = Date.now(),
): string {
  const parsed = parseTimestampInput(isoValue);
  if (!parsed) {
    return String(isoValue);
  }
  const targetMs = parsed.getTime();

  const diffMs = nowMs - targetMs;
  if (diffMs < 0) {
    return formatDateTimeLabel(isoValue);
  }
  if (diffMs < 60_000) {
    return i18n.t("common:time.justNow");
  }
  const diffMinutes = Math.floor(diffMs / 60_000);
  if (diffMinutes < 60) {
    return i18n.t("common:time.minutesAgo", { count: diffMinutes });
  }
  const diffHours = Math.floor(diffMinutes / 60);
  const nowDate = new Date(nowMs);
  const isSameDay =
    parsed.getFullYear() === nowDate.getFullYear() &&
    parsed.getMonth() === nowDate.getMonth() &&
    parsed.getDate() === nowDate.getDate();
  if (isSameDay && diffHours < 24) {
    return i18n.t("common:time.hoursAgo", { count: diffHours });
  }

  const yesterday = new Date(nowDate);
  yesterday.setDate(nowDate.getDate() - 1);
  const isYesterday =
    parsed.getFullYear() === yesterday.getFullYear() &&
    parsed.getMonth() === yesterday.getMonth() &&
    parsed.getDate() === yesterday.getDate();
  if (isYesterday) {
    return i18n.t("common:time.yesterday");
  }

  const month = String(parsed.getMonth() + 1).padStart(2, "0");
  const day = String(parsed.getDate()).padStart(2, "0");
  if (parsed.getFullYear() === nowDate.getFullYear()) {
    return `${month}-${day}`;
  }
  return `${parsed.getFullYear()}-${month}-${day}`;
}

export function formatDateTimeLabel(isoValue: string | number): string {
  const parsed = parseTimestampInput(isoValue);
  if (!parsed) {
    return String(isoValue);
  }
  const year = parsed.getFullYear();
  const month = String(parsed.getMonth() + 1).padStart(2, "0");
  const day = String(parsed.getDate()).padStart(2, "0");
  const hours = String(parsed.getHours()).padStart(2, "0");
  const minutes = String(parsed.getMinutes()).padStart(2, "0");
  return `${year}-${month}-${day} ${hours}:${minutes}`;
}

export function getProviderRegionLabel(region: string): string {
  switch (region) {
    case "china":
      return i18n.t("common:providerRegion.china");
    case "overseas":
      return i18n.t("common:providerRegion.overseas");
    case "custom":
      return i18n.t("common:providerRegion.custom");
    default:
      return region;
  }
}

export function getAuthModeLabel(mode: string): string {
  switch (mode) {
    case "oauth2Pkce":
      return i18n.t("common:authModes.oauth2Pkce");
    case "appPassword":
      return i18n.t("common:authModes.appPassword");
    case "basicTls":
      return i18n.t("common:authModes.basicTls");
    default:
      return mode;
  }
}

export function getProviderLabel(providerId: string): string {
  switch (providerId) {
    case "gmail":
      return "Gmail";
    case "outlook":
      return "Outlook";
    case "icloud":
      return "iCloud";
    case "fastmail":
      return "Fastmail";
    case "netease_163":
      return i18n.t("common:providers.netease_163");
    case "netease_126":
      return i18n.t("common:providers.netease_126");
    case "netease_yeah":
      return i18n.t("common:providers.netease_yeah");
    case "qq":
      return i18n.t("common:providers.qq");
    case "exmail":
      return i18n.t("common:providers.exmail");
    case "alimail":
      return i18n.t("common:providers.alimail");
    case "feishu":
      return i18n.t("common:providers.feishu");
    case "sina":
      return i18n.t("common:providers.sina");
    case "custom":
      return i18n.t("common:providers.custom");
    default:
      return providerId;
  }
}

export interface SyncStatusMeta {
  label: string;
  dotClass: string;
}

export const SYNC_STATUS_META: Record<AccountSyncStatus, SyncStatusMeta> = {
  idle: { label: "已连接", dotClass: "bg-emerald-500" },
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

export function getLocalizedSyncStatusMeta(status: string): SyncStatusMeta {
  switch (status) {
    case "idle":
      return { label: i18n.t("sync:status.idle"), dotClass: "bg-emerald-500" };
    case "syncing":
      return { label: i18n.t("sync:status.syncing"), dotClass: "bg-sky-500" };
    case "error":
      return { label: i18n.t("sync:status.error"), dotClass: "bg-destructive" };
    case "authExpired":
      return { label: i18n.t("sync:status.authExpired"), dotClass: "bg-amber-500" };
    default:
      return { label: i18n.t("sync:status.unknown"), dotClass: "bg-neutral-400" };
  }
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
  expungeMessages: "高危永久删除 · 需系统身份验证",
  bulkCrossCategoryDelete: "跨分类批量删除 · 需系统身份验证",
  highRiskUnsubscribe: "高风险退订 / 静默",
  highRiskRuleChange: "高影响规则变更",
  updateCategory: "更新 AI 分类",
  deleteCategory: "删除 AI 分类",
};

export function getApprovalKindLabel(kind: string): string {
  return (APPROVAL_KIND_LABELS as Record<string, string | undefined>)[kind] ?? kind;
}

export function isDestructiveApprovalKind(kind: string): boolean {
  return kind === "expungeMessages" || kind === "bulkCrossCategoryDelete";
}

const APPROVAL_SOURCE_LABELS: Record<string, string> = {
  mcpClient: "外部智能助手",
  daemonDistill: "自动蒸馏",
  bulkCleanup: "批量清理保护",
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

export function isUrgencyLevel(value: string | null | undefined): value is UrgencyLevel {
  return value === "instant" || value === "digest" || value === "silent";
}

export function formatLatencyMs(latencyMs: number): string {
  if (!Number.isFinite(latencyMs) || latencyMs < 0) {
    return "0 ms";
  }
  return `${Math.round(latencyMs)} ms`;
}

export const DECISION_PROVIDER_OPTIONS: ReadonlyArray<{
  value: DecisionProvider;
  label: string;
  hint: string;
}> = [
  {
    value: "layaLocal",
    label: "Laya 本地 Sidecar",
    hint: "本地小模型推理，邮件正文不出本机",
  },
  {
    value: "jevApi",
    label: "Jev API",
    hint: "高速结构化决策接口",
  },
  {
    value: "disabled",
    label: "关闭",
    hint: "仅使用 L0 硬规则与 System 2 兜底",
  },
];

export const GENERATIVE_PROVIDER_OPTIONS: ReadonlyArray<{
  value: GenerativeProvider;
  label: string;
  hint: string;
}> = [
  {
    value: "localLlm",
    label: "内置本地模型",
    hint: "免费内置 Qwen3.5 GGUF + llama-server，零依赖即下即用",
  },
  { value: "openai", label: "OpenAI", hint: "官方 OpenAI Responses / Chat API" },
  { value: "anthropic", label: "Anthropic", hint: "官方 Claude Messages API" },
  {
    value: "openaiCompatible",
    label: "OpenAI 兼容",
    hint: "自定义兼容 OpenAI 协议的云端或自托管网关",
  },
  { value: "ollama", label: "Ollama 本地", hint: "本机 Ollama 推理服务，免外部密钥" },
  {
    value: "aiCli",
    label: "本地 AI CLI",
    hint: "通过桌面本地命令行工具调用（仅桌面端）",
  },
];

export const AI_CLI_PRESET_OPTIONS: ReadonlyArray<{
  value: AiCliPreset;
  label: string;
  defaultCommand: string;
}> = [
  { value: "agy", label: "agy (Antigravity CLI)", defaultCommand: "agy" },
  { value: "pi", label: "pi", defaultCommand: "pi" },
  { value: "codex", label: "codex", defaultCommand: "codex" },
  { value: "custom", label: "自定义命令", defaultCommand: "" },
];

export const HARD_RULE_MATCH_TYPE_LABELS: Record<HardRuleMatchType, string> = {
  sender: "发件人",
  domain: "域名",
  listId: "邮件列表",
  subjectKeyword: "主题关键词",
};

export function getHardRuleMatchTypeLabel(matchType: string): string {
  return (
    (HARD_RULE_MATCH_TYPE_LABELS as Record<string, string | undefined>)[matchType] ??
    matchType
  );
}

export const HARD_RULE_SOURCE_LABELS: Record<HardRuleSource, string> = {
  userMark: "用户标记",
  dailyDistill: "日蒸馏",
  weeklyDistill: "周蒸馏",
  monthlyDistill: "月蒸馏",
  mcpClient: "外部智能助手",
};

export function getHardRuleSourceLabel(source: string): string {
  return (
    (HARD_RULE_SOURCE_LABELS as Record<string, string | undefined>)[source] ?? source
  );
}

export const TRIAGE_SCOPE_OPTIONS: ReadonlyArray<{
  value: TriageMarkScope;
  label: string;
  description: string;
}> = [
  {
    value: "singleMessage",
    label: "仅本封",
    description: "只调整当前这一封邮件的分类与提醒方式",
  },
  {
    value: "senderRule",
    label: "按发件人固定 L0 规则",
    description: "后续来自同一发件人地址的邮件自动命中 L0 规则",
  },
  {
    value: "domainRule",
    label: "按域名固定 L0 规则",
    description: "后续来自该发件域名的邮件自动命中 L0 规则",
  },
  {
    value: "semanticMemory",
    label: "教给 AI 记住此类语义",
    description: "写入语义纠错记忆，适合同一平台区分不同主题场景",
  },
];

export function formatTokenCount(count: number): string {
  if (!Number.isFinite(count) || count <= 0) {
    return "0";
  }
  return new Intl.NumberFormat("en-US").format(Math.round(count));
}

export interface CleanupActionMeta {
  value: CleanupAction;
  label: string;
  shortLabel: string;
  description: string;
  isDestructive: boolean;
}

export const CLEANUP_ACTION_META: Record<CleanupAction, CleanupActionMeta> = {
  archive: {
    value: "archive",
    label: "批量归档",
    shortLabel: "归档",
    description: "将符合条件的邮件移出收件箱并归档保留，可随时检索恢复。",
    isDestructive: false,
  },
  trash: {
    value: "trash",
    label: "移至回收站",
    shortLabel: "移至回收站",
    description: "可逆移入回收站，不直接销毁原文；受星标与白名单护栏自动保护。",
    isDestructive: false,
  },
  expunge: {
    value: "expunge",
    label: "永久删除",
    shortLabel: "永久删除",
    description: "不可恢复地彻底销毁邮件，点击确认后将立即执行。",
    isDestructive: true,
  },
};

export function getCleanupActionMeta(action: string): CleanupActionMeta {
  return (
    (CLEANUP_ACTION_META as Record<string, CleanupActionMeta | undefined>)[
      action
    ] ?? CLEANUP_ACTION_META.trash
  );
}

export interface DistillationTierMeta {
  label: string;
  badgeClass: string;
}

export const DISTILLATION_TIER_META: Record<
  DistillationTier,
  DistillationTierMeta
> = {
  daily: {
    label: "日蒸馏",
    badgeClass:
      "border-sky-500/25 bg-sky-500/10 text-sky-700 dark:border-sky-400/30 dark:bg-sky-400/15 dark:text-sky-300",
  },
  weekly: {
    label: "周蒸馏",
    badgeClass:
      "border-indigo-500/25 bg-indigo-500/10 text-indigo-700 dark:border-indigo-400/30 dark:bg-indigo-400/15 dark:text-indigo-300",
  },
  monthly: {
    label: "月蒸馏",
    badgeClass:
      "border-amber-500/25 bg-amber-500/10 text-amber-700 dark:border-amber-400/30 dark:bg-amber-400/15 dark:text-amber-300",
  },
};

export function getDistillationTierMeta(tier: string): DistillationTierMeta {
  return (
    (DISTILLATION_TIER_META as Record<string, DistillationTierMeta | undefined>)[
      tier
    ] ?? { label: tier, badgeClass: "border-border bg-muted text-muted-foreground" }
  );
}

export interface DistillationStatusMeta {
  label: string;
  badgeClass: string;
}

export const DISTILLATION_STATUS_META: Record<
  DistillationRunStatus,
  DistillationStatusMeta
> = {
  running: {
    label: "执行中",
    badgeClass:
      "border-sky-500/25 bg-sky-500/10 text-sky-700 dark:border-sky-400/30 dark:bg-sky-400/15 dark:text-sky-300",
  },
  completed: {
    label: "已完成",
    badgeClass:
      "border-emerald-500/25 bg-emerald-500/10 text-emerald-700 dark:border-emerald-400/30 dark:bg-emerald-400/15 dark:text-emerald-300",
  },
  failed: {
    label: "执行失败",
    badgeClass:
      "border-destructive/30 bg-destructive/10 text-destructive",
  },
};

export function getDistillationStatusMeta(
  status: string,
): DistillationStatusMeta {
  return (
    (
      DISTILLATION_STATUS_META as Record<
        string,
        DistillationStatusMeta | undefined
      >
    )[status] ?? {
      label: status,
      badgeClass: "border-border bg-muted text-muted-foreground",
    }
  );
}

export interface ApprovalResolutionMeta {
  label: string;
  badgeClass: string;
}

export const APPROVAL_RESOLUTION_META: Record<
  ApprovalResolutionStatus,
  ApprovalResolutionMeta
> = {
  approved: {
    label: "已批准",
    badgeClass:
      "border-emerald-500/25 bg-emerald-500/10 text-emerald-700 dark:border-emerald-400/30 dark:bg-emerald-400/15 dark:text-emerald-300",
  },
  executed: {
    label: "已执行",
    badgeClass:
      "border-emerald-500/25 bg-emerald-500/10 text-emerald-700 dark:border-emerald-400/30 dark:bg-emerald-400/15 dark:text-emerald-300",
  },
  rejected: {
    label: "已驳回",
    badgeClass: "border-border bg-muted text-muted-foreground",
  },
  failed: {
    label: "执行失败",
    badgeClass: "border-destructive/30 bg-destructive/10 text-destructive",
  },
};

export function getApprovalResolutionMeta(
  status: string,
): ApprovalResolutionMeta {
  return (
    (
      APPROVAL_RESOLUTION_META as Record<
        string,
        ApprovalResolutionMeta | undefined
      >
    )[status] ?? {
      label: status,
      badgeClass: "border-border bg-muted text-muted-foreground",
    }
  );
}

export interface FolderMeta {
  role: FolderFilterRole;
  label: string;
  emptyTitle: string;
  emptyDescription: string;
}

export const SYSTEM_FOLDER_LIST: readonly FolderMeta[] = [
  {
    role: "inbox",
    label: "全部邮件",
    emptyTitle: "收件箱暂时为空",
    emptyDescription:
      "当前筛选条件下没有可展示的邮件；可以清除过滤条件或同步全部账号。",
  },
  {
    role: "starred",
    label: "已加星标",
    emptyTitle: "暂无已加星标邮件",
    emptyDescription: "在邮件列表或阅读窗格点击星标按钮，即可在此集中查看重要邮件。",
  },
  {
    role: "archive",
    label: "已归档",
    emptyTitle: "暂无已归档邮件",
    emptyDescription: "使用快捷键 e 或归档操作整理过的邮件会保存在这里。",
  },
  {
    role: "spam",
    label: "垃圾信箱",
    emptyTitle: "垃圾信箱暂无邮件",
    emptyDescription: "标记为垃圾邮件的来信会进入这里；如有误判可一键恢复到收件箱。",
  },
  {
    role: "trash",
    label: "回收站",
    emptyTitle: "回收站为空",
    emptyDescription: "移至回收站的邮件可随时恢复到收件箱，或经审阅后彻底清理。",
  },
] as const;

const FOLDER_META_BY_ROLE: Record<FolderFilterRole, FolderMeta> = {
  inbox: SYSTEM_FOLDER_LIST[0]!,
  starred: SYSTEM_FOLDER_LIST[1]!,
  archive: SYSTEM_FOLDER_LIST[2]!,
  spam: SYSTEM_FOLDER_LIST[3]!,
  trash: SYSTEM_FOLDER_LIST[4]!,
  all: {
    role: "all",
    label: "全部邮件",
    emptyTitle: "暂无邮件",
    emptyDescription: "当前筛选条件下没有可展示的邮件。",
  },
};

export function getFolderMeta(role: FolderFilterRole): FolderMeta {
  return FOLDER_META_BY_ROLE[role];
}

export function resolveEffectiveMessageFolder(
  messageFolderRole: MessageFolderRole | undefined,
  activeFolder: FolderFilterRole,
): FolderFilterRole {
  if (
    messageFolderRole === "archive" ||
    messageFolderRole === "trash" ||
    messageFolderRole === "spam"
  ) {
    return messageFolderRole;
  }
  return activeFolder;
}

export function formatDecisionProviderLabel(provider: string): string {
  const normalized = provider.trim().toLowerCase();
  if (
    !normalized ||
    normalized === "disabled" ||
    normalized.startsWith("llm-fallback:") ||
    normalized.includes("已关闭")
  ) {
    return i18n.t("sync:statusBar.l2Direct");
  }
  return provider;
}
