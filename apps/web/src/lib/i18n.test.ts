import { describe, expect, it } from "vite-plus/test";
import { normalizeSupportedLocale, SUPPORTED_LOCALES, toBcp47Locale } from "@/lib/i18n";

describe("normalizeSupportedLocale", () => {
  it("includes Japanese and Korean in the supported locale list", () => {
    expect(SUPPORTED_LOCALES).toEqual(["zh-CN", "en", "ja", "ko"]);
  });

  it("maps Japanese and Korean system tags onto ja and ko", () => {
    expect(normalizeSupportedLocale("ja")).toBe("ja");
    expect(normalizeSupportedLocale("ja-JP")).toBe("ja");
    expect(normalizeSupportedLocale("ko")).toBe("ko");
    expect(normalizeSupportedLocale("ko-KR")).toBe("ko");
  });

  it("keeps existing Chinese and English mappings", () => {
    expect(normalizeSupportedLocale("zh-CN")).toBe("zh-CN");
    expect(normalizeSupportedLocale("zh-TW")).toBe("zh-CN");
    expect(normalizeSupportedLocale("en-US")).toBe("en");
  });

  it("maps supported locales onto BCP 47 tags for Intl", () => {
    expect(toBcp47Locale("ja-JP")).toBe("ja-JP");
    expect(toBcp47Locale("ko")).toBe("ko-KR");
    expect(toBcp47Locale("en")).toBe("en-US");
    expect(toBcp47Locale("zh")).toBe("zh-CN");
  });
});
