import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import {
  CANONICAL_MAIL_PROVIDER_IDS,
  normalizeMailProviderId,
  type CanonicalMailProviderId,
} from "@/lib/provider-id";
import { ProviderIcon } from "./provider-icon";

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

describe("ProviderIcon", () => {
  it("renders inline SVG with zero external URLs for every canonical provider and unknown fallback", () => {
    const inputs: Array<{ raw: string | null | undefined; expected: CanonicalMailProviderId }> =
      [
        ...CANONICAL_MAIL_PROVIDER_IDS.map((id) => ({ raw: id, expected: id })),
        { raw: "exmail", expected: "tencent_exmail" },
        { raw: "alimail", expected: "alimail_qiye" },
        { raw: "lark", expected: "feishu" },
        { raw: "unknown_provider", expected: "custom" },
        { raw: null, expected: "custom" },
        { raw: undefined, expected: "custom" },
      ];

    for (const { raw, expected } of inputs) {
      const { container, unmount } = render(<ProviderIcon providerId={raw} />);
      const svg = container.querySelector("svg");

      expect(svg).not.toBeNull();
      expect(svg?.getAttribute("data-provider-icon")).toBe(expected);
      expect(svg?.getAttribute("aria-hidden")).toBe("true");
      expect(svg?.getAttribute("viewBox")).toBe("0 0 24 24");
      expect(svg?.getAttribute("width")).toBe("16");
      expect(svg?.getAttribute("height")).toBe("16");
      expect(
        svg?.querySelectorAll("path, rect, circle, ellipse").length,
      ).toBeGreaterThan(0);

      expect(container.querySelector("img")).toBeNull();
      expect(container.innerHTML).not.toMatch(/https?:\/\//i);

      unmount();
    }
  });

  it("forwards size, className, and SVG props while preserving canonical data attribute", () => {
    const { container } = render(
      <ProviderIcon
        providerId="  NetEase-163 "
        size={14}
        className="text-red-500"
        aria-hidden={false}
        aria-label="NetEase 163"
        data-testid="provider-svg"
      />,
    );

    const svg = container.querySelector("svg");
    expect(svg).not.toBeNull();
    expect(svg?.getAttribute("data-provider-icon")).toBe("netease_163");
    expect(svg?.getAttribute("data-testid")).toBe("provider-svg");
    expect(svg?.getAttribute("width")).toBe("14");
    expect(svg?.getAttribute("height")).toBe("14");
    expect(svg?.getAttribute("aria-hidden")).toBe("false");
    expect(svg?.getAttribute("aria-label")).toBe("NetEase 163");
    expect(svg?.classList.contains("text-red-500")).toBe(true);
    expect(svg?.classList.contains("shrink-0")).toBe(true);
  });

  it("assigns unique <defs> IDs across multiple instances of the same provider", () => {
    const { container } = render(
      <div>
        {CANONICAL_MAIL_PROVIDER_IDS.map((id) => (
          <div key={id}>
            <ProviderIcon providerId={id} />
            <ProviderIcon providerId={id} />
          </div>
        ))}
      </div>,
    );

    const defsElements = Array.from(
      container.querySelectorAll("svg defs [id]"),
    );
    expect(defsElements.length).toBeGreaterThan(0);

    const ids = defsElements.map((el) => el.getAttribute("id"));
    expect(ids.every((id): id is string => Boolean(id))).toBe(true);
    expect(new Set(ids).size).toBe(ids.length);

    const html = container.innerHTML;
    const urlRefs = Array.from(
      html.matchAll(/url\(#([^)]+)\)/g),
      (match) => match[1] ?? "",
    );
    expect(urlRefs.length).toBeGreaterThan(0);
    const idSet = new Set(ids);
    for (const ref of urlRefs) {
      expect(ref.length).toBeGreaterThan(0);
      expect(idSet.has(ref)).toBe(true);
    }
  });
});
