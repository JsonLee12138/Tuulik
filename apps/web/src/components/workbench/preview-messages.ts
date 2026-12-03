import type { UrgencyLevel } from "@/services/transport";
import type { ResolvedTheme } from "@/lib/theme";

/**
 * Pure presentation preview fixtures for the Phase 1B three-pane shell skeleton.
 * Real message listing and `tuulik-mail://` sanitized HTML streams connect in Phase 2.
 */
export interface PreviewMessage {
  id: string;
  accountId: string;
  accountEmail: string;
  categoryId: string;
  categoryName: string;
  urgency: UrgencyLevel;
  fromName: string;
  fromEmail: string;
  subject: string;
  snippet: string;
  receivedLabel: string;
  unread: boolean;
  starred: boolean;
  triageSourceLabel: string;
  hasRemoteImages: boolean;
  blockedImageCount: number;
  otpHint?: string;
  bodyParagraphs: string[];
  bodyMetadataNote?: string;
}

export const PHASE_1B_PREVIEW_MESSAGES: PreviewMessage[] = [
  {
    id: "preview-msg-otp-1",
    accountId: "acc-163-billing",
    accountEmail: "alex_ops@163.com",
    categoryId: "verification",
    categoryName: "验证码与安全告警",
    urgency: "instant",
    fromName: "阿里云安全中心",
    fromEmail: "security@notice.aliyun.com",
    subject: "登录校验验证码 849216（5 分钟内有效）",
    snippet: "您正在通过新设备登录控制台，本次一次性验证码为 849216，如非本人操作请立即冻结密钥。",
    receivedLabel: "14:47",
    unread: true,
    starred: false,
    triageSourceLabel: "L0 验证码预检",
    hasRemoteImages: true,
    blockedImageCount: 2,
    otpHint: "849216",
    bodyParagraphs: [
      "您好，检测到您正在对账号 alex_ops@163.com 执行控制台敏感登录验证。",
      "本次一次性安全验证码：849216（5 分钟内有效）。请勿向任何第三方泄露此验证码。",
      "风铃已将该邮件判定为 Instant 级别并通过系统原生通知秒级送达；此预览仅用于 Phase 1B 沙盒阅读容器骨架展示。",
    ],
    bodyMetadataNote: "已通过 L0 确定性规则匹配（0 Token · <5ms）",
  },
  {
    id: "preview-msg-collab-2",
    accountId: "acc-feishu-work",
    accountEmail: "alex@tuulik.dev",
    categoryId: "collab",
    categoryName: "代码与协作动态",
    urgency: "digest",
    fromName: "GitHub Notifications",
    fromEmail: "notifications@github.com",
    subject: "[Tuulik] PR #42: Implement LazyCredentialStore single-root encryption",
    snippet: "rust-engineer requested your review on crates/tuulik-core/src/credentials.rs (+318 -12).",
    receivedLabel: "14:22",
    unread: true,
    starred: true,
    triageSourceLabel: "L1 Laya · 0.96",
    hasRemoteImages: true,
    blockedImageCount: 4,
    bodyParagraphs: [
      "rust-engineer 已提交 Phase 1A 核心凭据加密库 PR #42，并请求您进行代码审查。",
      "变更摘要：实现单根密钥 OS Keychain 读写、AES-256-GCM + HMAC-SHA256 子密钥派生以及 zeroize 内存清零，三端无条件编译单测已全部通过。",
      "该类 GitHub 协作动态默认按 Digest 策略在 30 分钟窗口内合并摘要，不打断编码心流。",
    ],
    bodyMetadataNote: "L1 本地 Laya 决策完成（18ms · 正文未离开本机）",
  },
  {
    id: "preview-msg-work-3",
    accountId: "acc-feishu-work",
    accountEmail: "alex@tuulik.dev",
    categoryId: "work",
    categoryName: "核心工作往来",
    urgency: "digest",
    fromName: "林致远",
    fromEmail: "zhiyuan.lin@tuulik.dev",
    subject: "Re: Phase 1 前后端 Day-1 DTO 契约确认",
    snippet: "已对齐 5 个 Tauri Command 名称和 camelCase 字段定义，下午合并分支后即可联调。",
    receivedLabel: "13:50",
    unread: true,
    starred: true,
    triageSourceLabel: "L0 发件人规则",
    hasRemoteImages: false,
    blockedImageCount: 0,
    bodyParagraphs: [
      "Hi Alex，",
      "我们已确认 Phase 1 Day-1 的 5 个命令契约（get_daemon_status、list_accounts、list_categories、list_pending_approvals、get_ai_routing_status）均采用全量 camelCase 序列化。",
      "待 Phase 1A 与 Phase 1B 合并后，前端 TauriTransport 会直接无缝切换至真实 IPC 通道。",
    ],
  },
  {
    id: "preview-msg-finance-4",
    accountId: "acc-gmail-personal",
    accountEmail: "alex.chen@gmail.com",
    categoryId: "finance",
    categoryName: "账单与云资源",
    urgency: "digest",
    fromName: "Cloudflare Billing",
    fromEmail: "billing@cloudflare.com",
    subject: "Monthly invoice #CF-2026-1203 is ready ($24.00)",
    snippet: "Your monthly statement for Workers & R2 storage is available. No action required.",
    receivedLabel: "11:15",
    unread: false,
    starred: false,
    triageSourceLabel: "L0 每日蒸馏",
    hasRemoteImages: true,
    blockedImageCount: 3,
    bodyParagraphs: [
      "Your monthly Cloudflare invoice #CF-2026-1203 totaling $24.00 has been finalized.",
      "Payment method ending in 4242 will be charged automatically within 24 hours. Remote logo images and tracking beacons have been stripped by default.",
    ],
    bodyMetadataNote: "该发件人已由每日战术蒸馏固化为 L0 硬规则",
  },
  {
    id: "preview-msg-newsletter-5",
    accountId: "acc-gmail-personal",
    accountEmail: "alex.chen@gmail.com",
    categoryId: "newsletter",
    categoryName: "订阅与技术周刊",
    urgency: "silent",
    fromName: "This Week in Rust",
    fromEmail: "digest@this-week-in-rust.org",
    subject: "This Week in Rust #681 — Async traits, SQLite FTS5 & Tauri v2",
    snippet: "Curated updates from the Rust community, crate releases, and engineering deep dives.",
    receivedLabel: "昨天",
    unread: true,
    starred: false,
    triageSourceLabel: "L0 List-Id 规则",
    hasRemoteImages: true,
    blockedImageCount: 5,
    bodyParagraphs: [
      "Welcome to issue #681 of This Week in Rust.",
      "Highlights include improvements in Rust 2024 edition diagnostics, zero-copy MIME decoding benchmarks, and lightweight desktop daemon architectures.",
      "订阅资讯类邮件默认以 Silent 策略静默入箱，不触发弹窗和角标红点焦虑。",
    ],
  },
  {
    id: "preview-msg-promo-6",
    accountId: "acc-qq-archive",
    accountEmail: "284910382@qq.com",
    categoryId: "promo",
    categoryName: "营销推广",
    urgency: "silent",
    fromName: "某云厂商年度大促",
    fromEmail: "promo@campaign.example.cn",
    subject: "双十二云主机限时 1.5 折，新老同享续费礼包",
    snippet: "精选轻量应用服务器低至 38 元/年，包含 3 处外链追踪像素已被默认阻断。",
    receivedLabel: "12-01",
    unread: false,
    starred: false,
    triageSourceLabel: "L2 生成式归类",
    hasRemoteImages: true,
    blockedImageCount: 7,
    bodyParagraphs: [
      "这是一封典型的周期性营销推广邮件预览样本。",
      "在后续 Phase 3B 月度规则蒸馏中，连续 30 天未打开且频繁被清理的促销发件人将进入静默/RFC 8058 一键退订建议列表。",
    ],
  },
];

