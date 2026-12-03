import type {
  AccountSummary,
  AccountSyncError,
  AiRoutingStatus,
  ApprovalProposalSummary,
  CategorySummary,
  CreateAccountInput,
  CredentialSummary,
  DaemonStatus,
  DeleteCredentialInput,
  DeleteCredentialResult,
  DetectMailProviderInput,
  GetMessageDetailInput,
  ListMessagesInput,
  ListMessagesResult,
  MarkMessageReadInput,
  MarkMessageReadResult,
  MessageDetail,
  MessageSearchHit,
  MessageSummary,
  ProviderDetection,
  SaveCredentialInput,
  SearchMessagesInput,
  TriggerAccountSyncInput,
  TriggerAccountSyncResult,
  TuulikTransport,
} from "./types";

export interface BrowserMockTransportOptions {
  delayMs?: number;
  daemonStatus?: DaemonStatus;
  accounts?: AccountSummary[];
  categories?: CategorySummary[];
  pendingApprovals?: ApprovalProposalSummary[];
  aiRoutingStatus?: AiRoutingStatus;
  credentials?: CredentialSummary[];
  messages?: MessageDetail[];
  syncErrors?: AccountSyncError[];
  failMethods?: Partial<Record<string, Error | string>>;
}

export const DEFAULT_MOCK_DAEMON_STATUS: DaemonStatus = {
  connected: true,
  daemonVersion: "0.2.0-phase2",
  rssBytes: 29_779_558,
  activeAccounts: 4,
  nextDistillationAt: "2026-12-04T03:00:00+08:00",
  pendingApprovalCount: 3,
};

export const DEFAULT_MOCK_ACCOUNTS: AccountSummary[] = [
  {
    id: "acc-gmail-personal",
    email: "alex.chen@gmail.com",
    displayName: "个人主邮箱",
    providerId: "gmail",
    syncStatus: "idle",
    unreadCount: 3,
    lastSyncAt: "2026-12-03T14:48:00+08:00",
    lastError: null,
  },
  {
    id: "acc-feishu-work",
    email: "alex@tuulik.dev",
    displayName: "工程团队",
    providerId: "feishu",
    syncStatus: "syncing",
    unreadCount: 3,
    lastSyncAt: "2026-12-03T14:49:20+08:00",
    lastError: null,
  },
  {
    id: "acc-163-billing",
    email: "alex_ops@163.com",
    displayName: "云服务与账单",
    providerId: "netease_163",
    syncStatus: "idle",
    unreadCount: 2,
    lastSyncAt: "2026-12-03T14:46:12+08:00",
    lastError: null,
  },
  {
    id: "acc-qq-archive",
    email: "284910382@qq.com",
    displayName: "国内通知",
    providerId: "qq",
    syncStatus: "idle",
    unreadCount: 1,
    lastSyncAt: "2026-12-03T14:44:05+08:00",
    lastError: null,
  },
];

export const DEFAULT_MOCK_CATEGORIES: CategorySummary[] = [
  {
    id: "verification",
    name: "验证码与安全告警",
    defaultUrgency: "instant",
    unreadCount: 2,
    totalCount: 46,
    colorToken: "rose",
  },
  {
    id: "work",
    name: "核心工作往来",
    defaultUrgency: "digest",
    unreadCount: 2,
    totalCount: 194,
    colorToken: "sky",
  },
  {
    id: "collab",
    name: "代码与协作动态",
    defaultUrgency: "digest",
    unreadCount: 1,
    totalCount: 512,
    colorToken: "indigo",
  },
  {
    id: "finance",
    name: "账单与云资源",
    defaultUrgency: "digest",
    unreadCount: 2,
    totalCount: 128,
    colorToken: "amber",
  },
  {
    id: "newsletter",
    name: "订阅与技术周刊",
    defaultUrgency: "silent",
    unreadCount: 1,
    totalCount: 318,
    colorToken: "teal",
  },
  {
    id: "promo",
    name: "营销推广",
    defaultUrgency: "silent",
    unreadCount: 1,
    totalCount: 842,
    colorToken: "slate",
  },
];

export const DEFAULT_MOCK_APPROVALS: ApprovalProposalSummary[] = [
  {
    id: "prop-cleanup-promo-90d",
    kind: "expungeMessages",
    title: "永久清理 90 天前已读营销邮件（已自动排除星标与白名单）",
    affectedCount: 148,
    source: "mcpClient",
    createdAt: "2026-12-03T13:15:00+08:00",
    scheduledWindow: "今日 18:30 合并审阅窗",
  },
  {
    id: "prop-distill-weekly-demote",
    kind: "highRiskRuleChange",
    title: "周蒸馏提案：降权高纠错 L0 规则（noreply@aliyun.com 区分告警与促销）",
    affectedCount: 12,
    source: "daemonDistill",
    createdAt: "2026-12-03T04:00:00+08:00",
    scheduledWindow: "今日 18:30 合并审阅窗",
  },
  {
    id: "prop-unsub-dormant",
    kind: "highRiskUnsubscribe",
    title: "月度静默与退订建议：连续 30 天未打开的 4 个促销订阅源",
    affectedCount: 39,
    source: "bulkCleanup",
    createdAt: "2026-12-01T04:30:00+08:00",
    scheduledWindow: null,
  },
];

