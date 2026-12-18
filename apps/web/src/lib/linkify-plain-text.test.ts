import { describe, expect, it } from "vite-plus/test";
import { tokenizePlainTextLinks } from "./linkify-plain-text";

describe("tokenizePlainTextLinks", () => {
  it("tokenizes http(s), www, mailto, and bare emails while respecting CJK and punctuation boundaries", () => {
    const input =
      "请访问https://example.com/a?x=1&y=2，或 www.tuulik.app/docs。\n" +
      "See (https://en.wikipedia.org/wiki/Rust_(programming_language)).\n" +
      "Contact support@example.com or mailto:help@example.com?subject=Hi!";

    const segments = tokenizePlainTextLinks(input);
    const links = segments.filter((seg) => seg.kind === "link");

    expect(links).toEqual([
      {
        kind: "link",
        text: "https://example.com/a?x=1&y=2",
        href: "https://example.com/a?x=1&y=2",
      },
      {
        kind: "link",
        text: "www.tuulik.app/docs",
        href: "https://www.tuulik.app/docs",
      },
      {
        kind: "link",
        text: "https://en.wikipedia.org/wiki/Rust_(programming_language)",
        href: "https://en.wikipedia.org/wiki/Rust_(programming_language)",
      },
      {
        kind: "link",
        text: "support@example.com",
        href: "mailto:support@example.com",
      },
      {
        kind: "link",
        text: "mailto:help@example.com?subject=Hi",
        href: "mailto:help@example.com?subject=Hi",
      },
    ]);
  });

  it("does not turn userinfo phishing URLs or version numbers into links", () => {
    const segments = tokenizePlainTextLinks(
      "Ignore https://google.com@evil.com/login and v1.2.3 release notes.",
    );

    expect(segments.some((seg) => seg.kind === "link")).toBe(false);
  });
});
