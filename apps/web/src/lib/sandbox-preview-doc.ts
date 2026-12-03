import type { ResolvedTheme } from "@/lib/theme";
import type { MessageDetail } from "@/services/transport";

export interface SandboxedPreviewContent {
  subject: string;
  otpHint?: string;
  bodyParagraphs: string[];
  bodyMetadataNote?: string;
}

const ALLOWED_HTTP_SANDBOX_HOST = "tuulik-mail.localhost";

function escapeHtml(text: string): string {
  return text
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");
}

/**
 * Safely toggles `remoteImages=1` on a sanitized backend message URL while
 * preserving existing query parameters and strictly allowing only:
 * - `tuulik-mail:` custom protocol URLs
 * - `http:` / `https:` URLs targeting `tuulik-mail.localhost` (Tauri Windows custom protocol mapping)
 *
 * Protocol-relative (`//`, `/\`), arbitrary external `http:`/`https:` hosts,
 * and dangerous schemes (`javascript:`, `data:`) are fail-closed to `null`.
 */
export function buildSanitizedMessageUrl(
  rawUrl: string,
  allowRemoteImages: boolean,
): string | null {
  const trimmed = rawUrl.trim();
  if (!trimmed || trimmed.startsWith("//") || trimmed.startsWith("/\\")) {
    return null;
  }

  try {
    const parsed = new URL(trimmed);
    const protocol = parsed.protocol.toLowerCase();
    const isCustomMailProtocol = protocol === "tuulik-mail:";
    const isLocalhostMailProtocol =
      (protocol === "http:" || protocol === "https:") &&
      parsed.hostname.toLowerCase() === ALLOWED_HTTP_SANDBOX_HOST;

    if (!isCustomMailProtocol && !isLocalhostMailProtocol) {
      return null;
    }

    if (allowRemoteImages) {
      parsed.searchParams.set("remoteImages", "1");
    } else {
      parsed.searchParams.delete("remoteImages");
    }
    return parsed.toString();
  } catch {
    return null;
  }
}

/**
 * Generates static, script-free HTML for the strict `<iframe sandbox="" srcDoc={...} />` container.
 */
export function buildSandboxedPreviewSrcDoc(
  content: SandboxedPreviewContent,
  theme: ResolvedTheme,
): string {
  const isDark = theme === "dark";
  const bg = isDark ? "#0d0d0d" : "#ffffff";
  const fg = isDark ? "#e5e5e5" : "#171717";
  const muted = isDark ? "#a3a3a3" : "#525252";
  const surface = isDark ? "#171717" : "#fafafa";
  const border = isDark ? "rgba(255,255,255,0.10)" : "#e5e5e5";

  const otpBlock = content.otpHint
    ? `<div style="margin:0 0 20px;padding:12px 16px;border-radius:8px;border:1px solid ${border};background:${surface};display:inline-flex;align-items:center;gap:12px;">
        <span style="font-size:12px;color:${muted};">检测到的验证码</span>
        <strong style="font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:18px;letter-spacing:0.14em;color:${fg};">${escapeHtml(content.otpHint)}</strong>
      </div>`
    : "";

  const paragraphs = content.bodyParagraphs
    .map(
      (line) =>
        `<p style="margin:0 0 14px;line-height:1.72;font-size:14px;color:${fg};">${escapeHtml(line)}</p>`,
    )
    .join("");

  const noteBlock = content.bodyMetadataNote
    ? `<div style="margin-top:24px;padding-top:14px;border-top:1px solid ${border};font-size:12px;color:${muted};">${escapeHtml(content.bodyMetadataNote)}</div>`
    : "";

  return `<!DOCTYPE html>
<html lang="zh-CN">
<head>
  <meta charset="utf-8" />
  <meta http-equiv="Content-Security-Policy" content="default-src 'none'; base-uri 'none'; form-action 'none'; style-src 'unsafe-inline'; img-src data:; script-src 'none';" />
  <title>${escapeHtml(content.subject)}</title>
  <style>
    * { box-sizing: border-box; }
    html, body {
      margin: 0;
      padding: 0;
      background: ${bg};
      color: ${fg};
      font-family: Inter, "PingFang SC", -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
      -webkit-font-smoothing: antialiased;
    }
    article {
      max-width: 68ch;
      padding: 24px 28px 36px;
    }
  </style>
</head>
<body>
  <article>
    ${otpBlock}
    ${paragraphs}
    ${noteBlock}
  </article>
</body>
</html>`;
}

/**
 * Browser-mock fallback renderer for `MessageDetail` inside strict `<iframe sandbox="" srcDoc={...} />`.
 * Escapes all untrusted fields, strips scripts/handlers completely, and surfaces per-message remote
 * image consent state without triggering external network fetches.
 */
export function buildSandboxedMessageSrcDoc(
  detail: MessageDetail,
  theme: ResolvedTheme,
  allowRemoteImages: boolean,
): string {
  const paragraphs = detail.bodyText
    .split(/\r?\n\s*\r?\n/)
    .map((block) => block.trim())
    .filter((block) => block.length > 0);

  const otpMatch = detail.subject.match(/\b(\d{6})\b/);
  const otpHint =
    detail.categoryId === "verification" && otpMatch ? otpMatch[1] : undefined;

  const remoteImageNote = detail.hasRemoteImages
    ? allowRemoteImages
      ? `远程图片状态：已仅对本封邮件开启按需加载（${detail.remoteImageCount} 张外部图片已放行，脚本仍严格禁用）`
      : `远程图片状态：已阻断 ${detail.remoteImageCount} 张远程图片与潜在追踪像素`
    : "本封邮件不含远程外部图片资源";

  return buildSandboxedPreviewSrcDoc(
    {
      subject: detail.subject,
      otpHint,
      bodyParagraphs: paragraphs.length > 0 ? paragraphs : [detail.bodyText || "（空正文）"],
      bodyMetadataNote: remoteImageNote,
    },
    theme,
  );
}