export const DEFAULT_MOCK_AI_ROUTING: AiRoutingStatus = {
  decisionProvider: "Laya Local (MLX · 18ms)",
  generativeProvider: "OpenAI Direct · gpt-4.1-mini",
  l0HitRate30d: 0.742,
  aiCalls30d: 418,
};

export const DEFAULT_MOCK_CREDENTIALS: CredentialSummary[] = [
  {
    id: "mail.gmail.primary",
    label: "个人主邮箱 OAuth 令牌",
    kind: "mailOauthToken",
    accountOrProvider: "alex.chen@gmail.com",
    updatedAt: "2026-12-03T10:15:00+08:00",
    configured: true,
  },
  {
    id: "mail.netease163.billing",
    label: "网易 163 IMAP 授权码",
    kind: "mailPassword",
    accountOrProvider: "alex_ops@163.com",
    updatedAt: "2026-12-02T19:40:00+08:00",
    configured: true,
  },
  {
    id: "ai.openai.generative",
    label: "OpenAI 直连 API Key",
    kind: "aiApiKey",
    accountOrProvider: "OpenAI · gpt-4.1-mini",
    updatedAt: "2026-12-01T08:30:00+08:00",
    configured: true,
  },
];

function minutesAgoIso(minutes: number): string {
  return new Date(Date.now() - minutes * 60_000).toISOString();
}

