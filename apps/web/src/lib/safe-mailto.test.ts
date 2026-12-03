import { describe, expect, it } from "vitest";
import { getSafeMailtoHref } from "./safe-mailto";

describe("getSafeMailtoHref", () => {
  it("accepts valid mailto URIs including case-insensitive scheme, multiple recipients, and query params", () => {
    expect(getSafeMailtoHref("mailto:unsubscribe@example.com")).toBe(
      "mailto:unsubscribe@example.com",
    );
    expect(
      getSafeMailtoHref("  MAILTO:leave@list.example.org?subject=unsubscribe  "),
    ).toBe("mailto:leave@list.example.org?subject=unsubscribe");
    expect(
      getSafeMailtoHref(
        "mailto:leave1@example.com, leave2@example.org?subject=bye",
      ),
    ).toBe("mailto:leave1@example.com, leave2@example.org?subject=bye");
  });

  it("rejects unsafe protocols, empty values, control chars, encoded CRLF, and invalid mailto recipients", () => {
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
    expect(getSafeMailtoHref("mailto:user@example.com%0aBcc:evil@x.com")).toBeNull();
    expect(getSafeMailtoHref("mailto:user@example.com%0DBcc:evil@x.com")).toBeNull();
    expect(getSafeMailtoHref("mailto:@example.com")).toBeNull();
    expect(getSafeMailtoHref("mailto:a@")).toBeNull();
    expect(getSafeMailtoHref("mailto:@")).toBeNull();
    expect(getSafeMailtoHref("mailto:a@@b.com")).toBeNull();
    expect(getSafeMailtoHref("mailto:a@.example.com")).toBeNull();
    expect(getSafeMailtoHref("mailto:a@example.com.")).toBeNull();
    expect(getSafeMailtoHref("mailto:a@example..com")).toBeNull();
  });
});
