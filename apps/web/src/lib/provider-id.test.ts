import { describe, expect, it } from "vite-plus/test";
import { normalizeMailProviderId, type CanonicalMailProviderId } from "./provider-id";

const RUST_AND_FRONTEND_CASES: ReadonlyArray<{
  input: string;
  expected: CanonicalMailProviderId;
}> = [
  { input: "gmail", expected: "gmail" },
  { input: "qq", expected: "qq" },
  { input: "netease_163", expected: "netease_163" },
  { input: "netease_126", expected: "netease_126" },
  { input: "netease_yeah", expected: "netease_yeah" },
  { input: "netease_qiye", expected: "netease_qiye" },
  { input: "outlook", expected: "outlook" },
  { input: "icloud", expected: "icloud" },
  { input: "tencent_exmail", expected: "tencent_exmail" },
  { input: "exmail", expected: "tencent_exmail" },
  { input: "alimail_qiye", expected: "alimail_qiye" },
  { input: "alimail", expected: "alimail_qiye" },
  { input: "aliyun_personal", expected: "aliyun_personal" },
  { input: "feishu", expected: "feishu" },
  { input: "lark", expected: "feishu" },
  { input: "sina", expected: "sina" },
  { input: "sohu", expected: "sohu" },
  { input: "yahoo", expected: "yahoo" },
  { input: "mail_139", expected: "mail_139" },
  { input: "fastmail", expected: "fastmail" },
  { input: "custom", expected: "custom" },
];

describe("normalizeMailProviderId", () => {
  it("maps every Rust provider ID and frontend alias to its canonical ID", () => {
    for (const { input, expected } of RUST_AND_FRONTEND_CASES) {
      expect(normalizeMailProviderId(input)).toBe(expected);
    }
  });

  it("handles uppercase, whitespace, and hyphenated aliases consistently", () => {
    expect(normalizeMailProviderId("  GMAIL  ")).toBe("gmail");
    expect(normalizeMailProviderId("NetEase-163")).toBe("netease_163");
    expect(normalizeMailProviderId("  netease-126 ")).toBe("netease_126");
    expect(normalizeMailProviderId("NETEASE-YEAH")).toBe("netease_yeah");
    expect(normalizeMailProviderId("NetEase-Qiye")).toBe("netease_qiye");
    expect(normalizeMailProviderId("Tencent-Exmail")).toBe("tencent_exmail");
    expect(normalizeMailProviderId(" EXMAIL ")).toBe("tencent_exmail");
    expect(normalizeMailProviderId("AliMail-Qiye")).toBe("alimail_qiye");
    expect(normalizeMailProviderId("  ALIMAIL ")).toBe("alimail_qiye");
    expect(normalizeMailProviderId("aliyun-personal")).toBe("aliyun_personal");
    expect(normalizeMailProviderId("  LARK ")).toBe("feishu");
    expect(normalizeMailProviderId("Mail-139")).toBe("mail_139");
    expect(normalizeMailProviderId("FastMail")).toBe("fastmail");
  });

  it("falls back to custom for nullish, empty, unknown, and prototype-like inputs", () => {
    expect(normalizeMailProviderId(null)).toBe("custom");
    expect(normalizeMailProviderId(undefined)).toBe("custom");
    expect(normalizeMailProviderId("")).toBe("custom");
    expect(normalizeMailProviderId("   ")).toBe("custom");
    expect(normalizeMailProviderId("protonmail")).toBe("custom");
    expect(normalizeMailProviderId("unknown_provider")).toBe("custom");
    expect(normalizeMailProviderId("toString")).toBe("custom");
    expect(normalizeMailProviderId("constructor")).toBe("custom");
    expect(normalizeMailProviderId("__proto__")).toBe("custom");
  });
});
