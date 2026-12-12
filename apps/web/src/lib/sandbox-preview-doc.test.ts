import { describe, expect, it } from "vitest";
import {
  buildSandboxedMessageSrcDoc,
  buildSandboxedPreviewSrcDoc,
  buildSanitizedMessageUrl,
} from "./sandbox-preview-doc";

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

describe("buildSanitizedMessageUrl", () => {
  it("allows tuulik-mail: and tuulik-mail.localhost http/https URLs while preserving query params", () => {
    const enabled = buildSanitizedMessageUrl(
      "tuulik-mail://localhost/messages/msg-1?theme=dark&v=2",
      true,
    );
    expect(enabled).toBe(
      "tuulik-mail://localhost/messages/msg-1?theme=dark&v=2&remoteImages=1",
    );

    const disabled = buildSanitizedMessageUrl(
      "tuulik-mail://localhost/messages/msg-1?theme=dark&remoteImages=1",
      false,
    );
    expect(disabled).toBe("tuulik-mail://localhost/messages/msg-1?theme=dark");

    const httpLocal = buildSanitizedMessageUrl(
      "http://tuulik-mail.localhost/messages/msg-2?theme=light",
      true,
    );
    expect(httpLocal).toBe(
      "http://tuulik-mail.localhost/messages/msg-2?theme=light&remoteImages=1",
    );

    const httpsLocal = buildSanitizedMessageUrl(
      "https://tuulik-mail.localhost/messages/msg-3?remoteImages=1&mode=strict",
      false,
    );
    expect(httpsLocal).toBe("https://tuulik-mail.localhost/messages/msg-3?mode=strict");

    const themed = buildSanitizedMessageUrl(
      "tuulik-mail://localhost/messages/msg-4?theme=auto",
      true,
      "dark",
    );
    expect(themed).toBe(
      "tuulik-mail://localhost/messages/msg-4?theme=dark&remoteImages=1",
    );
  });

  it("rejects protocol-relative URLs, external HTTP(S) domains, relative paths, and dangerous schemes", () => {
    expect(buildSanitizedMessageUrl("//evil.example/x", true)).toBeNull();
    expect(buildSanitizedMessageUrl("/\\evil.example/x", true)).toBeNull();
    expect(buildSanitizedMessageUrl("https://evil.example/x", true)).toBeNull();
    expect(buildSanitizedMessageUrl("http://evil.example/x", false)).toBeNull();
    expect(buildSanitizedMessageUrl("/messages/msg-1", true)).toBeNull();
    expect(buildSanitizedMessageUrl("javascript:alert(1)", true)).toBeNull();
    expect(buildSanitizedMessageUrl("data:text/html,<script>1</script>", false)).toBeNull();
    expect(buildSanitizedMessageUrl("   ", true)).toBeNull();
  });
});

describe("buildSandboxedMessageSrcDoc", () => {
  it("escapes message detail fields and reflects per-message remote image state", () => {
    const baseDetail = {
      id: "msg-xss",
      accountId: "acc-1",
      threadId: "thr-1",
      fromName: "Attacker",
      fromEmail: "evil@example.com",
      toEmails: ["me@example.com"],
      ccEmails: [],
      subject: `<script>alert("boom")</script>`,
      categoryId: "work",
      urgency: "digest",
      folderRole: "inbox" as const,
      isRead: false,
      isStarred: false,
      receivedAt: "2026-12-03T12:00:00Z",
      bodyText: `First line <img src=x onerror=alert(1)>\n\nSecond paragraph`,
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-xss",
      hasRemoteImages: true,
      remoteImageCount: 3,
      attachments: [],
    };

    const blockedDoc = buildSandboxedMessageSrcDoc(baseDetail, "light", false);
    expect(blockedDoc).not.toContain("<script>");
    expect(blockedDoc).not.toContain("<img src=x");
    expect(blockedDoc).toContain("已阻断 3 张远程图片");

    const allowedDoc = buildSandboxedMessageSrcDoc(baseDetail, "light", true);
    expect(allowedDoc).toContain("已仅对本封邮件开启按需加载（3 张外部图片已放行");
  });

  it("renders English doc lang and remote image notes when locale is en", async () => {
    const { setAppLanguage } = await import("@/lib/i18n");
    setAppLanguage("en");
    const html = buildSandboxedMessageSrcDoc(
      {
        id: "msg-en",
        accountId: "acc-1",
        threadId: "thr-1",
        fromName: "Sender",
        fromEmail: "sender@example.com",
        toEmails: ["me@example.com"],
        ccEmails: [],
        subject: "Code 123456",
        categoryId: "verification",
        urgency: "instant",
        folderRole: "inbox",
        isRead: false,
        isStarred: false,
        receivedAt: "2026-12-03T12:00:00Z",
        bodyText: "Verification body",
        sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-en",
        hasRemoteImages: true,
        remoteImageCount: 2,
        attachments: [],
      },
      "light",
      false,
    );
    expect(html).toContain('<html lang="en">');
    expect(html).toContain("Detected verification code");
    expect(html).toContain("Remote images: blocked 2 remote images");
  });
});