export function createDefaultMockMessages(): MessageDetail[] {
  return [
    {
      id: "msg-otp-aliyun-01",
      accountId: "acc-163-billing",
      threadId: "thr-otp-aliyun-01",
      fromName: "阿里云安全中心",
      fromEmail: "security@notice.aliyun.com",
      toEmails: ["alex_ops@163.com"],
      ccEmails: [],
      subject: "登录校验验证码 849216（5 分钟内有效）",
      categoryId: "verification",
      urgency: "instant",
      isRead: false,
      isStarred: false,
      receivedAt: minutesAgoIso(5),
      bodyText: [
        "您好，检测到您正在对账号 alex_ops@163.com 执行控制台敏感登录验证。",
        "",
        "本次一次性安全验证码：849216（5 分钟内有效）。请勿向任何第三方泄露此验证码。",
        "",
        "风铃已将该邮件识别为 Instant 秒达告警，并默认阻断外链追踪像素。",
      ].join("\n"),
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-otp-aliyun-01?theme=auto",
      hasRemoteImages: true,
      remoteImageCount: 2,
      attachments: [],
    },
    {
      id: "msg-collab-github-02",
      accountId: "acc-feishu-work",
      threadId: "thr-collab-github-02",
      fromName: "GitHub Notifications",
      fromEmail: "notifications@github.com",
      toEmails: ["alex@tuulik.dev"],
      ccEmails: ["reviewers@tuulik.dev"],
      subject: "[Tuulik] PR #48: Implement IMAP sync engine & SQLite FTS5 search",
      categoryId: "collab",
      urgency: "digest",
      isRead: false,
      isStarred: true,
      receivedAt: minutesAgoIso(28),
      bodyText: [
        "rust-engineer requested your review on PR #48 (+842 -36).",
        "",
        "Summary:",
        "- Added RFC 2971 IMAP ID negotiation for NetEase 163/126 mailboxes",
        "- Implemented SQLite FTS5 trigram full-text indexing for Chinese and English queries",
        "- Added sanitized HTML stream endpoint on tuulik-mail:// custom protocol",
      ].join("\n"),
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-collab-github-02?theme=auto",
      hasRemoteImages: true,
      remoteImageCount: 4,
      attachments: [
        {
          id: "att-pr48-bench",
          filename: "fts5-benchmark-report.pdf",
          mimeType: "application/pdf",
          sizeBytes: 348_160,
        },
      ],
    },
    {
      id: "msg-work-contract-03",
      accountId: "acc-feishu-work",
      threadId: "thr-work-contract-03",
      fromName: "林致远",
      fromEmail: "zhiyuan.lin@tuulik.dev",
      toEmails: ["alex@tuulik.dev", "design@tuulik.dev"],
      ccEmails: ["pm@tuulik.dev"],
      subject: "Re: Phase 2 前后端契约锁定与网易 163 联调清单",
      categoryId: "work",
      urgency: "digest",
      isRead: false,
      isStarred: true,
      receivedAt: minutesAgoIso(75),
      bodyText: [
        "Hi Alex，",
        "",
        "我们已完成 Phase 2 全部 7 个 IPC 命令契约对齐（detect_mail_provider、create_account、trigger_account_sync、list_messages、search_messages、get_message_detail、mark_message_read）。",
        "",
        "请重点核对网易 163 授权码向导提示与 iframe sandbox 远程图片单封隔离开关，联调环境今晚 20:00 就绪。",
      ].join("\n"),
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-work-contract-03",
      hasRemoteImages: false,
      remoteImageCount: 0,
      attachments: [
        {
          id: "att-contract-spec",
          filename: "phase2-ipc-contract-v2.json",
          mimeType: "application/json",
          sizeBytes: 14_820,
        },
        {
          id: "att-163-checklist",
          filename: "netease-rfc2971-checklist.md",
          mimeType: "text/markdown",
          sizeBytes: 4_390,
        },
      ],
    },
    {
      id: "msg-finance-cloudflare-04",
      accountId: "acc-gmail-personal",
      threadId: "thr-finance-cloudflare-04",
      fromName: "Cloudflare Billing",
      fromEmail: "billing@cloudflare.com",
      toEmails: ["alex.chen@gmail.com"],
      ccEmails: [],
      subject: "Monthly invoice #CF-2026-1203 is ready ($24.00)",
      categoryId: "finance",
      urgency: "digest",
      isRead: false,
      isStarred: false,
      receivedAt: minutesAgoIso(190),
      bodyText: [
        "Your monthly Cloudflare invoice #CF-2026-1203 totaling $24.00 has been finalized.",
        "",
        "Payment method ending in 4242 will be charged automatically within 24 hours.",
        "Remote billing logos and tracking pixels are blocked by default in Tuulik sandbox.",
      ].join("\n"),
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-finance-cloudflare-04?locale=en",
      hasRemoteImages: true,
      remoteImageCount: 3,
      attachments: [
        {
          id: "att-cf-invoice",
          filename: "CF-2026-1203.pdf",
          mimeType: "application/pdf",
          sizeBytes: 126_400,
        },
      ],
    },
    {
      id: "msg-newsletter-rust-05",
      accountId: "acc-gmail-personal",
      threadId: "thr-newsletter-rust-05",
      fromName: "This Week in Rust",
      fromEmail: "digest@this-week-in-rust.org",
      toEmails: ["alex.chen@gmail.com"],
      ccEmails: [],
      subject: "This Week in Rust #681 — Async traits, SQLite FTS5 & Tauri v2",
      categoryId: "newsletter",
      urgency: "silent",
      isRead: false,
      isStarred: false,
      receivedAt: minutesAgoIso(340),
      bodyText: [
        "Welcome to issue #681 of This Week in Rust.",
        "",
        "Highlights include Rust 2024 diagnostics, zero-copy MIME decoding benchmarks, and lightweight desktop daemon architectures built with Tauri v2.",
      ].join("\n"),
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-newsletter-rust-05",
      hasRemoteImages: true,
      remoteImageCount: 5,
      attachments: [],
    },
    {
      id: "msg-verification-qq-06",
      accountId: "acc-qq-archive",
      threadId: "thr-verification-qq-06",
      fromName: "腾讯安全中心",
      fromEmail: "security@qq.com",
      toEmails: ["284910382@qq.com"],
      ccEmails: [],
      subject: "QQ 邮箱已成功开启 IMAP/SMTP 客户端授权服务",
      categoryId: "verification",
      urgency: "instant",
      isRead: false,
      isStarred: false,
      receivedAt: minutesAgoIso(460),
      bodyText: [
        "您的 QQ 邮箱（284910382@qq.com）刚刚生成了新的 16 位 IMAP 客户端授权码。",
        "",
        "如非本人操作，请立即前往 QQ 邮箱安全设置注销授权码并修改独立密码。",
      ].join("\n"),
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-verification-qq-06",
      hasRemoteImages: false,
      remoteImageCount: 0,
      attachments: [],
    },
    {
      id: "msg-promo-cloud-07",
      accountId: "acc-qq-archive",
      threadId: "thr-promo-cloud-07",
      fromName: "某云厂商年度大促",
      fromEmail: "promo@campaign.example.cn",
      toEmails: ["284910382@qq.com"],
      ccEmails: [],
      subject: "双十二云主机限时 1.5 折，新老同享续费礼包",
      categoryId: "promo",
      urgency: "silent",
      isRead: true,
      isStarred: false,
      receivedAt: minutesAgoIso(1_480),
      bodyText: [
        "精选轻量应用服务器低至 38 元/年，包含 7 处外链追踪像素已被默认阻断。",
        "",
        "该发件人已被归类至营销推广，静默入箱不触发系统通知。",
      ].join("\n"),
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-promo-cloud-07",
      hasRemoteImages: true,
      remoteImageCount: 7,
      attachments: [],
    },
    {
      id: "msg-work-design-08",
      accountId: "acc-feishu-work",
      threadId: "thr-work-design-08",
      fromName: "陈思羽",
      fromEmail: "siyu.chen@tuulik.dev",
      toEmails: ["alex@tuulik.dev"],
      ccEmails: ["zhiyuan.lin@tuulik.dev"],
      subject: "风铃桌面端深浅色 Token 与无障碍焦环走查意见",
      categoryId: "work",
      urgency: "digest",
      isRead: false,
      isStarred: false,
      receivedAt: minutesAgoIso(1_620),
      bodyText: [
        "Alex 你好，",
        "",
        "附件是最新一轮 WCAG 2.1 AA 对比度与键盘导航走查记录，三栏列表和阅读器头部的按钮焦环已确认符合标准。",
      ].join("\n"),
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-work-design-08",
      hasRemoteImages: false,
      remoteImageCount: 0,
      attachments: [
        {
          id: "att-a11y-audit",
          filename: "wcag-aa-checklist.csv",
          mimeType: "text/csv",
          sizeBytes: 9_216,
        },
      ],
    },
    {
      id: "msg-collab-linear-09",
      accountId: "acc-feishu-work",
      threadId: "thr-collab-linear-09",
      fromName: "Linear",
      fromEmail: "notifications@linear.app",
      toEmails: ["alex@tuulik.dev"],
      ccEmails: [],
      subject: "JSO-382 assigned to you: Phase 2 Unified Inbox & Sandboxed Reader",
      categoryId: "collab",
      urgency: "digest",
      isRead: true,
      isStarred: false,
      receivedAt: minutesAgoIso(2_100),
      bodyText: [
        "Issue JSO-382 has been moved to In Progress.",
        "",
        "Deliverables: unified inbox list, Cmd+K FTS5 search, sandboxed iframe reader with per-message remote image toggle, and account onboarding wizard.",
      ].join("\n"),
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-collab-linear-09",
      hasRemoteImages: true,
      remoteImageCount: 1,
      attachments: [],
    },
    {
      id: "msg-finance-aws-10",
      accountId: "acc-163-billing",
      threadId: "thr-finance-aws-10",
      fromName: "阿里云账单助手",
      fromEmail: "billing@notice.aliyun.com",
      toEmails: ["alex_ops@163.com"],
      ccEmails: [],
      subject: "2026 年 11 月云资源月度账单已出账（¥218.50）",
      categoryId: "finance",
      urgency: "digest",
      isRead: false,
      isStarred: false,
      receivedAt: minutesAgoIso(2_900),
      bodyText: [
        "尊敬的用户，您的 2026 年 11 月阿里云消费账单已生成，应付总额 ¥218.50。",
        "",
        "明细包含 OSS 对象存储与弹性计算实例，可在附件 PDF 中查看完整费用拆分。",
      ].join("\n"),
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-finance-aws-10",
      hasRemoteImages: true,
      remoteImageCount: 2,
      attachments: [
        {
          id: "att-aliyun-nov",
          filename: "aliyun-2026-11-statement.pdf",
          mimeType: "application/pdf",
          sizeBytes: 204_800,
        },
      ],
    },
    {
      id: "msg-newsletter-tanstack-11",
      accountId: "acc-gmail-personal",
      threadId: "thr-newsletter-tanstack-11",
      fromName: "TanStack Digest",
      fromEmail: "news@tanstack.com",
      toEmails: ["alex.chen@gmail.com"],
      ccEmails: [],
      subject: "TanStack Query v5 & Router SPA Performance Patterns",
      categoryId: "newsletter",
      urgency: "silent",
      isRead: true,
      isStarred: true,
      receivedAt: minutesAgoIso(4_320),
      bodyText: [
        "Learn how to structure infinite queries, optimistic mutations, and strict CSP SPA bundles with TanStack Start.",
      ].join("\n"),
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-newsletter-tanstack-11",
      hasRemoteImages: true,
      remoteImageCount: 3,
      attachments: [],
    },
    {
      id: "msg-promo-saas-12",
      accountId: "acc-gmail-personal",
      threadId: "thr-promo-saas-12",
      fromName: "DevTools Weekly Deals",
      fromEmail: "offers@devtools.example.com",
      toEmails: ["alex.chen@gmail.com"],
      ccEmails: [],
      subject: "Year-End Developer Bundle: 40% off productivity tools",
      categoryId: "promo",
      urgency: "silent",
      isRead: false,
      isStarred: false,
      receivedAt: minutesAgoIso(5_760),
      bodyText: [
        "Save 40% on our annual developer bundle before December 31. Tracking beacons have been stripped by Tuulik.",
      ].join("\n"),
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-promo-saas-12",
      hasRemoteImages: true,
      remoteImageCount: 6,
      attachments: [],
    },
    {
      id: "msg-work-retro-13",
      accountId: "acc-feishu-work",
      threadId: "thr-work-retro-13",
      fromName: "周明远",
      fromEmail: "mingyuan.zhou@tuulik.dev",
      toEmails: ["alex@tuulik.dev"],
      ccEmails: [],
      subject: "Phase 1 复盘纪要：Rust 单根凭据库与零内联脚本 CSP 落地",
      categoryId: "work",
      urgency: "digest",
      isRead: true,
      isStarred: false,
      receivedAt: minutesAgoIso(7_200),
      bodyText: [
        "Phase 1 复盘要点已归档：LazyCredentialStore 单根密钥延迟初始化与前端零内联脚本构建全部通过审核。",
      ].join("\n"),
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-work-retro-13",
      hasRemoteImages: false,
      remoteImageCount: 0,
      attachments: [],
    },
    {
      id: "msg-collab-security-14",
      accountId: "acc-163-billing",
      threadId: "thr-collab-security-14",
      fromName: "Dependabot Alerts",
      fromEmail: "alerts@github.com",
      toEmails: ["alex_ops@163.com"],
      ccEmails: [],
      subject: "Security advisory summary: zero critical vulnerabilities in workspace",
      categoryId: "collab",
      urgency: "digest",
      isRead: true,
      isStarred: false,
      receivedAt: minutesAgoIso(8_640),
      bodyText: [
        "Weekly dependency scan completed for Tuulik workspace. All Rust crates and pnpm packages passed supply-chain checks.",
      ].join("\n"),
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-collab-security-14",
      hasRemoteImages: false,
      remoteImageCount: 0,
      attachments: [],
    },
  ];
}

