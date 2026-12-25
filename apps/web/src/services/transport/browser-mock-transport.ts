import type {
  AccountSummary,
  AccountFolderCounts,
  AccountSyncError,
  AcpConfig,
  AiEngineConfig,
  AiProbeResult,
  AiRoutingStatus,
  AnalysisStats,
  AppUpdateApplyDto,
  AppUpdateCheckDto,
  ApprovalPolicy,
  ApprovalProposalSummary,
  ApprovalResolutionItem,
  ApprovalReviewWakePayload,
  AuditLogSummary,
  AuthenticateAcpInput,
  AuthenticateAcpResult,
  LaunchAiCliLoginInput,
  LaunchAiCliLoginResult,
  AutostartStatus,
  BatchMessageMutationError,
  BatchMessageMutationResult,
  BatchTriageScope,
  BatchTriageStatus,
  CancelBatchTriageResult,
  CancelLayaDownloadResult,
  CancelLocalLlmDownloadResult,
  CancelOAuthLoginInput,
  CancelOAuthLoginResult,
  CategorySummary,
  CheckForUpdatesInput,
  CleanupAction,
  CleanupExecutionError,
  CleanupExecutionResult,
  CleanupPlan,
  CleanupSenderBucket,
  CliInstallStatus,
  ComposeAttachment,
  ComposeDraft,
  CopyCredentialSecretInput,
  CopyCredentialSecretResult,
  CopyMessageOtpInput,
  CopyMessageOtpResult,
  CorrectionMemorySummary,
  CreateAccountInput,
  CreateCategoryInput,
  CredentialSummary,
  DaemonEventPayload,
  DaemonStatus,
  DeleteAccountInput,
  DeleteAccountResult,
  DeleteCategoryInput,
  DeleteCategoryResult,
  DeleteComposeDraftInput,
  DeleteComposeDraftResult,
  DeleteCredentialInput,
  DeleteCredentialResult,
  DeleteLayaModelResult,
  DeleteLocalLlmInput,
  DeleteLocalLlmResult,
  DeleteRuleInput,
  DeleteRuleResult,
  DetectLocalAiToolsResult,
  DetectMailProviderInput,
  DigestBatchMessageDto,
  DistillationRunSummary,
  DownloadAppUpdateResultDto,
  DownloadLayaModelInput,
  DownloadLayaModelResult,
  DownloadLocalLlmInput,
  DownloadLocalLlmResult,
  DownloadMessageAttachmentInput,
  DownloadMessageAttachmentResult,
  ExecuteCleanupInput,
  FailedReplyDraftDto,
  FolderCounts,
  FolderSyncState,
  GetAnalysisStatsInput,
  GetFolderCountsInput,
  GetMessageDetailInput,
  GetOutboundReplyInput,
  HardRuleSummary,
  LayaRuntimeStatus,
  ListAcpModelsInput,
  LocalLlmRuntimeStatus,
  LocalLlmTier,
  ListAiModelsInput,
  ListAiModelsResult,
  ListAuditLogsInput,
  ListAuditLogsResult,
  ListDigestBatchInput,
  ListDigestBatchResponseDto,
  ListDistillationRunsInput,
  ListDistillationRunsResult,
  ListFolderSyncStatesInput,
  ListFolderSyncStatesResult,
  ListMessagesInput,
  ListMessagesResult,
  McpIntegrationItem,
  McpIntegrationsList,
  MarkMessageReadInput,
  MarkMessageReadResult,
  MarkMessageTriageInput,
  MarkNotSpamInput,
  MessageBehaviorAction,
  MessageDetail,
  MessageFolderRole,
  MessageSearchHit,
  MessageSummary,
  NotificationNavigationEvent,
  NotificationPolicy,
  OpenOsNotificationSettingsResult,
  OsNotificationPermissionStatus,
  PendingUpdateWakeDto,
  PlanCleanupInput,
  ProbeAcpConnectionInput,
  ProbeAcpConnectionResult,
  ProbeAiSlotInput,
  ProviderDetection,
  ReauthorizeAccountInput,
  RecordMessageBehaviorInput,
  RecordMessageBehaviorResult,
  ReportSpamInput,
  ResetMessageCacheInput,
  ResetMessageCacheResult,
  ResolveApprovalBatchInput,
  ResolveApprovalBatchResult,
  RestoreMessagesInput,
  RollbackDistillationRunInput,
  RollbackDistillationRunResult,
  RuleListResponse,
  RunDistillationInput,
  SaveAcpConfigInput,
  SaveAiConfigInput,
  SaveApprovalPolicyInput,
  SaveComposeDraftInput,
  SaveCredentialInput,
  SaveNotificationPolicyInput,
  SaveUpdateSettingsInput,
  SearchMessagesInput,
  SendAcpTestEventInput,
  SendAcpTestEventResult,
  SendMailInput,
  SendMailResult,
  SendQuickReplyInput,
  SendQuickReplyResult,
  SetAutostartEnabledInput,
  SetMessageStarredInput,
  SetMessageStarredResult,
  StartOAuthLoginInput,
  StartOAuthLoginResult,
  TestAccountConnectionInput,
  TestAccountConnectionResult,
  TriageAllMessagesInput,
  TriageAllMessagesResult,
  TriageMarkResult,
  TriggerAccountSyncInput,
  TriggerAccountSyncResult,
  TuulikTransport,
  UndoAuditActionInput,
  UndoAuditActionResult,
  UnsubscribeSenderInput,
  UnsubscribeSenderResult,
  UpdateAccountInput,
  UpdateCategoryInput,
  UpdateSettingsDto,
  UpdateUserProfilePromptInput,
  UpdateUserProfilePromptResult,
  UserProfilePrompt,
} from "./types";
import { isNumber, isString } from "@/lib/utils";

export interface BrowserMockTransportOptions {
  delayMs?: number;
  daemonStatus?: DaemonStatus;
  accounts?: AccountSummary[];
  categories?: CategorySummary[];
  pendingApprovals?: ApprovalProposalSummary[];
  aiRoutingStatus?: AiRoutingStatus;
  credentials?: CredentialSummary[];
  messages?: MessageDetail[];
  trashedMessages?: MessageDetail[];
  archivedMessages?: MessageDetail[];
  spamMessages?: MessageDetail[];
  whitelistedSenders?: string[];
  syncErrors?: AccountSyncError[];
  aiConfig?: AiEngineConfig;
  acpConfig?: AcpConfig;
  hardRules?: HardRuleSummary[];
  correctionMemories?: CorrectionMemorySummary[];
  pendingNotificationTarget?: NotificationNavigationEvent | null;
  osNotificationPermissionStatus?: OsNotificationPermissionStatus;
  notificationPolicy?: NotificationPolicy;
  approvalPolicy?: ApprovalPolicy;
  auditLogs?: AuditLogSummary[];
  pendingApprovalReview?: ApprovalReviewWakePayload | null;
  digestBatches?: Record<string, DigestBatchMessageDto[]>;
  analysisStatsByWindow?: Partial<Record<number, AnalysisStats>>;
  distillationRuns?: DistillationRunSummary[];
  activeProfile?: UserProfilePrompt | null;
  unsubscribeResults?: Record<string, UnsubscribeSenderResult>;
  partialCleanupErrorIds?: string[];
  partialMutationErrorIds?: string[];
  approvalFailProposalIds?: string[];
  approvalOsAuthFailIds?: string[];
  autostartStatus?: AutostartStatus;
  cliInstallStatus?: CliInstallStatus;
  updateSettings?: UpdateSettingsDto;
  updateCheckOverride?: AppUpdateCheckDto | null;
  pendingUpdateWake?: PendingUpdateWakeDto | null;
  oauthClientIdRequiredProviders?: string[];
  oauthResultByProvider?: Record<string, StartOAuthLoginResult>;
  testConnectionResultOverride?: TestAccountConnectionResult;
  outboundReplies?: FailedReplyDraftDto[];
  folderSyncStates?: FolderSyncState[];
  folderSyncDelayMs?: number;
  folderSyncDeferred?: boolean;
  folderSyncFailures?: Partial<Record<string, string>>;
  folderSyncLazyMessages?: Partial<Record<string, MessageDetail[]>>;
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
    descriptionPrompt: "一次性登录验证码、安全告警与登录风控提醒",
    defaultUrgency: "instant",
    defaultMerge: false,
    isBuiltin: true,
    sortOrder: 0,
    unreadCount: 2,
    totalCount: 46,
    colorToken: "rose",
  },
  {
    id: "work",
    name: "核心工作往来",
    descriptionPrompt: "同事、客户、会议排期与正式项目协作邮件",
    defaultUrgency: "digest",
    defaultMerge: false,
    isBuiltin: true,
    sortOrder: 1,
    unreadCount: 2,
    totalCount: 194,
    colorToken: "sky",
  },
  {
    id: "collab",
    name: "代码与协作动态",
    descriptionPrompt: "GitHub / Linear / CI 构建与代码审阅通知",
    defaultUrgency: "digest",
    defaultMerge: true,
    isBuiltin: true,
    sortOrder: 2,
    unreadCount: 1,
    totalCount: 512,
    colorToken: "indigo",
  },
  {
    id: "finance",
    name: "账单与云资源",
    descriptionPrompt: "银行账单、电子发票、云资源账单与续费告警",
    defaultUrgency: "digest",
    defaultMerge: true,
    isBuiltin: true,
    sortOrder: 3,
    unreadCount: 2,
    totalCount: 128,
    colorToken: "amber",
  },
  {
    id: "newsletter",
    name: "订阅与技术周刊",
    descriptionPrompt: "技术期刊、博客更新与长文订阅内容",
    defaultUrgency: "silent",
    defaultMerge: true,
    isBuiltin: true,
    sortOrder: 4,
    unreadCount: 1,
    totalCount: 318,
    colorToken: "teal",
  },
  {
    id: "promo",
    name: "营销推广",
    descriptionPrompt: "促销活动、优惠券、产品推介与商业营销",
    defaultUrgency: "silent",
    defaultMerge: true,
    isBuiltin: true,
    sortOrder: 5,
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
    payloadPreview: {
      kind: "expunge_messages",
      action: "expunge",
      totalCount: 148,
      messageIds: ["msg-promo-1"],
      reason: "超过 90 天未处理的促销邮件",
      sampleMessages: [
        {
          id: "msg-promo-1",
          accountId: "acc-gmail",
          folderRole: "inbox",
          subject: "秋季特惠活动最后一天 · 全场 7 折",
          fromName: "Store Newsletter",
          fromEmail: "deals@store.example",
          receivedAt: "2026-09-01T08:00:00+08:00",
        },
      ],
    },
  },
  {
    id: "prop-distill-weekly-demote",
    kind: "highRiskRuleChange",
    title: "周蒸馏提案：降权高纠错 L0 规则（noreply@aliyun.com 区分告警与促销）",
    affectedCount: 12,
    source: "daemonDistill",
    createdAt: "2026-12-03T04:00:00+08:00",
    scheduledWindow: "今日 18:30 合并审阅窗",
    payloadPreview: {
      kind: "high_risk_rule_change",
      proposalType: "demote_l0",
      tier: "weekly",
      matchType: "sender",
      matchValue: "noreply@aliyun.com",
      targetCategoryId: "promo",
      targetCategoryName: "推广促销",
      targetCategoryColor: "rose",
      targetUrgency: "silent",
      ruleHitCount: 30,
      ruleCorrectionCount: 12,
      riskReasonCode: "demoteFailingRule",
      sampleTotalCount: 2,
      sampleMessages: [
        {
          id: "msg-aliyun-alert",
          accountId: "acc-work",
          folderRole: "inbox",
          subject: "【紧急】生产 ECS CPU 使用率超过 95%",
          fromName: "阿里云监控",
          fromEmail: "noreply@aliyun.com",
          receivedAt: "2026-12-02T22:10:00+08:00",
        },
      ],
    },
  },
  {
    id: "prop-unsub-dormant",
    kind: "highRiskUnsubscribe",
    title: "月度静默与退订建议：连续 30 天未打开的 4 个促销订阅源",
    affectedCount: 39,
    source: "bulkCleanup",
    createdAt: "2026-12-01T04:30:00+08:00",
    scheduledWindow: null,
    payloadPreview: {
      kind: "high_risk_unsubscribe",
      proposalType: "suggest_unsub",
      tier: "monthly",
      fromEmail: "digest@weekly.example",
      targetCategoryId: "newsletter",
      targetCategoryName: "订阅资讯",
      targetCategoryColor: "slate",
      sampleTotalCount: 39,
      sampleMessages: [
        {
          id: "msg-digest-1",
          accountId: "acc-gmail",
          folderRole: "inbox",
          subject: "Weekly Product Digest #104",
          fromName: "Weekly Digest",
          fromEmail: "digest@weekly.example",
          receivedAt: "2026-11-28T09:00:00+08:00",
        },
      ],
    },
  },
];

export const DEFAULT_MOCK_AI_ROUTING: AiRoutingStatus = {
  decisionProvider: "Laya Local (MLX · 18ms)",
  generativeProvider: "OpenAI Direct · gpt-4.1-mini",
  l0HitRate30d: 0.742,
  aiCalls30d: 418,
  promptTokens30d: 184200,
  completionTokens30d: 26850,
  totalTokens30d: 211050,
};

export const DEFAULT_MOCK_CREDENTIALS: CredentialSummary[] = [
  {
    id: "mail.gmail.primary",
    label: "个人主邮箱 OAuth 令牌",
    kind: "mailOauthToken",
    accountOrProvider: "alex.chen@gmail.com",
    updatedAt: "2026-12-03T10:15:00+08:00",
    configured: true,
    maskedPreview: "ya29••••t9kL",
  },
  {
    id: "mail.netease163.billing",
    label: "网易 163 IMAP 授权码",
    kind: "mailPassword",
    accountOrProvider: "alex_ops@163.com",
    updatedAt: "2026-12-02T19:40:00+08:00",
    configured: true,
    maskedPreview: "NTE1••••m8Qp",
  },
  {
    id: "ai.openai.generative",
    label: "OpenAI 直连 API Key",
    kind: "aiApiKey",
    accountOrProvider: "OpenAI · gpt-4.1-mini",
    updatedAt: "2026-12-01T08:30:00+08:00",
    configured: true,
    maskedPreview: "sk-p••••4a9z",
  },
];

const DEFAULT_MOCK_ACP_CONFIG: AcpConfig = {
  enabled: false,
  agentPreset: "agy",
  command: "agy",
  args: ["acp"],
  workingDir: null,
  model: null,
  permissionPolicy: "denyAll",
  systemPrompt: "",
  forwardAnalyzedNotifications: true,
  forwardEveryMessageUpdate: false,
  allowVerificationCodes: false,
};

const DEFAULT_MOCK_AI_CONFIG: AiEngineConfig = {
  decisionSlot: {
    enabled: true,
    provider: "layaLocal",
    endpoint: "http://127.0.0.1:18420/v1",
    model: "laya-triage-1.5b-q4",
    credentialId: null,
    confidenceThreshold: 0.75,
  },
  generativeSlot: {
    provider: "openai",
    endpoint: "https://api.openai.com/v1",
    model: "gpt-4.1-mini",
    credentialId: "ai.openai.generative",
    cliPreset: null,
    cliCommand: null,
    cliExtraArgs: [],
  },
  globalPreferencePrompt:
    "将银行与云账单归入「账单与云资源」；来自核心研发同事的邮件保持 Digest 合并提醒；推广营销默认静默。",
  otpBypassSilent: true,
};

const DEFAULT_MOCK_NOTIFICATION_POLICY: NotificationPolicy = {
  digestIntervalMinutes: 30,
  digestFixedTimes: ["09:00", "13:30", "18:30"],
  quietHoursEnabled: true,
  quietHoursStart: "23:00",
  quietHoursEnd: "08:00",
  otpBypassQuietHours: true,
  otpBypassSilent: true,
  digestDeliveryMode: "nativeThreadStack",
};

const DEFAULT_MOCK_HARD_RULES: HardRuleSummary[] = [
  {
    id: "rule-billing-cloudflare",
    matchType: "sender",
    matchValue: "billing@cloudflare.com",
    targetCategoryId: "finance",
    targetUrgency: "digest",
    source: "userMark",
    hitCount: 28,
    enabled: true,
    createdAt: "2026-11-18T09:12:00+08:00",
  },
  {
    id: "rule-digest-rust",
    matchType: "domain",
    matchValue: "this-week-in-rust.org",
    targetCategoryId: "newsletter",
    targetUrgency: "silent",
    source: "dailyDistill",
    hitCount: 64,
    enabled: true,
    createdAt: "2026-11-24T03:00:00+08:00",
  },
  {
    id: "rule-promo-campaign",
    matchType: "subjectKeyword",
    matchValue: "双十二云主机限时",
    targetCategoryId: "promo",
    targetUrgency: null,
    source: "weeklyDistill",
    hitCount: 19,
    enabled: true,
    createdAt: "2026-11-30T04:00:00+08:00",
  },
];

const DEFAULT_MOCK_CORRECTION_MEMORIES: CorrectionMemorySummary[] = [
  {
    id: "mem-aliyun-billing-vs-otp",
    senderDomain: "notice.aliyun.com",
    subjectPattern: "云资源月度账单已出账",
    originalCategoryId: "verification",
    correctedCategoryId: "finance",
    correctedUrgency: "digest",
    userNote: "阿里云账单与发票通知归入账单与云资源，登录验证码保留秒达提醒",
    createdAt: "2026-12-01T14:20:00+08:00",
  },
  {
    id: "mem-github-security-advisory",
    senderDomain: "github.com",
    subjectPattern: "Security advisory summary",
    originalCategoryId: "newsletter",
    correctedCategoryId: "collab",
    correctedUrgency: "digest",
    userNote: "仓库安全与依赖巡检摘要归入代码与协作动态",
    createdAt: "2026-12-02T11:05:00+08:00",
  },
];

function minutesAgoIso(minutes: number): string {
  return new Date(Date.now() - minutes * 60_000).toISOString();
}

const DEFAULT_MOCK_WHITELISTED_SENDERS: string[] = [
  "security@notice.aliyun.com",
  "security@qq.com",
  "billing@cloudflare.com",
  "zhiyuan.lin@tuulik.dev",
];

const DEFAULT_MOCK_ANALYSIS_STATS_BY_WINDOW = new Map<number, AnalysisStats>([
  [
    7,
    {
      windowDays: 7,
      totalAnalyzed: 312,
      l0RuleHits: 241,
      l1DecisionCalls: 53,
      l2LlmCalls: 18,
      userMarks: 9,
      correctedCount: 2,
      l0HitRate: 0.772,
      estimatedTokensSaved: 214_800,
      totalPromptTokens: 18_420,
      totalCompletionTokens: 4_190,
      avgLatencyMs: 24,
    },
  ],
  [
    30,
    {
      windowDays: 30,
      totalAnalyzed: 1_624,
      l0RuleHits: 1_205,
      l1DecisionCalls: 316,
      l2LlmCalls: 103,
      userMarks: 34,
      correctedCount: 7,
      l0HitRate: 0.742,
      estimatedTokensSaved: 1_086_400,
      totalPromptTokens: 96_250,
      totalCompletionTokens: 21_840,
      avgLatencyMs: 29,
    },
  ],
  [
    90,
    {
      windowDays: 90,
      totalAnalyzed: 4_890,
      l0RuleHits: 3_482,
      l1DecisionCalls: 1_042,
      l2LlmCalls: 366,
      userMarks: 91,
      correctedCount: 19,
      l0HitRate: 0.712,
      estimatedTokensSaved: 3_124_600,
      totalPromptTokens: 298_400,
      totalCompletionTokens: 67_120,
      avgLatencyMs: 33,
    },
  ],
]);

const DEFAULT_MOCK_USER_PROFILE: UserProfilePrompt = {
  id: "profile-v3",
  version: 3,
  promptText: [
    "核心偏好：1) 安全验证码与登录提醒始终 Instant 秒达；",
    "2) 阿里云账单与 Cloudflare 发票归入「账单与云资源」，保持 Digest；",
    "3) GitHub / Linear 工程动态归入「代码与协作动态」；",
    "4) 促销与活动营销邮件默认 Silent 静默并优先纳入 90 天清理候选。",
  ].join("\n"),
  tokenCount: 138,
  sourceRunId: "distill-monthly-01",
  createdAt: "2026-12-01T04:30:00+08:00",
};

const DEFAULT_MOCK_DISTILLATION_RUNS: DistillationRunSummary[] = [
  {
    id: "distill-monthly-01",
    tier: "monthly",
    status: "completed",
    recordsAnalyzed: 1_624,
    rulesCreated: 2,
    rulesDisabled: 1,
    proposalsQueued: 1,
    rollbackAvailable: true,
    rolledBackAt: null,
    summary: "提炼月度用户偏好画像 v3（138 tokens <= 500 上限），并推荐清理休眠促销源。",
    createdAt: "2026-12-01T04:30:00+08:00",
  },
  {
    id: "distill-weekly-02",
    tier: "weekly",
    status: "completed",
    recordsAnalyzed: 386,
    rulesCreated: 1,
    rulesDisabled: 1,
    proposalsQueued: 1,
    rollbackAvailable: true,
    rolledBackAt: null,
    summary: "停用 1 条高纠错 L0 规则（noreply@aliyun.com），新增云资源关键词规则提案待审阅。",
    createdAt: "2026-12-03T04:00:00+08:00",
  },
  {
    id: "distill-daily-03",
    tier: "daily",
    status: "completed",
    recordsAnalyzed: 64,
    rulesCreated: 1,
    rulesDisabled: 0,
    proposalsQueued: 0,
    rollbackAvailable: false,
    rolledBackAt: null,
    summary: "零 Token 统计固化高频发件人 digest@this-week-in-rust.org 为 L0 静默规则。",
    createdAt: "2026-12-03T03:00:00+08:00",
  },
];

const MOCK_AUTOSTART_STORAGE_KEY = "tuulik.mock.autostart_enabled";

function readPersistedMockAutostart(): boolean | null {
  try {
    if (typeof window === "undefined" || !window.localStorage) {
      return null;
    }

    const raw = window.localStorage.getItem(MOCK_AUTOSTART_STORAGE_KEY);

    if (raw === "true") {
      return true;
    }

    if (raw === "false") {
      return false;
    }

    return null;
  } catch {
    return null;
  }
}

function writePersistedMockAutostart(enabled: boolean): void {
  try {
    if (typeof window === "undefined" || !window.localStorage) {
      return;
    }

    window.localStorage.setItem(MOCK_AUTOSTART_STORAGE_KEY, enabled ? "true" : "false");
  } catch {
    // Ignore storage quota or private-browsing errors in mock mode.
  }
}

const DEFAULT_MOCK_AUTOSTART_STATUS: AutostartStatus = {
  enabled: false,
  supported: true,
  platform: "macos",
  method: "launchd (SMAppService / LaunchAgents)",
  target: "~/Library/LaunchAgents/dev.tuulik.daemon.plist",
  requiresApproval: false,
};

const DEFAULT_MOCK_CLI_INSTALL_STATUS: CliInstallStatus = {
  installed: false,
  inPath: false,
  supported: true,
  platform: "macos",
  channel: "dev",
  commandName: "tuulik-dev",
  installPath: null,
  targetPath: "/usr/local/bin/tuulik-dev",
  shadowedBy: null,
  unavailableReason: null,
};

function createDefaultMockTrashedMessages(): MessageDetail[] {
  return [
    {
      id: "msg-trash-promo-101",
      accountId: "acc-gmail-personal",
      threadId: "thr-trash-101",
      fromName: "Cloud Deals Weekly",
      fromEmail: "promo@clouddeals.example.com",
      toEmails: ["alex.chen@gmail.com"],
      ccEmails: [],
      subject: "【已过期】黑五云存储优惠券即将失效",
      categoryId: "promo",
      urgency: "silent",
      folderRole: "trash",
      isRead: true,
      isStarred: false,
      receivedAt: minutesAgoIso(144_000),
      bodyText: "黑五促销通知，已移入回收站超过 90 天。",
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-trash-promo-101",
      hasRemoteImages: false,
      remoteImageCount: 0,
      attachments: [],
    },
    {
      id: "msg-trash-promo-102",
      accountId: "acc-qq-archive",
      threadId: "thr-trash-102",
      fromName: "会员活动中心",
      fromEmail: "promo@clouddeals.example.com",
      toEmails: ["284910382@qq.com"],
      ccEmails: [],
      subject: "双十一会员积分清零提醒",
      categoryId: "promo",
      urgency: "silent",
      folderRole: "trash",
      isRead: true,
      isStarred: false,
      receivedAt: minutesAgoIso(57_600),
      bodyText: "会员积分过期提醒，已移入回收站超过 30 天。",
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-trash-promo-102",
      hasRemoteImages: false,
      remoteImageCount: 0,
      attachments: [],
    },
    {
      id: "msg-trash-starred-103",
      accountId: "acc-feishu-work",
      threadId: "thr-trash-103",
      fromName: "设计评审归档",
      fromEmail: "design-archive@tuulik.dev",
      toEmails: ["alex@tuulik.dev"],
      ccEmails: [],
      subject: "【星标保护】Tuulik 品牌字体授权凭证备忘",
      categoryId: "work",
      urgency: "digest",
      folderRole: "trash",
      isRead: true,
      isStarred: true,
      receivedAt: minutesAgoIso(72_000),
      bodyText: "已加星标的字体授权备忘，受安全保护规则永久排除保护。",
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-trash-starred-103",
      hasRemoteImages: false,
      remoteImageCount: 0,
      attachments: [],
    },
    {
      id: "msg-trash-whitelist-104",
      accountId: "acc-gmail-personal",
      threadId: "thr-trash-104",
      fromName: "Cloudflare Billing",
      fromEmail: "billing@cloudflare.com",
      toEmails: ["alex.chen@gmail.com"],
      ccEmails: [],
      subject: "【白名单保护】Invoice #CF-2026-0901 Receipt",
      categoryId: "finance",
      urgency: "digest",
      folderRole: "trash",
      isRead: true,
      isStarred: false,
      receivedAt: minutesAgoIso(86_400),
      bodyText: "来自白名单发件人的历史账单回执，安全保护规则已自动跳过。",
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-trash-whitelist-104",
      hasRemoteImages: false,
      remoteImageCount: 0,
      attachments: [],
    },
  ];
}

