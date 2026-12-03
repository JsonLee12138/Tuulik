import { describe, expect, it } from "vitest";
import {
  formatBytes,
  formatHitRate,
  formatScheduleLabel,
  getProviderLabel,
  getSyncStatusMeta,
  getUrgencyMeta,
  hitRateToPercent,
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

  it("formats ISO timestamps and falls back gracefully", () => {
    expect(formatScheduleLabel(null)).toBe("未计划");
    expect(formatScheduleLabel("今日 18:30")).toBe("今日 18:30");
    expect(formatScheduleLabel("2026-12-04T03:00:00+08:00")).toMatch(/\d{2}-\d{2} \d{2}:\d{2}/);
  });

  it("maps provider identifiers, sync statuses, and urgency levels with safe fallbacks", () => {
    expect(getProviderLabel("netease_163")).toBe("网易 163");
    expect(getProviderLabel("qq")).toBe("QQ 邮箱");
    expect(getProviderLabel("gmail")).toBe("Gmail");
    expect(getProviderLabel("unknown_provider")).toBe("unknown_provider");

    expect(getSyncStatusMeta("idle").label).toBe("IDLE 保活");
    expect(getSyncStatusMeta("future_state").label).toBe("状态未知");

    expect(getUrgencyMeta("instant").shortLabel).toBe("Instant");
    expect(getUrgencyMeta("future_urgency").shortLabel).toBe("Digest");
  });
});
