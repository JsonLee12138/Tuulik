import { describe, expect, it } from "vitest";
import { buildSandboxedPreviewSrcDoc } from "./sandbox-preview-doc";

describe("buildSandboxedPreviewSrcDoc", () => {
  it("escapes XSS payloads, script tags, and HTML attribute injections across all fields", () => {
    const html = buildSandboxedPreviewSrcDoc(
      {
        subject: `</title><script>alert("xss")</script>`,
        otpHint: `<img src=x onerror="alert(1)">`,
        bodyParagraphs: [
          `Hello <script>fetch('https://evil.example')</script> & "quoted" 'single'`,
          `<a href="javascript:alert(1)" onclick="steal()">click</a>`,
        ],
        bodyMetadataNote: `<svg onload="alert('note')">`,
      },
      "light",
    );

    expect(html).not.toContain("<script>");
    expect(html).not.toContain("<img src=x");
    expect(html).not.toContain("<svg onload=");
    expect(html).not.toContain('<a href="javascript:');

    expect(html).toContain("&lt;/title&gt;&lt;script&gt;alert(&quot;xss&quot;)&lt;/script&gt;");
    expect(html).toContain("&lt;img src=x onerror=&quot;alert(1)&quot;&gt;");
    expect(html).toContain("&amp; &quot;quoted&quot; &#39;single&#39;");
    expect(html).toContain("&lt;svg onload=&quot;alert(&#39;note&#39;)&quot;&gt;");
  });

  it("embeds strict zero-script CSP including base-uri and form-action restrictions", () => {
    const html = buildSandboxedPreviewSrcDoc(
      {
        subject: "CSP check",
        bodyParagraphs: ["Safe body"],
      },
      "dark",
    );

    expect(html).toContain(
      `content="default-src 'none'; base-uri 'none'; form-action 'none'; style-src 'unsafe-inline'; img-src data:; script-src 'none';"`
    );
    expect(html).toContain("background: #0d0d0d;");
    expect(html).toContain("color: #e5e5e5;");
  });
});