function createDefaultMockArchivedMessages(): MessageDetail[] {
  return [
    {
      id: "msg-archive-q3-201",
      accountId: "acc-feishu-work",
      threadId: "thr-archive-201",
      fromName: "Tuulik Release Bot",
      fromEmail: "release@tuulik.dev",
      toEmails: ["alex@tuulik.dev"],
      ccEmails: [],
      subject: "v0.1.0 Milestone Signed Off · Q3 架构验收归档",
      categoryId: "collab",
      urgency: "digest",
      folderRole: "archive",
      isRead: true,
      isStarred: false,
      receivedAt: minutesAgoIso(21_600),
      bodyText: "Q3 架构验收里程碑已完成签收并归档，如需复查可随时取消归档返回收件箱。",
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-archive-q3-201",
      hasRemoteImages: false,
      remoteImageCount: 0,
      attachments: [],
    },
    {
      id: "msg-archive-receipt-202",
      accountId: "acc-gmail-personal",
      threadId: "thr-archive-202",
      fromName: "Apple Developer",
      fromEmail: "developer@apple.com",
      toEmails: ["alex.chen@gmail.com"],
      ccEmails: [],
      subject: "Apple Developer Program Annual Renewal Receipt",
      categoryId: "finance",
      urgency: "digest",
      folderRole: "archive",
      isRead: true,
      isStarred: false,
      receivedAt: minutesAgoIso(28_800),
      bodyText: "Your Apple Developer Program membership renewal receipt has been archived.",
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-archive-receipt-202",
      hasRemoteImages: false,
      remoteImageCount: 0,
      attachments: [],
    },
  ];
}

function createDefaultMockSpamMessages(): MessageDetail[] {
  return [
    {
      id: "msg-spam-phish-301",
      accountId: "acc-163-billing",
      threadId: "thr-spam-301",
      fromName: "Account Security Verify",
      fromEmail: "urgent-verify@suspicious-domain.example",
      toEmails: ["alex_ops@163.com"],
      ccEmails: [],
      subject: "【疑似垃圾邮件】Urgent: Verify your mailbox quota immediately",
      categoryId: "promo",
      urgency: "silent",
      folderRole: "spam",
      isRead: false,
      isStarred: false,
      receivedAt: minutesAgoIso(4_800),
      bodyText: "此邮件已被本地规则与发件信誉校验识别为垃圾邮件，外链图片与脚本均已隔离。",
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-spam-phish-301",
      hasRemoteImages: true,
      remoteImageCount: 2,
      attachments: [],
      hasOtp: true,
      bodyTruncated: false,
    },
    {
      id: "msg-spam-ads-302",
      accountId: "acc-qq-archive",
      threadId: "thr-spam-302",
      fromName: "Bulk Marketing Blast",
      fromEmail: "blast@spam-offers.example.cn",
      toEmails: ["284910382@qq.com"],
      ccEmails: [],
      subject: "恭喜获得企业邮箱免费扩容抽奖资格",
      categoryId: "promo",
      urgency: "silent",
      folderRole: "spam",
      isRead: true,
      isStarred: false,
      receivedAt: minutesAgoIso(11_500),
      bodyText: "批量营销群发邮件，已自动拦截至垃圾邮件文件夹。",
      sanitizedHtmlUrl: "tuulik-mail://localhost/messages/msg-spam-ads-302",
      hasRemoteImages: false,
      remoteImageCount: 0,
      attachments: [],
    },
  ];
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
      folderRole: "inbox",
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
      hasOtp: true,
      bodyTruncated: false,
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
      folderRole: "inbox",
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
      folderRole: "inbox",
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
      folderRole: "inbox",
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
      folderRole: "inbox",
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
      folderRole: "inbox",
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
      folderRole: "inbox",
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
      folderRole: "inbox",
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
      folderRole: "inbox",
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
      folderRole: "inbox",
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
      folderRole: "inbox",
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
      folderRole: "inbox",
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
      folderRole: "inbox",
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
      folderRole: "inbox",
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

const PROVIDER_SYNTHETIC_DOMAINS = new Map<string, string>(
  Object.entries({
    netease_163: "163.com",
    netease_126: "126.com",
    netease_yeah: "yeah.net",
    qq: "qq.com",
    gmail: "gmail.com",
    outlook: "outlook.com",
    icloud: "icloud.com",
    yahoo: "yahoo.com",
    fastmail: "fastmail.com",
    feishu: "feishu.cn",
    lark: "larksuite.com",
    aliyun_personal: "aliyun.com",
    alimail_qiye: "dingtalk.com",
    tencent_exmail: "exmail.qq.com",
    netease_qiye: "qiye.163.com",
  }),
);

function detectMockMailProvider(email: string, providerIdOverride?: string): ProviderDetection {
  const normalized = email.trim().toLowerCase();
  const atIndex = normalized.lastIndexOf("@");
  const rawDomain = atIndex >= 0 ? normalized.slice(atIndex + 1).trim() : "";
  const trimmedOverride = providerIdOverride?.trim().toLowerCase();

  if (trimmedOverride === "custom") {
    return {
      providerId: "custom",
      displayName: rawDomain ? `${rawDomain} 自建邮局` : "自定义邮局",
      region: "custom",
      imapHost: rawDomain ? `imap.${rawDomain}` : "imap.example.com",
      imapPort: 993,
      smtpHost: rawDomain ? `smtp.${rawDomain}` : "smtp.example.com",
      smtpPort: 465,
      recommendedAuth: "basicTls",
      supportedAuthModes: ["basicTls", "appPassword"],
      oauthSupported: false,
      authHelpUrl: null,
      oauthHelpUrl: null,
      requiresRfc2971Id: false,
      maxConcurrentConnections: 2,
      setupHint: "请填写自建邮局或企业邮局的 IMAP / SMTP 服务器地址与端口。",
    };
  }

  const domain =
    (trimmedOverride ? PROVIDER_SYNTHETIC_DOMAINS.get(trimmedOverride) : undefined) ?? rawDomain;

  if (domain === "163.com" || domain === "126.com" || domain === "yeah.net") {
    const providerId =
      domain === "163.com" ? "netease_163" : domain === "126.com" ? "netease_126" : "netease_yeah";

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
      supportedAuthModes: ["appPassword"],
      oauthSupported: false,
      authHelpUrl:
        "https://help.mail.163.com/faqDetail.do?code=d7a5dc8471cd0c0e8b4b8f4f8e49998b374173cfe9171305fa1ce630d7f67ac2cda80145a1742516",
      oauthHelpUrl: null,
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
      supportedAuthModes: ["appPassword"],
      oauthSupported: false,
      authHelpUrl:
        "https://wx.mail.qq.com/list/readtemplate?name=app_intro.html#/agreement/authorizationCode",
      oauthHelpUrl: null,
      requiresRfc2971Id: false,
      maxConcurrentConnections: 2,
      setupHint:
        "请前往 QQ 邮箱「设置 → 账户 → POP3/IMAP/SMTP」开启 IMAP/SMTP 服务，并填写 16 位邮箱授权码，而非 QQ 登录密码。",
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
      supportedAuthModes: ["oauth2Pkce", "appPassword"],
      oauthSupported: true,
      authHelpUrl: "https://support.google.com/mail/answer/185833",
      oauthHelpUrl: "https://console.cloud.google.com/auth/clients",
      requiresRfc2971Id: false,
      maxConcurrentConnections: 4,
      setupHint:
        "推荐通过 Google 浏览器授权登录，或在 Google 账号开启两步验证后生成 16 位应用专用密码连接。",
    };
  }

  if (
    domain === "outlook.com" ||
    domain === "hotmail.com" ||
    domain === "live.com" ||
    domain === "msn.com" ||
    domain === "office365.com"
  ) {
    return {
      providerId: "outlook",
      displayName: "Outlook / Microsoft 365",
      region: "overseas",
      imapHost: "outlook.office365.com",
      imapPort: 993,
      smtpHost: "smtp.office365.com",
      smtpPort: 587,
      recommendedAuth: "oauth2Pkce",
      supportedAuthModes: ["oauth2Pkce", "appPassword"],
      oauthSupported: true,
      authHelpUrl:
        "https://support.microsoft.com/en-us/office/modern-authentication-methods-now-needed-to-continue-syncing-outlook-email-in-non-microsoft-email-apps-c5d65390-9676-4763-b41f-d7986499a90d",
      oauthHelpUrl: "https://entra.microsoft.com/",
      requiresRfc2971Id: false,
      maxConcurrentConnections: 4,
      setupHint:
        "支持 Microsoft 浏览器授权登录或应用专用密码连接；已预置 Office365 IMAP/STARTTLS 端口。",
    };
  }

  if (domain === "icloud.com" || domain === "me.com" || domain === "mac.com") {
    return {
      providerId: "icloud",
      displayName: "iCloud 邮件",
      region: "overseas",
      imapHost: "imap.mail.me.com",
      imapPort: 993,
      smtpHost: "smtp.mail.me.com",
      smtpPort: 587,
      recommendedAuth: "appPassword",
      supportedAuthModes: ["appPassword"],
      oauthSupported: false,
      authHelpUrl: "https://support.apple.com/en-us/102654",
      oauthHelpUrl: null,
      requiresRfc2971Id: false,
      maxConcurrentConnections: 3,
      setupHint:
        "请前往 Apple 账户（account.apple.com）开启双重认证并生成 App 专用密码，请勿直接填写 Apple ID 登录密码。",
    };
  }

  if (domain === "yahoo.com" || domain === "ymail.com" || domain === "rocketmail.com") {
    return {
      providerId: "yahoo",
      displayName: "Yahoo Mail",
      region: "overseas",
      imapHost: "imap.mail.yahoo.com",
      imapPort: 993,
      smtpHost: "smtp.mail.yahoo.com",
      smtpPort: 465,
      recommendedAuth: "appPassword",
      supportedAuthModes: ["appPassword", "oauth2Pkce"],
      oauthSupported: true,
      authHelpUrl: "https://help.yahoo.com/kb/generate-manage-third-party-passwords-sln15241.html",
      oauthHelpUrl: "https://developer.yahoo.com/",
      requiresRfc2971Id: false,
      maxConcurrentConnections: 3,
      setupHint: "请在 Yahoo 账号安全设置生成第三方应用专用密码。",
    };
  }

  if (domain === "fastmail.com" || domain === "fastmail.fm") {
    return {
      providerId: "fastmail",
      displayName: "Fastmail",
      region: "overseas",
      imapHost: "imap.fastmail.com",
      imapPort: 993,
      smtpHost: "smtp.fastmail.com",
      smtpPort: 465,
      recommendedAuth: "appPassword",
      supportedAuthModes: ["appPassword"],
      oauthSupported: false,
      authHelpUrl: "https://www.fastmail.help/hc/en-us/articles/360058752854-App-passwords",
      oauthHelpUrl: null,
      requiresRfc2971Id: false,
      maxConcurrentConnections: 4,
      setupHint: "请在 Fastmail Settings -> Privacy & Security 生成 App 密码。",
    };
  }

  if (domain === "feishu.cn") {
    return {
      providerId: "feishu",
      displayName: "飞书邮箱",
      region: "china",
      imapHost: "imap.feishu.cn",
      imapPort: 993,
      smtpHost: "smtp.feishu.cn",
      smtpPort: 465,
      recommendedAuth: "appPassword",
      supportedAuthModes: ["appPassword", "oauth2Pkce"],
      oauthSupported: true,
      authHelpUrl: "https://www.feishu.cn/hc/zh-CN/articles/360049067857",
      oauthHelpUrl: "https://open.feishu.cn/",
      requiresRfc2971Id: false,
      maxConcurrentConnections: 3,
      setupHint: "请在飞书邮箱设置「第三方邮箱客户端登录」生成客户端专用密码。",
    };
  }

  if (domain === "larksuite.com") {
    return {
      providerId: "lark",
      displayName: "Lark Mail",
      region: "overseas",
      imapHost: "imap.larksuite.com",
      imapPort: 993,
      smtpHost: "smtp.larksuite.com",
      smtpPort: 465,
      recommendedAuth: "appPassword",
      supportedAuthModes: ["appPassword", "oauth2Pkce"],
      oauthSupported: true,
      authHelpUrl: "https://www.larksuite.com/hc/en-US/articles/360049067857",
      oauthHelpUrl: "https://open.larksuite.com/",
      requiresRfc2971Id: false,
      maxConcurrentConnections: 3,
      setupHint: "请在 Lark Mail Settings -> Third-party Clients 生成客户端专用密码。",
    };
  }

  if (domain === "aliyun.com") {
    return {
      providerId: "aliyun_personal",
      displayName: "阿里云个人邮箱",
      region: "china",
      imapHost: "imap.aliyun.com",
      imapPort: 993,
      smtpHost: "smtp.aliyun.com",
      smtpPort: 465,
      recommendedAuth: "appPassword",
      supportedAuthModes: ["appPassword", "basicTls"],
      oauthSupported: false,
      authHelpUrl: "https://help.aliyun.com/zh/mail/use-cases/enable-imap-and-smtp-service",
      oauthHelpUrl: null,
      requiresRfc2971Id: false,
      maxConcurrentConnections: 3,
      setupHint: "请在阿里云邮箱设置开启 IMAP/SMTP 服务并使用客户端密码或登录密码。",
    };
  }

  if (domain === "alibaba-inc.com" || domain === "dingtalk.com" || domain === "qiye.aliyun.com") {
    return {
      providerId: "alimail_qiye",
      displayName: "阿里企业 / 钉钉邮箱",
      region: "china",
      imapHost: "imap.qiye.aliyun.com",
      imapPort: 993,
      smtpHost: "smtp.qiye.aliyun.com",
      smtpPort: 465,
      recommendedAuth: "appPassword",
      supportedAuthModes: ["appPassword", "basicTls"],
      oauthSupported: false,
      authHelpUrl:
        "https://help.aliyun.com/zh/mail/user-guide/third-party-client-security-password",
      oauthHelpUrl: null,
      requiresRfc2971Id: false,
      maxConcurrentConnections: 3,
      setupHint: "请在阿里企业邮安全设置中生成第三方客户端安全密码。",
    };
  }

  if (domain === "exmail.qq.com") {
    return {
      providerId: "tencent_exmail",
      displayName: "腾讯企业邮",
      region: "china",
      imapHost: "imap.exmail.qq.com",
      imapPort: 993,
      smtpHost: "smtp.exmail.qq.com",
      smtpPort: 465,
      recommendedAuth: "appPassword",
      supportedAuthModes: ["appPassword", "basicTls"],
      oauthSupported: false,
      authHelpUrl: "https://open.work.weixin.qq.com/help2/pc/19886",
      oauthHelpUrl: null,
      requiresRfc2971Id: false,
      maxConcurrentConnections: 2,
      setupHint: "请使用腾讯企业邮客户端专用密码（最多支持 2 个并发连接）。",
    };
  }

  if (domain === "qiye.163.com" || domain === "ym.163.com") {
    return {
      providerId: "netease_qiye",
      displayName: "网易企业邮",
      region: "china",
      imapHost: "imaphz.qiye.163.com",
      imapPort: 993,
      smtpHost: "smtphz.qiye.163.com",
      smtpPort: 465,
      recommendedAuth: "appPassword",
      supportedAuthModes: ["appPassword", "basicTls"],
      oauthSupported: false,
      authHelpUrl: "https://qiye.163.com/help/client-profile.html",
      oauthHelpUrl: null,
      requiresRfc2971Id: true,
      maxConcurrentConnections: 3,
      setupHint: "请使用网易企业邮客户端专用密码；Tuulik 已自动发送 RFC 2971 ID。",
    };
  }

  if (domain === "sina.com" || domain === "sina.cn" || domain === "vip.sina.com") {
    return {
      providerId: "sina",
      displayName: "新浪邮箱",
      region: "china",
      imapHost: "imap.sina.com",
      imapPort: 993,
      smtpHost: "smtp.sina.com",
      smtpPort: 465,
      recommendedAuth: "appPassword",
      supportedAuthModes: ["appPassword"],
      oauthSupported: false,
      authHelpUrl: "https://help.sina.com.cn/comquestiondetail/view/160/",
      oauthHelpUrl: null,
      requiresRfc2971Id: false,
      maxConcurrentConnections: 2,
      setupHint: "请在新浪邮箱「设置 → 客户端 POP/IMAP/SMTP」开启服务并生成授权码。",
    };
  }

  if (domain === "sohu.com" || domain === "vip.sohu.com") {
    return {
      providerId: "sohu",
      displayName: "搜狐邮箱",
      region: "china",
      imapHost: "imap.sohu.com",
      imapPort: 993,
      smtpHost: "smtp.sohu.com",
      smtpPort: 465,
      recommendedAuth: "appPassword",
      supportedAuthModes: ["appPassword"],
      oauthSupported: false,
      authHelpUrl: "https://mail.sohu.com/fe/#/help",
      oauthHelpUrl: null,
      requiresRfc2971Id: false,
      maxConcurrentConnections: 2,
      setupHint: "请在搜狐邮箱设置开启 IMAP/SMTP 并填写独立客户端密码。",
    };
  }

  if (domain === "139.com") {
    return {
      providerId: "mail_139",
      displayName: "中国移动 139 邮箱",
      region: "china",
      imapHost: "imap.139.com",
      imapPort: 993,
      smtpHost: "smtp.139.com",
      smtpPort: 465,
      recommendedAuth: "appPassword",
      supportedAuthModes: ["appPassword"],
      oauthSupported: false,
      authHelpUrl: "https://help.mail.10086.cn/statichtml/0/Content/1013.html",
      oauthHelpUrl: null,
      requiresRfc2971Id: false,
      maxConcurrentConnections: 2,
      setupHint: "请在 139 邮箱设置开启 IMAP/SMTP 并填写客户端授权码。",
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
    supportedAuthModes: ["appPassword", "basicTls"],
    oauthSupported: false,
    authHelpUrl: null,
    oauthHelpUrl: null,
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
    folderRole: detail.folderRole,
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
    hasOtp: detail.hasOtp ?? false,
    bodyTruncated: detail.bodyTruncated ?? false,
  };
}

function cloneAiEngineConfig(config: AiEngineConfig): AiEngineConfig {
  return {
    decisionSlot: { ...config.decisionSlot },
    generativeSlot: {
      ...config.generativeSlot,
      cliExtraArgs: [...config.generativeSlot.cliExtraArgs],
    },
    globalPreferencePrompt: config.globalPreferencePrompt,
    otpBypassSilent: config.otpBypassSilent,
  };
}

function cloneNotificationPolicy(policy: NotificationPolicy): NotificationPolicy {
  return {
    ...policy,
    digestFixedTimes: [...policy.digestFixedTimes],
  };
}

function extractEmailDomain(email: string): string {
  const normalized = email.trim().toLowerCase();
  const atIndex = normalized.lastIndexOf("@");

  return atIndex >= 0 ? normalized.slice(atIndex + 1).trim() : normalized;
}

const MULTI_PURPOSE_LOCAL_PARTS = new Set([
  "noreply",
  "no-reply",
  "notifications",
  "notification",
  "notify",
  "alerts",
  "alert",
  "support",
  "service",
]);

const MULTI_PURPOSE_DOMAINS = new Set([
  "github.com",
  "notice.aliyun.com",
  "aliyun.com",
  "linear.app",
  "google.com",
  "apple.com",
  "amazon.com",
]);

function getMockMultiPurposeWarning(
  fromEmail: string,
  scope: MarkMessageTriageInput["scope"],
): string | null {
  if (scope !== "senderRule" && scope !== "domainRule") {
    return null;
  }

  const normalized = fromEmail.trim().toLowerCase();
  const atIndex = normalized.lastIndexOf("@");
  const localPart = atIndex > 0 ? normalized.slice(0, atIndex) : "";
  const domain = extractEmailDomain(normalized);

  if (MULTI_PURPOSE_LOCAL_PARTS.has(localPart) || MULTI_PURPOSE_DOMAINS.has(domain)) {
    const scopeText = scope === "domainRule" ? `域名 ${domain}` : `发件人 ${normalized}`;

    return `检测到「${scopeText}」属于多用途平台通知源（可能同时发送验证码、安全告警、账单与协作动态），固化 L0 硬规则可能误伤同类其它重要邮件。建议改用「教给 AI 记住此类语义」按主题内容区分。`;
  }

  return null;
}

function mockLocalLlmModelId(tier: LocalLlmTier): string {
  switch (tier) {
    case "lite":
      return "qwen3.5-0.8b-q8_0";
    case "balanced":
      return "qwen3.5-2b-q4_k_m";
    case "pro":
      return "qwen3.5-4b-q4_k_m";
  }
}

function mockLocalLlmTierBytes(tier: LocalLlmTier): number {
  switch (tier) {
    case "lite":
      return 811_843_840;
    case "balanced":
      return 1_280_835_840;
    case "pro":
      return 2_740_937_888;
  }
}

function mockLocalLlmTierFromModelId(modelId: string): LocalLlmTier | null {
  switch (modelId.trim().toLowerCase()) {
    case "qwen3.5-0.8b-q8_0":
    case "lite":
      return "lite";
    case "qwen3.5-2b-q4_k_m":
    case "balanced":
      return "balanced";
    case "qwen3.5-4b-q4_k_m":
    case "pro":
      return "pro";
    default:
      return null;
  }
}

function buildRoutingSummaryFromConfig(
  current: AiRoutingStatus,
  config: AiEngineConfig,
): AiRoutingStatus {
  const decisionProvider =
    !config.decisionSlot.enabled || config.decisionSlot.provider === "disabled"
      ? "DecisionSlot 已关闭"
      : config.decisionSlot.provider === "layaLocal"
        ? `Laya Local · ${config.decisionSlot.model || "local"}`
        : `Jev API · ${config.decisionSlot.model || "jev"}`;

  let generativeProvider: string;

  switch (config.generativeSlot.provider) {
    case "openai":
      generativeProvider = `OpenAI Direct · ${config.generativeSlot.model || "gpt-4.1-mini"}`;
      break;
    case "anthropic":
      generativeProvider = `Anthropic Direct · ${config.generativeSlot.model || "claude-sonnet-4-5"}`;
      break;
    case "openaiCompatible":
      generativeProvider = `OpenAI 兼容 · ${config.generativeSlot.model || "custom"}`;
      break;
    case "ollama":
      generativeProvider = `Ollama Local · ${config.generativeSlot.model || "qwen2.5:7b"}`;
      break;
    case "localLlm":
      generativeProvider = `Local LLM · ${config.generativeSlot.model || "qwen3.5-2b-q4_k_m"}`;
      break;
    case "aiCli":
      generativeProvider = `AI CLI · ${config.generativeSlot.cliPreset ?? config.generativeSlot.cliCommand ?? "custom"}`;
      break;
  }

  return {
    ...current,
    decisionProvider,
    generativeProvider,
  };
}

interface DistillationRollbackSnapshot {
  hardRules: HardRuleSummary[];
  activeProfile: UserProfilePrompt | null;
  queuedProposalIds: string[];
  restoredRulesCount: number;
  restoredProfileVersion: number | null;
}

function cloneDistillationRun(run: DistillationRunSummary): DistillationRunSummary {
  return { ...run };
}

function cloneUserProfile(profile: UserProfilePrompt | null): UserProfilePrompt | null {
  return profile ? { ...profile } : null;
}

function estimateMockProfileTokens(text: string): number {
  let asciiBytes = 0;
  let nonAsciiTokens = 0;

  for (const ch of text) {
    const cp = ch.codePointAt(0) ?? 0;

    if (cp <= 0x7f) {
      asciiBytes += 1;
    } else {
      nonAsciiTokens += 2;
    }
  }

  return nonAsciiTokens + Math.ceil(asciiBytes / 4);
}

function cloneAnalysisStats(stats: AnalysisStats): AnalysisStats {
  return { ...stats };
}

function isMessageOlderThanDays(receivedAt: string, olderThanDays: number): boolean {
  const timestamp = new Date(receivedAt).getTime();

  if (!Number.isFinite(timestamp)) {
    return false;
  }

  const cutoffMs = Date.now() - olderThanDays * 24 * 60 * 60 * 1000;

  return timestamp <= cutoffMs;
}

function buildTopSenders(messages: MessageDetail[]): CleanupSenderBucket[] {
  const counts = new Map<string, number>();

  for (const msg of messages) {
    const key = msg.fromEmail.toLowerCase();
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }

  return Array.from(counts.entries())
    .map(([senderEmail, count]) => ({ senderEmail, count }))
    .sort((a, b) => b.count - a.count || a.senderEmail.localeCompare(b.senderEmail))
    .slice(0, 5);
}

function isDestructiveKind(kind: string): boolean {
  return kind === "expungeMessages" || kind === "bulkCrossCategoryDelete";
}

function wait(ms: number): Promise<void> {
  if (ms <= 0) {
    return Promise.resolve();
  }

  return new Promise((resolve) => {
    setTimeout(resolve, ms);
  });
}

function encodeMockMessageCursor(receivedAtMs: number, id: string): string {
  const bytes = new TextEncoder().encode(id);
  let binary = "";

  for (const byte of bytes) {
    binary += String.fromCharCode(byte);
  }

  const idB64 = btoa(binary).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/g, "");

  return `v1:${receivedAtMs}:${idB64}`;
}