export function detectMockMailProvider(email: string): ProviderDetection {
  const normalized = email.trim().toLowerCase();
  const atIndex = normalized.lastIndexOf("@");
  const domain = atIndex >= 0 ? normalized.slice(atIndex + 1).trim() : "";

  if (domain === "163.com" || domain === "126.com" || domain === "yeah.net") {
    const providerId =
      domain === "163.com"
        ? "netease_163"
        : domain === "126.com"
          ? "netease_126"
          : "netease_yeah";
    const label =
      domain === "163.com"
        ? "网易 163 邮箱"
        : domain === "126.com"
          ? "网易 126 邮箱"
          : "网易 Yeah 邮箱";
    return {
      providerId,
      displayName: label,
      region: "china",
      imapHost: `imap.${domain}`,
      imapPort: 993,
      smtpHost: `smtp.${domain}`,
      smtpPort: 465,
      recommendedAuth: "appPassword",
      requiresRfc2971Id: true,
      maxConcurrentConnections: 2,
      setupHint:
        "已自动启用 RFC 2971 IMAP ID 兼容；请前往网易邮箱网页端「设置 → POP3/SMTP/IMAP」开启 IMAP 服务，并填写 16 位客户端授权码（非登录密码）。",
    };
  }

  if (domain === "qq.com" || domain === "foxmail.com") {
    return {
      providerId: "qq",
      displayName: domain === "foxmail.com" ? "QQ 邮箱 (Foxmail)" : "QQ 邮箱",
      region: "china",
      imapHost: "imap.qq.com",
      imapPort: 993,
      smtpHost: "smtp.qq.com",
      smtpPort: 465,
      recommendedAuth: "appPassword",
      requiresRfc2971Id: false,
      maxConcurrentConnections: 2,
      setupHint:
        "请前往 QQ 邮箱「设置 → 账户 → POP3/IMAP/SMTP」开启 IMAP/SMTP 服务，并填写生成的 16 位客户端授权码。",
    };
  }

  if (domain === "gmail.com" || domain === "googlemail.com") {
    return {
      providerId: "gmail",
      displayName: "Gmail",
      region: "overseas",
      imapHost: "imap.gmail.com",
      imapPort: 993,
      smtpHost: "smtp.gmail.com",
      smtpPort: 465,
      recommendedAuth: "oauth2Pkce",
      requiresRfc2971Id: false,
      maxConcurrentConnections: 4,
      setupHint:
        "支持 Google OAuth2 (PKCE) 现代授权，或在 Google 账号开启两步验证后生成 16 位应用专用密码连接。",
    };
  }

  if (domain === "outlook.com" || domain === "hotmail.com" || domain === "live.com") {
    return {
      providerId: "outlook",
      displayName: "Outlook / Microsoft 365",
      region: "overseas",
      imapHost: "outlook.office365.com",
      imapPort: 993,
      smtpHost: "smtp.office365.com",
      smtpPort: 587,
      recommendedAuth: "oauth2Pkce",
      requiresRfc2971Id: false,
      maxConcurrentConnections: 4,
      setupHint:
        "支持 Microsoft OAuth2 (PKCE) 安全授权或应用密码连接；已预置 Office365 IMAP/STARTTLS 端口。",
    };
  }

  return {
    providerId: "custom",
    displayName: domain ? `自定义邮局 (${domain})` : "自定义邮局",
    region: "custom",
    imapHost: domain ? `imap.${domain}` : "",
    imapPort: 993,
    smtpHost: domain ? `smtp.${domain}` : "",
    smtpPort: 465,
    recommendedAuth: "basicTls",
    requiresRfc2971Id: false,
    maxConcurrentConnections: 3,
    setupHint:
      "未匹配到预置邮局模板，已切换为自定义 TLS 配置。请展开高级设置核对 IMAP/SMTP 主机地址与端口。",
  };
}

