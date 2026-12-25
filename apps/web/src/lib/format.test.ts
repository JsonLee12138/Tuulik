import { afterEach, describe, expect, it } from "vite-plus/test";
import {
  formatApprovalWindow,
  formatBytes,
  formatDaemonNotificationDescription,
  formatDateTimeLabel,
  formatHitRate,
  formatRelativeTime,
  formatScheduleLabel,
  formatSenderName,
  formatTokenCount,
  formatUserFacingSyncError,
  getApprovalKindLabel,
  getApprovalResolutionMeta,
  getApprovalSourceLabel,
  getAuthModeLabel,
  getCleanupActionMeta,
  getCredentialKindLabel,
  getDistillationStatusMeta,
  getDistillationTierMeta,
  getFolderMeta,
  getProviderLabel,
  getProviderRegionLabel,
  getSyncStatusMeta,
  getUrgencyMeta,
  hitRateToPercent,
  isDestructiveApprovalKind,
} from "./format";
import { formatCleanupError } from "@/services/queries/cleanup";
import { i18n } from "./i18n";

describe("Presentation format helpers", () => {
  afterEach(async () => {
    await i18n.changeLanguage("zh-CN");
  });
  it("formats RSS byte counts cleanly", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(-12)).toBe("0 B");
    expect(formatBytes(Number.NaN)).toBe("0 B");
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1024 * 1024 * 28.4)).toBe("28.4 MB");
  });

  it("converts normalized [0, 1] hit-rate ratios with strict clamping and non-finite guards", () => {
    expect(hitRateToPercent(0)).toBe(0);
    expect(hitRateToPercent(0.742)).toBeCloseTo(74.2, 5);
    expect(hitRateToPercent(1)).toBe(100);
    expect(hitRateToPercent(1.0001)).toBe(100);
    expect(hitRateToPercent(-0.1)).toBe(0);
    expect(hitRateToPercent(Number.NaN)).toBe(0);
    expect(hitRateToPercent(Number.POSITIVE_INFINITY)).toBe(0);
    expect(hitRateToPercent(Number.NEGATIVE_INFINITY)).toBe(0);

    expect(formatHitRate(0)).toBe("0.0%");
    expect(formatHitRate(0.742)).toBe("74.2%");
    expect(formatHitRate(1)).toBe("100.0%");
    expect(formatHitRate(1.0001)).toBe("100.0%");
    expect(formatHitRate(-0.1)).toBe("0.0%");
    expect(formatHitRate(Number.NaN)).toBe("0.0%");
    expect(formatHitRate(Number.POSITIVE_INFINITY)).toBe("0.0%");
  });

  it("formats ISO timestamps and nullable approval windows gracefully", () => {
    expect(formatScheduleLabel(null)).toBe("未计划");
    expect(formatScheduleLabel("   ")).toBe("未计划");
    expect(formatScheduleLabel("今日 18:30")).toBe("今日 18:30");
    expect(formatScheduleLabel("2026-12-04T03:00:00+08:00")).toMatch(/\d{2}-\d{2} \d{2}:\d{2}/);

    expect(formatApprovalWindow(null)).toBe("待分配审阅窗口");
    expect(formatApprovalWindow("")).toBe("待分配审阅窗口");
    expect(formatApprovalWindow("   ")).toBe("待分配审阅窗口");
    expect(formatApprovalWindow("今日 18:30 合并审阅窗")).toBe("今日 18:30 合并审阅窗");
    expect(formatApprovalWindow("2026-12-04T18:30:00+08:00")).toMatch(/\d{2}-\d{2} \d{2}:\d{2}/);
  });

  it("maps camelCase domain enums and credential kinds with safe fallbacks", () => {
    expect(getProviderLabel("netease_163")).toBe("网易 163");
    expect(getProviderLabel("qq")).toBe("QQ 邮箱");
    expect(getProviderLabel("gmail")).toBe("Gmail");
    expect(getProviderLabel("unknown_provider")).toBe("unknown_provider");

    expect(getSyncStatusMeta("idle").label).toBe("已连接");
    expect(getSyncStatusMeta("syncing").label).toBe("同步中");
    expect(getSyncStatusMeta("error").label).toBe("连接异常");
    expect(getSyncStatusMeta("authExpired").label).toBe("需重新授权");
    expect(getSyncStatusMeta("future_state").label).toBe("状态未知");

    expect(getApprovalKindLabel("expungeMessages")).toContain("永久删除");
    expect(getApprovalKindLabel("bulkCrossCategoryDelete")).toContain("跨分类批量删除");
    expect(getApprovalKindLabel("highRiskUnsubscribe")).toContain("退订");
    expect(getApprovalKindLabel("highRiskRuleChange")).toContain("规则变更");
    expect(getApprovalKindLabel("futureKind")).toBe("futureKind");

    expect(isDestructiveApprovalKind("expungeMessages")).toBe(true);
    expect(isDestructiveApprovalKind("bulkCrossCategoryDelete")).toBe(true);
    expect(isDestructiveApprovalKind("highRiskUnsubscribe")).toBe(false);
    expect(isDestructiveApprovalKind("highRiskRuleChange")).toBe(false);

    expect(getApprovalSourceLabel("mcpClient")).toBe("外部智能助手");
    expect(getApprovalSourceLabel("daemonDistill")).toBe("自动蒸馏");
    expect(getApprovalSourceLabel("bulkCleanup")).toBe("批量清理保护");
    expect(getApprovalSourceLabel("userWorkflow")).toBe("用户工作流");
    expect(getApprovalSourceLabel("customSource")).toBe("customSource");

    expect(getCredentialKindLabel("mailPassword")).toBe("邮箱密码");
    expect(getCredentialKindLabel("mailOauthToken")).toBe("邮箱 OAuth 令牌");
    expect(getCredentialKindLabel("aiApiKey")).toBe("AI API Key");
    expect(getCredentialKindLabel("custom")).toBe("自定义");
    expect(getCredentialKindLabel("futureKind")).toBe("futureKind");

    expect(getUrgencyMeta("instant").shortLabel).toBe("Instant");
    expect(getUrgencyMeta("future_urgency").shortLabel).toBe("Digest");
  });

  it("formats future timestamps as absolute dates instead of '刚刚' in formatRelativeTime", () => {
    const now = new Date("2026-12-03T12:00:00Z").getTime();
    const futureIso = "2026-12-03T12:15:00Z";
    expect(formatRelativeTime(futureIso, now)).toBe(formatDateTimeLabel(futureIso));
    expect(formatRelativeTime("2026-12-03T11:59:30Z", now)).toBe("刚刚");
    expect(formatRelativeTime("2026-12-03T11:55:00Z", now)).toBe("5 分钟前");
  });

  it("localizes relative time, provider, region, and auth mode labels between zh-CN and en", async () => {
    const now = new Date(2026, 11, 3, 12, 0, 0).getTime();
    const justNow = new Date(2026, 11, 3, 11, 59, 30).getTime();
    const fiveMinAgo = new Date(2026, 11, 3, 11, 55, 0).getTime();
    const threeHoursAgo = new Date(2026, 11, 3, 9, 0, 0).getTime();
    const yesterday = new Date(2026, 11, 2, 10, 0, 0).getTime();

    expect(formatRelativeTime(justNow, now)).toBe("刚刚");
    expect(formatRelativeTime(fiveMinAgo, now)).toBe("5 分钟前");
    expect(formatRelativeTime(threeHoursAgo, now)).toBe("3 小时前");
    expect(formatRelativeTime(yesterday, now)).toBe("昨天");
    expect(getProviderLabel("netease_163")).toBe("网易 163");
    expect(getProviderLabel("qq")).toBe("QQ 邮箱");
    expect(getProviderLabel("exmail")).toBe("腾讯企业邮");
    expect(getProviderLabel("custom")).toBe("自建邮局");
    expect(getProviderRegionLabel("china")).toBe("国内邮局");
    expect(getProviderRegionLabel("overseas")).toBe("海外邮局");
    expect(getProviderRegionLabel("custom")).toBe("自定义邮局");
    expect(getAuthModeLabel("oauth2Pkce")).toBe("浏览器授权登录");
    expect(getAuthModeLabel("appPassword")).toBe("客户端授权码");
    expect(getAuthModeLabel("basicTls")).toBe("基础 TLS 密码");

    await i18n.changeLanguage("en");

    expect(formatRelativeTime(justNow, now)).toBe("Just now");
    expect(formatRelativeTime(fiveMinAgo, now)).toBe("5m ago");
    expect(formatRelativeTime(threeHoursAgo, now)).toBe("3h ago");
    expect(formatRelativeTime(yesterday, now)).toBe("Yesterday");
    expect(getProviderLabel("gmail")).toBe("Gmail");
    expect(getProviderLabel("outlook")).toBe("Outlook");
    expect(getProviderLabel("icloud")).toBe("iCloud");
    expect(getProviderLabel("fastmail")).toBe("Fastmail");
    expect(getProviderLabel("netease_163")).toBe("NetEase 163");
    expect(getProviderLabel("netease_126")).toBe("NetEase 126");
    expect(getProviderLabel("netease_yeah")).toBe("NetEase Yeah");
    expect(getProviderLabel("qq")).toBe("QQ Mail");
    expect(getProviderLabel("exmail")).toBe("Tencent Exmail");
    expect(getProviderLabel("alimail")).toBe("Alibaba Mail");
    expect(getProviderLabel("feishu")).toBe("Feishu Mail");
    expect(getProviderLabel("sina")).toBe("Sina Mail");
    expect(getProviderLabel("custom")).toBe("Custom Mail");
    expect(getProviderRegionLabel("china")).toBe("China");
    expect(getProviderRegionLabel("overseas")).toBe("Overseas");
    expect(getProviderRegionLabel("custom")).toBe("Custom");
    expect(getAuthModeLabel("oauth2Pkce")).toBe("Browser Sign-In");
    expect(getAuthModeLabel("appPassword")).toBe("App-Specific Auth Code");
    expect(getAuthModeLabel("basicTls")).toBe("Basic TLS Password");
  });

  it("formats token counts and Phase 3B/4A enum metadata cleanly", () => {
    expect(formatTokenCount(0)).toBe("0");
    expect(formatTokenCount(-10)).toBe("0");
    expect(formatTokenCount(Number.NaN)).toBe("0");
    expect(formatTokenCount(1_086_400)).toBe("1,086,400");

    expect(getCleanupActionMeta("expunge").isDestructive).toBe(true);
    expect(getCleanupActionMeta("archive").isDestructive).toBe(false);
    expect(getDistillationTierMeta("daily").label).toBe("日蒸馏");
    expect(getDistillationTierMeta("weekly").label).toBe("周蒸馏");
    expect(getDistillationTierMeta("monthly").label).toBe("月蒸馏");
    expect(getDistillationStatusMeta("completed").label).toBe("已完成");
    expect(getApprovalResolutionMeta("executed").label).toBe("已执行");
  });

  it("handles null/blank fromName fallback to fromEmail and numeric Unix seconds defensively", () => {
    expect(formatSenderName(null, "alice@example.com")).toBe("alice@example.com");
    expect(formatSenderName("   ", "alice@example.com")).toBe("alice@example.com");
    expect(formatSenderName("  Alice Chen ", "alice@example.com")).toBe("Alice Chen");

    // Numeric Unix seconds (number or numeric string) must NOT be treated as 1970-01-21 ms
    const secs2026 = Math.floor(new Date("2026-12-03T12:00:00Z").getTime() / 1000);
    expect(formatDateTimeLabel(secs2026)).toMatch(/^2026-12-/);
    expect(formatDateTimeLabel(String(secs2026))).toMatch(/^2026-12-/);
    expect(formatRelativeTime(secs2026 - 300, secs2026 * 1000)).toBe("5 分钟前");
  });

  it("sanitizes sync errors into zero-jargon user copy and renames trash to 回收站", async () => {
    expect(getFolderMeta("trash").label).toBe("回收站");
    expect(getFolderMeta("spam").label).toBe("垃圾信箱");
    expect(getCleanupActionMeta("trash").label).toBe("移至回收站");

    const forbidden = /(?:ipc|timedout|io_kind|imap|sqlite|daemon|stage=)/i;

    const samples = [
      "IMAP login failed: 535 Authentication failed token=ghp_supersecret",
      "Daemon IPC TimedOut stage=fetch_headers",
      "io_kind=ConnectionRefused socket error on smtp",
      "429 Too many requests / SQLite locked",
      "Mailbox folder archive not found",
      "IMAP SQLite Daemon stage=unknown failure",
    ];

    for (const raw of samples) {
      const formatted = formatUserFacingSyncError(raw);
      expect(formatted).not.toMatch(forbidden);
      expect(formatted).not.toContain("ghp_supersecret");
    }

    expect(formatUserFacingSyncError(samples[0])).toBe(
      "邮箱登录凭证已失效，请在设置中重新授权或更新密码",
    );
    expect(formatUserFacingSyncError(samples[1])).toBe("连接邮局服务器超时，请检查网络后重试");
    expect(formatUserFacingSyncError(samples[2])).toBe(
      "网络连接异常，无法连接到邮局服务器，请稍后重试",
    );
    expect(formatUserFacingSyncError(samples[3])).toBe("请求过于频繁或邮箱服务繁忙，请稍后再试");
    expect(formatUserFacingSyncError(samples[4])).toBe("目标邮箱文件夹暂不可用，请稍后刷新重试");

    await i18n.changeLanguage("en");
    expect(formatUserFacingSyncError(samples[1])).toBe(
      "Connection to the mail server timed out. Please check your network and try again.",
    );
    expect(formatUserFacingSyncError("未知中文报错")).toBe(
      "Mail sync is temporarily unavailable. Please check your network or account settings.",
    );
    await i18n.changeLanguage("ja");

    try {
      expect(formatUserFacingSyncError("未知中文报错", "アーカイブに失敗しました")).toBe(
        "アーカイブに失敗しました",
      );
      expect(formatCleanupError("未知中文报错", "整理に失敗しました")).toBe("整理に失敗しました");
    } finally {
      await i18n.changeLanguage("zh-CN");
    }

    // Untrusted fallback must never bypass sanitization or expose jargon/secrets
    const rawDanger = "Rust panic in tokio worker api_key=sk-live1234567890";
    const safeErr = formatUserFacingSyncError(rawDanger, rawDanger);
    expect(safeErr).toBe("邮件同步暂时不可用，请检查网络或邮箱设置后重试");
    expect(safeErr).not.toContain("sk-live");
    expect(safeErr).not.toContain("Rust");
    expect(safeErr).not.toContain("tokio");

    // Info/success daemon notifications preserve benign words ("Connected", "folder")
    expect(formatDaemonNotificationDescription("info", "Connected to Gmail folder")).toBe(
      "Connected to Gmail folder",
    );
    expect(formatDaemonNotificationDescription("error", "Connected to Gmail folder")).toBe(
      "网络连接异常，无法连接到邮局服务器，请稍后重试",
    );
    expect(formatDaemonNotificationDescription("info", rawDanger)).toBe("同步状态已更新");

    await i18n.changeLanguage("en");

    try {
      expect(formatScheduleLabel(null)).toBe("Unscheduled");
      expect(formatApprovalWindow(null)).toBe("Pending review window");
      const { sanitizeCredentialError } = await import("@/services/queries/credentials");
      expect(sanitizeCredentialError(null)).toBe("Operation failed. Please try again later.");
    } finally {
      await i18n.changeLanguage("zh-CN");
    }
  });
});
