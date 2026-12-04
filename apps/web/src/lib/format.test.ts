import { describe, expect, it } from "vitest";
import {
  formatApprovalWindow,
  formatBytes,
  formatDateTimeLabel,
  formatHitRate,
  formatRelativeTime,
  formatScheduleLabel,
  formatSenderName,
  formatTokenCount,
  getApprovalKindLabel,
  getApprovalResolutionMeta,
  getApprovalSourceLabel,
  getCleanupActionMeta,
  getCredentialKindLabel,
  getDistillationStatusMeta,
  getDistillationTierMeta,
  getProviderLabel,
  getSyncStatusMeta,
  getUrgencyMeta,
  hitRateToPercent,
  isDestructiveApprovalKind,
} from "./format";

describe("Presentation format helpers", () => {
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

    expect(getSyncStatusMeta("idle").label).toBe("IDLE 保活");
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

    expect(getApprovalSourceLabel("mcpClient")).toBe("MCP 客户端");
    expect(getApprovalSourceLabel("daemonDistill")).toBe("守护进程蒸馏");
    expect(getApprovalSourceLabel("bulkCleanup")).toBe("批量清理护栏");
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
});