function toMessageSummary(detail: MessageDetail): MessageSummary {
  const firstParagraph =
    detail.bodyText
      .split(/\r?\n/)
      .map((line) => line.trim())
      .find((line) => line.length > 0) ?? "";
  return {
    id: detail.id,
    accountId: detail.accountId,
    threadId: detail.threadId,
    fromName: detail.fromName,
    fromEmail: detail.fromEmail,
    subject: detail.subject,
    snippet: firstParagraph,
    categoryId: detail.categoryId,
    urgency: detail.urgency,
    isRead: detail.isRead,
    isStarred: detail.isStarred,
    hasAttachments: detail.attachments.length > 0,
    receivedAt: detail.receivedAt,
  };
}

function toSearchHit(detail: MessageDetail): MessageSearchHit {
  const summary = toMessageSummary(detail);
  return {
    id: summary.id,
    accountId: summary.accountId,
    threadId: summary.threadId,
    fromName: summary.fromName,
    fromEmail: summary.fromEmail,
    subject: summary.subject,
    snippet: summary.snippet,
    categoryId: summary.categoryId,
    urgency: summary.urgency,
    isRead: summary.isRead,
    receivedAt: summary.receivedAt,
  };
}

function cloneMessageDetail(detail: MessageDetail): MessageDetail {
  return {
    ...detail,
    toEmails: [...detail.toEmails],
    ccEmails: [...detail.ccEmails],
    attachments: detail.attachments.map((att) => ({ ...att })),
  };
}