function escapeHtml(text: string): string {
  return text
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");
}

/**
 * Generates static, script-free HTML for the strict `<iframe sandbox="" srcDoc={...} />` container.
 */
export function buildSandboxedPreviewSrcDoc(
  message: PreviewMessage,
  theme: ResolvedTheme,
): string {
  const isDark = theme === "dark";
  const bg = isDark ? "#0d0d0d" : "#ffffff";
  const fg = isDark ? "#e5e5e5" : "#171717";
  const muted = isDark ? "#a3a3a3" : "#525252";
  const surface = isDark ? "#171717" : "#fafafa";
  const border = isDark ? "rgba(255,255,255,0.10)" : "#e5e5e5";

  const otpBlock = message.otpHint
    ? `<div style="margin:0 0 20px;padding:12px 16px;border-radius:8px;border:1px solid ${border};background:${surface};display:inline-flex;align-items:center;gap:12px;">
        <span style="font-size:12px;color:${muted};">检测到的验证码</span>
        <strong style="font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:18px;letter-spacing:0.14em;color:${fg};">${escapeHtml(message.otpHint)}</strong>
      </div>`
    : "";

  const paragraphs = message.bodyParagraphs
    .map(
      (line) =>
        `<p style="margin:0 0 14px;line-height:1.72;font-size:14px;color:${fg};">${escapeHtml(line)}</p>`,
    )
    .join("");

  const noteBlock = message.bodyMetadataNote
    ? `<div style="margin-top:24px;padding-top:14px;border-top:1px solid ${border};font-size:12px;color:${muted};">${escapeHtml(message.bodyMetadataNote)}</div>`
    : "";

  return `<!DOCTYPE html>
<html lang="zh-CN">
<head>
  <meta charset="utf-8" />
  <meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:; script-src 'none';" />
  <title>${escapeHtml(message.subject)}</title>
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
