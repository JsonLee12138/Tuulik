import { describe, expect, it } from "vitest";
import { getSafeMailtoHref } from "./safe-mailto";

describe("getSafeMailtoHref", () => {
  it("accepts valid mailto URIs including case-insensitive scheme and query params", () => {
    expect(getSafeMailtoHref("mailto:unsubscribe@example.com")).toBe(
      "mailto:unsubscribe@example.com",
    );
    expect(
      getSafeMailtoHref("  MAILTO:leave@list.example.org?subject=unsubscribe  "),
    ).toBe("mailto:leave@list.example.org?subject=unsubscribe");
  });

  it("rejects unsafe protocols, empty values, control chars, and invalid mailto targets", () => {
    expect(getSafeMailtoHref(null)).toBeNull();
    expect(getSafeMailtoHref(undefined)).toBeNull();
    expect(getSafeMailtoHref("   ")).toBeNull();
    expect(getSafeMailtoHref("javascript:alert(1)")).toBeNull();
    expect(getSafeMailtoHref("data:text/html,<script>alert(1)</script>")).toBeNull();
    expect(getSafeMailtoHref("https://example.com/unsub")).toBeNull();
    expect(getSafeMailtoHref("http://example.com/unsub")).toBeNull();
    expect(getSafeMailtoHref("mailto://evil.example.com")).toBeNull();
    expect(getSafeMailtoHref("mailto:no-at-sign")).toBeNull();
    expect(getSafeMailtoHref("mailto:user@example.com\nBcc:evil@x.com")).toBeNull();
  });
});