function wait(ms: number): Promise<void> {
  if (ms <= 0) {
    return Promise.resolve();
  }
  return new Promise((resolve) => {
    setTimeout(resolve, ms);
  });
}

export class BrowserMockTransport implements TuulikTransport {
  readonly mode = "browser-mock" as const;
  private readonly delayMs: number;
  private daemonStatus: DaemonStatus;
  private accounts: AccountSummary[];
  private categories: CategorySummary[];
  private readonly pendingApprovals: ApprovalProposalSummary[];
  private readonly aiRoutingStatus: AiRoutingStatus;
  private credentials: CredentialSummary[];
  private messages: MessageDetail[];
  private readonly syncErrors: AccountSyncError[];
  private readonly failMethods: Partial<Record<string, Error | string>>;

  constructor(options: BrowserMockTransportOptions = {}) {
    this.delayMs = options.delayMs ?? 0;
    this.daemonStatus = { ...(options.daemonStatus ?? DEFAULT_MOCK_DAEMON_STATUS) };
    this.accounts = (options.accounts ?? DEFAULT_MOCK_ACCOUNTS).map((item) => ({ ...item }));
    this.categories = (options.categories ?? DEFAULT_MOCK_CATEGORIES).map((item) => ({
      ...item,
    }));
    this.pendingApprovals = (options.pendingApprovals ?? DEFAULT_MOCK_APPROVALS).map((item) => ({
      ...item,
    }));
    this.aiRoutingStatus = { ...(options.aiRoutingStatus ?? DEFAULT_MOCK_AI_ROUTING) };
    this.credentials = (options.credentials ?? DEFAULT_MOCK_CREDENTIALS).map((item) => ({
      ...item,
    }));
    this.messages = (options.messages ?? createDefaultMockMessages()).map(cloneMessageDetail);
    this.syncErrors = (options.syncErrors ?? []).map((item) => ({ ...item }));
    this.failMethods = { ...(options.failMethods ?? {}) };
  }

  private maybeThrow(method: keyof TuulikTransport): void {
    const failure = this.failMethods[method];
    if (failure !== undefined) {
      throw failure instanceof Error ? failure : new Error(failure);
    }
  }

  private recalculateUnreadCounts(): void {
    const unreadByAccount = new Map<string, number>();
    const unreadByCategory = new Map<string, number>();
    for (const message of this.messages) {
      if (!message.isRead) {
        unreadByAccount.set(
          message.accountId,
          (unreadByAccount.get(message.accountId) ?? 0) + 1,
        );
        unreadByCategory.set(
          message.categoryId,
          (unreadByCategory.get(message.categoryId) ?? 0) + 1,
        );
      }
    }

    this.accounts = this.accounts.map((account) => ({
      ...account,
      unreadCount: unreadByAccount.get(account.id) ?? 0,
    }));
    this.categories = this.categories.map((category) => ({
      ...category,
      unreadCount: unreadByCategory.get(category.id) ?? 0,
    }));
  }

