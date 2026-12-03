import { describe, expect, it } from "vitest";
import {
  formatBytes,
  formatHitRate,
  formatScheduleLabel,
  getProviderLabel,
} from "./format";

describe("Presentation format helpers", () => {
  it("formats RSS byte counts cleanly", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1024 * 1024 * 28.4)).toBe("28.4 MB");
  });

  it("formats L0 hit rate whether passed as 0..1 ratio or percentage", () => {
    expect(formatHitRate(0.742)).toBe("74.2%");
    expect(formatHitRate(74.2)).toBe("74.2%");
    expect(formatHitRate(0)).toBe("0.0%");
  });

  it("formats ISO timestamps and falls back gracefully", () => {
    expect(formatScheduleLabel(null)).toBe("未计划");
    expect(formatScheduleLabel("今日 18:30")).toBe("今日 18:30");
    expect(formatScheduleLabel("2026-12-04T03:00:00+08:00")).toMatch(/\d{2}-\d{2} \d{2}:\d{2}/);
  });

  it("maps provider identifiers to display labels", () => {
    expect(getProviderLabel("netease_163")).toBe("网易 163");
    expect(getProviderLabel("qq")).toBe("QQ 邮箱");
    expect(getProviderLabel("gmail")).toBe("Gmail");
    expect(getProviderLabel("unknown_provider")).toBe("unknown_provider");
  });
});