interface DecodedMockCursor {
  ts: number;
  id: string;
}

function decodeMockMessageCursor(raw: string): DecodedMockCursor {
  const parts = raw.split(":");

  if (parts.length !== 3 || parts[0] !== "v1" || !parts[1] || !parts[2]) {
    throw new Error("invalid message cursor");
  }

  const ts = Number(parts[1]);

  if (!Number.isSafeInteger(ts) || String(ts) !== parts[1]) {
    throw new Error("invalid message cursor");
  }

  if (!/^[A-Za-z0-9_-]+$/.test(parts[2])) {
    throw new Error("invalid message cursor");
  }

  const padded = parts[2].replace(/-/g, "+").replace(/_/g, "/");
  const mod = padded.length % 4;

  if (mod === 1) {
    throw new Error("invalid message cursor");
  }

  const binary = atob(mod === 0 ? padded : padded + "=".repeat(4 - mod));
  const bytes = new Uint8Array(binary.length);

  for (let i = 0; i < binary.length; i += 1) {
    bytes[i] = binary.charCodeAt(i);
  }

  const id = new TextDecoder("utf-8", { fatal: true }).decode(bytes);

  if (!id) {
    throw new Error("invalid message cursor");
  }

  return { ts, id };
}

export class BrowserMockTransport implements TuulikTransport {
  readonly mode = "browser-mock" as const;
  private readonly delayMs: number;
  private daemonStatus: DaemonStatus;
  private accounts: AccountSummary[];
  private categories: CategorySummary[];
  private pendingApprovals: ApprovalProposalSummary[];
  private aiRoutingStatus: AiRoutingStatus;
  private credentials: CredentialSummary[];
  private readonly credentialSecrets = new Map<string, string>();
  private messages: MessageDetail[];
  private trashedMessages: MessageDetail[];
  private archivedMessages: MessageDetail[];
  private spamMessages: MessageDetail[];
  private sentMessages: MessageDetail[] = [];
  private readonly outboundReplies = new Map<string, FailedReplyDraftDto>();
  private readonly outboundIdempotencyResults = new Map<string, SendQuickReplyResult>();
  private replySeq = 1;
  private readonly whitelistedSenders: Set<string>;
  private readonly syncErrors: AccountSyncError[];
  private aiConfig: AiEngineConfig;
  private acpConfig: AcpConfig;
  private hardRules: HardRuleSummary[];
  private correctionMemories: CorrectionMemorySummary[];
  private notificationPolicy: NotificationPolicy;
  private approvalPolicy: ApprovalPolicy;
  private auditLogs: AuditLogSummary[];
  private pendingApprovalReview: ApprovalReviewWakePayload | null;
  private analysisStatsByWindow: Map<number, AnalysisStats>;
  private distillationRuns: DistillationRunSummary[];
  private activeProfile: UserProfilePrompt | null;
  private readonly distillationSnapshots = new Map<string, DistillationRollbackSnapshot>();
  private readonly queuedCleanupByProposalId = new Map<
    string,
    { action: CleanupAction; messageIds: string[] }
  >();
  private readonly behaviorLog: Array<{
    messageId: string;
    action: MessageBehaviorAction;
    recordedAt: string;
  }> = [];
  private readonly unsubscribeOverrides: Record<string, UnsubscribeSenderResult>;
  private readonly partialCleanupErrorIds: Set<string>;
  private readonly partialMutationErrorIds: Set<string>;
  private readonly approvalFailProposalIds: Set<string>;
  private pendingNotificationTarget: NotificationNavigationEvent | null;
  private osNotificationPermissionStatus: OsNotificationPermissionStatus;
  private readonly digestBatches: Record<string, DigestBatchMessageDto[]>;
  private autostartStatus: AutostartStatus;
  private cliInstallStatus: CliInstallStatus;
  private updateSettings: UpdateSettingsDto;
  private updateCheckOverride: AppUpdateCheckDto | null;
  private pendingUpdateWake: PendingUpdateWakeDto;
  private mockDownloadCancelled = false;
  private readonly persistAutostartToStorage: boolean;
  private readonly oauthClientIdRequiredProviders: Set<string>;
  private readonly oauthResultByProvider: Record<string, StartOAuthLoginResult>;
  private readonly testConnectionResultOverride: TestAccountConnectionResult | null;
  private ruleSeq = 1;
  private memorySeq = 1;
  private planSeq = 1;
  private auditSeq = 1;
  private proposalSeq = 1;
  private distillSeq = 1;
  private readonly failMethods: Partial<Record<string, Error | string>>;
  private folderSyncStates: FolderSyncState[];
  private readonly folderSyncDelayMs: number;
  private readonly folderSyncDeferred: boolean;
  private readonly folderSyncFailures: Partial<Record<string, string>>;
  private readonly folderSyncLazyMessages: Partial<Record<string, MessageDetail[]>>;
  private readonly daemonEventListeners = new Set<
    (event: { payload: DaemonEventPayload }) => void
  >();
  private readonly pendingFolderSyncTimers = new Set<ReturnType<typeof setTimeout>>();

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

    if (!options.daemonStatus && options.pendingApprovals) {
      this.daemonStatus.pendingApprovalCount = this.pendingApprovals.length;
    }

    this.aiRoutingStatus = { ...(options.aiRoutingStatus ?? DEFAULT_MOCK_AI_ROUTING) };
    this.credentials = (options.credentials ?? DEFAULT_MOCK_CREDENTIALS).map((item) => ({
      ...item,
    }));

    for (const item of this.credentials) {
      if (item.configured && !this.credentialSecrets.has(item.id)) {
        this.credentialSecrets.set(item.id, `mock-secret-${item.id}`);
      }
    }

    this.messages = (options.messages ?? createDefaultMockMessages()).map((item) =>
      cloneMessageDetail({ ...item, folderRole: item.folderRole ?? "inbox" }),
    );
    this.trashedMessages = (options.trashedMessages ?? createDefaultMockTrashedMessages()).map(
      (item) => cloneMessageDetail({ ...item, folderRole: "trash" }),
    );
    this.archivedMessages = (options.archivedMessages ?? createDefaultMockArchivedMessages()).map(
      (item) => cloneMessageDetail({ ...item, folderRole: "archive" }),
    );
    this.spamMessages = (options.spamMessages ?? createDefaultMockSpamMessages()).map((item) =>
      cloneMessageDetail({ ...item, folderRole: "spam" }),
    );
    this.whitelistedSenders = new Set(
      (options.whitelistedSenders ?? DEFAULT_MOCK_WHITELISTED_SENDERS).map((s) =>
        s.trim().toLowerCase(),
      ),
    );
    this.syncErrors = (options.syncErrors ?? []).map((item) => ({ ...item }));
    this.aiConfig = cloneAiEngineConfig(options.aiConfig ?? DEFAULT_MOCK_AI_CONFIG);
    this.acpConfig = cloneMockAcpConfig(options.acpConfig ?? DEFAULT_MOCK_ACP_CONFIG);
    this.hardRules = (options.hardRules ?? DEFAULT_MOCK_HARD_RULES).map((item) => ({
      ...item,
    }));
    this.correctionMemories = (options.correctionMemories ?? DEFAULT_MOCK_CORRECTION_MEMORIES).map(
      (item) => ({ ...item }),
    );
    this.notificationPolicy = cloneNotificationPolicy(
      options.notificationPolicy ?? DEFAULT_MOCK_NOTIFICATION_POLICY,
    );

    this.analysisStatsByWindow = new Map<number, AnalysisStats>();

    for (const [daysKey, stats] of DEFAULT_MOCK_ANALYSIS_STATS_BY_WINDOW) {
      this.analysisStatsByWindow.set(daysKey, cloneAnalysisStats(stats));
    }

    if (options.analysisStatsByWindow) {
      for (const [daysKey, stats] of Object.entries(options.analysisStatsByWindow)) {
        if (stats) {
          this.analysisStatsByWindow.set(Number(daysKey), cloneAnalysisStats(stats));
        }
      }
    }

    this.distillationRuns = (options.distillationRuns ?? DEFAULT_MOCK_DISTILLATION_RUNS).map(
      cloneDistillationRun,
    );
    this.activeProfile = cloneUserProfile(
      "activeProfile" in options ? (options.activeProfile ?? null) : DEFAULT_MOCK_USER_PROFILE,
    );

    // Pre-seed rollback snapshots for default completed runs that advertise rollbackAvailable.
    for (const run of this.distillationRuns) {
      if (run.rollbackAvailable && !run.rolledBackAt) {
        const previousVersion =
          run.tier === "monthly" && this.activeProfile && this.activeProfile.version > 1
            ? this.activeProfile.version - 1
            : null;

        this.distillationSnapshots.set(run.id, {
          hardRules: this.hardRules.map((item) => ({ ...item })),
          activeProfile:
            previousVersion !== null && this.activeProfile
              ? {
                  ...this.activeProfile,
                  id: `profile-v${previousVersion}`,
                  version: previousVersion,
                  sourceRunId: null,
                }
              : cloneUserProfile(this.activeProfile),
          queuedProposalIds: run.id === "distill-weekly-02" ? ["prop-distill-weekly-demote"] : [],
          restoredRulesCount: run.rulesCreated + run.rulesDisabled,
          restoredProfileVersion: previousVersion,
        });
      }
    }

    this.unsubscribeOverrides = { ...options.unsubscribeResults };
    this.partialCleanupErrorIds = new Set(options.partialCleanupErrorIds ?? []);
    this.partialMutationErrorIds = new Set(options.partialMutationErrorIds ?? []);
    this.approvalFailProposalIds = new Set(options.approvalFailProposalIds ?? []);
    this.persistAutostartToStorage = options.autostartStatus === undefined;
    const persistedAutostart = this.persistAutostartToStorage ? readPersistedMockAutostart() : null;
    this.autostartStatus = {
      ...(options.autostartStatus ?? DEFAULT_MOCK_AUTOSTART_STATUS),
    };

    if (persistedAutostart !== null) {
      this.autostartStatus.enabled = persistedAutostart;
    }

    this.cliInstallStatus = {
      ...(options.cliInstallStatus ?? DEFAULT_MOCK_CLI_INSTALL_STATUS),
    };
    this.updateSettings = {
      autoCheck: true,
      includeBeta: false,
      skippedVersion: null,
      lastCheckedAtSecs: Math.floor(Date.now() / 1000) - 3600,
      clientId: "mock-tuulik-client-id",
      ...options.updateSettings,
    };
    this.updateCheckOverride = options.updateCheckOverride ?? null;
    this.pendingUpdateWake = options.pendingUpdateWake ?? {
      availableUpdate: null,
      openDialog: false,
      downloadedVersion: null,
    };
    this.oauthClientIdRequiredProviders = new Set(options.oauthClientIdRequiredProviders ?? []);
    this.oauthResultByProvider = { ...options.oauthResultByProvider };
    this.testConnectionResultOverride = options.testConnectionResultOverride
      ? {
          ...options.testConnectionResultOverride,
          detectedCapabilities: [...options.testConnectionResultOverride.detectedCapabilities],
        }
      : null;
    this.pendingNotificationTarget = options.pendingNotificationTarget ?? null;
    this.pendingApprovalReview = options.pendingApprovalReview ?? null;

    const defaultApprovalPolicy: ApprovalPolicy = {
      reviewWindows: ["12:30", "18:30"],
      batchThreshold: 5,
      allowUrgentInteractive: false,
      urgentCooldownSecs: 300,
      thresholdCooldownSecs: 1800,
      proposalTtlSecs: 259200,
      lastUrgentPromptEpoch: null,
      lastTriggeredWindowKey: null,
      lastThresholdPromptEpoch: null,
      updatedAt: 0,
      ...options.approvalPolicy,
    };

    this.approvalPolicy = {
      ...defaultApprovalPolicy,
      reviewWindows: [...defaultApprovalPolicy.reviewWindows],
    };
    this.auditLogs = (
      options.auditLogs ?? [
        {
          id: "aud-mock-1",
          actor: "mcp_client",
          action: "mcp.classify_messages",
          affectedCount: 3,
          osAuthVerified: false,
          detailJson: JSON.stringify({
            categoryId: "newsletter",
            messageIds: ["msg-newsletter-1", "msg-newsletter-2", "msg-newsletter-3"],
          }),
          undoToken: "undo-mock-classify-1",
          undoneAt: null,
          createdAt: minutesAgoIso(18),
          canUndo: true,
        },
        {
          id: "aud-mock-2",
          actor: "mcp_client",
          action: "mcp.archive_messages",
          affectedCount: 2,
          osAuthVerified: false,
          detailJson: JSON.stringify({
            affectedCount: 2,
            reason: "归档过期推广通知",
          }),
          undoToken: "undo-mock-archive-2",
          undoneAt: null,
          createdAt: minutesAgoIso(65),
          canUndo: true,
        },
        {
          id: "aud-mock-3",
          actor: "gui_user",
          action: "expunge_messages",
          affectedCount: 4,
          osAuthVerified: true,
          detailJson: JSON.stringify({
            proposalId: "prop-done-0",
            status: "executed",
          }),
          undoToken: null,
          undoneAt: null,
          createdAt: minutesAgoIso(240),
          canUndo: false,
        },
      ]
    ).map((item) => ({ ...item }));
    this.osNotificationPermissionStatus = options.osNotificationPermissionStatus ?? "granted";

    for (const draft of options.outboundReplies ?? []) {
      this.outboundReplies.set(draft.replyId, { ...draft });
    }

    this.digestBatches = Object.fromEntries(
      Object.entries(options.digestBatches ?? {}).map(([batchId, items]) => [
        batchId,
        items.map((item) => ({ ...item })),
      ]),
    );
    this.failMethods = { ...options.failMethods };
    this.folderSyncDelayMs = options.folderSyncDelayMs ?? 30;
    this.folderSyncDeferred = options.folderSyncDeferred ?? false;
    this.folderSyncFailures = { ...options.folderSyncFailures };
    this.folderSyncLazyMessages = Object.fromEntries(
      Object.entries(options.folderSyncLazyMessages ?? {}).map(([key, items]) => [
        key,
        (items ?? []).map((item) => cloneMessageDetail(item)),
      ]),
    );
    this.folderSyncStates = options.folderSyncStates
      ? options.folderSyncStates.map((state) => ({ ...state }))
      : this.accounts.flatMap((account) =>
          (["inbox", "archive", "spam", "trash"] as const).map((folderRole) => ({
            accountId: account.id,
            folderRole,
            initialSyncCompleted: true,
            hasMoreRemote: false,
            backfillOldestUid: null,
          })),
        );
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
        unreadByAccount.set(message.accountId, (unreadByAccount.get(message.accountId) ?? 0) + 1);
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

  async createCategory(input: CreateCategoryInput): Promise<CategorySummary> {
    await wait(this.delayMs);
    this.maybeThrow("createCategory");
    const name = input.name.trim();

    if (!name) {
      throw new Error("分类名称不能为空");
    }

    const baseSlug =
      name
        .toLowerCase()
        .replace(/[^a-z0-9]+/g, "-")
        .replace(/^-|-$/g, "") || `cat-${Date.now()}`;

    const candidateId = input.id?.trim() || baseSlug;

    if (this.categories.some((cat) => cat.id === candidateId)) {
      throw new Error("该分类已存在");
    }

    const created: CategorySummary = {
      id: candidateId,
      name,
      descriptionPrompt: input.descriptionPrompt?.trim() ?? "",
      defaultUrgency: input.defaultUrgency,
      defaultMerge: input.defaultMerge ?? false,
      colorToken: input.colorToken?.trim() || "sky",
      isBuiltin: false,
      sortOrder: input.sortOrder ?? this.categories.length,
      unreadCount: 0,
      totalCount: 0,
    };

    this.categories = [...this.categories, created];

    return { ...created };
  }

  async updateCategory(input: UpdateCategoryInput): Promise<CategorySummary> {
    await wait(this.delayMs);
    this.maybeThrow("updateCategory");
    const idx = this.categories.findIndex((c) => c.id === input.categoryId);

    if (idx < 0) {
      throw new Error("未找到指定分类");
    }

    const current = this.categories[idx]!;

    const updated: CategorySummary = {
      ...current,
      name: input.name?.trim() || current.name,
      descriptionPrompt:
        input.descriptionPrompt !== undefined && input.descriptionPrompt !== null
          ? input.descriptionPrompt.trim()
          : current.descriptionPrompt,
      defaultUrgency: input.defaultUrgency ?? current.defaultUrgency,
      defaultMerge:
        input.defaultMerge !== undefined && input.defaultMerge !== null
          ? input.defaultMerge
          : current.defaultMerge,
      colorToken: input.colorToken?.trim() || current.colorToken,
      sortOrder:
        input.sortOrder !== undefined && input.sortOrder !== null
          ? input.sortOrder
          : current.sortOrder,
    };

    this.categories = [
      ...this.categories.slice(0, idx),
      updated,
      ...this.categories.slice(idx + 1),
    ];

    return { ...updated };
  }

  async deleteCategory(input: DeleteCategoryInput): Promise<DeleteCategoryResult> {
    await wait(this.delayMs);
    this.maybeThrow("deleteCategory");

    if (this.categories.length <= 1) {
      throw new Error("至少保留一个分类");
    }

    const targetIdx = this.categories.findIndex((c) => c.id === input.categoryId);

    if (targetIdx < 0) {
      throw new Error("未找到指定分类");
    }

    const remaining = this.categories.filter((c) => c.id !== input.categoryId);

    const fallback =
      (input.fallbackCategoryId
        ? remaining.find((c) => c.id === input.fallbackCategoryId)
        : undefined) ??
      remaining.find((c) => c.id === "work") ??
      remaining[0]!;

    let reassigned = 0;

    const reassign = (items: MessageDetail[]) =>
      items.map((msg) => {
        if (msg.categoryId === input.categoryId) {
          reassigned += 1;

          return { ...msg, categoryId: fallback.id };
        }

        return msg;
      });

    this.messages = reassign(this.messages);
    this.archivedMessages = reassign(this.archivedMessages);
    this.trashedMessages = reassign(this.trashedMessages);
    this.spamMessages = reassign(this.spamMessages);
    this.categories = remaining;
    this.recalculateUnreadCounts();

    return {
      deleted: true,
      categoryId: input.categoryId,
      fallbackCategoryId: fallback.id,
      reassignedMessageCount: reassigned,
    };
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

    const maskedPreview = maskMockSecretPreview(input.secret);
    this.credentialSecrets.set(id, input.secret);

    const summary: CredentialSummary = {
      id,
      label,
      kind: input.kind,
      accountOrProvider,
      updatedAt: new Date().toISOString(),
      configured: true,
      maskedPreview,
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
    this.credentialSecrets.delete(targetId);

    return { deleted: this.credentials.length < prevLength };
  }

  async copyCredentialSecret(
    input: CopyCredentialSecretInput,
  ): Promise<CopyCredentialSecretResult> {
    await wait(this.delayMs);
    this.maybeThrow("copyCredentialSecret");
    const id = input.id.trim();
    const cred = this.credentials.find((item) => item.id === id);

    if (!cred) {
      return { copied: false, maskedPreview: null };
    }

    const secret = this.credentialSecrets.get(id) ?? cred.maskedPreview ?? `secret-${id}`;

    if (
      typeof navigator !== "undefined" &&
      navigator.clipboard &&
      "writeText" in navigator.clipboard
    ) {
      try {
        await navigator.clipboard.writeText(secret);
      } catch {
        // Ignore browser clipboard permission denials in mock mode.
      }
    }

    return {
      copied: true,
      maskedPreview: cred.maskedPreview ?? maskMockSecretPreview(secret),
    };
  }

  async detectMailProvider(input: DetectMailProviderInput): Promise<ProviderDetection> {
    await wait(this.delayMs);
    this.maybeThrow("detectMailProvider");

    return detectMockMailProvider(input.email, input.providerId);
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

    const detected = detectMockMailProvider(email);
    const providerId = (input.providerId?.trim() || detected.providerId).toLowerCase();
    const imapHost = (input.imapHost?.trim() || detected.imapHost).toLowerCase();
    const imapPort = input.imapPort && input.imapPort > 0 ? input.imapPort : detected.imapPort;
    const smtpHost = (input.smtpHost?.trim() || detected.smtpHost).toLowerCase();
    const smtpPort = input.smtpPort && input.smtpPort > 0 ? input.smtpPort : detected.smtpPort;

    const duplicate = this.accounts.some(
      (account) =>
        account.email.toLowerCase() === email &&
        account.providerId.toLowerCase() === providerId &&
        (account.imapHost?.toLowerCase() ??
          detectMockMailProvider(account.email).imapHost.toLowerCase()) === imapHost,
    );

    if (duplicate) {
      throw new Error(`邮箱账号 ${email}（${providerId} / ${imapHost}）已存在，请勿重复添加`);
    }

    const sanitizedSlug = `${email}-${providerId}`
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-+|-+$/g, "")
      .slice(0, 32);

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
      authMode: input.authMode,
      imapHost,
      imapPort,
      smtpHost,
      smtpPort,
    };

    this.accounts = [...this.accounts, created];
    this.daemonStatus = {
      ...this.daemonStatus,
      activeAccounts: this.accounts.length,
    };