  async getDaemonStatus(): Promise<DaemonStatus> {
    await wait(this.delayMs);
    this.maybeThrow("getDaemonStatus");
    return {
      ...this.daemonStatus,
      activeAccounts: this.accounts.length,
    };
  }

  async listAccounts(): Promise<AccountSummary[]> {
    await wait(this.delayMs);
    this.maybeThrow("listAccounts");
    return this.accounts.map((account) => ({ ...account }));
  }

  async listCategories(): Promise<CategorySummary[]> {
    await wait(this.delayMs);
    this.maybeThrow("listCategories");
    return this.categories.map((category) => ({ ...category }));
  }

  async listPendingApprovals(): Promise<ApprovalProposalSummary[]> {
    await wait(this.delayMs);
    this.maybeThrow("listPendingApprovals");
    return this.pendingApprovals.map((proposal) => ({ ...proposal }));
  }

  async getAiRoutingStatus(): Promise<AiRoutingStatus> {
    await wait(this.delayMs);
    this.maybeThrow("getAiRoutingStatus");
    return { ...this.aiRoutingStatus };
  }

  async listCredentials(): Promise<CredentialSummary[]> {
    await wait(this.delayMs);
    this.maybeThrow("listCredentials");
    return this.credentials.map((credential) => ({ ...credential }));
  }

  async saveCredential(input: SaveCredentialInput): Promise<CredentialSummary> {
    await wait(this.delayMs);
    this.maybeThrow("saveCredential");
    const id = input.id.trim();
    const label = input.label.trim();
    const accountOrProvider = input.accountOrProvider.trim();
    // Validate secret presence without retaining, persisting, or returning plaintext.
    if (!id || !label || !accountOrProvider || input.secret.trim().length === 0) {
      throw new Error("凭据字段不能为空，请检查后重试");
    }

    const summary: CredentialSummary = {
      id,
      label,
      kind: input.kind,
      accountOrProvider,
      updatedAt: new Date().toISOString(),
      configured: true,
    };

    const existingIndex = this.credentials.findIndex((item) => item.id === id);
    if (existingIndex >= 0) {
      this.credentials[existingIndex] = summary;
    } else {
      this.credentials = [summary, ...this.credentials];
    }

    return { ...summary };
  }

  async deleteCredential(input: DeleteCredentialInput): Promise<DeleteCredentialResult> {
    await wait(this.delayMs);
    this.maybeThrow("deleteCredential");
    const targetId = input.id.trim();
    const prevLength = this.credentials.length;
    this.credentials = this.credentials.filter((item) => item.id !== targetId);
    return { deleted: this.credentials.length < prevLength };
  }

  async detectMailProvider(input: DetectMailProviderInput): Promise<ProviderDetection> {
    await wait(this.delayMs);
    this.maybeThrow("detectMailProvider");
    return detectMockMailProvider(input.email);
  }

  async createAccount(input: CreateAccountInput): Promise<AccountSummary> {
    await wait(this.delayMs);
    this.maybeThrow("createAccount");

    const email = input.email.trim().toLowerCase();
    const displayName = input.displayName.trim();
    if (!email || !email.includes("@")) {
      throw new Error("请输入有效的邮箱地址");
    }
    if (!displayName) {
      throw new Error("请输入账号显示名称");
    }
    // Validate secret presence without retaining, logging, or returning plaintext.
    if (input.secret.trim().length === 0) {
      throw new Error("请输入授权码、密码或访问令牌");
    }

    const duplicate = this.accounts.some(
      (account) => account.email.toLowerCase() === email,
    );
    if (duplicate) {
      throw new Error(`邮箱账号 ${email} 已存在，请勿重复添加`);
    }

    const detected = detectMockMailProvider(email);
    const providerId = input.providerId?.trim() || detected.providerId;
    const sanitizedSlug = email
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-+|-+$/g, "")
      .slice(0, 28);
    const id = `acc-${sanitizedSlug}-${this.accounts.length + 1}`;

    const created: AccountSummary = {
      id,
      email,
      displayName,
      providerId,
      syncStatus: "idle",
      unreadCount: 0,
      lastSyncAt: null,
      lastError: null,
    };

    this.accounts = [...this.accounts, created];
    this.daemonStatus = {
      ...this.daemonStatus,
      activeAccounts: this.accounts.length,
    };

