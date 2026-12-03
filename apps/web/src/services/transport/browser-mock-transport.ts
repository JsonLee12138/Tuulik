import type {
  AccountSummary,
  AiRoutingStatus,
  ApprovalProposalSummary,
  CategorySummary,
  CredentialSummary,
  DaemonStatus,
  DeleteCredentialInput,
  DeleteCredentialResult,
  SaveCredentialInput,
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
}

export const DEFAULT_MOCK_DAEMON_STATUS: DaemonStatus = {
  connected: true,
  daemonVersion: "0.1.0-phase1",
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
    unreadCount: 14,
    lastSyncAt: "2026-12-03T14:48:00+08:00",
    lastError: null,
  },
  {
    id: "acc-feishu-work",
    email: "alex@tuulik.dev",
    displayName: "工程团队",
    providerId: "feishu",
    syncStatus: "syncing",
    unreadCount: 9,
    lastSyncAt: "2026-12-03T14:49:20+08:00",
    lastError: null,
  },
  {
    id: "acc-163-billing",
    email: "alex_ops@163.com",
    displayName: "云服务与账单",
    providerId: "netease_163",
    syncStatus: "idle",
    unreadCount: 5,
    lastSyncAt: "2026-12-03T14:46:12+08:00",
    lastError: null,
  },
  {
    id: "acc-qq-archive",
    email: "284910382@qq.com",
    displayName: "国内通知",
    providerId: "qq",
    syncStatus: "idle",
    unreadCount: 3,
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
    unreadCount: 8,
    totalCount: 194,
    colorToken: "sky",
  },
  {
    id: "collab",
    name: "代码与协作动态",
    defaultUrgency: "digest",
    unreadCount: 11,
    totalCount: 512,
    colorToken: "indigo",
  },
  {
    id: "finance",
    name: "账单与云资源",
    defaultUrgency: "digest",
    unreadCount: 4,
    totalCount: 128,
    colorToken: "amber",
  },
  {
    id: "newsletter",
    name: "订阅与技术周刊",
    defaultUrgency: "silent",
    unreadCount: 4,
    totalCount: 318,
    colorToken: "teal",
  },
  {
    id: "promo",
    name: "营销推广",
    defaultUrgency: "silent",
    unreadCount: 2,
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
  private readonly daemonStatus: DaemonStatus;
  private readonly accounts: AccountSummary[];
  private readonly categories: CategorySummary[];
  private readonly pendingApprovals: ApprovalProposalSummary[];
  private readonly aiRoutingStatus: AiRoutingStatus;
  private credentials: CredentialSummary[];

  constructor(options: BrowserMockTransportOptions = {}) {
    this.delayMs = options.delayMs ?? 0;
    this.daemonStatus = options.daemonStatus ?? DEFAULT_MOCK_DAEMON_STATUS;
    this.accounts = options.accounts ?? DEFAULT_MOCK_ACCOUNTS;
    this.categories = options.categories ?? DEFAULT_MOCK_CATEGORIES;
    this.pendingApprovals = options.pendingApprovals ?? DEFAULT_MOCK_APPROVALS;
    this.aiRoutingStatus = options.aiRoutingStatus ?? DEFAULT_MOCK_AI_ROUTING;
    this.credentials = (options.credentials ?? DEFAULT_MOCK_CREDENTIALS).map((item) => ({
      ...item,
    }));
  }

  async getDaemonStatus(): Promise<DaemonStatus> {
    await wait(this.delayMs);
    return { ...this.daemonStatus };
  }

  async listAccounts(): Promise<AccountSummary[]> {
    await wait(this.delayMs);
    return this.accounts.map((account) => ({ ...account }));
  }

  async listCategories(): Promise<CategorySummary[]> {
    await wait(this.delayMs);
    return this.categories.map((category) => ({ ...category }));
  }

  async listPendingApprovals(): Promise<ApprovalProposalSummary[]> {
    await wait(this.delayMs);
    return this.pendingApprovals.map((proposal) => ({ ...proposal }));
  }

  async getAiRoutingStatus(): Promise<AiRoutingStatus> {
    await wait(this.delayMs);
    return { ...this.aiRoutingStatus };
  }

  async listCredentials(): Promise<CredentialSummary[]> {
    await wait(this.delayMs);
    return this.credentials.map((credential) => ({ ...credential }));
  }

  async saveCredential(input: SaveCredentialInput): Promise<CredentialSummary> {
    await wait(this.delayMs);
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
    const targetId = input.id.trim();
    const prevLength = this.credentials.length;
    this.credentials = this.credentials.filter((item) => item.id !== targetId);
    return { deleted: this.credentials.length < prevLength };
  }
}