    return { ...created };
  }

  async triggerAccountSync(input: TriggerAccountSyncInput = {}): Promise<TriggerAccountSyncResult> {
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
            folderRole: "inbox",
            isRead: false,
            isStarred: false,
            receivedAt: nowIso,
            bodyText: [
              `您的邮箱账号 ${account.email} 已完成首次 IMAP 同步连接。`,
              detected.requiresRfc2971Id
                ? "已启用 RFC 2971 IMAP ID 兼容握手，确保网易邮局稳定收信。"
                : "所有后续邮件将由后台自动静默同步并建立本地索引。",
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

    const errors = targetAccountId
      ? this.syncErrors.filter((err) => err.accountId === targetAccountId)
      : this.syncErrors.map((err) => ({ ...err }));

    if (input.folderRole && this.daemonEventListeners.size > 0) {
      const targetRole = input.folderRole;

      for (const account of targetAccounts) {
        this.emitDaemonEvent({
          event: "folderSyncStateChanged",
          accountId: account.id,
          folderRole: targetRole,
          phase: "started",
          error: null,
        });

        if (!this.folderSyncDeferred) {
          const timer = setTimeout(() => {
            this.pendingFolderSyncTimers.delete(timer);

            const failure =
              this.folderSyncFailures[`${account.id}:${targetRole}`] ??
              this.folderSyncFailures[targetRole];

            if (failure) {
              this.emitDaemonEvent({
                event: "folderSyncStateChanged",
                accountId: account.id,
                folderRole: targetRole,
                phase: "failed",
                error: failure,
              });

              return;
            }

            this.applyFolderSyncCompletion([account], targetRole, Boolean(input.fetchOlder));
            this.emitDaemonEvent({
              event: "folderSyncStateChanged",
              accountId: account.id,
              folderRole: targetRole,
              phase: "completed",
              error: null,
            });
          }, this.folderSyncDelayMs);

          this.pendingFolderSyncTimers.add(timer);
        }
      }

      return {
        syncedAccounts: 0,
        fetchedMessages: 0,
        errors,
        acceptedAccounts: targetAccounts.map((acc) => acc.id),
        inProgressAccounts: [],
      };
    }

    if (input.folderRole) {
      this.applyFolderSyncCompletion(targetAccounts, input.folderRole, Boolean(input.fetchOlder));
    }

    return {
      syncedAccounts: targetAccounts.length,
      fetchedMessages,
      errors,
      acceptedAccounts: targetAccounts.map((acc) => acc.id),
      inProgressAccounts: [],
    };
  }

  async resetMessageCache(input: ResetMessageCacheInput = {}): Promise<ResetMessageCacheResult> {
    const sync = await this.triggerAccountSync(
      input.accountId ? { accountId: input.accountId } : {},
    );

    return {
      clearedCheckpoints: Math.max(1, sync.syncedAccounts),
      sync,
    };
  }

  subscribeDaemonEvents(handler: (event: { payload: DaemonEventPayload }) => void): () => void {
    this.daemonEventListeners.add(handler);

    return () => {
      this.daemonEventListeners.delete(handler);

      if (this.daemonEventListeners.size === 0) {
        for (const timer of this.pendingFolderSyncTimers) {
          clearTimeout(timer);
        }

        this.pendingFolderSyncTimers.clear();
      }
    };
  }

  emitDaemonEvent(payload: DaemonEventPayload): void {
    for (const handler of Array.from(this.daemonEventListeners)) {
      handler({ payload });
    }
  }

  private applyFolderSyncCompletion(
    targetAccounts: AccountSummary[],
    targetRole: NonNullable<TriggerAccountSyncInput["folderRole"]>,
    fetchOlder: boolean,
  ): void {
    for (const account of targetAccounts) {
      const existingIdx = this.folderSyncStates.findIndex(
        (state) => state.accountId === account.id && state.folderRole === targetRole,
      );

      if (existingIdx >= 0) {
        const existing = this.folderSyncStates[existingIdx]!;
        this.folderSyncStates[existingIdx] = {
          ...existing,
          initialSyncCompleted: true,
          hasMoreRemote: fetchOlder ? false : existing.hasMoreRemote,
        };
      } else {
        this.folderSyncStates.push({
          accountId: account.id,
          folderRole: targetRole,
          initialSyncCompleted: true,
          hasMoreRemote: false,
          backfillOldestUid: null,
        });
      }

      const key = `${account.id}:${targetRole}`;

      const lazyItems =
        this.folderSyncLazyMessages[key] ?? this.folderSyncLazyMessages[targetRole] ?? [];

      const matchingItems = lazyItems.filter((item) => item.accountId === account.id);

      if (matchingItems.length > 0) {
        const injectIntoPool = (pool: MessageDetail[]) => {
          const existingIds = new Set(pool.map((item) => item.id));

          const additions = matchingItems
            .filter((item) => !existingIds.has(item.id))
            .map((item) => cloneMessageDetail({ ...item, folderRole: targetRole }));

          return additions.length > 0 ? [...additions, ...pool] : pool;
        };

        if (targetRole === "archive") {
          this.archivedMessages = injectIntoPool(this.archivedMessages);
        } else if (targetRole === "spam") {
          this.spamMessages = injectIntoPool(this.spamMessages);
        } else if (targetRole === "trash") {
          this.trashedMessages = injectIntoPool(this.trashedMessages);
        } else if (targetRole === "inbox") {
          this.messages = injectIntoPool(this.messages);
          this.recalculateUnreadCounts();
        }
      }
    }
  }

  private getFolderMessagePool(folderRole: ListMessagesInput["folderRole"]): MessageDetail[] {
    const resolvedRole = folderRole ?? "inbox";

    switch (resolvedRole) {
      case "inbox":
        return this.messages;
      case "archive":
        return this.archivedMessages;
      case "trash":
        return this.trashedMessages;
      case "spam":
        return this.spamMessages;
      case "starred":
        return [...this.messages, ...this.archivedMessages]
          .filter((message) => message.isStarred)
          .sort((a, b) => new Date(b.receivedAt).getTime() - new Date(a.receivedAt).getTime());
      case "all":
        return [...this.messages, ...this.archivedMessages]
          .filter((message) => {
            const folderRole: string = message.folderRole;

            return (
              message.folderRole !== "trash" &&
              message.folderRole !== "spam" &&
              folderRole !== "expunged"
            );
          })
          .sort((a, b) => new Date(b.receivedAt).getTime() - new Date(a.receivedAt).getTime());
    }
  }

  async listMessages(input: ListMessagesInput = {}): Promise<ListMessagesResult> {
    await wait(this.delayMs);
    this.maybeThrow("listMessages");

    const scopedAccountId = normalizeMockAccountId(input.accountId);
    const pool = this.getFolderMessagePool(input.folderRole);

    const filtered = pool.filter((message) => {
      if (scopedAccountId && message.accountId !== scopedAccountId) {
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

    if (input.cursor != null && offset > 0) {
      throw new Error("cannot specify both cursor and non-zero offset");
    }

    const decodedCursor = input.cursor != null ? decodeMockMessageCursor(input.cursor) : null;

    const sorted = [...filtered].sort((a, b) => {
      const tsDiff = (Date.parse(b.receivedAt) || 0) - (Date.parse(a.receivedAt) || 0);

      if (tsDiff !== 0) {
        return tsDiff;
      }

      return b.id < a.id ? -1 : b.id > a.id ? 1 : 0;
    });

    const limit = Math.max(1, input.limit ?? 40);
    let slice: MessageDetail[];
    let hasMore: boolean;

    if (decodedCursor) {
      const afterCursor = sorted.filter((msg) => {
        const ts = Date.parse(msg.receivedAt) || 0;

        return ts < decodedCursor.ts || (ts === decodedCursor.ts && msg.id < decodedCursor.id);
      });

      slice = afterCursor.slice(0, limit);
      hasMore = afterCursor.length > slice.length;
    } else {
      slice = sorted.slice(offset, offset + limit);
      hasMore = offset + slice.length < sorted.length;
    }

    const last = slice.length > 0 ? slice[slice.length - 1] : undefined;

    const nextCursor =
      hasMore && last ? encodeMockMessageCursor(Date.parse(last.receivedAt) || 0, last.id) : null;

    return {
      items: slice.map(toMessageSummary),
      total: sorted.length,
      hasMore,
      nextCursor,
    };
  }

  async searchMessages(input: SearchMessagesInput): Promise<MessageSearchHit[]> {
    await wait(this.delayMs);
    this.maybeThrow("searchMessages");

    const rawQuery = input.query.trim().toLowerCase();

    if (!rawQuery) {
      return [];
    }

    const scopedAccountId = normalizeMockAccountId(input.accountId);
    const tokens = rawQuery.split(/\s+/).filter(Boolean);
    const limit = Math.max(1, input.limit ?? 20);

    const matched = this.messages.filter((message) => {
      if (scopedAccountId && message.accountId !== scopedAccountId) {
        return false;
      }

      if (input.categoryId && message.categoryId !== input.categoryId) {
        return false;
      }

      const haystack = [
        message.fromName ?? "",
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

    const found =
      this.messages.find((message) => message.id === input.messageId) ??
      this.archivedMessages.find((message) => message.id === input.messageId) ??
      this.spamMessages.find((message) => message.id === input.messageId) ??
      this.trashedMessages.find((message) => message.id === input.messageId) ??
      this.sentMessages.find((message) => message.id === input.messageId);

    if (!found) {
      throw new Error(`未找到邮件详情（ID: ${input.messageId}）`);
    }

    return cloneMessageDetail(found);
  }

  async markMessageRead(input: MarkMessageReadInput): Promise<MarkMessageReadResult> {
    await wait(this.delayMs);
    this.maybeThrow("markMessageRead");

    let updated = false;

    const updatePool = (pool: MessageDetail[]): MessageDetail[] =>
      pool.map((message) => {
        if (message.id !== input.messageId) {
          return message;
        }

        updated = true;

        if (message.isRead === input.isRead) {
          return message;
        }

        return { ...message, isRead: input.isRead };
      });

    this.messages = updatePool(this.messages);

    if (!updated) {
      this.archivedMessages = updatePool(this.archivedMessages);
    }

    if (!updated) {
      this.spamMessages = updatePool(this.spamMessages);
    }

    if (!updated) {
      this.trashedMessages = updatePool(this.trashedMessages);
    }

    if (!updated) {
      return { updated: false };
    }

    this.recalculateUnreadCounts();

    return { updated: true };
  }

  async getAiConfig(): Promise<AiEngineConfig> {
    await wait(this.delayMs);
    this.maybeThrow("getAiConfig");

    return cloneAiEngineConfig(this.aiConfig);
  }

  async saveAiConfig(input: SaveAiConfigInput): Promise<AiEngineConfig> {
    await wait(this.delayMs);
    this.maybeThrow("saveAiConfig");

    const clampedThreshold = Math.min(
      1,
      Math.max(
        0,
        Number.isFinite(input.decisionSlot.confidenceThreshold)
          ? input.decisionSlot.confidenceThreshold
          : 0.75,
      ),
    );

    const sanitizedExtraArgs = input.generativeSlot.cliExtraArgs
      .map((arg) => arg.trim())
      .filter((arg) => arg.length > 0);

    if (input.generativeSlot.provider === "aiCli") {
      const forbiddenModelFlag = sanitizedExtraArgs.find((arg) => {
        const lower = arg.toLowerCase();

        return (
          arg === "-m" ||
          arg.startsWith("-m=") ||
          lower === "--model" ||
          lower.startsWith("--model=")
        );
      });

      if (forbiddenModelFlag) {
        throw new Error(
          "generativeSlot.cliExtraArgs must not include --model or -m; configure the model in generativeSlot.model instead.",
        );
      }
    }

    if (input.generativeSlot.provider === "localLlm") {
      const targetModel = input.generativeSlot.model.trim();
      const tier = mockLocalLlmTierFromModelId(targetModel);

      const isInstalled =
        this.mockLocalLlmStatus.installed &&
        tier !== null &&
        this.mockLocalLlmStatus.installedTiers.includes(tier);

      if (!isInstalled) {
        const nonGenerativeOnlyChange =
          JSON.stringify(this.aiConfig.generativeSlot) === JSON.stringify(input.generativeSlot) &&
          (JSON.stringify(this.aiConfig.decisionSlot) !== JSON.stringify(input.decisionSlot) ||
            this.aiConfig.globalPreferencePrompt !== input.globalPreferencePrompt ||
            Boolean(this.aiConfig.otpBypassSilent) !== Boolean(input.otpBypassSilent));

        if (!nonGenerativeOnlyChange) {
          throw new Error("内置本地模型尚未下载，请先下载一档模型后再启用该预设。");
        }
      } else {
        this.mockLocalLlmStatus = {
          ...this.mockLocalLlmStatus,
          activeTier: tier,
          modelName: targetModel,
        };
      }
    } else {
      this.mockLocalLlmStatus = {
        ...this.mockLocalLlmStatus,
        activeTier: null,
        running: false,
      };
    }

    const nextConfig: AiEngineConfig = {
      decisionSlot: {
        enabled: input.decisionSlot.provider !== "disabled" && input.decisionSlot.enabled,
        provider: input.decisionSlot.provider,
        endpoint: input.decisionSlot.endpoint.trim(),
        model: input.decisionSlot.model.trim(),
        credentialId: input.decisionSlot.credentialId?.trim() || null,
        confidenceThreshold: Math.round(clampedThreshold * 100) / 100,
      },
      generativeSlot: {
        provider: input.generativeSlot.provider,
        endpoint: input.generativeSlot.endpoint.trim(),
        model: input.generativeSlot.model.trim(),
        credentialId: input.generativeSlot.credentialId?.trim() || null,
        cliPreset: input.generativeSlot.cliPreset,
        cliCommand: input.generativeSlot.cliCommand?.trim() || null,
        cliExtraArgs: sanitizedExtraArgs,
      },
      globalPreferencePrompt: input.globalPreferencePrompt,
      otpBypassSilent: Boolean(input.otpBypassSilent),
    };

    const prevGlobalPrompt = this.aiConfig.globalPreferencePrompt.trim();
    const nextGlobalPrompt = input.globalPreferencePrompt.trim();
    this.aiConfig = cloneAiEngineConfig(nextConfig);

    if (nextGlobalPrompt !== prevGlobalPrompt) {
      if (nextGlobalPrompt.length === 0) {
        this.activeProfile = null;
      } else {
        const nextVersion = (this.activeProfile?.version ?? 0) + 1;
        this.activeProfile = {
          id: `profile-v${nextVersion}`,
          version: nextVersion,
          promptText: nextGlobalPrompt,
          tokenCount: estimateMockProfileTokens(nextGlobalPrompt),
          sourceRunId: null,
          createdAt: new Date().toISOString(),
        };
      }
    }

    this.notificationPolicy = {
      ...this.notificationPolicy,
      otpBypassSilent: nextConfig.otpBypassSilent,
    };
    this.aiRoutingStatus = buildRoutingSummaryFromConfig(this.aiRoutingStatus, nextConfig);

    return cloneAiEngineConfig(this.aiConfig);
  }

  async probeAiSlot(input: ProbeAiSlotInput): Promise<AiProbeResult> {
    await wait(this.delayMs);
    this.maybeThrow("probeAiSlot");

    const overrideModel = input.modelOverride?.trim() || "";

    if (input.slot === "decision") {
      const slot = this.aiConfig.decisionSlot;

      if (!slot.enabled || slot.provider === "disabled") {
        return {
          ok: false,
          slot: "decision",
          provider: slot.provider,
          model: overrideModel || slot.model,
          latencyMs: 0,
          message: "DecisionSlot 当前处于关闭状态，请先启用 Laya 本地或 Jev API。",
          availableModels: [],
        };
      }

      if (slot.provider === "layaLocal") {
        const models = ["laya-triage-1.5b-q4", "laya-triage-3b-mlx", "laya-tiny-0.6b"];
        const resolvedModel = overrideModel || slot.model || models[0]!;

        return {
          ok: true,
          slot: "decision",
          provider: "layaLocal",
          model: resolvedModel,
          latencyMs: 18,
          message: "Laya 本地 Sidecar 握手成功，结构化分类推理就绪（正文不出本机）。",
          availableModels: models,
        };
      }

      const models = ["jev-classify-v2", "jev-fast-mini", "jev-pro-guard"];
      const resolvedModel = overrideModel || slot.model || models[0]!;

      return {
        ok: true,
        slot: "decision",
        provider: "jevApi",
        model: resolvedModel,
        latencyMs: 64,
        message: "Jev 快速决策接口响应正常，已完成 JSON Schema 探针校验。",
        availableModels: models,
      };
    }

    const gen = this.aiConfig.generativeSlot;

    switch (gen.provider) {
      case "openai": {
        const models = ["gpt-4.1-mini", "gpt-4.1", "gpt-4o-mini"];
        const resolvedModel = overrideModel || gen.model || models[0]!;

        return {
          ok: true,
          slot: "generative",
          provider: "openai",
          model: resolvedModel,
          latencyMs: 142,
          message: "OpenAI API 连通性探针通过，已拉取可用模型列表。",
          availableModels: models,
        };
      }

      case "anthropic": {
        const models = ["claude-sonnet-4-5", "claude-haiku-4-5", "claude-opus-4-1"];
        const resolvedModel = overrideModel || gen.model || models[0]!;

        return {
          ok: true,
          slot: "generative",
          provider: "anthropic",
          model: resolvedModel,
          latencyMs: 168,
          message: "Anthropic Messages API 探针通过，模型可用。",
          availableModels: models,
        };
      }

      case "openaiCompatible": {
        const models = ["deepseek-chat", "qwen-plus", "glm-4-air"];
        const resolvedModel = overrideModel || gen.model || models[0]!;

        return {
          ok: true,
          slot: "generative",
          provider: "openaiCompatible",
          model: resolvedModel,
          latencyMs: 118,
          message: "OpenAI 兼容端点探针通过，支持结构化输出。",
          availableModels: models,
        };
      }

      case "ollama": {
        const models = ["qwen2.5:7b", "llama3.2:3b", "gemma3:4b"];
        const resolvedModel = overrideModel || gen.model || models[0]!;

        return {
          ok: true,
          slot: "generative",
          provider: "ollama",
          model: resolvedModel,
          latencyMs: 34,
          message: "Ollama 本地守护服务响应正常，已发现 3 个本地模型。",
          availableModels: models,
        };
      }

      case "localLlm": {
        const installedModels = this.mockLocalLlmStatus.installedTiers.map(mockLocalLlmModelId);

        if (!this.mockLocalLlmStatus.installed || installedModels.length === 0) {
          return {
            ok: false,
            slot: "generative",
            provider: "localLlm",
            model: overrideModel || gen.model,
            latencyMs: 0,
            message: "内置本地模型尚未下载，请先下载一档模型后再测试或启用",
            availableModels: [],
          };
        }

        const resolvedModel = overrideModel || gen.model || installedModels[0]!;

        return {
          ok: true,
          slot: "generative",
          provider: "localLlm",
          model: resolvedModel,
          latencyMs: 210,
          message: "内置本地模型 (llama-server) 就绪，结构化输出与摘要正常。",
          availableModels: installedModels,
        };
      }

      case "aiCli": {
        const presetLabel = gen.cliPreset ?? "custom";
        const commandLabel = gen.cliCommand || presetLabel;

        const models =
          presetLabel === "agy"
            ? ["gemini-2.5-flash", "gemini-2.5-pro", "claude-sonnet-4"]
            : presetLabel === "pi"
              ? ["pi/default", "claude-sonnet-4", "gpt-4.1-mini"]
              : presetLabel === "codex"
                ? ["o4-mini", "gpt-5-codex", "o3"]
                : [];

        return {
          ok: true,
          slot: "generative",
          provider: "aiCli",
          model: overrideModel || models[0] || commandLabel,
          latencyMs: 92,
          message: `本地 AI CLI（${commandLabel}）可执行文件检测通过。`,
          availableModels: models.length > 0 ? models : [commandLabel],
        };
      }
    }
  }

  async getAcpConfig(): Promise<AcpConfig> {
    await wait(this.delayMs);
    this.maybeThrow("getAcpConfig");

    return cloneMockAcpConfig(this.acpConfig);
  }

  async saveAcpConfig(input: SaveAcpConfigInput): Promise<AcpConfig> {
    await wait(this.delayMs);
    this.maybeThrow("saveAcpConfig");
    const command = input.command.trim();

    if (input.enabled && input.agentPreset === "custom" && !command) {
      throw new Error("启用自定义 ACP 时必须填写 Agent 命令");
    }

    const next: AcpConfig = {
      enabled: Boolean(input.enabled),
      agentPreset: input.agentPreset,
      command,
      args: input.args.map((a) => a.trim()).filter(Boolean),
      workingDir: input.workingDir?.trim() || null,
      model: input.model?.trim() || null,
      permissionPolicy: input.permissionPolicy ?? "denyAll",
      systemPrompt: input.systemPrompt,
      forwardAnalyzedNotifications: Boolean(input.forwardAnalyzedNotifications),
      forwardEveryMessageUpdate: Boolean(input.forwardEveryMessageUpdate),
      allowVerificationCodes: Boolean(input.allowVerificationCodes),
    };

    this.acpConfig = cloneMockAcpConfig(next);

    return cloneMockAcpConfig(next);
  }

  async probeAcpConnection(input: ProbeAcpConnectionInput = {}): Promise<ProbeAcpConnectionResult> {
    await wait(this.delayMs);
    this.maybeThrow("probeAcpConnection");
    const cfg = input.config ?? this.acpConfig;
    const command = cfg.command.trim();

    if (!command) {
      return {
        ok: false,
        agentName: null,
        agentVersion: null,
        protocolVersion: null,
        latencyMs: 0,
        message: "ACP 命令为空，无法探测连接。",
        authenticated: false,
        authMethods: [],
        resolvedCommand: null,
      };
    }

    const authMethods =
      cfg.agentPreset === "agy"
        ? [
            {
              id: "oauth-personal",
              name: "Log in with Google",
              description: "Log in with your Google account",
            },
            {
              id: "gemini-api-key",
              name: "Gemini API key",
              description: "Use an API key with Gemini Developer API",
            },
          ]
        : [];

    return {
      ok: true,
      agentName: `${cfg.agentPreset} (${command})`,
      agentVersion: "1.0.0-mock",
      protocolVersion: "1",
      latencyMs: 42,
      message: `ACP 握手成功（${command}）。`,
      authenticated: true,
      authMethods,
      resolvedCommand: command,
    };
  }

  async listAiModels(input: ListAiModelsInput): Promise<ListAiModelsResult> {
    await wait(this.delayMs);
    this.maybeThrow("listAiModels");

    if (input.provider === "aiCli") {
      const preset = input.cliPreset ?? "custom";

      const cliModels = new Map<string, string[]>(
        Object.entries({
          agy: ["gemini-2.5-flash", "gemini-2.5-pro", "claude-sonnet-4"],
          pi: ["pi/default", "claude-sonnet-4", "gpt-4.1-mini"],
          codex: ["o4-mini", "gpt-5-codex", "o3"],
          custom: [],
        }),
      );

      const models = cliModels.get(preset) ?? [];

      const modelItems = models.map((id) => ({
        id,
        label: id,
        provider: "aiCli",
      }));

      return {
        models,
        latencyMs: 42,
        modelItems,
        note:
          preset === "custom"
            ? "自定义 CLI 工具不支持自动枚举模型列表，请留空使用工具默认模型或手动输入。"
            : null,
      };
    }

    if (!input.endpoint.trim()) {
      throw new Error("API Base URL 不能为空");
    }

    const byProvider = new Map<string, string[]>(
      Object.entries({
        openai: ["gpt-4.1-mini", "gpt-4.1", "gpt-4o-mini"],
        anthropic: ["claude-3-5-sonnet-latest", "claude-3-7-sonnet-latest"],
        openaiCompatible: ["mimo-v2.6-flash", "gpt-4.1-mini", "deepseek-chat", "qwen-plus"],
        ollama: ["qwen2.5:7b-instruct", "llama3.1:8b"],
        localLlm: this.mockLocalLlmStatus.installedTiers.map(mockLocalLlmModelId),
        jevApi: ["gpt-4.1-nano", "qwen-turbo-latest"],
        layaLocal: ["laya-modernbert-email-v1"],
      }),
    );

    const models = byProvider.get(input.provider) ?? ["gpt-4.1-mini"];

    return {
      models,
      latencyMs: 36,
      modelItems: models.map((id) => ({
        id,
        label: id,
        provider: input.provider,
      })),
      note: null,
    };
  }

  async authenticateAcpAgent(input: AuthenticateAcpInput): Promise<AuthenticateAcpResult> {
    await wait(this.delayMs);
    this.maybeThrow("authenticateAcpAgent");

    if (!input.methodId.trim()) {
      return {
        ok: false,
        authenticated: false,
        methodId: "",
        message: "请选择认证方式",
      };
    }

    return {
      ok: true,
      authenticated: true,
      methodId: input.methodId.trim(),
      message: `ACP 登录成功（${input.methodId.trim()}）。`,
    };
  }

  async launchAiCliLogin(input: LaunchAiCliLoginInput): Promise<LaunchAiCliLoginResult> {
    await wait(this.delayMs);
    this.maybeThrow("launchAiCliLogin");

    if (input.authMethodId?.trim()) {
      return {
        ok: true,
        authenticated: true,
        launchedTerminal: false,
        loginCommand: null,
        message: `登录鉴权成功（${input.authMethodId.trim()}）`,
      };
    }

    const bin = input.commandOverride?.trim() || input.specId.trim() || "cli";
    const loginCommand = `${bin} login`;

    return {
      ok: true,
      authenticated: false,
      launchedTerminal: true,
      loginCommand,
      message: `已在终端发起 \`${loginCommand}\`，完成登录后请点击重新检测`,
    };
  }

  async detectLocalAiTools(): Promise<DetectLocalAiToolsResult> {
    await wait(this.delayMs);
    this.maybeThrow("detectLocalAiTools");

    return {
      cliTools: [
        {
          specId: "agy",
          displayName: "Antigravity CLI",
          status: "installed",
          path: "/usr/local/bin/agy",
          version: "agy 1.5.25",
          defaultCommand: "agy",
        },
        {
          specId: "codex",
          displayName: "Codex CLI",
          status: "installed",
          path: "/usr/local/bin/codex",
          version: "codex 0.1.0",
          defaultCommand: "codex",
        },
        {
          specId: "claude",
          displayName: "Claude Code",
          status: "installed",
          path: "/usr/local/bin/claude",
          version: "claude 1.0.0",
          defaultCommand: "claude",
        },
      ],
      acpAgents: [
        {
          specId: "agy",
          displayName: "Antigravity CLI",
          status: "installed",
          path: "/usr/local/bin/agy",
          version: "agy 1.5.25",
          defaultCommand: "agy",
        },
        {
          specId: "codex",
          displayName: "Codex CLI",
          status: "installed",
          path: "/usr/local/bin/codex-acp",
          version: "codex-acp 0.1.0",
          defaultCommand: "codex-acp",
        },
        {
          specId: "claude",
          displayName: "Claude Code ACP",
          status: "needsAdapter",
          path: "/usr/local/bin/claude",
          adapterHint: "npx -y @agentclientprotocol/claude-agent-acp",
          defaultCommand: "claude-agent-acp",
        },
      ],
    };
  }

  async listAcpModels(input: ListAcpModelsInput = {}): Promise<ListAiModelsResult> {
    await wait(this.delayMs);
    this.maybeThrow("listAcpModels");
    const cfg = input.config ?? this.acpConfig;

    const byPreset = new Map<string, string[]>(
      Object.entries({
        agy: ["gemini-2.5-flash", "gemini-2.5-pro", "claude-sonnet-4"],
        codex: ["o4-mini", "gpt-5-codex", "o3"],
        claude: ["claude-sonnet-4", "claude-opus-4", "claude-3-7-sonnet"],
      }),
    );

    const models = byPreset.get(cfg.agentPreset) ?? [];

    return {
      models,
      latencyMs: 48,
      modelItems: models.map((id) => ({
        id,
        label: id,
        provider: cfg.agentPreset,
      })),
      note:
        models.length === 0
          ? "当前 ACP Agent 未通过会话配置声明可选模型，留空将使用 Agent 默认模型。"
          : null,
    };
  }

  async sendAcpTestEvent(input: SendAcpTestEventInput = {}): Promise<SendAcpTestEventResult> {
    await wait(this.delayMs);
    this.maybeThrow("sendAcpTestEvent");
    const cfg = input.config ?? this.acpConfig;
    const command = cfg.command.trim() || cfg.agentPreset;

    if (!command || command === "custom") {
      return {
        ok: false,
        outputText: "",
        latencyMs: 0,
        message: "请先配置有效的 ACP Agent 命令。",
      };
    }

    const modelNote = cfg.model?.trim() ? ` / ${cfg.model.trim()}` : "";
    const policyNote = cfg.permissionPolicy ?? "denyAll";

    return {
      ok: true,
      outputText: `[${command}${modelNote} | ${policyNote}] 已收到测试邮件事件并完成响应。`,
      latencyMs: 118,
      message: `ACP 测试事件已在 118ms 内收到响应。`,
    };
  }

  async listRules(): Promise<RuleListResponse> {
    await wait(this.delayMs);
    this.maybeThrow("listRules");

    return {
      hardRules: this.hardRules.map((rule) => ({ ...rule })),
      correctionMemories: this.correctionMemories.map((memory) => ({ ...memory })),
    };
  }

  async markMessageTriage(input: MarkMessageTriageInput): Promise<TriageMarkResult> {
    await wait(this.delayMs);
    this.maybeThrow("markMessageTriage");

    const targetIndex = this.messages.findIndex((msg) => msg.id === input.messageId);

    if (targetIndex < 0) {
      throw new Error(`未找到目标邮件（ID: ${input.messageId}）`);
    }

    const targetMessage = this.messages[targetIndex]!;
    const targetCategory = this.categories.find((cat) => cat.id === input.categoryId);

    if (!targetCategory) {
      throw new Error(`无效的目标分类（ID: ${input.categoryId}）`);
    }

    const previousCategoryId = targetMessage.categoryId;
    const requestedUrgency = input.urgency ?? null;
    const resolvedUrgency = requestedUrgency ?? targetCategory.defaultUrgency;

    this.messages[targetIndex] = {
      ...targetMessage,
      categoryId: input.categoryId,
      urgency: resolvedUrgency,
    };

    if (previousCategoryId !== input.categoryId) {
      this.categories = this.categories.map((cat) => {
        if (cat.id === previousCategoryId) {
          return { ...cat, totalCount: Math.max(0, cat.totalCount - 1) };
        }

        if (cat.id === input.categoryId) {
          return { ...cat, totalCount: cat.totalCount + 1 };
        }

        return cat;
      });
    }

    this.recalculateUnreadCounts();

    const nowIso = new Date().toISOString();
    let createdRuleId: string | null = null;
    let createdMemoryId: string | null = null;

    const multiPurposeSenderWarning = getMockMultiPurposeWarning(
      targetMessage.fromEmail,
      input.scope,
    );

    if (input.scope === "senderRule" || input.scope === "domainRule") {
      const matchType = input.scope === "senderRule" ? "sender" : "domain";

      const matchValue =
        input.scope === "senderRule"
          ? targetMessage.fromEmail.toLowerCase()
          : extractEmailDomain(targetMessage.fromEmail);

      const id = `rule-user-${this.ruleSeq}`;
      this.ruleSeq += 1;

      const newRule: HardRuleSummary = {
        id,
        matchType,
        matchValue,
        targetCategoryId: input.categoryId,
        targetUrgency: requestedUrgency,
        source: "userMark",
        hitCount: 1,
        enabled: true,
        createdAt: nowIso,
      };

      this.hardRules = [newRule, ...this.hardRules];
      createdRuleId = id;
    } else if (input.scope === "semanticMemory") {
      const id = `mem-user-${this.memorySeq}`;
      this.memorySeq += 1;

      const newMemory: CorrectionMemorySummary = {
        id,
        senderDomain: extractEmailDomain(targetMessage.fromEmail),
        subjectPattern: targetMessage.subject,
        originalCategoryId: previousCategoryId,
        correctedCategoryId: input.categoryId,
        correctedUrgency: requestedUrgency,
        userNote: input.userNote?.trim() || null,
        createdAt: nowIso,
      };

      this.correctionMemories = [newMemory, ...this.correctionMemories];
      createdMemoryId = id;
    }

    return {
      messageId: input.messageId,
      categoryId: input.categoryId,
      urgency: requestedUrgency,
      scope: input.scope,
      createdRuleId,
      createdMemoryId,
      multiPurposeSenderWarning,
    };
  }

  async deleteRule(input: DeleteRuleInput): Promise<DeleteRuleResult> {
    await wait(this.delayMs);
    this.maybeThrow("deleteRule");
    const targetId = input.ruleId.trim();
    const prevRuleCount = this.hardRules.length;
    this.hardRules = this.hardRules.filter((rule) => rule.id !== targetId);
    const prevMemoryCount = this.correctionMemories.length;
    this.correctionMemories = this.correctionMemories.filter((memory) => memory.id !== targetId);

    return {
      deleted:
        this.hardRules.length < prevRuleCount || this.correctionMemories.length < prevMemoryCount,
    };
  }

  async getNotificationPolicy(): Promise<NotificationPolicy> {
    await wait(this.delayMs);
    this.maybeThrow("getNotificationPolicy");

    return cloneNotificationPolicy(this.notificationPolicy);
  }

  async saveNotificationPolicy(input: SaveNotificationPolicyInput): Promise<NotificationPolicy> {
    await wait(this.delayMs);
    this.maybeThrow("saveNotificationPolicy");

    const interval = Math.round(input.digestIntervalMinutes);

    if (!Number.isFinite(interval) || interval < 1 || interval > 1440) {
      throw new Error("合并摘要间隔需介于 1 至 1440 分钟之间");
    }

    const uniqueSortedTimes = Array.from(
      new Set(input.digestFixedTimes.map((t) => t.trim()).filter(Boolean)),
    ).sort();

    if (uniqueSortedTimes.length > 24) {
      throw new Error("固定推送时间点最多支持 24 个");
    }

    const nextPolicy: NotificationPolicy = {
      digestIntervalMinutes: interval,
      digestFixedTimes: uniqueSortedTimes,
      quietHoursEnabled: Boolean(input.quietHoursEnabled),
      quietHoursStart: input.quietHoursStart.trim(),
      quietHoursEnd: input.quietHoursEnd.trim(),
      otpBypassQuietHours: Boolean(input.otpBypassQuietHours),
      otpBypassSilent: Boolean(input.otpBypassSilent),
      digestDeliveryMode: input.digestDeliveryMode ?? this.notificationPolicy.digestDeliveryMode,
    };

    this.notificationPolicy = cloneNotificationPolicy(nextPolicy);
    this.aiConfig = {
      ...this.aiConfig,
      otpBypassSilent: nextPolicy.otpBypassSilent,
    };

    return cloneNotificationPolicy(this.notificationPolicy);
  }

  private syncPendingApprovalCount(): void {
    this.daemonStatus = {
      ...this.daemonStatus,
      pendingApprovalCount: this.pendingApprovals.length,
    };
  }

  private adjustCategoryTotals(deltas: Map<string, number>): void {
    if (deltas.size === 0) {
      return;
    }

    this.categories = this.categories.map((cat) => {
      const delta = deltas.get(cat.id) ?? 0;

      if (delta === 0) {
        return cat;
      }

      return {
        ...cat,
        totalCount: Math.max(0, cat.totalCount + delta),
      };
    });
  }

  private sortByReceivedDesc(list: MessageDetail[]): MessageDetail[] {
    return [...list].sort(
      (a, b) => new Date(b.receivedAt).getTime() - new Date(a.receivedAt).getTime(),
    );
  }

  private removeMessagesFromPools(targetIds: Set<string>, action: CleanupAction): void {
    if (targetIds.size === 0) {
      return;
    }

    const categoryDeltas = new Map<string, number>();

    const nextActive: MessageDetail[] = [];

    for (const msg of this.messages) {
      if (!targetIds.has(msg.id)) {
        nextActive.push(msg);
        continue;
      }

      categoryDeltas.set(msg.categoryId, (categoryDeltas.get(msg.categoryId) ?? 0) - 1);

      if (action === "trash") {
        this.trashedMessages = [
          cloneMessageDetail({ ...msg, folderRole: "trash" }),
          ...this.trashedMessages,
        ];
      } else if (action === "archive") {
        this.archivedMessages = [
          cloneMessageDetail({ ...msg, folderRole: "archive" }),
          ...this.archivedMessages,
        ];
      }
    }

    this.messages = nextActive;

    if (action === "trash") {
      const nextArchived: MessageDetail[] = [];

      for (const msg of this.archivedMessages) {
        if (targetIds.has(msg.id)) {
          this.trashedMessages = [
            cloneMessageDetail({ ...msg, folderRole: "trash" }),
            ...this.trashedMessages,
          ];
        } else {
          nextArchived.push(msg);
        }
      }

      this.archivedMessages = nextArchived;

      const nextSpam: MessageDetail[] = [];

      for (const msg of this.spamMessages) {
        if (targetIds.has(msg.id)) {
          this.trashedMessages = [
            cloneMessageDetail({ ...msg, folderRole: "trash" }),
            ...this.trashedMessages,
          ];
        } else {
          nextSpam.push(msg);
        }
      }

      this.spamMessages = nextSpam;
    }

    if (action === "expunge") {
      this.trashedMessages = this.trashedMessages.filter((msg) => !targetIds.has(msg.id));
      this.archivedMessages = this.archivedMessages.filter((msg) => !targetIds.has(msg.id));
      this.spamMessages = this.spamMessages.filter((msg) => !targetIds.has(msg.id));
    }

    this.adjustCategoryTotals(categoryDeltas);
    this.recalculateUnreadCounts();
  }

  getRecordedBehaviors(): ReadonlyArray<{
    messageId: string;
    action: MessageBehaviorAction;
    recordedAt: string;
  }> {
    return this.behaviorLog.map((entry) => ({ ...entry }));
  }

  getArchivedMessages(): MessageDetail[] {
    return this.archivedMessages.map(cloneMessageDetail);
  }

  async recordMessageBehavior(
    input: RecordMessageBehaviorInput,
  ): Promise<RecordMessageBehaviorResult> {
    await wait(this.delayMs);
    this.maybeThrow("recordMessageBehavior");
    const messageId = input.messageId.trim();

    if (!messageId) {
      return { recorded: false };
    }

    this.behaviorLog.push({
      messageId,
      action: input.action,
      recordedAt: new Date().toISOString(),
    });

    if (input.action !== "opened") {
      for (const [days, stats] of this.analysisStatsByWindow.entries()) {
        this.analysisStatsByWindow.set(days, {
          ...stats,
          userMarks: stats.userMarks + 1,
        });
      }
    }

    return { recorded: true };
  }

  async getAnalysisStats(input: GetAnalysisStatsInput = {}): Promise<AnalysisStats> {
    await wait(this.delayMs);
    this.maybeThrow("getAnalysisStats");
    const windowDays = input.windowDays ?? 30;
    const preset = this.analysisStatsByWindow.get(windowDays);

    if (preset) {
      return cloneAnalysisStats(preset);
    }

    const base =
      this.analysisStatsByWindow.get(30) ?? DEFAULT_MOCK_ANALYSIS_STATS_BY_WINDOW.get(30)!;

    const factor = Math.max(0.1, windowDays / 30);

    return {
      ...cloneAnalysisStats(base),
      windowDays,
      totalAnalyzed: Math.round(base.totalAnalyzed * factor),
      l0RuleHits: Math.round(base.l0RuleHits * factor),
      l1DecisionCalls: Math.round(base.l1DecisionCalls * factor),
      l2LlmCalls: Math.round(base.l2LlmCalls * factor),
      estimatedTokensSaved: Math.round(base.estimatedTokensSaved * factor),
      totalPromptTokens: Math.round(base.totalPromptTokens * factor),
      totalCompletionTokens: Math.round(base.totalCompletionTokens * factor),
    };
  }

  async listDistillationRuns(
    input: ListDistillationRunsInput = {},
  ): Promise<ListDistillationRunsResult> {
    await wait(this.delayMs);
    this.maybeThrow("listDistillationRuns");
    const limit = input.limit ?? 20;
    const runs = limit > 0 ? this.distillationRuns.slice(0, limit).map(cloneDistillationRun) : [];

    return {
      runs,
      activeProfile: cloneUserProfile(this.activeProfile),
    };
  }

  async runDistillation(input: RunDistillationInput): Promise<DistillationRunSummary> {
    await wait(this.delayMs);
    this.maybeThrow("runDistillation");

    const nowIso = new Date().toISOString();
    const seq = this.distillSeq;
    this.distillSeq += 1;
    const runId = `distill-${input.tier}-${seq}`;

    const preRulesSnapshot = this.hardRules.map((item) => ({ ...item }));
    const preProfileSnapshot = cloneUserProfile(this.activeProfile);
    const queuedProposalIds: string[] = [];

    let rulesCreated = 0;
    let rulesDisabled = 0;
    let proposalsQueued = 0;
    let recordsAnalyzed = 64;
    let summary: string;
    const isEn = Boolean(input.locale && input.locale.trim().toLowerCase().startsWith("en"));

    if (input.tier === "daily") {
      recordsAnalyzed = 78;
      const newRuleId = `rule-daily-distill-${seq}`;

      const newRule: HardRuleSummary = {
        id: newRuleId,
        matchType: "sender",
        matchValue: `digest-${seq}@newsletter.tuulik.dev`,
        targetCategoryId: "newsletter",
        targetUrgency: "silent",
        source: "dailyDistill",
        hitCount: 0,
        enabled: true,
        createdAt: nowIso,
      };

      this.hardRules = [newRule, ...this.hardRules];
      rulesCreated = 1;
      summary = isEn
        ? `Daily distillation scanned ${recordsAnalyzed} records: created ${rulesCreated} low-risk L0 rule(s).`
        : `日蒸馏完成：零 Token 统计固化 ${rulesCreated} 条高频发件人 L0 静默规则。`;
    } else if (input.tier === "weekly") {
      recordsAnalyzed = 392;
      rulesDisabled = 1;
      proposalsQueued = 1;
      const proposalId = `prop-weekly-distill-${this.proposalSeq}`;
      this.proposalSeq += 1;
      queuedProposalIds.push(proposalId);
      this.pendingApprovals = [
        {
          id: proposalId,
          kind: "highRiskRuleChange",
          title: isEn
            ? `Weekly proposal #${seq}: disable high-correction hard rule and migrate to semantic memory`
            : `周蒸馏提案 #${seq}：停用高纠错发件人硬规则并迁移至语义记忆`,
          affectedCount: 8,
          source: "daemonDistill",
          createdAt: nowIso,
          scheduledWindow: isEn ? "Today 18:30 Review Window" : "今日 18:30 合并审阅窗",
        },
        ...this.pendingApprovals,
      ];
      this.syncPendingApprovalCount();
      summary = isEn
        ? `Weekly distillation scanned ${recordsAnalyzed} records: disabled ${rulesDisabled} failing rule(s), queued ${proposalsQueued} proposal(s).`
        : `周蒸馏完成：识别 ${rulesDisabled} 条低准确率规则并入队 ${proposalsQueued} 条审阅提案。`;
    } else {
      recordsAnalyzed = 1_640;
      const nextVersion = (this.activeProfile?.version ?? 0) + 1;
      this.activeProfile = {
        id: `profile-v${nextVersion}`,
        version: nextVersion,
        promptText: isEn
          ? [
              `Core Profile v${nextVersion}: 1) Keep verification codes & security alerts Instant;`,
              "2) Route cloud billing & e-invoices to Finance/Billing;",
              "3) Batch dev collaboration updates as Digest; 4) Keep low-open promo newsletters Silent for monthly cleanup review.",
            ].join("\n")
          : [
              `核心偏好 v${nextVersion}：1) 验证码与安全告警始终 Instant 秒达；`,
              "2) 云账单与电子发票自动归入「账单与云资源」；",
              "3) 研发协作动态保持 Digest 合并；4) 促销与低打开周刊保持 Silent 并纳入月度清理候选。",
            ].join("\n"),
        tokenCount: 152,
        sourceRunId: runId,
        createdAt: nowIso,
      };
      this.aiConfig = {
        ...this.aiConfig,
        globalPreferencePrompt: this.activeProfile.promptText,
      };
      rulesCreated = 1;
      summary = isEn
        ? `Monthly distillation (${recordsAnalyzed} records): AI-synthesized user profile v${nextVersion} (152 tokens <= 500 ceiling).`
        : `月蒸馏完成：AI 提炼用户偏好画像至 v${nextVersion}（152 tokens <= 500 上限）。`;
    }

    this.distillationSnapshots.set(runId, {
      hardRules: preRulesSnapshot,
      activeProfile: preProfileSnapshot,
      queuedProposalIds,
      restoredRulesCount: rulesCreated + rulesDisabled,
      restoredProfileVersion: preProfileSnapshot?.version ?? null,
    });

    const createdRun: DistillationRunSummary = {
      id: runId,
      tier: input.tier,
      status: "completed",
      recordsAnalyzed,
      rulesCreated,
      rulesDisabled,
      proposalsQueued,
      rollbackAvailable: true,
      rolledBackAt: null,
      summary,
      createdAt: nowIso,
    };

    this.distillationRuns = [createdRun, ...this.distillationRuns];
    this.daemonStatus = {
      ...this.daemonStatus,
      nextDistillationAt: nowIso,
    };

    return cloneDistillationRun(createdRun);
  }

  async rollbackDistillationRun(
    input: RollbackDistillationRunInput,
  ): Promise<RollbackDistillationRunResult> {
    await wait(this.delayMs);
    this.maybeThrow("rollbackDistillationRun");

    const runIndex = this.distillationRuns.findIndex((item) => item.id === input.runId);

    if (runIndex < 0) {
      throw new Error(`未找到蒸馏批次（ID: ${input.runId}）`);
    }

    const targetRun = this.distillationRuns[runIndex]!;

    if (!targetRun.rollbackAvailable || targetRun.rolledBackAt !== null) {
      return {
        rolledBack: false,
        restoredRulesCount: 0,
        restoredProfileVersion: this.activeProfile?.version ?? null,
      };
    }

    const snapshot = this.distillationSnapshots.get(targetRun.id);
    let restoredRulesCount = targetRun.rulesCreated + targetRun.rulesDisabled;
    let restoredProfileVersion: number | null = this.activeProfile?.version ?? null;

    if (snapshot) {
      this.hardRules = snapshot.hardRules.map((item) => ({ ...item }));
      this.activeProfile = cloneUserProfile(snapshot.activeProfile);
      this.aiConfig = {
        ...this.aiConfig,
        globalPreferencePrompt: this.activeProfile?.promptText ?? "",
      };
      restoredRulesCount = snapshot.restoredRulesCount;
      restoredProfileVersion = snapshot.restoredProfileVersion;

      if (snapshot.queuedProposalIds.length > 0) {
        const dropSet = new Set(snapshot.queuedProposalIds);
        this.pendingApprovals = this.pendingApprovals.filter((item) => !dropSet.has(item.id));
        this.syncPendingApprovalCount();
      }
    }

    this.distillationRuns[runIndex] = {
      ...targetRun,
      rollbackAvailable: false,
      rolledBackAt: new Date().toISOString(),
    };

    return {
      rolledBack: true,
      restoredRulesCount,
      restoredProfileVersion,
    };
  }

  async updateUserProfilePrompt(
    input: UpdateUserProfilePromptInput,
  ): Promise<UpdateUserProfilePromptResult> {
    await wait(this.delayMs);
    this.maybeThrow("updateUserProfilePrompt");

    const trimmed = input.promptText.trim();

    if (trimmed.length > 4000) {
      throw new Error("偏好画像长度不能超过 4000 个字符");
    }

    if (trimmed.length === 0) {
      this.activeProfile = null;
      this.aiConfig = {
        ...this.aiConfig,
        globalPreferencePrompt: "",
      };

      return { activeProfile: null };
    }

    const nextVersion = (this.activeProfile?.version ?? 0) + 1;
    const tokenCount = estimateMockProfileTokens(trimmed);
    this.activeProfile = {
      id: `profile-v${nextVersion}`,
      version: nextVersion,
      promptText: trimmed,
      tokenCount,
      sourceRunId: null,
      createdAt: new Date().toISOString(),
    };
    this.aiConfig = {
      ...this.aiConfig,
      globalPreferencePrompt: trimmed,
    };

    return {
      activeProfile: cloneUserProfile(this.activeProfile),
    };
  }

  async planCleanup(input: PlanCleanupInput): Promise<CleanupPlan> {
    await wait(this.delayMs);
    this.maybeThrow("planCleanup");

    if (input.unreadOnly && input.readOnly) {
      throw new Error("不能同时筛选「仅未读」与「仅已读」");
    }

    const normalizedCategoryId = input.categoryId?.trim() ?? "";

    let pool: MessageDetail[];

    if (input.scope === "trash") {
      pool = this.trashedMessages;
    } else if (input.scope === "selectedMessages") {
      const requestedIds = new Set(input.messageIds ?? []);
      pool = [
        ...this.messages,
        ...this.archivedMessages,
        ...this.spamMessages,
        ...this.trashedMessages,
      ].filter((msg) => requestedIds.has(msg.id));
    } else {
      if (!normalizedCategoryId) {
        throw new Error("categoryId is required when scope is `category`");
      }

      pool = this.messages;
    }

    const senderFilter = input.senderEmail?.trim().toLowerCase() ?? "";

    const filtered = pool.filter((msg) => {
      if (input.accountId && msg.accountId !== input.accountId) {
        return false;
      }

      if (normalizedCategoryId && msg.categoryId !== normalizedCategoryId) {
        return false;
      }

      if (
        isNumber(input.olderThanDays) &&
        input.olderThanDays > 0 &&
        !isMessageOlderThanDays(msg.receivedAt, input.olderThanDays)
      ) {
        return false;
      }

      if (senderFilter && !msg.fromEmail.toLowerCase().includes(senderFilter)) {
        return false;
      }

      if (input.unreadOnly && msg.isRead) {
        return false;
      }

      if (input.readOnly && !msg.isRead) {
        return false;
      }

      return true;
    });

    let excludedStarredCount = 0;
    let excludedWhitelistCount = 0;
    const eligible: MessageDetail[] = [];

    for (const msg of filtered) {
      if (msg.isStarred) {
        excludedStarredCount += 1;
        continue;
      }

      if (this.whitelistedSenders.has(msg.fromEmail.trim().toLowerCase())) {
        excludedWhitelistCount += 1;
        continue;
      }

      eligible.push(msg);
    }

    const requiresApprovalQueue = input.action === "expunge";
    let warning: string | null = null;

    if (requiresApprovalQueue) {
      warning = "永久删除不可恢复：点击确认后将立即彻底销毁所选邮件。";
    } else if (excludedStarredCount > 0 || excludedWhitelistCount > 0) {
      warning = "安全保护规则已自动保护并排除星标邮件与白名单发件人，仅对其余候选邮件执行操作。";
    } else if (eligible.length === 0) {
      warning = "当前筛选条件下没有可执行清理的邮件。";
    }

    const planId = `plan-${this.planSeq}`;
    this.planSeq += 1;

    return {
      planId,
      action: input.action,
      candidateCount: filtered.length,
      eligibleCount: eligible.length,
      excludedStarredCount,
      excludedWhitelistCount,
      eligibleMessageIds: eligible.map((msg) => msg.id),
      topSenders: buildTopSenders(eligible),
      requiresApprovalQueue,
      warning,
    };
  }

  async executeCleanup(input: ExecuteCleanupInput): Promise<CleanupExecutionResult> {
    await wait(this.delayMs);
    this.maybeThrow("executeCleanup");

    const uniqueIds = Array.from(new Set(input.messageIds.map((id) => id.trim()).filter(Boolean)));
    const auditId = `audit-cleanup-${this.auditSeq}`;
    this.auditSeq += 1;

    if (uniqueIds.length === 0) {
      return {
        status: "completed",
        affectedCount: 0,
        queuedProposalId: null,
        scheduledWindow: null,
        auditId,
        errors: [],
      };
    }

    if (input.action === "expunge" && !input.urgentInteractive) {
      const proposalId = `prop-cleanup-${this.proposalSeq}`;
      this.proposalSeq += 1;
      const scheduledWindow = "今日 18:30 合并审阅窗";
      const reasonSuffix = input.reason?.trim() ? `（原因：${input.reason.trim()}）` : "";

      this.pendingApprovals = [
        {
          id: proposalId,
          kind: "expungeMessages",
          title: `永久删除 ${uniqueIds.length} 封已确认清理邮件${reasonSuffix}`,
          affectedCount: uniqueIds.length,
          source: "bulkCleanup",
          createdAt: new Date().toISOString(),
          scheduledWindow,
        },
        ...this.pendingApprovals,
      ];
      this.queuedCleanupByProposalId.set(proposalId, {
        action: "expunge",
        messageIds: uniqueIds,
      });
      this.syncPendingApprovalCount();

      return {
        status: "queuedForReview",
        affectedCount: uniqueIds.length,
        queuedProposalId: proposalId,
        scheduledWindow,
        auditId,
        errors: [],
      };
    }

    const errors: CleanupExecutionError[] = [];
    const succeededIds = new Set<string>();

    for (const id of uniqueIds) {
      if (this.partialCleanupErrorIds.has(id)) {
        errors.push({
          messageId: id,
          message: "远端 IMAP UID 同步锁冲突，已保留原邮件待下次重试",
        });
      } else {
        succeededIds.add(id);
      }
    }

    this.removeMessagesFromPools(succeededIds, input.action);

    return {
      status: errors.length > 0 ? "partial" : "completed",
      affectedCount: succeededIds.size,
      queuedProposalId: null,
      scheduledWindow: null,
      auditId,
      errors,
    };
  }

  async resolveApprovalBatch(
    input: ResolveApprovalBatchInput,
  ): Promise<ResolveApprovalBatchResult> {
    await wait(this.delayMs);
    this.maybeThrow("resolveApprovalBatch");

    const results: ApprovalResolutionItem[] = [];

    for (const decision of input.decisions) {
      const idx = this.pendingApprovals.findIndex((item) => item.id === decision.proposalId);

      if (idx < 0) {
        results.push({
          proposalId: decision.proposalId,
          status: "failed",
          osAuthVerified: false,
          message: "未找到对应待审批提案，可能已在其他会话处理。",
        });
        continue;
      }

      const proposal = this.pendingApprovals[idx]!;
      const noteText = decision.reviewerNote?.trim() ?? "";

      if (!decision.approved) {
        this.pendingApprovals = this.pendingApprovals.filter((item) => item.id !== proposal.id);
        this.queuedCleanupByProposalId.delete(proposal.id);
        results.push({
          proposalId: proposal.id,
          status: "rejected",
          osAuthVerified: false,
          message: noteText ? `已驳回（备注：${noteText}）` : "已驳回该高危/规则提案。",
        });
        continue;
      }

      const isDestructive = isDestructiveKind(proposal.kind);

      if (this.approvalFailProposalIds.has(proposal.id)) {
        results.push({
          proposalId: proposal.id,
          status: "failed",
          osAuthVerified: false,
          message: "执行提案失败：远端邮箱返回状态冲突，请稍后重试。",
        });
        continue;
      }

      if (isDestructive) {
        const queued = this.queuedCleanupByProposalId.get(proposal.id);

        if (queued) {
          this.removeMessagesFromPools(new Set(queued.messageIds), queued.action);
          this.queuedCleanupByProposalId.delete(proposal.id);
        }

        this.pendingApprovals = this.pendingApprovals.filter((item) => item.id !== proposal.id);
        results.push({
          proposalId: proposal.id,
          status: "executed",
          osAuthVerified: false,
          message: noteText
            ? `已确认执行永久清理（备注：${noteText}）。`
            : "已通过人工点击确认并执行永久清理，记录已写入审计日志。",
        });
      } else {
        this.pendingApprovals = this.pendingApprovals.filter((item) => item.id !== proposal.id);
        results.push({
          proposalId: proposal.id,
          status: "approved",
          osAuthVerified: false,
          message: noteText
            ? `已批准生效（备注：${noteText}）。`
            : "已批准提案并同步更新规则引擎。",
        });
      }
    }

    this.syncPendingApprovalCount();

    return { results };
  }

  async unsubscribeSender(input: UnsubscribeSenderInput): Promise<UnsubscribeSenderResult> {
    await wait(this.delayMs);
    this.maybeThrow("unsubscribeSender");

    const override = this.unsubscribeOverrides[input.messageId];

    if (override) {
      return { ...override };
    }

    const msg =
      this.messages.find((item) => item.id === input.messageId) ??
      this.archivedMessages.find((item) => item.id === input.messageId) ??
      this.spamMessages.find((item) => item.id === input.messageId) ??
      this.trashedMessages.find((item) => item.id === input.messageId);

    if (!msg) {
      return {
        status: "failed",
        method: "none",
        target: null,
        message: `未找到目标邮件（ID: ${input.messageId}），无法读取退订头信息。`,
      };
    }

    const fromEmail = msg.fromEmail.toLowerCase();

    if (
      msg.categoryId === "promo" ||
      fromEmail.includes("this-week-in-rust") ||
      fromEmail.includes("clouddeals")
    ) {
      return {
        status: "unsubscribed",
        method: "rfc8058OneClick",
        target: `https://unsubscribe.example.com/rfc8058/${encodeURIComponent(msg.id)}`,
        message: `已向 ${msg.fromEmail} 发送 RFC 8058 List-Unsubscribe-Post 一键退订请求。`,
      };
    }

    if (fromEmail.includes("tanstack.com")) {
      return {
        status: "mailtoRequired",
        method: "mailto",
        target: `mailto:unsubscribe@tanstack.com?subject=${encodeURIComponent("Unsubscribe alex.chen@gmail.com")}`,
        message: `发件人 ${msg.fromEmail} 仅提供 mailto 退订方式，请点击下方安全链接打开邮件客户端发送退订确认。`,
      };
    }

    return {
      status: "unsupported",
      method: "none",
      target: null,
      message: `邮件「${msg.subject}」未携带 RFC 8058 或 mailto List-Unsubscribe 头部，不支持自动退订。`,
    };
  }

  async getFolderCounts(input: GetFolderCountsInput = {}): Promise<FolderCounts> {
    await wait(this.delayMs);
    this.maybeThrow("getFolderCounts");

    const accountId = normalizeMockAccountId(input.accountId);
    const matchesAccount = (msg: MessageDetail) => !accountId || msg.accountId === accountId;

    const inboxMessages = this.messages.filter(matchesAccount);
    const archivedMessages = this.archivedMessages.filter(matchesAccount);
    const spamMessages = this.spamMessages.filter(matchesAccount);
    const trashedMessages = this.trashedMessages.filter(matchesAccount);

    const byAccount: Record<string, AccountFolderCounts> = {};

    const ensureBucket = (id: string): AccountFolderCounts => {
      let bucket = byAccount[id];

      if (!bucket) {
        bucket = {
          inboxUnread: 0,
          inboxTotal: 0,
          starredUnread: 0,
          starredTotal: 0,
          archiveUnread: 0,
          archiveTotal: 0,
          spamUnread: 0,
          spamTotal: 0,
          trashUnread: 0,
          trashTotal: 0,
        };
        byAccount[id] = bucket;
      }

      return bucket;
    };

    let inboxUnread = 0;
    let starredUnread = 0;
    let starredTotal = 0;
    let archiveUnread = 0;
    let spamUnread = 0;
    let trashUnread = 0;

    for (const msg of inboxMessages) {
      const bucket = ensureBucket(msg.accountId);
      bucket.inboxTotal += 1;

      if (!msg.isRead) {
        inboxUnread += 1;
        bucket.inboxUnread += 1;
      }

      if (msg.isStarred) {
        starredTotal += 1;
        bucket.starredTotal += 1;

        if (!msg.isRead) {
          starredUnread += 1;
          bucket.starredUnread = (bucket.starredUnread ?? 0) + 1;
        }
      }
    }

    for (const msg of archivedMessages) {
      const bucket = ensureBucket(msg.accountId);
      bucket.archiveTotal += 1;

      if (!msg.isRead) {
        archiveUnread += 1;
        bucket.archiveUnread = (bucket.archiveUnread ?? 0) + 1;
      }

      if (msg.isStarred) {
        starredTotal += 1;
        bucket.starredTotal += 1;

        if (!msg.isRead) {
          starredUnread += 1;
          bucket.starredUnread = (bucket.starredUnread ?? 0) + 1;
        }
      }
    }

    for (const msg of spamMessages) {
      const bucket = ensureBucket(msg.accountId);
      bucket.spamTotal += 1;

      if (!msg.isRead) {
        spamUnread += 1;
        bucket.spamUnread = (bucket.spamUnread ?? 0) + 1;
      }
    }

    for (const msg of trashedMessages) {
      const bucket = ensureBucket(msg.accountId);
      bucket.trashTotal += 1;

      if (!msg.isRead) {
        trashUnread += 1;
        bucket.trashUnread = (bucket.trashUnread ?? 0) + 1;
      }
    }

    return {
      inboxUnread,
      inboxTotal: inboxMessages.length,
      starredUnread,
      starredTotal,
      archiveUnread,
      archiveTotal: archivedMessages.length,
      spamUnread,
      spamTotal: spamMessages.length,
      trashUnread,
      trashTotal: trashedMessages.length,
      byAccount,
    };
  }

  async setMessageStarred(input: SetMessageStarredInput): Promise<SetMessageStarredResult> {
    await wait(this.delayMs);
    this.maybeThrow("setMessageStarred");

    const targetIds = new Set(input.messageIds.map((id) => id.trim()).filter(Boolean));

    if (targetIds.size === 0) {
      return { updatedCount: 0 };
    }

    let updatedCount = 0;

    const applyToPool = (pool: MessageDetail[]): MessageDetail[] =>
      pool.map((msg) => {
        if (!targetIds.has(msg.id)) {
          return msg;
        }

        updatedCount += 1;

        return msg.isStarred === input.isStarred ? msg : { ...msg, isStarred: input.isStarred };
      });

    this.messages = applyToPool(this.messages);
    this.archivedMessages = applyToPool(this.archivedMessages);
    this.spamMessages = applyToPool(this.spamMessages);
    this.trashedMessages = applyToPool(this.trashedMessages);

    return { updatedCount };
  }

  private moveMessagesAcrossPools(
    messageIds: string[],
    targetFolder: MessageFolderRole,
  ): BatchMessageMutationResult {
    const uniqueIds = Array.from(
      new Set(
        messageIds.flatMap((id) => {
          const trimmed = id.trim();

          return trimmed ? [trimmed] : [];
        }),
      ),
    );

    const auditId = `audit-msg-${this.auditSeq}`;
    this.auditSeq += 1;

    if (uniqueIds.length === 0) {
      return {
        status: "completed",
        affectedCount: 0,
        auditId,
        errors: [],
      };
    }

    const errors: BatchMessageMutationError[] = [];
    const moveIds = new Set<string>();

    for (const id of uniqueIds) {
      if (this.partialMutationErrorIds.has(id)) {
        errors.push({
          messageId: id,
          message: "远端 IMAP 文件夹移动失败，已保留原状态待重试",
        });
      } else {
        moveIds.add(id);
      }
    }

    if (moveIds.size > 0) {
      const categoryDeltas = new Map<string, number>();
      const extracted: MessageDetail[] = [];

      const drainFrom = (pool: MessageDetail[], sourceRole: MessageFolderRole): MessageDetail[] => {
        const remaining: MessageDetail[] = [];

        for (const msg of pool) {
          if (!moveIds.has(msg.id) || sourceRole === targetFolder) {
            remaining.push(msg);
            continue;
          }

          if (sourceRole === "inbox" && targetFolder !== "inbox") {
            categoryDeltas.set(msg.categoryId, (categoryDeltas.get(msg.categoryId) ?? 0) - 1);
          } else if (sourceRole !== "inbox" && targetFolder === "inbox") {
            categoryDeltas.set(msg.categoryId, (categoryDeltas.get(msg.categoryId) ?? 0) + 1);
          }

          extracted.push(cloneMessageDetail({ ...msg, folderRole: targetFolder }));
        }

        return remaining;
      };

      this.messages = drainFrom(this.messages, "inbox");
      this.archivedMessages = drainFrom(this.archivedMessages, "archive");
      this.spamMessages = drainFrom(this.spamMessages, "spam");
      this.trashedMessages = drainFrom(this.trashedMessages, "trash");

      if (extracted.length > 0) {
        if (targetFolder === "archive") {
          this.archivedMessages = this.sortByReceivedDesc([...extracted, ...this.archivedMessages]);
        } else if (targetFolder === "spam") {
          this.spamMessages = this.sortByReceivedDesc([...extracted, ...this.spamMessages]);
        } else if (targetFolder === "trash") {
          this.trashedMessages = this.sortByReceivedDesc([...extracted, ...this.trashedMessages]);
        } else {
          this.messages = this.sortByReceivedDesc([...extracted, ...this.messages]);
        }
      }

      this.adjustCategoryTotals(categoryDeltas);
      this.recalculateUnreadCounts();
    }

    return {
      status: errors.length > 0 ? "partial" : "completed",
      affectedCount: moveIds.size,
      auditId,
      errors,
    };
  }

  async restoreMessages(input: RestoreMessagesInput): Promise<BatchMessageMutationResult> {
    await wait(this.delayMs);
    this.maybeThrow("restoreMessages");
    const targetFolder = input.targetFolder ?? "inbox";

    return this.moveMessagesAcrossPools(input.messageIds, targetFolder);
  }

  async reportSpam(input: ReportSpamInput): Promise<BatchMessageMutationResult> {
    await wait(this.delayMs);
    this.maybeThrow("reportSpam");

    return this.moveMessagesAcrossPools(input.messageIds, "spam");
  }

  async markNotSpam(input: MarkNotSpamInput): Promise<BatchMessageMutationResult> {
    await wait(this.delayMs);
    this.maybeThrow("markNotSpam");

    const spamIdSet = new Set(this.spamMessages.map((msg) => msg.id));
    const filteredIds = input.messageIds.filter((id) => spamIdSet.has(id.trim()));

    return this.moveMessagesAcrossPools(filteredIds, "inbox");
  }

  async testAccountConnection(
    input: TestAccountConnectionInput,
  ): Promise<TestAccountConnectionResult> {
    await wait(this.delayMs);
    this.maybeThrow("testAccountConnection");

    if (this.testConnectionResultOverride) {
      return {
        ...this.testConnectionResultOverride,
        detectedCapabilities: [...this.testConnectionResultOverride.detectedCapabilities],
      };
    }

    const email = input.email.trim().toLowerCase();
    // Validate secret presence without retaining or echoing it anywhere.
    const hasSecret = input.secret.trim().length > 0;

    if (!email || !email.includes("@") || !hasSecret) {
      return {
        ok: false,
        imapLatencyMs: null,
        detectedCapabilities: [],
        message: "连接测试失败：请先填写有效邮箱地址与授权凭据",
      };
    }

    if (input.secret.includes("INVALID") || email.includes("fail@") || email.includes("badauth")) {
      return {
        ok: false,
        imapLatencyMs: 92,
        detectedCapabilities: ["IMAP4rev1", "STARTTLS"],
        message:
          "IMAP 认证失败：请确认已在邮箱网页端开启 IMAP 服务，并填写正确的授权码或应用专用密码（非登录密码）。",
      };
    }

    const detected = detectMockMailProvider(email);
    const resolvedProvider = input.providerId?.trim() || detected.providerId;
    const capabilities = ["IMAP4rev1", "IDLE", "UIDPLUS", "MOVE"];

    if (resolvedProvider.startsWith("netease_") || detected.requiresRfc2971Id) {
      capabilities.push("ID (RFC 2971)");
    }

    if (input.authMode === "oauth2Pkce") {
      capabilities.push("AUTH=XOAUTH2");
    }

    const imapLatencyMs = resolvedProvider === "gmail" || resolvedProvider === "outlook" ? 68 : 42;

    return {
      ok: true,
      imapLatencyMs,
      detectedCapabilities: capabilities,
      message: `IMAP/SMTP TLS 握手与身份校验通过（${input.imapHost || detected.imapHost}:${input.imapPort || detected.imapPort}）。`,
    };
  }

  private activeMockOAuthSessions = new Map<string, () => void>();

  async startOAuthLogin(input: StartOAuthLoginInput): Promise<StartOAuthLoginResult> {
    const lockedAccount = input.accountId?.trim()
      ? this.accounts.find((acc) => acc.id === input.accountId?.trim())
      : undefined;

    const effectiveProviderId = lockedAccount?.providerId || input.providerId;
    const effectiveEmailHint = lockedAccount?.email ?? input.emailHint;
    const sid = input.sessionId?.trim();

    if (sid) {
      const mockAuthUrl =
        effectiveProviderId === "outlook"
          ? "https://login.microsoftonline.com/common/oauth2/v2.0/authorize?client_id=mock&response_type=code"
          : `https://accounts.google.com/o/oauth2/v2/auth?client_id=mock&login_hint=${encodeURIComponent(effectiveEmailHint ?? "")}`;

      this.emitDaemonEvent({
        event: "oauthUrlReady",
        sessionId: sid,
        providerId: effectiveProviderId,
        authUrl: mockAuthUrl,
      });
    }

    let cancelledByUser = false;

    if (sid) {
      await new Promise<void>((resolve) => {
        const timer = setTimeout(resolve, this.delayMs);
        this.activeMockOAuthSessions.set(sid, () => {
          cancelledByUser = true;
          clearTimeout(timer);
          resolve();
        });
      });
      this.activeMockOAuthSessions.delete(sid);
    } else {
      await wait(this.delayMs);
    }

    if (cancelledByUser) {
      return {
        status: "cancelled",
        email: null,
        accessTokenExpiresAt: null,
        tokenPayloadJson: null,
        message: "已取消浏览器等待。",
      };
    }

    this.maybeThrow("startOAuthLogin");

    const providerOverride = this.oauthResultByProvider[effectiveProviderId];

    if (providerOverride && !input.clientIdOverride?.trim()) {
      return { ...providerOverride };
    }

    const normalizedHint = effectiveEmailHint?.trim().toLowerCase() ?? "";
    const hasClientIdOverride = Boolean(input.clientIdOverride?.trim());

    const needsClientId =
      !hasClientIdOverride &&
      (this.oauthClientIdRequiredProviders.has(effectiveProviderId) ||
        normalizedHint.includes("byo"));

    if (needsClientId) {
      return {
        status: "clientIdRequired",
        email: effectiveEmailHint?.trim() || null,
        accessTokenExpiresAt: null,
        tokenPayloadJson: null,
        message:
          "当前邮局未内置公开 OAuth Client ID，请填写自备 Client ID（可选 Client Secret）后重试浏览器授权，或改用应用专用密码。",
      };
    }

    const fallbackEmail =
      effectiveProviderId === "outlook" ? "alex.work@outlook.com" : "alex.new@gmail.com";

    const resolvedEmail = effectiveEmailHint?.trim() || fallbackEmail;
    const expiresAt = new Date(Date.now() + 3_600_000).toISOString();

    return {
      status: "authorized",
      email: resolvedEmail,
      accessTokenExpiresAt: expiresAt,
      tokenPayloadJson: JSON.stringify({
        tokenType: "Bearer",
        providerId: effectiveProviderId,
        pkceVerified: true,
        issuedAt: new Date().toISOString(),
      }),
      message: hasClientIdOverride
        ? "已使用自备 OAuth Client ID 完成浏览器授权登录。"
        : "浏览器授权登录成功，已获取临时访问令牌。",
    };
  }

  async cancelOAuthLogin(input: CancelOAuthLoginInput): Promise<CancelOAuthLoginResult> {
    const cancel = this.activeMockOAuthSessions.get(input.sessionId.trim());

    if (!cancel) {
      return { cancelled: false };
    }

    cancel();

    return { cancelled: true };
  }

  async reauthorizeAccount(input: ReauthorizeAccountInput): Promise<AccountSummary> {
    await wait(this.delayMs);
    this.maybeThrow("reauthorizeAccount");
    const index = this.accounts.findIndex((acc) => acc.id === input.accountId);

    if (index < 0) {
      throw new Error(`未找到邮箱账号 ${input.accountId}`);
    }

    if (!input.secret.trim()) {
      throw new Error("授权凭据不能为空");
    }

    const current = this.accounts[index]!;

    const updated: AccountSummary = {
      ...current,
      syncStatus: "idle",
      lastError: null,
      lastSyncAt: new Date().toISOString(),
    };

    this.accounts = this.accounts.map((acc) => (acc.id === current.id ? updated : acc));
    const nowIso = new Date().toISOString();
    const credKind = input.authMode === "oauth2Pkce" ? "mailOauthToken" : "mailPassword";
    const preview = maskMockSecretPreview(input.secret);
    const credIdx = this.credentials.findIndex((c) => c.id === current.id);

    if (credIdx >= 0) {
      this.credentials[credIdx] = {
        ...this.credentials[credIdx]!,
        kind: credKind,
        updatedAt: nowIso,
        configured: true,
        maskedPreview: preview,
      };
    } else {
      this.credentials.push({
        id: current.id,
        label: `${current.displayName} (${current.email})`,
        kind: credKind,
        accountOrProvider: current.email,
        updatedAt: nowIso,
        configured: true,
        maskedPreview: preview,
      });
    }

    this.emitDaemonEvent({
      event: "accountStateChanged",
      accountId: updated.id,
      email: updated.email,
      state: "idle",
      syncStatus: "idle",
      lastSyncAt: updated.lastSyncAt,
      lastError: null,
    });

    return { ...updated };
  }

  async updateAccount(input: UpdateAccountInput): Promise<AccountSummary> {
    await wait(this.delayMs);
    this.maybeThrow("updateAccount");
    const index = this.accounts.findIndex((acc) => acc.id === input.accountId);

    if (index < 0) {
      throw new Error(`未找到邮箱账号 ${input.accountId}`);
    }

    const current = this.accounts[index]!;

    const updated: AccountSummary = {
      ...current,
      displayName: input.displayName?.trim() || current.displayName,
      authMode: input.authMode ?? current.authMode,
      imapHost: input.imapHost?.trim() || current.imapHost,
      imapPort: input.imapPort ?? current.imapPort,
      smtpHost: input.smtpHost?.trim() || current.smtpHost,
      smtpPort: input.smtpPort ?? current.smtpPort,
    };

    this.accounts = this.accounts.map((acc) => (acc.id === current.id ? updated : acc));

    if (input.secret?.trim()) {
      const nowIso = new Date().toISOString();
      const credKind = updated.authMode === "oauth2Pkce" ? "mailOauthToken" : "mailPassword";
      const preview = maskMockSecretPreview(input.secret.trim());
      const credIdx = this.credentials.findIndex((c) => c.id === current.id);

      if (credIdx >= 0) {
        this.credentials[credIdx] = {
          ...this.credentials[credIdx]!,
          kind: credKind,
          updatedAt: nowIso,
          configured: true,
          maskedPreview: preview,
        };
      }
    }

    return { ...updated };
  }

  async deleteAccount(input: DeleteAccountInput): Promise<DeleteAccountResult> {
    await wait(this.delayMs);
    this.maybeThrow("deleteAccount");

    const targetId = input.accountId.trim();
    const exists = this.accounts.some((account) => account.id === targetId);

    if (!exists) {
      return { deleted: false };
    }

    this.accounts = this.accounts.filter((account) => account.id !== targetId);

    const categoryDeltas = new Map<string, number>();
    const nextInbox: MessageDetail[] = [];

    for (const msg of this.messages) {
      if (msg.accountId === targetId) {
        categoryDeltas.set(msg.categoryId, (categoryDeltas.get(msg.categoryId) ?? 0) - 1);
      } else {
        nextInbox.push(msg);
      }
    }

    this.messages = nextInbox;
    this.archivedMessages = this.archivedMessages.filter((msg) => msg.accountId !== targetId);
    this.spamMessages = this.spamMessages.filter((msg) => msg.accountId !== targetId);
    this.trashedMessages = this.trashedMessages.filter((msg) => msg.accountId !== targetId);

    this.adjustCategoryTotals(categoryDeltas);
    this.recalculateUnreadCounts();
    this.daemonStatus = {
      ...this.daemonStatus,
      activeAccounts: this.accounts.length,
    };

    return { deleted: true };
  }

  async getAutostartStatus(): Promise<AutostartStatus> {
    await wait(this.delayMs);
    this.maybeThrow("getAutostartStatus");

    return { ...this.autostartStatus };
  }

  async setAutostartEnabled(input: SetAutostartEnabledInput): Promise<AutostartStatus> {
    await wait(this.delayMs);
    this.maybeThrow("setAutostartEnabled");
    this.autostartStatus = {
      ...this.autostartStatus,
      enabled: Boolean(input.enabled),
    };

    if (this.persistAutostartToStorage) {
      writePersistedMockAutostart(this.autostartStatus.enabled);
    }

    return { ...this.autostartStatus };
  }

  async consumePendingNotificationTarget(): Promise<NotificationNavigationEvent | null> {
    await wait(this.delayMs);
    this.maybeThrow("consumePendingNotificationTarget");
    const target = this.pendingNotificationTarget;
    this.pendingNotificationTarget = null;

    return target ? { ...target, target: { ...target.target } } : null;
  }

  async getOsNotificationPermissionStatus(): Promise<OsNotificationPermissionStatus> {
    await wait(this.delayMs);
    this.maybeThrow("getOsNotificationPermissionStatus");

    return this.osNotificationPermissionStatus;
  }

  async requestOsNotificationPermission(): Promise<OsNotificationPermissionStatus> {
    await wait(this.delayMs);
    this.maybeThrow("requestOsNotificationPermission");

    if (this.osNotificationPermissionStatus === "notDetermined") {
      this.osNotificationPermissionStatus = "granted";
    }

    return this.osNotificationPermissionStatus;
  }

  async openOsNotificationSettings(): Promise<OpenOsNotificationSettingsResult> {
    await wait(this.delayMs);
    this.maybeThrow("openOsNotificationSettings");

    return {
      opened: this.osNotificationPermissionStatus !== "unsupported",
    };
  }

  async sendQuickReply(input: SendQuickReplyInput): Promise<SendQuickReplyResult> {
    await wait(this.delayMs);
    this.maybeThrow("sendQuickReply");

    const idempotencyKey = input.idempotencyKey?.trim();

    if (idempotencyKey) {
      const existing = this.outboundIdempotencyResults.get(idempotencyKey);

      if (existing) {
        return { ...existing };
      }
    }

    if (!input.bodyText.trim()) {
      throw new Error("请输入回复内容");
    }

    if (Array.from(input.bodyText).length > 4_000) {
      throw new Error("回复内容过长，请控制在 4000 字以内");
    }

    const parent =
      this.messages.find((message) => message.id === input.parentMessageId) ??
      this.archivedMessages.find((message) => message.id === input.parentMessageId) ??
      this.spamMessages.find((message) => message.id === input.parentMessageId) ??
      this.trashedMessages.find((message) => message.id === input.parentMessageId);

    if (!parent) {
      throw new Error("未找到原邮件，无法发送回复");
    }

    const account = this.accounts.find((item) => item.id === parent.accountId);
    const recipientEmail = parent.fromEmail.trim();

    if (account && recipientEmail.toLowerCase() === account.email.trim().toLowerCase()) {
      throw new Error("不支持向当前发件邮箱自己发送快速回复");
    }

    const seq = this.replySeq++;
    const replyId = `mock-reply-${seq}`;
    const sentMessageId = `msg-sent-${seq}`;
    const rfcMessageId = `<tuulik-${replyId}@tuulik.local>`;

    const normalizedSubject = parent.subject.toLowerCase().startsWith("re:")
      ? parent.subject
      : `Re: ${parent.subject}`;

    this.sentMessages.unshift({
      id: sentMessageId,
      accountId: parent.accountId,
      threadId: parent.threadId,
      fromName: account?.displayName ?? null,
      fromEmail: account?.email ?? "",
      toEmails: [recipientEmail],
      ccEmails: [],
      subject: normalizedSubject,
      categoryId: parent.categoryId,
      urgency: "silent",
      folderRole: "sent",
      isRead: true,
      isStarred: false,
      receivedAt: new Date().toISOString(),
      bodyText: input.bodyText,
      sanitizedHtmlUrl: `tuulik-mail://localhost/messages/${sentMessageId}`,
      hasRemoteImages: false,
      remoteImageCount: 0,
      attachments: [],
    });

    this.outboundReplies.set(replyId, {
      replyId,
      accountId: parent.accountId,
      parentMessageId: parent.id,
      recipientEmail,
      subject: normalizedSubject,
      bodyText: input.bodyText,
      status: "sent",
      errorMessage: null,
      createdAt: Math.floor(Date.now() / 1000),
    });

    const result: SendQuickReplyResult = {
      replyId,
      status: "sent",
      recipientEmail,
      sentMessageId,
      rfcMessageId,
      errorMessage: null,
    };

    if (idempotencyKey) {
      this.outboundIdempotencyResults.set(idempotencyKey, { ...result });
    }

    return result;
  }

  async listDigestBatchMessages(input: ListDigestBatchInput): Promise<ListDigestBatchResponseDto> {
    await wait(this.delayMs);
    this.maybeThrow("listDigestBatchMessages");

    const items = (this.digestBatches[input.batchId] ?? []).map((item) => ({
      ...item,
    }));

    return {
      batchId: input.batchId,
      items,
    };
  }

  async getOutboundReply(input: GetOutboundReplyInput): Promise<FailedReplyDraftDto | null> {
    await wait(this.delayMs);
    this.maybeThrow("getOutboundReply");
    const found = this.outboundReplies.get(input.replyId);

    return found ? { ...found } : null;
  }

  async listFolderSyncStates(
    input: ListFolderSyncStatesInput = {},
  ): Promise<ListFolderSyncStatesResult> {
    await wait(this.delayMs);
    this.maybeThrow("listFolderSyncStates");
    const scoped = normalizeMockAccountId(input.accountId);

    const states = this.folderSyncStates
      .filter((state) => !scoped || state.accountId === scoped)
      .map((state) => ({ ...state }));

    return { states };
  }

  async copyMessageOtp(input: CopyMessageOtpInput): Promise<CopyMessageOtpResult> {
    await wait(this.delayMs);
    this.maybeThrow("copyMessageOtp");

    const detail =
      this.messages.find((message) => message.id === input.messageId) ??
      this.archivedMessages.find((message) => message.id === input.messageId) ??
      this.spamMessages.find((message) => message.id === input.messageId) ??
      this.trashedMessages.find((message) => message.id === input.messageId) ??
      this.sentMessages.find((message) => message.id === input.messageId);

    if (!detail) {
      throw new Error(`未找到邮件详情（ID: ${input.messageId}）`);
    }

    const hasOtp = detail.hasOtp === true;

    return {
      copied: hasOtp,
      nativeNoticeSent: false,
      fallbackToastRequired: hasOtp,
    };
  }

  async getApprovalPolicy(): Promise<ApprovalPolicy> {
    await wait(this.delayMs);
    this.maybeThrow("getApprovalPolicy");

    return {
      ...this.approvalPolicy,
      reviewWindows: [...this.approvalPolicy.reviewWindows],
    };
  }

  async saveApprovalPolicy(input: SaveApprovalPolicyInput): Promise<ApprovalPolicy> {
    await wait(this.delayMs);
    this.maybeThrow("saveApprovalPolicy");

    const windows = Array.from(
      new Set(
        input.reviewWindows
          .map((w) => w.trim())
          .filter((w) => /^([01]?\d|2[0-3]):[0-5]\d$/.test(w))
          .map((w) => {
            const [h = "00", m = "00"] = w.split(":");

            return `${h.padStart(2, "0")}:${m}`;
          }),
      ),
    ).sort();

    this.approvalPolicy = {
      ...this.approvalPolicy,
      reviewWindows: windows,
      batchThreshold: Math.max(0, Math.min(500, Math.trunc(input.batchThreshold))),
      allowUrgentInteractive: Boolean(input.allowUrgentInteractive),
      urgentCooldownSecs: Math.max(0, Math.min(86_400, Math.trunc(input.urgentCooldownSecs))),
      thresholdCooldownSecs: Math.max(0, Math.min(86_400, Math.trunc(input.thresholdCooldownSecs))),
      proposalTtlSecs: Math.max(60, Math.min(2_592_000, Math.trunc(input.proposalTtlSecs))),
      updatedAt: Math.floor(Date.now() / 1000),
    };

    return {
      ...this.approvalPolicy,
      reviewWindows: [...this.approvalPolicy.reviewWindows],
    };
  }

  async consumePendingApprovalReview(): Promise<ApprovalReviewWakePayload | null> {
    await wait(this.delayMs);
    this.maybeThrow("consumePendingApprovalReview");
    const next = this.pendingApprovalReview;
    this.pendingApprovalReview = null;

    return next ? { ...next, proposalIds: [...next.proposalIds] } : null;
  }

  async listAuditLogs(input: ListAuditLogsInput = {}): Promise<ListAuditLogsResult> {
    await wait(this.delayMs);
    this.maybeThrow("listAuditLogs");
    const limit = Math.max(1, Math.min(200, input.limit ?? 50));

    const items = this.auditLogs
      .filter((item) => {
        if (input.actor && item.actor !== input.actor) {
          return false;
        }

        if (input.action && item.action !== input.action) {
          return false;
        }

        if (input.undoableOnly && !item.canUndo) {
          return false;
        }

        return true;
      })
      .slice(0, limit)
      .map((item) => ({ ...item }));

    return { items };
  }

  async undoAuditAction(input: UndoAuditActionInput): Promise<UndoAuditActionResult> {
    await wait(this.delayMs);
    this.maybeThrow("undoAuditAction");
    const entry = this.auditLogs.find((item) => item.undoToken === input.undoToken);

    if (!entry) {
      throw new Error("未找到对应的可撤销操作记录");
    }

    if (!entry.canUndo || entry.undoneAt) {
      throw new Error("该操作记录已被撤销或不可重复撤销");
    }

    entry.canUndo = false;
    entry.undoneAt = new Date().toISOString();

    return {
      status: "undone",
      auditId: entry.id,
      restoredCount: entry.affectedCount,
      cancelledPendingMutationIds: [],
      queuedRestoreMutationIds: [],
      message: `已撤销 ${entry.affectedCount} 项变更`,
    };
  }

  async getCliInstallStatus(): Promise<CliInstallStatus> {
    await wait(this.delayMs);
    this.maybeThrow("getCliInstallStatus");

    return { ...this.cliInstallStatus };
  }

  async installCliCommand(): Promise<CliInstallStatus> {
    await wait(this.delayMs);
    this.maybeThrow("installCliCommand");

    if (!this.cliInstallStatus.supported) {
      throw new Error(this.cliInstallStatus.unavailableReason ?? "当前环境暂不支持安装命令行工具");
    }

    this.cliInstallStatus = {
      ...this.cliInstallStatus,
      installed: true,
      inPath: this.cliInstallStatus.platform === "macos" ? true : this.cliInstallStatus.inPath,
      installPath: this.cliInstallStatus.targetPath,
    };

    return { ...this.cliInstallStatus };
  }

  async uninstallCliCommand(): Promise<CliInstallStatus> {
    await wait(this.delayMs);
    this.maybeThrow("uninstallCliCommand");
    this.cliInstallStatus = {
      ...this.cliInstallStatus,
      installed: false,
      inPath: false,
      installPath: null,
    };

    return { ...this.cliInstallStatus };
  }

  private batchTriageCancelled = false;
  private activeBatchTriageStatus: BatchTriageStatus = {
    running: false,
    jobId: null,
    scope: null,
    processed: 0,
    total: 0,
    succeeded: 0,
    failed: 0,
  };
  private mockComposeDrafts: ComposeDraft[] = [];
  private mockDraftSeq = 1;

  async getBatchTriageStatus(): Promise<BatchTriageStatus> {
    return { ...this.activeBatchTriageStatus };
  }

  async triageAllMessages(input: TriageAllMessagesInput = {}): Promise<TriageAllMessagesResult> {
    await wait(this.delayMs);
    this.maybeThrow("triageAllMessages");
    const gen = this.aiConfig.generativeSlot;

    const l2Ready =
      gen.provider === "aiCli"
        ? Boolean(gen.cliCommand?.trim() || gen.cliPreset !== "custom")
        : Boolean(
            gen.endpoint.trim() &&
            gen.model.trim() &&
            (gen.credentialId ||
              gen.endpoint.includes("127.0.0.1") ||
              gen.endpoint.includes("localhost")),
          );

    const l1Ready =
      this.aiConfig.decisionSlot.enabled &&
      this.aiConfig.decisionSlot.provider !== "disabled" &&
      Boolean(this.aiConfig.decisionSlot.endpoint.trim());

    if (!l1Ready && !l2Ready) {
      return {
        started: false,
        jobId: null,
        total: 0,
        aiConfigured: false,
        message: "尚未配置 AI 模型，请前往设置配置生成式模型或本地 Laya 模型后再试。",
      };
    }

    const scopeAccount = normalizeMockAccountId(input.accountId);

    const scope: BatchTriageScope =
      input.scope ?? (input.includeAlreadyTriaged ? "all" : "unclassified");

    const candidates = this.messages.filter((msg) => {
      if (msg.folderRole !== "inbox") {
        return false;
      }

      if (scopeAccount && msg.accountId !== scopeAccount) {
        return false;
      }

      if (scope === "unread") {
        return !msg.isRead;
      }

      if (scope === "unclassified") {
        return !msg.categoryId.trim();
      }

      return true;
    });

    const total = candidates.length;

    if (total === 0) {
      return {
        started: false,
        jobId: null,
        total: 0,
        aiConfigured: true,
        message: "当前没有需要分类的邮件。",
      };
    }

    const jobId = `mock-triage-${Date.now()}`;
    this.batchTriageCancelled = false;
    this.activeBatchTriageStatus = {
      running: true,
      jobId,
      scope,
      processed: 0,
      total,
      succeeded: 0,
      failed: 0,
    };
    this.emitDaemonEvent({
      event: "batchTriageProgress",
      jobId,
      processed: 0,
      total,
      succeeded: 0,
      failed: 0,
      done: false,
      cancelled: false,
      error: null,
    });

    setTimeout(() => {
      let processed = 0;
      let succeeded = 0;

      for (const msg of candidates) {
        if (this.batchTriageCancelled) {
          break;
        }

        if (!msg.categoryId.trim()) {
          msg.categoryId = l1Ready ? "work" : "work";
        }

        processed += 1;
        succeeded += 1;
      }

      this.activeBatchTriageStatus = {
        running: false,
        jobId: null,
        scope: null,
        processed: 0,
        total: 0,
        succeeded: 0,
        failed: 0,
      };
      this.emitDaemonEvent({
        event: "batchTriageProgress",
        jobId,
        processed,
        total,
        succeeded,
        failed: 0,
        done: true,
        cancelled: this.batchTriageCancelled,
        error: null,
      });
    }, 120);

    return {
      started: true,
      jobId,
      total,
      aiConfigured: true,
      message: `已启动 ${total} 封邮件的后台 AI 分类`,
    };
  }

  async cancelBatchTriage(): Promise<CancelBatchTriageResult> {
    this.batchTriageCancelled = true;
    this.activeBatchTriageStatus = {
      running: false,
      jobId: null,
      scope: null,
      processed: 0,
      total: 0,
      succeeded: 0,
      failed: 0,
    };

    return { cancelled: true };
  }

  private mockLayaStatus: LayaRuntimeStatus = {
    installed: false,
    running: false,
    downloading: false,
    variant: null,
    endpoint: "http://127.0.0.1:18421",
    modelName: "laya-multilingual-onnx-int8",
    diskBytes: 0,
    ortReady: false,
    lastError: null,
    progressStage: null,
    progressPercent: null,
    downloadedBytes: null,
    totalBytes: null,
  };
  private mockLayaCancelled = false;

  async getLayaRuntimeStatus(): Promise<LayaRuntimeStatus> {
    await wait(this.delayMs);
    this.maybeThrow("getLayaRuntimeStatus");

    return { ...this.mockLayaStatus };
  }

  async downloadLayaModel(input: DownloadLayaModelInput = {}): Promise<DownloadLayaModelResult> {
    await wait(this.delayMs);
    this.maybeThrow("downloadLayaModel");

    if (this.mockLayaStatus.downloading) {
      return { started: false, message: "已有 Laya 模型下载任务正在进行中" };
    }

    const variant = input.variant ?? "int8";

    const modelName =
      variant === "fp32" ? "laya-multilingual-onnx-fp32" : "laya-multilingual-onnx-int8";

    this.mockLayaCancelled = false;
    this.mockLayaStatus = {
      ...this.mockLayaStatus,
      downloading: true,
      variant,
      modelName,
      lastError: null,
      progressStage: "model",
      progressPercent: 15,
      downloadedBytes: 0,
      totalBytes: variant === "fp32" ? 1_290_688_971 : 325_734_062,
    };
    this.emitDaemonEvent({
      event: "layaDownloadProgress",
      stage: "model",
      downloadedBytes: 0,
      totalBytes: variant === "fp32" ? 1_290_688_971 : 325_734_062,
      percent: 15,
      done: false,
      error: null,
    });
    setTimeout(() => {
      if (this.mockLayaCancelled) {
        this.mockLayaStatus = {
          ...this.mockLayaStatus,
          downloading: false,
          lastError: null,
          progressStage: null,
          progressPercent: null,
          downloadedBytes: null,
          totalBytes: null,
        };
        this.emitDaemonEvent({
          event: "layaDownloadProgress",
          stage: "cancelled",
          downloadedBytes: 0,
          totalBytes: null,
          percent: 0,
          done: true,
          error: null,
        });

        return;
      }

      this.mockLayaStatus = {
        installed: true,
        running: true,
        downloading: false,
        variant,
        endpoint: "http://127.0.0.1:18421",
        modelName,
        diskBytes: variant === "fp32" ? 1_365_000_000 : 395_000_000,
        ortReady: true,
        lastError: null,
        progressStage: null,
        progressPercent: null,
        downloadedBytes: null,
        totalBytes: null,
      };
      this.aiConfig = {
        ...this.aiConfig,
        decisionSlot: {
          ...this.aiConfig.decisionSlot,
          enabled: true,
          provider: "layaLocal",
          endpoint: "http://127.0.0.1:18421",
          model: modelName,
        },
      };
      this.emitDaemonEvent({
        event: "layaDownloadProgress",
        stage: "ready",
        downloadedBytes: 0,
        totalBytes: null,
        percent: 100,
        done: true,
        error: null,
      });
    }, 120);

    return {
      started: true,
      message: "已开始下载 Laya 本地模型与运行时",
    };
  }

  async cancelLayaDownload(): Promise<CancelLayaDownloadResult> {
    this.mockLayaCancelled = true;

    return { cancelled: this.mockLayaStatus.downloading };
  }

  async deleteLayaModel(): Promise<DeleteLayaModelResult> {
    await wait(this.delayMs);
    this.maybeThrow("deleteLayaModel");
    const wasInstalled = this.mockLayaStatus.installed || this.mockLayaStatus.ortReady;
    this.mockLayaStatus = {
      installed: false,
      running: false,
      downloading: false,
      variant: null,
      endpoint: "http://127.0.0.1:18421",
      modelName: "laya-multilingual-onnx-int8",
      diskBytes: 0,
      ortReady: false,
      lastError: null,
      progressStage: null,
      progressPercent: null,
      downloadedBytes: null,
      totalBytes: null,
    };

    if (this.aiConfig.decisionSlot.provider === "layaLocal") {
      this.aiConfig = {
        ...this.aiConfig,
        decisionSlot: {
          ...this.aiConfig.decisionSlot,
          enabled: false,
        },
      };
    }

    return { deleted: wasInstalled };
  }

  private mockLocalLlmStatus: LocalLlmRuntimeStatus = {
    installed: false,
    running: false,
    downloading: false,
    activeTier: null,
    installedTiers: [],
    downloadingTier: null,
    endpoint: "http://127.0.0.1:18422/v1",
    modelName: "",
    diskBytes: 0,
    runtimeReady: false,
    lastError: null,
    progressStage: null,
    progressPercent: null,
    downloadedBytes: null,
    totalBytes: null,
  };
  private mockLocalLlmCancelled = false;

  async getLocalLlmRuntimeStatus(): Promise<LocalLlmRuntimeStatus> {
    await wait(this.delayMs);
    this.maybeThrow("getLocalLlmRuntimeStatus");

    return {
      ...this.mockLocalLlmStatus,
      installedTiers: [...this.mockLocalLlmStatus.installedTiers],
    };
  }

  async downloadLocalLlm(input: DownloadLocalLlmInput = {}): Promise<DownloadLocalLlmResult> {
    await wait(this.delayMs);
    this.maybeThrow("downloadLocalLlm");

    if (this.mockLocalLlmStatus.downloading) {
      return { started: false, message: "本地模型正在下载中，请勿重复启动" };
    }

    const tier = input.tier ?? "balanced";
    const modelName = mockLocalLlmModelId(tier);
    const totalBytes = mockLocalLlmTierBytes(tier);
    this.mockLocalLlmCancelled = false;
    this.mockLocalLlmStatus = {
      ...this.mockLocalLlmStatus,
      downloading: true,
      downloadingTier: tier,
      lastError: null,
      progressStage: "model",
      progressPercent: 18,
      downloadedBytes: Math.round(totalBytes * 0.18),
      totalBytes,
    };
    this.emitDaemonEvent({
      event: "localLlmDownloadProgress",
      tier: modelName,
      stage: "model",
      downloadedBytes: Math.round(totalBytes * 0.18),
      totalBytes,
      percent: 18,
      done: false,
      error: null,
    });
    setTimeout(() => {
      if (this.mockLocalLlmCancelled) {
        this.mockLocalLlmStatus = {
          ...this.mockLocalLlmStatus,
          downloading: false,
          downloadingTier: null,
          lastError: null,
          progressStage: null,
          progressPercent: null,
          downloadedBytes: null,
          totalBytes: null,
        };
        this.emitDaemonEvent({
          event: "localLlmDownloadProgress",
          tier: modelName,
          stage: "cancelled",
          downloadedBytes: 0,
          totalBytes: null,
          percent: 0,
          done: true,
          error: null,
        });

        return;
      }

      const nextTiers = this.mockLocalLlmStatus.installedTiers.includes(tier)
        ? this.mockLocalLlmStatus.installedTiers
        : [...this.mockLocalLlmStatus.installedTiers, tier];

      const diskBytes = nextTiers.reduce((sum, t) => sum + mockLocalLlmTierBytes(t), 25_000_000);
      this.mockLocalLlmStatus = {
        installed: true,
        running: true,
        downloading: false,
        activeTier: this.mockLocalLlmStatus.activeTier,
        installedTiers: nextTiers,
        downloadingTier: null,
        endpoint: "http://127.0.0.1:18422/v1",
        modelName,
        diskBytes,
        runtimeReady: true,
        lastError: null,
        progressStage: null,
        progressPercent: null,
        downloadedBytes: null,
        totalBytes: null,
      };
      this.emitDaemonEvent({
        event: "localLlmDownloadProgress",
        tier: modelName,
        stage: "ready",
        downloadedBytes: 0,
        totalBytes: null,
        percent: 100,
        done: true,
        error: null,
      });
    }, 120);

    return {
      started: true,
      message: `已开始下载 ${modelName}`,
    };
  }

  async cancelLocalLlmDownload(): Promise<CancelLocalLlmDownloadResult> {
    this.mockLocalLlmCancelled = true;

    return { cancelled: this.mockLocalLlmStatus.downloading };
  }

  async deleteLocalLlm(input: DeleteLocalLlmInput = {}): Promise<DeleteLocalLlmResult> {
    await wait(this.delayMs);
    this.maybeThrow("deleteLocalLlm");
    const targetTier = input.tier ?? null;

    if (targetTier) {
      const had = this.mockLocalLlmStatus.installedTiers.includes(targetTier);
      const remaining = this.mockLocalLlmStatus.installedTiers.filter((t) => t !== targetTier);

      const nextActive =
        this.mockLocalLlmStatus.activeTier === targetTier
          ? (remaining[0] ?? null)
          : this.mockLocalLlmStatus.activeTier;

      this.mockLocalLlmStatus = {
        ...this.mockLocalLlmStatus,
        installed: remaining.length > 0 && this.mockLocalLlmStatus.runtimeReady,
        running: remaining.length > 0 ? this.mockLocalLlmStatus.running : false,
        activeTier: nextActive,
        installedTiers: remaining,
        modelName: nextActive ? mockLocalLlmModelId(nextActive) : "",
        diskBytes:
          remaining.length > 0
            ? remaining.reduce((s, t) => s + mockLocalLlmTierBytes(t), 25_000_000)
            : 25_000_000,
      };

      if (this.aiConfig.generativeSlot.provider === "localLlm") {
        if (nextActive) {
          this.aiConfig = {
            ...this.aiConfig,
            generativeSlot: {
              ...this.aiConfig.generativeSlot,
              model: mockLocalLlmModelId(nextActive),
            },
          };
        } else {
          this.aiConfig = {
            ...this.aiConfig,
            generativeSlot: {
              ...this.aiConfig.generativeSlot,
              provider: "openai",
              endpoint: "https://api.openai.com/v1",
              model: "gpt-4.1-mini",
            },
          };
        }
      }

      return { deleted: had };
    }

    const wasInstalled = this.mockLocalLlmStatus.installed || this.mockLocalLlmStatus.runtimeReady;
    this.mockLocalLlmStatus = {
      installed: false,
      running: false,
      downloading: false,
      activeTier: null,
      installedTiers: [],
      downloadingTier: null,
      endpoint: "http://127.0.0.1:18422/v1",
      modelName: "",
      diskBytes: 0,
      runtimeReady: false,
      lastError: null,
      progressStage: null,
      progressPercent: null,
      downloadedBytes: null,
      totalBytes: null,
    };

    if (this.aiConfig.generativeSlot.provider === "localLlm") {
      this.aiConfig = {
        ...this.aiConfig,
        generativeSlot: {
          ...this.aiConfig.generativeSlot,
          provider: "openai",
          endpoint: "https://api.openai.com/v1",
          model: "gpt-4.1-mini",
        },
      };
    }

    return { deleted: wasInstalled };
  }

  private mockMcpIntegrations: McpIntegrationsList = {
    cliInstalled: true,
    cliCommandName: "tuulik",
    platform: "macos",
    items: [
      {
        id: "agy",
        name: "Antigravity CLI",
        mode: "mcpAndSkill",
        detected: true,
        installed: false,
        configPath: "~/.gemini/config/mcp_config.json",
        pluginPath: "~/.gemini/config/skills/tuulik-mail",
        commandPreview: "tuulik mcp",
      },
      {
        id: "claude",
        name: "Claude Code",
        mode: "mcpAndSkill",
        detected: true,
        installed: false,
        configPath: "~/.claude.json",
        pluginPath: "~/.claude/skills/tuulik-mail",
        commandPreview: "tuulik mcp",
      },
      {
        id: "codex",
        name: "Codex CLI",
        mode: "mcpAndSkill",
        detected: true,
        installed: false,
        configPath: "~/.codex/config.toml",
        pluginPath: "~/.codex/skills/tuulik-mail",
        commandPreview: "tuulik mcp",
      },
      {
        id: "cursor",
        name: "Cursor Agent CLI",
        mode: "mcpAndSkill",
        detected: false,
        installed: false,
        configPath: "~/.cursor/mcp.json",
        pluginPath: "~/.cursor/skills/tuulik-mail",
        commandPreview: "tuulik mcp",
      },
      {
        id: "gemini",
        name: "Gemini CLI",
        mode: "mcpAndSkill",
        detected: false,
        installed: false,
        configPath: "~/.gemini/settings.json",
        pluginPath: "~/.gemini/skills/tuulik-mail",
        commandPreview: "tuulik mcp",
      },
      {
        id: "opencode",
        name: "OpenCode",
        mode: "mcpAndSkill",
        detected: false,
        installed: false,
        configPath: "~/.config/opencode/opencode.json",
        pluginPath: "~/.config/opencode/skills/tuulik-mail",
        commandPreview: "tuulik mcp",
      },
      {
        id: "codebuddy",
        name: "CodeBuddy",
        mode: "mcpAndSkill",
        detected: false,
        installed: false,
        configPath: "~/.codebuddy/.mcp.json",
        pluginPath: "~/.codebuddy/skills/tuulik-mail",
        commandPreview: "tuulik mcp",
      },
      {
        id: "workbuddy",
        name: "WorkBuddy",
        mode: "mcpAndSkill",
        detected: false,
        installed: false,
        configPath: "~/.workbuddy/mcp.json",
        pluginPath: "~/.workbuddy/skills/tuulik-mail",
        commandPreview: "tuulik mcp",
      },
      {
        id: "trae",
        name: "Trae CLI",
        mode: "mcpAndSkill",
        detected: false,
        installed: false,
        configPath: "~/.trae/traecli.toml",
        pluginPath: "~/.trae/skills/tuulik-mail",
        commandPreview: "tuulik mcp",
      },
      {
        id: "kiro",
        name: "Kiro CLI",
        mode: "mcpAndSkill",
        detected: false,
        installed: false,
        configPath: "~/.kiro/settings/mcp.json",
        pluginPath: "~/.kiro/skills/tuulik-mail",
        commandPreview: "tuulik mcp",
      },
      {
        id: "cline",
        name: "Cline CLI",
        mode: "mcpAndSkill",
        detected: false,
        installed: false,
        configPath: "~/.cline/data/settings/cline_mcp_settings.json",
        pluginPath: "~/.cline/skills/tuulik-mail",
        commandPreview: "tuulik mcp",
      },
    ],
    tools: [
      {
        name: "list_accounts",
        tier: "l1ReadOnly",
        description: "List configured accounts without credentials",
      },
      {
        name: "list_categories",
        tier: "l1ReadOnly",
        description: "List categories with urgency and counts",
      },
      {
        name: "search_messages",
        tier: "l1ReadOnly",
        description: "Search messages via SQLite FTS5",
      },
      {
        name: "get_message",
        tier: "l1ReadOnly",
        description: "Read sanitized message content and metadata",
      },
      {
        name: "get_digest_summary",
        tier: "l1ReadOnly",
        description: "Read aggregated digest summary for a window",
      },
      {
        name: "list_rules",
        tier: "l1ReadOnly",
        description: "List L0 rules, correction memories, and proposals",
      },
      {
        name: "get_analysis_stats",
        tier: "l1ReadOnly",
        description: "Read L0 hit rate and AI telemetry",
      },
      {
        name: "plan_cleanup",
        tier: "l1ReadOnly",
        description: "Dry-run cleanup plan excluding starred/whitelisted mail",
      },
      {
        name: "list_pending_approvals",
        tier: "l1ReadOnly",
        description: "List high-risk proposals queued for batched review",
      },
      {
        name: "create_category",
        tier: "l2ReversibleWrite",
        description: "Create a custom email category",
      },
      {
        name: "classify_messages",
        tier: "l2ReversibleWrite",
        description: "Reclassify messages with audit trail",
      },
      {
        name: "mark_rule",
        tier: "l2ReversibleWrite",
        description: "Record an L0 rule or semantic correction memory",
      },
      {
        name: "archive_messages",
        tier: "l2ReversibleWrite",
        description: "Reversibly archive messages",
      },
      {
        name: "trash_messages",
        tier: "l2ReversibleWrite",
        description: "Reversibly move non-protected messages to trash",
      },
      {
        name: "update_category",
        tier: "l3HighRiskApproval",
        description: "Queue category update for human confirmation",
      },
      {
        name: "delete_category",
        tier: "l3HighRiskApproval",
        description: "Queue category deletion for human confirmation",
      },
      {
        name: "expunge_messages",
        tier: "l3HighRiskApproval",
        description: "Queue permanent expunge for human confirmation",
      },
      {
        name: "bulk_cross_category_delete",
        tier: "l3HighRiskApproval",
        description: "Delete messages across multiple categories",
      },
      {
        name: "high_risk_unsubscribe",
        tier: "l3HighRiskApproval",
        description: "Execute high-risk external unsubscribe or outbound action",
      },
    ],
  };

  async listMcpIntegrations(): Promise<McpIntegrationsList> {
    await wait(this.delayMs);
    this.maybeThrow("listMcpIntegrations");

    return {
      ...this.mockMcpIntegrations,
      items: this.mockMcpIntegrations.items.map((item) => ({ ...item })),
      tools: this.mockMcpIntegrations.tools.map((tool) => ({ ...tool })),
    };
  }

  async installMcpIntegration(clientId: string): Promise<McpIntegrationItem> {
    await wait(this.delayMs);
    this.maybeThrow("installMcpIntegration");
    const target = this.mockMcpIntegrations.items.find((item) => item.id === clientId);

    if (!target) {
      throw new Error(`unknown MCP integration client \`${clientId}\``);
    }

    target.installed = true;

    return { ...target };
  }

  async uninstallMcpIntegration(clientId: string): Promise<McpIntegrationItem> {
    await wait(this.delayMs);
    this.maybeThrow("uninstallMcpIntegration");
    const target = this.mockMcpIntegrations.items.find((item) => item.id === clientId);

    if (!target) {
      throw new Error(`unknown MCP integration client \`${clientId}\``);
    }

    target.installed = false;

    return { ...target };
  }

  async openExternalUrl(url: string): Promise<void> {
    await wait(this.delayMs);
    this.maybeThrow("openExternalUrl");

    if (typeof window !== "undefined" && "open" in window) {
      window.open(url, "_blank", "noopener,noreferrer");
    }
  }

  async copyExternalUrl(url: string): Promise<void> {
    await wait(this.delayMs);
    this.maybeThrow("copyExternalUrl");

    if (
      typeof navigator !== "undefined" &&
      navigator.clipboard &&
      "writeText" in navigator.clipboard
    ) {
      await navigator.clipboard.writeText(url);
    }
  }

  async listComposeDrafts(): Promise<ComposeDraft[]> {
    await wait(this.delayMs);
    this.maybeThrow("listComposeDrafts");

    return this.mockComposeDrafts.map((d) => ({
      ...d,
      to: [...d.to],
      cc: [...d.cc],
      bcc: [...d.bcc],
      attachments: d.attachments.map((a) => ({ ...a })),
    }));
  }

  async saveComposeDraft(input: SaveComposeDraftInput): Promise<ComposeDraft> {
    await wait(this.delayMs);
    this.maybeThrow("saveComposeDraft");
    const nowIso = new Date().toISOString();
    const id = input.id?.trim() || `draft-mock-${this.mockDraftSeq++}`;
    const existing = this.mockComposeDrafts.find((d) => d.id === id);

    const next: ComposeDraft = {
      id,
      accountId: input.accountId,
      to: [...input.to],
      cc: [...input.cc],
      bcc: [...input.bcc],
      subject: input.subject,
      bodyHtml: input.bodyHtml,
      bodyText: input.bodyText,
      attachments: input.attachments.map((a: ComposeAttachment) => ({ ...a })),
      updatedAt: nowIso,
      createdAt: existing?.createdAt ?? nowIso,
    };

    this.mockComposeDrafts = [next, ...this.mockComposeDrafts.filter((d) => d.id !== id)];

    return { ...next };
  }

  async deleteComposeDraft(input: DeleteComposeDraftInput): Promise<DeleteComposeDraftResult> {
    await wait(this.delayMs);
    this.maybeThrow("deleteComposeDraft");
    const before = this.mockComposeDrafts.length;
    this.mockComposeDrafts = this.mockComposeDrafts.filter((d) => d.id !== input.draftId);

    return { deleted: this.mockComposeDrafts.length < before };
  }

  async sendMail(input: SendMailInput): Promise<SendMailResult> {
    await wait(this.delayMs);
    this.maybeThrow("sendMail");
    const recipients = [...input.to, ...input.cc, ...input.bcc].filter((s) => s.trim());

    if (recipients.length === 0) {
      throw new Error("请至少填写一位收件人");
    }

    let deletedDraftId: string | null = null;

    if (input.draftId?.trim()) {
      const before = this.mockComposeDrafts.length;
      this.mockComposeDrafts = this.mockComposeDrafts.filter((d) => d.id !== input.draftId);

      if (this.mockComposeDrafts.length < before) {
        deletedDraftId = input.draftId;
      }
    }

    return {
      sent: true,
      rfcMessageId: `<tuulik-compose-${Date.now()}@tuulik.local>`,
      smtpResponse: "250 2.0.0 Ok: queued",
      deletedDraftId,
    };
  }

  async downloadMessageAttachment(
    input: DownloadMessageAttachmentInput,
  ): Promise<DownloadMessageAttachmentResult> {
    await wait(this.delayMs);
    this.maybeThrow("downloadMessageAttachment");

    const msg =
      this.messages.find((m) => m.id === input.messageId) ??
      this.archivedMessages.find((m) => m.id === input.messageId) ??
      this.spamMessages.find((m) => m.id === input.messageId) ??
      this.trashedMessages.find((m) => m.id === input.messageId);

    const meta = msg?.attachments.find((a) => a.id === input.attachmentId);
    const filename = meta?.filename || "attachment.txt";
    const mimeType = meta?.mimeType || "text/plain";
    const content = `Tuulik Mock Attachment: ${filename} (${input.messageId}/${input.attachmentId})`;

    const dataBase64 =
      "btoa" in globalThis
        ? btoa(unescape(encodeURIComponent(content)))
        : Buffer.from(content, "utf-8").toString("base64");

    return {
      filename,
      mimeType,
      sizeBytes: content.length,
      dataBase64,
      savedPath: null,
    };
  }

  async getUpdateSettings(): Promise<UpdateSettingsDto> {
    await wait(this.delayMs);
    this.maybeThrow("getUpdateSettings");

    return { ...this.updateSettings };
  }

  async saveUpdateSettings(input: SaveUpdateSettingsInput): Promise<UpdateSettingsDto> {
    await wait(this.delayMs);
    this.maybeThrow("saveUpdateSettings");

    const nextSkipped = input.clearSkippedVersion
      ? null
      : input.skippedVersion !== undefined
        ? input.skippedVersion?.trim() || null
        : this.updateSettings.skippedVersion;

    this.updateSettings = {
      ...this.updateSettings,
      skippedVersion: nextSkipped,
    };

    if (input.autoCheck !== undefined) {
      this.updateSettings.autoCheck = input.autoCheck;
    }

    if (input.includeBeta !== undefined) {
      this.updateSettings.includeBeta = input.includeBeta;
    }

    return { ...this.updateSettings };
  }

  async checkForUpdates(input: CheckForUpdatesInput = {}): Promise<AppUpdateCheckDto> {
    await wait(this.delayMs);
    this.maybeThrow("checkForUpdates");
    const includeBeta = input.includeBeta ?? this.updateSettings.includeBeta;
    this.updateSettings = {
      ...this.updateSettings,
      lastCheckedAtSecs: Math.floor(Date.now() / 1000),
    };

    if (this.updateCheckOverride) {
      return {
        ...this.updateCheckOverride,
        skippedByUser:
          this.updateCheckOverride.updateAvailable &&
          this.updateSettings.skippedVersion === this.updateCheckOverride.latestVersion,
      };
    }

    return {
      currentVersion: "1.2.1",
      latestVersion: includeBeta ? "1.3.0-beta.1" : "1.2.1",
      updateAvailable: includeBeta,
      channel: includeBeta ? "beta" : "stable",
      resolvedChannel: includeBeta ? "beta" : "stable",
      isPrerelease: includeBeta,
      installKind: "mac_app_bundle",
      canSelfUpdate: true,
      usedFallback: false,
      upgradeCommand: "curl -fsSL https://tuulik-updates.jsonlee12138.com/install.sh | sh",
      releaseUrl: "https://github.com/JsonLee12138/Tuulik/releases",
      publishedAt: "2026-12-17T08:00:00Z",
      notes: includeBeta
        ? "### Features\n- Preview release with desktop updater and Jolio v0.1.2 polish."
        : "",
      asset: includeBeta
        ? {
            filename: "tuulik-1.3.0-beta.1-aarch64-macos.app.zip",
            size: 46_137_344,
            sha256: "0".repeat(64),
          }
        : null,
      skippedByUser: includeBeta && this.updateSettings.skippedVersion === "1.3.0-beta.1",
    };
  }

  async downloadAppUpdate(): Promise<DownloadAppUpdateResultDto> {
    this.mockDownloadCancelled = false;
    await wait(this.delayMs);
    this.maybeThrow("downloadAppUpdate");

    if (this.mockDownloadCancelled) {
      throw new Error("download cancelled");
    }

    const version = this.updateCheckOverride?.latestVersion ?? "1.3.0-beta.1";
    const size = this.updateCheckOverride?.asset?.size ?? 46_137_344;
    this.pendingUpdateWake = {
      ...this.pendingUpdateWake,
      downloadedVersion: version,
    };

    return {
      version,
      filePath: `/tmp/tuulik-updates/v${version}/tuulik.app.zip`,
      size,
    };
  }

  async cancelAppUpdateDownload(): Promise<boolean> {
    this.mockDownloadCancelled = true;

    return true;
  }

  async applyAppUpdate(): Promise<AppUpdateApplyDto> {
    await wait(this.delayMs);
    this.maybeThrow("applyAppUpdate");

    return {
      kind: "restartRequired",
      message: "Updated Tuulik; restarting...",
      spawnedRelaunch: true,
      command: null,
      url: null,
    };
  }

  async skipUpdateVersion(version: string): Promise<UpdateSettingsDto> {
    await wait(this.delayMs);
    this.maybeThrow("skipUpdateVersion");
    this.updateSettings = {
      ...this.updateSettings,
      skippedVersion: version.trim() || null,
    };

    if (this.pendingUpdateWake.availableUpdate?.latestVersion === version.trim()) {
      this.pendingUpdateWake = {
        ...this.pendingUpdateWake,
        availableUpdate: null,
      };
    }

    return { ...this.updateSettings };
  }

  async consumePendingUpdateEvent(): Promise<PendingUpdateWakeDto> {
    await wait(this.delayMs);

    const snapshot: PendingUpdateWakeDto = {
      availableUpdate: this.pendingUpdateWake.availableUpdate
        ? { ...this.pendingUpdateWake.availableUpdate }
        : null,
      openDialog: this.pendingUpdateWake.openDialog,
      downloadedVersion: this.pendingUpdateWake.downloadedVersion,
    };

    this.pendingUpdateWake = {
      ...this.pendingUpdateWake,
      openDialog: false,
    };

    return snapshot;
  }

  private privacySettings: import("./types").PrivacySettings = {
    maskOtpInDisplay: false,
    diagnosticsEnabled: true,
  };
  private mockAssistantThreads: import("./types").AssistantThreadDetail[] = [];

  async getThreadMessages(
    input: import("./types").GetThreadMessagesInput,
  ): Promise<import("./types").ThreadMessagesResponse> {
    await wait(this.delayMs);
    const all = [...this.messages, ...this.archivedMessages, ...this.sentMessages];
    const seed = input.messageId ? all.find((m) => m.id === input.messageId) : undefined;
    const tid = input.threadId ?? seed?.threadId ?? input.messageId ?? "mock-thread";

    const items = all
      .filter((m) => m.threadId === tid)
      .sort((a, b) => Date.parse(a.receivedAt) - Date.parse(b.receivedAt));

    const list = items.length > 0 ? items : seed ? [seed] : [];

    return {
      threadId: tid,
      subject: list[0]?.subject ?? "",
      messageCount: list.length,
      unreadCount: list.filter((m) => !m.isRead).length,
      messages: list.map((m) => ({
        id: m.id,
        accountId: m.accountId,
        threadId: m.threadId,
        direction: m.folderRole === "sent" ? "outbound" : "inbound",
        fromName: m.fromName,
        fromEmail: m.fromEmail,
        toEmails: m.toEmails,
        ccEmails: m.ccEmails,
        subject: m.subject,
        snippet: m.bodyText.slice(0, 120),
        categoryId: m.categoryId,
        urgency:
          m.urgency === "instant" || m.urgency === "digest" || m.urgency === "silent"
            ? m.urgency
            : "digest",
        isRead: m.isRead,
        isStarred: m.isStarred,
        folderRole: m.folderRole,
        receivedAt: m.receivedAt,
        bodyText: m.bodyText,
        bodyTextMain: m.bodyText,
        bodyTextQuoted: null,
        sanitizedHtmlUrl: m.sanitizedHtmlUrl,
        hasRemoteImages: m.hasRemoteImages,
        remoteImageCount: m.remoteImageCount,
        attachments: m.attachments,
        hasOtp: m.hasOtp,
        bodyTruncated: m.bodyTruncated,
      })),
    };
  }

  async translateMessage(
    input: import("./types").TranslateMessageInput,
  ): Promise<import("./types").MessageTranslation> {
    await wait(this.delayMs);
    const all = [...this.messages, ...this.archivedMessages, ...this.sentMessages];
    const msg = all.find((m) => m.id === input.messageId);
    const lang = input.targetLang?.trim() || "zh-CN";

    return {
      messageId: input.messageId,
      targetLang: lang,
      translatedSubject: `[${lang}] ${msg?.subject ?? ""}`,
      translatedBodyText: `[${lang}] ${msg?.bodyText ?? ""}`,
      hasTranslatedHtml: false,
      cached: false,
      provider: "mock",
      model: "mock-translator",
      updatedAt: new Date().toISOString(),
    };
  }

  async getMessageTranslation(): Promise<import("./types").MessageTranslation | null> {
    return null;
  }

  async listAssistantThreads(): Promise<import("./types").AssistantThreadSummary[]> {
    return this.mockAssistantThreads.map((t) => t.thread);
  }

  async getAssistantThread(threadId: string): Promise<import("./types").AssistantThreadDetail> {
    const found = this.mockAssistantThreads.find((t) => t.thread.id === threadId);

    if (!found) {
      throw new Error(`Thread not found: ${threadId}`);
    }

    return found;
  }

  async createAssistantThread(
    input: {
      title?: string | null;
      boundMessageId?: string | null;
      boundThreadId?: string | null;
    } = {},
  ): Promise<import("./types").AssistantThreadSummary> {
    const now = new Date().toISOString();

    const summary: import("./types").AssistantThreadSummary = {
      id: `athr-${Date.now()}`,
      title: input.title?.trim() || "新对话",
      boundMessageId: input.boundMessageId ?? null,
      boundThreadId: input.boundThreadId ?? null,
      createdAt: now,
      updatedAt: now,
    };

    this.mockAssistantThreads.unshift({ thread: summary, messages: [] });

    return summary;
  }

  async deleteAssistantThread(threadId: string): Promise<{ deleted: boolean }> {
    const before = this.mockAssistantThreads.length;
    this.mockAssistantThreads = this.mockAssistantThreads.filter((t) => t.thread.id !== threadId);

    return { deleted: this.mockAssistantThreads.length < before };
  }

  async revertAssistantMessage(
    input: import("./types").RevertAssistantMessageInput,
  ): Promise<import("./types").RevertAssistantMessageResult> {
    const entry = this.mockAssistantThreads.find((t) => t.thread.id === input.threadId);

    if (!entry) {
      throw new Error(`assistant thread \`${input.threadId}\` not found`);
    }

    const idx = entry.messages.findIndex((m) => m.id === input.messageId);

    if (idx < 0) {
      throw new Error(`assistant message \`${input.messageId}\` not found`);
    }

    const target = entry.messages[idx];

    if (!target || target.role !== "user") {
      throw new Error("only user messages can be reverted");
    }

    const revertedCount = entry.messages.length - idx;
    entry.messages = entry.messages.slice(0, idx);
    entry.thread = {
      ...entry.thread,
      updatedAt: new Date().toISOString(),
    };

    return {
      threadId: entry.thread.id,
      revertedCount,
      restoredPrompt: target.contentText,
      messages: [...entry.messages],
    };
  }

  async sendAssistantMessage(
    input: import("./types").SendAssistantMessageInput,
  ): Promise<import("./types").SendAssistantMessageResponse> {
    const thread =
      this.mockAssistantThreads.find((t) => t.thread.id === input.threadId)?.thread ??
      (await this.createAssistantThread({
        title: input.prompt.slice(0, 32),
        boundMessageId: input.contextSnapshot?.messageId ?? null,
        boundThreadId: input.contextSnapshot?.threadId ?? null,
      }));

    const runId = `arun-${Date.now()}`;
    const userMessageId = `amsg-u-${Date.now()}`;
    const assistantMessageId = `amsg-a-${Date.now()}`;

    return { runId, threadId: thread.id, userMessageId, assistantMessageId };
  }

  async cancelAssistantRun(): Promise<{ cancelled: boolean }> {
    return { cancelled: true };
  }

  async executeAssistantA2uiAction(
    input: import("./types").ExecuteAssistantA2uiActionInput,
  ): Promise<import("./types").ExecuteAssistantA2uiActionResponse> {
    if (
      !input.confirmedInUi &&
      (input.actionName === "expunge_messages" ||
        input.actionName === "bulk_cross_category_delete" ||
        input.actionName === "high_risk_unsubscribe")
    ) {
      return {
        status: "queued_for_approval",
        message: "高危操作已加入审批队列，等待桌面确认",
        approvalId: `mock-appr-${Date.now()}`,
        alreadyExecuted: false,
      };
    }

    const messageIds = Array.isArray(input.context.messageIds)
      ? input.context.messageIds.length
      : 0;

    const subAction = isString(input.context.action) ? input.context.action.trim() : "";

    let friendlyMessage = "操作已完成";

    if (
      input.actionName === "trash_messages" ||
      (input.actionName === "bulk_cross_category_delete" && subAction === "trash")
    ) {
      friendlyMessage = messageIds > 0 ? `已将 ${messageIds} 封邮件移入回收站` : "已移入回收站";
    } else if (
      input.actionName === "expunge_messages" ||
      (input.actionName === "bulk_cross_category_delete" && subAction === "expunge")
    ) {
      friendlyMessage = messageIds > 0 ? `已彻底删除 ${messageIds} 封邮件` : "已彻底删除邮件";
    } else if (input.actionName === "archive_messages") {
      friendlyMessage = messageIds > 0 ? `已归档 ${messageIds} 封邮件` : "已归档邮件";
    } else if (input.actionName === "classify_messages") {
      friendlyMessage = messageIds > 0 ? `已更新 ${messageIds} 封邮件分类` : "已更新邮件分类";
    } else if (input.actionName === "mark_rule" || input.actionName === "rule_apply") {
      friendlyMessage = "已应用分类规则";
    } else if (input.actionName === "create_category") {
      friendlyMessage = "已创建分类";
    } else if (input.actionName === "update_category") {
      friendlyMessage = "已更新分类";
    } else if (input.actionName === "delete_category") {
      friendlyMessage = "已删除分类";
    } else if (input.actionName === "high_risk_unsubscribe") {
      friendlyMessage = "已提交退订请求";
    } else if (input.actionName === "send_email") {
      friendlyMessage = "邮件已发送";
    }

    return {
      status: "executed",
      message: friendlyMessage,
      undoToken: `mock-undo-${Date.now()}`,
      alreadyExecuted: false,
    };
  }

  async recordAssistantRepairLesson(
    _input: import("./types").RecordAssistantRepairLessonInput,
  ): Promise<import("./types").RecordAssistantRepairLessonResponse> {
    return {
      auditId: `mock-repair-${Date.now()}`,
      stored: true,
    };
  }

  async getPrivacySettings(): Promise<import("./types").PrivacySettings> {
    return { ...this.privacySettings };
  }

  async savePrivacySettings(
    settings: import("./types").PrivacySettings,
  ): Promise<import("./types").PrivacySettings> {
    this.privacySettings = {
      maskOtpInDisplay: Boolean(settings.maskOtpInDisplay),
      diagnosticsEnabled:
        settings.diagnosticsEnabled ?? this.privacySettings.diagnosticsEnabled ?? true,
    };

    return { ...this.privacySettings };
  }

  async getMessageOtpDisplay(messageId: string): Promise<import("./types").MessageOtpDisplay> {
    const all = [...this.messages, ...this.archivedMessages, ...this.sentMessages];
    const msg = all.find((m) => m.id === messageId);
    const hasOtp = msg?.hasOtp === true;

    return {
      messageId,
      hasOtp,
      masked: this.privacySettings.maskOtpInDisplay,
      code: hasOtp && !this.privacySettings.maskOtpInDisplay ? "482910" : null,
    };
  }

  async reportDiagnosticEvent(
    _input: import("./types").ReportDiagnosticEventInput,
  ): Promise<import("./types").ReportDiagnosticEventResult> {
    return { accepted: true, droppedReason: null };
  }
}

function normalizeMockAccountId(accountId?: string): string | null {
  const trimmed = accountId?.trim();

  if (!trimmed || trimmed.toLowerCase() === "all") {
    return null;
  }

  return trimmed;
}

function cloneMockAcpConfig(cfg: AcpConfig): AcpConfig {
  return {
    ...cfg,
    args: [...cfg.args],
  };
}

function maskMockSecretPreview(secret: string): string {
  const chars = Array.from(secret);
  const len = chars.length;

  if (len <= 6) {
    return "••••";
  }

  if (len <= 12) {
    return `${chars.slice(0, 2).join("")}••••${chars.slice(len - 2).join("")}`;
  }

  return `${chars.slice(0, 4).join("")}••••${chars.slice(len - 4).join("")}`;
}