    return { ...created };
  }

  async triggerAccountSync(
    input: TriggerAccountSyncInput = {},
  ): Promise<TriggerAccountSyncResult> {
    await wait(this.delayMs);
    this.maybeThrow("triggerAccountSync");

    const targetAccountId = input.accountId?.trim();
    const targetAccounts = targetAccountId
      ? this.accounts.filter((account) => account.id === targetAccountId)
      : this.accounts;

    const nowIso = new Date().toISOString();
    let fetchedMessages = 0;

    for (const account of targetAccounts) {
      const hasAnyMessages = this.messages.some((msg) => msg.accountId === account.id);
      if (!hasAnyMessages) {
        const welcomeId = `msg-welcome-${account.id}`;
        const detected = detectMockMailProvider(account.email);
        this.messages = [
          {
            id: welcomeId,
            accountId: account.id,
            threadId: `thr-${welcomeId}`,
            fromName: `${detected.displayName} 同步助手`,
            fromEmail: `sync@${detected.providerId}.tuulik.local`,
            toEmails: [account.email],
            ccEmails: [],
            subject: `欢迎接入 ${account.displayName}（${detected.displayName} 首次同步完成）`,
            categoryId: "work",
            urgency: "digest",
            isRead: false,
            isStarred: false,
            receivedAt: nowIso,
            bodyText: [
              `您的邮箱账号 ${account.email} 已完成首次 IMAP 同步连接。`,
              detected.requiresRfc2971Id
                ? "已启用 RFC 2971 IMAP ID 兼容握手，确保网易邮局稳定收信。"
                : "所有后续邮件将由 tuulik-daemon 在后台静默同步并写入本地 FTS5 索引。",
            ].join("\n\n"),
            sanitizedHtmlUrl: `tuulik-mail://localhost/messages/${welcomeId}`,
            hasRemoteImages: false,
            remoteImageCount: 0,
            attachments: [],
          },
          ...this.messages,
        ];
        fetchedMessages += 1;
      }
    }

    const syncedIdSet = new Set(targetAccounts.map((acc) => acc.id));
    this.accounts = this.accounts.map((account) =>
      syncedIdSet.has(account.id)
        ? { ...account, syncStatus: "idle", lastSyncAt: nowIso, lastError: null }
        : account,
    );

    if (fetchedMessages > 0) {
      this.recalculateUnreadCounts();
    }

    const errors = targetAccountId
      ? this.syncErrors.filter((err) => err.accountId === targetAccountId)
      : this.syncErrors.map((err) => ({ ...err }));

    return {
      syncedAccounts: targetAccounts.length,
      fetchedMessages,
      errors,
    };
  }

  async listMessages(input: ListMessagesInput = {}): Promise<ListMessagesResult> {
    await wait(this.delayMs);
    this.maybeThrow("listMessages");

    const filtered = this.messages.filter((message) => {
      if (input.accountId && message.accountId !== input.accountId) {
        return false;
      }
      if (input.categoryId && message.categoryId !== input.categoryId) {
        return false;
      }
      if (input.unreadOnly && message.isRead) {
        return false;
      }
      return true;
    });

    const offset = Math.max(0, input.offset ?? 0);
    const limit = Math.max(1, input.limit ?? 10);
    const slice = filtered.slice(offset, offset + limit);

    return {
      items: slice.map(toMessageSummary),
      total: filtered.length,
      hasMore: offset + slice.length < filtered.length,
    };
  }

  async searchMessages(input: SearchMessagesInput): Promise<MessageSearchHit[]> {
    await wait(this.delayMs);
    this.maybeThrow("searchMessages");

    const rawQuery = input.query.trim().toLowerCase();
    if (!rawQuery) {
      return [];
    }
    const tokens = rawQuery.split(/\s+/).filter(Boolean);
    const limit = Math.max(1, input.limit ?? 20);

    const matched = this.messages.filter((message) => {
      if (input.accountId && message.accountId !== input.accountId) {
        return false;
      }
      if (input.categoryId && message.categoryId !== input.categoryId) {
        return false;
      }
      const haystack = [
        message.fromName,
        message.fromEmail,
        message.subject,
        message.bodyText,
      ]
        .join(" ")
        .toLowerCase();
      return tokens.every((token) => haystack.includes(token));
    });

    return matched.slice(0, limit).map(toSearchHit);
  }

  async getMessageDetail(input: GetMessageDetailInput): Promise<MessageDetail> {
    await wait(this.delayMs);
    this.maybeThrow("getMessageDetail");

    const found = this.messages.find((message) => message.id === input.messageId);
    if (!found) {
      throw new Error(`未找到邮件详情（ID: ${input.messageId}）`);
    }
    return cloneMessageDetail(found);
  }

  async markMessageRead(input: MarkMessageReadInput): Promise<MarkMessageReadResult> {
    await wait(this.delayMs);
    this.maybeThrow("markMessageRead");

    const targetIndex = this.messages.findIndex(
      (message) => message.id === input.messageId,
    );
    if (targetIndex < 0) {
      return { updated: false };
    }

    const current = this.messages[targetIndex];
    if (!current) {
      return { updated: false };
    }

    if (current.isRead !== input.isRead) {
      this.messages[targetIndex] = {
        ...current,
        isRead: input.isRead,
      };
      this.recalculateUnreadCounts();
    }

    return { updated: true };
  }
}
